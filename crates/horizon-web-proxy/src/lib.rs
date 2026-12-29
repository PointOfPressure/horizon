//! `horizon-web-proxy`: lets the Horizon browser client reach Minecraft servers.
//!
//! A web page cannot open a TCP connection, only a WebSocket. This program
//! accepts a WebSocket from the page at `/connect?host=H&port=P`, opens a TCP
//! connection to the Minecraft server `H:P` (looking up its `_minecraft._tcp`
//! SRV record, as the game does) and copies bytes both ways. It never reads
//! Minecraft packets: the protocol, compression and encryption stay between
//! the page and the server.
//!
//! It listens on this machine only by default, serves any page (browsers
//! only), and can be limited to chosen pages and targets. Listening beyond this
//! machine needs a list of targets, so it cannot be used to reach servers on
//! your network.

pub mod admin;
pub mod control;
pub mod stats;
pub mod ws;

use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use stats::{Counters, Outcome, Stats};

/// The largest message a page may send: Minecraft packets from a client are small.
const MAX_MESSAGE: usize = 1 << 20;
/// The most bytes sent to the page in one WebSocket message.
const CHUNK: usize = 32 * 1024;
/// How long a page has to finish its opening request.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// WebSocket close codes this proxy uses (4000 and up are for applications).
pub mod code {
    pub const NORMAL: u16 = 1000;
    pub const BAD_REQUEST: u16 = 4000;
    pub const CONNECT_FAILED: u16 = 4001;
    pub const SERVER_ERROR: u16 = 4002;
    pub const NOT_ALLOWED: u16 = 4003;
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Any page may use the proxy when empty. Otherwise only these origins,
    /// besides `localhost`, `127.0.0.1` and `[::1]` pages (any port, `http`
    /// or `https`). `null` is a page opened from a file.
    pub allow_origins: Vec<String>,
    /// Targets allowed, as `host` or `host:port`; any target when empty.
    pub allow_targets: Vec<String>,
    /// Pages relayed at once.
    pub max_connections: usize,
    /// How long to try reaching a server.
    pub connect_timeout: Duration,
    /// Where the control panel listens: never relayed to. A page tunnelled
    /// there could forge the `Host` and `Origin` the panel trusts.
    pub panel: Option<SocketAddr>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            allow_origins: Vec::new(),
            allow_targets: Vec::new(),
            max_connections: 250,
            connect_timeout: Duration::from_secs(10),
            panel: None,
        }
    }
}

impl Config {
    /// Why this configuration may not be used on `listen`: an address other
    /// machines can reach needs a list of allowed servers, or anyone could use
    /// the proxy to reach servers on your network.
    pub fn check(&self, listen: SocketAddr) -> Result<(), String> {
        if !listen.ip().is_loopback() && self.allow_targets.is_empty() {
            return Err(format!(
                "listening on {listen}, which other machines can reach, \
                 needs at least one allowed target"
            ));
        }
        if self.max_connections == 0 {
            return Err("the connection limit must be at least 1".to_owned());
        }
        Ok(())
    }

    /// Whether a page from `origin` may use the proxy.
    pub fn origin_allowed(&self, origin: Option<&str>) -> bool {
        let Some(origin) = origin else {
            // Browsers always send one: this is some other program.
            return false;
        };
        if self.allow_origins.is_empty() || self.allow_origins.iter().any(|o| o == origin) {
            return true;
        }
        let Some(rest) = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
        else {
            return false;
        };
        let host = match rest.strip_prefix('[') {
            Some(v6) => v6.split(']').next().map(|h| format!("[{h}]")),
            None => rest.split(':').next().map(str::to_owned),
        };
        matches!(host.as_deref(), Some("localhost" | "127.0.0.1" | "[::1]"))
    }

    /// Whether `addr` reaches the control panel, which listens on this machine.
    fn is_panel(&self, addr: SocketAddr) -> bool {
        let ip = addr.ip().to_canonical();
        (ip.is_loopback() || ip.is_unspecified())
            && self.panel.is_some_and(|panel| panel.port() == addr.port())
    }

    /// Whether `host:port` may be reached.
    pub fn target_allowed(&self, host: &str, port: u16) -> bool {
        self.allow_targets.is_empty()
            || self.allow_targets.iter().any(|t| {
                t.eq_ignore_ascii_case(host) || t.eq_ignore_ascii_case(&format!("{host}:{port}"))
            })
    }
}

/// `%XX` escapes and `+` in a query component.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = text.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The `host` and `port` of a `/connect?host=H&port=P` request target; the
/// port is 25565 when absent. `Err` says what is wrong.
pub fn parse_target(target: &str) -> Result<(String, u16), &'static str> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != "/connect" {
        return Err("not found");
    }
    let (mut host, mut port) = (None, None);
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(value).ok_or("bad escape in the query")?;
        match key {
            "host" => host = Some(value),
            "port" => port = Some(value),
            _ => {}
        }
    }
    let host = host.filter(|h| !h.is_empty()).ok_or("no host")?;
    if host.len() > 253
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-[]".contains(&b))
    {
        return Err("bad host");
    }
    let port = match port {
        None => 25565,
        Some(p) => p
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or("bad port")?,
    };
    Ok((host, port))
}

/// Connect to the server's addresses, IPv4 first like the game, and keep the
/// first that answers.
fn connect(host: &str, port: u16, config: &Config) -> Result<TcpStream, String> {
    // The server's SRV redirect first (port 25565 and a name), then its addresses.
    let (host, port) = horizon_protocol::resolver::server_redirect(host, port);
    let mut addrs: Vec<SocketAddr> = (host.as_str(), port)
        .to_socket_addrs()
        .map(Iterator::collect)
        .map_err(|e| format!("Unknown host {host}: {e}"))?;
    addrs.sort_by_key(SocketAddr::is_ipv6);
    let found = addrs.len();
    addrs.retain(|addr| !config.is_panel(*addr));
    if found > 0 && addrs.is_empty() {
        return Err("This proxy does not relay to its control panel".to_owned());
    }
    let mut first = None;
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, config.connect_timeout) {
            Ok(stream) => {
                stream.set_nodelay(true).ok();
                return Ok(stream);
            }
            Err(e) => {
                first.get_or_insert(e);
            }
        }
    }
    Err(match first {
        Some(e) => format!("Connection refused: {e}"),
        None => format!("Unknown host {host}"),
    })
}

/// Reply to a page that will not be served.
fn refuse(stream: &mut TcpStream, status: u16, reason: &str) {
    let _ = ws::write_all(stream, ws::http_error(status, reason, reason).as_bytes());
}

/// Serve one page: handshake, then relay until either end closes.
pub fn handle(mut page: TcpStream, config: &Config, stats: &Stats) {
    let ip = page.peer_addr().ok().map(|a| a.ip());
    let peer = page
        .peer_addr()
        .map_or_else(|_| "?".to_owned(), |a| a.to_string());
    page.set_read_timeout(Some(HANDSHAKE_TIMEOUT)).ok();
    let request = match ws::read_request(&mut page) {
        Ok(request) => request,
        Err(_) => return refuse(&mut page, 400, "Bad Request"),
    };
    let (host, port) = match parse_target(&request.target) {
        Ok(target) => target,
        Err("not found") => return refuse(&mut page, 404, "Not Found"),
        Err(why) => return refuse(&mut page, 400, why),
    };
    let origin = request.header("origin");
    if !config.origin_allowed(origin) {
        eprintln!("{peer}: refused a page from {origin:?}");
        stats.reject(
            ip,
            &host,
            port,
            Outcome::Refused,
            &format!("Page from {} not allowed", origin.unwrap_or("no origin")),
        );
        return refuse(&mut page, 403, "Forbidden");
    }
    let key = match ws::upgrade_key(&request) {
        Ok(key) => key.to_owned(),
        Err(why) => return refuse(&mut page, 400, why),
    };
    if stats.active.fetch_add(1, Ordering::SeqCst) >= config.max_connections {
        stats.active.fetch_sub(1, Ordering::SeqCst);
        stats.reject(ip, &host, port, Outcome::Refused, "Too many connections");
        return refuse(&mut page, 503, "Too many connections");
    }
    let _release = Release(&stats.active);
    if ws::write_all(&mut page, ws::handshake_response(&key).as_bytes()).is_err() {
        return;
    }
    page.set_read_timeout(None).ok();
    page.set_nodelay(true).ok();
    let close = |page: &mut TcpStream, code: u16, reason: &str| {
        let _ = ws::write_all(page, &ws::close(code, reason));
    };
    if !config.target_allowed(&host, port) {
        eprintln!("{peer}: {host}:{port} is not an allowed target");
        stats.reject(ip, &host, port, Outcome::Refused, "Server not allowed");
        return close(
            &mut page,
            code::NOT_ALLOWED,
            "This proxy does not allow that server",
        );
    }
    let server = match connect(&host, port, config) {
        Ok(server) => server,
        Err(why) => {
            eprintln!("{peer}: {host}:{port}: {why}");
            stats.reject(ip, &host, port, Outcome::Failed, &why);
            return close(&mut page, code::CONNECT_FAILED, &why);
        }
    };
    eprintln!("{peer}: relaying to {host}:{port}");
    let session = stats.open(ip, origin.unwrap_or(""), &host, port, &page);
    relay(page, server, session.counters());
    drop(session);
    eprintln!("{peer}: closed {host}:{port}");
}

struct Release<'a>(&'a std::sync::atomic::AtomicUsize);
impl Drop for Release<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Copy bytes between the page's WebSocket and the server until one ends,
/// counting them.
fn relay(page: TcpStream, server: TcpStream, counters: Arc<Counters>) {
    let Ok(page_read) = page.try_clone() else {
        return;
    };
    let (Ok(mut server_write), Ok(mut server_read)) = (server.try_clone(), server.try_clone())
    else {
        return;
    };
    // Both directions write to the page: data from the server, and pongs.
    let page_out = Arc::new(Mutex::new(page));
    let from_server = {
        let (page_out, page_read) = (page_out.clone(), page_read.try_clone());
        let counters = counters.clone();
        std::thread::spawn(move || {
            let mut buffer = vec![0u8; CHUNK];
            let (code, reason) = loop {
                match server_read.read(&mut buffer) {
                    Ok(0) => break (code::NORMAL, "The server closed the connection".to_owned()),
                    Ok(n) => {
                        let frame = ws::binary(&buffer[..n]);
                        let mut out = page_out.lock().unwrap_or_else(|e| e.into_inner());
                        if out.write_all(&frame).is_err() {
                            return;
                        }
                        counters.down.fetch_add(n as u64, Ordering::Relaxed);
                    }
                    Err(e) => break (code::SERVER_ERROR, e.to_string()),
                }
            };
            let mut out = page_out.lock().unwrap_or_else(|e| e.into_inner());
            let _ = ws::write_all(&mut *out, &ws::close(code, &reason));
            // Let the page's reader see the end.
            if let Ok(read) = page_read {
                let _ = read.shutdown(Shutdown::Both);
            }
        })
    };
    let mut page_read = page_read;
    let mut reader = ws::Reader::default();
    loop {
        match reader.read(&mut page_read, MAX_MESSAGE) {
            Ok(ws::Message::Binary(bytes)) => {
                if server_write.write_all(&bytes).is_err() {
                    break;
                }
                counters.up.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            }
            Ok(ws::Message::Ping(payload)) => {
                let mut out = page_out.lock().unwrap_or_else(|e| e.into_inner());
                if ws::write_all(&mut *out, &ws::pong(&payload)).is_err() {
                    break;
                }
            }
            Ok(ws::Message::Pong) => {}
            Ok(ws::Message::Close { .. }) => {
                let mut out = page_out.lock().unwrap_or_else(|e| e.into_inner());
                let _ = ws::write_all(&mut *out, &ws::close(code::NORMAL, ""));
                break;
            }
            Err(e) => {
                if e.kind() == io::ErrorKind::InvalidData {
                    let mut out = page_out.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = ws::write_all(&mut *out, &ws::close(code::BAD_REQUEST, &e.to_string()));
                }
                break;
            }
        }
    }
    let _ = server.shutdown(Shutdown::Both);
    let _ = from_server.join();
}

/// What the accept loop and its connections share: the rules in force (which
/// the control panel can change while the proxy runs) and the statistics.
pub struct Shared {
    pub stats: Stats,
    config: RwLock<Arc<Config>>,
}

impl Shared {
    pub fn new(config: Arc<Config>) -> Arc<Self> {
        Arc::new(Self {
            stats: Stats::new(),
            config: RwLock::new(config),
        })
    }

    /// The rules for the next page.
    pub fn config(&self) -> Arc<Config> {
        self.config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_config(&self, config: Arc<Config>) {
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = config;
    }
}

/// Accept pages on `listener` until it fails; each gets a thread.
pub fn serve(listener: TcpListener, config: Arc<Config>) {
    serve_with(
        listener,
        Shared::new(config),
        Arc::new(AtomicBool::new(false)),
    );
}

/// Accept pages on `listener` until `stop` is set; each gets a thread.
pub fn serve_with(listener: TcpListener, shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    // Polling lets `stop` end the loop, which a blocked `accept` could not.
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => {
                // Some systems hand on the listener's non-blocking mode.
                if stream.set_nonblocking(false).is_err() {
                    continue;
                }
                let shared = shared.clone();
                let _ = std::thread::Builder::new()
                    .name("horizon-web-proxy".into())
                    .spawn(move || handle(stream, &shared.config(), &shared.stats));
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_read_from_the_query() {
        assert_eq!(
            parse_target("/connect?host=play.example.org&port=25570"),
            Ok(("play.example.org".into(), 25570))
        );
        assert_eq!(
            parse_target("/connect?host=play.example.org"),
            Ok(("play.example.org".into(), 25565))
        );
        assert_eq!(
            parse_target("/connect?port=1&host=%5B%3A%3A1%5D"),
            Ok(("[::1]".into(), 1))
        );
        for (target, why) in [
            ("/", "not found"),
            ("/other?host=a", "not found"),
            ("/connect", "no host"),
            ("/connect?host=", "no host"),
            ("/connect?host=a b", "bad host"),
            ("/connect?host=a%2Fb", "bad host"),
            ("/connect?host=a&port=0", "bad port"),
            ("/connect?host=a&port=70000", "bad port"),
            ("/connect?host=a&port=x", "bad port"),
            ("/connect?host=%zz", "bad escape in the query"),
        ] {
            assert_eq!(parse_target(target), Err(why), "{target}");
        }
        assert_eq!(
            parse_target(&format!("/connect?host={}", "a".repeat(254))),
            Err("bad host")
        );
    }

    #[test]
    fn only_local_pages_are_served_unless_allowed() {
        let config = Config {
            allow_origins: vec!["null".into(), "https://me.example".into()],
            ..Config::default()
        };
        for ok in [
            "http://localhost:8000",
            "http://localhost",
            "https://localhost:8443",
            "http://127.0.0.1:8000",
            "http://[::1]:8000",
            "null",
            "https://me.example",
        ] {
            assert!(config.origin_allowed(Some(ok)), "{ok}");
        }
        // With no list, every page is served (but still only browsers).
        let open = Config::default();
        assert!(open.origin_allowed(Some("https://anywhere.example")));
        assert!(open.origin_allowed(Some("null")));
        assert!(!open.origin_allowed(None));
        let strict = Config {
            allow_origins: vec!["https://other.example".into()],
            ..Config::default()
        };
        for bad in [
            "https://evil.example",
            "http://localhost.evil.example",
            "http://127.0.0.1.evil.example:80",
            "null",
            "file://",
            "ftp://localhost",
            "",
        ] {
            assert!(!strict.origin_allowed(Some(bad)), "{bad}");
        }
        assert!(!strict.origin_allowed(None));
    }

    #[test]
    fn the_control_panel_is_never_relayed_to() {
        let panel = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let config = Config {
            panel: Some(panel.local_addr().unwrap()),
            ..Config::default()
        };
        let port = panel.local_addr().unwrap().port();
        for host in [
            "127.0.0.1",
            "127.1.2.3",
            "localhost",
            "0.0.0.0",
            "::ffff:127.0.0.1",
        ] {
            assert_eq!(
                connect(host, port, &config).map(drop),
                Err("This proxy does not relay to its control panel".to_owned()),
                "{host}"
            );
        }
        // Another server on this machine is still reached.
        let other = server.local_addr().unwrap().port();
        assert!(connect("127.0.0.1", other, &config).is_ok());
    }

    #[test]
    fn target_limits_match_a_host_or_a_host_and_port() {
        let open = Config::default();
        assert!(open.target_allowed("anything.example", 1));
        let limited = Config {
            allow_targets: vec!["play.example.org".into(), "10.0.0.5:25570".into()],
            ..Config::default()
        };
        assert!(limited.target_allowed("play.example.org", 25565));
        assert!(limited.target_allowed("PLAY.example.org", 1));
        assert!(limited.target_allowed("10.0.0.5", 25570));
        assert!(!limited.target_allowed("10.0.0.5", 25565));
        assert!(!limited.target_allowed("evil.example", 25565));
    }
}
