#!/usr/bin/env python3
"""Make the browser client's game data package: Horizon's prepared tables, and no Mojang file.

    python3 tools/web_data_pack.py              # .local/private-web/horizon-<version>-data.hwp, also copied to .local/web-dev/
    python3 tools/web_data_pack.py --check PATH # only check that a package holds nothing but the game data

The browser gets every one of Mojang's files (textures, models, sounds, languages, the jar's data/) from Mojang
itself (web/harness.js), and makes the regroupings of those files on the device. What it cannot make yet is
the output of horizon-prepare's Java exporters: block facts and shapes, item defaults, registries, the command
tree, the world generator's block tables. Those ship with the page, in this package. It is made from your
prepared resources (`horizon-prepare`), so build it on a machine that has them.

DATA lists exactly what goes in. Left out on purpose:
- every file of the jar or the asset index (assets/, data/, pack.png, asset-index.json): downloaded from Mojang;
- the jar's files regrouped (block-tags.json, damage-types.json, damage-tags.json, worldgen/*.json,
  worldgen/structure/): made from the download on the device (harness.js harnessDerived);
- facts.json and worldgen/block_flags.json: made by Horizon's code on the device (horizon-block-facts);
- entity-models.json: the mob models, which are Mojang's designs; read from the downloaded jar on the device.

This file is the one list: web/build-single.py checks a package against it before embedding it.
"""

import argparse
import json
import os
import shutil
import struct
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
with open(os.path.join(ROOT, "research-lock.json"), encoding="utf-8") as _lock:
    VERSION = json.load(_lock)["minecraft"]["version"]
DATA = [
    "attributes.json",
    "biome-parameters",
    "block-behaviours.json",
    "cached-collision.nbt",
    "command-registries.json",
    "commands.json",
    "creative-inventory.json",
    "damage-catalog.json",
    "entity-types.json",
    "gameplay-facts.json",
    "horizon-resources.json",
    "items.json",
    "landing-definitions.json",
    "mob-data.json",
    "model-states.json",
    "movement-properties.nbt",
    "occlusion.nbt",
    "player-float-ids.json",
    "registries.json",
    "render-definitions.json",
    "worldgen/biome_parameters",
    "worldgen/blocks",
]
# The Minecraft version DATA and NOT_SHIPPED were last checked against (tools/web_guards.py fails when
# research-lock.json moves past it).
DATA_VERSION = "26.4.1"
# What horizon-prepare computes and the package leaves out on purpose.
NOT_SHIPPED = {
    "facts.json": "made on the device (horizon-block-facts)",
    "worldgen/block_flags.json": "made on the device (horizon-block-facts)",
    "entity-models.json": "Mojang's designs; read from the downloaded jar on the device",
    "datafix-tables.json": "only upgrades worlds of older versions",
    "worldgen/presets.json": "the page has not shipped it; a preparation of 26.4.1 does not write it",
}
# Extensions no game data file has: pictures, sounds, code.
FORBIDDEN_EXTENSIONS = (".png", ".ogg", ".class", ".jar", ".mcmeta", ".zip")
OUT = os.path.join(ROOT, ".local", "private-web", f"horizon-{VERSION}-data.hwp")
DEV = os.path.join(ROOT, ".local", "web-dev", f"horizon-{VERSION}-data.hwp")


def under(path, prefix):
    return path == prefix or path.startswith(prefix + "/")


def manifest(package):
    """The manifest of a .hwp (horizon-web-pack's layout: magic, version, manifest length, manifest)."""
    with open(package, "rb") as f:
        head = f.read(16)
        if len(head) < 16 or head[:8] != b"HWPK\r\n\x1a\n":
            raise ValueError(f"{package}: not a Horizon package")
        (length,) = struct.unpack("<I", head[12:16])
        return json.loads(f.read(length))


def entries(package):
    """The entry paths of a .hwp."""
    return [entry["path"] for entry in manifest(package)["entries"]]


def problems(package):
    """Why `package` is not a game data package ([] when it is one)."""
    found = []
    paths = entries(package)
    for path in paths:
        if not any(under(path, prefix) for prefix in DATA):
            found.append(f"not game data: {path}")
        elif path.lower().endswith(FORBIDDEN_EXTENSIONS):
            found.append(f"not a data file: {path}")
    if "horizon-resources.json" not in paths:
        found.append("no horizon-resources.json")
    made_for = manifest(package).get("game_version")
    if made_for != VERSION:
        found.append(f"made for Minecraft {made_for}, research-lock.json pins {VERSION}")
    return found


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", metavar="PATH", help="check an existing package and make nothing")
    parser.add_argument("--resources", default=os.path.join(ROOT, ".local", "horizon-client", VERSION))
    parser.add_argument("--prepare", default=os.path.join(ROOT, "target", "release", "horizon-prepare"))
    args = parser.parse_args()
    if args.check:
        found = problems(args.check)
        for line in found:
            print(line)
        sys.exit(1 if found else 0)

    if not os.path.isfile(os.path.join(args.resources, "horizon-resources.json")):
        sys.exit(f"no prepared resources in {args.resources}: run horizon-prepare first")
    missing = [p for p in DATA if not os.path.exists(os.path.join(args.resources, p))]
    if missing:
        sys.exit(f"the prepared resources lack {', '.join(missing)}: prepare them again")
    command = [args.prepare, "web-pack", "--root", ROOT, "--resources", args.resources, "--out", OUT]
    for prefix in DATA:
        command += ["--include", prefix]
    subprocess.run(command, check=True)
    found = problems(OUT)
    if found:
        os.remove(OUT)
        sys.exit("the package held more than the game data, so it was removed:\n  " + "\n  ".join(found[:20]))
    if os.path.isdir(os.path.dirname(DEV)):
        shutil.copyfile(OUT, DEV)
    print(f"{OUT}: {len(entries(OUT))} files, {os.path.getsize(OUT) / 1e6:.1f} MB (game data only)")


if __name__ == "__main__":
    main()
