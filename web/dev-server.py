"""Serve a built browser page for development, with caching turned off.

    python3 web/dev-server.py .local/web-dev [port]          # this Mac only, http
    python3 web/dev-server.py .local/private-web --lan [port] # phones on the same Wi-Fi, https

Python's http.server lets browsers keep the page's JavaScript and WebAssembly
between rebuilds, so a reload can run an old build. Every response here says
`Cache-Control: no-store`, so each reload fetches the current build.

Without `--lan` it listens on 127.0.0.1 only, over http (a page on localhost is
a secure context, so WebGPU works).

With `--lan` it listens on every interface over https, so a phone on the same
network can open the page. WebGPU only runs on secure pages, and a plain http
page from the Mac's address is not one. The certificate comes from a small
certificate authority made for this Mac, kept in `.local/dev-cert/` (gitignored):
install its `horizon-dev-ca.crt` on the phone once and trust it, and the page
opens without warnings. The server certificate is remade when the Mac's address
changes. Anyone on the same network can fetch the served folder while it runs.
"""

import argparse
import functools
import http.server
import re
import shutil
import socket
import ssl
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

CERT_DIR = Path(__file__).resolve().parent.parent / ".local" / "dev-cert"
CA_NAME = "horizon-dev-ca.crt"
# The pass-through for Mojang's asset host (the same rule as web/mojang-assets-worker.js): that host sends no CORS
# headers, so the page asks this server for /mojang-assets/<xx>/<sha1>. Nothing is written to disk.
ASSET_PATH = re.compile(r"^/mojang-assets/([0-9a-f]{2})/([0-9a-f]{40})$")
ASSET_HOST = "https://resources.download.minecraft.net/"


class NoStore(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".js": "text/javascript",
        ".crt": "application/x-x509-ca-cert",
    }

    def end_headers(self):
        self.send_header("Cache-Control", "no-store")
        super().end_headers()

    def proxy_asset(self, prefix, sha1):
        """Streams one of Mojang's asset files to the page; the page checks its SHA-1."""
        try:
            with urllib.request.urlopen(f"{ASSET_HOST}{prefix}/{sha1}", timeout=30) as upstream:
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                length = upstream.headers.get("Content-Length")
                if length:
                    self.send_header("Content-Length", length)
                self.end_headers()
                shutil.copyfileobj(upstream, self.wfile)
        except urllib.error.HTTPError as error:
            self.send_error(404 if error.code == 404 else 502)
        except OSError:
            self.send_error(502)

    def do_GET(self):
        asset = ASSET_PATH.match(self.path.split("?", 1)[0])
        if asset and asset.group(2).startswith(asset.group(1)):
            self.proxy_asset(asset.group(1), asset.group(2))
            return
        # The CA certificate, so a phone can install it from this server.
        if self.path == "/" + CA_NAME:
            body = (CERT_DIR / CA_NAME).read_bytes()
            self.send_response(200)
            self.send_header("Content-Type", "application/x-x509-ca-cert")
            self.send_header("Content-Disposition", f'attachment; filename="{CA_NAME}"')
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        super().do_GET()


def lan_addresses():
    """This machine's IPv4 addresses other devices may reach it at.

    Every interface's, not only the default route's: with a VPN up, the default
    route is the VPN's, while the phone is on the Wi-Fi's network.
    """
    found = []
    try:
        out = subprocess.run(["ifconfig"], capture_output=True, text=True, check=True).stdout
        for line in out.splitlines():
            parts = line.split()
            if len(parts) >= 2 and parts[0] == "inet" and not parts[1].startswith("127."):
                found.append(parts[1])
    except (OSError, subprocess.CalledProcessError):
        pass
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as s:
            # A UDP connect sends nothing; it only picks the outgoing interface.
            s.connect(("192.0.2.1", 9))
            found.append(s.getsockname()[0])
    except OSError:
        pass
    # Home networks first (192.168.x), then other private ranges; VPNs often use 10.x.
    def rank(ip):
        for i, prefix in enumerate(("192.168.", "172.", "10.")):
            if ip.startswith(prefix):
                return i
        return 3

    return sorted(dict.fromkeys(found), key=rank)


def openssl(*args):
    subprocess.run(["openssl", *args], check=True, capture_output=True)


def ensure_certificates(ips, host):
    """Makes the CA once and a server certificate for `ips` and `host`."""
    CERT_DIR.mkdir(parents=True, exist_ok=True)
    ca_key, ca_crt = CERT_DIR / "ca.key", CERT_DIR / CA_NAME
    if not ca_crt.exists():
        openssl(
            "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256", "-days", "825",
            "-keyout", str(ca_key), "-out", str(ca_crt),
            "-subj", f"/CN=Horizon dev CA ({host})",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign",
        )
        ca_key.chmod(0o600)

    names = ",".join([f"IP:{ip}" for ip in ips] + ["IP:127.0.0.1", "DNS:localhost", f"DNS:{host}"])
    key, crt, stamp = CERT_DIR / "server.key", CERT_DIR / "server.crt", CERT_DIR / "server.names"
    if crt.exists() and stamp.exists() and stamp.read_text() == names:
        return crt, key
    csr, ext = CERT_DIR / "server.csr", CERT_DIR / "server.ext"
    ext.write_text(
        "basicConstraints=CA:FALSE\n"
        "keyUsage=critical,digitalSignature,keyEncipherment\n"
        "extendedKeyUsage=serverAuth\n"
        f"subjectAltName={names}\n"
    )
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-sha256",
            "-keyout", str(key), "-out", str(csr), "-subj", f"/CN={host}")
    # 397 days: Apple devices refuse longer-lived server certificates.
    openssl("x509", "-req", "-in", str(csr), "-CA", str(ca_crt), "-CAkey", str(ca_key),
            "-CAcreateserial", "-days", "397", "-sha256",
            "-extfile", str(ext), "-out", str(crt))
    key.chmod(0o600)
    csr.unlink()
    stamp.write_text(names)
    return crt, key


def main():
    parser = argparse.ArgumentParser(description="Serve a built browser page with caching off.")
    parser.add_argument("directory", nargs="?", default=".")
    parser.add_argument("port", nargs="?", type=int)
    parser.add_argument("--lan", action="store_true",
                        help="serve https to other devices on this network")
    args = parser.parse_args()

    directory = Path(args.directory)
    if not directory.is_dir():
        sys.exit(f"Not a folder: {directory}")
    handler = functools.partial(NoStore, directory=str(directory))

    if not args.lan:
        port = args.port or 8000
        with http.server.ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
            print(f"Serving {directory} at http://127.0.0.1:{port}/ (no caching)", flush=True)
            server.serve_forever()
        return

    port = args.port or 8443
    ips = lan_addresses()
    host = socket.gethostname()
    if not host.endswith(".local"):
        host = host.split(".")[0] + ".local"
    crt, key = ensure_certificates(ips, host)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(crt, key)

    with http.server.ThreadingHTTPServer(("0.0.0.0", port), handler) as server:
        server.socket = context.wrap_socket(server.socket, server_side=True)
        pages = sorted(p.name for p in directory.glob("*.html"))
        ip = ips[0] if ips else "localhost"
        print(f"Serving {directory} over https on this network (no caching):", flush=True)
        for page in pages or ["index.html"]:
            print(f"  https://{ip}:{port}/{page}", flush=True)
        others = [f"https://{a}:{port}/" for a in ips[1:]] + [f"https://{host}:{port}/"]
        print("  also " + ", ".join(others), flush=True)
        print("First time on a phone: open this, then trust the certificate "
              "(steps in docs/browser-building.md):", flush=True)
        print(f"  https://{ip}:{port}/{CA_NAME}", flush=True)
        print("Anyone on this network can fetch this folder while the server runs. "
              "Ctrl+C stops it.", flush=True)
        server.serve_forever()


if __name__ == "__main__":
    main()
