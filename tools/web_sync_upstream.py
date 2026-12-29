#!/usr/bin/env python3
"""Merge horizon-rust/horizon into the web port in small steps (docs/web-upstream.md).

    python3 tools/web_sync_upstream.py dry-run            # measure, on a throwaway branch
    python3 tools/web_sync_upstream.py merge              # merge, one checkpoint at a time
    python3 tools/web_sync_upstream.py continue           # after resolving a conflict or fixing a check
    python3 tools/web_sync_upstream.py abort              # drop the step in progress
    python3 tools/web_sync_upstream.py inventory [--check|--summary]

Exit codes: 0 done, 1 error or stale inventory, 3 stopped on conflicts, 4 stopped on a failed check.

The script never compiles unless asked (--cargo or --compile-cmd), and never pushes.
"""

import argparse
import collections
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

UPSTREAM = "upstream"
UPSTREAM_URL = "https://github.com/horizon-rust/horizon.git"
EDITS_DOC = "docs/web-upstream-edits.md"
ENTRY_CRATE = "crates/horizon-client-web"
# Without rerere a resolution is typed again at the next step that touches the same lines.
MERGE_CONFIG = [
    "-c", "rerere.enabled=true", "-c", "rerere.autoupdate=true",
    "-c", "merge.conflictstyle=zdiff3", "-c", "merge.renamelimit=40000",
]
NODE_CHECKS = (
    "catalogue harness hero langs mods-builtin mojang-assets-worker msauth plugins"
    " profile-account site sounds versions"
).split()
PROTECTED_BRANCHES = {"browser-port", "main", "master"}


def run(args, cwd, check=True, capture=True, env=None):
    result = subprocess.run(
        args, cwd=str(cwd), env=env, text=True, errors="replace",
        stdout=subprocess.PIPE if capture else None,
        stderr=subprocess.PIPE if capture else None,
    )
    if check and result.returncode:
        sys.exit("error: {}\n{}{}".format(" ".join(args), result.stdout or "", result.stderr or ""))
    return result


def git(cwd, *args, **kwargs):
    return run(["git", "-c", "core.quotepath=false", *args], cwd, **kwargs).stdout


# --- which crates the page runs -------------------------------------------------------------

def cfg_holds(expression):
    """Whether a `cfg(...)` target key holds for wasm32-unknown-unknown."""
    tokens = re.findall(r'[A-Za-z_]\w*|"[^"]*"|[(),=]', expression)
    values = {"target_arch": "wasm32", "target_os": "unknown", "target_family": "wasm",
              "target_pointer_width": "32"}

    def parse(i):
        name = tokens[i]
        if i + 1 < len(tokens) and tokens[i + 1] == "(":
            args, i = [], i + 2
            while tokens[i] != ")":
                value, i = parse(i)
                args.append(value)
                if tokens[i] == ",":
                    i += 1
            if name == "not":
                return not args[0], i + 1
            if name == "any":
                return any(args), i + 1
            if name == "all":
                return all(args), i + 1
            return args[0], i + 1  # cfg(...)
        if i + 1 < len(tokens) and tokens[i + 1] == "=":
            return values.get(name) == tokens[i + 2].strip('"'), i + 3
        return name == "wasm", i + 1

    return parse(0)[0]


def manifest_deps(text):
    """(dependencies the wasm build links, those that are unconditional) as {name: path or None}."""
    linked, plain = {}, set()
    section, table_name = None, None
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("["):
            section, table_name = None, None
            header = line.strip("[]")
            match = re.match(r"""(?:target\.(['"])(.*)\1\.)?dependencies(?:\.([\w-]+))?$""", header)
            if match and (not match.group(2) or cfg_holds(match.group(2))):
                section = "target" if match.group(2) else "plain"
                table_name = match.group(3)
                if table_name:
                    linked[table_name] = None
            continue
        if not section or line.startswith("#"):
            continue
        if table_name:
            match = re.match(r'path\s*=\s*"([^"]+)"', line)
            if match:
                linked[table_name] = match.group(1)
            continue
        match = re.match(r"([\w-]+)(?:\.workspace)?\s*=\s*(.*)", line)
        if match:
            path = re.search(r'\bpath\s*=\s*"([^"]+)"', match.group(2))
            linked[match.group(1)] = path.group(1) if path else None
            if section == "plain" and "optional = true" not in match.group(2):
                plain.add(match.group(1))
    return linked, plain


def page_crates(root):
    """{crate folder: unconditional dependency names} for the crates the page links."""
    found, queue = {}, [ENTRY_CRATE]
    while queue:
        folder = queue.pop()
        manifest = root / folder / "Cargo.toml"
        if folder in found or not manifest.is_file():
            continue
        linked, plain = manifest_deps(manifest.read_text(encoding="utf-8"))
        found[folder] = plain
        for path in linked.values():
            if path:
                queue.append(os.path.normpath(os.path.join(folder, path)).replace(os.sep, "/"))
    return found


# --- mechanical rewrites ----------------------------------------------------------------------

TIME_NAMES = {"Instant", "SystemTime", "UNIX_EPOCH"}
FS_NAMES = ("read|read_to_string|read_dir|metadata|symlink_metadata|write|create_dir_all|create_dir"
            "|remove_file|remove_dir_all|rename|copy|canonicalize")
KEEP_MARK = "web-sync: keep std"
TEST_PATH = re.compile(r"(^|/)(tests|examples|benches)/|(_tests?|/tests|/test_[^/]*|harness[^/]*)\.rs$"
                       r"|/(test_[^/]*|[^/]*fixture[^/]*)(/|\.rs$)")
REVIEW = [
    ("thread (run inline, or horizon_threads::spawn_detached for finite jobs)",
     r"\bthread::(spawn|scope|Builder)\b"),
    ("std clock in a crate without web-time", r"\bstd::time::(Instant|SystemTime)\b"),
    ("thread sleep", r"(?<!std::)\bthread::sleep\b"),
    ("blocking wait", r"\b(recv_timeout|Condvar|block_on)\b"),
    ("std::fs through an import (horizon_files)", r"(?<![\w:])fs::(%s|File|OpenOptions)\b" % FS_NAMES),
    ("Path asks the real filesystem (horizon_files::exists and friends)",
     r"\.(exists|try_exists|is_file|is_dir|read_dir|canonicalize|symlink_metadata)\(\)"),
    ("process, socket or env path", r"std::(net::(Tcp|Udp)|process::Command|env::(temp_dir|current_dir|current_exe))"),
    ("std::time by module", r"use std::time;|(?<![\w:])std::\{[^}]*\btime\b\s*[,}]"),
]


def test_start(text):
    """The line number of the file's inline test module, past which nothing runs in the page."""
    match = re.search(r"^#\[cfg\(test\)\]\n(?:#\[[^\n]*\]\n)*(?:pub(?:\(\w+\))? )?mod \w+ \{", text, re.M)
    return text.count("\n", 0, match.start()) + 1 if match else 1 << 30


def split_time(body):
    names = [n.strip() for n in body.split(",") if n.strip()]
    web = [n for n in names if n.split()[0] in TIME_NAMES]
    return web, [n for n in names if n not in web]


def brace(names):
    return names[0] if len(names) == 1 else "{" + ", ".join(names) + "}"


def rewrite_group(match):
    indent, vis, body = match.group(1), match.group(2) or "", match.group(3)
    web, std = split_time(body)
    if not web:
        return match.group(0)
    lines = ["{}{}use std::time::{};".format(indent, vis, brace(std))] if std else []
    return "\n".join(lines + ["{}{}use web_time::{};".format(indent, vis, brace(web))])


def rewrite_nested(match):
    indent, vis, body = match.group(1), match.group(2) or "", match.group(3)
    found = []

    def take(time):
        web, std = split_time(time.group(1) or time.group(2))
        found.extend(web)
        return "time::{}, ".format(brace(std)) if std else ""

    body = re.sub(r"(?<![\w:])time::(?:\{([^{}]*)\}|(\w+))\s*,?\s*", take, body)
    if not found:
        return match.group(0)
    body = re.sub(r",\s*$", "", body.rstrip())
    rest = "{}{}use std::{{{}}};\n".format(indent, vis, body) if body.strip() else ""
    return rest + "{}{}use web_time::{};".format(indent, vis, brace(found))


USE_PATTERNS = [
    (re.compile(r"^([ \t]*)(pub(?:\([a-z]+\))? )?use std::time::\{([^{}]*)\};", re.M), rewrite_group),
    (re.compile(r"^([ \t]*)(pub(?:\([a-z]+\))? )?use std::\{((?:[^{};]|\{(?:[^{};]|\{[^{};]*\})*\})*)\};",
                re.M), rewrite_nested),
]


def rewrite_text(text, added, deps):
    """Apply the safe rewrites to the `added` line numbers (1-based) of a page crate's source.

    `deps` are the crate's unconditional dependencies. Lines the merge did not bring in are left
    alone, so a std call the port keeps on purpose stays as it is."""
    end = test_start(text)
    added = {n for n in added if n < end}
    counts = collections.Counter()
    if not added:
        return text, counts
    lines = text.split("\n")
    rules = []
    if "web-time" in deps:
        rules.append(("time", r"\bstd::time::(Instant|SystemTime|UNIX_EPOCH)\b", r"web_time::\1"))
    if "horizon-threads" in deps:
        rules.append(("sleep", r"\bstd::thread::sleep\(", "horizon_threads::sleep("))
    if "horizon-files" in deps:
        rules.append(("fs", r"\bstd::fs::((?:%s)\(|(?:File|OpenOptions)::)" % FS_NAMES, r"horizon_files::\1"))
    for n in added:
        line = lines[n - 1]
        if KEEP_MARK in line or line.lstrip().startswith("//"):
            continue
        for name, pattern, replacement in rules:
            line, hits = re.subn(pattern, replacement, line)
            counts[name] += hits
        lines[n - 1] = line
    text = "\n".join(lines)
    if "web-time" not in deps:
        return text, counts
    # A `use` group can span lines the merge only partly brought in: rewrite it if any line is new.
    # Last first, so a split that adds a line does not move the statements still to visit.
    for pattern, transform in USE_PATTERNS:
        for match in reversed(list(pattern.finditer(text))):
            first = text.count("\n", 0, match.start()) + 1
            last = first + match.group(0).count("\n")
            if KEEP_MARK in match.group(0) or added.isdisjoint(range(first, last + 1)):
                continue
            new = transform(match)
            if new != match.group(0):
                counts["time"] += 1
                text = text[:match.start()] + new + text[match.end():]
    return text, counts


def added_lines(root):
    """{path: line numbers new against HEAD} for the Rust files in the working tree."""
    diff = git(root, "diff", "-U0", "-M", "--no-color", "--diff-filter=AMR", "HEAD", "--", "*.rs")
    added, path = collections.defaultdict(set), None
    for line in diff.split("\n"):
        if line.startswith("+++ "):
            path = line[6:].rstrip("\t") if line.startswith("+++ b/") else None
        elif path and line.startswith("@@"):
            match = re.search(r"\+(\d+)(?:,(\d+))?", line)
            start, count = int(match.group(1)), int(match.group(2) or 1)
            added[path].update(range(start, start + count))
    return added


def apply_rewrites(root):
    """Rewrite the merge's new lines; return (counts, changed paths, things to look at)."""
    crates = page_crates(root)
    totals, changed, review = collections.Counter(), [], []
    for path, lines in sorted(added_lines(root).items()):
        crate = "/".join(path.split("/")[:2])
        if crate not in crates or TEST_PATH.search(path) or path.endswith("build.rs"):
            continue
        file = root / path
        text = file.read_text(encoding="utf-8")
        new, counts = rewrite_text(text, lines, crates[crate])
        if new != text:
            file.write_text(new, encoding="utf-8")
            changed.append(path)
            totals.update(counts)
            if counts["time"] and re.search(r"\.(modified|created|accessed)\(\)", new):
                review.append((path, 0, "file times are compared here: std's UNIX_EPOCH/SystemTime may be needed"))
        end = test_start(text)
        source = text.split("\n")
        for n in sorted(lines):
            if n >= end or n > len(source) or source[n - 1].lstrip().startswith("//"):
                continue
            for reason, pattern in REVIEW:
                if re.search(pattern, source[n - 1]):
                    review.append((path, n, reason))
                    break
    return totals, changed, review


# --- checkpoints and checks ---------------------------------------------------------------------

def fetch(root):
    if UPSTREAM not in git(root, "remote").split():
        git(root, "remote", "add", UPSTREAM, UPSTREAM_URL)
    git(root, "fetch", "--no-tags", "--quiet", UPSTREAM)


def checkpoints(root, target, max_commits, by_day):
    """First-parent commits to merge, oldest first; the last one is `target`."""
    log = git(root, "log", "--first-parent", "--reverse", "--format=%H %cs", "HEAD..{}".format(target))
    commits = [line.split() for line in log.splitlines()]
    picked, run_length = [], 0
    for i, (sha, day) in enumerate(commits):
        run_length += 1
        day_ends = by_day and i + 1 < len(commits) and commits[i + 1][1] != day
        if run_length >= max_commits or day_ends or i + 1 == len(commits):
            picked.append(sha)
            run_length = 0
    return picked


def describe(root, sha):
    return git(root, "log", "-1", "--format=%h %cs", sha).strip()


def check_commands(root, options):
    """(name, argv, env) of each check."""
    checks = []
    for script in ("check_public_tree.py", "check_layers.py"):
        # check_layers reads the workspace through `cargo metadata`.
        if (root / "tools" / script).is_file() and (script != "check_layers.py" or shutil.which("cargo")):
            checks.append((script, [sys.executable, "tools/" + script], None))
    # What compiles and then fails in a browser (tools/web_guards/README.md). `calls` compiles, so only with --cargo.
    guards = ["version", "hooks"] + (["calls"] if options.get("cargo") else [])
    if (root / "tools" / "web_guards.py").is_file():
        for guard in guards:
            checks.append(("web guard " + guard, [sys.executable, "tools/web_guards.py", guard], None))
    if shutil.which("node"):
        for name in NODE_CHECKS:
            test = "web/tests/{}-check.mjs".format(name)
            if (root / test).is_file():
                checks.append((test, ["node", test], None))
    if options.get("cargo"):
        wasm = ["--target", "wasm32-unknown-unknown", "-p", "horizon-client-web"]
        checks.append(("wasm build", ["cargo", "build", "--profile", "fast", *wasm], None))
        lint_env = dict(os.environ, CLIPPY_CONF_DIR=str(root / "tools" / "web_lint"))
        checks.append(("wasm lint (warnings are for review)",
                       ["cargo", "clippy", *wasm, "--message-format=short", "--",
                        "-A", "clippy::all", "-W", "clippy::disallowed_methods"], lint_env))
    if options.get("native_tests"):
        # AGENTS.md: runs never see the person's launcher or game folders.
        scratch = tempfile.mkdtemp(prefix="web-sync-home-")
        env = dict(os.environ, HORIZON_HOME=scratch + "/h", HORIZON_LAUNCHER_HOME=scratch + "/l",
                   XDG_DATA_HOME=scratch + "/d", XDG_CONFIG_HOME=scratch + "/c",
                   HORIZON_LAUNCHER_NO_SELF_UPDATE="1", HORIZON_NO_AUDIO="1", RUST_MIN_STACK="33554432")
        checks.append(("native tests",
                       ["cargo", "test", "--workspace", "--lib", "--bins", "--tests", "--no-fail-fast"], env))
    if options.get("compile_cmd"):
        checks.append(("compile command", ["sh", "-c", options["compile_cmd"]], None))
    return checks


def run_checks(root, options, skip=()):
    """The names of the checks that failed; `skip` are those that failed before the merge."""
    failed = []
    log_dir = Path(tempfile.gettempdir()) / "web-sync-logs"
    log_dir.mkdir(exist_ok=True)
    for name, argv, env in check_commands(root, options):
        result = run(argv, root, check=False, env=env)
        log = log_dir / (re.sub(r"\W+", "-", name) + ".log")
        log.write_text((result.stdout or "") + (result.stderr or ""), encoding="utf-8")
        if result.returncode:
            note = "failed before the merge too" if name in skip else "FAIL"
            print("  {} {} (log: {})".format(note, name, log))
            if name not in skip:
                failed.append(name)
    return failed


# --- merging ---------------------------------------------------------------------------------------

def state_path(root):
    return Path(git(root, "rev-parse", "--absolute-git-dir").strip()) / "web-sync.json"


def save_state(root, state):
    state_path(root).write_text(json.dumps(state, indent=1), encoding="utf-8")


def load_state(root):
    if not state_path(root).is_file():
        sys.exit("error: no sync in progress")
    return json.loads(state_path(root).read_text(encoding="utf-8"))


def unmerged(root):
    """{path: set of index stages} of the unresolved paths."""
    paths = collections.defaultdict(set)
    for entry in git(root, "ls-files", "-u", "-z").split("\0"):
        if entry:
            meta, path = entry.split("\t", 1)
            paths[path].add(int(meta.split()[2]))
    return paths


def start_merge(root, sha, config):
    result = run(["git", *config, "merge", "--no-ff", "--no-commit", sha], root, check=False)
    if run(["git", "rev-parse", "-q", "--verify", "MERGE_HEAD"], root, check=False).returncode:
        sys.exit("error: merge of {} did not start\n{}{}".format(sha, result.stdout, result.stderr))
    # Upstream's lock file; cargo adds the port's own packages back on the next build.
    if "Cargo.lock" in unmerged(root):
        git(root, "checkout", "MERGE_HEAD", "--", "Cargo.lock")
        git(root, "add", "Cargo.lock")


def marker_files(root):
    """Files the merge touched that still hold conflict markers."""
    found = []
    for path in git(root, "diff", "--name-only", "--diff-filter=AMR", "HEAD").splitlines():
        file = root / path
        if file.is_file() and re.search(rb"^(<{7} |>{7} |\|{7} )", file.read_bytes(), re.M):
            found.append(path)
    return found


def finish_step(root, state):
    """Rewrite, check and commit the merge in progress. Returns an exit code."""
    totals, changed, review = apply_rewrites(root)
    if changed:
        git(root, "add", "--", *changed)
    print("  rewrites: {} in {} files".format(dict(totals), len(changed)))
    for path, line, reason in review:
        print("  look at {}:{}: {}".format(path, line, reason))
    markers = marker_files(root)
    if markers:
        print("  conflict markers left in: " + ", ".join(markers))
        return 4
    failed = run_checks(root, state["options"], state["baseline_failures"])
    if failed:
        print("Fix, `git add`, then run: python3 tools/web_sync_upstream.py continue")
        return 4
    git(root, "add", "-u")
    message = "Merge horizon-rust/horizon up to {} into the web port".format(describe(root, state["current"]))
    body = ["Rewrites applied by tools/web_sync_upstream.py: {}.".format(
        ", ".join("{} {}".format(v, k) for k, v in sorted(totals.items())) or "none")]
    if state.get("conflicts"):
        body.append("Conflicts resolved:\n" + "\n".join("- " + p for p in state["conflicts"]))
    git(root, *MERGE_CONFIG, "commit", "-m", message, "-m", "\n\n".join(body))
    untracked = git(root, "ls-files", "--others", "--exclude-standard").split()
    if untracked:
        print("  not committed (add them if the merge needs them): " + " ".join(untracked[:10]))
    return 0


def run_queue(root, state):
    while state["queue"]:
        state["current"] = state["queue"].pop(0)
        print("merging {} ({} steps after this)".format(describe(root, state["current"]), len(state["queue"])))
        start_merge(root, state["current"], MERGE_CONFIG)
        state["conflicts"] = sorted(git(root, "diff", "--name-only", "--diff-filter=U").splitlines())
        save_state(root, state)
        if state["conflicts"]:
            print("conflicts in {} files:".format(len(state["conflicts"])))
            for path, stages in sorted(unmerged(root).items()):
                kind = "content" if {2, 3} <= stages else "deleted upstream" if 2 in stages else "deleted here"
                print("  {} ({})".format(path, kind))
            print("Resolve them (docs/web-upstream.md), `git add`, then run: "
                  "python3 tools/web_sync_upstream.py continue")
            return 3
        code = finish_step(root, state)
        if code:
            return code
    state_path(root).unlink()
    if write_inventory(root):
        git(root, "add", EDITS_DOC)
        git(root, "commit", "-m", "web: refresh the list of edits to upstream files")
    print("up to date with " + state["target"])
    return 0


def require_clean(root):
    if git(root, "status", "--porcelain", "--untracked-files=no").strip():
        sys.exit("error: commit or stash your changes first")


def command_merge(root, args):
    require_clean(root)
    if state_path(root).is_file():
        sys.exit("error: a sync is in progress; use `continue` or `abort`")
    branch = git(root, "rev-parse", "--abbrev-ref", "HEAD").strip()
    if branch in PROTECTED_BRANCHES or branch == "HEAD":
        sys.exit("error: merge on a work branch, not {}".format(branch))
    if not args.no_fetch:
        fetch(root)
    queue = checkpoints(root, args.target, args.max_commits, args.by_day)[: args.steps]
    if not queue:
        print("already up to date with " + args.target)
        return 0
    options = {"cargo": args.cargo, "native_tests": args.native_tests, "compile_cmd": args.compile_cmd}
    print("running the checks before merging")
    # Compile checks are not part of the baseline: a port that does not build must be fixed first.
    baseline = run_checks(root, {})
    state = {"target": args.target, "queue": queue, "options": options, "baseline_failures": baseline}
    return run_queue(root, state)


def command_continue(root, args):
    state = load_state(root)
    if run(["git", "rev-parse", "-q", "--verify", "MERGE_HEAD"], root, check=False).returncode == 0:
        if unmerged(root):
            sys.exit("error: unresolved paths: " + ", ".join(sorted(unmerged(root))))
        code = finish_step(root, state)
        if code:
            return code
    elif run(["git", "merge-base", "--is-ancestor", state["current"], "HEAD"], root, check=False).returncode:
        sys.exit("error: the step was not merged; run `abort` and start again")
    return run_queue(root, state)


def command_abort(root, args):
    load_state(root)
    if run(["git", "rev-parse", "-q", "--verify", "MERGE_HEAD"], root, check=False).returncode == 0:
        git(root, "merge", "--abort")
    state_path(root).unlink()
    print("aborted; steps already committed stay")
    return 0


# --- dry run -----------------------------------------------------------------------------------------

def keep_ours(text):
    return re.sub(r"^<{7} [^\n]*\n(.*?)(?:^\|{7}[^\n]*\n.*?)?^={7}\n.*?^>{7} [^\n]*\n",
                  lambda m: m.group(1), text, flags=re.M | re.S)


def resolve_for_measurement(root):
    """Stand in for a person: keep the port's side. Returns (files, hunks, modify/delete)."""
    paths = unmerged(root)
    hunks = one_sided = 0
    for path, stages in paths.items():
        file = root / path
        if {2, 3} <= stages and file.is_file():
            data = file.read_bytes()
            hunks += len(re.findall(rb"^<{7} ", data, re.M))
            file.write_text(keep_ours(data.decode("utf-8", "surrogateescape")),
                            encoding="utf-8", errors="surrogateescape")
            git(root, "add", "--", path)
        else:
            one_sided += 1
            # Upstream's delete or move wins here; a real merge ports the edit to the new place.
            if 3 in stages:
                git(root, "add", "--", path)
            else:
                git(root, "rm", "-q", "-f", "--", path)
    return sorted(paths), hunks, one_sided


def command_dry_run(root, args):
    if not args.no_fetch:
        fetch(root)
    base = git(root, "merge-base", "HEAD", args.target).strip()
    print("from {} to {}: {} upstream commits".format(
        describe(root, base), describe(root, args.target),
        git(root, "rev-list", "--count", "HEAD..{}".format(args.target)).strip()))
    one_shot = run(["git", "-c", "merge.renamelimit=40000", "merge-tree", "--write-tree", "--name-only",
                    "--no-messages", "HEAD", args.target], root, check=False).stdout.splitlines()[1:]
    print("merged in one go: {} conflicted files".format(len(one_shot)))
    queue = checkpoints(root, args.target, args.max_commits, args.by_day)[: args.steps]
    holder = Path(tempfile.mkdtemp(prefix="web-sync-dry-"))
    tree, branch = holder / "tree", holder.name
    git(root, "worktree", "add", "-q", "-b", branch, str(tree), "HEAD")
    # rerere off: the stand-in resolutions must never be replayed into a real merge.
    config = ["-c", "rerere.enabled=false", "-c", "merge.conflictstyle=zdiff3",
              "-c", "merge.renamelimit=40000", "-c", "core.hooksPath=/dev/null"]
    total = collections.Counter()
    seen = collections.Counter()
    try:
        baseline = run_checks(tree, {})
        for i, sha in enumerate(queue, 1):
            start_merge(tree, sha, config)
            files, hunks, one_sided = resolve_for_measurement(tree)
            rewrites, changed, review = apply_rewrites(tree)
            git(tree, "add", "-u")
            git(tree, *config, "commit", "--no-verify", "-q", "-m", "dry run {}".format(sha))
            seen.update(files)
            total.update({"conflicted files": len(files), "conflict hunks": hunks,
                          "modify/delete": one_sided, "files rewritten": len(changed),
                          "lines to look at": len(review)})
            total.update({"rewrite " + k: v for k, v in rewrites.items()})
            print("step {:>3} {}: {} conflicted files, {} hunks, {} modify/delete, {} rewrites, {} to look at"
                  .format(i, describe(root, sha), len(files), hunks, one_sided,
                          sum(rewrites.values()), len(review)))
        print("checks on the merged tree (no compile):")
        failed = run_checks(tree, {}, baseline)
        print("  {} new failures".format(len(failed)))
        print("total over {} steps: {}".format(len(queue), dict(total)))
        print("distinct conflicted files: {}; most often: {}".format(len(seen), seen.most_common(10)))
    finally:
        if args.keep:
            print("kept {} on branch {}".format(tree, branch))
        else:
            git(root, "worktree", "remove", "--force", str(tree))
            git(root, "branch", "-q", "-D", branch)
            holder.rmdir()
    return 0


# --- inventory of the port's edits to upstream files ----------------------------------------------

CATEGORIES = [
    ("time", "Clocks", "std's `Instant` and `SystemTime` panic in a page; `web_time` is std's natively."),
    ("files", "Files", "A page has no filesystem; `horizon_files` is std's natively and in memory in the browser."),
    ("threads", "Threads", "A page cannot spawn or sleep; `horizon_threads` runs jobs inline there."),
    ("http", "HTTP", "A page has no HTTP client; `horizon_ureq_web` keeps ureq's API."),
    ("cfg", "Browser-only branches", "Behaviour that differs in a page, under `cfg(wasm32)`."),
    ("build", "Dependencies and build", "The port's crates, features, link arguments and patched third-party code."),
    ("tests", "Tests and examples", "Never run in the page. Edits here are candidates to drop."),
    ("docs", "Docs and repository files", "The port's own notes in upstream's files."),
    ("other", "Other behaviour",
     "Web behaviour and port features with no marker above: inline scheduling, touch, web mods, older servers."),
]
MARKERS = [("time", r"web_time"), ("files", r"horizon_files"), ("threads", r"horizon_threads"),
           ("http", r"horizon_ureq_web"), ("cfg", r'wasm32|target_family = "wasm"')]


def path_category(path):
    if re.search(r"(^|/)Cargo\.(toml|lock)$|^\.cargo/|^third_party/", path):
        return "build"
    if not path.endswith(".rs"):
        return "docs"
    return "tests" if TEST_PATH.search(path) else None


def edits(root):
    """{category: {path: (hunks, changed lines)}} of the port's edits to files upstream also has."""
    base = git(root, "merge-base", "HEAD", "{}/main".format(UPSTREAM)).strip()
    diff = git(root, "diff", "-U0", "--no-renames", "--no-color", "--diff-filter=MD", base)
    result = {key: {} for key, _, _ in CATEGORIES}

    def count(path, tags, lines):
        for tag in tags:
            hunks, total = result[tag].get(path, (0, 0))
            result[tag][path] = (hunks + 1, total + lines)

    path, hunk = None, []

    def flush():
        if path and hunk:
            fixed = path_category(path)
            new = "\n".join(line[1:] for line in hunk if line.startswith("+"))
            tags = [fixed] if fixed else [tag for tag, pattern in MARKERS if re.search(pattern, new)]
            count(path, tags or ["other"], len(hunk))
        del hunk[:]

    for line in diff.split("\n"):
        if line.startswith("diff --git "):
            flush()
            path = line.split(" b/", 1)[1]
        elif line.startswith("@@"):
            flush()
            hunk.append("@")
        elif hunk and line[:1] in "+-":
            hunk.append(line)
    flush()
    # Drop the placeholder each hunk starts with from the line counts.
    return {tag: {p: (h, n - h) for p, (h, n) in files.items()} for tag, files in result.items()}


def inventory_text(found):
    out = [
        "# The web port's edits to upstream files",
        "",
        "Generated by `python3 tools/web_sync_upstream.py inventory`; do not edit.",
        "`inventory --check` fails when this list no longer matches the tree. A file can be in more than one group.",
        "New files of the port are not listed: they cannot conflict.",
    ]
    for key, title, why in CATEGORIES:
        files = found[key]
        if not files:
            continue
        out += ["", "## " + title, "", why, ""]
        folders = collections.defaultdict(list)
        for path in sorted(files):
            parts = path.split("/")
            folder = "/".join(parts[:2]) if parts[0] in ("crates", "third_party") else parts[0] if len(parts) > 1 else "."
            folders[folder].append(path if folder == "." else path[len(folder) + 1:])
        out += ["- `{}`: {}".format(folder, ", ".join(names)) for folder, names in sorted(folders.items())]
    return "\n".join(out) + "\n"


def write_inventory(root):
    target = root / EDITS_DOC
    text = inventory_text(edits(root))
    if target.is_file() and target.read_text(encoding="utf-8") == text:
        return False
    target.write_text(text, encoding="utf-8")
    return True


def command_inventory(root, args):
    found = edits(root)
    if args.summary:
        paths, hunks, lines = set(), 0, 0
        for key, title, _ in CATEGORIES:
            files = found[key]
            paths.update(files)
            hunks += sum(h for h, _ in files.values())
            lines += sum(n for _, n in files.values())
            print("{:<28} {:>5} files {:>6} hunks {:>6} lines".format(
                title, len(files), sum(h for h, _ in files.values()), sum(n for _, n in files.values())))
        print("upstream files edited: {} (hunks counted once per group: {}, lines: {})".format(
            len(paths), hunks, lines))
        return 0
    if args.check:
        target = root / EDITS_DOC
        if target.is_file() and target.read_text(encoding="utf-8") == inventory_text(found):
            return 0
        print("{} is stale: run python3 tools/web_sync_upstream.py inventory".format(EDITS_DOC))
        return 1
    write_inventory(root)
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name in ("merge", "dry-run"):
        sub = commands.add_parser(name)
        sub.add_argument("--target", default=UPSTREAM + "/main", help="upstream commit to stop at")
        sub.add_argument("--max-commits", type=int, default=100, help="upstream commits per step (default 100)")
        sub.add_argument("--by-day", action="store_true", help="also end a step at each day's last commit")
        sub.add_argument("--steps", type=int, help="stop after this many steps")
        sub.add_argument("--no-fetch", action="store_true")
        if name == "merge":
            sub.add_argument("--cargo", action="store_true", help="wasm build and lint here (not on a Mac)")
            sub.add_argument("--native-tests", action="store_true", help="cargo test the workspace here")
            sub.add_argument("--compile-cmd", default=os.environ.get("WEB_SYNC_COMPILE"),
                             help="shell command that builds elsewhere (or WEB_SYNC_COMPILE)")
        else:
            sub.add_argument("--keep", action="store_true", help="keep the throwaway worktree")
    commands.add_parser("continue")
    commands.add_parser("abort")
    inventory = commands.add_parser("inventory")
    inventory.add_argument("--check", action="store_true")
    inventory.add_argument("--summary", action="store_true")
    args = parser.parse_args(argv)
    root = Path(git(Path.cwd(), "rev-parse", "--show-toplevel").strip())
    handler = {"merge": command_merge, "dry-run": command_dry_run, "continue": command_continue,
               "abort": command_abort, "inventory": command_inventory}[args.command]
    return handler(root, args)


if __name__ == "__main__":
    sys.exit(main())
