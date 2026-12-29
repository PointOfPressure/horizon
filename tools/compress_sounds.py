#!/usr/bin/env python3
"""Stage the prepared resources with compressed sounds, for a small browser package.

    python3 tools/compress_sounds.py                 # effects only (music left out)
    python3 tools/compress_sounds.py --music         # music and discs too, compressed
    python3 tools/compress_sounds.py --jobs 2        # fewer encoders at once
    python3 tools/compress_sounds.py --keep-langs top10   # only the ten most played languages
    python3 tools/compress_sounds.py --sound-tier basic   # only interface, block, item and player sounds
    python3 tools/compress_sounds.py --sound-tier split   # those at 22.05 kHz, mobs and caves at 11.025 kHz

The browser package (`horizon-prepare web-pack`) can carry the game's sounds, but the
originals are 369 MB. This copies your prepared resources (copy-on-write, so it takes almost
no disk) to a staging folder and re-encodes every sound there: mono, at most 22.05 kHz,
Vorbis quality -1. The page then has sound at once, and the launcher fetches each original
in the background until all of them are kept in the browser (web/sounds.js).

Then package the staging folder:

    cargo run --release -p horizon-prepare -- web-pack --root . \\
        --resources .local/private-web/stage-26.3 --out .local/private-web/horizon-26.3-lite-sound.hwp

The page loads it with ?resources=horizon-26.3-lite-sound.hwp (or web/build-single.py --resources).
Needs ffmpeg, ffprobe and oggenc on the PATH. The staging folder and the package hold
Minecraft-derived files: keep them private (they are under .local/, which Git ignores).
"""

import argparse
import concurrent.futures
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
VERSION = "26.3"
MAX_RATE = 22050
# Mobs and caves under --sound-tier split: squeezed harder, they are fetched in full later.
STRONG_RATE = 11025
QUALITY = "-1"
# The languages the package keeps with --keep-langs top10; the launcher fetches the rest
# (web/langs.js LANG_BUNDLED: keep the two lists the same).
TOP_LANGS = ("en_us", "es_es", "pt_br", "fr_fr", "de_de", "ru_ru", "zh_cn", "ja_jp", "ko_kr", "pl_pl")
# Under sounds/: music and the discs are the big ones.
MUSIC_FOLDERS = ("music", "records")


def sound_tier(event):
    """The tier of a sound event, as web/sounds.js soundTierOfEvent decides it."""
    top = event.split(".")[0]
    if top in ("music", "music_disc"):
        return 2
    if top == "ambient":
        return 1
    if top == "entity" and not event.startswith(("entity.player.", "entity.generic.")):
        return 1
    return 0


def basic_sounds(sounds_json):
    """The files (relative to sounds/, with .ogg) whose most important use is the basic tier."""
    best = {}
    for event, value in sounds_json.items():
        tier = sound_tier(event)
        for entry in (value or {}).get("sounds", []):
            if isinstance(entry, dict):
                if entry.get("type") == "event":
                    continue
                entry = entry.get("name", "")
            name = str(entry).removeprefix("minecraft:")
            path = f"{name}.ogg"
            best[path] = min(tier, best.get(path, tier))
    return {path for path, tier in best.items() if tier == 0}


def tools_missing():
    return [name for name in ("ffmpeg", "ffprobe", "oggenc") if shutil.which(name) is None]


def sounds_in(folder):
    for base, _dirs, names in os.walk(folder):
        for name in names:
            if name.endswith(".ogg"):
                yield os.path.join(base, name)


def sample_rate(path):
    out = subprocess.run(
        ["ffprobe", "-v", "error", "-select_streams", "a:0", "-show_entries", "stream=sample_rate", "-of", "csv=p=0", path],
        capture_output=True,
        text=True,
        check=True,
    ).stdout.strip()
    return int(out)


def encode(path, max_rate=MAX_RATE):
    """Re-encodes `path` in place. Returns (before, after) bytes, or None when it was kept."""
    before = os.path.getsize(path)
    rate = min(sample_rate(path), max_rate)
    handle, temporary = tempfile.mkstemp(suffix=".ogg", dir=os.path.dirname(path))
    os.close(handle)
    try:
        decode = subprocess.Popen(
            ["ffmpeg", "-v", "error", "-i", path, "-ac", "1", "-ar", str(rate), "-f", "wav", "-"],
            stdout=subprocess.PIPE,
        )
        encoder = subprocess.run(
            ["oggenc", "-Q", "-q", QUALITY, "-o", temporary, "-"],
            stdin=decode.stdout,
            capture_output=True,
        )
        decode.stdout.close()
        if decode.wait() != 0 or encoder.returncode != 0 or os.path.getsize(temporary) == 0:
            return None
        after = os.path.getsize(temporary)
        # Never a bigger file than the original.
        if after >= before:
            return None
        os.replace(temporary, path)
        return before, after
    except (OSError, subprocess.SubprocessError):
        return None
    finally:
        if os.path.exists(temporary):
            os.remove(temporary)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--resources", default=os.path.join(ROOT, ".local", "horizon-client", VERSION), help="the prepared resources")
    parser.add_argument("--out", default=os.path.join(ROOT, ".local", "private-web", f"stage-{VERSION}"), help="the staging folder")
    parser.add_argument("--music", action="store_true", help="keep music and discs, compressed (default: left out)")
    parser.add_argument("--jobs", type=int, default=3, help="encoders running at once")
    parser.add_argument("--sound-tier", choices=["all", "basic", "split"], default="all", help="sounds to keep (basic: the launcher fetches mobs and caves; split: mobs and caves at 11.025 kHz)")
    parser.add_argument("--keep-langs", choices=["all", "top10"], default="all", help="languages to keep (top10: the launcher fetches the others)")
    args = parser.parse_args()

    missing = tools_missing()
    if missing:
        sys.exit("needs " + ", ".join(missing) + " on the PATH (brew install ffmpeg vorbis-tools)")
    source = os.path.abspath(args.resources)
    if not os.path.isfile(os.path.join(source, "horizon-resources.json")):
        sys.exit(f"{source}: not prepared resources (run horizon-prepare --prepare first)")
    stage = os.path.abspath(args.out)
    local = os.path.join(ROOT, ".local") + os.sep
    if not stage.startswith(local):
        sys.exit(f"the staging folder must be under {local} (it holds Minecraft-derived files)")
    if os.path.exists(stage):
        shutil.rmtree(stage)
    os.makedirs(os.path.dirname(stage), exist_ok=True)
    # Copy-on-write clone where the file system has it (APFS), else a plain copy.
    clone = subprocess.run(["cp", "-cR", source, stage], capture_output=True)
    if clone.returncode != 0:
        shutil.copytree(source, stage, symlinks=True)

    if args.keep_langs == "top10":
        lang = os.path.join(stage, "assets", "minecraft", "lang")
        keep = {f"{code}.json" for code in TOP_LANGS} | {"deprecated.json"}
        for name in os.listdir(lang):
            if name not in keep:
                os.remove(os.path.join(lang, name))
        print(f"Languages kept: {len(os.listdir(lang)) - 1} (the launcher fetches the others)", flush=True)
    sounds = os.path.join(stage, "assets", "minecraft", "sounds")
    if not os.path.isdir(sounds):
        sys.exit(f"{sounds}: no sounds in the prepared resources")
    if not args.music:
        for folder in MUSIC_FOLDERS:
            shutil.rmtree(os.path.join(sounds, folder), ignore_errors=True)
    basic = None
    if args.sound_tier in ("basic", "split"):
        import json
        with open(os.path.join(stage, "assets", "minecraft", "sounds.json"), encoding="utf-8") as f:
            basic = basic_sounds(json.load(f))
    if args.sound_tier == "basic":
        for path in list(sounds_in(sounds)):
            if os.path.relpath(path, sounds).replace(os.sep, "/") not in basic:
                os.remove(path)
    files = sorted(sounds_in(sounds))

    def rate_for(path):
        if args.sound_tier == "split" and os.path.relpath(path, sounds).replace(os.sep, "/") not in basic:
            return STRONG_RATE
        return MAX_RATE
    print(f"Compressing {len(files)} sounds with {args.jobs} encoders…", flush=True)
    before = after = kept = 0
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        for index, result in enumerate(pool.map(lambda p: encode(p, rate_for(p)), files), 1):
            if result is None:
                kept += 1
            else:
                before += result[0]
                after += result[1]
            if index % 500 == 0:
                print(f"  {index}/{len(files)}", flush=True)
    total = sum(os.path.getsize(p) for p in sounds_in(sounds))
    print(f"Re-encoded {len(files) - kept} sounds: {before / 1e6:.1f} MB -> {after / 1e6:.1f} MB; {kept} kept as they were.")
    print(f"Sounds in the staging folder: {total / 1e6:.1f} MB ({stage})")
    print(
        "Package it:\n  cargo run --release -p horizon-prepare -- web-pack --root . "
        f"--resources {os.path.relpath(stage, ROOT)} --out .local/private-web/horizon-{VERSION}-lite-sound.hwp"
    )


if __name__ == "__main__":
    main()
