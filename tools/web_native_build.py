#!/usr/bin/env python3
"""Build Web Horizon with native mods (.hnmod) in it.

A native mod is Rust source that horizon-mixins patches into the game before it is compiled
(docs/native-mods.md). The desktop launcher does that for the desktop game; this does it for
the web game (`horizon-client-web`), so the page can play with the mods. The page cannot do it
itself: there is no Rust compiler in a browser. It runs in CI (.github/workflows/web-native-mods.yml)
or on any machine with Rust, wasm-bindgen-cli and horizon-mixins.

    python3 tools/web_native_build.py --mods web-mods/*.hnmod --out .local/web-native

Writes `<out>/<key>/pkg/` (the same files as the plain web build's `pkg/`), `<out>/<key>/build.json`
and `<out>/builds.json` (every build there, for the launcher). `key` is the first 16 hex digits of
the SHA-256 of the mods' file hashes, sorted and joined with newlines: web/native.js computes
the same from the files in the browser, which is how the page finds the build for the mods that
are turned on.

What a build can hold: bundles of injections into the game's functions and native hook points
(`hook =`/`target =` with helper files and modules). Bundles that need more of the launcher's build
(`[api]` trait mods, `[[crate]]`, `[[post_build]]`, `[dependencies]`) are refused with a message
that says which; they need the desktop launcher.
"""
from __future__ import annotations

import argparse
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
import zipfile
from pathlib import Path

MANIFEST = "horizon-native.json"
MIXIN = "horizon-mixin.toml"
# horizon-mixins, as the launcher pins it (crates/horizon-mod-package/src/mixins_tool.rs REV).
MIXINS_REV = "4b21053b491513f3991272cca1898e39889de06c"
MAX_FILE = 64 << 20
MAX_ENTRIES = 512
# [mixin toml] tables a bundle may have and still be built here.
PLAIN_TABLES = {"mod", "compatibility", "injection", "module", "dependencies"}
REFUSED = {
    "api": "a trait mod ([api])",
    "crate": "a crate of its own ([[crate]])",
    "post_build": "a post-build step ([[post_build]])",
}


class Refused(Exception):
    """A mod this build cannot take, said the way a player reads it."""


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build_key(file_hashes: list[str]) -> str:
    return sha256("\n".join(sorted(file_hashes)).encode())[:16]


def valid_id(text: str) -> bool:
    return bool(re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,63}", text))


def allowed(rest: str) -> bool:
    """horizon_mods::index::native::allowed: sources, manifests, data and crate text files."""
    parts = rest.split("/")
    in_data = len(parts) >= 2 and (parts[0] == "data" or (len(parts) >= 3 and parts[1] == "data"))
    name = parts[-1]
    text = len(parts) <= 2 and (
        any(name.startswith(p) for p in ("README", "LICENSE", "LICENCE", "COPYING", "NOTICE"))
        or name == ".gitignore"
    )
    return rest.endswith(".rs") or rest.endswith(".toml") or in_data or text


class Mod:
    def __init__(self, path: Path):
        self.path = path
        self.bytes = path.read_bytes()
        self.sha256 = sha256(self.bytes)
        self.files: dict[str, bytes] = {}
        self.read()

    def read(self) -> None:
        """Bundle::read: the same checks the registry makes, nothing is run."""
        try:
            zf = zipfile.ZipFile(self.path)
        except zipfile.BadZipFile as e:
            raise Refused(f"{self.path.name}: not a zip file ({e})")
        total = 0
        with zf:
            for info in zf.infolist():
                name = info.filename
                if info.is_dir():
                    continue
                mode = (info.external_attr >> 16) & 0o170000
                if (
                    mode not in (0, 0o100000)
                    or "\\" in name
                    or name.startswith("/")
                    or ":" in name
                    or any(p in ("", ".", "..") for p in name.split("/"))
                ):
                    raise Refused(f"{self.path.name}: invalid path {name!r}")
                if name == "mod.wasm":
                    raise Refused(f"{self.path.name}: WebAssembly mods don't run any more, port it to a native mod")
                if name == "horizon-mod.toml" or name.startswith(("assets/", "data/")):
                    continue  # a .hmod's content, read by the game, not built
                if len(self.files) >= MAX_ENTRIES:
                    raise Refused(f"{self.path.name}: too many entries")
                if info.file_size > MAX_FILE:
                    raise Refused(f"{self.path.name}: {name} is too large")
                data = zf.read(name)
                total += len(data)
                if total > MAX_FILE:
                    raise Refused(f"{self.path.name}: expands beyond 64 MiB")
                self.files[name] = data
        if MANIFEST not in self.files:
            raise Refused(f"{self.path.name}: missing {MANIFEST} (is it a native mod?)")
        try:
            self.manifest = json.loads(self.files[MANIFEST])
        except ValueError as e:
            raise Refused(f"{self.path.name}: {MANIFEST}: {e}")
        m = self.manifest
        self.id = m.get("id", "")
        self.version = m.get("version", "")
        self.horizon = m.get("horizon", "")
        self.hooks = m.get("hooks")
        if m.get("schema") != 1 or not valid_id(self.id) or not self.version or not self.horizon:
            raise Refused(f"{self.path.name}: invalid {MANIFEST}")
        self.prefix = f"mixins/{self.id}/"
        for name in self.files:
            if name == MANIFEST:
                continue
            if not name.startswith(self.prefix) or not allowed(name[len(self.prefix):]):
                raise Refused(f"{self.path.name}: unexpected native source {name}")
        source = self.files.get(self.prefix + MIXIN)
        if source is None:
            raise Refused(f"{self.path.name}: missing {MIXIN}")
        try:
            self.toml = tomllib.loads(source.decode())
        except (UnicodeDecodeError, tomllib.TOMLDecodeError) as e:
            raise Refused(f"{self.path.name}: {MIXIN}: {e}")
        mod = self.toml.get("mod", {})
        rev = self.toml.get("compatibility", {}).get("horizon_revision")
        if mod.get("id") != self.id or mod.get("version") != self.version or rev != self.horizon:
            raise Refused(f"{self.path.name}: {MANIFEST} and {MIXIN} differ in id, version or revision")
        for table, what in REFUSED.items():
            if table in self.toml:
                raise Refused(
                    f"{self.id}: needs {what}, which only the desktop launcher builds. "
                    "Install it there, or take that part out."
                )
        for entry in self.toml.get("injection", []):
            if "trait_method" in entry:
                raise Refused(f"{self.id}: has a trait_method injection, which only the desktop launcher builds")
        extra = set(self.toml) - PLAIN_TABLES
        if extra:
            raise Refused(f"{self.id}: tables this build does not know: {', '.join(sorted(extra))}")
        if self.toml.get("dependencies"):
            raise Refused(f"{self.id}: names [dependencies] on other mods, which the web build does not resolve yet")

    def functions(self) -> list[dict]:
        """The functions this mod puts in the game, exactly as its bundle declares them: each
        injection (its id, where it hooks, its kind) and the one function its helper file defines."""
        out = []
        for entry in self.toml.get("injection", []):
            helper = entry.get("helper")
            names = []
            if helper:
                text = self.files.get(self.prefix + helper, b"").decode(errors="replace")
                names = re.findall(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)", text, re.M)
            out.append({
                "injection": entry.get("id"),
                "at": entry.get("hook") or entry.get("target"),
                "kind": entry.get("kind"),
                "helper": helper,
                "function": names[0] if names else None,
            })
        return out

    def stage(self, to: Path, revision: str) -> None:
        """The bundle's folder as horizon-mixins reads it, pinned to the commit it builds on."""
        for name, data in self.files.items():
            if not name.startswith(self.prefix):
                continue
            dest = to / name[len(self.prefix):]
            dest.parent.mkdir(parents=True, exist_ok=True)
            if name == self.prefix + MIXIN and self.horizon != revision:
                text = data.decode()
                text, n = re.subn(
                    r'(horizon_revision\s*=\s*")[0-9a-f]{40}(")', rf"\g<1>{revision}\g<2>", text
                )
                if n != 1:
                    raise Refused(f"{self.id}: could not pin {MIXIN} to {revision[:12]}")
                data = text.encode()
            dest.write_bytes(data)


def present(stage: Path, name: str) -> bool:
    """Whether the patched source defines `fn name` somewhere under the workspace's crates."""
    pattern = re.compile(rf"\bfn\s+{re.escape(name)}\b")
    for path in (stage / "crates").rglob("*.rs"):
        try:
            if pattern.search(path.read_text(errors="ignore")):
                return True
        except OSError:
            continue
    return False


def run(cmd: list[str], what: str, cwd: Path | None = None, env: dict | None = None) -> None:
    print(f"\n==> {what}\n    {' '.join(map(str, cmd))}", flush=True)
    done = subprocess.run(cmd, cwd=cwd, env={**os.environ, **(env or {})})
    if done.returncode:
        sys.exit(f"{what} failed (exit {done.returncode})")


def source_revision(source: Path) -> str:
    out = subprocess.run(["git", "-C", str(source), "rev-parse", "HEAD"], capture_output=True, text=True)
    return out.stdout.strip() if out.returncode == 0 else ""


def clean_copy(source: Path, dest: Path, revision: str) -> int:
    """The tracked files of `source` copied to `dest`, without symlinks (horizon-mixins refuses a
    workspace that has any, E_INVALID_PATH; here it is CLAUDE.md -> AGENTS.md) and without .git,
    build output or anything untracked. Writes `.horizon-revision` (the commit) at its root, which is
    how horizon-mixins learns the revision of a source with no .git, as the launcher's unpacked
    archives do (launcher/src/native_mods.rs `source`). Returns how many files."""
    listing = subprocess.run(["git", "-C", str(source), "ls-files", "-z"], capture_output=True, check=True).stdout
    count = 0
    for raw in listing.split(b"\0"):
        if not raw:
            continue
        rel = raw.decode()
        src = source / rel
        if src.is_symlink() or not src.is_file():
            continue
        to = dest / rel
        to.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, to)
        count += 1
    (dest / ".horizon-revision").write_text(revision)
    # The desktop executable declares `mod game;` too (crates/horizon-client/src/main.rs), so every
    # hook point has two definitions and horizon-mixins refuses it (E_TARGET_AMBIGUOUS). The browser
    # build never compiles that executable, so the copy loses the line.
    main = dest / "crates" / "horizon-client" / "src" / "main.rs"
    if main.is_file():
        text = main.read_text()
        main.write_text(re.sub(r"^mod game;[ \t]*\n", "", text, count=1, flags=re.M))
    # horizon-mixins also refuses a `#[path = "../..."]` that leaves an example's or a test's folder
    # (E_INVALID_PATH). The browser build compiles neither, so each such file becomes an empty program.
    for kind in ("examples", "tests"):
        for path in (dest / "crates").glob(f"*/{kind}/**/*.rs"):
            if re.search(r'^\s*#\[path\s*=\s*"\.\./', path.read_text(errors="ignore"), flags=re.M):
                path.write_text("fn main() {}\n")
    return count


def find_tool(rev: str) -> str:
    if shutil.which("horizon-mixins"):
        return "horizon-mixins"
    sys.exit(
        "horizon-mixins is not installed. Install it with:\n"
        f"  cargo install --locked --git https://github.com/horizon-rust/horizon-mixins --rev {rev} horizon-mixins-cli"
    )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--mods", nargs="+", required=True, type=Path, help=".hnmod files (or folders of them)")
    ap.add_argument("--source", type=Path, default=Path("."), help="the Horizon checkout to patch (default: .)")
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--work", type=Path, default=None,
                    help="where the patched copy and the compile happen: outside --source, since "
                         "horizon-mixins refuses an output inside the workspace (default: a temp folder)")
    ap.add_argument("--mixins-rev", default=MIXINS_REV)
    ap.add_argument("--check-only", action="store_true", help="read and check the mods, apply nothing")
    ap.add_argument("--apply-only", action="store_true", help="apply the mods, then stop before compiling")
    ap.add_argument("--allow-version-mismatch", action="store_true",
                    help="build mods made for another Horizon commit (they often still apply)")
    ap.add_argument("--features", default="", help="extra cargo features for horizon-client-web")
    args = ap.parse_args()

    files: list[Path] = []
    for p in args.mods:
        files += sorted([*p.glob("*.hnmod"), *p.glob("*.hmod")]) if p.is_dir() else [p]
    if not files:
        sys.exit("no .hnmod files given")
    mods = []
    for f in files:
        try:
            mods.append(Mod(f))
        except Refused as e:
            sys.exit(str(e))
    ids = [m.id for m in mods]
    for i in set(ids):
        if ids.count(i) > 1:
            sys.exit(f"two files are the mod {i!r}")

    source = args.source.resolve()
    revision = source_revision(source)
    if not revision or len(revision) != 40:
        sys.exit(f"{source} is not a git checkout: the mods are pinned to its commit")
    for m in mods:
        # A mod that names `hooks` uses catalogued hook points only, so it is not tied to a commit; horizon-mixins
        # refuses a hook or hook version this source does not have.
        if m.hooks is None and m.horizon != revision and not args.allow_version_mismatch:
            sys.exit(
                f"{m.id} was made for Horizon {m.horizon[:12]}, this source is {revision[:12]}. "
                "Mods that hook only the native hook points name `hooks` and build anywhere; this one pins a "
                "commit. Pass --allow-version-mismatch to try it anyway (it often applies)."
            )
    key = build_key([m.sha256 for m in mods])
    print(f"{len(mods)} mod(s): {', '.join(f'{m.id} {m.version}' for m in mods)}")
    print(f"key {key}, source {revision[:12]}")
    if args.check_only:
        return

    out = args.out.resolve()
    build_dir = out / key
    base = (args.work or Path(tempfile.gettempdir()) / "web-native-work").resolve()
    work = base / key
    for outer, inner in ((source, work), (work, source)):
        if inner == outer or outer in inner.parents:
            sys.exit(f"--work {work} and --source {source} must be separate folders")
    shutil.rmtree(work, ignore_errors=True)
    (work / "mods").mkdir(parents=True)
    for m in mods:
        m.stage(work / "mods" / m.id, revision)
    stage = work / "stage"
    tool = find_tool(args.mixins_rev)
    print(f"copied {clean_copy(source, work / 'src', revision)} tracked files (no symlinks) to patch")
    run([tool, "apply", "--workspace", str(work / "src"), "--mods", str(work / "mods"), "--out", str(stage)],
        "Applying the mods with horizon-mixins")
    # Every function the mods declared must now be in the game's source.
    report = {}
    for m in mods:
        funcs = m.functions()
        for f in funcs:
            f["applied"] = bool(f["function"]) and present(stage, f["function"])
        report[m.id] = funcs
        missing = [f"{f['injection']} ({f['function'] or 'no function in ' + str(f['helper'])})" for f in funcs if not f["applied"]]
        print(f"{m.id}: {len(funcs) - len(missing)}/{len(funcs)} functions in the game"
              + (f"; NOT FOUND: {', '.join(missing)}" if missing else ""))
        if missing:
            sys.exit(f"{m.id}: the patched source does not hold {', '.join(missing)}: not building")
    if args.apply_only:
        print(f"applied into {stage}")
        return

    target = work / "target"
    cmd = ["cargo", "build", "--release", "--locked", "--target", "wasm32-unknown-unknown",
           "-p", "horizon-client-web", "--manifest-path", str(stage / "Cargo.toml")]
    if args.features:
        cmd += ["--features", args.features]
    for config in (stage / ".cargo" / "config.toml", stage / "web" / "release.toml"):
        if config.is_file():
            cmd += ["--config", str(config)]
    run(cmd, "Compiling the web game", env={"CARGO_TARGET_DIR": str(target)})
    wasm = target / "wasm32-unknown-unknown" / "release" / "horizon_client_web.wasm"
    pkg = build_dir / "pkg"
    shutil.rmtree(build_dir, ignore_errors=True)
    pkg.mkdir(parents=True)
    run(["wasm-bindgen", "--target", "no-modules", "--no-typescript", "--out-dir", str(pkg), str(wasm)],
        "Writing the browser bindings")

    info = {
        "key": key,
        "horizon": revision,
        "mixins": args.mixins_rev,
        "built": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
        "mods": [{"id": m.id, "version": m.version, "sha256": m.sha256, "functions": report[m.id]} for m in mods],
        "pkg": f"{key}/pkg/",
    }
    (build_dir / "build.json").write_text(json.dumps(info, indent=2) + "\n")
    index = out / "builds.json"
    builds = json.loads(index.read_text())["builds"] if index.is_file() else []
    builds = [b for b in builds if b["key"] != key] + [info]
    index.write_text(json.dumps({"schema": 1, "builds": builds}, indent=2) + "\n")
    shutil.rmtree(work, ignore_errors=True)
    print(f"\nbuilt {build_dir}")


if __name__ == "__main__":
    main()
