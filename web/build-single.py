#!/usr/bin/env python3
"""Make Voltan (Horizon in the browser) as one HTML file that runs from file://.

    python3 web/build-single.py                      # build the wasm and make the page
    python3 web/build-single.py --skip-build         # reuse the last wasm build
    python3 web/build-single.py --out my.html
    python3 web/build-single.py --wasm-opt           # also run Binaryen's wasm-opt -O3 over the game code

The page holds the WebAssembly, the game's own JavaScript and Horizon's game data package
(`--data`, made by tools/web_data_pack.py and checked against its list before it goes in), gzip-
compressed and base64-encoded in inert <script> elements. It holds no Mojang file of any kind: when
a player opens it, the browser downloads those from Mojang itself (web/harness.js) and keeps them on
that device. The touch overlay draws plain CSS/SVG buttons. `--no-data` leaves the game data out
(the page then shows the launcher but the game cannot start).

`--no-assets` and `--no-touch-textures` are still accepted and ignored, for old command lines.
"""

import argparse
import base64
import glob
import json
import os
import re
import subprocess
import sys
import tempfile
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WEB = os.path.join(ROOT, "web")
sys.path.insert(0, os.path.join(ROOT, "tools"))
import web_data_pack  # noqa: E402  the one list of what the game data package may hold

DATA_DEFAULT = web_data_pack.OUT
TARGET = "wasm32-unknown-unknown"
# The page's modules in dependency order; they share one scope in the single file, so
# no two may declare the same top-level name.
MODULES = [
    "relays.js",
    "settings.js",
    "mods-builtin.js",
    "versions.js",
    "uploads.js",
    "worlds.js",
    "art.js",
    "skinview.js",
    "profile.js",
    "touch.js",
    "mods.js",
    "zip.js",
    "plugins.js",
    "builds.js",
    "native.js",
    "catalogue.js",
    "cloud.js",
    "msauth.js",
    "account.js",
    "harness.js",
    "sounds.js",
    "langs.js",
    "gate.js",
    "session.js",
    "serverlist.js",
    "hero.js",
    "launcher.js",
    "core.js",
]
# A multiple of 3 bytes, so every chunk's base64 stands alone.
CHUNK = 6 * 1024 * 1024


def run(cmd, **kwargs):
    print("+", " ".join(cmd), flush=True)
    subprocess.run(cmd, cwd=ROOT, check=True, **kwargs)


# The WebAssembly features the build uses (Rust's defaults and web/release.toml's), for wasm-opt to accept.
WASM_FEATURES = [
    "--enable-bulk-memory",
    "--enable-simd",
    "--enable-nontrapping-float-to-int",
    "--enable-sign-ext",
    "--enable-mutable-globals",
    "--enable-reference-types",
    "--enable-multivalue",
]


# Longer names than this are cut: the path at the front is what identifies a function.
NAME_LIMIT = 200


def read_u(data, at):
    """The LEB128 integer at `at`, and the position after it."""
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 0x7F) << shift
        shift += 7
        if byte < 0x80:
            return value, at


def write_u(value):
    out = bytearray()
    while True:
        byte, value = value & 0x7F, value >> 7
        out.append(byte | (0x80 if value else 0))
        if not value:
            return bytes(out)


def short_name(name):
    """A function name for a panic's stack, without Rust's crate hashes and a generic's long tail."""
    return re.sub(rb"\[[0-9a-f]{12,16}\]", b"", name)[:NAME_LIMIT]


def shorten_names(wasm):
    """`wasm` with the function names in its name section shortened. They are about a fifth of the packed
    page, and the console's stack of a panic stays readable."""
    out = bytearray(wasm[:8])
    at = 8
    while at < len(wasm):
        start, kind = at, wasm[at]
        size, at = read_u(wasm, at + 1)
        end = at + size
        length, text = read_u(wasm, at) if kind == 0 else (0, at)
        if kind != 0 or wasm[text : text + length] != b"name":
            out += wasm[start:end]
            at = end
            continue
        body = bytearray(write_u(length) + b"name")
        at = text + length
        while at < end:
            subsection = wasm[at]
            size, at = read_u(wasm, at + 1)
            content, after = wasm[at : at + size], at + size
            if subsection == 1:  # function names
                count, p = read_u(wasm, at)
                content = bytearray(write_u(count))
                for _ in range(count):
                    index, p = read_u(wasm, p)
                    n, p = read_u(wasm, p)
                    name = short_name(wasm[p : p + n])
                    p += n
                    content += write_u(index) + write_u(len(name)) + name
            body += bytes([subsection]) + write_u(len(content)) + content
            at = after
        out += b"\0" + write_u(len(body)) + body
        at = end
    return bytes(out)


def gzip_bytes(data, level):
    compressor = zlib.compressobj(level, zlib.DEFLATED, 31)
    return compressor.compress(data) + compressor.flush()


def blobs(name, data, gzip):
    """The <script> elements holding `data`."""
    packed = gzip_bytes(data, 9) if gzip else data
    pieces = [packed[i : i + CHUNK] for i in range(0, len(packed), CHUNK)] or [b""]
    out = []
    for index, piece in enumerate(pieces):
        attributes = f'type="text/plain" data-blob="{name}" data-index="{index}"'
        attributes += f' data-size="{len(packed)}"'
        if gzip:
            attributes += f' data-gzip="1" data-raw-size="{len(data)}"'
        out.append(f"<script {attributes}>{base64.b64encode(piece).decode()}</script>")
    print(
        f"  {name}: {len(data) / 1e6:.1f} MB -> {len(packed) / 1e6:.1f} MB "
        f"({len(pieces)} piece{'s' if len(pieces) != 1 else ''})",
        flush=True,
    )
    return "\n".join(out)


def module_source(name):
    """A page module as classic-script text: no imports, no `export`."""
    with open(os.path.join(WEB, name), encoding="utf-8") as f:
        text = f.read()
    text = re.sub(r"^import [^;]*;[ \t]*$", "", text, flags=re.M)
    return re.sub(r"^export ", "", text, flags=re.M)


def check_module_names(names):
    """The modules share one scope in the single file, where a later function of the same name silently
    replaces the earlier one (worlds.js once saved through mods.js's `transact`)."""
    seen = {}
    for name in names:
        for match in re.finditer(r"^(?:async )?(?:function\*?|const|let|class|var) +([A-Za-z_$][\w$]*)", module_source(name), re.M):
            other = seen.setdefault(match.group(1), name)
            if other != name:
                sys.exit(f"web/{name} and web/{other} both declare `{match.group(1)}` at top level; rename one")


def inline_fonts(css):
    """The stylesheet with its `url("fonts/NAME")` as data URLs of Horizon's own fonts
    (Pixelify Sans and Geist, SIL OFL, crates/horizon-theme/fonts), so the single file
    needs nothing beside it."""
    folder = os.path.join(ROOT, "crates", "horizon-theme", "fonts")
    count = 0

    def replace(match):
        nonlocal count
        path = os.path.join(folder, os.path.basename(match.group(1)))
        with open(path, "rb") as f:
            data = base64.b64encode(f.read()).decode()
        count += 1
        return f'url("data:font/ttf;base64,{data}")'

    out = re.sub(r'url\("fonts/([^"]+)"\)', replace, css)
    print(f"  fonts: {count} (SIL OFL)", flush=True)
    return out


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--out", default=os.path.join(ROOT, ".local", "private-web", "voltan.html"))
    parser.add_argument("--skip-build", action="store_true", help="use the existing wasm build")
    parser.add_argument("--game-dir", help="use this wasm-bindgen output (horizon_client_web.js and _bg.wasm, with ../build.json next to it) instead of "
                        "building: the game with native mods in it (tools/web_native_build.py); the page then plays it by itself")
    parser.add_argument("--profile", default="release", help="cargo profile to build (release, fast)")
    parser.add_argument("--wasm-opt", action="store_true", help="run Binaryen's wasm-opt -O3 on the game code (minutes slower; smaller and faster page)")
    parser.add_argument("--no-gzip", action="store_true", help="embed uncompressed (bigger, needs no DecompressionStream)")
    parser.add_argument("--data", default=DATA_DEFAULT, help="Horizon's game data package to embed (tools/web_data_pack.py)")
    parser.add_argument("--no-data", action="store_true", help="leave the game data out (the game cannot start)")
    # Kept so older command lines (CI, scripts) still run: the build never holds any of Mojang's files.
    for old in ("--no-assets", "--no-touch-textures"):
        parser.add_argument(old, action="store_true", help="ignored: the page never contains Mojang's files")
    args = parser.parse_args()

    data = None
    if not args.no_data:
        if not os.path.isfile(args.data):
            sys.exit(f"{args.data}: no game data package; make it with python3 tools/web_data_pack.py (or pass --no-data)")
        found = web_data_pack.problems(args.data)
        if found:
            sys.exit(f"{args.data} is not a game data package:\n  " + "\n  ".join(found[:20]))
        data = args.data

    profile_dir = "release" if args.profile == "release" else args.profile
    wasm_in = os.path.join(ROOT, "target", TARGET, profile_dir, "horizon_client_web.wasm")
    builtin = None
    if args.game_dir:
        with open(os.path.join(args.game_dir, "horizon_client_web.js"), encoding="utf-8") as f:
            glue = f.read()
        with open(os.path.join(args.game_dir, "horizon_client_web_bg.wasm"), "rb") as f:
            wasm = shorten_names(f.read())
        info_path = os.path.join(args.game_dir, "..", "build.json")
        if os.path.isfile(info_path):
            with open(info_path, encoding="utf-8") as f:
                info = json.load(f)
            mods = info.get("mods", [])
            builtin = {
                "key": info.get("key"),
                "mods": [m.get("id") for m in mods],
                # What the launcher's mod list calls each one (web/mods-builtin.js).
                "names": {m["id"]: m["name"] for m in mods if m.get("id") and m.get("name")},
            }
        else:
            builtin = {"key": None, "mods": []}
    elif not args.skip_build:
        profile = ["--release"] if args.profile == "release" else ["--profile", args.profile]
        run(["cargo", "build", *profile, "--config", os.path.join(WEB, "release.toml"), "--target", TARGET, "-p", "horizon-client-web"])
    if not args.game_dir and not os.path.isfile(wasm_in):
        sys.exit(f"{wasm_in}: build it first (or drop --skip-build)")

    if not args.game_dir:
        with tempfile.TemporaryDirectory() as tmp:
            run(["wasm-bindgen", "--target", "no-modules", "--no-typescript", "--out-dir", tmp, wasm_in])
            with open(os.path.join(tmp, "horizon_client_web.js"), encoding="utf-8") as f:
                glue = f.read()
            bg = os.path.join(tmp, "horizon_client_web_bg.wasm")
            if args.wasm_opt:
                before = os.path.getsize(bg)
                # -g keeps the function names for a panic's stack.
                run(["wasm-opt", "-O3", "-g", "--strip-producers", *WASM_FEATURES, bg, "-o", bg])
                print(f"  wasm-opt: {before / 1e6:.1f} MB -> {os.path.getsize(bg) / 1e6:.1f} MB", flush=True)
            with open(bg, "rb") as f:
                wasm = shorten_names(f.read())

    print("Packing:", flush=True)
    gzip = not args.no_gzip
    # Horizon's code and, checked above, its game data: no Mojang file, no Mojang touch textures. The player's
    # browser downloads Mojang's files from Mojang (web/harness.js).
    parts = [blobs("wasm", wasm, gzip)]
    if builtin:
        # The page's game has these mods compiled in: Play uses it as it is (web/session.js).
        parts.append('<script type="application/json" id="builtin-mods">' + json.dumps(builtin) + "</script>")
        print(f"  built-in mods: {len(builtin['mods'])} (key {builtin['key']})", flush=True)
    if data:
        with open(data, "rb") as f:
            parts.append(blobs("package", f.read(), gzip))
    with open(os.path.join(WEB, "single", "template.html"), encoding="utf-8") as f:
        page = f.read()
    with open(os.path.join(ROOT, "crates", "horizon-theme", "tokens.css"), encoding="utf-8") as f:
        tokens = f.read()
    with open(os.path.join(WEB, "style.css"), encoding="utf-8") as f:
        style = inline_fonts(f.read())
    # Each Play instantiates the module with glue of its own: the glue is a function.
    glue = module_source("audio.js") + "\n" + module_source("input.js") + "\nfunction makeGlue() {\n" + glue + "\nreturn wasm_bindgen;\n}"
    check_module_names(["audio.js", "input.js", *MODULES])
    code = "\n".join(module_source(name) for name in MODULES)
    with open(os.path.join(WEB, "single", "boot.js"), encoding="utf-8") as f:
        code += "\n" + f.read()

    for what, text in [("glue", glue), ("code", code), ("style", style), ("tokens", tokens)]:
        if re.search(r"</script|<!--", text, flags=re.I):
            sys.exit(f"the {what} contains </script or <!--; it cannot be inlined")
    # Replace by function: the texts hold backslashes and `$`.
    for marker, text in [
        ("/*TOKENS*/", tokens),
        ("/*STYLE*/", style),
        ("<!--BLOBS-->", "\n".join(parts)),
        ("/*WASM_GLUE*/", glue),
        ("/*CODE*/", code),
    ]:
        page = page.replace(marker, text, 1)

    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8") as f:
        f.write(page)
    size = os.path.getsize(args.out)
    print(f"\nWrote {args.out} ({size / 1e6:.1f} MB)")
    print("It contains no Mojang file: the player's browser downloads them from Mojang.")
    if data:
        print("It does contain Horizon's game data (the exporters' tables); see docs/legal-web.md before publishing.")
    print(
        "Open it in a browser with WebGPU. To reach servers it needs the relay:\n"
        "  horizon-web-proxy --allow-origin null\n"
        "(a page opened from a file has the origin `null`)."
    )


if __name__ == "__main__":
    main()
