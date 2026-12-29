#!/usr/bin/env python3
"""The mod catalogue the launcher browses: what to publish so nobody downloads .hnmod files by hand.

Takes the .hnmod files a build was made from and the build tool's output (`builds.json` and `<key>/pkg/`), and
writes a folder to put on a static site (GitHub Pages of the mods repository, or any host that sends CORS headers):

    <out>/catalogue.json     the mods (id, name, description, version, size, SHA-256, file) and the builds
    <out>/builds.json        the build tool's list, as the launcher's lookup reads it
    <out>/<key>/pkg/...      the web game with those mods in it
    <out>/mods/<file>.hnmod  each mod, to add to the launcher with one click

The launcher computes a build's key from the SHA-256 of the mod files that are on (web/native.js), so it can tell
from this file alone which build a set of mods needs, and fetches a mod's file only when someone turns it on.

    python3 tools/web_catalogue.py --mods .local/matrix/packed --build .local/web-native --lib mods-lib --out .local/catalogue
"""
from __future__ import annotations

import argparse
import hashlib
import json
import shutil
import sys
import tomllib
import zipfile
from pathlib import Path

SCHEMA = 1


def describe(path: Path) -> dict:
    """One .hnmod as a catalogue entry: its manifest and the first bundle toml's name and description."""
    data = path.read_bytes()
    entry = {
        "id": path.stem,
        "name": path.stem,
        "description": "",
        "version": "",
        "file": f"mods/{path.name}",
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
    }
    with zipfile.ZipFile(path) as zf:
        names = zf.namelist()
        if "horizon-native.json" in names:
            manifest = json.loads(zf.read("horizon-native.json"))
            entry["id"] = manifest.get("id", entry["id"])
            entry["name"] = entry["id"]
            entry["version"] = str(manifest.get("version", ""))
        for name in names:
            if name.endswith("/horizon-mixin.toml"):
                mod = tomllib.loads(zf.read(name).decode()).get("mod", {})
                entry["name"] = mod.get("name") or entry["name"]
                entry["description"] = mod.get("description") or ""
                break
    return entry


def read_lib(lib: Path) -> dict[str, dict]:
    """What a player browses by, from a horizon-mods-lib checkout: for each mod id (the folder under
    `mods/<project>/mixins/`), the project README's title and its Cargo.toml description. A .hnmod holds
    neither, so without this the list shows ids."""
    info: dict[str, dict] = {}
    for cargo in sorted(lib.glob("mods/*/Cargo.toml")):
        project = cargo.parent
        package = tomllib.loads(cargo.read_text()).get("package", {})
        title = ""
        readme = project / "README.md"
        if readme.exists():
            for line in readme.read_text().splitlines():
                if line.startswith("# "):
                    title = line[2:].removesuffix("(Horizon native mod)").strip()
                    break
        for mixin in sorted((project / "mixins").glob("*")):
            if mixin.is_dir():
                info[mixin.name] = {"name": title, "description": str(package.get("description") or "")}
    return info


def build_key(hashes: list[str]) -> str:
    """The launcher's build key (web/native.js nativeKey): SHA-256 of the sorted file hashes, joined by newlines."""
    return hashlib.sha256("\n".join(sorted(hashes)).encode()).hexdigest()[:16]


def make(mods_dir: Path, build_dir: Path | None, out: Path, lib: Path | None = None) -> dict:
    out.mkdir(parents=True, exist_ok=True)
    (out / "mods").mkdir(exist_ok=True)
    mods = []
    for path in sorted(mods_dir.glob("*.hnmod")):
        shutil.copyfile(path, out / "mods" / path.name)
        mods.append(describe(path))
    if lib is not None:
        extra = read_lib(lib)
        for mod in mods:
            found = extra.get(mod["id"], {})
            mod["name"] = found.get("name") or mod["name"]
            mod["description"] = found.get("description") or mod["description"]
    ids = [m["id"] for m in mods]
    if len(set(ids)) != len(ids):
        raise SystemExit(f"two mods share an id: {sorted(i for i in ids if ids.count(i) > 1)}")
    by_hash = {m["sha256"]: m["id"] for m in mods}
    builds = []
    if build_dir is not None:
        index = json.loads((build_dir / "builds.json").read_text())
        shutil.copyfile(build_dir / "builds.json", out / "builds.json")
        for build in index.get("builds", []):
            key = build["key"]
            pkg = build_dir / key
            if pkg.is_dir():
                target = out / key
                if target.exists():
                    shutil.rmtree(target)
                shutil.copytree(pkg, target)
            builds.append({"key": key, "mods": [by_hash.get(m["sha256"], m["id"]) for m in build["mods"]]})
    catalogue = {"schema": SCHEMA, "mods": mods, "builds": builds}
    (out / "catalogue.json").write_text(json.dumps(catalogue, indent=2) + "\n")
    return catalogue


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--mods", type=Path, required=True, help="a folder of .hnmod files")
    ap.add_argument("--build", type=Path, help="the build tool's output folder (builds.json and <key>/)")
    ap.add_argument("--lib", type=Path, help="a horizon-mods-lib checkout: names and descriptions for the list")
    ap.add_argument("--out", type=Path, required=True)
    args = ap.parse_args()
    catalogue = make(args.mods, args.build, args.out, args.lib)
    print(f"{len(catalogue['mods'])} mods, {len(catalogue['builds'])} builds -> {args.out}", file=sys.stderr)


if __name__ == "__main__":
    main()
