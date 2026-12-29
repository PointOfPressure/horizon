#!/usr/bin/env python3
"""Pack horizon-web-proxy as a standalone folder and zip you can hand to someone.

    python3 tools/package-proxy.py [--out DIR] [--no-check]

The proxy is Horizon's own code (no Minecraft files). The workspace crate borrows its
SRV lookup from horizon-protocol; the package carries that lookup (resolver.rs and
dns.rs) beside it, so the folder builds on its own with `cargo build --release`.
The result is checked by building and testing it, unless --no-check.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PROXY = os.path.join(ROOT, "crates", "horizon-web-proxy")
PROTOCOL = os.path.join(ROOT, "crates", "horizon-protocol", "src")
NAME = "horizon-web-proxy"

CARGO_TOML = """[package]
name = "horizon-web-proxy"
version = "0.1.0"
edition = "2024"
rust-version = "1.90"
description = "Relays a browser's WebSocket to a Minecraft server's TCP port, byte for byte, so the Horizon browser client can join Java Edition servers"

[dependencies]
# The WebSocket handshake (RFC 6455): Sec-WebSocket-Accept.
sha1 = "0.10"
base64 = "0.22"
# The DNS query id of the SRV lookup.
getrandom = "0.3"

# The name servers of Windows' network adapters, for Minecraft SRV redirects.
[target.'cfg(windows)'.dependencies]
ipconfig = "0.3.4"

[profile.release]
lto = "thin"
strip = true
"""

README = """# horizon-web-proxy

Lets the Horizon browser client (Voltan) reach Minecraft servers. A web page cannot open a
TCP connection, only a WebSocket; this program accepts a WebSocket at
`/connect?host=H&port=P`, opens a TCP connection to the Minecraft server `H:P` (looking up its
`_minecraft._tcp` SRV record, as the game does) and copies bytes both ways. It never reads
Minecraft packets: the protocol, compression and encryption stay between the page and the
server.

## Build

You need Rust 1.90 or newer (https://rustup.rs).

    cargo build --release

The program is `target/release/horizon-web-proxy` (one file, no other files needed).

## Run

On your own machine (any page may use it, including one opened from a file):

    ./horizon-web-proxy

To serve only some pages, name them (localhost pages are always served):

    ./horizon-web-proxy --allow-origin https://me.example

On a server other people's browsers reach, you must say which Minecraft servers it may reach
(it refuses to listen beyond this machine otherwise, so it cannot be used to reach servers
on your network):

    ./horizon-web-proxy --listen 0.0.0.0:25580 \\
        --allow-target mc.example.com:25565 \\
        --max-connections 250

Options:

    --listen ADDR          Where to listen (default 127.0.0.1:25580).
    --allow-origin ORIGIN  Serve only pages from this origin (and localhost pages), for example
                           https://me.example; repeatable. `null` is a page opened from a file.
                           Without it any page is served.
    --allow-target HOST    Serve only these Minecraft servers (HOST or HOST:PORT); repeatable.
    --max-connections N    Pages relayed at once (default 250).
    --admin ADDR           Where the control panel listens (default 127.0.0.1:25581).
    --no-admin             Run without the control panel.
    --stopped              Start with the relay stopped (start it from the panel).

## Control panel

Open http://127.0.0.1:25581/ in a browser on the same machine. In the launcher's look, it
starts and stops the relay, changes its address, port and rules, and shows who is connected,
which servers they reach, and how much data moved each way. It has no password, so it only
accepts requests from this machine; on a remote server, reach it through an SSH tunnel
(`ssh -L 25581:127.0.0.1:25581 you@server`).

Open the port (25580) in the server's firewall. In the game, open the **Relay** button, add
`ws://your-server:25580` and select it.

## Keep it running (systemd)

Save as `/etc/systemd/system/horizon-web-proxy.service`, edit the paths and flags, then
`systemctl enable --now horizon-web-proxy`:

    [Unit]
    Description=Horizon web proxy
    After=network-online.target

    [Service]
    ExecStart=/opt/horizon-web-proxy/horizon-web-proxy --listen 0.0.0.0:25580 --allow-target mc.example.com:25565
    Restart=on-failure
    DynamicUser=yes
    NoNewPrivileges=yes

    [Install]
    WantedBy=multi-user.target

## Security

The link between the page and the proxy is a plain `ws://` WebSocket unless you put a TLS
proxy (Caddy, nginx) in front and use `wss://`. Minecraft's own login encryption still passes
through it. Always set `--allow-target` on a public server. A page served over `https://`
needs a `wss://` relay (browsers block `ws://` from secure pages other than `localhost`).

## Tests

    cargo test
"""


def read(path):
    with open(path, encoding="utf-8") as f:
        return f.read()


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)


def standalone_resolver(text):
    """horizon-protocol's resolver with its own small error type."""
    text = text.replace(
        "use crate::{Error, Result};",
        """use std::fmt;

/// A lookup that failed, with the reason to show.
#[derive(Debug)]
pub struct Error(String);

impl Error {
    fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

type Result<T> = std::result::Result<T, Error>;""",
        1,
    )
    # The last test connects through horizon-protocol's Connection.
    marker = "    #[test]\n    fn literal_address_can_connect_without_dns"
    cut = text.find(marker)
    if cut < 0:
        sys.exit("resolver.rs changed: the last test was not found")
    return text[:cut].rstrip() + "\n}\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--out", default=os.path.join(ROOT, ".local", "share"))
    parser.add_argument("--no-check", action="store_true", help="skip the build and tests")
    args = parser.parse_args()

    folder = os.path.join(args.out, NAME)
    if os.path.isdir(folder):
        shutil.rmtree(folder)
    write(os.path.join(folder, "Cargo.toml"), CARGO_TOML)
    write(os.path.join(folder, "README.md"), README)
    write(os.path.join(folder, ".gitignore"), "/target\n")
    for source in ["main.rs", "ws.rs", "stats.rs", "control.rs"]:
        write(os.path.join(folder, "src", source), read(os.path.join(PROXY, "src", source)))
    # The control panel: its page, and the launcher's tokens and fonts it is drawn with
    # (the workspace crate reaches them in horizon-theme; the package carries copies).
    admin = read(os.path.join(PROXY, "src", "admin.rs"))
    if "../../horizon-theme/" not in admin:
        sys.exit("admin.rs changed: the theme paths were not found")
    write(os.path.join(folder, "src", "admin.rs"), admin.replace("../../horizon-theme/", "../theme/"))
    for name in ["index.html", "panel.css", "panel.js"]:
        write(
            os.path.join(folder, "src", "panel", name),
            read(os.path.join(PROXY, "src", "panel", name)),
        )
    theme = os.path.join(ROOT, "crates", "horizon-theme")
    write(os.path.join(folder, "theme", "tokens.css"), read(os.path.join(theme, "tokens.css")))
    for font in sorted(os.listdir(os.path.join(theme, "fonts"))):
        os.makedirs(os.path.join(folder, "theme", "fonts"), exist_ok=True)
        shutil.copy(os.path.join(theme, "fonts", font), os.path.join(folder, "theme", "fonts", font))
    lib = read(os.path.join(PROXY, "src", "lib.rs"))
    if "horizon_protocol::resolver::resolve" not in lib:
        sys.exit("lib.rs changed: the resolver call was not found")
    lib = lib.replace("horizon_protocol::resolver::resolve", "resolver::resolve")
    lib = lib.replace("pub mod ws;", "mod resolver;\npub mod ws;", 1)
    write(os.path.join(folder, "src", "lib.rs"), lib)
    write(
        os.path.join(folder, "src", "resolver.rs"),
        standalone_resolver(read(os.path.join(PROTOCOL, "resolver.rs"))),
    )
    write(
        os.path.join(folder, "src", "resolver", "dns.rs"),
        read(os.path.join(PROTOCOL, "resolver", "dns.rs")),
    )
    write(
        os.path.join(folder, "tests", "relay.rs"),
        read(os.path.join(PROXY, "tests", "relay.rs")),
    )

    if not args.no_check:
        # Outside this repository, as whoever receives it will have it (inside, cargo
        # takes it for a member of the workspace).
        with tempfile.TemporaryDirectory() as tmp:
            copy = os.path.join(tmp, NAME)
            shutil.copytree(folder, copy)
            for cmd in (["cargo", "build", "--release"], ["cargo", "test"]):
                print("+", " ".join(cmd), flush=True)
                subprocess.run(cmd, cwd=copy, check=True)
            # The lock file the build made, so the same versions are built again.
            shutil.copy(os.path.join(copy, "Cargo.lock"), os.path.join(folder, "Cargo.lock"))

    zip_path = os.path.join(args.out, f"{NAME}-src.zip")
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED) as z:
        for base, _dirs, files in os.walk(folder):
            for name in sorted(files):
                full = os.path.join(base, name)
                z.write(full, os.path.join(NAME, os.path.relpath(full, folder)))
    print(f"\nFolder: {folder}\nZip:    {zip_path} ({os.path.getsize(zip_path) / 1e3:.0f} KB)")
    print("On the server: unzip, then `cargo build --release` (see README.md).")


if __name__ == "__main__":
    main()
