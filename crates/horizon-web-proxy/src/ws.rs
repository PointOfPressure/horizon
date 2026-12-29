//! The part of WebSocket (RFC 6455) a byte relay needs: the opening handshake
//! on the server side, and reading and writing frames.
//!
//! Browsers send masked frames and expect unmasked ones. Messages are binary;
//! text messages, extensions and subprotocols are refused.

use std::{
    collections::HashMap,
    io::{self, Read, Write},
};

use base64::Engine;
use sha1::{Digest, Sha1};

const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
/// The longest request head accepted.
const MAX_HEAD: usize = 8 * 1024;

/// `Sec-WebSocket-Accept` for a client's `Sec-WebSocket-Key`.
pub fn accept_key(key: &str) -> String {
    let mut sha = Sha1::new();
    sha.update(key.trim().as_bytes());
    sha.update(GUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sha.finalize())
}

/// A parsed HTTP request head.
#[derive(Debug)]
pub struct Request {
    pub method: String,
    /// The request target, path and query.
    pub target: String,
    /// Header names in lower case.
    pub headers: HashMap<String, String>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

/// Read a request head (up to the blank line) byte by byte, so that nothing
/// after it is consumed.
pub fn read_request(stream: &mut impl Read) -> io::Result<Request> {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= MAX_HEAD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too long",
            ));
        }
        if stream.read(&mut byte)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "closed before the request ended",
            ));
        }
        head.push(byte[0]);
    }
    parse_request(&head)
}

fn parse_request(head: &[u8]) -> io::Result<Request> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_owned());
    let text = std::str::from_utf8(head).map_err(|_| bad("request is not text"))?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_owned();
    let target = first
        .next()
        .ok_or_else(|| bad("no request target"))?
        .to_owned();
    if first.next() != Some("HTTP/1.1") {
        return Err(bad("not HTTP/1.1"));
    }
    let mut headers = HashMap::new();
    for line in lines.filter(|l| !l.is_empty()) {
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| bad("malformed header"))?;
        headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
    }
    Ok(Request {
        method,
        target,
        headers,
    })
}

/// Why a request is not a WebSocket upgrade, or the client's key.
pub fn upgrade_key(request: &Request) -> Result<&str, &'static str> {
    let has_token = |name: &str, token: &str| {
        request
            .header(name)
            .is_some_and(|v| v.split(',').any(|t| t.trim().eq_ignore_ascii_case(token)))
    };
    if request.method != "GET" {
        return Err("not a GET request");
    }
    if !has_token("connection", "upgrade") || !has_token("upgrade", "websocket") {
        return Err("not a WebSocket upgrade");
    }
    if request.header("sec-websocket-version") != Some("13") {
        return Err("WebSocket version 13 required");
    }
    request
        .header("sec-websocket-key")
        .filter(|k| !k.is_empty())
        .ok_or("no Sec-WebSocket-Key")
}

/// The `101 Switching Protocols` reply.
pub fn handshake_response(key: &str) -> String {
    format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        accept_key(key)
    )
}

/// A plain HTTP error reply, for a request that is not served.
pub fn http_error(status: u16, reason: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// What the other end sent.
#[derive(Debug, PartialEq, Eq)]
pub enum Message {
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close { code: u16, reason: String },
}

/// Reads client messages, putting fragments together.
#[derive(Default)]
pub struct Reader {
    partial: Vec<u8>,
    started: bool,
}

const OP_CONTINUE: u8 = 0;
const OP_TEXT: u8 = 1;
const OP_BINARY: u8 = 2;
const OP_CLOSE: u8 = 8;
const OP_PING: u8 = 9;
const OP_PONG: u8 = 10;

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned())
}

impl Reader {
    /// The next message; a binary message is at most `max` bytes.
    pub fn read(&mut self, stream: &mut impl Read, max: usize) -> io::Result<Message> {
        loop {
            let mut head = [0u8; 2];
            stream.read_exact(&mut head)?;
            let fin = head[0] & 0x80 != 0;
            if head[0] & 0x70 != 0 {
                return Err(invalid("reserved bits set"));
            }
            let op = head[0] & 0x0f;
            if head[1] & 0x80 == 0 {
                return Err(invalid("client frame not masked"));
            }
            let mut len = u64::from(head[1] & 0x7f);
            if len == 126 {
                let mut b = [0u8; 2];
                stream.read_exact(&mut b)?;
                len = u64::from(u16::from_be_bytes(b));
            } else if len == 127 {
                let mut b = [0u8; 8];
                stream.read_exact(&mut b)?;
                len = u64::from_be_bytes(b);
                if len >> 63 != 0 {
                    return Err(invalid("frame length out of range"));
                }
            }
            let control = op & 8 != 0;
            if control && (!fin || len > 125) {
                return Err(invalid("bad control frame"));
            }
            if len > max as u64 || self.partial.len() as u64 + len > max as u64 {
                return Err(invalid("message too large"));
            }
            let mut mask = [0u8; 4];
            stream.read_exact(&mut mask)?;
            let mut payload = vec![0u8; len as usize];
            stream.read_exact(&mut payload)?;
            for (i, byte) in payload.iter_mut().enumerate() {
                *byte ^= mask[i % 4];
            }
            match op {
                OP_CONTINUE => {
                    if !self.started {
                        return Err(invalid("continuation without a message"));
                    }
                    self.partial.extend_from_slice(&payload);
                }
                OP_BINARY => {
                    if self.started {
                        return Err(invalid("new message inside a fragmented one"));
                    }
                    self.started = true;
                    self.partial = payload;
                }
                OP_TEXT => return Err(invalid("text messages are not accepted")),
                OP_CLOSE => {
                    let code = payload
                        .get(..2)
                        .map_or(1005, |c| u16::from_be_bytes([c[0], c[1]]));
                    let reason = String::from_utf8_lossy(payload.get(2..).unwrap_or(&[]));
                    return Ok(Message::Close {
                        code,
                        reason: reason.into_owned(),
                    });
                }
                OP_PING => return Ok(Message::Ping(payload)),
                OP_PONG => return Ok(Message::Pong),
                _ => return Err(invalid("unknown opcode")),
            }
            if !control && fin {
                self.started = false;
                return Ok(Message::Binary(std::mem::take(&mut self.partial)));
            }
        }
    }
}

/// One unmasked, unfragmented frame, as a server sends it.
pub fn frame(op: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | op);
    match payload.len() {
        n if n < 126 => out.push(n as u8),
        n if n <= 0xffff => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

pub fn binary(payload: &[u8]) -> Vec<u8> {
    frame(OP_BINARY, payload)
}

pub fn pong(payload: &[u8]) -> Vec<u8> {
    frame(OP_PONG, payload)
}

/// A close frame; the reason is cut to fit a control frame.
pub fn close(code: u16, reason: &str) -> Vec<u8> {
    let mut end = reason.len().min(123);
    while !reason.is_char_boundary(end) {
        end -= 1;
    }
    let mut payload = code.to_be_bytes().to_vec();
    payload.extend_from_slice(&reason.as_bytes()[..end]);
    frame(OP_CLOSE, &payload)
}

pub fn write_all(stream: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    stream.write_all(bytes)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client frame: masked, as browsers send them.
    pub(crate) fn client_frame(op: u8, fin: bool, payload: &[u8]) -> Vec<u8> {
        let mask = [0x37, 0xfa, 0x21, 0x3d];
        let mut out = vec![if fin { 0x80 } else { 0 } | op];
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

    fn read_all(bytes: &[u8], max: usize) -> Vec<io::Result<Message>> {
        let mut cursor = io::Cursor::new(bytes.to_vec());
        let mut reader = Reader::default();
        let mut out = Vec::new();
        while (cursor.position() as usize) < bytes.len() {
            let message = reader.read(&mut cursor, max);
            let failed = message.is_err();
            out.push(message);
            if failed {
                break;
            }
        }
        out
    }

    #[test]
    fn accept_key_matches_the_rfc_example() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn a_browser_upgrade_request_is_recognised() {
        let head = b"GET /connect?host=a&port=1 HTTP/1.1\r\nHost: localhost:25580\r\nUpgrade: websocket\r\nConnection: keep-alive, Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nOrigin: http://localhost:8000\r\n\r\n";
        let request = read_request(&mut io::Cursor::new(head.to_vec())).unwrap();
        assert_eq!(request.target, "/connect?host=a&port=1");
        assert_eq!(request.header("origin"), Some("http://localhost:8000"));
        assert_eq!(upgrade_key(&request), Ok("dGhlIHNhbXBsZSBub25jZQ=="));
        assert!(
            handshake_response("dGhlIHNhbXBsZSBub25jZQ==")
                .contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
        );
        let plain = b"GET / HTTP/1.1\r\nHost: x\r\n\r\n";
        let request = read_request(&mut io::Cursor::new(plain.to_vec())).unwrap();
        assert_eq!(upgrade_key(&request), Err("not a WebSocket upgrade"));
    }

    #[test]
    fn requests_that_are_not_http_are_refused() {
        for head in [
            &b"GET / HTTP/1.0\r\n\r\n"[..],
            b"\x16\x03\x01\r\n\r\n",
            b"GET\r\n\r\n",
            b"GET / HTTP/1.1\r\nbroken header\r\n\r\n",
        ] {
            assert!(read_request(&mut io::Cursor::new(head.to_vec())).is_err());
        }
        let long = vec![b'a'; MAX_HEAD + 1];
        assert!(read_request(&mut io::Cursor::new(long)).is_err());
        assert!(read_request(&mut io::Cursor::new(b"GET / HTTP/1.1\r\n".to_vec())).is_err());
    }

    #[test]
    fn binary_messages_of_every_length_class_are_read() {
        for len in [0usize, 5, 125, 126, 300, 65535, 65536, 70000] {
            let payload: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let wire = client_frame(OP_BINARY, true, &payload);
            let got = read_all(&wire, 1 << 20);
            assert_eq!(got.len(), 1, "{len}");
            assert_eq!(got[0].as_ref().unwrap(), &Message::Binary(payload));
        }
    }

    #[test]
    fn fragments_join_and_control_frames_may_come_between() {
        let mut wire = client_frame(OP_BINARY, false, b"abc");
        wire.extend(client_frame(OP_PING, true, b"p"));
        wire.extend(client_frame(OP_CONTINUE, false, b"def"));
        wire.extend(client_frame(OP_CONTINUE, true, b"g"));
        wire.extend(client_frame(OP_BINARY, true, b"next"));
        let got: Vec<_> = read_all(&wire, 1024)
            .into_iter()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            got,
            [
                Message::Ping(b"p".to_vec()),
                Message::Binary(b"abcdefg".to_vec()),
                Message::Binary(b"next".to_vec()),
            ]
        );
    }

    #[test]
    fn close_frames_carry_a_code_and_reason() {
        let mut payload = 1001u16.to_be_bytes().to_vec();
        payload.extend_from_slice(b"going away");
        let got = read_all(&client_frame(OP_CLOSE, true, &payload), 1024);
        assert_eq!(
            got[0].as_ref().unwrap(),
            &Message::Close {
                code: 1001,
                reason: "going away".into()
            }
        );
        let empty = read_all(&client_frame(OP_CLOSE, true, b""), 1024);
        assert_eq!(
            empty[0].as_ref().unwrap(),
            &Message::Close {
                code: 1005,
                reason: String::new()
            }
        );
    }

    #[test]
    fn malformed_frames_are_errors() {
        let unmasked = [0x82, 0x01, 0x00];
        assert!(read_all(&unmasked, 1024)[0].is_err());
        assert!(read_all(&client_frame(OP_TEXT, true, b"hi"), 1024)[0].is_err());
        assert!(read_all(&client_frame(OP_CONTINUE, true, b"x"), 1024)[0].is_err());
        assert!(read_all(&client_frame(OP_PING, false, b"x"), 1024)[0].is_err());
        assert!(read_all(&client_frame(OP_PING, true, &[0; 126]), 1024)[0].is_err());
        assert!(read_all(&client_frame(OP_BINARY, true, &[0; 2000]), 1024)[0].is_err());
        let mut reserved = client_frame(OP_BINARY, true, b"x");
        reserved[0] |= 0x40;
        assert!(read_all(&reserved, 1024)[0].is_err());
        let mut two_starts = client_frame(OP_BINARY, false, b"a");
        two_starts.extend(client_frame(OP_BINARY, true, b"b"));
        assert!(read_all(&two_starts, 1024).last().unwrap().is_err());
        assert!(read_all(&client_frame(11, true, b""), 1024)[0].is_err());
    }

    #[test]
    fn server_frames_are_unmasked_with_the_right_length_field() {
        assert_eq!(binary(b"hi"), [0x82, 2, b'h', b'i']);
        let f = binary(&[7; 300]);
        assert_eq!(&f[..4], [0x82, 126, 1, 44]);
        assert_eq!(f.len(), 4 + 300);
        let f = binary(&vec![7; 70000]);
        assert_eq!(&f[..2], [0x82, 127]);
        assert_eq!(f.len(), 10 + 70000);
        let c = close(4001, "Connection refused");
        assert_eq!(&c[..4], [0x88, 20, 0x0f, 0xa1]);
        assert_eq!(&c[4..], b"Connection refused");
        // A long multi-byte reason is cut on a character boundary.
        let long = "é".repeat(100);
        let c = close(1000, &long);
        assert!(c.len() <= 2 + 125);
        assert!(std::str::from_utf8(&c[4..]).is_ok());
    }
}
