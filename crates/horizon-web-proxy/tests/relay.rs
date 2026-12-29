//! The proxy against a fake Minecraft server and a hand-written WebSocket
//! client, over real sockets on localhost.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::Arc,
    time::Duration,
};

use horizon_web_proxy::{Config, serve};

/// Start a proxy; returns its address.
fn proxy(config: Config) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || serve(listener, Arc::new(config)));
    addr
}

/// A server that greets, then echoes everything upper-cased, until `quit`.
fn server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                stream.write_all(b"hello").unwrap();
                let mut buffer = [0u8; 4096];
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => {
                            if buffer[..n].starts_with(b"quit") {
                                return;
                            }
                            let up: Vec<u8> = buffer[..n].to_ascii_uppercase();
                            stream.write_all(&up).unwrap();
                        }
                    }
                }
            });
        }
    });
    port
}

fn masked(op: u8, payload: &[u8]) -> Vec<u8> {
    let mask = [1u8, 2, 3, 4];
    let mut out = vec![0x80 | op];
    match payload.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n <= 0xffff => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

/// A WebSocket client over a raw socket.
struct Client(TcpStream);

impl Client {
    /// Send an upgrade request; returns the client and the response status line.
    fn open(proxy: std::net::SocketAddr, target: &str, origin: Option<&str>) -> (Self, String) {
        let mut stream = TcpStream::connect(proxy).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let origin = origin.map_or(String::new(), |o| format!("Origin: {o}\r\n"));
        write!(
            stream,
            "GET {target} HTTP/1.1\r\nHost: {proxy}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n{origin}\r\n"
        )
        .unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).unwrap() == 0 {
                break;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).into_owned();
        (Self(stream), head.lines().next().unwrap_or("").to_owned())
    }

    fn send(&mut self, op: u8, payload: &[u8]) {
        self.0.write_all(&masked(op, payload)).unwrap();
    }

    /// The next server frame: (opcode, payload).
    fn frame(&mut self) -> (u8, Vec<u8>) {
        let mut head = [0u8; 2];
        self.0.read_exact(&mut head).unwrap();
        assert_eq!(head[0] & 0x80, 0x80, "unfragmented");
        assert_eq!(head[1] & 0x80, 0, "server frames are unmasked");
        let mut len = u64::from(head[1] & 0x7f);
        if len == 126 {
            let mut b = [0u8; 2];
            self.0.read_exact(&mut b).unwrap();
            len = u64::from(u16::from_be_bytes(b));
        } else if len == 127 {
            let mut b = [0u8; 8];
            self.0.read_exact(&mut b).unwrap();
            len = u64::from_be_bytes(b);
        }
        let mut payload = vec![0u8; len as usize];
        self.0.read_exact(&mut payload).unwrap();
        (head[0] & 0x0f, payload)
    }

    /// Read binary frames until `want` bytes have arrived.
    fn binary(&mut self, want: usize) -> Vec<u8> {
        let mut got = Vec::new();
        while got.len() < want {
            let (op, payload) = self.frame();
            assert_eq!(op, 2, "binary frame, got opcode {op}: {payload:?}");
            got.extend(payload);
        }
        got
    }
}

fn target(port: u16) -> String {
    format!("/connect?host=127.0.0.1&port={port}")
}

const LOCAL: Option<&str> = Some("http://localhost:8000");

#[test]
fn bytes_go_both_ways_in_order() {
    let port = server();
    let proxy = proxy(Config::default());
    let (mut client, status) = Client::open(proxy, &target(port), LOCAL);
    assert!(status.contains("101"), "{status}");
    assert_eq!(client.binary(5), b"hello");
    client.send(2, b"abc");
    assert_eq!(client.binary(3), b"ABC");
    // Many sizes, including ones over a frame's 16-bit length.
    for len in [1usize, 1000, 70_000, 300_000] {
        let payload: Vec<u8> = (0..len).map(|i| b'a' + (i % 26) as u8).collect();
        for part in payload.chunks(60_000) {
            client.send(2, part);
        }
        let expect = payload.to_ascii_uppercase();
        assert_eq!(client.binary(len), expect, "{len} bytes");
    }
}

#[test]
fn pings_are_answered_and_the_server_closing_is_reported() {
    let port = server();
    let proxy = proxy(Config::default());
    let (mut client, _) = Client::open(proxy, &target(port), LOCAL);
    assert_eq!(client.binary(5), b"hello");
    client.send(9, b"ping!");
    assert_eq!(client.frame(), (10, b"ping!".to_vec()));
    client.send(2, b"quit");
    let (op, payload) = client.frame();
    assert_eq!(op, 8);
    assert_eq!(&payload[..2], 1000u16.to_be_bytes());
    assert!(String::from_utf8_lossy(&payload[2..]).contains("server closed"));
}

#[test]
fn the_page_closing_ends_the_server_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = [0u8; 16];
        // Reads until the proxy closes its side.
        while stream.read(&mut buffer).is_ok_and(|n| n > 0) {}
        done.send(()).unwrap();
    });
    let proxy = proxy(Config::default());
    let (mut client, _) = Client::open(proxy, &target(port), LOCAL);
    client.send(2, b"x");
    client.send(8, &1000u16.to_be_bytes());
    let (op, _) = client.frame();
    assert_eq!(op, 8);
    ended.recv_timeout(Duration::from_secs(10)).unwrap();
}

#[test]
fn a_refused_server_closes_with_a_reason() {
    let free = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let proxy = proxy(Config::default());
    let (mut client, status) = Client::open(proxy, &target(free), LOCAL);
    assert!(status.contains("101"), "{status}");
    let (op, payload) = client.frame();
    assert_eq!(op, 8);
    assert_eq!(&payload[..2], 4001u16.to_be_bytes());
    assert!(String::from_utf8_lossy(&payload[2..]).contains("Connection refused"));
}

#[test]
fn targets_outside_the_allow_list_are_closed() {
    let port = server();
    let config = Config {
        allow_targets: vec!["play.example.org".into()],
        ..Config::default()
    };
    let proxy = proxy(config);
    let (mut client, _) = Client::open(proxy, &target(port), LOCAL);
    let (op, payload) = client.frame();
    assert_eq!(op, 8);
    assert_eq!(&payload[..2], 4003u16.to_be_bytes());
}

#[test]
fn pages_from_other_origins_and_other_programs_are_refused() {
    let port = server();
    // By default any page is served, but a program that sends no origin is not.
    let open = proxy(Config::default());
    let (_client, status) = Client::open(open, &target(port), Some("https://anywhere.example"));
    assert!(status.contains("101"), "{status}");
    let (_client, status) = Client::open(open, &target(port), None);
    assert!(status.contains("403"), "{status}");
    // With a list, only those pages and localhost.
    let limited = Config {
        allow_origins: vec!["https://me.example".into()],
        ..Config::default()
    };
    let proxy = proxy(limited);
    for origin in [Some("https://evil.example"), Some("null"), None] {
        let (_client, status) = Client::open(proxy, &target(port), origin);
        assert!(status.contains("403"), "{origin:?}: {status}");
    }
    let config = Config {
        allow_origins: vec!["null".into()],
        ..Config::default()
    };
    let proxy = self::proxy(config);
    let (_client, status) = Client::open(proxy, &target(port), Some("null"));
    assert!(status.contains("101"), "{status}");
}

#[test]
fn other_paths_and_bad_targets_get_http_errors() {
    let proxy = proxy(Config::default());
    let (_c, status) = Client::open(proxy, "/", LOCAL);
    assert!(status.contains("404"), "{status}");
    let (_c, status) = Client::open(proxy, "/connect?host=a b", LOCAL);
    assert!(status.contains("400"), "{status}");
    let mut plain = TcpStream::connect(proxy).unwrap();
    plain
        .write_all(b"GET /connect?host=127.0.0.1&port=1 HTTP/1.1\r\nHost: x\r\nOrigin: http://localhost\r\n\r\n")
        .unwrap();
    let mut reply = String::new();
    plain.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 400"), "{reply}");
}

#[test]
fn connections_over_the_limit_are_turned_away() {
    let port = server();
    let config = Config {
        max_connections: 1,
        ..Config::default()
    };
    let proxy = proxy(config);
    let (mut first, status) = Client::open(proxy, &target(port), LOCAL);
    assert!(status.contains("101"));
    assert_eq!(first.binary(5), b"hello");
    let (_second, status) = Client::open(proxy, &target(port), LOCAL);
    assert!(status.contains("503"), "{status}");
    drop(first);
}

/// Poll `check` until it holds (the relay threads update the counters a moment
/// after the bytes arrive).
fn eventually(mut check: impl FnMut() -> bool) {
    for _ in 0..200 {
        if check() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("condition not reached");
}

#[test]
fn the_panel_sees_who_is_connected_and_how_much_moved() {
    use horizon_web_proxy::{Shared, serve_with};
    let port = server();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let shared = Shared::new(Arc::new(Config {
        allow_origins: vec!["http://localhost:8000".into()],
        ..Config::default()
    }));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (shared, stop) = (shared.clone(), stop.clone());
        std::thread::spawn(move || serve_with(listener, shared, stop));
    }
    let (mut client, _) = Client::open(addr, &target(port), LOCAL);
    assert_eq!(client.binary(5), b"hello");
    client.send(2, b"abc");
    assert_eq!(client.binary(3), b"ABC");
    eventually(|| shared.stats.snapshot().down >= 8);
    let snap = shared.stats.snapshot();
    assert_eq!((snap.active, snap.users_active), (1, 1));
    assert_eq!((snap.up, snap.down), (3, 8));
    assert_eq!(snap.sessions[0].target(), format!("127.0.0.1:{port}"));
    assert_eq!(snap.sessions[0].origin, "http://localhost:8000");

    // A page turned away is counted and listed, not relayed.
    let (_, status) = Client::open(addr, &target(port), Some("https://evil.example"));
    assert!(status.contains("403"), "{status}");
    assert_eq!(shared.stats.snapshot().refused, 1);

    // Disconnect closes the page's socket, and the session moves to the history.
    assert!(shared.stats.disconnect(snap.sessions[0].id));
    eventually(|| shared.stats.snapshot().sessions.is_empty());
    let snap = shared.stats.snapshot();
    assert_eq!((snap.up, snap.down, snap.relayed), (3, 8, 1));
    assert_eq!(snap.targets[0].connections, 1);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
}
