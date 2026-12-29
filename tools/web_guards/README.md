# Web guards

Upstream code compiles for the browser and can still fail there. These checks catch that after a merge.

    python3 tools/web_guards.py                                    # version, hooks, calls
    python3 tools/web_guards.py --page web-client.html             # the same, then the full browser smoke test

Exit status 1 and a `WEB GUARDS FAILED` list mean a guard tripped.

| check | fails when | needs |
| --- | --- | --- |
| `version` | the block table, `DATA_VERSION` or a `.hwp` is not for `research-lock.json`'s version, or `horizon-prepare` makes a table `tools/web_data_pack.py` does not list | Python |
| `hooks` | a startup file calls an `install*`/`register*` hook that `hooks.txt` does not list, or the page stops calling one marked `page` | Python |
| `calls` | code compiled into the page gains a call to std's filesystem, threads, clocks or blocking waits, or a GPU poll | cargo, clippy, wasm32 target |
| smoke | a panic, page error or console error while signing in, creating a world, saving, reloading or reopening it | Node, Playwright |

With prepared resources in `.local/`, `version` also checks the block table byte for byte.

## When one fails

- `calls`: use the page's stand-in (`horizon_files`, `web_time`, `try_recv`, `gfx::scope_error`,
  `horizon_threads::spawn_detached`), or `cfg` the code out of wasm. If the call cannot run in the page, accept it
  with `python3 tools/web_guards.py calls --update` and commit `calls.baseline`. An edited line counts as new.
- `version`: prepare the new version, run `tools/gen_block_facts.py`, check the data list, then set `DATA_VERSION`.
- `hooks`: see the header of `hooks.txt`.

## The smoke test

    NODE_PATH=<dir with playwright>/node_modules node web/tests/smoke.mjs web-client.html [--profile DIR] [--shots DIR]

The full run needs a page with the game data and downloads the game from Mojang (use `--profile` to keep it), so CI
(`.github/workflows/web-guards.yml`) runs only `--boot-only`. Run the full one before releasing a merge. It clicks
fixed positions on a 1280x800 canvas: if a screen's layout changes, update `BUTTON` in `web/tests/smoke.mjs`.

## What they do not catch

`calls` reads only this repository's crates, not third-party ones, and cannot see whether a call is reachable, so the
baseline holds calls that would fail if the page ever reached them. `hooks` reads only the startup files listed in
`tools/web_guards.py`, and counts a call written anywhere in the page's sources, reached or not.
