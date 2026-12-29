//! The control panel: a small web page, served by the proxy itself on its own
//! address, in the launcher's look. It starts and stops the relay, changes the
//! address, port and rules, and shows who is connected, to which servers, and
//! how much data moved.
//!
//! It has no password, so it is strict: it listens on this machine only, answers
//! only requests addressed to a loopback name (which stops DNS rebinding), and
//! changes things only for requests from its own page (which stops other sites
//! from pressing its buttons).

use std::{
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    sync::Arc,
    time::Duration,
};

use crate::{
    Config,
    control::Relay,
    percent_decode,
    stats::{Snapshot, unix_now},
    ws,
};

const INDEX: &str = include_str!("panel/index.html");
const CSS: &str = include_str!("panel/panel.css");
const JS: &str = include_str!("panel/panel.js");
const TOKENS: &str = include_str!("../../horizon-theme/tokens.css");
const FONTS: [(&str, &[u8]); 6] = [
    (
        "PixelifySans-Medium.ttf",
        include_bytes!("../../horizon-theme/fonts/PixelifySans-Medium.ttf"),
    ),
    (
        "PixelifySans-SemiBold.ttf",
        include_bytes!("../../horizon-theme/fonts/PixelifySans-SemiBold.ttf"),
    ),
    (
        "PixelifySans-Bold.ttf",
        include_bytes!("../../horizon-theme/fonts/PixelifySans-Bold.ttf"),
    ),
    (
        "Geist-Regular.ttf",
        include_bytes!("../../horizon-theme/fonts/Geist-Regular.ttf"),
    ),
    (
        "Geist-Medium.ttf",
        include_bytes!("../../horizon-theme/fonts/Geist-Medium.ttf"),
    ),
    (
        "GeistMono-Regular.ttf",
        include_bytes!("../../horizon-theme/fonts/GeistMono-Regular.ttf"),
    ),
];

/// The largest request body (a settings form) read.
const MAX_BODY: usize = 8 * 1024;
/// The most entries in the origin and target lists.
const MAX_LIST: usize = 100;

/// Serve the panel on `listener` until it fails; each request gets a thread.
pub fn serve_admin(listener: TcpListener, relay: Arc<Relay>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let relay = relay.clone();
        let _ = std::thread::Builder::new()
            .name("horizon-web-proxy-panel".into())
            .spawn(move || handle(stream, &relay));
    }
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    kind: &str,
    cache: &str,
    body: &[u8],
) {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
         Cache-Control: {cache}\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; \
         font-src 'self'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'; \
         base-uri 'none'; form-action 'none'\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn text(stream: &mut TcpStream, status: u16, reason: &str) {
    respond(
        stream,
        status,
        reason,
        "text/plain; charset=utf-8",
        "no-store",
        reason.as_bytes(),
    );
}

/// Whether a `Host` header names this machine (so a page from another site
/// whose name was re-pointed here cannot talk to the panel).
fn host_is_local(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().map(|h| format!("[{h}]")),
        None => host.split(':').next().map(str::to_owned),
    };
    matches!(name.as_deref(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn handle(mut stream: TcpStream, relay: &Relay) {
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
    let Ok(request) = ws::read_request(&mut stream) else {
        return text(&mut stream, 400, "Bad Request");
    };
    let host = request.header("host").unwrap_or("");
    if !host_is_local(host) {
        return text(&mut stream, 403, "Forbidden");
    }
    let (path, _) = request
        .target
        .split_once('?')
        .unwrap_or((request.target.as_str(), ""));
    match request.method.as_str() {
        "GET" => get(&mut stream, relay, path),
        "POST" => {
            // Only the panel's own page may press buttons.
            if request.header("origin") != Some(format!("http://{host}").as_str()) {
                return text(&mut stream, 403, "Forbidden");
            }
            let length = request
                .header("content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            if length > MAX_BODY {
                return text(&mut stream, 413, "Payload Too Large");
            }
            let mut body = vec![0u8; length];
            if stream.read_exact(&mut body).is_err() {
                return text(&mut stream, 400, "Bad Request");
            }
            let form = String::from_utf8_lossy(&body).into_owned();
            post(&mut stream, relay, path, &form);
        }
        _ => text(&mut stream, 405, "Method Not Allowed"),
    }
}

fn get(stream: &mut TcpStream, relay: &Relay, path: &str) {
    let page = "text/html; charset=utf-8";
    match path {
        "/" | "/index.html" => respond(stream, 200, "OK", page, "no-store", INDEX.as_bytes()),
        "/panel.css" => respond(
            stream,
            200,
            "OK",
            "text/css; charset=utf-8",
            "no-store",
            CSS.as_bytes(),
        ),
        "/tokens.css" => respond(
            stream,
            200,
            "OK",
            "text/css; charset=utf-8",
            "no-store",
            TOKENS.as_bytes(),
        ),
        "/panel.js" => respond(
            stream,
            200,
            "OK",
            "text/javascript; charset=utf-8",
            "no-store",
            JS.as_bytes(),
        ),
        "/api/state" => json(stream, &state_json(relay, None)),
        _ => match path
            .strip_prefix("/fonts/")
            .and_then(|name| FONTS.iter().find(|(n, _)| *n == name))
        {
            Some((_, bytes)) => respond(
                stream,
                200,
                "OK",
                "font/ttf",
                "public, max-age=86400",
                bytes,
            ),
            None => text(stream, 404, "Not Found"),
        },
    }
}

fn post(stream: &mut TcpStream, relay: &Relay, path: &str, form: &str) {
    let fields = parse_form(form);
    let field = |name: &str| {
        fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    let outcome: Result<(), String> = match path {
        "/api/start" => relay.start(),
        "/api/stop" => {
            relay.stop();
            Ok(())
        }
        "/api/settings" => settings(relay, field),
        "/api/disconnect" => match field("id").and_then(|v| v.parse::<u64>().ok()) {
            Some(id) => {
                relay.shared.stats.disconnect(id);
                Ok(())
            }
            None => Err("no connection given".to_owned()),
        },
        "/api/reset" => {
            relay.shared.stats.reset();
            Ok(())
        }
        _ => return text(stream, 404, "Not Found"),
    };
    let error = outcome.err();
    json(stream, &state_json(relay, error.as_deref()));
}

fn parse_form(form: &str) -> Vec<(String, String)> {
    form.split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            Some((percent_decode(k)?, percent_decode(v)?))
        })
        .collect()
}

/// Entries separated by commas, spaces or lines.
fn parse_list(value: &str) -> Result<Vec<String>, String> {
    let items: Vec<String> = value
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if items.len() > MAX_LIST || items.iter().any(|i| i.len() > 253) {
        return Err("a list is too long".to_owned());
    }
    Ok(items)
}

fn settings<'a>(relay: &Relay, field: impl Fn(&str) -> Option<&'a str>) -> Result<(), String> {
    let current = relay.status();
    let address = field("address")
        .map(str::trim)
        .unwrap_or_default()
        .parse::<IpAddr>()
        .map_err(|_| "The address must be an IP address such as 127.0.0.1".to_owned())?;
    let port = field("port")
        .and_then(|p| p.trim().parse::<u16>().ok())
        .filter(|p| *p != 0)
        .ok_or("The port must be a number from 1 to 65535")?;
    let max_connections = field("max")
        .and_then(|m| m.trim().parse::<usize>().ok())
        .filter(|m| (1..=10_000).contains(m))
        .ok_or("The connection limit must be a number from 1 to 10000")?;
    let config = Config {
        allow_origins: parse_list(field("origins").unwrap_or(""))?,
        allow_targets: parse_list(field("targets").unwrap_or(""))?,
        max_connections,
        ..(*current.config).clone()
    };
    relay.apply(SocketAddr::new(address, port), config)
}

fn json(stream: &mut TcpStream, body: &str) {
    respond(
        stream,
        200,
        "OK",
        "application/json; charset=utf-8",
        "no-store",
        body.as_bytes(),
    );
}

/// A JSON string.
fn q(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn list(items: &[String]) -> String {
    format!(
        "[{}]",
        items.iter().map(|i| q(i)).collect::<Vec<_>>().join(",")
    )
}

/// Everything the panel draws, as JSON.
pub fn state_json(relay: &Relay, error: Option<&str>) -> String {
    let status = relay.status();
    let Snapshot {
        uptime,
        active,
        users_active,
        users_total,
        relayed,
        refused,
        failed,
        up,
        down,
        sessions,
        targets,
        recent,
    } = relay.shared.stats.snapshot();
    let sessions = sessions
        .iter()
        .map(|s| {
            format!(
                "{{\"id\":{},\"peer\":{},\"origin\":{},\"target\":{},\"since\":{},\"seconds\":{},\"up\":{},\"down\":{}}}",
                s.id,
                q(&s.peer),
                q(&s.origin),
                q(&s.target()),
                s.since,
                s.seconds,
                s.up,
                s.down
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let targets = targets
        .iter()
        .map(|t| {
            format!(
                "{{\"target\":{},\"connections\":{},\"active\":{},\"up\":{},\"down\":{},\"last\":{}}}",
                q(&t.target),
                t.connections,
                t.active,
                t.up,
                t.down,
                t.last
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let recent = recent
        .iter()
        .map(|r| {
            format!(
                "{{\"time\":{},\"peer\":{},\"target\":{},\"outcome\":{},\"detail\":{},\"seconds\":{},\"up\":{},\"down\":{}}}",
                r.time,
                q(&r.peer),
                q(&r.target),
                q(r.outcome.name()),
                q(&r.detail),
                r.seconds,
                r.up,
                r.down
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"error\":{},\"running\":{},\"now\":{},\"since\":{},\"uptime\":{},\
         \"settings\":{{\"address\":{},\"port\":{},\"max\":{},\"origins\":{},\"targets\":{}}},\
         \"active\":{active},\"usersActive\":{users_active},\"usersTotal\":{users_total},\
         \"relayed\":{relayed},\"refused\":{refused},\"failed\":{failed},\"up\":{up},\"down\":{down},\
         \"sessions\":[{sessions}],\"targets\":[{targets}],\"recent\":[{recent}]}}",
        error.map_or_else(|| "null".to_owned(), q),
        status.running,
        unix_now(),
        status
            .since
            .map_or_else(|| "null".to_owned(), |s| s.to_string()),
        uptime,
        q(&status.listen.ip().to_string()),
        status.listen.port(),
        status.config.max_connections,
        list(&status.config.allow_origins),
        list(&status.config.allow_targets),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_strings_are_escaped() {
        assert_eq!(q("a\"b\\c\nd\u{1}"), "\"a\\\"b\\\\c\\nd\\u0001\"");
    }

    #[test]
    fn only_loopback_hosts_are_local() {
        for ok in ["localhost:25581", "127.0.0.1:1", "[::1]:25581", "localhost"] {
            assert!(host_is_local(ok), "{ok}");
        }
        for bad in [
            "evil.example",
            "localhost.evil.example:80",
            "10.0.0.1:25581",
            "",
        ] {
            assert!(!host_is_local(bad), "{bad}");
        }
    }

    #[test]
    fn lists_split_on_commas_and_whitespace() {
        assert_eq!(
            parse_list("a.example, b.example:25565\nnull").unwrap(),
            ["a.example", "b.example:25565", "null"]
        );
        assert!(parse_list(&"x ".repeat(101)).is_err());
    }
}
