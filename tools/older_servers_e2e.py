#!/usr/bin/env python3
"""Join real vanilla servers of older releases through the protocol adapter.

For each release: download Mojang's server jar (to a temp folder, never into the tree), start it in
offline mode, run the `protocol_probe` example against it with HORIZON_PROBE_VERSION set (login,
configuration, then play: every packet decoded for a few seconds), and check it joined and decoded
everything. `--control` also runs the probe without the adapter, which a server of another protocol
must refuse (`multiplayer.disconnect.incompatible`): that shows the adapter is what makes it work.

    python3 tools/older_servers_e2e.py 1.21.10 1.21.11 26.1.2 26.2
    python3 tools/older_servers_e2e.py --control 26.2

Needs Java (the release's own: 21 for 1.21.x, newer for 26.x), network access to Mojang, and cargo.
This drives the adapter in horizon-protocol on a native socket. The browser connection (crates/
horizon-client-web/src/connect.rs) uses the same adapter but is not run here.
"""
import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
# Typed at the server's console once the probe is in play, so more kinds of packets reach it than an idle
# world sends: chat, titles, items, effects, mobs, blocks, weather, boss bars, scoreboards, particles, sounds.
STIMULI = [
    "say hello", 'tellraw @a {"text":"hi","color":"green"}', 'title @a title {"text":"T"}',
    "give @a minecraft:diamond_sword", "give @a minecraft:golden_apple 3", "give @a minecraft:potion",
    "give @a minecraft:player_head", 'give @a minecraft:stick[custom_name=\'{"text":"Named"}\']', "effect give @a minecraft:speed 30 1", "xp add @a 30 points",
    "gamemode creative @a", "time set midday", "weather rain", "difficulty hard",
    "summon minecraft:creeper ~3 ~ ~", "summon minecraft:cow ~ ~ ~3", "summon minecraft:villager ~-3 ~ ~",
    "summon minecraft:armor_stand ~ ~ ~-3", "summon minecraft:item_display ~ ~2 ~",
    "setblock ~ ~2 ~ minecraft:chest", "fill ~1 ~ ~1 ~3 ~2 ~3 minecraft:stone", "setblock ~ ~4 ~ minecraft:oak_sign",
    "particle minecraft:heart ~ ~1 ~ 1 1 1 0 20", "playsound minecraft:entity.pig.ambient master @a",
    'bossbar add t {"text":"B"}', "bossbar set minecraft:t players @a",
    "scoreboard objectives add t dummy", "scoreboard objectives setdisplay sidebar t",
    "scoreboard players set @a t 5", "advancement grant @a only minecraft:story/root",
    "recipe give @a *", "tp @a ~ ~5 ~", "kill @e[type=minecraft:cow]",
]


def fetch_json(url):
    with urllib.request.urlopen(url, timeout=30) as r:
        return json.load(r)


def pinned_registries(work):
    """registries.json of the pinned release, made by Mojang's data generator: the item names to check the
    probe's items against. The version comes from horizon-core."""
    source = open(os.path.join(ROOT, "crates/horizon-core/src/version.rs")).read()
    pinned = re.search(r'VANILLA_VERSION: &str = "([^"]+)"', source).group(1)
    versions = {v["id"]: v["url"] for v in fetch_json(MANIFEST)["versions"]}
    jar = os.path.join(work, "pinned.jar")
    urllib.request.urlretrieve(fetch_json(versions[pinned])["downloads"]["server"]["url"], jar)
    subprocess.run(
        ["java", "-DbundlerMainClass=net.minecraft.data.Main", "-jar", jar, "--reports", "--output", os.path.join(work, "pinned")],
        cwd=work, check=True, capture_output=True,
    )
    return os.path.join(work, "pinned", "reports", "registries.json")


def pinned_block_states(work):
    """{state id: block name} of the pinned release (the blocks report the same run made)."""
    with open(os.path.join(work, "pinned", "reports", "blocks.json")) as f:
        blocks = json.load(f)
    return {state["id"]: name for name, block in blocks.items() for state in block["states"]}


# Names a block or item had in older releases and the pinned one gives another (26.x made copper chains and
# called the iron one iron_chain).
RENAMED = {"minecraft:chain": "minecraft:iron_chain"}


def old_block_names(work):
    with open(os.path.join(work, "gen", "reports", "registries.json")) as f:
        return sorted(n for n in json.load(f)["minecraft:block"]["entries"] if n != "minecraft:air")


# --stability: the probe walks, jumps and swings like a player while this keeps things happening around it: mobs
# to spawn and die, TNT, end crystals going off, respawn anchors set. Commands run at the player (`execute at @p`).
STABILITY_SETUP = [
    "gamemode survival @a", "difficulty hard",
    # A dead player is put back in place over and over, which is no rubber band: nothing may kill the bot.
    "effect give @a minecraft:resistance infinite 255 true", "effect give @a minecraft:regeneration infinite 255 true",
    "give @a minecraft:diamond_sword",
    "give @a minecraft:end_crystal 8", "give @a minecraft:respawn_anchor 4", "give @a minecraft:glowstone 4",
]
STABILITY_ROUND = [
    # Far enough, and mobs standing still, that nothing pushes the bot: it does not apply knock-back, so the
    # server would pull it back. The packets (spawns, equipment, explosions, effects) all still come.
    "execute at @p run summon minecraft:zombie ~30 ~ ~ {NoAI:1b}", "execute at @p run summon minecraft:skeleton ~-30 ~ ~ {NoAI:1b}",
    "execute at @p run summon minecraft:end_crystal ~ ~ ~30", "execute at @p run setblock ~30 ~ ~ minecraft:respawn_anchor[charges=4]",
    "execute at @p run summon minecraft:tnt ~ ~ ~-30 {fuse:20}", "execute at @p run summon minecraft:creeper ~30 ~ ~30 {Fuse:5,ignited:1b,NoAI:1b}",
    "kill @e[type=minecraft:end_crystal]", "kill @e[type=minecraft:zombie]", "kill @e[type=minecraft:skeleton]",
    "execute at @p run particle minecraft:explosion_emitter ~ ~1 ~", "playsound minecraft:entity.generic.explode master @a",
]


# What a block needs under it to stay where it is set (stone suits most).
SUPPORT = {
    "minecraft:cactus": "minecraft:sand", "minecraft:sugar_cane": "minecraft:sand",
    "minecraft:bamboo": "minecraft:dirt", "minecraft:chorus_flower": "minecraft:end_stone",
    "minecraft:chorus_plant": "minecraft:end_stone", "minecraft:fire": "minecraft:netherrack",
    "minecraft:soul_fire": "minecraft:soul_sand", "minecraft:kelp": "minecraft:water",
    "minecraft:kelp_plant": "minecraft:water",
}


# Blocks the server turns into another (or removes) when one is set on its own, so the other is what arrives:
# farmland and paths under a block, plants that become their heads, kelp and cane that need water, a creaking
# heart that needs a pale oak log beside it.
SERVER_REWRITES = {
    "minecraft:creaking_heart", "minecraft:big_dripleaf_stem", "minecraft:cave_vines_plant", "minecraft:dirt_path", "minecraft:farmland",
    "minecraft:kelp", "minecraft:kelp_plant", "minecraft:sugar_cane", "minecraft:twisting_vines_plant",
    "minecraft:weeping_vines_plant",
}


# --gear: mobs that spawn with random armor and weapons (enchanted at hard difficulty), standing still far away,
# so their equipment packets carry real item components (enchantments, dyed colours, trims) in the release's layout.
GEAR_MOBS = [
    "zombie", "skeleton", "wither_skeleton", "piglin", "piglin_brute", "zombified_piglin", "drowned", "husk",
    "stray", "vindicator", "pillager", "evoker", "illusioner", "zombie_villager",
]


def feature_gated(release, name):
    """Blocks and items an experimental data pack held back in the release, so the server will not place or give
    them: the pale garden and the creaking (1.21.4), resin (1.21.4), and the 1.21 content in 1.20.5 and 1.20.6
    (tuff variants, copper bulbs, grates, doors and trapdoors, the crafter, the heavy core, the trial spawner, the
    vault, the mace, the breeze, wind charges, trial keys and the new armor trims and pottery sherds)."""
    if release in ("1.21.2", "1.21.3", "1.21", "1.21.1"):
        return any(word in name for word in ("pale_", "creaking", "resin", "closed_eyeblossom", "open_eyeblossom"))
    if release in ("1.20.5", "1.20.6"):
        return any(
            word in name
            for word in (
                "tuff_", "polished_tuff", "chiseled_tuff", "chiseled_copper", "copper_bulb", "copper_door",
                "copper_grate", "copper_trapdoor", "crafter", "heavy_core", "trial_spawner", "vault",
                "bogged", "bolt_armor", "breeze", "flow_", "guster", "mace", "ominous", "scrape_pottery", "trial_key",
                "wind_charge",
            )
        )
    return False


def block_position(i):
    """A spot for the i-th block: a grid of free air near the player, every other block, in loaded chunks."""
    return (-56 + 2 * (i % 56), -50, -56 + 2 * (i // 56))


def old_item_names(server_jar, work):
    """Every item the release has, by name: its own data generator's registries report."""
    subprocess.run(
        ["java", "-DbundlerMainClass=net.minecraft.data.Main", "-jar", server_jar, "--reports", "--output", os.path.join(work, "gen")],
        cwd=work, check=True, capture_output=True,
    )
    with open(os.path.join(work, "gen", "reports", "registries.json")) as f:
        return sorted(n for n in json.load(f)["minecraft:item"]["entries"] if n != "minecraft:air")


def expected_items():
    """(name, count) of every item the stimuli give: `give @a minecraft:diamond_sword` or `... 3`."""
    items = []
    for command in STIMULI:
        m = re.fullmatch(r"give @a (minecraft:\w+)(?:\[.*\])?(?: (\d+))?", command)
        if m:
            items.append((m.group(1), int(m.group(2) or 1)))
    return items


def build_probe():
    subprocess.run(
        ["cargo", "build", "-p", "horizon-protocol", "--example", "protocol_probe"],
        cwd=ROOT,
        check=True,
    )
    target = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
    return os.path.join(target, "debug", "examples", "protocol_probe")


def run_release(release, port, probe, control, seconds, stimulate, registries, all_items, all_blocks, states, stability=False, gear=False):
    versions = {v["id"]: v["url"] for v in fetch_json(MANIFEST)["versions"]}
    if release not in versions:
        return False, f"{release}: not in Mojang's version manifest"
    jar_url = fetch_json(versions[release])["downloads"]["server"]["url"]
    work = tempfile.mkdtemp(prefix=f"older-server-{release}-")
    server = None
    try:
        jar = os.path.join(work, "server.jar")
        urllib.request.urlretrieve(jar_url, jar)
        with zipfile.ZipFile(jar) as z:
            info = json.loads(z.read("version.json"))
        with open(os.path.join(work, "eula.txt"), "w") as f:
            f.write("eula=true\n")
        with open(os.path.join(work, "server.properties"), "w") as f:
            f.write(
                f"online-mode=false\nserver-port={port}\nview-distance=4\n"
                "simulation-distance=4\nlevel-type=minecraft\\:flat\nspawn-protection=0\nwhite-list=false\nenforce-whitelist=false\n"
            )
        log = open(os.path.join(work, "server.log"), "w")
        server = subprocess.Popen(
            ["java", "-Xmx700m", "-jar", "server.jar", "nogui"], cwd=work, stdout=log, stderr=log,
            stdin=subprocess.PIPE, text=True,
        )
        for _ in range(180):
            if "Done (" in open(os.path.join(work, "server.log")).read():
                break
            if server.poll() is not None:
                return False, f"{release}: the server stopped at start-up"
            time.sleep(1)
        else:
            return False, f"{release}: the server did not start in 3 minutes"

        def probe_run(adapted):
            env = dict(os.environ)
            env.pop("HORIZON_PROBE_VERSION", None)
            if adapted:
                env["HORIZON_PROBE_VERSION"] = release
            return subprocess.run(
                [probe, f"127.0.0.1:{port}", str(seconds)],
                capture_output=True, text=True, timeout=seconds + 60, env=env,
            )

        names = [n for n in old_item_names(jar, work) if not feature_gated(release, n)] if (all_items or all_blocks) else []
        blocks = [n for n in old_block_names(work) if not feature_gated(release, n)] if all_blocks else []
        if stimulate:
            env = dict(os.environ, HORIZON_PROBE_VERSION=release)
            if stability:
                env["HORIZON_PROBE_WALK"] = "1"
            # The output goes to a file: a pipe nobody reads fills up, the probe then stops on its next line and
            # stops answering the server's keep-alives.
            probe_out = open(os.path.join(work, "probe.out"), "w")
            running = subprocess.Popen(
                [probe, f"127.0.0.1:{port}", str(seconds), registries],
                stdout=probe_out, stderr=subprocess.STDOUT, text=True, env=env,
            )
            for _ in range(60):
                if "joined the game" in open(os.path.join(work, "server.log")).read():
                    break
                time.sleep(0.5)
            time.sleep(5)  # the chunks around the player are on their way: wait for them
            if all_blocks:
                for i, name in enumerate(blocks):
                    x, y, z = block_position(i)
                    # Many blocks break at once when nothing holds them: a floor under each, and a ceiling over it
                    # for what hangs.
                    floor = SUPPORT.get(name, "minecraft:stone")
                    server.stdin.write(
                        f"setblock {x} {y - 1} {z} {floor}\nsetblock {x} {y + 1} {z} minecraft:stone\n"
                        f"setblock {x} {y} {z} {name}\n"
                    )
                    server.stdin.flush()
                    time.sleep(0.01)
            if all_items:
                # Every item of the release in turn, cleared after each so the inventory never fills.
                for name in names:
                    server.stdin.write(f"give @a {name}\nclear @a\n")
                    server.stdin.flush()
                    time.sleep(0.01)
            if gear:
                server.stdin.write("difficulty hard\ngamemode creative @a\n")
                for _ in range(6):
                    for mob in GEAR_MOBS:
                        server.stdin.write(f"execute at @p run summon minecraft:{mob} ~{20 + _ * 3} ~ ~{-20 + _ * 7} {{NoAI:1b,PersistenceRequired:1b}}\n")
                        server.stdin.flush()
                        time.sleep(0.05)
                    time.sleep(1)
                server.stdin.write("kill @e[type=!minecraft:player]\n")
                server.stdin.flush()
            elif stability:
                for command in STABILITY_SETUP:
                    server.stdin.write(command + "\n")
                    server.stdin.flush()
                while running.poll() is None:
                    if os.environ.get("OLDER_SERVERS_CALM"):  # nothing but the walking
                        time.sleep(0.5)
                        continue
                    for command in STABILITY_ROUND:
                        server.stdin.write(command + "\n")
                        server.stdin.flush()
                        time.sleep(0.4)
            elif not (all_blocks or all_items or gear):
                for command in STIMULI:
                    server.stdin.write(command + "\n")
                    server.stdin.flush()
                    time.sleep(0.25)
            running.wait(timeout=seconds + 60)
            probe_out.close()
            with open(os.path.join(work, "probe.out")) as f:
                stdout = f.read()
            if os.environ.get("OLDER_SERVERS_KEEP"):  # keep the probe's output and the server's log for a look
                shutil.copy(os.path.join(work, "probe.out"), os.environ["OLDER_SERVERS_KEEP"] + f".{release}.probe")
                shutil.copy(os.path.join(work, "server.log"), os.environ["OLDER_SERVERS_KEEP"] + f".{release}.server")
            done = subprocess.CompletedProcess(running.args, running.returncode, stdout, "")
        else:
            done = probe_run(True)
        out = done.stdout + done.stderr
        problems = []
        if done.returncode != 0:
            why = [l for l in open(os.path.join(work, "server.log")).read().splitlines()
                   if re.search(r"lost connection|Disconnect|Timed out|kicked|Exception|can't keep up", l)]
            problems.append(f"the probe stopped: {done.stderr.strip()[-200:]} (server log: {' | '.join(why[-4:])})")
        if "logged in as" not in out:
            problems.append("it never logged in")
        batches = re.search(r"^(\d+) chunk batches$", out, re.M)
        if not batches or int(batches.group(1)) == 0:
            problems.append(f"no chunk batch arrived (output ends: {out.strip()[-160:]!r})")
        note_items = ""
        if stability:
            m = re.search(r"^stability: (\d+) ticks walked, (\d+) jumps, (\d+) swings, (\d+) rubber bands, worst tick lateness (\d+) ms, slowest packet (\d+) ms", out, re.M)
            if not m:
                problems.append(f"the probe printed no stability summary (output ends: {out.strip()[-300:]!r})")
            else:
                ticks, jumps, swings, bands, late, slow = map(int, m.groups())
                note_items = f", walked {ticks} ticks ({jumps} jumps, {swings} swings): {bands} rubber bands, worst tick {late} ms late, slowest packet {slow} ms"
                if ticks < 100:
                    problems.append(f"only {ticks} ticks walked")
                if bands > max(3, ticks // 50):
                    why = [l.split("]: ", 1)[-1] for l in open(os.path.join(work, "server.log")).read().splitlines() if "moved" in l.lower() or "wrongly" in l.lower() or "too quickly" in l.lower()]
                    problems.append(f"{bands} rubber bands in {ticks} ticks: the server keeps putting the player back (server log: {' | '.join(sorted(set(why))[:4])})")
                if slow > 150:
                    problems.append(f"a packet took {slow} ms to translate and read: that is a frame hitch")
        if all_blocks:
            arrived = {}
            for m in re.finditer(r"^block (-?\d+) (-?\d+) (-?\d+) (\d+)$", out, re.M):
                arrived.setdefault((int(m.group(1)), int(m.group(2)), int(m.group(3))), set()).add(states.get(int(m.group(4)), "?"))
            wrong = []
            rewritten = [n for n in blocks if n in SERVER_REWRITES]
            for i, name in enumerate(blocks):
                want = RENAMED.get(name, name)
                seen_here = arrived.get(block_position(i), set())
                # Concrete powder next to water (a neighbour's flowing water) sets into concrete.
                if name.endswith("_concrete_powder") and name.replace("_powder", "") in seen_here:
                    continue
                if name not in SERVER_REWRITES and want not in seen_here:
                    wrong.append(f"{name} (became {', '.join(sorted(arrived.get(block_position(i), {'nothing'})))})")
            if wrong:
                problems.append(f"{len(wrong)} of {len(blocks)} blocks did not arrive as themselves: " + "; ".join(wrong[:80]))
            note_items = (
                f", {len(blocks) - len(rewritten)} blocks arrive as themselves ({len(rewritten)} the server rewrites when set alone)"
                if not wrong else ""
            )
        if all_items:
            seen_names = {m.group(1) for m in re.finditer(r"^item (\S+) x\d+ slot", out, re.M)}
            lost = [n for n in names if RENAMED.get(n, n) not in seen_names]
            if lost:
                problems.append(f"{len(lost)} of {len(names)} items did not arrive under their own name: " + ", ".join(lost[:25]))
            note_items = locals().get("note_items", "") + (f", all {len(names)} items arrive by name" if not lost else "")
        if not (all_blocks or all_items or stability or gear) and stimulate:
            note_items = ""
            seen = {(m.group(1), int(m.group(2))) for m in re.finditer(r"^item (\S+) x(\d+) slot", out, re.M)}
            lost = [f"{name} x{count}" for name, count in expected_items() if (name, count) not in seen]
            # `recipe give @a *`: the recipe book is told the whole book, as displays (vanilla has about 1100).
            shown = max((int(m.group(1)) for m in re.finditer(r"^recipes (\d+) replace=", out, re.M)), default=0)
            if shown < 500:
                problems.append(f"the recipe book was told only {shown} recipes after `recipe give @a *`")
            else:
                note_items += f", recipe book of {shown}"
            if lost:
                problems.append("items given but not seen under that name and count: " + ", ".join(lost))
            if re.search(r"^item \? ", out, re.M):
                problems.append("an item arrived with an id the pinned registry does not have")
        errors = [
            l for l in out.splitlines()
            if "ERRORS" in l or "decode error" in l or "sections:" in l or l.startswith("warning: Horizon: could not translate")
        ]
        if errors:
            groups = {}
            for line in errors:
                groups.setdefault(re.sub(r"-?\d+", "N", line.strip()), []).append(line.strip())
            problems.append(
                f"{len(errors)} decode problem(s) of {len(groups)} kind(s):\n    "
                + "\n    ".join(f"{len(v)}x {v[0]}" for v in list(groups.values())[:12])
            )
        packets = sum(int(l.split()[-1]) for l in out.splitlines() if len(l.split()) == 2 and l.split()[-1].isdigit())
        kinds = sum(1 for l in out.splitlines() if len(l.split()) >= 2 and l.split()[1].isdigit() and "_" in l.split()[0])
        note = f"{release} (protocol {info['protocol_version']}): {packets} packets of {kinds} kinds" + (note_items if stimulate else "")
        if control:
            refused = probe_run(False)
            text = refused.stdout + refused.stderr
            if refused.returncode == 0 or "incompatible" not in text:
                problems.append("without the adapter the server did not refuse the client")
            else:
                note += ", refused without the adapter"
        return (not problems), (note if not problems else f"{release}: " + "; ".join(problems))
    finally:
        if server and server.poll() is None:
            server.terminate()
            try:
                server.wait(timeout=20)
            except subprocess.TimeoutExpired:
                server.kill()
        shutil.rmtree(work, ignore_errors=True)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("releases", nargs="+", help="release names, e.g. 1.21.10 26.2")
    ap.add_argument("--control", action="store_true", help="also check the server refuses the client without the adapter")
    ap.add_argument("--seconds", type=int, default=15, help="how long to stay in play (default 30)")
    ap.add_argument("--all-items", action="store_true", help="give the player every item the release has, one at a time, and check each arrives under its own name")
    ap.add_argument("--gear", action="store_true", help="spawn mobs with random armor and weapons and check their equipment decodes")
    ap.add_argument("--stability", action="store_true", help="walk, jump and swing like a player for --seconds while mobs, TNT, end crystals and anchors go off; report rubber bands, lateness and the slowest packet")
    ap.add_argument("--all-blocks", action="store_true", help="set every block the release has in the world, and check each reaches the player as itself")
    ap.add_argument("--quiet", action="store_true", help="do not type commands at the server (an idle world)")
    ap.add_argument("--port", type=int, default=25620)
    args = ap.parse_args()
    probe = build_probe()
    failed = 0
    scratch = tempfile.mkdtemp(prefix="older-servers-")
    try:
        registries = pinned_registries(scratch)
        states = pinned_block_states(scratch)
        for i, release in enumerate(args.releases):
            ok, note = run_release(release, args.port + i, probe, args.control, args.seconds, not args.quiet, registries, args.all_items, args.all_blocks, states, args.stability, args.gear)
            print(("ok   " if ok else "FAIL ") + note, flush=True)
            failed += not ok
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
