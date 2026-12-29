#!/usr/bin/env python3
"""Fetch Mojang's touch-control textures into .local/ (personal use only).

The web page no longer needs this: the player's browser fetches the same files from Mojang's
repository itself and checks them against the Git object ids pinned in web/harness.js
(HARNESS_TOUCH_FILES). This tool stays to look at the files, or to refresh those ids for a new
revision (its provenance.json lists them).

Same source and pin as horizon-android's tools/android_bedrock_controls.py (see its
CONTRIBUTING_ANDROID.md): Mojang/bedrock-samples at one exact revision. The files are
Mojang's, not covered by Horizon's licence. They go to .local/private-web/touch/ (git-ignored)
and are never committed (tools/check_public_tree.py rejects them). It also writes
.local/web-dev/touch-textures.json, which the page no longer reads.

    python3 tools/web_touch_textures.py
"""
import base64
from pathlib import Path
import hashlib
import json
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[1]
REVISION = "46ba6ea985fb5a92d79a9419198f10dda14c199d"
REPOSITORY = "https://github.com/Mojang/bedrock-samples.git"
# Files the web overlay uses, relative to resource_pack/textures/.
FILES = [
    "ui/jump.png", "ui/jump_pressed.png",
    "ui/sneak.png", "ui/sneak_pressed.png",
    "ui/sprint.png", "ui/sprint_pressed.png",
    "ui/attack.png", "ui/attack_pressed.png",
    "ui/interact.png", "ui/interact_pressed.png",
    "ui/joystick_frame.png", "ui/joystick_knob.png",
    "ui/pause_icon.png", "ui/more-dots.png", "ui/gear.png",
    "ui/button_borderless_light.png",
    # The top row's buttons: Bedrock's dark HUD square, and its pressed look.
    "ui/button_borderless_dark.png", "ui/button_borderless_darkpressed.png",
    # The top row's icons (chat, inventory, back, camera).
    "ui/comment.png", "ui/inventory_icon.png",
    "ui/arrow_left_white.png",
    "ui/perspective.png",
    # Bedrock's D-pad and its centre jump/sneak, as horizon-android draws them.
    *[f"gui/controls/{name}{suffix}.png"
      for name in ["up", "down", "left", "right", "up_left", "up_right", "jump_dpad", "sneak_dpad"]
      for suffix in ["", "_pressed"]],
    # The HUD atlas: horizon-android crops the chat, F3 and F5 icons from it.
    "gui/gui.png",
]


def git_blob_sha1(data: bytes) -> str:
    """The Git object id of a file's bytes (to verify against the pinned tree)."""
    return hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()


def out_name(relative: str) -> str:
    """ui/jump.png -> jump.png; gui/controls/up.png -> controls_up.png; gui/gui.png -> gui_atlas.png."""
    if relative == "gui/gui.png":
        return "gui_atlas.png"
    if relative.startswith("gui/controls/"):
        return "controls_" + relative.split("/")[-1]
    return relative.split("/")[-1]


def output_dir(root: Path = ROOT) -> Path:
    return root / ".local/private-web/touch"


def write_dev_json(root: Path, texture_map: dict) -> None:
    """Write touch-textures.json into .local/web-dev/ when that folder exists.

    The dev server (web/dev-server.py .local/web-dev) serves it beside the JS
    modules so touchTexturesRead() can fetch it on a phone over --lan.  The file
    holds Mojang's textures as data URLs and is git-ignored; it is only written
    when the dev-build output folder is already present so a fresh checkout that
    has never run the dev build is not surprised by a new directory.
    """
    dev_dir = root / ".local/web-dev"
    if not dev_dir.is_dir():
        return
    dest = dev_dir / "touch-textures.json"
    dest.write_text(json.dumps(texture_map))
    print(f"  touch-textures.json written to {dest} ({len(texture_map)} textures)")


def main() -> None:
    work = ROOT / ".local/private-web/touch-src"
    if not (work / ".git").is_dir():
        work.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["git", "clone", "--filter=blob:none", "--no-checkout", REPOSITORY, str(work)], check=True)
    git = ["git", "-c", f"safe.directory={work.as_posix()}", "-C", str(work)]
    subprocess.run([*git, "fetch", "--depth", "1", "origin", REVISION], check=True)
    subprocess.run([*git, "sparse-checkout", "set", "resource_pack/textures/ui",
                    "resource_pack/textures/gui"], check=True)
    subprocess.run([*git, "checkout", "--detach", REVISION], check=True)
    res = work / "resource_pack/textures"
    out = output_dir()
    out.mkdir(parents=True, exist_ok=True)
    records = []
    texture_map = {}
    for relative in FILES:
        data = (res / relative).read_bytes()
        expected = subprocess.check_output(
            [*git, "rev-parse", f"{REVISION}:resource_pack/textures/{relative}"], text=True).strip()
        if git_blob_sha1(data) != expected:
            raise ValueError(f"Upstream file differs from the pinned Git object: {relative}")
        (out / out_name(relative)).write_bytes(data)
        records.append({"path": out_name(relative), "source": relative, "git_blob": expected,
                        "sha256": hashlib.sha256(data).hexdigest()})
        texture_map[out_name(relative).removesuffix(".png")] = (
            "data:image/png;base64," + base64.b64encode(data).decode()
        )
    shutil.copyfile(work / "LICENSE.md", out / "LICENSE.md")
    (out / "provenance.json").write_text(json.dumps(
        {"repository": REPOSITORY, "revision": REVISION, "files": records}, indent=2))
    write_dev_json(ROOT, texture_map)
    print(f"Prepared {len(records)} Mojang touch textures in {out}")
    print("These are Mojang's files, personal use only. Never commit them.")


if __name__ == "__main__":
    main()
