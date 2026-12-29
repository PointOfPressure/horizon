# Horizon browser and single-HTML port plan

Status: planning only. No browser code, Minecraft files, prepared resources, or
WebAssembly build outputs are committed by this document.

Baseline inspected: Horizon `main` at
`c8012dff3a58ac07667ca737914619246de943b7` on 2026-10-29. The checkout contains
3,602 tracked files, including 354 `tools/test_*_parity.py` scripts, 313 Java
oracle files, and 312 Rust probe/example files. Preserve this history and the
harness system throughout the port.

## Decision

Build a browser target from Horizon rather than translating Horizon back into
JavaScript or reviving the former MinecraftJS 1.17.1 implementation.

The target is a **Horizon multiplayer client compiled to WebAssembly**, rendered
through WebGPU, hosted by one self-contained HTML file. The first release reuses
Horizon's 26.3 protocol, registries, item components, remote-world handling,
meshing, renderer, UI, and parity-tested rules. Browser-specific adapters replace
native TCP, files, audio, clipboard, HTTP, timing, and process/thread behavior.

A complete native-client compile is not the starting point. Integrated
singleplayer, world saves, native mods, LAN hosting, friends tunnels, HDR,
controllers, and other OS-dependent features are added later through explicit
browser equivalents. Code that cannot exist in a browser is feature-gated rather
than emulated inaccurately.

## Product and distribution goals

1. Java Edition 26.3, protocol 777, with Horizon's existing remote-server behavior.
2. One distributable `horizon-web.html` containing only redistributable project
   code, WebAssembly, JavaScript glue, CSS, Horizon-owned media, and required
   license notices.
3. No Mojang jar, class, decompiled source, texture, sound, model, font, generated
   registry, prepared resource, or other Minecraft content in the public HTML,
   repository, release, CDN, or source map.
4. A local preparation path for an owner of Minecraft Java Edition 26.3 to create
   and import a private browser resource pack.
5. An optional local-only builder that combines the public HTML and that user's
   prepared resources into a private all-in-one HTML. The output remains ignored,
   carries a personal-use warning, and is never published by the project.
6. Ordinary Java servers remain reachable through a separately deployed relay or
   proxy because browsers cannot open raw TCP sockets.
7. Existing native Horizon builds and parity harnesses remain working from the
   same shared gameplay sources.
8. Browser limitations are stated honestly. Eaglercraft or another project's
   availability is not evidence that its distribution model is permitted.

## Legal and licensing boundary

This is an engineering risk-control plan, not legal advice. Public release needs
review by a qualified lawyer or written permission from Mojang/Microsoft before it
is represented as compliant.

The current Minecraft EULA allows original tools and mods under conditions but
prohibits distributing Mojang's game, game content, altered game files, or a
modded version. The Usage Guidelines also prohibit redistributing game files and
require third-party products to avoid appearing official. Horizon's own policy
already keeps all Minecraft files and prepared outputs outside Git.

### Public artifact: code only

`dist/horizon-web.html` may contain:

- Horizon's MIT-licensed original Rust code compiled to WebAssembly;
- original browser adapter and bootstrap code;
- Horizon's own names, UI additions, icons, and design assets where their licenses
  permit redistribution;
- third-party code and data whose licenses permit static linking and embedding;
- `LICENSE`, `THIRD_PARTY_NOTICES.md`, generated dependency license notices, source
  offer/link, exact commit, build recipe, and checksums;
- a prominent statement equivalent to: **NOT AN OFFICIAL MINECRAFT PRODUCT. NOT
  APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.**

It must not contain `.local/`, the outputs of `horizon-prepare`, Minecraft's asset
index objects, sounds, game fonts, extracted JSON/NBT, Java exporter outputs,
client/server jars, or decompiled sources. `tools/check_public_tree.py` remains a
release gate and gains a browser-artifact scanner.

### Owner-provided resource artifact

Add a local command such as:

```text
horizon-prepare web-pack --minecraft-dir PATH --server-jar PATH --out horizon-26.3.hwp
```

The command:

- accepts only files matching `research-lock.json`;
- runs the existing exporters locally with Java 25;
- writes a deterministic indexed container for browser loading;
- records source hashes, format version, preparation-tool commit, file sizes, and
  per-entry hashes;
- includes no access token, launcher account data, paths, username, machine name,
  world, screenshot, server list, options, or resource packs unless the user
  separately selects them;
- prints that the result contains Mojang content for the owner's personal use and
  must not be redistributed;
- defaults to `.local/` or another ignored output directory.

The public HTML imports this file through a browser file picker and stores it in
OPFS or IndexedDB on that device. The project server never receives it.

### Optional private all-in-one HTML

A second local command may produce a literal private single file:

```text
horizon-prepare web-html --client dist/horizon-web.html \
  --resources horizon-26.3.hwp --out horizon-26.3-private.html
```

This command is for the owner's own machines. It embeds the private resource pack
inside a copy of the code-only HTML, adds a visible/private manifest and warning,
uses an ignored default output path, and refuses release/CI directories. Public
release automation must reject any HTML carrying the private-pack marker.

### Authentication and ownership

Do not use Horizon upstream's Microsoft application ID for a fork without
permission. Register this project's own public-client Azure application, obtain
Mojang approval, and keep the ID configurable. Never embed a client secret.

For the first release, asset ownership is established by local preparation from
the user's installed copy. Online-mode multiplayer is a separate account feature:

- prefer device-code sign-in through an approved public-client app;
- keep Minecraft access tokens in memory by default;
- do not place refresh tokens in localStorage or inside the HTML;
- if persistent sign-in is offered, design it with a dedicated security review and
  an origin-bound backend/session rather than pretending browser storage is an OS
  keychain;
- proxy only the session-service and certificate requests that browsers cannot
  make directly; never log or cache credentials;
- require an ownership/entitlement check before any optional official-game
  downloader is considered.

A hosted asset service that downloads or serves prepared Mojang content is out of
scope without written permission and legal review. Per-user authentication alone
does not automatically make redistribution permissible.

## Repository findings that shape the port

### Reusable with little or bounded adaptation

- `horizon-core`: deterministic math, random, positions, palettes and version data;
  only `libm` as a dependency.
- `horizon-world`: chunk/NBT/data structures and rules; its core dependencies are
  WebAssembly-compatible, while filesystem/worldgen entry points need gating.
- `horizon-client-core`: text, translations, NBT paths, scoreboards, boss bars,
  game rules and registries.
- `horizon-items`: item stacks, 26.3 data components, blocks, enchantments,
  cooldowns and bundles.
- `horizon-assets`: block-state and item-model parsing/baking.
- `horizon-protocol` packet codecs: protocol 777 types are separated by handshake,
  status, login, configuration and play state.
- `horizon-client/src/game/remote.rs`: current remote-world packet behavior,
  prediction, entities, containers, chat, dimensions and resource packs.
- `horizon-client-render` meshing, lighting, HUD, model and WGSL code once resource,
  surface and platform access are separated.
- Existing native tests and vanilla differential harnesses.

### Native coupling that must be removed or gated

- `horizon-protocol/src/connection.rs` is a blocking `TcpStream`/`Read`/`Write`
  transport with threads, condition variables and synchronous DNS.
- `horizon-client/src/net.rs` owns a network thread and blocking channels.
- `game.rs` is a large native `winit::ApplicationHandler` and directly receives
  `WindowEvent`, `DeviceEvent`, `ActiveEventLoop`, `Window` and `KeyCode` types.
- Renderer creation accepts `Arc<winit::window::Window>`, selects native Vulkan,
  Metal, DirectX or GL backends, and is initialized through blocking native flow.
- The client and render crates directly read resource paths and write options,
  pack overlays, command history, screenshots, logs and caches with `std::fs`.
- `horizon-client-render` uses `cpal`; input uses `arboard`; the client optionally
  uses `gilrs` and DualSense native APIs; HTTP uses blocking `ureq`.
- Chunk streaming, parallel maps, resource loading, skins, audio decoding, world
  generation and the integrated server use native threads.
- `horizon-hdr`, thread-priority code, Discord presence, agent-control sockets,
  LAN/friends TCP, server code, launcher and native mod loading have no direct
  browser equivalent.
- The actual game/client crates contain no `wasm32`, `wasm-bindgen`, `web_sys`, or
  `js_sys` conditional path today. Existing WebAssembly support is for guest mods,
  not the client.
- The local Rust toolchain is new enough, but only `aarch64-apple-darwin` is
  installed. `wasm32-unknown-unknown` must be added before the compile spike.

## Chosen architecture

### New crates and directories

Proposed ownership:

| Path | Responsibility |
| --- | --- |
| `crates/horizon-platform` | Platform-neutral traits and shared value types for clock, tasks, resources, storage, HTTP, transport, clipboard, links, telemetry and lifecycle. |
| `crates/horizon-platform-native` | Existing native implementations moved behind the traits without changing native behavior. |
| `crates/horizon-platform-web` | `wasm-bindgen`/`web-sys` implementations for browser APIs. |
| `crates/horizon-client-web` | WebAssembly `cdylib`, asynchronous boot, browser game lifecycle and exports consumed by the bootstrap. |
| `web/` | Handwritten HTML template, minimal JavaScript bootstrap, CSS, manifest schema and browser integration tests. |
| `crates/horizon-web-pack` | Read/write/index/verify the deterministic owner-prepared resource container; no Mojang data in tests. |
| `tools/build_web.py` | Reproducible code-only single-HTML builder and artifact audit. |

Do not duplicate gameplay modules into a `web` fork. Shared logic stays in existing
crates; only platform adapters and unavoidable web orchestration are target-specific.

### Platform interfaces

Define narrow capabilities rather than one global platform object:

- `Clock`: monotonic time, wall time, animation-frame scheduling and visibility.
- `TaskRuntime`: spawn CPU work, async work and delayed work; no assumption that a
  spawned task shares memory.
- `ResourceSource`: async open/read/range/list/stat over the built-in prepared pack,
  user resource packs and server resource packs.
- `UserStore`: settings, server list, command history, screenshots, cookies and
  optional worlds, each under an explicit namespace and quota policy.
- `GameTransport`: ordered binary messages plus close/error/backpressure; packet
  framing/encryption remains in Rust where appropriate.
- `HttpClient`: bounded HTTPS request with allowed-origin policy, redirects, size
  limit, cancellation and redacted errors.
- `AudioOutput`: decoded buffers, source nodes, gain/pan/pitch/loop, suspend/resume
  and user-gesture activation.
- `Clipboard`, `OpenExternal`, `Fullscreen`, `PointerCapture`, `GamepadSource` and
  `Diagnostics` as separate optional capabilities.

Native adapters should wrap current behavior first. That gives the existing native
harnesses a regression gate while web adapters are added.

### Browser runtime model

Use one WebAssembly instance on the browser main thread for the first playable
multiplayer build:

- `winit`'s web event-loop path owns or attaches to one canvas;
- `wgpu` uses the WebGPU backend;
- `requestAnimationFrame` drives rendering;
- the fixed 20 TPS clock catches up with a bounded number of ticks;
- networking is asynchronous and queues decoded events without a blocking receive
  thread;
- loading screens await resources and GPU setup rather than `pollster::block_on`;
- expensive startup work yields between stages.

Do not require `SharedArrayBuffer` for the first release. A literal file or simple
static host cannot reliably supply cross-origin isolation headers. Later CPU workers
use separate WebAssembly instances and transferable buffers. Shared-memory threads
may be an optional hosted-build optimization, never a correctness requirement.

### Network model

The public HTML cannot speak TCP. Support these transports behind one interface:

1. **Horizon WebSocket proxy**: the required first path. It resolves SRV, opens TCP,
   applies outbound-address policy, and carries an ordered byte stream. The Rust
   client keeps protocol 777 framing, compression, login/configuration/play state,
   encryption and packet codecs unless a security review chooses proxy termination.
2. **Wisp or compatible stream relay**: optional after the main proxy works.
3. **Eagler-compatible relay**: optional compatibility adapter, not the protocol
   authority and not required for release.
4. **WebTransport**: optional where an explicitly compatible gateway exists.

The proxy is a separate distributable service, not hidden inside the HTML. It must
block loopback/private/link-local/metadata targets by default, validate DNS rebinding,
limit connection count/rate/bytes, enforce TLS in production, redact credentials,
and expose protocol/version capability discovery.

Refactor `horizon-protocol` so `buf`, `frame`, `crypto`, `rsa`, `secure_chat`,
`registry`, `text`, `item`, `chunk` and `packets` compile without
`connection`/`resolver`. Add features such as `codec` and `native-transport`; browser
code supplies an async byte-stream adapter. `getrandom` must use its browser-safe
Web Crypto path.

### Resource model

Path-based synchronous resource loading cannot remain the browser contract.
Create a versioned `.hwp` container:

- fixed magic and format version;
- canonical UTF-8 paths with traversal rejection;
- sorted index with offset, compressed length, raw length, codec, SHA-256 and media
  class;
- manifest containing Minecraft input hashes and preparation-tool source commit;
- independent chunks so large sounds/textures can be range-read;
- optional dictionary/block compression only after browser benchmarks;
- no executable scripts or HTML;
- hard limits for entry count, path length, total raw size, per-entry size,
  compression ratio, image dimensions and decoded audio duration.

At import, verify the complete file and manifest before publishing it to browser
storage. Keep the previous valid pack until the new one verifies. Small JSON/NBT
and model tables may be prefetched; textures and sounds remain indexed and load on
demand. Resource-pack overlays should become a logical layered view instead of a
filesystem tree of links/junctions.

## Milestone plan

### Milestone 0: project governance and clean baseline

- Create a browser-port tracking issue before implementation if work will be sent
  upstream, then follow Horizon's `/claim` and small-PR policy. For a private fork,
  record that upstream contribution rules still guide change size and validation.
- Create a dedicated browser branch/worktree; do not develop on upstream `main`.
- Rename the current remote to `upstream` after a writable fork remote exists.
- Record baseline commit, Rust version, wasm-bindgen tooling and browser matrix.
- Run `python3 tools/check_public_tree.py --history`, Python tests and the normal
  native quick gate before architectural changes.
- Generate a dependency-license report and flag crates that cannot be embedded in a
  public HTML under their terms.

Exit gate: clean native baseline, documented upstream/fork relationship, complete
license inventory, and no private game material in Git.

### Milestone 1: compile feasibility spike

Add `wasm32-unknown-unknown` locally and make only these libraries compile first:

1. `horizon-core`;
2. `horizon-world` library without filesystem/worldgen executables;
3. `horizon-client-core`;
4. `horizon-items`;
5. `horizon-assets`;
6. `horizon-protocol` codec-only feature.

Feature-gate native binaries/examples only when the target requires it; do not weaken
native tests. Add a tiny `horizon-client-web` that exports version/protocol, decodes a
protocol fixture and returns a deterministic result to JavaScript.

Exit gate: a reproducible locked WebAssembly build runs in a real browser, protocol
777 configuration/play fixtures decode identically to the native library, and the
native gate still passes.

### Milestone 2: browser canvas and WebGPU proof

- Select target-specific `wgpu` features instead of compiling Vulkan/Metal/GLES for
  WebAssembly.
- Use the exact wgpu/winit versions already locked until the spike proves their web
  support; do not upgrade both during the port.
- Add asynchronous adapter/device/surface initialization for an existing canvas.
- Render Horizon's loading screen, then one synthetic section using existing WGSL,
  mesh and atlas code.
- Handle resize, device loss, minimized/hidden tabs, scale factor and unsupported
  WebGPU with a readable HTML error screen.
- Establish minimum WebGPU limits from actual shaders and buffers; avoid requesting
  desktop-only features such as native indirect-count, timestamp queries or HDR.

Exit gate: one code path renders the same synthetic scene natively and in browser;
Playwright captures and compares the browser result within documented pixel tolerance.

### Milestone 3: platform seam without gameplay forks

Introduce platform traits and move native implementations behind them in small PRs:

1. clock and lifecycle;
2. input/window/clipboard/external links;
3. resource reads and user storage;
4. HTTP;
5. tasks and worker messages;
6. audio;
7. diagnostics/logging/screenshots.

Each extraction first preserves native behavior and its existing tests. Only then add
the web implementation. Replace direct `std::fs`, `std::thread`, `ureq`, `cpal`,
`arboard`, process/environment and OS calls in shared modules or gate the module as
native-only.

Exit gate: the native client still starts from its existing interfaces, while the web
crate can reach title/loading UI without fake filesystem paths or blocking calls.

### Milestone 4: legal prepared-resource pack

- Implement `.hwp` writer in `horizon-prepare` and shared reader in
  `horizon-web-pack`.
- Build fixtures entirely from original synthetic files.
- Add import, verification, progress, cancellation, quota check, replacement and
  deletion UI.
- Port resource loading in dependency order: language/font metadata, block/item
  facts, registries/components, block states/models, textures/atlases, entities,
  sounds, then optional built-in packs.
- Replace link/junction overlay construction with an immutable layered resource
  resolver. Keep pack ordering, filters, overlays and merge semantics under existing
  resource-pack parity tests.
- Add a preparation report showing exactly which inputs were consumed and which
  outputs are private.

Exit gate: a user can prepare locally, import once, close the browser, reopen the
code-only HTML, and reach the title screen using device-local resources. The public
artifact scanner proves that none of those resources entered the HTML or Git.

### Milestone 5: browser input, UI and game loop

- Map physical keys, text composition, mouse buttons, wheel, pointer lock, focus,
  visibility, fullscreen, touch and browser back/close behavior.
- Preserve Horizon's semantic input and UI code; isolate `winit` web events at the
  shell where possible.
- Use IME/composition events for chat, signs, books and text fields. Do not treat
  `keydown` text as Unicode input.
- Require a user gesture before pointer lock, fullscreen, clipboard write or audio.
- Replace sleeping/spinning frame limiters with animation-frame and timer scheduling.
- Bound tick catch-up after a suspended tab to avoid minutes of simulation/network
  work on resume.

Exit gate: title/options/server-list UI, keyboard-layout tests, chat composition,
pointer lock, pause/resume, resize, fullscreen and touch smoke tests pass in the
supported browser matrix.

### Milestone 6: WebSocket proxy and status path

Create a small separately deployable proxy with no Minecraft assets:

- binary ordered stream over WebSocket;
- DNS/SRV resolution and TCP connection;
- backpressure and close semantics;
- configurable host allow/deny policy with private ranges blocked by default;
- request, connection, bandwidth and frame limits;
- TLS deployment documentation;
- no authentication tokens in URLs or logs;
- capability/version endpoint.

Port Horizon status ping through `GameTransport`. Keep protocol 777 status framing and
JSON parsing in Rust. Add test servers for partial frames, merged frames, close during
write, malformed lengths, slow consumer, DNS failure and policy refusal.

Exit gate: the single HTML can ping an authorized 26.3 server through the proxy and
show MOTD, version, players, favicon and latency without native TCP code in WASM.

### Milestone 7: login and configuration

Port the existing `net.rs` login/configuration state machine from blocking-thread flow
to an async poll/event state machine while retaining Horizon packet codecs and behavior:

- handshake and Login Start;
- compression and frame boundaries;
- offline login;
- RSA/AES online login primitives through Web Crypto-compatible randomness;
- login plugin/cookie packets;
- Login Acknowledged;
- client information and brand;
- known packs, feature flags, registries, tags, resource packs, dialogs, server links,
  code of conduct, keepalive/pong and Finish Configuration;
- reconfiguration and transfer.

No play packet reaches `Game` before configuration completes. Proxy and browser state
machines must agree about which side owns framing, compression and encryption; prefer
one owner to avoid double transforms.

Exit gate: an authorized offline-mode 26.3 server reaches play, repeated reconnects
work, malformed/state-invalid traffic fails closed, and configuration traces match the
native client's event sequence.

### Milestone 8: remote multiplayer gameplay baseline

Compile only the remote-client slice of `Game` first. Feature-gate integrated server,
world creation, local ticking, saves, LAN host, friends, dedicated server, control
socket and native mods.

Port in this order:

1. Join Game, dynamic registries and dimension entry;
2. chunk batches, palettes, biomes, light, block entities and unload;
3. teleport confirmation, movement, abilities and corrections;
4. entities, metadata, attributes, equipment, passengers, effects and removal;
5. inventory, menus, components, recipes, creative and authoritative resync;
6. sounds, particles, maps, scoreboards, boss bars, titles and advancements;
7. chat, commands, secure chat, server links/dialogs and resource packs;
8. all remaining protocol-777 packets in the existing coverage ledger.

Do not replace remote behavior with browser-specific approximations. Shared
`remote.rs` logic should run unchanged after platform inputs and network events are
normalized.

Exit gate: a scripted 30-minute server session covers movement, all three dimensions,
containers, combat, death/respawn, chat/commands, resource reload and reconnect with no
unsupported packet, decode warning, console error or unbounded queue.

### Milestone 9: browser audio, skins and server packs

- Keep Horizon's mixer, sound selection, attenuation, category and lifecycle logic.
- Replace only the `cpal` output with Web Audio. Decode Ogg/Vorbis either with existing
  Rust code or browser codecs after byte-for-byte/behavior tests.
- Resume the audio context only after user interaction; handle device/suspend changes.
- Fetch skins/capes and server packs through the bounded HTTP/proxy layer with origin,
  MIME, redirect, digest and size validation.
- Store server packs separately from the immutable owner-prepared vanilla pack and
  remove them according to protocol lifecycle.
- Preserve the existing 250 MiB pack cap or tighten it for browser quotas based on a
  measured policy.

Exit gate: existing sound/resource rules still pass natively; browser integration
covers spatial audio, categories, pause/resume, pack prompt/download/reload/pop and
failed-download rollback.

### Milestone 10: code-only single HTML build

`tools/build_web.py` should:

1. build `horizon-client-web` locked and reproducibly;
2. run `wasm-bindgen`;
3. strip names/debug sections for release while keeping separate unpublished symbols;
4. run a pinned `wasm-opt` configuration only after semantic tests;
5. minify the small handwritten JS/CSS with pinned tools;
6. embed WASM, worker bootstrap, JS, CSS, Horizon-owned fonts/icons and notices into
   one HTML template;
7. generate `build-manifest.json` internally or as downloadable text with source
   commit, Rust/tool versions, dependency lock hash, features and artifact SHA-256;
8. scan the resulting HTML for forbidden paths, file signatures, known pinned Mojang
   hashes, private-pack marker, access tokens and source maps;
9. produce `SHA256SUMS` and use Horizon's release-signing model for publication.

At runtime, decode the embedded WASM without a network request. Worker code and worker
WASM, when introduced, are created from in-document bytes and Blob URLs. The build
must work from HTTPS and a documented local static server. `file://` is a separate
acceptance target because browser security policies differ; failure there must be
reported honestly rather than bypassed with unsafe flags.

Provide two deployment profiles from the same HTML bytes:

- static HTTPS with recommended COOP/COEP, CSP, Permissions-Policy and cache headers;
- portable single-file mode without shared-memory threads, with the unavoidable CSP
  limitations documented.

Exit gate: one code-only HTML reaches title and joins a server after resource import;
its hash reproduces from the recorded environment; no external code/resource request
occurs before the player explicitly chooses sign-in, proxy, server or pack action.

### Milestone 11: authentication and secure online play

This milestone requires the project owner's Azure/Mojang registration and cannot be
completed by code alone.

- Implement approved device-code flow or a reviewed origin-bound web session.
- Verify entitlements and profile with the project's own app registration.
- Proxy discovery/session join where CORS requires it without exposing logs or other
  users' sessions.
- Implement/finalize 26.3 profile certificates and secure-chat signing in the browser
  path, keeping private material in memory and clearing it on sign-out/tab close as
  far as browser APIs permit.
- Add explicit offline, expired, revoked, child-account, banned, multiplayer-disabled,
  no-profile and service-outage states.
- Add threat-model review for XSS, token exfiltration, malicious proxies, redirect
  confusion and untrusted server chat/components.

Exit gate: ownership, online-mode join and secure chat pass against local mocks and an
authorized real account/server; no secret appears in URL, storage export, logs, crash
reports, HTML, screenshots or telemetry.

### Milestone 12: full browser feature expansion

Add browser equivalents after multiplayer is stable:

#### Singleplayer and worlds

- Run Horizon's integrated server in a dedicated Worker with a separate WASM instance.
- Replace the in-memory blocking `Pipe` with message channels and transferable packet
  buffers.
- Store region/player/level data in OPFS with atomic journal/temporary-write recovery.
- Add import/export for user-selected worlds; never scan arbitrary local paths.
- Move generation, lighting and save compression off the render thread.
- Test tab close, crash, quota exhaustion and partial write recovery before enabling
  existing worlds by default.

#### CPU workers

- Package worker entry points inside the single HTML.
- Use separate instances and message passing first. Add shared-memory threads only as
  an optional cross-origin-isolated hosted mode.
- Transfer chunk/mesh buffers rather than cloning; cap outstanding work and memory.
- Preserve deterministic RNG/order where vanilla parity depends on it.

#### Resource/data packs and saves

- Import packs with file/directory pickers, copy them into project storage, and retain
  origin metadata.
- Keep executable behavior limited to Horizon's supported data-pack language.
- Add quota display, pack/world backup, export and delete controls.

#### Controllers and platform extras

- Map standard controllers through the Gamepad API.
- Treat DualSense adaptive triggers, OS keychain, native Discord presence, HDR metadata,
  direct LAN sockets, Tailscale and process launching as unavailable unless the browser
  exposes a safe equivalent.
- Replace agent-control sockets with an opt-in, origin-checked `postMessage` or local
  WebSocket bridge. It must be disabled by default and require a visible session grant.

#### Mods

Native Rust mods cannot be dynamically linked into a downloaded WebAssembly binary.
Choose one explicit policy:

1. compile approved first-party mods into release features;
2. retain a sandboxed WebAssembly component ABI for browser mods; or
3. declare external code mods unsupported and support data/resource packs only.

Do not download and execute arbitrary JavaScript. Any browser mod runtime needs a
capability manifest, deterministic limits, no ambient network/filesystem access and a
separate security review.

Exit gate: each enabled feature has a browser-native design, recovery behavior and
real-browser tests. Native-only features remain hidden rather than shown as broken UI.

## Harness and test strategy

### Preserve existing parity evidence

The browser port does not replace vanilla differential testing. Keep all existing
oracles, probes and scripts. Shared logic changes continue through
`tools/parity.py --changed-files` and `tools/pr_ready.py`. Native probes remain the
fastest way to prove game rules, packet codecs, resources and rendering calculations.

Do not ship Java/Python harness code to players. It remains development-only.

### Add browser-specific layers

Create these test groups:

- `wasm-compile`: every browser-supported crate checks for
  `wasm32-unknown-unknown` with locked dependencies and release features.
- `wasm-unit`: `wasm-bindgen-test` for codec, resource-container, input mapping,
  storage serialization and platform error cases.
- `browser-render`: synthetic terrain/entity/item/HUD scenes captured in real
  browsers and compared with native Horizon outputs.
- `browser-network`: proxy plus mock TCP server for framing, status, login,
  configuration, compression, encryption, cookies, transfer and backpressure.
- `browser-26.3-e2e`: authorized local vanilla server, scratch server world, imported
  private resources and scripted remote session.
- `browser-pack`: synthetic `.hwp` and resource/server pack import, corruption,
  traversal, zip/compression bombs, quota and rollback.
- `browser-storage`: fresh/reopen/upgrade/delete/export, interrupted transaction and
  low-quota behavior.
- `single-html`: offline code boot, embedded-WASM integrity, Blob worker, no accidental
  external fetch, license panel, disclaimer and public-artifact scan.
- `browser-security`: CSP/XSS payloads in MOTD/chat/components, malicious pack names,
  redirect/origin tests, token redaction and proxy SSRF/DNS-rebinding cases.
- `browser-performance`: startup, import, registry decode, chunk decode/mesh/upload,
  frame percentiles, memory, GPU allocation and long-session queue bounds.

Use fresh browser profiles and temporary server/world/resource locations. Never point
a test at the user's normal browser profile, Minecraft folder, Horizon home, worlds or
account tokens.

### Supported-browser release matrix

Define support from measured capability, not user-agent strings:

- WebAssembly, WebGPU and required texture/buffer limits;
- pointer lock and keyboard/mouse input;
- IndexedDB, plus OPFS where required;
- Web Audio;
- Blob URLs and workers for later milestones.

Test current stable Chrome/Chromium, Firefox and Safari on their supported desktop
platforms. Mobile is experimental until memory, touch, WebGPU limits and background-tab
behavior pass separately. Show an exact missing-capability report on unsupported systems.

## Performance and size budgets

Set measured budgets during the spike and fail regressions against checked-in benchmark
metadata. Track at least:

- raw and compressed WASM/HTML bytes;
- parse/compile/instantiate time;
- first error/loading frame and first title frame;
- imported resource index time and storage size;
- configuration registry decode and retained memory;
- chunk decode, light, meshing and GPU upload queues;
- median, p95 and p99 frame times in fixed server scenes;
- audio decode/cache size;
- 30-minute heap/GPU growth and reconnect cleanup.

Use release LTO and size optimization only after profiling. Avoid splitting code into
external chunks merely to improve the single-file number; that would violate the chosen
artifact goal. Optional features should compile out of the first multiplayer build.

## Security requirements

- All server, pack, resource, chat, dialog, link and profile data is untrusted.
- Keep Horizon's protocol/NBT/frame limits and add browser memory/allocation budgets.
- Validate archive paths before normalization; reject absolute paths, backslashes,
  duplicate canonical paths and decompression ratios over policy.
- Never evaluate pack data as JavaScript or inject translated/chat text with
  `innerHTML`.
- Restrict external links to explicit HTTP(S) confirmation.
- Proxy target policy is deny-by-default for local/private/special networks in public
  deployment. Local development requires a separate explicit flag.
- Bind proxy sessions and auth callbacks to unpredictable state; rate-limit all public
  endpoints.
- Disable telemetry until the user opts in. Browser diagnostics must not include
  tokens, cookies, private pack contents, chat, server addresses or world data by
  default.
- Treat the imported resource pack as sensitive user data. Provide clear deletion and
  storage-use controls.
- Sign releases and publish reproducible hashes. Never auto-update executable HTML
  without user-visible origin and signature checks.

## Initial implementation units

Keep each review unit near Horizon's preferred size and independently useful:

1. Add this plan and browser ownership labels only.
2. Add the codec-only `horizon-protocol` feature with unchanged native behavior.
3. Add compile-only `horizon-client-web` and a protocol fixture export.
4. Add browser compile CI and artifact-public-tree checks.
5. Render a clear WebGPU loading frame on a canvas.
6. Introduce `Clock` and preserve native game-loop tests.
7. Introduce semantic input mapping and browser key/pointer tests.
8. Introduce read-only `ResourceSource` for languages and small tables.
9. Define/test `.hwp` index and synthetic container.
10. Add local `horizon-prepare web-pack` generation.
11. Import/verify/store a private pack and load the title screen.
12. Split protocol codec from transport and add async browser transport state.
13. Implement proxy status ping.
14. Implement offline login/configuration.
15. Render the first remote chunk.

Do not begin singleplayer, mods, controllers or private all-in-one generation before the
code-only multiplayer architecture passes its gates.

## First playable definition of done

The first public browser build is ready only when:

- the public release is one reproducible code-only HTML with licenses, source commit,
  checksum and non-affiliation notice;
- artifact scans prove it contains no Minecraft/prepared/private data;
- a user can locally prepare and import verified 26.3 resources;
- the imported resources persist locally and can be deleted/exported deliberately;
- WebGPU renders native 26.3 terrain, entities, HUD and menus through shared Horizon
  code;
- the client pings and joins an authorized offline-mode 26.3 server through the
  hardened WebSocket proxy;
- login, configuration, dynamic registries, all three dimensions, movement, entities,
  inventory reconciliation, chat/commands, sounds, resource packs, death/respawn and
  reconnect work;
- no normal-play protocol packet is unsupported and no queue grows without a bound;
- existing affected native parity harnesses and new browser tests pass;
- browser limitations and unavailable native-only features are visible and accurate.

Online-mode sign-in may be a later release only if it is clearly marked and the first
release cannot accidentally expose a token. It becomes required before claiming general
public-server compatibility.

## Full browser-port definition of done

A full browser port requires all player-facing Horizon functionality that has a safe
browser equivalent, including online secure multiplayer, resource/data packs,
singleplayer worker/server, world import/export and recovery, audio, supported controller
input, screenshots, settings and relevant extras. Every omitted native feature must have
one of three documented outcomes: browser-equivalent implementation, intentionally hidden
because the platform cannot provide it, or explicitly rejected for security/legal reasons.

The claim does not include native TCP, OS keychain guarantees, unrestricted filesystem,
process launching, service installation, native dynamic linking, Vulkan/Metal/D3D/HDR
metadata, Tailscale integration or other capabilities browsers do not expose.

## Sources and review checkpoints

Repository sources:

- `AGENTS.md`, `CONTRIBUTING.md`, `README.md`
- `docs/architecture.md`, `docs/parity-workflow.md`, `docs/how-horizon-is-built.md`
- `docs/launcher-preparation.md`, `docs/microsoft-account.md`
- `docs/resource-packs.md`, `docs/security.md`, `docs/graphics.md`
- `research-lock.json`, `tools/check_public_tree.py`
- `crates/horizon-protocol/`, `crates/horizon-client/src/net.rs`
- `crates/horizon-client/src/game/remote.rs`
- `crates/horizon-client-render/`, `crates/horizon-client-input/`
- `crates/horizon-prepare/`, `tools/package_native_client.py`

External rules that must be re-read at every public release because they can change:

- [Minecraft EULA](https://www.minecraft.net/en-us/eula)
- [Minecraft Usage Guidelines](https://www.minecraft.net/en-us/usage-guidelines)

External text was summarized rather than copied. Before publishing, obtain project-specific
legal review; Mojang states that it does not decide compliance questions for individual
projects through the Usage Guidelines page.
