# Building Horizon Web

Horizon Web is under development. This page distinguishes commands that work now from the planned private single-HTML workflow.

The architecture is in [Browser port plan](browser-port-plan.md). The dependency-ordered work list is in [Browser implementation plan](browser-implementation-plan.md).

## Current implementation status

Implemented on the `browser-port` branch:

- `wasm32-unknown-unknown` toolchain setup;
- a codec-only `horizon-protocol` feature that excludes native TCP/DNS transport;
- browser cryptographic randomness through `getrandom`'s `wasm_js` backend;
- `horizon-client-web`, a WebAssembly entry crate;
- Java Edition version/protocol exports;
- protocol-777 status packet and frame/compression smoke-test exports;
- native-only HTTP/TLS, live telemetry, clipboard and desktop GPU backends removed
  from the WebAssembly renderer dependency graph;
- `horizon-client-render` compiling for WebAssembly with wgpu's WebGPU backend;
- successful WebAssembly release compilation;
- Horizon's own renderer on a canvas (`run(canvasId)`) through winit's web backend and
  WebGPU, drawing the loading-screen frame with a generated panorama and the loading
  bar; a dev page in `web/` and a headless-Chromium smoke test;
- the `.hwp` resource package: `horizon-prepare web-pack` writes it from your prepared
  resources, and the page verifies and mounts it so Horizon builds its HUD atlas, font
  and title panorama from it, as it does natively.

- the title screen and Options running in the browser with keyboard and mouse, with
  settings saved in the browser (`localStorage`);
- Horizon's own game (the native `Game`, moved from the binary into the library) running in
  the browser and joining offline-mode servers through the proxy.

Not implemented yet:

- sound;
- `.hwp` import through a file picker and persistent browser storage;
- code-only or private single-HTML builders;
- online-mode Microsoft authentication;
- browser singleplayer;
- resource pack folders (code mods are given by the page, see **Mods**);
- data packs from the launcher reaching new worlds (they are stored and staged in
  `datapacks/`; servers send their own).

## Prerequisites on macOS

- Rust 1.90 or newer
- `wasm32-unknown-unknown`
- `wasm-bindgen-cli` matching the crate's locked `wasm-bindgen` version
- Python 3.10 or newer for Horizon's development tools
- Java 25 for native resource preparation and vanilla parity harnesses
- a legitimate local installation of Minecraft Java Edition 26.3 before preparing private resources

Check them:

```sh
rustc --version
cargo --version
rustup target list --installed
wasm-bindgen --version
/usr/libexec/java_home -V
```

Install the WebAssembly target and current matching binding tool:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
```

When multiple Java releases are installed, select Java 25 for preparation:

```sh
export JAVA_HOME=$(/usr/libexec/java_home -v 25)
"$JAVA_HOME/bin/java" -version
```

## Build the current WebAssembly probe

From the repository root:

```sh
cargo build --release --target wasm32-unknown-unknown -p horizon-client-web
```

The raw module is:

```text
target/wasm32-unknown-unknown/release/horizon_client_web.wasm
```

Generate browser bindings into ignored local output:

```sh
mkdir -p .local/web-smoke
wasm-bindgen \
  target/wasm32-unknown-unknown/release/horizon_client_web.wasm \
  --target web \
  --out-dir .local/web-smoke
```

The current exports report version 26.3/protocol 777 and exercise Horizon's existing status and frame/compression codecs. The generated files are development output and must not be committed.

## Run the browser page
The page is the **launcher** (`web/launcher.js`): Play, Profile, Servers, Packs and
Settings. Play starts the game on a fresh canvas; Quit Game on the title screen returns
to the launcher in the same page, with no reload. Assemble the dev page with its bindings
under ignored `.local/web-dev/`. The bindings are `--target no-modules`: every Play runs
the glue as a function (`web/bootstrap.js`), so the instance of a game that ended is
dropped whole instead of living on in a module record.
```sh
cargo build --release --target wasm32-unknown-unknown -p horizon-client-web
rm -rf .local/web-dev && mkdir -p .local/web-dev
wasm-bindgen --target no-modules --no-typescript --out-dir .local/web-dev/pkg \
  target/wasm32-unknown-unknown/release/horizon_client_web.wasm
cp web/index.html web/*.js web/style.css crates/horizon-theme/tokens.css .local/web-dev/
# The touch overlay's textures need no step: the browser fetches them from Mojang's
# bedrock-samples repository and checks them (web/harness.js harnessTouchTextures).
```
Without the last step the touch overlay draws plain CSS/SVG glyphs instead of the
Bedrock-style button art. To view it, serve the folder over HTTP (ES modules do not
load from `file://`). `web/dev-server.py` is Python's file server with caching turned
off: with plain `python3 -m http.server`, a reload after a rebuild can keep running
the old build.
```sh
python3 web/dev-server.py .local/web-dev 8000
```

On a phone, from this Mac: WebGPU runs only on secure pages, and `http://<the Mac's
address>` is not one, so `--lan` serves https to every device on the same network (port
8443 by default):

```sh
python3 web/dev-server.py .local/private-web --lan
```

It prints the page addresses, such as `https://192.168.1.20:8443/voltan.html`. The
certificate comes from a small certificate authority made for this Mac in
`.local/dev-cert/` (gitignored, never commit it). Trust it on the phone once:

- **iPhone/iPad:** open `https://<address>:8443/horizon-dev-ca.crt` in Safari (accept the
  warning this first time), allow the profile download, install it in Settings → General →
  VPN & Device Management, then turn it on in Settings → General → About → Certificate
  Trust Settings.
- **Android:** download the same file, then Settings → Security → More security settings →
  Install a certificate → CA certificate. Chrome trusts user-installed CAs.

Remove the certificate from the phone when you no longer need it. Anyone holding
`.local/dev-cert/ca.key` could make certificates the phone trusts, so keep it on this Mac.
While the server runs, anyone on the network can fetch the served folder (the private
build and its resources): use it on your own network only. A page served over https can
only reach a `wss://` relay, so multiplayer through a plain `ws://` relay doesn't work from
the phone; single player does.

Then open <http://localhost:8000/> in Chrome, Edge, Firefox or Safari. With the full package
(see **Make the browser resource package**) Play loads the game's resources (about 3 s, the
page waits) and opens Minecraft's title screen. Options are saved in the browser.
Without WebGPU the page falls back to WebGL 2 with Horizon's built-in vanilla rendering
only: shader packs are off (the Shader Packs page says "Shader packs need WebGPU" and a
saved pack choice is kept), as are the compute-only effects (temporal anti-aliasing, GPU
culling, multi-draw). The graphics API is chosen before the canvas is touched: WebGPU is
probed with `requestAdapter()`/`requestDevice()` (at least 1536 texture array layers), else
WebGL 2. `?renderer=webgl` or `?renderer=webgpu` forces one (the launcher's Renderer setting
writes it); a forced `webgpu` without `navigator.gpu` is an error. The page reads the choice
from `client.backend` and `client.adapter`. Renderer start steps, graphics errors and panics
go to the developer console.

Page options (the query string): `?autoplay=1` starts the game at once, `?join=host:port`
joins that server, `?proxy=ws://host:port` picks the relay, `?resources=name.hwp` names the
package. The launcher keeps its settings, servers and relays in `localStorage` (`horizon.*`)
and the packs in IndexedDB (`voltan-packs`).
What the launcher calls in the game: `set_proxy`, `add_uploaded_file` (every stored pack, to
its folder), `set_pack_selection` (JSON: `resourcePacks`, `shader`, `mods`, `lang`, written
to `options.txt`, `horizon-graphics.txt`, `horizon-mods.txt`), `mod_info` (a `.hmod`'s
manifest), `ping_server`, `set_mod_packages` (see **Mods**), `run_game`; and from the game:
`window.horizonQuit(reason)` when its event loop ends and `WebClient.quit()` to ask it to end.

Automated checks (headless Chromium, Node 22+, no npm packages; `<page>` is a web folder or
a built single-file page):

```sh
node web/tests/boot-screenshot.mjs .local/web-dev .local/web-dev-boot.png   # HORIZON_QUERY='?autoplay=1'
node web/tests/launcher-check.mjs <page> .agents/shots                       # 390x844, 768x1024, 1280x800
node web/tests/quit-cycle.mjs <page> .agents/shots                           # Play, Quit, Play, three times
```
It uses `$HORIZON_CHROME` or Playwright's cached Chrome for Testing, enables WebGPU with
`--enable-unsafe-webgpu`, waits for 30 frames drawn by Horizon's renderer at a 1280x720
viewport, writes the screenshot, prints the console and browser log (WebGPU validation
errors appear there), and exits non-zero if the renderer did not start. For a WebGL run on
a headless machine add software GL with
`HORIZON_CHROME_FLAGS='--use-angle=swiftshader --enable-unsafe-swiftshader'` and open
`HORIZON_QUERY='?renderer=webgl'`. WebGL 2 has no base vertex: the patched
`third_party/wgpu-hal` moves the vertex attributes instead (`gles/command.rs`).

## Mods

Code mods (`.hmod` with `mod.wasm`) run in the page: the web build enables horizon-client's
`mods` feature (desktop builds do not), and `horizon-mods` runs the mod on wasmtime's Pulley
interpreter inside the page's own WebAssembly, with the same fuel and memory limits as on the
desktop. The page hands the game its mods before `run_game`:

```js
import { prepareMods, keepCompiledMods } from "./mods.js";
await prepareMods(wasm, [{ name: "coords-hud", bytes /* Uint8Array of the .hmod */ }]);
const client = wasm.run_game("horizon", resources, join);   // every package given is turned on
// once the game has loaded its mods:
await keepCompiledMods(wasm);
```

- `set_mod_packages([{name, bytes, compiled?}])` (Rust: `crates/horizon-client-web/src/mods.rs`)
  is what `prepareMods` calls; `take_compiled_mods()` returns the bytecode the game compiled.
- Compiling a mod to Pulley bytecode takes about 0.2 s per mod. `web/mods.js` keeps the result in
  IndexedDB (`horizon-mods`/`bytecode`) under `mod_cache_key(bytes)`: a SHA-256 of the `.hmod`
  with the wasmtime version and `pulley32`. The next launch deserializes it (about 30 times
  faster in the end-to-end test). The bytes are trusted only if they deserialize; anything else
  (damaged entry, other wasmtime build) is compiled again without an error.
- A mod's `storage` is files under `/horizon/.horizon-mod-data/<id>/` in the in-memory tree, and
  `persist.rs` mirrors them to `localStorage` (base64). Each mod keeps its 4 MiB quota, but
  `localStorage` allows about 5 MB per origin for everything, so a full browser store only logs a
  warning and the data lasts until the page closes.
- With no mods given, no engine is created: the page boots as before.
- Test hooks for the end-to-end test: `run_mod_command(line)` runs a command on the next game
  tick and `mods_report()` returns JSON (mod statuses, HUD panel lines, chat log, per-tick cost).

Check it (headless Chromium, a prepared `.hwp`, and the `.hmod`s `cargo test -p horizon-mods
--test sandbox` writes to `target/mods-test/mods`):

```sh
node web/tests/mods-e2e.mjs .local/web-dev/pkg target/mods-test/mods .local/web-dev/horizon-26.3.hwp
```

It runs the scenarios cold, warm, corrupt, spin, grow and perf in one browser profile and exits
non-zero on a failed check.

## Locate or install Minecraft 26.3

Horizon does not need Minecraft files to compile the codec-only WebAssembly milestone. It needs them later to prepare the private resources used by the actual client.

Common macOS official-launcher paths are:

```text
~/Library/Application Support/minecraft/versions/26.3/26.3.json
~/Library/Application Support/minecraft/versions/26.3/26.3.jar
~/Library/Application Support/minecraft/assets/indexes/34.json
~/Library/Application Support/minecraft/assets/objects/
```

Other launchers may use their own shared `meta`, `libraries`, and `assets` directories. Point `horizon-prepare --minecraft-dir` at the launcher's Minecraft root, not at a profile's `mods` or `saves` folder.

If 26.3 is absent:

1. Open an official or trusted launcher.
2. Sign in with the Microsoft account that owns Java Edition.
3. Install and launch Java Edition 26.3 once.
4. Close the game.
5. Confirm that the version manifest, client jar, libraries, asset index and objects exist.
6. Obtain the matching official 26.3 server jar for Horizon's exporters.

Do not upload either jar to a website. Preparation runs locally.

## Prepare native Horizon resources

This is Horizon's existing native workflow. It works after a complete owned 26.3 installation and matching server jar are available:

```sh
export JAVA_HOME=$(/usr/libexec/java_home -v 25)
cargo run --release -p horizon-prepare -- \
  --prepare \
  --minecraft-dir "/path/to/minecraft" \
  --server-jar "/path/to/26.3-server.jar"
```

Prepared files are written under:

```text
.local/horizon-client/26.3/
```

They contain private Minecraft-derived resources. `.gitignore` excludes `.local/`, and `tools/check_public_tree.py` rejects Minecraft files from Git.

Validate repository safety after preparation:

```sh
python3 tools/check_public_tree.py
python3 tools/check_public_tree.py --history
```

## Game files from Mojang, game data from Horizon

The page holds no Mojang file. `web/gate.js` asks the player to sign in (a preview for now,
`web/account.js`) and `web/harness.js` downloads the client jar and asset index straight from Mojang, checks
them against Mojang's SHA-1 and keeps them in IndexedDB. On every Play `harnessIngest` puts the files into the
game's in-memory folder as they are, plus the regroupings the game reads made from them (`harnessDerived`: the
19 worldgen bundles, `block-tags.json`, `damage-types.json`, `damage-tags.json`, the 1,511 structure templates;
checked equal to `horizon-prepare`'s on the real 26.3 jar, 1.3 s in Node). Nothing is compiled in the browser.

Horizon's game data ships with the page: `python3 tools/web_data_pack.py` packs the exporters' tables from your
prepared resources into `horizon-26.3-data.hwp` (30 files, 113 MB, 3.8 MB gzipped; also copied into
`.local/web-dev/`), the dev page loads it beside itself and `web/build-single.py` embeds it (`--data`, checked
against the tool's list; `--no-data` for CI). `run_game` mounts it beside the downloaded files and makes the rest
with Horizon's code: `facts.json`, `worldgen/block_flags.json` (`crates/horizon-block-facts`). The mob, chest and
sign models (`entity-models.json`) are read from the downloaded jar by `crates/horizon-entity-models`, a small Java
bytecode interpreter that runs the jar's `LayerDefinitions` and bakes every layer, with the Java library it needs
(collections with `HashMap`'s exact iteration order, streams, Guava, fastutil, JOML vectors) done natively and
codecs inert. It is checked byte for byte against `horizon-prepare`'s export: 361 layers, 0.35 s natively, 0.45 s
as WebAssembly in Node. The page asks for it once per jar (`entity_models`) and keeps the result. What is
bundled and why: `docs/legal-web.md`.

- from the jar: `assets/**`, `data/**` and `pack.png`; the jar's Java classes are never read;
- from Mojang's asset index (through the pass-through, each checked by SHA-1): `minecraft/**` apart from sounds and
  languages, and `pack.mcmeta`, over the jar's placeholders (the full title panorama, Unifont, the built-in
  resource packs, `sounds.json`); sounds and languages are `web/sounds.js` and `web/langs.js`.

Checked on the real 26.3 jar and index: 21,497 files, 22 MB, about 3 s in Node, every one byte-identical to the
`assets/` and `data/` that `horizon-prepare` writes. An old `?resources=none` link is ignored: the page always loads
the game data package (another one can be named with `?resources=`).

`node web/tests/harness-check.mjs` and `node web/tests/mojang-assets-worker-check.mjs` check it with no network.

### The sign-in gate

Council decision P45 allows the browser version on one condition: the player signs in with an account that owns
the game, as in the launcher. The page (`web/msauth.js`) runs the launcher's own steps
([microsoft-account.md](microsoft-account.md)) with the launcher's app: a device code entered at
microsoft.com/link, then Xbox Live, XSTS, Minecraft's services, the entitlements and the profile. The app
registration has no redirect address, so a redirect back to the page is not possible.

- **Until the answer is "owns the game", nothing is asked of Mojang and no game starts.** One check
  (`harnessAllowed` in `web/harness.js`) sits in front of every request to Mojang and of the hand-over of its files
  to the game, whichever part of the page asks.
- **The answer is never written down.** It lives in the page's memory (`web/account.js`), so a reload asks again
  and nothing a player writes into localStorage or IndexedDB opens the gate. No token is stored either: the scope
  is `XboxLive.signin` alone, so Microsoft issues no refresh token.
- **What goes through the site's pass-through** (`web/mojang-assets-worker.js`), because those hosts do not answer
  a web page: the device-code request (`/ms-api/devicecode`) and the three calls to Minecraft's services
  (`/mc-api/...`). Microsoft's token endpoint, Xbox Live and XSTS are asked directly. The pass-through forwards
  fixed requests only, keeps nothing and prints nothing.
- **The client ID** is not in the repository. The page reads it from `<meta name="horizon-msa-client-id">`, filled
  in when the page is deployed, and the Worker takes the same value as its `HORIZON_MSA_CLIENT_ID` variable. With
  none, the page says sign-in is not set up; on a developer's own machine (localhost) it then takes a typed name
  instead, which is the only case where files are fetched without the check.

```sh
node web/tests/msauth-check.mjs                 # the steps and the pass-through, with stand-ins
node web/tests/gate-check.mjs .local/web-dev    # a real browser: fresh, reloaded, tampered storage, ?autoplay=1
# The real services, page and Worker (wrangler dev) behind one local address; --probe goes as far as a page can
# without a person, without it you sign in yourself:
HORIZON_MSA_CLIENT_ID=<client ID> node web/tests/signin-live.mjs .local/web-dev [--probe]
```

## Make the browser resource package

`horizon-prepare web-pack` packages your prepared resources (from **Prepare native
Horizon resources** above) as one private `.hwp` file. It never packages jars, class
files, the exporters' class folders, logs or caches. Keep the package private: Git
ignores `*.hwp` and `tools/check_public_tree.py` rejects it.

A package for the title screen alone needs only textures, fonts, atlas definitions,
English and the splash texts (9.9 MB; the game itself needs the full package below):

```sh
cargo run --release -p horizon-prepare -- web-pack --root . \
  --include assets/minecraft/textures --include assets/minecraft/font \
  --include assets/minecraft/atlases --include assets/minecraft/lang/en_us.json \
  --include assets/minecraft/lang/deprecated.json --include assets/minecraft/texts \
  --include pack.mcmeta --include horizon-resources.json \
  --out .local/private-web/horizon-26.3-menu.hwp
```

Without `--include` it packages every prepared file (default output
`.local/private-web/horizon-26.3.hwp`). The same files always give the same bytes.

The full package without the 369 MB of sounds (23,204 files, 252 MB, about 16 s):

```sh
cargo run --release -p horizon-prepare -- web-pack --root . --exclude assets/minecraft/sounds
```

The page keeps the package as bytes in the browser and reads one file at a time, so a
full package does not need to fit twice in memory. The game needs the full package.
The page fetches `horizon-26.3.hwp` from beside itself, or the file named by
`?resources=`. For the dev page, link the package in:

```sh
ln -sfn ../private-web/horizon-26.3.hwp .local/web-dev/horizon-26.3.hwp
```

The browser checks the whole package (its SHA-256 trailer, then each entry's hash)
before it mounts any file, and refuses a package made for another version or protocol.
`crates/horizon-web-pack/src/lib.rs` specifies the format.

## Reach Minecraft servers (the proxy)

A page cannot open a TCP connection, so a small program relays bytes:

```sh
cargo run --release -p horizon-web-proxy
```

It listens on `ws://127.0.0.1:25580` and serves only `localhost` pages. Add servers in
Multiplayer as usual; the page asks the proxy to reach them, and the list is kept in the
browser. A different proxy: `?proxy=ws://host:port` (remembered). Any page may use it, including
one opened from a file; to limit it, name pages with `--allow-origin ORIGIN`. To reach only
some servers: `--allow-target HOST[:PORT]`.
Without the proxy the list shows "Could not reach the Horizon proxy".

The proxy also serves a control panel, in the launcher's look, at `http://127.0.0.1:25581/`
(`--admin ADDR` moves it, `--no-admin` turns it off, `--stopped` starts with the relay off). It
starts and stops the relay, changes its address, port, limit and allowed pages and servers, and
shows who is connected, which servers they reach, and how much data moved each way. It has no
password, so it only answers requests from this machine.

### Join a server

The page runs Horizon's own game, the code the native client runs
(`horizon_client::game`), so the title screen, the server list, Options, the pause menu,
the HUD, the inventory, chat, breaking and placing blocks and the rest of the native
client's screens and rules are the native ones. Pick a server in Multiplayer, or open the
page as `http://localhost:8000/?join=host:port` to join at start.

Only offline-mode servers (`online-mode=false` in `server.properties`) can be joined: an
online-mode server wants a Mojang account to vouch for the player, which a web page cannot
ask for. The page joins as a name it keeps in the browser (`Player` and five digits).

What differs from the native client, because a page has no operating system:

- one thread: `Streaming::new` runs lighting and meshing in the frame, 10 ms at a time, and
  chunk packets decode in the frame; startup loads the resources in about 2.5 s while the
  page waits;
- the connection is a task (`crates/horizon-client-web/src/connect.rs`) that does what
  `horizon_client::net`'s network thread does, over the WebSocket to the proxy;
- files are `horizon_files`: the package is read only, and `options.txt`, `servers.dat`
  and the player name are kept in the browser's `localStorage`;
- the mouse is captured with pointer lock by clicking the world; Escape frees it, which
  opens the game menu (the page gets no key event for that Escape);
- the title screen's version line reads `Voltan - Vanilla 26.3 (Rust)` (as does the tab);
- **Singleplayer** runs the world in the frame, as the game's in-frame path does, because a
  page has no threads for an integrated server. Jobs that natively run on threads run on the
  page: `horizon_threads::spawn_named` runs its job at once, `Streaming::new_inline` gives
  chunk work 10 ms of each frame, region files are written when queued
  (`save.rs` `BatchWriter`) and read through an in-memory copy (`horizon-world`'s
  `region.rs`, `MemFile`) that is written back with `horizon_files` at each sync, and the
  worldgen tables load one after the other. Worlds are kept in the browser's storage by
  `persist.rs`. Opening a world takes a few seconds of a still page; chunks then arrive
  as fast as the page can generate them (jobs over 250 ms are logged). Leaving a world runs
  the save in the frame (`Streaming::poll_save` pumps the jobs it waits for);
- **Sound** is cpal's Web Audio backend (`web/audio.js` wraps `AudioContext` before the
  glue loads and resumes it on the first click or key). Sounds decode on the page when they
  first play. No sound comes with the page, and there is no compressed set any more: a sound is
  silent until the launcher has fetched it. Whenever the launcher or the game is
  open, the launcher fetches the original of each sound (`web/sounds.js`, Settings > Sound
  quality: Better = interface, blocks, items, player, about 34 MB, Best = mobs and
  caves too, about 49 MB more, the default; music, about 293 MB, only when asked for) from Mojang itself: the asset index the launcher
  downloaded from Mojang (`web/harness.js`) names each sound by its SHA-1, the file comes through
  the site's own pass-through at `/mojang-assets/<xx>/<sha1>` (`web/mojang-assets-worker.js` in
  production, `web/dev-server.py` in development; it forwards to resources.download.minecraft.net
  and stores nothing; Settings > Developer changes its address) and is checked against that
  SHA-1, until all are kept in IndexedDB. Languages come the same way. Each Play adds the kept
  sounds to `/horizon/resources/assets/minecraft/sounds/`, and
  files that arrive while the game runs are added at once. Music (about 293 MB) is fetched only
  when Settings > Music is On. Nothing is stored in the repository.
  `node web/tests/sounds-check.mjs` checks the tiers;
- **Profile** is edited only in the launcher's Profile page (`web/profile.js`); the game has no
  Edit Profile screen or title button. The page keeps the offline name (vanilla's player-name
  rule), a default or uploaded skin (64x64 or 64x32 PNG), wide or slim arms and an uploaded cape
  in the launcher's storage. Every Play hands it to the game with `set_profile` (or
  `clear_profile` when none is stored), which writes `horizon-player.txt` before the title
  screen loads it through `profile::load` and `profile::apply`. Without a profile the game
  uses a default name and skin. The skin is worn where the server gives none, and Eaglercraft
  servers get it with the login;
- **Eaglercraft servers**: an address that is a `ws://` or `wss://` URL is an EaglerXServer
  plugin in front of a proxy whose ViaVersion takes 26.3 (protocol 777)
  (`horizon_protocol::eagler`, `horizon-client-web/src/eagler.rs`). The client logs in with
  Eagler protocol 5, the game's packets go one per binary message, the server list's status
  is the plugin's MOTD query with its icon, and the other players' skins come from the
  plugin's own messages. Checked against `tools/eagler_mock.py`, a stand-in plugin that
  bridges to the test server below; not against a real server;
- controllers: gilrs reads the browser's Gamepad API (untested here);
- **Open Pack Folder** (resource packs, shader packs) opens the browser's file picker. The
  files go in `/horizon/resourcepacks` and `/horizon/shaderpacks` in the in-memory tree and are
  kept in IndexedDB (`web/uploads.js`) between visits. The Relay panel lists them with a
  Remove button. Resource packs apply as they do natively: the overlay of the game's
  resources and the pack is built in memory (files are second names for the same bytes, not
  copies), then the renderer is opened again on the new textures
  (`BrowserGame::finish_pack`). Shader packs are listed from the same picker; applying one
  has not been tried;
- **Relays**: the button at the top left (hidden while the mouse is captured) lists the relays
  (horizon-web-proxy servers) in `localStorage`, lets you add and remove them and switch the
  one in use; press Refresh in Multiplayer after switching;

To try it without a real server:

```sh
cargo run -p horizon-protocol --example offline_server -- 25571 "My test server"
# then http://localhost:8000/?join=127.0.0.1:25571
```

Modes `online` and `kick` (third argument) show the online-mode refusal and a kick. Mode
`world` sends a small stepped grass world (17 x 17 chunks) with a red wool pillar at the
spawn, to check the drawing (`?join=127.0.0.1:25574` after starting it on port 25574). Mode
`transfer:PORT` sends the world, then a transfer to the server on that port after four seconds.

To test without a real server: `node web/tests/fake-server.mjs 25570` answers the list ping.
To try an Eaglercraft address, start the test server in `world` mode on 25574 and
`python3 tools/eagler_mock.py --icon` (add `--deny REASON` to see a refusal), then join
`ws://127.0.0.1:25590/`.
`python3 tools/package-proxy.py` writes `horizon-web-proxy` as a folder and a zip
(`.local/share/`) that builds on its own with `cargo build --release`, to hand to someone
who runs the relay on a server.
`HORIZON_LIVE=1` makes `web/tests/boot-screenshot.mjs` print the console as it arrives, and
`HORIZON_STACK=1` pauses an idle page and prints where it is; a panic in the page prints its
stack.

## Make one HTML file that runs from file://

```sh
python3 web/build-single.py
```

writes `.local/private-web/voltan.html`: the WebAssembly, the page's JavaScript and CSS and
your resource package in one file (about 66 MB: the WebAssembly and the package are
gzip-compressed, then base64, in inert `<script type="text/plain" data-blob="...">` elements
that the page decodes at start). It builds the release WebAssembly first (a few minutes; add
`--skip-build` to reuse the last build, or `--profile fast` for a quicker, larger one), then
runs `wasm-bindgen --target no-modules`, since ES modules cannot load from `file://`.

Options: `--out PATH`, `--skip-build`, `--profile`, `--wasm-opt`, `--no-gzip`. The page is code only
(about 26 MB with the unoptimised wasm) and takes no resource package: `--resources` is gone, and
`--no-assets` and `--no-touch-textures` are accepted and ignored for old command lines.

Open the file in Chrome, Edge or Safari with WebGPU: `file://` counts as a secure context
there. A page opened from a file has the origin `null`, which the relay serves like any other
page (unless you limited it with `--allow-origin`, in which case add `--allow-origin null`):

```sh
cargo run --release -p horizon-web-proxy
```

Query strings work on `file://` URLs (`voltan.html?join=host:port`). Options, the server list
and added packs are kept in the browser's `localStorage` and IndexedDB for that file's origin;
some browsers give each `file://` page its own storage, so moving the file can lose them.

The file contains no Minecraft files: the builder embeds only the WebAssembly, the page's
JavaScript, its stylesheet and Horizon's own fonts, with no resource package and no Mojang touch
textures. The player's browser downloads the game from Mojang (see "Game files from Mojang").
`.gitignore` and `tools/check_public_tree.py` still refuse `voltan*.html` as a precaution.

## Files that must never be published

Never commit, upload, attach to a release, or place on a public CDN:

- `.local/`
- `*.jar` and `*.class`
- decompiled Minecraft source
- `horizon-26.3.hwp`
- `horizon-26.3-private.html`
- prepared textures, sounds, models, fonts, registries, reports, or asset objects
- Microsoft/Minecraft tokens, profile private keys, cookies, sessions, worlds, screenshots, or server lists

A future code-only `horizon-web-code.html` may be publishable after project-specific legal and dependency-license review because it will contain no Minecraft resources. The private asset-containing file is for personal use only.

## Current machine note

On 2026-10-29, setup found Java 25 at:

```text
/Library/Java/JavaVirtualMachines/temurin-25.jdk/Contents/Home
```

The owned 26.3 client is installed by Modrinth at:

```text
~/Library/Application Support/ModrinthApp/meta/versions/26.3/26.3.jar
```

Its SHA-1 is the pinned `e877b6a07acd633fb3bb475002175cec036e7b87`.
Modrinth rewrites the version JSON and shared asset index, so setup placed Mojang's
pinned manifest and matching server jar in ignored `.local/` paths. Horizon preparation
completed successfully and wrote:

```text
.local/horizon-client/26.3/
```

The optional sound import also completed: 4,962 files, 377.3 MB, each checked against
the installed asset index. Modrinth's current `34.json` has SHA-1
`fef7718cfa739928c07c73bc0af031b88699f509`; Horizon reported it as a newer unknown
republish and still verified every copied object by its own SHA-1.
