#!/usr/bin/env python3
"""Which of a folder of mod bundles apply to this Horizon source?

horizon-mods-lib keeps its mods as `mods/<slug>/mixins/<id>/` bundles written for one Horizon commit.
This packs each as a .hnmod, reads it with the same checks the web build makes
(tools/web_native_build.py), then applies it alone with horizon-mixins to a copy of this source and says
what happened: applied, refused by the build tool (and why), or stopped by horizon-mixins (its error code
and the injection that failed). It compiles nothing; `--compile` is a separate, slower job.

    python3 tools/web_native_matrix.py --lib ../horizon-mods-lib --out .local/matrix

Writes `<out>/matrix.json` and `<out>/matrix.md` (and the table to $GITHUB_STEP_SUMMARY in CI).
"""
from __future__ import annotations

import argparse
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("web_native_build", HERE / "web_native_build.py")
wnb = importlib.util.module_from_spec(spec)
spec.loader.exec_module(wnb)


def pack(bundle: Path, out: Path, mixins_rev: str) -> dict:
    """The bundle folder as a .hnmod (tools/pack_hnmod.py's format). Returns its toml."""
    import tomllib

    toml = tomllib.loads((bundle / "horizon-mixin.toml").read_text())
    mod = toml["mod"]
    manifest = {
        "schema": 1,
        "id": mod["id"],
        "version": mod["version"],
        "game": json.loads((HERE.parent / "research-lock.json").read_text())["minecraft"]["version"],
        "horizon": toml["compatibility"]["horizon_revision"],
        "mixins": mixins_rev,
    }
    # The same sources always give the same bytes (fixed dates and modes, sorted entries), so the SHA-256
    # of a published .hnmod, and with it the launcher's build key, is the same on every machine.
    def put(zf: zipfile.ZipFile, name: str, data: bytes) -> None:
        info = zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0))
        info.compress_type = zipfile.ZIP_DEFLATED
        info.external_attr = 0o100644 << 16
        zf.writestr(info, data)

    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zf:
        put(zf, "horizon-native.json", (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode())
        for path in sorted(bundle.rglob("*")):
            if path.is_file():
                put(zf, f"mixins/{mod['id']}/{path.relative_to(bundle).as_posix()}", path.read_bytes())
    return toml


def mixins_error(text: str) -> dict:
    """horizon-mixins prints its error as one JSON object (code, message, file, injection_id, target)."""
    start = text.find("{")
    end = text.rfind("}")
    if start >= 0 and end > start:
        try:
            return json.loads(text[start : end + 1])
        except ValueError:
            pass
    return {"code": "UNKNOWN", "message": text.strip()[-300:]}


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--lib", type=Path, required=True, help="a horizon-mods-lib checkout")
    ap.add_argument("--source", type=Path, default=Path("."))
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--only", default="", help="comma-separated mod folder names")
    ap.add_argument("--exclude", default="", help="comma-separated mod folder names to leave out")
    ap.add_argument("--hnmod", type=Path, nargs="*", default=[], help="finished .hnmod files to try as well (the template's own output)")
    ap.add_argument("--mixins-rev", default=wnb.MIXINS_REV)
    ap.add_argument("--check-only", action="store_true", help="read the mods with the build's rules, apply nothing")
    args = ap.parse_args()

    source = args.source.resolve()
    revision = wnb.source_revision(source)
    only = {s for s in args.only.split(",") if s}
    exclude = {s for s in args.exclude.split(",") if s}
    folders = sorted(
        p for p in (args.lib / "mods").iterdir()
        if p.is_dir() and (not only or p.name in only) and p.name not in exclude
    )
    out = args.out.resolve()
    out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="web-native-matrix-"))
    packed = out / "packed"
    packed.mkdir(exist_ok=True)

    src = None
    tool = None
    if not args.check_only:
        tool = wnb.find_tool(args.mixins_rev)
        src = work / "src"
        print(f"copied {wnb.clean_copy(source, src, revision)} tracked files; source {revision[:12]}", flush=True)

    rows = []
    for folder in folders:
        bundles = sorted((folder / "mixins").glob("*/horizon-mixin.toml"))
        if not bundles:
            rows.append({"slug": folder.name, "status": "no bundle", "detail": "no mixins/<id>/horizon-mixin.toml"})
            continue
        bundle = bundles[0].parent
        row = {"slug": folder.name, "id": bundle.name, "injections": 0, "status": "?", "detail": ""}
        rows.append(row)
        hnmod = packed / f"{bundle.name}.hnmod"
        try:
            toml = pack(bundle, hnmod, args.mixins_rev)
            row["injections"] = len(toml.get("injection", []))
            mod = wnb.Mod(hnmod)
        except wnb.Refused as e:
            row.update(status="refused", detail=str(e))
            print(f"{folder.name}: refused: {e}", flush=True)
            continue
        except Exception as e:  # a bundle the packer cannot read
            row.update(status="unreadable", detail=f"{type(e).__name__}: {e}")
            continue
        row["functions"] = [f["function"] for f in mod.functions()]
        if args.check_only:
            row.update(status="readable", detail="passes the build's checks (not applied)")
            continue
        mods_dir = work / "mods" / folder.name
        shutil.rmtree(mods_dir, ignore_errors=True)
        mod.stage(mods_dir / mod.id, revision)
        stage = work / "stage" / folder.name
        shutil.rmtree(stage, ignore_errors=True)
        done = subprocess.run(
            [tool, "apply", "--workspace", str(src), "--mods", str(mods_dir), "--out", str(stage)],
            capture_output=True,
            text=True,
        )
        if done.returncode:
            err = mixins_error(done.stdout + done.stderr)
            row.update(status="not applied", code=err.get("code"), detail=err.get("message", ""),
                       injection=err.get("injection_id"), target=err.get("target"))
            print(f"{folder.name}: {err.get('code')}: {err.get('message')} [{err.get('injection_id')}]", flush=True)
        else:
            missing = [f for f in row["functions"] if not f or not wnb.present(stage, f)]
            if missing:
                row.update(status="applied, functions missing", detail=", ".join(str(m) for m in missing))
            else:
                row.update(status="applied", detail=f"{row['injections']} injection(s), {len(row['functions'])} function(s) in the source")
            print(f"{folder.name}: {row['status']}", flush=True)
        shutil.rmtree(stage, ignore_errors=True)
        shutil.rmtree(mods_dir, ignore_errors=True)

    for hn in args.hnmod:
        row = {"slug": hn.stem, "id": hn.stem, "injections": 0, "status": "?", "detail": ""}
        rows.append(row)
        try:
            mod = wnb.Mod(hn)
        except wnb.Refused as e:
            row.update(status="refused", detail=str(e))
            continue
        row["injections"] = len(mod.toml.get("injection", []))
        row["functions"] = [f["function"] for f in mod.functions()]
        if args.check_only:
            row.update(status="readable", detail="passes the build's checks (not applied)")
            continue
        mods_dir = work / "mods" / hn.stem
        shutil.rmtree(mods_dir, ignore_errors=True)
        mod.stage(mods_dir / mod.id, revision)
        stage = work / "stage" / hn.stem
        done = subprocess.run([tool, "apply", "--workspace", str(src), "--mods", str(mods_dir), "--out", str(stage)],
                              capture_output=True, text=True)
        if done.returncode:
            err = mixins_error(done.stdout + done.stderr)
            row.update(status="not applied", code=err.get("code"), detail=err.get("message", ""),
                       injection=err.get("injection_id"), target=err.get("target"))
        else:
            missing = [f for f in row["functions"] if not f or not wnb.present(stage, f)]
            row.update(status="applied, functions missing" if missing else "applied",
                       detail=", ".join(map(str, missing)) if missing else f"{row['injections']} injection(s) in the source")
        print(f"{hn.stem} (template output): {row['status']} {row.get('code', '')} {row.get('detail', '')}", flush=True)
        shutil.rmtree(stage, ignore_errors=True)
        shutil.rmtree(mods_dir, ignore_errors=True)

    counts = {}
    for r in rows:
        counts[r["status"]] = counts.get(r["status"], 0) + 1
    md = [f"# Mods against Horizon {revision[:12]}", "", ", ".join(f"{n} {s}" for s, n in sorted(counts.items())), "",
          "| mod | injections | result | detail |", "|---|---|---|---|"]
    for r in rows:
        detail = (r.get("code", "") + " " + r.get("detail", "")).strip().replace("|", "\\|").replace("\n", " ")
        if r.get("injection"):
            detail += f" (injection `{r['injection']}`)"
        md.append(f"| {r['slug']} | {r.get('injections', '')} | {r['status']} | {detail[:240]} |")
    text = "\n".join(md) + "\n"
    (out / "matrix.md").write_text(text)
    (out / "matrix.json").write_text(json.dumps({"horizon": revision, "rows": rows}, indent=2) + "\n")
    print("\n" + text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a") as f:
            f.write(text)
    shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
