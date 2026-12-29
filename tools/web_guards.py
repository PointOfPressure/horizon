#!/usr/bin/env python3
"""The checks that make an upstream merge which breaks the browser build fail loudly (docs: tools/web_guards/README.md).

    python3 tools/web_guards.py                       # every static check (needs the wasm32 target and clippy)
    python3 tools/web_guards.py version hooks         # only these; they need neither cargo nor Mojang files
    python3 tools/web_guards.py --page web-client.html           # and the full browser smoke test (web/tests/smoke.mjs)
    python3 tools/web_guards.py --page code.html --boot-only     # and only its boot part (a page without game data)
    python3 tools/web_guards.py calls --update        # accept today's calls into the baseline, after reading them

calls    clippy, for wasm32, over every workspace crate the page compiles: std's filesystem, threads, clocks,
         blocking waits and GPU polls compile for the browser and fail only there. Today's calls are in
         tools/web_guards/calls.baseline; only new ones fail.
version  the block table and the game data package's file list are for research-lock.json's Minecraft version,
         and every table horizon-prepare makes is either shipped to the page or deliberately not.
hooks    every hook the native game installs at startup is installed by the page, or listed as not needed
         (tools/web_guards/hooks.txt).
"""

import argparse
import collections
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HERE = os.path.join(ROOT, "tools", "web_guards")
BASELINE = os.path.join(HERE, "calls.baseline")
HOOKS = os.path.join(HERE, "hooks.txt")
TABLE = os.path.join("crates", "horizon-block-facts", "src", "table.rs")
PREPARED_LIST = os.path.join("crates", "horizon-prepare", "src", "facts.rs")
PAGE_SOURCE = os.path.join("crates", "horizon-client-web", "src")
# The game's own browser entry, which the page runs at startup.
PAGE_FILES = [os.path.join("crates", "horizon-client", "src", "game", "runtime", "browser.rs")]
# Functions of a startup file that the page calls too: what their bodies install, the page installs.
SHARED = {"register_engine_parts": "crates/horizon-client/src/entry.rs"}
# Where the native game installs its hooks before it starts. The page has no `main`, so none of this runs there.
STARTUP = [
    "crates/horizon-game/src/lib.rs",
    "crates/horizon-client/src/entry.rs",
    "crates/horizon-mod-host/src/lib.rs",
    "crates/horizon-mod-host/src/loading.rs",
    "crates/horizon-mod-api/src/wire/wire_resources.rs",
]


def read(path):
    with open(os.path.join(ROOT, path), encoding="utf-8") as f:
        return f.read()


def rows(path):
    """The lines of a list file, without blanks and # comments."""
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as f:
        return [line.rstrip("\n") for line in f if line.strip() and not line.startswith("#")]


# --- calls -------------------------------------------------------------------------------------------------------

def host_only_folders(env):
    """The folders of the repository's crates that only run on the machine that builds (build and proc-macro
    dependencies, code generators): clippy reports them too, and nothing in them reaches the page."""
    def cargo(*command):
        return subprocess.run(["cargo", *command], cwd=ROOT, env=env, check=True, stdout=subprocess.PIPE, text=True).stdout

    tree = cargo("tree", "-p", "horizon-client-web", "--target", "wasm32-unknown-unknown", "-e", "normal,no-proc-macro",
                 "--prefix", "none", "--format", "{p}")
    in_page = {line.split()[0] for line in tree.splitlines() if line.strip()}
    metadata = json.loads(cargo("metadata", "--no-deps", "--format-version", "1"))
    return tuple(os.path.relpath(os.path.dirname(p["manifest_path"]), ROOT).replace(os.sep, "/") + "/"
                 for p in metadata["packages"] if p["name"] not in in_page)


def clippy_calls():
    """A Counter of (file, method, source line) for every disallowed call clippy finds, and where each one is."""
    if not shutil.which("cargo"):
        raise SystemExit("web_guards calls: no cargo here; run it where Rust is (or name the other checks)")
    env = dict(os.environ, CLIPPY_CONF_DIR=HERE)
    target = env.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target")
    env["CARGO_TARGET_DIR"] = os.path.join(target, "web-guards")
    # --force-warn: an #[allow] written for the native build must not hide a call from this check.
    command = ["cargo", "clippy", "--target", "wasm32-unknown-unknown", "-p", "horizon-client-web",
               "--message-format=json", "--", "-A", "warnings", "--force-warn", "clippy::disallowed_methods"]
    done = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE, text=True)
    skipped = host_only_folders(env)
    found, places = collections.Counter(), collections.defaultdict(list)
    for line in done.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") != "compiler-message":
            continue
        message = message["message"]
        if (message.get("code") or {}).get("code") != "clippy::disallowed_methods":
            if message.get("level") == "error":
                print(message.get("rendered", message["message"]), file=sys.stderr)
            continue
        span = next(s for s in message["spans"] if s["is_primary"])
        # A call written by a macro is reported where the macro was used.
        while span.get("expansion"):
            span = span["expansion"]["span"]
        path = os.path.relpath(os.path.normpath(os.path.join(ROOT, span["file_name"])), ROOT).replace(os.sep, "/")
        # Not the repository's code (other people's crates, generated files), or code that runs while building.
        if path.startswith(("..", "/", "target/", *skipped)) or path.endswith("build.rs"):
            continue
        method = re.search(r"`([^`]+)`", message["message"]).group(1)
        text = span["text"][0]["text"].strip() if span["text"] else ""
        key = (path, method, " ".join(text.split()))
        # A crate built for two units reports a place once per unit.
        place = (span["line_start"], span["column_start"])
        if place not in places[key]:
            places[key].append(place)
            found[key] += 1
    if done.returncode:
        raise SystemExit(f"web_guards calls: cargo clippy failed ({done.returncode}); the browser build is broken")
    return found, places


def check_calls(update):
    found, places = clippy_calls()
    if update:
        with open(BASELINE, "w", encoding="utf-8") as f:
            f.write("# Calls that fail in a browser and were there when accepted: count, method, file, source line.\n"
                    "# Written by `python3 tools/web_guards.py calls --update`. A line here is not proof it is safe.\n")
            for (path, method, text), count in sorted(found.items()):
                f.write(f"{count}\t{method}\t{path}\t{text}\n")
        print(f"calls: wrote {sum(found.values())} calls to {os.path.relpath(BASELINE, ROOT)}")
        return []
    if not os.path.exists(BASELINE):
        return ["no baseline: run `python3 tools/web_guards.py calls --update` and review it"]
    accepted = collections.Counter()
    for row in rows(BASELINE):
        count, method, path, text = row.split("\t", 3)
        accepted[(path, method, text)] += int(count)
    problems = []
    for key, count in sorted((found - accepted).items()):
        path, method, text = key
        lines = ", ".join(str(line) for line, _ in sorted(places[key]))
        problems.append(f"{path}:{lines}: new call to {method} ({count}): {text}")
    gone = sum((accepted - found).values())
    print(f"calls: {sum(found.values())} found, {sum(accepted.values())} accepted"
          + (f"; {gone} accepted calls are gone (--update drops them)" if gone else ""))
    return problems


# --- version -----------------------------------------------------------------------------------------------------

def rust_list(source, name):
    match = re.search(rf"const {name}: \[&str; \d+\] = \[(.*?)\];", source, re.S)
    if not match:
        raise SystemExit(f"web_guards version: {PREPARED_LIST} no longer has `const {name}`; update this check")
    return re.findall(r'"([^"]+)"', match.group(1))


def check_version():
    sys.path.insert(0, os.path.join(ROOT, "tools"))
    import web_data_pack

    version = json.loads(read("research-lock.json"))["minecraft"]["version"]
    problems = []

    made_for = re.search(r"^// Minecraft (\S+)$", read(TABLE), re.M)
    if not made_for or made_for.group(1) != version:
        problems.append(
            f"{TABLE} is for Minecraft {made_for.group(1) if made_for else 'an unknown version'}, research-lock.json "
            f"pins {version}: prepare the resources, then run python3 tools/gen_block_facts.py")

    if web_data_pack.DATA_VERSION != version:
        problems.append(
            f"tools/web_data_pack.py: DATA was last checked for {web_data_pack.DATA_VERSION}, research-lock.json pins "
            f"{version}: check the list against a new preparation, then set DATA_VERSION")

    source = read(PREPARED_LIST)
    tables = rust_list(source, "TABLES") + rust_list(source, "WORLDGEN_TABLES")
    folders = [folder.rstrip("/") for folder in rust_list(source, "TABLE_DIRS")]
    shipped, not_shipped = web_data_pack.DATA, web_data_pack.NOT_SHIPPED
    for path in tables + folders:
        if path not in shipped and path not in not_shipped:
            problems.append(f"horizon-prepare makes {path}, and tools/web_data_pack.py lists it in neither DATA nor "
                            "NOT_SHIPPED")
    for path in shipped + list(not_shipped):
        # The manifest is not a table.
        if path not in tables and path not in folders and path != "horizon-resources.json":
            problems.append(f"tools/web_data_pack.py lists {path}, which horizon-prepare no longer makes")

    # What only a machine with prepared resources can see.
    resources = os.path.join(ROOT, ".local", "horizon-client", version)
    if os.path.isfile(os.path.join(resources, "facts.json")):
        generator = os.path.join(ROOT, "tools", "gen_block_facts.py")
        if subprocess.run([sys.executable, generator, "--check", "--facts", os.path.join(resources, "facts.json")]).returncode:
            problems.append(f"{TABLE} does not match {resources}/facts.json")
        for path in shipped:
            if not os.path.exists(os.path.join(resources, path)):
                problems.append(f"the prepared resources lack {path}, which DATA lists")
    else:
        print(f"version: no prepared resources for {version}; the table's contents were not compared")
    if os.path.isfile(web_data_pack.OUT):
        problems += [f"{web_data_pack.OUT}: {p}" for p in web_data_pack.problems(web_data_pack.OUT)]
    print(f"version: checked against Minecraft {version}")
    return problems


# --- hooks -------------------------------------------------------------------------------------------------------

def startup_calls():
    """The `…install…(` and `…register…(` calls in the startup files, without their test modules."""
    found = {}
    for path in STARTUP:
        if not os.path.exists(os.path.join(ROOT, path)):
            raise SystemExit(f"web_guards hooks: {path} is gone; update STARTUP in tools/web_guards.py")
        source = re.split(r"^#\[cfg\(test\)\]\s*\n(?:pub(?:\(crate\))? )?mod \w+ \{", read(path), flags=re.M)[0]
        source = re.sub(r"//.*", "", source)
        for match in re.finditer(r"(?<![\w.:])((?:\w+::)*(?:install|register)(?:_\w*)?)\s*\(", source):
            if re.search(r"\bfn\s+$", source[: match.start()]):
                continue
            name = "::".join(match.group(1).split("::")[-2:])
            found.setdefault(name, path)
    return found


def page_code():
    """The Rust the page runs at startup: its own sources, the browser entry and the shared functions it calls."""
    paths = list(PAGE_FILES)
    for folder, _, names in os.walk(os.path.join(ROOT, PAGE_SOURCE)):
        paths += [os.path.join(folder, name) for name in names if name.endswith(".rs")]
    code = ""
    for path in paths:
        if not os.path.exists(os.path.join(ROOT, path)):
            raise SystemExit(f"web_guards hooks: {path} is gone; update PAGE_FILES in tools/web_guards.py")
        code += re.sub(r"//.*", "", read(path))
    for name, path in SHARED.items():
        if not re.search(rf"\b{name}\s*\(", code):
            continue
        body = re.search(rf"^(?:pub(?:\([\w:]+\))? )?fn {name}\(.*?^\}}", read(path), re.M | re.S)
        if not body:
            raise SystemExit(f"web_guards hooks: {path} no longer has `fn {name}`; update SHARED in tools/web_guards.py")
        code += re.sub(r"//.*", "", body.group(0))
    return code


def check_hooks():
    listed = {}
    for row in rows(HOOKS):
        name, _, why = row.partition(" ")
        listed[name] = why.strip()
    page = page_code()
    problems = []
    found = startup_calls()
    for name, path in sorted(found.items()):
        why = listed.get(name)
        # The name with its module: a bare `register(` would be satisfied by any other registry's.
        called = re.search(rf"(?<!\w){re.escape(name)}\s*\(", page)
        if why is None:
            problems.append(f"{path} calls {name} at startup and the page does not know it: install it in "
                            f"{PAGE_SOURCE}/platform.rs, or say in tools/web_guards/hooks.txt why the page needs not")
        elif why == "page" and not called:
            problems.append(f"{name} is listed as installed by the page, and the page no longer calls it")
        elif why != "page" and called:
            problems.append(f"the page calls {name}: mark it `page` in tools/web_guards/hooks.txt, not {why!r}")
        elif not why:
            problems.append(f"tools/web_guards/hooks.txt: {name} has no reason")
    for name in sorted(set(listed) - set(found)):
        problems.append(f"tools/web_guards/hooks.txt lists {name}, which no startup file calls now: remove it, and "
                        "check what replaced it")
    print(f"hooks: {len(found)} startup calls, {sum(1 for n in found if listed.get(n) == 'page')} installed by the page")
    return problems


# --- smoke -------------------------------------------------------------------------------------------------------

def check_smoke(page, boot_only, extra):
    command = ["node", os.path.join(ROOT, "web", "tests", "smoke.mjs"), page, *extra]
    if boot_only:
        command.append("--boot-only")
    return [] if subprocess.run(command).returncode == 0 else ["the browser smoke test failed (above)"]


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("checks", nargs="*", help="calls, version, hooks (default: all three)")
    parser.add_argument("--update", action="store_true", help="rewrite the calls baseline from the code as it is")
    parser.add_argument("--page", help="a built single-file page to run the browser smoke test on")
    parser.add_argument("--boot-only", action="store_true", help="the smoke test's boot part only (no Mojang download)")
    parser.add_argument("--smoke-arg", action="append", default=[], help="passed to web/tests/smoke.mjs (repeatable)")
    args = parser.parse_args()
    checks = args.checks or ["version", "hooks", "calls"]
    unknown = set(checks) - {"calls", "version", "hooks"}
    if unknown:
        parser.error(f"unknown check: {', '.join(sorted(unknown))}")
    failed = []
    for name in checks:
        problems = {"version": check_version, "hooks": check_hooks, "calls": lambda: check_calls(args.update)}[name]()
        failed += [f"{name}: {p}" for p in problems]
    if args.page:
        failed += [f"smoke: {p}" for p in check_smoke(args.page, args.boot_only, args.smoke_arg)]
    if failed:
        print(f"\nWEB GUARDS FAILED ({len(failed)}):", *failed, sep="\n  ", file=sys.stderr)
        sys.exit(1)
    print("web guards passed")


if __name__ == "__main__":
    main()
