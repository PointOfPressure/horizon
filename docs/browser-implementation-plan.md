# Implementation plan: Horizon Web

Status: implementation started. Phase A is complete for the local branch and the
codec-only portion of Phase B passes WebAssembly compilation. Horizon's own renderer
draws its loading screen on a browser canvas through WebGPU, with the HUD atlas, font
and panorama read from a verified `.hwp` resource package. The rest of the game's
resources, input, transport and game startup have not started in the browser.

Current progress (2026-10-29):

- created local branch `browser-port`;
- installed `wasm32-unknown-unknown` and `wasm-bindgen-cli` 0.2.130;
- compiled `horizon-core`, `horizon-world`, `horizon-client-core`, `horizon-items`,
  `horizon-assets` and codec-only `horizon-protocol` for WebAssembly;
- separated native protocol transport behind the default `native-transport` feature;
- added `horizon-client-web` with version, status-codec and frame/compression exports;
- built an optimized `.wasm`, generated browser/Node bindings and passed the Node
  WebAssembly smoke probe for 26.3/protocol 777;
- retained native protocol behavior: all 107 protocol unit tests pass;
- retained offline tooling behavior: all 475 Python tests pass;
- found Java 25 locally and verified Modrinth's installed 26.3 client jar as
  `e877b6a07acd633fb3bb475002175cec036e7b87`;
- downloaded and verified the pinned official manifest and server jar into ignored
  `.local/` paths;
- prepared Horizon's native 26.3 resources successfully from the Modrinth installation,
  including 4,962 individually hash-checked sound assets (377.3 MB);
- built the native Horizon client successfully with the prepared resources and verified
  its command-line startup;
- completed the first renderer browser-dependency split: `ureq`, Rustls, `ring` and
  live telemetry are absent from the WebAssembly renderer graph, while native online auth
  and skin downloads retain their current behavior;
- added explicit WebAssembly failures for online HTTP operations until the browser HTTP
  adapter lands, rather than pretending those requests succeeded;
- passed all 555 native renderer library tests and renderer Clippy after the split;
- made `arboard` native-only and provided an explicit in-memory browser clipboard
  fallback until the user-gesture Clipboard API adapter lands;
- selected wgpu's `webgpu` backend for `wasm32-unknown-unknown`, excluding Vulkan,
  Metal, DX12, GLES, `ash` and native HDR metadata from the browser graph;
- made `horizon-client-render` compile and pass Clippy for WebAssembly;
- retained native behavior after the clipboard/GPU split: 48 input tests passed,
  34 telemetry tests passed with one ignored, and 555 renderer tests passed with
  16 ignored;
- proved a WebGPU canvas with a small standalone pipeline, then replaced it with
  Horizon's own renderer (below);
- started Horizon's unmodified `Renderer` on the canvas. `horizon-client-web` exports
  `run(canvasId)`, which runs the same winit `ApplicationHandler` model as the native
  client on winit's web backend (`EventLoopExtWebSys::spawn_app`,
  `WindowAttributesExtWebSys::with_canvas`). `Renderer::new` keeps its
  `Arc<winit::Window>` parameter: winit's web window provides the canvas handle wgpu
  needs, and the browser awaits `Renderer::new` with `spawn_local` instead of
  `pollster`. Decision: the planned move of `Renderer::new` off `winit::Window` is
  unnecessary, and winit's web backend will also deliver keyboard and mouse events for
  the input unit;
- the canvas draws Horizon's loading-screen frame (`title` frame: panorama cube map
  and HUD) with `level_loading::draw_progress`'s bar, the HUD atlas Horizon builds
  without textures, and a generated (non-Mojang) panorama, all through every pipeline
  Horizon creates at start;
- browser runtime fixes in `horizon-client-render`, behavior-neutral natively:
  - `std::time::Instant`/`SystemTime::now` replaced by `web-time` (a re-export of
    std natively; std's clocks panic on `wasm32-unknown-unknown`);
  - error-scope checks go through `gfx::scope_error`: `pollster::block_on` natively, a
    logged asynchronous check in the browser, where blocking would stop the event loop
    that resolves the scope (Condvar waits panic there);
  - WGSL that Naga accepts but Chrome's Tint rejects: `hud.wgsl` and `entity.wgsl`
    sample their single-mip atlas and glint textures with `textureSampleLevel(.., 0)`
    after a non-uniform `return` (same texels: one mip level, equal min/mag filters),
    and `entity.wgsl` parenthesises a `<<`/`|` expression with Naga's grouping;
  - `Renderer::adapter_info()` for the page's status line;
- `web/tests/boot-screenshot.mjs` also records browser log entries (where WebGPU
  validation errors appear) and full panic stacks;
- verified in headless Chrome for Testing: no panic or WebGPU validation error, 30+
  frames at 1280x720 with the panorama and bar visible in the screenshot. Native
  checks after these changes: Clippy (native and wasm) clean, 555 renderer library
  tests passed (16 ignored). `horizon-client`: 679 passed, 21 ignored, and 1 failed,
  `entity_nbt::axolotl_nbt_tests::bucket_cooldown_and_brain_memories_survive_and_expired_cooldown_is_removed`
  (`m.has_effect("glowing")`). It fails the same way on an unmodified checkout of the
  base commit with the same prepared resources, so it predates the port. The module
  is 2.6 MB after wasm-bindgen.

- added the `.hwp` v1 resource package (F1, F2 and the mounting part of F4):
  - `crates/horizon-web-pack`: the format (magic, version, JSON manifest with target
    26.3/protocol 777, source jar hashes from `horizon-resources.json`, generator, the
    private marker, a sorted canonical index with offset, length, codec and SHA-256 per
    entry, then a whole-file SHA-256 trailer), size and path limits, a streaming writer
    and a verifying reader. Both refuse jar and class entries. Tests use synthetic
    files only;
  - `horizon-prepare web-pack [--resources] [--out] [--include]...`: packages the
    prepared folder, skipping `classes/`, `client-classes/`, jars, class files, logs,
    caches and dot files, and writes atomically. Repeated runs give identical bytes.
    The menu subset is 4,207 entries, 9.6 MB;
  - `crates/horizon-files`: `std::fs` re-exported natively (no behavior change), and in
    the browser the same names over files mounted in memory. Decision: this mounted
    tree stands in for the planned `ResourceSource` parameter, so loaders keep their
    `Path` signatures and move over one file at a time. Migrated so far: the HUD atlas,
    font, sprites, atlas sources, trims and zip reads (`hud.rs`, `font.rs`, `sprites.rs`,
    `atlas_sources.rs`, `trims.rs`, `zip.rs`);
  - the HUD atlas decodes on one thread in the browser, where threads cannot be spawned;
  - the page fetches the package, verifies all of it, mounts it (about 0.6 s for the
    menu subset in headless Chrome) and builds the HUD atlas (4096x5120, 4,456 sprites),
    font and title panorama through Horizon's own loaders. Verified in headless Chrome
    and on the user's Mac: the real 26.3 panorama and text in Minecraft's font;
  - `*.hwp` is in `.gitignore`, and `tools/check_public_tree.py` rejects it (with a test);
  - native checks: Clippy clean on both targets; renderer 555 passed (16 ignored),
    `horizon-prepare` 44, `horizon-web-pack` 7, `horizon-files` 4, Python 475;
    `horizon-client` 679 passed with the same single base-commit axolotl failure.

  Known limits: the package is copied into WebAssembly memory to verify and mount it.
  That is fine for the menu subset but not for a full package, which needs
  entry-by-entry reads from a Blob. There is no file picker or persistent storage yet.

- `horizon-client`'s library now builds for the browser (`--no-default-features`),
  so the browser runs Horizon's own title screen and Options code. Changes, all
  behavior-neutral natively:
  - native-only dependencies moved to native targets: `ureq` (server-pack downloads,
    services profile lookups in `horizon-server-files`), live telemetry, desktop wgpu
    backends, `socket2` and `if-addrs` (`horizon-friends`). In the browser these fail
    as unavailable (no HTTP client, no sockets, no Discord pipe, no live ping);
  - `std::time::Instant`/`SystemTime::now` replaced by `web-time` in `horizon-client`
    (std types natively), and chrono's `wasmbind` for local time in the browser;
  - `getrandom` 0.2/0.3 use Web Crypto in the browser (`horizon-friends`);
  - language files (`lang::ResourceSource for PathBuf`), GUI sprite metadata
    (`ui::load_metadata`) and the splash texts read through `horizon_files`;
- `crates/horizon-client-web/src/menu.rs`: the browser's version of the native
  `StartupMenu` event handling: title screen, Options (all pages), credits, mouse
  (click, drag, wheel), keyboard (text fields, Escape, Tab, Enter, edit shortcuts,
  F11 fullscreen). Settings are `options.txt` text in `localStorage`
  (`horizon.options.txt`), read with `Settings::parse` and written with
  `Settings::serialize`;
- verified in headless Chrome: title screen with splash, Singleplayer opens Create New
  World, typing a world name, Escape back to the title, Multiplayer's third-party
  warning, Options opens, a changed FOV is stored (`fov:0.925`). Native: Clippy clean;
  `horizon-client` lib 679 passed (the same single axolotl failure), bin 163,
  horizon-ctl 18, integration tests pass; client-core 44, renderer 555, friends 34,
  server-files 12, prepare 44, web-pack 7, files 4;
- not yet in the browser: playing or creating worlds, joining servers, resource and
  shader pack folders, the built-in resource packs list, and Quit (a page cannot close
  itself; the button says so). The menu logic is a port of `StartupMenu`; sharing one
  implementation is a later cleanup.

- full package read entry by entry, and the game's core data loaded in the browser:
  - `horizon-web-pack` reads in pieces: `index_len`/`Index` parse the header and
    manifest alone, `Checksum` streams the whole-file hash, `Index::check` verifies one
    entry. `horizon-files` gained lazy mounts (`mount_lazy`, a `Source` trait). The
    browser keeps the package as the page's `Uint8Array` and copies an entry in only
    when it is read (`crates/horizon-client-web/src/package.rs`), so the package is
    not held twice in WebAssembly memory;
  - `horizon-prepare web-pack --exclude PREFIX`; the full package without sounds is
    23,204 files, 252 MB, written in about 16 s. Verifying the whole file and mounting
    it takes about 1.5 s in headless Chrome;
  - startup file reads in `horizon-world`, `horizon-items`, `horizon-client-core`,
    `horizon-client-render` and `horizon-client` go through `horizon_files` (about
    360 calls, plus the `exists`/`is_dir`/`is_file` checks on resource paths). Left on
    `std::fs`: world saves, server-pack downloads, log and screenshot files;
  - the sprite disk cache is off in the browser (a read-only package has nowhere to
    write it);
  - `crates/horizon-client-web/src/game_data.rs` runs the same loaders as the native
    client's `load_resources`: assets and block models, block facts, biomes,
    environment, light tables, collision shapes, movement properties, items, recipes.
    Open the page with `?gamedata=1`. Natively and in the browser both load 35,723
    block states, 67 biomes, 1,658 items, 1,266 crafting and 116 cooking recipes, with
    the same 1,763 recipe names. The browser takes about 1.4 s, the native debug test
    about 6 s;
  - `web/dev-server.py` serves the page with caching off.

- multiplayer, first part: the proxy, the browser transport and the server list:
  - `crates/horizon-web-proxy`: a small native program. A page connects a WebSocket to
    `ws://127.0.0.1:25580/connect?host=H&port=P`; the proxy opens TCP to the Minecraft
    server (with its `_minecraft._tcp` SRV lookup, via `horizon_protocol::resolver`) and
    copies bytes both ways. It never reads packets: protocol, compression and
    encryption stay between the page and the server. WebSocket handshake and framing
    are written in `ws.rs` (no new dependencies). Safe by default: listens on localhost
    only, serves only `localhost` pages (`--allow-origin` for others, `null` for a file),
    optional `--allow-target`, a connection limit, and a failed connection closes with a
    reason the page shows. 19 tests, 8 of them over real sockets;
  - in the page: `ws.rs` (a browser `WebSocket` as an awaitable byte stream) and `net.rs`
    (a `Connection` framing packets with the native `frame`/`Cfb8` code, and the status
    ping); the proxy address comes from `?proxy=ws://host:port` and is remembered;
  - `horizon_client::net` gained a ping hook, so the Multiplayer list's pings run on the
    page's event loop in the browser and on threads natively (`ping_all` shares one
    finish step);
  - `horizon-files` can write in the browser (`write`, `remove_file`, `rename`, a change
    hook). `servers.dat` goes through it and the page keeps it in `localStorage`
    (`persist.rs`), so added servers stay between visits;
  - verified: the browser pinged a separate Node implementation of the status protocol
    through the proxy (`web/tests/fake-server.mjs`) and read its MOTD, players and
    version; adding servers in the Multiplayer screen works (checked by the user).
- multiplayer, second part: joining offline-mode servers (`online-mode=false`):
  - `session.rs` does login, configuration and the play state with `await`, the way
    `horizon-client`'s `net::run` does with threads: handshake, `Hello` with the offline
    UUID, compression, `LoginFinished`, client information and brand, configuration
    (known packs, registries and tags into `Dynamic`, keep-alive, ping, cookies),
    then play: keep-alive and ping replies, teleport confirmation (relative axes
    handled), chunk batch acknowledgments, `PlayerLoaded`, a `ClientTickEnd` every
    50 ms, chat (system, disguised, player), reconfiguration, disconnects. Every play
    packet goes through the protocol crate's decoder; failures are counted and logged;
  - an online-mode server (`Hello` with `should_authenticate`) is refused with a clear
    message, since the page cannot call Mojang's session server. A server that asks for
    encryption without an account is handled. Resource packs (declined unless required),
    codes of conduct, dialogs and transfers end the join with an explanation: the page
    cannot show or follow them yet;
  - the Multiplayer screen's Join works: a connecting screen with Cancel, and on a
    failure or kick the native "Connection Lost" screen with the reason. A simple
    "connected" screen shows the server's state and chat, with Disconnect (also Escape).
    The player name is a random `PlayerNNNNN` made once and kept in the browser
    (`localStorage` key `horizon.name`);
  - `?join=host:port` joins at start; `crates/horizon-protocol/examples/offline_server.rs`
    is a small server for tests (modes `normal`, `online`, `kick`, `world`);
  - verified in headless Chrome through the proxy against that server: login, configuration and play
    reached; the server saw the client information, brand, teleport confirmation, chunk
    batch acknowledgment, `PlayerLoaded`, ticks and echoed keep-alives; chat and position
    arrived; Escape and the Disconnect button both close the connection on the
    server's side; an online-mode server, a kick and a refused connection each end with
    their reason. The mock uses this repository's own codecs, so a real server is the
    check that it matches the wire (not yet run: a Horizon dedicated server needs the
    player to accept the Minecraft EULA).
- drawing the server's world (`world.rs`, `app.rs`):
  - `Streaming::new_inline` runs the mesher and light jobs on the calling thread within a
    time budget (10 ms a frame) where there are no threads; the job body moved out of the
    worker closure into `job_runner`, so native threads run the same code;
  - `ChunkFormat` (a chunk packet to a client column) moved from the binary into
    `horizon_client::chunk_format` so the browser shares it with the native client;
  - the session queues level events (registries, Login/Respawn, chunks, light, block
    changes, chunk centre and radius, time) and `WorldView` applies them to a `World` and
    a `Streaming` without a generator, as `game/remote.rs` does;
  - on first join `WorldResources` loads the block models, facts, biomes, light, mesh and
    fog tables and the renderer is rebuilt with the block textures on the same device;
  - the frame has the biome-blended sky and fog, day time and the camera at the
    player's eyes; verified in headless Chrome against the `world` mode of the test
    server (289 chunks, textured terrain, sky and fog).
- movement (`world.rs`, `app.rs`): `PlayerMotion` with the native motion and collision
  tables runs the client tick (20 a second, at most 5 caught up per frame) once the
  chunk under the player is lit; the session sends what the world view queues
  (`Play.outbox`: teleport acknowledgment, `PositionSender` packets, input, sprint, flight,
  `ClientTickEnd`) and stops sending its own tick end once the view drives; the camera is
  smoothed between ticks; keys come from winit, mouse look from a `mousemove` listener
  under pointer lock; verified in headless Chrome: the player falls onto the ground,
  turns, walks into a wall and stops, and the test server receives `MovePlayerPos` with
  the on-ground and collision flags.
- mouse and chat: pointer lock is requested on `pointerdown` (the canvas cancels it, which
  stops the browser sending `mousedown`; the first version listened for that and never
  locked); look comes from `pointermove`; Escape ends the lock and shows a game menu
  (Back to Game, Disconnect) in place of the old permanent Disconnect button; without pointer
  lock the left button drags to look; T/Enter and / open chat, sent unsigned; verified in
  headless Chrome (chat reaches the server; the game menu draws and Disconnect returns to the
  title; headless Chrome refuses the lock, so the real lock is for a person to try).
- the game itself in the browser (replaces the small viewer, `world.rs`, `session.rs` and
  `menu.rs`, which were removed): the native `Game` moved from the `horizon-client` binary
  into the library (`pub mod game`; `extern crate self as horizon_client` keeps its paths),
  and `game::browser::BrowserGame` is the page's way in: it loads the resources
  synchronously (about 2.5 s), starts the game at its title screen, gets a window and an
  async WebGPU renderer (`build_renderer_async`), and passes events on. What a page lacks
  was replaced one piece at a time:
  - `Streaming::new` runs its jobs in the frame without threads;
  - `net::Session` on wasm queues packets and starts a connection task registered by the
    page (`set_web_connector`, `crates/horizon-client-web/src/connect.rs`);
  - `horizon_files::current_dir` and `temp_dir` stand in for `std::env`, the frame limiter
    does not sleep, the clock is `web_time`, and registry and options reads and writes go
    through `horizon_files`;
  - Escape freeing the pointer lock opens the game menu (`BrowserGame::pointer_lost`).
  Verified in headless Chrome: the title screen with clouds in the panorama, joining the
  test server by `?join=`, the world with sky, clouds, hand, hotbar, tutorial toast and chat,
  walking (position, input packets) and sending chat.
  Not yet: sound, `.hwp` picker, singleplayer, mods, and everything that needs a thread
  (to be found by use: each is a `thread::spawn` that fails in the browser).

  Not yet: the remaining startup stages (`GameCpuResources`, world-rest loading,
  `PackResources`, entity models), sounds, a file picker and persistent storage for the
  package, then the WebSocket proxy and multiplayer.

Related architecture and legal analysis:
[`browser-port-plan.md`](browser-port-plan.md).

Baseline: Horizon Java Edition 26.3 rewrite at
`c8012dff3a58ac07667ca737914619246de943b7` when this plan was written.
Rebase deliberately before implementation; rerun scope selection and record the new
commit rather than silently following upstream during a milestone.

## Product definition

Build a browser client with the same broad delivery shape as Eaglercraft, without
copying or depending on Eaglercraft source:

- Horizon remains the Rust game implementation.
- Rust compiles to `wasm32-unknown-unknown`.
- Horizon renders into an HTML canvas through WebGPU.
- The browser connects to ordinary Java Edition 26.3 servers through a WebSocket-to-TCP
  proxy.
- The personal release is one HTML file containing the WebAssembly client and resources
  prepared locally from the user's legitimate Minecraft 26.3 installation.
- The repository and any public source release contain no Mojang jars, classes,
  decompiled source, prepared resources or game assets.
- Existing native Horizon builds and vanilla differential harnesses continue to work.

The first playable milestone is multiplayer-only. Integrated singleplayer, browser
world saves, mods and advanced native features follow after the remote client is stable.

## Confirmed assumptions

1. The primary target is a personal build, not a publicly hosted asset-containing game.
2. The private final artifact may contain locally prepared Mojang assets and data, but
   should not contain client/server jars, `.class` files or decompiled Java source.
3. The private HTML will not be committed, uploaded, sold, mirrored or shared.
4. A code-only HTML may be published later after legal and license review.
5. WebGPU is the initial renderer requirement. WebGL fallback is a later compatibility
   project.
6. Desktop Chrome/Chromium, Firefox and Safari are the initial browser matrix when their
   current versions expose the required WebGPU features. Mobile is not an MVP target.
7. The first network path is a self-hosted Horizon Web proxy. Direct raw TCP is impossible
   in ordinary browsers.
8. Offline-mode test servers come before Microsoft online-mode integration.
9. Native Horizon is the behavior reference. Browser-specific approximations require an
   explicit documented exception.

## Deliverables

### Source deliverables

- `horizon-client-web.wasm`
- generated but reviewable JavaScript bindings
- a handwritten minimal browser bootstrap
- browser platform adapters
- WebSocket proxy
- `.hwp` private resource-container reader/writer
- browser integration and screenshot tests
- code-only and private single-HTML builders
- artifact scanners and reproducibility manifests

### User deliverables

- `horizon-web-code.html`: redistributable code-only client; asks for resources
- `horizon-26.3.hwp`: locally generated private resource package
- `horizon-26.3-private.html`: locally generated private all-in-one client
- `horizon-web-proxy`: separately run proxy service or deployment package

### Development-only inputs

- Horizon's existing Rust source
- existing 354 parity scripts, 313 Java oracles and 312 Rust probe/example files
- locally owned Minecraft 26.3 client/server inputs
- Java 25 for `horizon-prepare` and vanilla oracles
- synthetic browser fixtures that contain no Mojang material

## High-level architecture

```text
horizon-26.3-private.html
│
├── HTML/CSS loading and error shell
├── embedded JavaScript bootstrap
├── embedded Horizon WebAssembly
├── embedded Horizon-owned UI assets and license notices
└── embedded private .hwp resource container
       │
       ▼
Browser runtime
├── Horizon shared game and remote-client logic
├── Horizon protocol 777 codecs
├── Horizon item/component/registry/world logic
├── Horizon meshing and WebGPU renderer
├── Web platform adapters
│   ├── canvas, input, pointer lock and fullscreen
│   ├── requestAnimationFrame and timers
│   ├── IndexedDB/OPFS
│   ├── Web Audio
│   ├── fetch and clipboard
│   └── workers and diagnostics
└── WebSocket byte-stream transport
       │
       ▼
horizon-web-proxy
├── target policy and rate limits
├── DNS/SRV resolution
├── TCP connection
└── ordered binary stream to Java Edition 26.3 server
```

## Intended repository structure

```text
crates/
  horizon-platform/          # traits and shared platform value types
  horizon-platform-native/   # wrappers around current native behavior
  horizon-platform-web/      # wasm-bindgen/web-sys implementation
  horizon-client-web/        # browser cdylib and async lifecycle
  horizon-web-pack/          # deterministic private resource container
  horizon-web-proxy/         # standalone WebSocket-to-TCP service
web/
  index.template.html
  bootstrap.js
  style.css
  tests/
  fixtures/                  # original/synthetic only
tools/
  build_web.py
  audit_web_artifact.py
  test_browser.py
  test_web_proxy.py
docs/
  browser-port-plan.md
  browser-implementation-plan.md
  browser-building.md
  browser-proxy.md
  browser-security.md
```

The exact crate split should be validated by the compile spike. Do not create every
crate before its boundary is needed.

## Core design rules

### Keep one gameplay implementation

Do not copy `game.rs`, `remote.rs`, renderer modules or packet types into browser-only
versions. Extract platform boundaries so native and browser targets call the same
behavior. Browser tests supplement existing parity harnesses rather than becoming a
second specification.

### Keep protocol codecs in Rust

The browser proxy carries an ordered byte stream. Horizon's Rust code remains responsible
for protocol 777 packet IDs, framing, compression, encryption, login, configuration,
registries, play packets and secure chat. JavaScript must not maintain a duplicate packet
implementation.

### Keep the proxy protocol-independent

The proxy should not parse ordinary play packets. It validates its own control handshake,
opens an authorized TCP destination and transports framed bytes with backpressure. This
keeps encryption end-to-end between the browser client and Minecraft server and avoids a
second protocol implementation.

### Make resources addressable, not filesystem-shaped

Shared loaders receive a `ResourceSource` instead of assuming `Path` and `std::fs`.
The native adapter maps it to the prepared directory. The browser adapter maps it to an
indexed `.hwp` Blob/OPFS object. Resource-pack layering is logical and immutable rather
than symlinking/copying an overlay directory.

### Single-thread correctness first

The MVP must work without `SharedArrayBuffer`, COOP or COEP. Expensive tasks initially run
in bounded increments that yield to the event loop. Later workers use separate WASM
instances and transferable data. Shared-memory threads remain optional.

## Phase and task dependency map

```text
A Baseline and CI
├── B Codec-only WASM
│   ├── C Platform interfaces
│   │   ├── D WebGPU shell
│   │   ├── E Browser input/game loop
│   │   ├── F Resource container/import
│   │   └── G Async transport/proxy
│   │       └── H Login/configuration
│   │           └── I Remote multiplayer
│   └── J Existing harness preservation
├── K Single-HTML build ── requires D, E, F, I
├── L Online authentication ── requires H, security review and app registration
└── M Singleplayer/workers ── requires stable I and storage recovery
```

## Phase A: baseline, branch and browser CI

### A1. Create the work branch

- Create `browser/main` or another dedicated branch from the recorded upstream commit.
- Do not commit directly to upstream `main`.
- Add a writable fork as `origin` and keep official Horizon as `upstream` before any push.
- If this work is intended for upstream contribution, open/claim the required issue first.
- Install Horizon's Git hooks with `git config core.hooksPath .githooks` only if the user
  wants this checkout to use them; do not change global Git configuration.

### A2. Record the baseline

Run and save the results outside Git where appropriate:

```sh
python3 tools/check_public_tree.py
python3 tools/check_public_tree.py --history
python3 -m unittest discover -s tests -v
python3 tools/pr_ready.py --quick
```

Do not prepare or run vanilla data against the user's normal Horizon/Minecraft homes.
Use the existing scratch-environment rules.

### A3. Add browser toolchain CI

- Install `wasm32-unknown-unknown` in CI.
- Pin `wasm-bindgen-cli`, `wasm-opt` or equivalent tools by version and checksum.
- Add a browser-specific Cargo feature set with audio/controllers/HDR/native transports off.
- Add a compile-only job before browser runtime tests exist.
- Keep current native formatting, clippy, unit and parity jobs unchanged.

Acceptance:

- Baseline native checks pass or pre-existing failures are recorded exactly.
- Browser CI can build an empty `cdylib` reproducibly.
- Public-tree history remains clean.

## Phase B: codec-only WebAssembly proof

### B1. Split protocol codecs from native transport

Files to start with:

- `crates/horizon-protocol/src/lib.rs`
- `crates/horizon-protocol/src/connection.rs`
- `crates/horizon-protocol/src/resolver.rs`
- `crates/horizon-protocol/src/frame.rs`
- `crates/horizon-protocol/src/packets/`
- `crates/horizon-protocol/Cargo.toml`

Add features resembling:

```toml
[features]
default = ["native-transport"]
codec = []
native-transport = ["codec"]
web-crypto = ["codec"]
```

The exact Cargo shape may differ, but packet codecs must compile without TCP, DNS,
threads or `std::io` socket ownership. Frame/compression algorithms remain shared.
Configure `getrandom` for browser Web Crypto only on `wasm32`.

### B2. Compile foundational crates

Check, in dependency order:

```sh
cargo check --target wasm32-unknown-unknown -p horizon-core
cargo check --target wasm32-unknown-unknown -p horizon-world --lib
cargo check --target wasm32-unknown-unknown -p horizon-client-core
cargo check --target wasm32-unknown-unknown -p horizon-items
cargo check --target wasm32-unknown-unknown -p horizon-assets
cargo check --target wasm32-unknown-unknown -p horizon-protocol --no-default-features --features codec
```

Gate filesystem/worldgen executables and native examples where needed. Do not hide errors in
shared library code merely to make `cargo check` green.

### B3. Browser codec fixture

Create `horizon-client-web` with exports that:

- return Horizon and protocol versions;
- decode synthetic status/configuration/play packet fixtures;
- round-trip a component-rich item stack;
- verify compressed frame boundaries;
- return structured errors to JavaScript without panicking.

Acceptance:

- The same synthetic fixture produces equal native and browser outputs.
- Malformed lengths/NBT/components fail with the same error category.
- No native socket or resolver code appears in the WASM dependency graph.

## Phase C: platform interfaces

Introduce interfaces one seam at a time. Each task must first migrate native callers and
pass existing tests before adding a web implementation.

### C1. Clock and lifecycle

Replace direct sleeps, spins and wall-clock assumptions with:

- monotonic `now`;
- wall-clock time;
- schedule-next-frame;
- schedule-after;
- page visibility/focus;
- quit/suspend/resume notification.

Native behavior stays equivalent. Browser rendering uses `requestAnimationFrame`; fixed ticks
use a bounded accumulator. Resume after a suspended tab drops excessive catch-up work.

### C2. Resource source

Add asynchronous/indexed capabilities:

- open by canonical path;
- exact read and range read;
- exists/stat;
- deterministic prefix listing;
- immutable layer stack;
- cancellation and progress.

Convert loaders in functional groups rather than one huge patch. Keep path-based native adapters.

### C3. User storage

Define namespaces for:

- settings;
- server list;
- command/chat history;
- imported vanilla resource package;
- resource/server packs;
- screenshots;
- cookies scoped to server;
- later worlds/saves.

Browser implementation uses IndexedDB for metadata and Blob references initially. OPFS becomes
required only for large mutable worlds. Every write is versioned and atomic from the caller's
view.

### C4. HTTP and external links

Replace direct `ureq` calls with bounded async requests. The API includes:

- method, endpoint class and body;
- response byte cap;
- redirect policy;
- cancellation;
- content type;
- redacted errors.

Never expose an unrestricted browser fetch primitive to pack/server data.

### C5. Input and clipboard

Keep Horizon's semantic actions. Adapt DOM/winit-web events at the edge:

- physical key code for controls;
- composition/text events for text entry;
- mouse movement and buttons;
- wheel precision;
- pointer lock;
- touch mapping;
- clipboard under user gesture;
- fullscreen under user gesture.

### C6. Audio

Keep Horizon's sound-event selection, category, attenuation, panning, pitch and lifetime logic.
Define an output backend replacing `cpal` with Web Audio. Do not fork game sound rules.

Acceptance:

- Native builds use platform-native adapters with unchanged behavior.
- Shared crates no longer directly reach native facilities in browser-enabled paths.
- Each adapter has failure behavior; no method silently pretends success.

## Phase D: WebGPU renderer

### D1. Target-specific wgpu setup

- Keep wgpu 30.0.1 and winit 0.30.13 during the first renderer spike.
- Enable WebGPU target features only for `wasm32`.
- Do not compile Vulkan, Metal, DX12, GLES, HDR or native `wgpu-hal` patch paths into WASM.
- Replace `pollster::block_on` startup with an async browser initialization path.
- Attach winit's web window/canvas or a direct raw-window-handle canvas after a focused spike.

### D2. Capability profile

Build a browser GPU profile from adapter limits/features. Disable or substitute:

- timestamp queries when unavailable;
- native HDR surfaces;
- desktop present modes;
- unsupported indirect draw behavior;
- large texture-array assumptions;
- readback paths that block the event loop.

Do not request optional features merely because a desktop adapter exposed them.

### D3. Rendering progression

1. loading screen and text;
2. synthetic block atlas;
3. one section mesh;
4. sky/fog/weather;
5. entities and block entities;
6. held item and HUD;
7. particles, overlays and post effects;
8. full streamed remote world.

### D4. Device loss and resize

- Reconfigure the surface on CSS/device-pixel resize.
- Pause submission while hidden or zero-sized.
- Recreate recoverable GPU resources after device loss.
- Show a detailed unsupported/device-lost screen instead of a blank canvas.

Acceptance:

- Synthetic native and browser captures match within a documented tolerance.
- Renderer allocates within measured browser limits.
- Resize, scale factor, hide/show and device-loss fixtures do not crash.

## Phase E: browser game shell and input

### E1. Async application boot

Replace the native `main` assumptions with exported stages:

```text
init_logging → inspect_capabilities → open_resource_store → load_resources
→ create_renderer → enter_title → run_frames
```

Every stage reports progress and can fail to the HTML shell. Panics become a bounded crash report
without private resources, tokens or server chat.

### E2. Event mapping

Map browser/winit-web events to the existing `Game` methods. Avoid spreading `web_sys` types through
gameplay. Input behavior remains under Horizon's existing harnesses plus browser event tests.

### E3. Browser lifecycle

- pause pointer lock on Escape/focus loss;
- preserve network keepalives while rendering is throttled where possible;
- cap resumed tick work;
- prompt before closing only during an unsafe future save operation;
- release GPU/audio/network resources on explicit quit;
- treat browser refresh as an expected disconnect.

Acceptance:

- Title, options, multiplayer and loading screens operate in-browser.
- Physical key and IME text paths work.
- Pointer lock and audio require and respect user gestures.

## Phase F: private resource package

### F1. Specify `.hwp` version 1

Required fields:

- magic and format version;
- target `26.3` and protocol 777;
- input hashes from `research-lock.json`;
- Horizon preparation commit;
- sorted canonical path index;
- entry offset, codec, stored/raw length and SHA-256;
- package-level checksum;
- private-content marker;
- no user identity or local paths.

Use synthetic fixtures only in Git.

### F2. Extend `horizon-prepare`

Add `web-pack` without changing default native preparation. Reuse existing exporters and verified
prepared outputs. The command should either package a valid prepared directory or invoke normal
preparation first.

### F3. Browser import

- select file through a user gesture;
- stream/hash before accepting;
- verify target, source hashes, index and every accessed entry;
- estimate quota and ask before persistent storage;
- publish atomically;
- retain previous valid package on failure;
- provide storage size, source/version and delete/reimport UI.

### F4. Resource loading

Refactor in this order:

1. manifest, language and UI prerequisites;
2. registries, block/item facts and components;
3. models, block states, atlases and textures;
4. entity/block-entity resources;
5. fonts;
6. sounds/music;
7. optional vanilla built-in packs;
8. user and server pack overlays.

Acceptance:

- Locally prepared package reaches the title screen after import.
- Reopening the browser reuses verified local storage.
- Corrupt/truncated/oversized/traversal packages fail without replacing valid data.
- Public-tree and artifact scans reject `.hwp` or embedded private markers.

## Phase G: proxy and asynchronous transport

### G1. Proxy service

Implement a small Rust service in `horizon-web-proxy`:

- WebSocket endpoint;
- client hello with proxy protocol version and destination;
- allowlisted protocol/version policy;
- DNS/SRV resolution;
- TCP byte-stream bridge;
- ordered backpressure;
- idle/connect/session timeouts;
- frame/message/session byte caps;
- structured close/error codes;
- health and capability endpoint.

### G2. SSRF and deployment controls

Default public policy blocks:

- loopback;
- RFC1918/private ranges;
- link-local and multicast;
- IPv6 local/special ranges;
- cloud metadata addresses;
- DNS answers changing into blocked ranges;
- invalid hostnames and ports.

Local testing requires an explicit `--allow-loopback` flag. Production documentation requires TLS
termination, origin policy, rate limits and no credential logging.

### G3. Browser transport

Expose ordered incoming byte chunks and bounded outgoing queues. Preserve connection closure and
partial TCP reads. Horizon packet framing remains in WASM.

Acceptance:

- Status ping works through arbitrary chunk boundaries.
- Slow browser and slow server apply backpressure instead of growing memory.
- Target-policy tests cover direct IP, DNS, SRV, redirect/rebinding and IPv6 cases.

## Phase H: login and configuration

Convert `horizon-client/src/net.rs` from a blocking thread function into a transport-independent
state machine. Suggested states:

```text
Disconnected
Connecting
Handshake
Login
Encrypting
Configuration
Play
Reconfiguring
Transferring
Closed
```

### H1. Offline login

Port handshake, Login Start, compression, Login Success, Login Acknowledged and errors.

### H2. Configuration

Port client information, brand, known packs, feature flags, registry data, tags, resource-pack
push/pop, cookies, keepalive/pong, dialogs, code of conduct, server links and Finish Configuration.

### H3. Encryption

Retain Horizon's RSA/AES and framing logic with browser-safe randomness. Validate performance and
constant-time expectations of the selected primitives. The proxy should see only encrypted
Minecraft payload after encryption activates.

### H4. Reconfiguration and transfer

Keep cookies origin/server scoped. A transfer to a different host must pass proxy target policy and
show the destination where native behavior or security requires it.

Acceptance:

- Recorded native and browser state traces agree.
- Invalid packet ordering fails closed.
- No play packet reaches `Game` before configuration finishes.
- Reconnect, reconfiguration and transfer release prior state.

## Phase I: remote multiplayer

Use `game/remote.rs` and existing renderer/game modules. Compile out local simulation paths only
where they prevent the browser target from building.

### I1. World entry

- dynamic registries and tags;
- Join Game and dimension metadata;
- chunk batch start/end;
- chunk, biome, light and block-entity data;
- spawn teleport and confirmation;
- view/simulation distance.

### I2. Player loop

- movement and rotation;
- server corrections;
- sprint, sneak, swim, fly and spectator;
- health, hunger, experience, game mode and abilities;
- death, respawn and dimension changes.

### I3. Entities

- spawn and removal;
- metadata and attributes;
- relative/absolute movement;
- equipment, effects and animation;
- passengers, mounts and leashes;
- all 26.3 entity rendering paths.

### I4. Inventory and interactions

- component-rich stacks;
- state IDs and authoritative recovery;
- all menu layouts;
- click, drag, shift, drop and creative operations;
- recipes, recipe book, merchants and workstations;
- use/place/mine prediction and sequence acknowledgements.

### I5. Presentation

- system and player chat;
- command tree and suggestions;
- scoreboards, teams, tab list and boss bars;
- titles, maps, advancements and statistics;
- sounds, music, particles and weather;
- server packs, links and dialogs.

Acceptance:

- No unsupported normal-play protocol packet.
- Overworld, Nether and End round trips work.
- A 30-minute scripted session has bounded memory and queues.
- Existing affected parity harnesses remain green.

## Phase J: browser test and harness integration

### J1. Preserve native harnesses

Changes to shared code use:

```sh
python3 tools/parity.py --changed-files paths.txt --list
python3 tools/parity.py --changed-files paths.txt
python3 tools/pr_ready.py
```

Java oracles stay on development machines with legitimate game inputs. They are never embedded in
the HTML.

### J2. WebAssembly tests

Add `wasm-bindgen-test` coverage for:

- protocol fixtures;
- resource package parsing;
- platform value conversions;
- key/text input mapping;
- storage format migration;
- structured error/panic boundaries.

### J3. Browser integration

Use Playwright or an equivalent pinned browser driver for:

- boot/capability failures;
- resource import and persistence;
- WebGPU synthetic captures;
- pointer lock, focus, keyboard, IME, mouse and touch;
- proxy status/login/configuration;
- full authorized 26.3 session;
- browser refresh/reconnect;
- single-HTML no-external-code audit.

All runs use temporary browser profiles, temporary proxy config and temporary server/world data.
Never automate the user's real Microsoft account in CI.

### J4. Visual parity

Render deterministic synthetic scenes in native Horizon and Horizon Web. Compare dimensions,
geometry, colors and text with tolerances justified by backend color/rasterization differences.
Keep exact logical harnesses for mesh/model/HUD generation.

Acceptance:

- Browser tests are selected from changed files like native harnesses.
- CI never needs or downloads Mojang content.
- Private self-hosted tests run only after trusted review.

## Phase K: single-HTML builders

### K1. Code-only builder

`tools/build_web.py code`:

- locked release Cargo build;
- wasm-bindgen generation;
- optional wasm-opt pinned by checksum;
- deterministic JS/CSS minification;
- embedded WASM and bootstrap;
- license and source notices;
- build manifest and commit;
- artifact audit;
- SHA-256 and optional release signature.

Output: ignored `dist/horizon-web-code.html` locally; a future public release may publish it after
legal review.

### K2. Private builder

`tools/build_web.py private` or `horizon-prepare web-html`:

- accept a verified code-only HTML;
- accept a verified `.hwp` package;
- embed it without re-encoding every entry unnecessarily;
- add private marker and personal-use warning;
- default to `.local/private-web/horizon-26.3-private.html`;
- refuse tracked paths and known release-upload folders;
- print the final size and SHA-256;
- never upload or open a network destination.

### K3. Runtime extraction

The HTML locates embedded sections by fixed marker/offset metadata, exposes the WASM bytes to
`WebAssembly.instantiate`, and exposes the `.hwp` bytes as a Blob supporting slices. Avoid copying
the entire resource package into WASM memory.

### K4. Workers inside one file

When workers are added, embed their JS/WASM payloads and create Blob URLs at runtime. Revoke URLs on
shutdown. Portable mode must not need shared-memory isolation headers.

Acceptance:

- The private file runs from a documented local static server and HTTPS.
- `file://` support is claimed only if tested on each supported browser.
- No code or private resource network fetch occurs at startup.
- The public artifact audit rejects the private artifact as intended.

## Phase L: Microsoft online mode and secure chat

This phase depends on an approved project-owned Microsoft application ID.

### L1. Sign-in

- device-code flow for a public client;
- Minecraft token, entitlements and profile;
- no client secret;
- tokens in memory by default;
- no refresh token persistence until separately reviewed;
- explicit sign-out and memory clearing.

### L2. Session service

Use a narrowly scoped authenticated proxy endpoint only where browser CORS prevents direct service
requests. Bind requests to a session and rate-limit them. Never return or log another user's data.

### L3. Certificates and chat

- fetch profile certificates through the approved flow;
- hold private key material in memory;
- send chat session update;
- sign messages and command arguments through Horizon's secure-chat code;
- preserve acknowledgements, last-seen tracking and trust indicators.

Acceptance:

- local mock covers every failure state;
- authorized real-account test joins a secure-profile server;
- no token/key appears in HTML, URL, logs, crash report, storage export or telemetry.

## Phase M: singleplayer and broader Horizon features

Start only after multiplayer reaches the first-playable gate.

### M1. Integrated server worker

Compile Horizon's server-side game path into a dedicated Worker WASM instance. Replace blocking
in-memory `Pipe` with ordered transferable message buffers. The client still joins through protocol
777, preserving Horizon's current architecture.

### M2. Browser worlds

- OPFS region/player/level storage;
- atomic temporary writes and journal/recovery;
- quota and low-space checks;
- explicit import/export;
- backup before upgrade;
- crash/tab-close recovery tests.

### M3. Generation, light and meshing workers

Use separate WASM instances and transferable buffers. Bound worker count, queue size and memory.
Optional shared-memory builds may be offered only on properly isolated HTTPS deployments.

### M4. Packs and mods

- resource and data packs through browser imports;
- no arbitrary JavaScript execution;
- decide whether to retain a capability-limited WebAssembly mod ABI;
- native Rust mods require rebuild-time inclusion and cannot be dynamically loaded like desktop
  libraries.

### M5. Browser-equivalent extras

- Gamepad API for standard controllers;
- browser screenshot downloads;
- opt-in postMessage/local automation bridge;
- no promise of native HDR metadata, Tailscale, direct LAN sockets, OS keychain, Discord native RPC,
  service installation or process launching.

Acceptance:

- Singleplayer saves survive refresh and recover from interrupted writes.
- Generated chunks and gameplay remain covered by existing native parity harnesses.
- Unsupported native features are hidden or clearly marked, not left as broken controls.

## Security workstream

Security is a gate in every phase:

- preserve packet/NBT/component/frame bounds;
- add per-queue and per-resource memory budgets;
- protect against archive traversal, duplicates and decompression bombs;
- never render untrusted text through `innerHTML`;
- confirm external HTTP(S) links;
- enforce proxy SSRF and DNS-rebinding rules;
- rate-limit proxy and auth endpoints;
- scope cookies to server identity;
- sanitize crash reports and diagnostics;
- default telemetry off;
- treat imported resources and worlds as private;
- sign code-only releases and record reproducible hashes;
- never auto-upload private HTML/resource packages.

## Performance workstream

Measure before optimizing:

| Metric | Gate |
| --- | --- |
| HTML/WASM size | Recorded for every release; unexpected growth fails review. |
| WASM compile/instantiate | Measured cold and warm. |
| Time to loading/title frame | Separate GPU initialization and resource loading. |
| Resource package import | Streaming progress; no full duplicate in memory. |
| Configuration registries | Time and retained heap recorded. |
| Chunk decode/mesh/upload | Queue depths and p50/p95/p99 timing. |
| Frame time | Fixed native/browser scenes and browser GPU details. |
| Audio cache | Bounded decoded bytes and voice count. |
| Long session | Thirty-minute heap, GPU and queue growth. |

Use release LTO, stripping and wasm-opt only after correctness tests. The first target is stable
8–12 chunk multiplayer rendering, not Horizon's native 1024-chunk distant-terrain feature.

## Implementation review units

Use small dependency-ordered changes:

1. Protocol codec Cargo feature.
2. Empty web crate and compile CI.
3. Native/browser clock seam.
4. Synthetic WASM protocol fixture.
5. WebGPU loading frame.
6. Semantic input event adapter.
7. `.hwp` schema and synthetic reader/writer.
8. `horizon-prepare web-pack` output.
9. Browser private-pack import/storage.
10. Read-only resource source for title prerequisites.
11. Full model/texture resource source.
12. Proxy control protocol and target policy.
13. Async browser byte stream.
14. Status ping.
15. Offline login and compression.
16. Configuration and dynamic registries.
17. First remote chunk.
18. Player movement/teleport/keepalive.
19. Entities and metadata.
20. Inventory/components/menus.
21. Chat/commands/presentation packets.
22. Web Audio.
23. Server resource packs and skins.
24. Code-only HTML builder/audit.
25. Private single-HTML builder.
26. Full browser E2E and performance gate.
27. Online authentication and secure chat.
28. Integrated-server worker and OPFS worlds.

Every unit must state affected native harnesses, web tests, security implications and private-data
handling. Interface changes land before broad caller migrations.

## First-playable gate

The multiplayer MVP is complete when:

- Horizon's shared 26.3 code compiles to WebAssembly without native TCP/files/audio/process paths;
- a locally generated `.hwp` imports and persists;
- WebGPU renders terrain, entities, held item, HUD and menus;
- browser input supports ordinary keyboard/mouse play and text composition;
- status, offline login, compression, configuration and play run through the hardened proxy;
- dynamic registries, chunks/light/biomes, all three dimensions, movement, entities, inventory,
  interaction, chat, commands, sounds, particles, death/respawn and reconnect work;
- no normal play packet is unsupported;
- queues and memory remain bounded in the long-session test;
- affected existing Horizon harnesses and browser tests pass;
- the private builder produces one personal HTML and the public scanner rejects it from release;
- the code-only HTML contains required licenses, source commit and non-affiliation notice;
- limitations are visible and accurate.

## Complete-product gate

The broader product is complete when online-mode and secure chat work with a project-owned approved
app registration, integrated singleplayer runs in a worker, browser worlds have tested atomic
storage/recovery, resource/data packs work through private imports, optional workers improve
performance without becoming required, and each native Horizon feature has a documented browser
implementation or explicit platform/legal exclusion.

## Immediate next action

Begin only with **Phase A and Phase B**. They answer the highest-risk question at low cost: whether
Horizon's core, world, item, asset and protocol crates can compile and execute correctly as
WebAssembly without pulling in native transport and operating-system assumptions.

Do not prepare Minecraft assets or implement the private HTML until the codec-only WASM proof and
WebGPU loading-frame proof both pass.
