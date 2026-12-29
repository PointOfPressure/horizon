# Native mods in the browser

| Kind | In the browser |
|---|---|
| `.hmod` (content) | Loaded by the game when you play (Packs > Mods). |
| `.hnmod`, or a `.hmod` holding native code | Built into the game. Turn some on and Play loads the game built for exactly those mods. |

## Why a build

A native mod is Rust source that [horizon-mixins](https://github.com/horizon-rust/horizon-mixins) patches into the
game before it is compiled ([native-mods.md](native-mods.md)). A page ships a prebuilt wasm game and has no Rust
compiler, so the patching and compiling happen elsewhere: `tools/web_native_build.py`, run by the **web native
mods** workflow (or by hand), makes a copy of the web game with the mods in it. The page then loads that copy
instead of the plain one. It is the web version of what the desktop launcher does for the desktop game; nothing
about the mods changes (same bundle, same hook points).

```
  .hnmod files ──▶ web_native_build.py ──▶ mod-builds/<key>/pkg/   (the web game with the mods in it)
                   (horizon-mixins apply,    mod-builds/builds.json  (what is built, by key)
                    cargo build, wasm-bindgen)
                                                 │
  Packs > Mods: turn the mods on ──▶ the page hashes the files ──▶ finds <key> in builds.json ──▶ Play loads it
```

## Browse and add (no files to download)

Packs > Mods > **Browse mods** lists a catalogue: every mod with its name, description, version and size. **Add**
(or **Add all**) downloads the file into the browser, checked against the SHA-256 the catalogue lists, so nobody
handles `.hnmod` files by hand. The catalogue also lists the games built for sets of mods. The launcher works out
a set's build key from the listed hashes, so it says whether a game is ready before anything is downloaded; if none
matches the mods that are on, **Build in the cloud** makes one.

Settings > Native mod builds takes one address or several, tried in order (the next is the backup). Each holds
`catalogue.json`, `builds.json` and the files they name. The default is the Pages site of the public mods
repository, then `mod-builds/` beside the page.

`tools/web_catalogue.py` makes the folder; the **web mods compile** workflow runs it and publishes the result to the
`gh-pages` branch of `pxdns/horizon-mods-lib` when the secret `MODS_PAGES_TOKEN` (a fine-grained token with
Contents: write on that repository, Pages turned on for `gh-pages`) is set. A browser cannot fetch GitHub release
files directly (no CORS headers), which is why the catalogue goes to Pages and not the releases page.

## Built-in mods (the default)

With no mod turned on in Packs, **Play loads the catalogue's game with the most mods built in** (every mod in the
catalogue), so a player has nothing to add or build; each mod has its own page under the game's Mods settings to switch
its options off. Settings > Built-in mods turns this off (the plain game runs). Turning mods on in Packs still
loads the build made for exactly those mods. If no address lists a game, the plain game runs.

**In the page itself.** The `web-client-*` release also has `web-client-modded.html`: the same page with the game that
has every mod compiled in, made by the `client-modded` job of **web build all** from the mods job's build
(`web/build-single.py --game-dir <build>/<key>/pkg`). It plays that game as it is, so nothing is fetched at Play and it
works without the catalogue; mods turned on in Packs still load the build made for exactly those mods.

## Using it

**One click.** Packs > Mods: add your `.hnmod` files and turn them on. A panel under the list says there is no
game built for what is on and offers **Build in the cloud**. Once, in Settings, paste a GitHub token for the
build repository (a fine-grained token with Actions: read and write and Contents: read; it stays in this browser and
goes only to api.github.com) and check Build repository and Build branch. Then:

1. Build in the cloud starts the **web native mods** workflow with your mod files as its input. The page shows the
   run's progress (the first build compiles the whole game, about 15 minutes; later builds reuse the cache).
2. When it finishes, the page downloads the build from the run's release and keeps it in this browser. The panel
   says a game with these mods is ready.
3. Play loads that game. Change which mods are on and Play needs the build for that set: the key is made from
   all the files that are on.

The one-click build takes mods up to about 45 KB in total (GitHub's limit for a workflow input). Bigger ones
use the manual route.

**Manual.** Actions > web native mods > Run workflow, one mod per line (a path such as `web-mods/hello-web.hnmod`
in the repository, or an `https://` address), or on your computer:

```sh
cargo install --locked --git https://github.com/horizon-rust/horizon-mixins --rev 4b21053b491513f3991272cca1898e39889de06c horizon-mixins-cli
python3 tools/web_native_build.py --mods my-mod.hnmod --out .local/web-native
```

The run publishes `web-native-<key>.zip` as a release asset. Download it and use **Import a build zip…** in
the Mods tab. (Or unpack it next to the page as `mod-builds/`, which Settings > Native mod builds can point at: that
way every visitor of the page gets it.)

A pull request that changes `web-mods/` builds everything in that folder as a check.

## What a build can hold

Bundles that inject into the game's functions and native hook points: `hook =` or `target =` with helper
files and modules. Mods whose manifest names `hooks` use catalogued hook points only and build on any commit
(horizon-mixins refuses a hook or hook version the source lacks; `frame` is `render_frame_pre` now); mods that pin a Horizon commit need that commit unless the build is told to try anyway
(`--allow-version-mismatch`, the workflow's input).

Refused with a message that says which part: `[api]` trait mods, `[[crate]]`, `[[post_build]]` and
`[dependencies]` on other mods. They need the desktop launcher's fuller build.

## Safety

A native mod is code compiled into the game with the page's rights, not sandboxed. Build only mods you trust and
review. The build tool reads a `.hnmod` the way the registry does (Rust, TOML and data under `mixins/<id>/`
only; paths, sizes and a `mod.wasm` are checked) and runs nothing from it except the compiler.

## Not here

- Building inside the page. A browser cannot compile the game; an in-browser Rust compiler was tried and only
  fits tiny mods. The cloud build is the same build, started from the page.
- Downloading from a private repository is the one step that depends on GitHub allowing the browser to follow the
  release download. If it does not, the page says so and the manual route (Import a build zip) works the same.
