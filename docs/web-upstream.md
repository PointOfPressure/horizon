# Keeping the web port up to date with upstream

The web port is a fork of [horizon-rust/horizon](https://github.com/horizon-rust/horizon) (git remote `upstream`).
`tools/web_sync_upstream.py` merges it in small steps.

## How often

Merge every day, and never leave more than three days. Upstream added 807 commits on 26 to 28 December 2026.
Merging those took conflicts in 80 files, and 94 file resolutions over 9 steps of 100 commits
(236 hunks, no modify/delete). Steps do not reduce the total work. They keep each set of conflicts small enough
to check, and each step is a commit you can bisect.

## Procedure

Work on a branch of your own with a clean tree.

```sh
python3 tools/web_sync_upstream.py dry-run             # how much work is waiting; touches nothing
python3 tools/web_sync_upstream.py merge --steps 1 \
    --compile-cmd '<command that builds the page for wasm32>'
```

Each step merges up to 100 upstream commits (`--max-commits`, `--by-day`), with rerere and zdiff3 on. The tool:

1. takes upstream's `Cargo.lock` if it conflicts;
2. stops on any other conflict (exit 3). Resolve, `git add`, then run `continue`;
3. rewrites the lines the merge brought into crates the page links: `std::time::{Instant,SystemTime,UNIX_EPOCH}` to
   `web_time`, `std::thread::sleep` to `horizon_threads::sleep`, `std::fs::x(` to `horizon_files::x(`, each only
   where the crate already depends on the replacement. Tests are left alone;
4. prints lines that need a person (threads, blocking waits, `Path::exists`, `fs::` through an import);
5. runs the checks, and commits if nothing new fails (exit 4 otherwise; fix, `git add`, `continue`).

The checks are `check_public_tree.py`, `check_layers.py` (skipped without cargo), the `version` and `hooks`
[web guards](../tools/web_guards/README.md) and the Node checks in `web/tests`. A check
that already failed before the merge does not stop it, so read the log of one that did. `check_layers.py` fails on this fork today because the port's
crates have no layer, so **read its log for new upstream violations**.

Compiling is opt-in: `--cargo` builds for wasm, runs the `calls` guard and lints with [tools/web_lint/clippy.toml](../tools/web_lint/clippy.toml)
here, `--native-tests` runs the workspace tests in scratch folders, and `--compile-cmd` (or `WEB_SYNC_COMPILE`) runs your
own command, such as a build on another machine. If that machine updates `Cargo.lock`, copy it back before the commit.

Without `--cargo`, run `python3 tools/web_guards.py calls` where Rust is before you push.

Before you release, build the page and run the browser smoke test (`python3 tools/web_guards.py --page web-client.html`)
and play it: a std call that compiles for wasm can still panic in the browser.

`abort` drops the step in progress and keeps the committed ones. rerere's memory lives in `.git/rr-cache` of one
clone. It only replays a conflict whose two sides are identical to one you resolved before.

[web-upstream-report.yml](../.github/workflows/web-upstream-report.yml) runs the dry run on GitHub, by hand until its
`schedule` is uncommented. It cannot push.

## The fork's rules

Code that breaks them compiles and then fails in the browser.

- **Files:** use `horizon_files`, never `std::fs` or `Path::exists`/`is_file`/`is_dir`. `std::env::temp_dir` panics.
- **Clocks:** use `web_time`. Times read from real file metadata stay `std`; end such a line with
  `// web-sync: keep std` if the tool would rewrite it.
- **Threads:** none. Run work inline, or `horizon_threads::spawn_detached` for a job that ends.
- **Waits:** no `recv_timeout`, `Condvar` or `block_on` of GPU futures. Use `try_recv` or `gfx::scope_error`.
- **HTTP:** `horizon_ureq_web` stands in for `ureq`. Extend it when upstream uses more of ureq.
- **Native setup:** the page has no native `main`. Hooks installed there also need installing in
  `crates/horizon-client-web/src/platform.rs`.
- **Keep the port's features:** web launcher and sign-in gate, Mojang download, touch controls, web mods,
  older-server protocol adapters, HUD boxes. When both sides changed the mod API, upstream's version number wins.
- **Resolving:** keep both upstream's change and the port's behaviour. If upstream moved or deleted a file the port
  edited, move the edit (`git diff <merge-base> HEAD -- <file>`).
- **Never weaken or delete a test** to make a merge pass without saying so in the commit.

## The fork's edits to upstream files

[web-upstream-edits.md](web-upstream-edits.md) lists them by reason. It is generated:

```sh
python3 tools/web_sync_upstream.py inventory            # rewrite the list
python3 tools/web_sync_upstream.py inventory --check    # fail if it is stale
python3 tools/web_sync_upstream.py inventory --summary  # counts per reason
```

`merge` refreshes it after the last step. Run `inventory` after other work that edits upstream files.

## Shrinking the footprint

Every upstream file the port edits can conflict. Measured on 28 December 2026 by taking the mechanical hunks out of
the port's side and merging `upstream/main` again (79 of the 80 conflicted files; `Cargo.lock` excluded). A hunk
that mentions the replacement counts as mechanical even if it changes more, so these are upper bounds on the gain.

| The port's side of the merge | Edited upstream `.rs` and other files | Changed lines | Conflicted files | Conflict hunks |
|---|---|---|---|---|
| As it is | 1016 | 12849 | 79 | 216 |
| Without clock edits | 728 | 10495 | 57 | 164 |
| Without clock, file and thread edits | 529 | 7187 | 36 | 112 |
| Without edits in test files | 782 | 11516 | 73 | 182 |

Proposals, largest gain first:

1. **Offer `web_time`, `horizon_files` and `horizon_threads` to upstream.** All three are std natively, so upstream's
   behaviour does not change, and a `disallowed-methods` lint there would keep new code right. This is the only
   option that removes the edits for good: up to 487 files, 5662 lines and 43 of the 79 conflicts. Upstream's
   council decides.
2. **If upstream declines, rewrite at build time** in a copy of the tree and stop committing the clock edits. The
   gain is the second row. The catch: the built source differs from the committed source, and the rewrite has to
   cover every line, not only new ones. File calls need type information for `Path` methods, so they stay committed.
3. **Or give the page a std whose clocks work** (`-Z build-std` with a patched `wasm32-unknown-unknown` time). Same
   gain as 2 without rewriting source, at the price of maintaining a patch for each toolchain.
4. **Drop the rewrites in test files**, which never run in the page: about 234 files and 1300 lines, but only 6
   conflicted files. It is safe (the replacements are std natively). Do it when no other branch is open.
5. **Move `cfg(wasm32)` blocks into sibling `*_web.rs` files** with a one-line `mod` in the upstream file. There are
   2924 such lines in 107 files, led by `game/world/integrated.rs` (334), `net.rs` (219), `net/queued_writer.rs`
   (194) and `lan/io_pool.rs` (141).
6. **Do the same for the port's features** inside `options_ui.rs`, `game/world/packs/mod.rs`,
   `game/network/remote/skins.rs` and `extras_hud.rs`: a module of the port's own and a short hook.

Keep new port code in the port's own files and crates from the start.
