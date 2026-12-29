//! Minecraft connections from the browser, over `horizon-web-proxy`.
//!
//! The packet codec is the native client's own (`horizon_protocol::frame`,
//! `crypto`, `packets`); only the byte transport differs: a WebSocket to the
//! proxy instead of a TCP socket, read with `await` instead of blocking.

use std::{cell::RefCell, time::Duration};

use horizon_protocol::{
    PROTOCOL_VERSION,
    buf::Reader,
    crypto::{Cfb8, OPTION_COMPRESSION, OPTION_ENCRYPTION, SessionKeys, Side},
    eagler, frame,
    packets::{Empty, handshake, status},
};
use web_time::Instant;

use crate::ws::{Message, WsError, WsStream};

/// The proxy the page uses until told another (`set_proxy`).
pub const DEFAULT_PROXY: &str = "ws://127.0.0.1:25580";
/// How long to wait for the proxy to accept the page's connection.
const PROXY_TIMEOUT_MS: i32 = 5000;

thread_local! {
    static PROXY: RefCell<String> = RefCell::new(DEFAULT_PROXY.to_owned());
    static OLDER_SERVERS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static SERVER_VERSION: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Whether to join servers of older releases (roadmap `older-servers`): off until the launcher turns it on,
/// as the desktop game's `HORIZON_OLDER_SERVERS=1` is.
pub fn set_older_servers(on: bool) {
    OLDER_SERVERS.set(on);
}
pub fn older_servers() -> bool {
    OLDER_SERVERS.get()
}

/// The release the next server joined runs, as the launcher's Version box named it; empty is Auto (the
/// server's own status says).
pub fn set_server_version(name: &str) {
    SERVER_VERSION.with_borrow_mut(|v| *v = name.trim().to_owned());
}
pub fn server_version() -> String {
    SERVER_VERSION.with_borrow(Clone::clone)
}

/// Use the proxy at `url` (`ws://host:port`, no path) from now on.
pub fn set_proxy(url: &str) {
    let url = url.trim().trim_end_matches('/');
    PROXY.with_borrow_mut(|p| *p = url.to_owned());
}

pub fn proxy() -> String {
    PROXY.with_borrow(Clone::clone)
}

/// The proxy's address for a server.
fn proxy_url(host: &str, port: u16) -> String {
    let host = js_sys::encode_uri_component(host);
    format!("{}/connect?host={host}&port={port}", proxy())
}

/// Where a server address leads: the host and port the handshake names, and
/// the WebSocket to open for it.
pub struct Target {
    pub host: String,
    pub port: u16,
    /// A `ws://` or `wss://` address is dialled as it is, with no relay; any
    /// other goes through the relay (the proxy).
    pub direct: Option<String>,
}

impl Target {
    /// `host[:port]` through the relay, or `ws://host[:port][/path]` and
    /// `wss://...` straight to a WebSocket server.
    pub fn parse(address: &str) -> Option<Self> {
        let address = address.trim();
        let lower = address.to_ascii_lowercase();
        let (scheme_len, default_port) = if lower.starts_with("wss://") {
            (6, 443)
        } else if lower.starts_with("ws://") {
            (5, 80)
        } else {
            let (host, port) = horizon_protocol::servers::parse_address(address)?;
            return Some(Self {
                host,
                port,
                direct: None,
            });
        };
        let rest = &address[scheme_len..];
        let authority = rest.split(['/', '?']).next()?;
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) if !host.contains(':') => (host, port.parse().ok()?),
            _ => (authority, default_port),
        };
        (!host.is_empty()).then(|| Self {
            host: host.to_owned(),
            port,
            direct: Some(address.to_owned()),
        })
    }
}

/// What a connection's bytes go over.
enum Io {
    Ws(WsStream),
    /// Single player's own server, through memory (`crate::local`).
    Local(horizon_protocol::connection::Pipe),
}

/// A Minecraft connection: packets framed, compressed and encrypted as
/// `ConnReader`/`ConnWriter` do natively, over a WebSocket or the integrated
/// server's pipe.
pub struct Connection {
    io: Io,
    buffer: Vec<u8>,
    decrypt: Option<Cfb8>,
    encrypt: Option<Cfb8>,
    threshold: Option<usize>,
    /// The compressed frames' inflater, kept from one to the next as natively.
    inflater: frame::Inflater,
    /// An Eaglercraft server's socket: one packet per message, never framed,
    /// compressed or encrypted (`horizon_protocol::eagler`).
    eagler: bool,
}

/// Why a packet did not arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecvError {
    /// Nothing more arrived in time (a partial packet stays buffered).
    Timeout,
    /// The connection ended, with the reason to show.
    Closed(String),
    /// The bytes were not a valid packet frame.
    Protocol(String),
}

impl std::fmt::Display for RecvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => f.write_str("Timed out"),
            Self::Closed(reason) | Self::Protocol(reason) => f.write_str(reason),
        }
    }
}

fn closed(code: u16, reason: String) -> String {
    // The proxy's own closes carry the reason to show; 1000 is its normal end.
    match (code, reason.is_empty()) {
        (_, false) => reason,
        (1000, true) => "Connection closed by the server".to_owned(),
        (code, true) => format!("Connection lost (code {code})"),
    }
}

/// One whole frame off the front of `buffer` (VarInt21FrameDecoder), once it
/// has arrived.
pub fn split_frame(buffer: &mut Vec<u8>) -> horizon_protocol::Result<Option<Vec<u8>>> {
    let Some((start, len)) = frame::header(buffer)? else {
        return Ok(None);
    };
    if buffer.len() < start + len {
        return Ok(None);
    }
    let contents = buffer[start..start + len].to_vec();
    buffer.drain(..start + len);
    Ok(Some(contents))
}

/// [`split_frame`] for the memory connection: an 8-byte little-endian length,
/// then the body.
fn split_memory_frame(buffer: &mut Vec<u8>) -> Option<Vec<u8>> {
    let header = buffer.first_chunk::<8>()?;
    let len = usize::try_from(u64::from_le_bytes(*header)).ok()?;
    if buffer.len() - 8 < len {
        return None;
    }
    let body = buffer[8..8 + len].to_vec();
    buffer.drain(..8 + len);
    Some(body)
}

/// A frame's packet body, inflated when its data length says so (`CompressionDecoder`).
pub fn frame_body(
    contents: Vec<u8>,
    threshold: Option<usize>,
    inflater: &mut frame::Inflater,
) -> horizon_protocol::Result<Vec<u8>> {
    Ok(match frame::body(&contents, threshold, inflater)? {
        frame::Body::Plain(at) => contents[at..].to_vec(),
        frame::Body::Inflated(body) => body,
    })
}

impl Connection {
    fn new(ws: WsStream, eagler: bool) -> Self {
        Self::over(Io::Ws(ws), eagler)
    }

    fn over(io: Io, eagler: bool) -> Self {
        Self {
            io,
            buffer: Vec::new(),
            decrypt: None,
            encrypt: None,
            threshold: None,
            inflater: frame::Inflater::default(),
            eagler,
        }
    }

    /// The integrated server's end of the memory connection
    /// (`Connection.connectToLocalServer`): never compressed or encrypted.
    pub fn local(mut pipe: horizon_protocol::connection::Pipe) -> Self {
        pipe.set_nonblocking(true);
        Self::over(Io::Local(pipe), false)
    }

    /// Whether this is the integrated server's memory connection.
    pub fn is_local(&self) -> bool {
        matches!(self.io, Io::Local(_))
    }

    /// Whether this is an Eaglercraft server's socket.
    pub fn is_eagler(&self) -> bool {
        self.eagler
    }

    /// Connect to the Minecraft server `host:port` through the proxy.
    pub async fn connect(host: &str, port: u16) -> Result<Self, String> {
        let ws = WsStream::connect(&proxy_url(host, port), PROXY_TIMEOUT_MS, true).await?;
        Ok(Self::new(ws, false))
    }

    /// Connect to a parsed address: through the relay, or straight to the
    /// WebSocket the address names.
    pub async fn connect_target(target: &Target) -> Result<Self, String> {
        match &target.direct {
            Some(url) => {
                let ws = WsStream::connect(url, PROXY_TIMEOUT_MS, false).await?;
                Ok(Self::new(ws, true))
            }
            None => Self::connect(&target.host, target.port).await,
        }
    }

    /// ClientboundLoginCompressionPacket: negative thresholds disable compression.
    pub fn set_compression(&mut self, threshold: i32) {
        self.threshold = usize::try_from(threshold).ok();
    }

    /// Connection.setEncryptionKey: both directions keyed with the shared secret.
    pub fn enable_encryption(&mut self, secret: &[u8; 16]) {
        let mut decrypt = Cfb8::new(secret, secret);
        // Bytes already read past the last packet were sent encrypted.
        decrypt.decrypt(&mut self.buffer);
        self.decrypt = Some(decrypt);
        self.encrypt = Some(Cfb8::new(secret, secret));
    }

    /// 26.4's `applyConnectionOptions` (`horizon_protocol::login_client`): what arrives is decrypted from
    /// now on, `response` goes out as before, then what is sent is compressed and encrypted too.
    pub fn apply_options(
        &mut self,
        options: u8,
        compression: Option<i32>,
        keys: Option<&SessionKeys>,
        response: &[u8],
    ) -> Result<(), String> {
        let missing = |what: &str| format!("Protocol error: {what}");
        let compression = if options & OPTION_COMPRESSION != 0 {
            Some(
                compression
                    .ok_or_else(|| missing("compression was enabled without a threshold"))?,
            )
        } else {
            None
        };
        let ciphers = if options & OPTION_ENCRYPTION != 0 {
            let keys =
                keys.ok_or_else(|| missing("encryption was enabled before the key exchange"))?;
            let (inbound, outbound) = keys.stream_keys(Side::B);
            let (server_to_client, client_to_server) = keys.iv_pair();
            Some((
                Cfb8::new(&inbound, &server_to_client),
                Cfb8::new(&outbound, &client_to_server),
            ))
        } else {
            None
        };
        let encrypt = ciphers.map(|(mut decrypt, encrypt)| {
            // Bytes already read past the last packet were sent encrypted.
            decrypt.decrypt(&mut self.buffer);
            self.decrypt = Some(decrypt);
            encrypt
        });
        self.send(response)?;
        if let Some(threshold) = compression {
            self.set_compression(threshold);
        }
        if let Some(cipher) = encrypt {
            self.encrypt = Some(cipher);
        }
        Ok(())
    }

    /// Send one packet body (VarInt id + payload).
    pub fn send(&mut self, body: &[u8]) -> Result<(), String> {
        if self.eagler {
            return self.ws()?.send(body);
        }
        // The memory connection's frames are an 8-byte length and the body
        // (`Framing::Memory`): no VarInt, compression or encryption.
        if let Io::Local(pipe) = &mut self.io {
            use std::io::Write;
            crate::local::note_activity();
            return pipe
                .write_all(&(body.len() as u64).to_le_bytes())
                .and_then(|()| pipe.write_all(body))
                .map_err(|_| "Disconnected".to_owned());
        }
        let contents = frame::contents(body, self.threshold).map_err(|e| e.to_string())?;
        let mut framed = frame::prefixed(&contents);
        if let Some(cipher) = &mut self.encrypt {
            cipher.encrypt(&mut framed);
        }
        match &mut self.io {
            Io::Ws(ws) => ws.send(&framed),
            Io::Local(_) => unreachable!("sent above"),
        }
    }

    fn ws(&mut self) -> Result<&mut WsStream, String> {
        match &mut self.io {
            Io::Ws(ws) => Ok(ws),
            Io::Local(_) => Err("not a WebSocket".to_owned()),
        }
    }

    /// Wait for a whole packet: (id, payload). `timeout_ms` bounds each wait
    /// for more bytes.
    pub async fn recv(&mut self, timeout_ms: Option<i32>) -> Result<(i32, Vec<u8>), RecvError> {
        let protocol = |e: horizon_protocol::Error| RecvError::Protocol(e.to_string());
        loop {
            if self.eagler {
                let message = self.read_message(timeout_ms).await?;
                let Message::Binary(body) = message else {
                    continue;
                };
                // The plugin's own messages (skins, voice, its pause menu)
                // start with 0xEE, which no game packet id does.
                if body.first() == Some(&eagler::PLUGIN_MESSAGE) {
                    crate::eagler::plugin_messages(&body[1..]);
                    continue;
                }
                if body.is_empty() {
                    continue;
                }
                let mut reader = Reader::new(&body);
                let id = reader.varint().map_err(protocol)?;
                let start = reader.position();
                return Ok((id, body[start..].to_vec()));
            }
            let frame = if matches!(self.io, Io::Local(_)) {
                split_memory_frame(&mut self.buffer)
            } else {
                match split_frame(&mut self.buffer).map_err(protocol)? {
                    Some(contents) => Some(
                        frame_body(contents, self.threshold, &mut self.inflater)
                            .map_err(protocol)?,
                    ),
                    None => None,
                }
            };
            if let Some(body) = frame {
                if body.is_empty() {
                    // A frame with no packet in it: skipped, as vanilla does.
                    continue;
                }
                let mut reader = Reader::new(&body);
                let id = reader.varint().map_err(protocol)?;
                let start = reader.position();
                return Ok((id, body[start..].to_vec()));
            }
            let mut chunk = match &mut self.io {
                Io::Ws(ws) => match ws.read(timeout_ms).await {
                    Ok(chunk) => chunk,
                    Err(WsError::Closed { code, reason }) => {
                        return Err(RecvError::Closed(closed(code, reason)));
                    }
                    Err(WsError::Timeout) => return Err(RecvError::Timeout),
                },
                Io::Local(pipe) => {
                    use std::io::Read;
                    let mut chunk = vec![0; 64 << 10];
                    match pipe.read(&mut chunk) {
                        Ok(0) => return Err(RecvError::Closed("Disconnected".to_owned())),
                        Ok(n) => {
                            crate::local::note_activity();
                            chunk.truncate(n);
                            chunk
                        }
                        // Nothing yet: the next pump looks again.
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            crate::local::YieldOnce::default().await;
                            return Err(RecvError::Timeout);
                        }
                        Err(e) => return Err(RecvError::Closed(e.to_string())),
                    }
                }
            };
            if let Some(cipher) = &mut self.decrypt {
                cipher.decrypt(&mut chunk);
            }
            self.buffer.extend_from_slice(&chunk);
        }
    }
}

impl Connection {
    /// The next WebSocket message, text or binary.
    pub async fn read_message(&mut self, timeout_ms: Option<i32>) -> Result<Message, RecvError> {
        let ws = self.ws().map_err(RecvError::Closed)?;
        match ws.read_message(timeout_ms).await {
            Ok(message) => Ok(message),
            Err(WsError::Closed { code, reason }) => Err(RecvError::Closed(closed(code, reason))),
            Err(WsError::Timeout) => Err(RecvError::Timeout),
        }
    }

    /// Send a text message (the plugin's MOTD query).
    pub fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.ws()?.send_text(text)
    }
}

/// Ask a server for its status (ServerStatusPinger), as `horizon_client::net::ping`
/// does natively: the status JSON and the round trip time in milliseconds.
pub async fn ping(address: &str, timeout: Duration) -> Result<(serde_json::Value, u128), String> {
    let target = Target::parse(address).ok_or("Invalid address")?;
    let (host, port) = (target.host.clone(), target.port);
    let timeout_ms = i32::try_from(timeout.as_millis()).unwrap_or(i32::MAX);
    let mut connection = Connection::connect_target(&target).await?;
    if connection.is_eagler() {
        return crate::eagler::ping(&mut connection, timeout_ms).await;
    }
    connection.send(
        &handshake::Serverbound::Intention(handshake::Intention {
            protocol: PROTOCOL_VERSION,
            host: host.clone(),
            port,
            intent: handshake::STATUS,
        })
        .encode(),
    )?;
    connection.send(&status::Serverbound::StatusRequest(Empty).encode())?;
    let (id, payload) = connection
        .recv(Some(timeout_ms))
        .await
        .map_err(|e| e.to_string())?;
    let json = match status::Clientbound::decode(id, &payload).map_err(|e| e.to_string())? {
        status::Clientbound::StatusResponse(response) => {
            serde_json::from_str(&response.json).map_err(|e| e.to_string())?
        }
        _ => return Err("unexpected status reply".into()),
    };
    let start = Instant::now();
    connection.send(&status::Serverbound::PingRequest(status::Ping { time: 1 }).encode())?;
    connection
        .recv(Some(timeout_ms))
        .await
        .map_err(|e| e.to_string())?;
    Ok((json, start.elapsed().as_millis()))
}
