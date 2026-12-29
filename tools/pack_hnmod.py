#!/usr/bin/env python3
"""Pack a mixin bundle folder into a .hnmod (docs/native-mods.md, "A bundle").

    python3 tools/pack_hnmod.py web-mods/examples/hello-web web-mods/hello-web.hnmod --hooks 399

The folder holds `horizon-mixin.toml` and its helpers. The .hnmod is a zip with `horizon-native.json`
beside `mixins/<id>/...`, which is what horizon_mods::index::native::Bundle::read and the launcher expect.
`id`, `version` and `horizon_revision` come from the toml. `--hooks N` marks a mod that hooks only
catalogued hook points, so it is not tied to a commit: horizon-mixins refuses a hook or hook version the source lacks.
"""
import argparse, json, sys, tomllib, zipfile
from pathlib import Path

MIXINS_REV = "4b21053b491513f3991272cca1898e39889de06c"

ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
ap.add_argument("folder", type=Path)
ap.add_argument("out", type=Path)
ap.add_argument("--hooks", type=int)
ap.add_argument("--game", default="26.3")
ap.add_argument("--mixins", default=MIXINS_REV)
args = ap.parse_args()

toml = tomllib.loads((args.folder / "horizon-mixin.toml").read_text())
mod = toml["mod"]
manifest = {
    "schema": 1,
    "id": mod["id"],
    "version": mod["version"],
    "game": args.game,
    "horizon": toml["compatibility"]["horizon_revision"],
    "mixins": args.mixins,
}
if args.hooks:
    manifest["hooks"] = args.hooks
args.out.parent.mkdir(parents=True, exist_ok=True)
with zipfile.ZipFile(args.out, "w", zipfile.ZIP_DEFLATED) as zf:
    zf.writestr("horizon-native.json", json.dumps(manifest, indent=2) + "\n")
    for path in sorted(args.folder.rglob("*")):
        if path.is_file():
            zf.write(path, f"mixins/{mod['id']}/{path.relative_to(args.folder).as_posix()}")
print(f"{args.out}: {mod['id']} {mod['version']}")
