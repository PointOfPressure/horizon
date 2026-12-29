//! `horizon-web-proxy`: see the library docs. Run it beside the browser page:
//!
//! ```text
//! horizon-web-proxy [--listen ADDR] [--allow-origin ORIGIN]... [--allow-target HOST[:PORT]]...
//!                   [--max-connections N] [--admin ADDR | --no-admin] [--stopped]
//! ```

use std::{
    net::{SocketAddr, TcpListener},
    process::ExitCode,
};

use horizon_web_proxy::{Config, admin::serve_admin, control::Relay};

const HELP: &str = "\
horizon-web-proxy: lets the Horizon browser client reach Minecraft servers
Usage: horizon-web-proxy [--listen ADDR] [--allow-origin ORIGIN]...
                         [--allow-target HOST[:PORT]]... [--max-connections N]
                         [--admin ADDR | --no-admin] [--stopped]
  --listen ADDR          Where to listen (default 127.0.0.1:25580). Listening beyond this
                         machine needs --allow-target.
  --allow-origin ORIGIN  Serve only pages from this origin (and localhost pages), for example
                         https://me.example; repeatable. `null` is a page opened from a file.
                         Without it any page is served.
  --allow-target HOST    Serve only these Minecraft servers (HOST or HOST:PORT); repeatable.
                         Without it any server can be reached.
  --max-connections N    Pages relayed at once (default 250).
  --admin ADDR           Where the control panel listens (default 127.0.0.1:25581). Open
                         http://ADDR/ in a browser to start and stop the relay, change its
                         port, and see who is connected and how much data moved. It has no
                         password, so it must be an address on this machine.
  --no-admin             Run without the control panel.
  --stopped              Start with the relay stopped (start it from the panel).
The page asks for ws://ADDR/connect?host=HOST&port=PORT. The proxy copies bytes between that
WebSocket and a TCP connection to the server; Minecraft's protocol, compression and encryption
stay between the page and the server.
";

fn main() -> ExitCode {
    let mut listen: SocketAddr = ([127, 0, 0, 1], 25580).into();
    let mut admin: Option<SocketAddr> = Some(([127, 0, 0, 1], 25581).into());
    let mut stopped = false;
    let mut config = Config::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or_else(|| format!("{name} needs a value"));
        let parsed: Result<(), String> = match arg.as_str() {
            "--listen" => value("--listen").and_then(|v| {
                v.parse()
                    .map(|a| listen = a)
                    .map_err(|e| format!("--listen {v}: {e}"))
            }),
            "--allow-origin" => value("--allow-origin").map(|v| config.allow_origins.push(v)),
            "--allow-target" => value("--allow-target").map(|v| config.allow_targets.push(v)),
            "--max-connections" => value("--max-connections").and_then(|v| {
                v.parse()
                    .map(|n| config.max_connections = n)
                    .map_err(|e| format!("--max-connections {v}: {e}"))
            }),
            "--admin" => value("--admin").and_then(|v| {
                let addr: SocketAddr = v.parse().map_err(|e| format!("--admin {v}: {e}"))?;
                if !addr.ip().is_loopback() {
                    return Err(format!(
                        "--admin {v}: the panel has no password, so it must be on this machine (127.0.0.1)"
                    ));
                }
                admin = Some(addr);
                Ok(())
            }),
            "--no-admin" => {
                admin = None;
                Ok(())
            }
            "--stopped" => {
                stopped = true;
                Ok(())
            }
            "-h" | "--help" => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            other => Err(format!("unrecognized argument: {other}")),
        };
        if let Err(e) = parsed {
            eprintln!("horizon-web-proxy: error: {e}\n\n{HELP}");
            return ExitCode::from(2);
        }
    }
    if stopped && admin.is_none() {
        eprintln!("horizon-web-proxy: error: --stopped needs the control panel to start it");
        return ExitCode::from(2);
    }
    let description = format!(
        "{}; {}",
        if config.allow_origins.is_empty() {
            "any page".to_owned()
        } else {
            format!(
                "pages from localhost and {}",
                config.allow_origins.join(", ")
            )
        },
        if config.allow_targets.is_empty() {
            "any server".to_owned()
        } else {
            format!("servers {}", config.allow_targets.join(", "))
        }
    );
    let panel = admin.and_then(|addr| match TcpListener::bind(addr) {
        Ok(listener) => Some((addr, listener)),
        Err(e) => {
            eprintln!("horizon-web-proxy: cannot open the control panel on {addr}: {e}");
            None
        }
    });
    config.panel = panel.as_ref().and_then(|(_, l)| l.local_addr().ok());
    let relay = match Relay::new(listen, config) {
        Ok(relay) => relay,
        Err(e) => {
            eprintln!("horizon-web-proxy: error: {e}");
            return ExitCode::from(2);
        }
    };
    if !stopped {
        match relay.start() {
            Ok(()) => {
                eprintln!("horizon-web-proxy: listening on ws://{listen}/connect ({description})")
            }
            Err(e) => {
                eprintln!("horizon-web-proxy: {e}");
                // With the panel up, the port can be changed there.
                if panel.is_none() {
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    match panel {
        Some((addr, listener)) => {
            eprintln!("horizon-web-proxy: control panel at http://{addr}/");
            serve_admin(listener, relay);
        }
        None => loop {
            // Without a panel the relay thread is the program.
            std::thread::park();
        },
    }
    ExitCode::SUCCESS
}
