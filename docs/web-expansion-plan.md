# Web Horizon expansion plan: web launcher, touch, WebGL, launch-time profile, mods

Status: plan only. No code has changed. Another agent is working in this checkout right now, so
each workflow started from this plan should run in its own git worktree and rebase before merging
(see "Coordination" at the end).

## Decisions (from the user, 2026-11-01)

| # | Decision |
|---|---|
| D1 | The new **web launcher replaces the default page** (`web/index.html`). It is what opens first, and its Play button boots Web Horizon. |
| D2 | **No in-game username/profile change.** Edit Profile is removed from the game; name, skin, arms and cape are edited only in the launcher and applied when the game launches. |
| D3 | **WebGL 2 fallback** for browsers without WebGPU. On WebGL, **shader packs are disabled**: only Horizon's built-in vanilla rendering runs. |
| D4 | **Touch support is written fresh with web APIs** (Pointer Events on the canvas, HTML overlay). Horizon-android's Rust/Android code is not ported. |
| D5 | **Touch-control textures are bundled into the build** (personal use). |
| D6 | **The launcher is the normal Horizon launcher made mobile-friendly**: the desktop launcher's pages and theme, with a responsive layout. HorizonZ is dropped as a reference. |
| D7 | Desktop and mobile browsers get the same launcher; touch controls appear only when the device has touch. |
| D8 | **Quitting the game returns to the launcher** in the same page, with no reload. |
| D9 | **The Packs page covers `.hmod` content, resource packs, data packs and shader packs** (shader packs WebGPU only, D3) from the first version. |
| D10 | **`.hmod` code mods run in the browser** (Workstream E), with the same sandbox as desktop (fuel and memory limits). |

---

## 0. Where the web build stands today (checked in this repo)

| Fact | Where |
|---|---|
| Web shell: `index.html`, `core.js`, `bootstrap.js`, `uploads.js`, `relays.js`, `audio.js`, `style.css`, single-file builder `build-single.py`, browser tests in `web/tests/` | `web/` |
| Rust entry point for the page; options take `resources`, `player_name`, `window_size` | `crates/horizon-client-web/`, `crates/horizon-client/src/game/browser.rs` (`Options::browser`) |
| WebGPU only: wasm target enables wgpu `webgpu` and nothing else | `crates/horizon-client/Cargo.toml` (~line 75), `crates/horizon-client-render/Cargo.toml` (~line 59) |
| In-game name/skin changer = **Edit Profile** (`Mode::Profile`): browser first screen when no profile exists, plus a title-screen button | `crates/horizon-client/src/title/profile_screen.rs`, `title.rs` (`Mode::Profile`; `(Mode::Main, Some(8)) => edit_profile(false)`), `web/uploads.js` (`window.horizonPickPicture`) |
| Saved profile read/apply | `profile::load` / `profile::apply` (called from `profile_screen.rs` ~line 282) |
| Desktop launcher pages (GPUI) and theme | `launcher/src/*_page.rs`, `launcher/src/theme.rs`, `crates/horizon-theme/tokens.css`, `docs/design-system.md` |
| Renderer already has fallbacks for no-compute/no-storage GPUs (native OpenGL 3.3) | `crates/horizon-client-render/src/gfx.rs`, `gfx/{cull,flat,animate,timing}.rs` |
| Earlier browser plans (WebGL deferred, mobile not MVP: both superseded by this plan) | `docs/browser-port-plan.md`, `docs/browser-implementation-plan.md` |
| Network: WebSocket→TCP relay | `.local/share/horizon-web-proxy/README.md`, `web/relays.js` |

---

## Workstream A: WebGL 2 fallback (D3)

### Sources

- wgpu runs on WebGL2 and WebGPU on wasm ([wgpu README][wgpu]).
- wgpu's `Cargo.toml` defines `webgpu` (WebGPU backend on WebAssembly) and `webgl` (GLES backend
  on WebAssembly only, pulls in `wgpu-hal`) ([wgpu/Cargo.toml][wgpu-cargo]).
- Automatic fallback with both features and `Backends::all()` is reported to fail in some browsers
  ([gfx-rs/wgpu#6166][wgpu-6166]); context creation can fail for reasons outside the app
  ([gfx-rs/wgpu#3017][wgpu-3017]).

### Steps

1. **Cargo:** add `webgl` to the wasm wgpu features in `crates/horizon-client/Cargo.toml` and
   `crates/horizon-client-render/Cargo.toml`. The workspace patches `wgpu-hal` to
   `third_party/wgpu-hal` (`Cargo.toml` `[patch.crates-io]`); that copy must now build for
   `wasm32-unknown-unknown` (it has `src/gles/web.rs`, so it should; not yet built).
2. **Explicit backend choice** in the async browser renderer startup (`build_renderer_async`,
   per `docs/browser-implementation-plan.md`):
   - if `navigator.gpu` exists, try `Backends::BROWSER_WEBGPU` (adapter + device);
   - on any failure, replace the canvas with a fresh one (a canvas with a context can't change
     type) and retry with `Backends::GL`, requesting the adapter's limits or
     `Limits::downlevel_webgl2_defaults()`;
   - `?renderer=webgl` / `?renderer=webgpu` forces a backend for testing;
   - report the backend to the page (`Renderer::adapter_info()` exists) so the launcher can show
     "WebGL (compatibility)" in settings.
3. **Rely on existing downlevel gates** (checked in code):

   | Feature | Gate | On WebGL |
   |---|---|---|
   | Indirect section draws | `gfx.rs` ~2582 (`INDIRECT_FIRST_INSTANCE` + `DownlevelFlags::INDIRECT_EXECUTION`) | one draw per section |
   | GPU occlusion cull | `gfx/cull.rs` ~204 (`VERTEX_STORAGE \| FRAGMENT_WRITABLE_STORAGE`) | off |
   | Flattened terrain (`flatten.wgsl`, storage path of `terrain.wgsl`) | `gfx/flat.rs` `supported()` | non-flat path |
   | GPU sprite animation (`animate.wgsl`) | `gfx/animate.rs` ~259 (`COMPUTE_SHADERS`) | fallback path |
   | Mip handling | `gfx.rs` ~1546 (`backend == Backend::Gl`) | GL path |
   | GPU frame timer (`gfx/timing.rs`, uses a compute pipeline) | **needs checking** | must be skipped |

4. **Disable shader packs on WebGL.** Horizon's packs come from crates `horizon-shader-api`
   (`.hshader`, WGSL) and `horizon-shaders` (`shaders/` folder format). When the backend is GL in
   the browser: don't load or offer any pack, hide/disable the shader-pack option with a short
   reason ("Shader packs need WebGPU"), and ignore a saved pack choice without deleting it (it
   comes back on a WebGPU browser). Any other Horizon-only post effects that need compute or
   storage buffers are off as well; vanilla rendering stays.
5. **Fix WGSL that Naga can't translate to GLSL ES 3.0** for the shaders that still run (terrain
   non-flat path, entity, HUD/UI, sky, clouds, particles, weather). Not verified which, if any,
   fail.

### Verification

- `cargo check --target wasm32-unknown-unknown` for both crates; native `pr_ready.py --quick`
  still passes (native backends unchanged).
- Headless Chrome via `web/tests/boot-screenshot.mjs` with `?renderer=webgl`: no panic, no GL /
  validation errors, title screen and a world render; same run with WebGPU unchanged.
- Firefox with WebGPU disabled, and Safari, load the WebGL path.

---

## Workstream B: web launcher replaces the default page (D1, D6, D7)

### Why HTML, not the GPUI launcher compiled to wasm

GPUI has no browser target ([zed discussion #8203][gpui-wasm]); "Zed in the browser" projects
render remotely from a Rust backend ([zed discussion #60629][zed-browser]), which doesn't fit a
static page. Most of `launcher/src/backend.rs` (installs, updates, processes) has no browser
meaning. So: rebuild the launcher in HTML/CSS/JS in `web/`, styled from
`crates/horizon-theme/tokens.css` so it looks like the desktop launcher.

### Boot flow

1. `index.html` opens the launcher (no canvas, no wasm started yet; it can start downloading the
   wasm/resources in the background).
2. Player picks a profile, a server and a relay, then **Play**.
3. The launcher hides itself, mounts the game canvas, and starts Web Horizon with the profile and
   server passed in (`Options::browser` already takes `player_name`; extend it with skin/arms/cape
   and the server, or have the game read them from the same storage `profile::load` uses).
4. **Quit returns to the launcher, no reload (D8).** The title screen's Quit (and closing the
   game from the pause menu) calls back into the page, e.g. a `window.horizonQuit()` hook the
   launcher registers. The game then:
   - disconnects cleanly and saves options, the profile and anything else it persists;
   - stops its `requestAnimationFrame` loop and event listeners;
   - drops the renderer (device, surface, buffers, textures) and the canvas is removed, so a
     second Play gets a fresh canvas, which matters for the WebGL fallback in Workstream A;
   - keeps the loaded wasm module and decoded resources in memory if the game can be restarted
     from them (the second Play is faster). If global state in the wasm makes a clean restart
     unsafe, re-instantiate the module instead. That's still no page reload.
   - A disconnect or kick goes to the game's own disconnected screen first (vanilla behaviour);
     its "Back" leads to the title screen, whose Quit leads to the launcher.
   - Verify: Play → Quit → Play three times in one page; no WebGPU/WebGL errors, memory doesn't
     keep growing (Chrome performance memory / `performance.measureUserAgentSpecificMemory`
     where available), and the second game shows the profile changed in between.
5. `build-single.py` must still produce one self-contained HTML containing the launcher.

### Pages (desktop launcher → web)

| Desktop (`launcher/src/`) | Web |
|---|---|
| `launch_page.rs` (Play) | **Play**: profile summary, server + relay picker, Play button |
| `skin_page.rs` (Settings > Account) | **Profile** (Workstream C) |
| `multiplayer_page.rs`, `servers_page.rs` | **Servers**: saved servers, add/edit/remove; relay list from `web/relays.js` |
| `packs_page.rs`, `mods_page.rs`, `datapacks_page.rs` | **Packs** (D9): tabs for Mods (`.hmod`), Resource packs, Data packs, Shader packs; details below |
| `language_page.rs`, `themes_page.rs`, graphics options | **Settings**: language, theme, renderer (Auto / WebGPU / WebGL), touch controls (Auto / On / Off), touch layout size |
| `screenshots_page.rs`, `worlds_page.rs` | later |
| installs, updates, `instances_page.rs`, `console_page.rs`, `agents_page.rs`, `export_page.rs`, `shortcut_page.rs` | dropped (no browser meaning) |

### Packs page (D9)

One page with four tabs, same actions on each: import from a file (file picker, and drag and
drop on desktop), enable/disable, reorder where order matters, delete, show name/version/icon.
Everything is stored in browser storage (IndexedDB, or OPFS for large files) and handed to the
game on Play. Same file formats as desktop, so packs move between the two unchanged.

| Tab | Formats | Notes |
|---|---|---|
| Mods | `.hmod` | Crate `horizon-mods` reads the manifest, content and packaging with no runtime. **Content** (blocks, items, data, assets) loads in the first version through the game's existing mod content path (`mod_content.rs`, `mod_list.rs`). **Code** (`mod.wasm`): see the warning below. |
| Resource packs | `.zip`, folder import where the browser allows it | Ordered list, like vanilla's pack screen; the game's `packs.rs` already reads them |
| Data packs | `.zip` | Apply to worlds the web game creates or opens; for server play they come from the server |
| Shader packs | `.hshader` (`horizon-shader-api`), `shaders/` zip (`horizon-shaders`) | Shown and selectable on WebGPU; greyed out on WebGL with "Shader packs need WebGPU" (D3) |

Not verified: whether `mod_content.rs` and pack loading already compile and run on wasm, and
whether the web game reads packs from a mounted folder or needs an in-memory source. First step
of the workflow: check `cargo check --target wasm32-unknown-unknown` with mod content on.

**Mod code (`mod.wasm`) runs too: Workstream E.** Until E lands, a `.hmod` with code loads its
content and the Mods tab shows "Mod code needs the browser mod runtime" rather than failing
silently. Once E lands, the same tab turns code mods on and off like desktop.

### Mobile-friendly layout (desktop theme, responsive)

- Wide (≥ ~900 px): the desktop launcher's sidebar + content.
- Narrow (< ~600 px): sidebar becomes a bottom tab bar (Play, Profile, Servers, Packs, Settings);
  single column; Play is a full-width primary button. In between: collapsed icon sidebar.
- Touch targets ≥ 44×44 CSS px (WCAG 2.2 SC 2.5.8 sets 24×24 as the AA minimum
  [W3C][wcag-258]; 44 pt is Apple's guidance [HIG][apple-hig]).
- `viewport-fit=cover` + `env(safe-area-inset-*)` for notches ([MDN env()][mdn-env]); `dvh`
  rather than `vh` so mobile toolbars don't crop ([MDN length units][mdn-units]).
- Portrait shows the launcher fine; the game asks to rotate to landscape on phones.
- Accessibility: labels on every control, keyboard focus order, visible focus. Full WCAG
  validation needs manual testing with assistive technologies and an expert review.

### Verification

- Playwright/headless Chrome screenshots at 390×844, 768×1024, 1280×800: no horizontal scroll,
  tab bar visible on narrow, all pages reachable; Play boots the game and the title screen
  renders (`web/tests/` pattern).
- The single-file build boots the same way.

---

## Workstream C: profile in the launcher, Edit Profile removed (D2)

### Launcher Profile page

- Name: validate as vanilla offline names; check the rule in
  `.local/minecraft/26.3/sources/` before coding (commonly 3–16 chars of `A–Z a–z 0–9 _`).
- Skin: default skins or a PNG (64×64 or legacy 64×32), arms Wide/Slim, optional cape PNG, 2D
  front/back preview (a 3D preview is optional later). Port the PNG checks from
  `launcher/src/skin_page.rs` / `horizon_launcher::skins`.
- Stored in browser storage; applied on every Play (D1 step 3) via the existing
  `profile::apply`.

### Removed from the game

- `Mode::Profile`, `title/profile_screen.rs` UI, the title-screen Edit Profile button (button 8 in
  `title.rs`), the first-run redirect (`None => self.edit_profile(true)`), and
  `window.horizonPickPicture` in `web/uploads.js`.
- Kept: `profile::load` / `profile::apply` and skin upload into the renderer.
- If the game starts with no profile (e.g. opened without the launcher), it uses a default name
  and skin rather than opening a profile screen.
- Remove or update any tests that drive Edit Profile; add one that the title screen has no
  profile button and that a launcher-provided profile appears in game (name in tab list, skin).

---

## Workstream D: touch controls with web APIs (D4, D5)

### Detection

Follow `docs/browser-port-plan.md`: decide by capability, not user-agent.

- `matchMedia("(pointer: coarse)")` or `navigator.maxTouchPoints > 0` → touch controls on
  (setting Auto); `(any-pointer: fine)` means a mouse is also there, so the setting can turn them
  off. `navigator.userAgentData.mobile` is a hint only, not in every browser
  ([MDN][mdn-uad]).
- Pass `touch: bool` into the game at boot; changing the setting updates it live.

### Design

- **HTML overlay above the canvas** (DOM elements, CSS from the theme), not drawn by Rust. It
  turns gestures into the game's existing semantic input (the input adapter from the browser
  plan): movement keys, jump, sneak, sprint, attack/use, hotbar, inventory, chat, pause.
- Gestures: left-side virtual joystick (move; push to the edge = sprint); right-side drag = look
  (no pointer lock on mobile); tap = use/place, hold = mine/attack; buttons for jump, sneak,
  inventory, chat, pause; tap a hotbar slot to select, swipe the hotbar to scroll.
- In menus/inventories: taps become mouse clicks at the touch point, so container screens work
  unchanged; the overlay hides gameplay buttons while a screen is open.
- Text input (chat, signs, books): focus a hidden `<input>` to raise the on-screen keyboard.
- Use Pointer Events with `touch-action: none` on the canvas/overlay; prevent pinch-zoom and
  pull-to-refresh during play; request fullscreen and landscape lock where supported
  (`screen.orientation.lock` is not available everywhere).
- horizon-android ([repo][ha]) is a reference for **which** controls a phone needs (it has
  editable touch controls and a HUD editor), not for code. A layout editor is optional, later.

### Textures (D5)

Bundled into the build, as decided. Horizon-android downloads its touch textures from Mojang's
official sample repository ([CONTRIBUTING_ANDROID.md][ha-contrib]); fetch them once into
`.local/` and have `build-single.py` embed them.

Note: AGENTS.md says never commit Mojang's files, and `tools/check_public_tree.py` (pre-commit
hook) rejects them. Bundling into the **build output** (which is already private and not
committed, per `docs/browser-implementation-plan.md`) does what you want without fighting the
hook. Committing the PNGs to git would be blocked. Plain CSS/SVG buttons are a fallback if the
textures are missing.

### Verification

- Chrome DevTools device emulation (touch) via Playwright: joystick moves the player, drag turns
  the camera, hold mines a block, tap places, inventory opens and a slot click works, chat
  opens the keyboard input.
- Desktop with mouse: overlay hidden on Auto, nothing changes for keyboard/mouse play.
- At least one real phone check (Android Chrome, iOS Safari); emulation isn't proof.

---

## Workstream E: `.hmod` code mods in the browser (D10)

### Today (checked in this repo)

- `crates/horizon-mods/src/runtime.rs` (~1,970 lines) loads and calls mods with wasmtime's
  component model: `bindgen!` for 4 worlds (`horizon-mod`, `horizon-server-mod`,
  `horizon-ui-mod`, `ui-host`) over 16 interfaces in `crates/horizon-mod-sdk/wit/horizon.wit`
  (~840 lines).
- Sandbox: `Config::consume_fuel(true)` with per-call fuel (`store.set_fuel`), `StoreLimits`
  memory cap, and a byte budget on `storage::set` per hook call.
- `crates/horizon-mods/Cargo.toml`: `wasmtime 48.0.7` with `runtime`, `cranelift`,
  `component-model`, `std`; feature `runtime` = wasmtime + wasmparser. The game turns it on
  with its `mods` feature (`crates/horizon-client`; G: `game/mods.rs`; L: `mod_content.rs`,
  `mod_list.rs`).
- Test guests: `coords-hud`, `predator-missile`, `horizon-mods-test-guest`,
  `horizon-mods-test-ui-guest` (AGENTS.md).

### Approach: keep wasmtime, switch to its Pulley interpreter

Cranelift can't run native machine code inside a web page, but wasmtime has **Pulley**, a
portable interpreter: Cranelift compiles the mod to Pulley bytecode and wasmtime interprets it.
Wasmtime documents Pulley as the backend for platforms Cranelift has no native target for, and
turns it on with the `pulley` crate feature plus `Config::target` ([Wasmtime: Portable
Interpretation][pulley], [Platform support][platform]). Wasmtime + Pulley with the component
model already runs on bare-metal microcontrollers without an OS ([embedded-wasm][embedded]).

Why this route:

- `runtime.rs`, the `bindgen!` bindings and every host function stay the same code on desktop and
  web.
- Fuel and `StoreLimits` keep working, so a stuck or greedy mod is stopped exactly as on desktop.
- Rejected: transpiling mods to JS with `jco` and running them in the browser's own WebAssembly
  engine ([jco][jco]). It loses fuel (the browser can't interrupt a busy loop on the main thread),
  and the host side of all 16 interfaces would be rewritten in JS.

### Steps

1. **Spike (go/no-go, do first):** `cargo check --target wasm32-unknown-unknown -p horizon-mods
   --features runtime` with wasmtime features for the browser: `pulley`, `cranelift`,
   `component-model`, and native-only parts off (signal-based traps, mmap-backed memory,
   threads/parallel compilation, cache). Then run one call of a test guest in headless Chrome.
   If wasmtime can't target a wasm host even with its custom-platform hooks, stop and bring
   the result back: the fallback is the `jco` route, which is a heavy project of its own.
2. **Target-specific Cargo:** native keeps today's features; wasm gets the Pulley set, with
   `Config::target("pulley32")` set only on wasm32.
3. **Platform shims in `runtime.rs`:** `std::time::{Instant, SystemTime}` panic in the browser;
   switch to `web-time` as `horizon-client-render` did. Replace file-path loading with bytes from
   browser storage (the Packs page, Workstream B). Mod `storage` interface data goes in
   IndexedDB.
4. **Game side:** make the `mods` feature and `game/mods.rs` build for the browser, and enable it
   in the web build.
5. **Compile cost:** compile each mod to Pulley bytecode once and cache it (wasmtime's
   `Component::serialize` / `deserialize`) in browser storage, keyed by mod hash and wasmtime
   version, so later launches don't recompile.
6. **Launcher:** the Mods tab shows the mod's capabilities from its manifest (as desktop) and
   turns code on and off.

### Risks (not verified)

- Wasmtime may not build with a wasm32 host even with Pulley; the bare-metal examples are not a
  browser. Step 1 decides this.
- Speed: Pulley is an interpreter, slower than native mod code. Fine for event hooks under fuel
  budgets; a mod doing heavy work every frame may lower FPS. Measure with `coords-hud`.
- Download size: wasmtime + Cranelift add to the wasm file. Measure the size before and after.

### Verification

- Native: `cargo test -p horizon-mods` unchanged.
- Web: in headless Chrome, `coords-hud` draws its HUD and `horizon-mods-test-ui-guest` gets its
  UI events; a guest with an endless loop is stopped by fuel and the game keeps running; memory
  over the cap is refused.
- Second launch uses the cached bytecode (no compile in the profiler).

### Result (steps 2-5 done)
Code mods run in the web build (`mods` feature, enabled only by `horizon-client-web`); steps 3-5
above are in `web/mods.js`, `crates/horizon-client-web/src/mods.rs` and `persist.rs`, and
`web/tests/mods-e2e.mjs` checks them in headless Chromium (coords-hud HUD, ui click reaching the
guest, fuel stop of an endless loop in ~0.2 s with frames still advancing, 1 GiB allocation
refused, storage surviving a reload and refused over quota, bytecode cache incl. a damaged
entry). Step 6 (the launcher's Mods tab) belongs to the launcher workstream. Measured (release
build, wasm-bindgen output, macOS arm64, headless Chrome):

| | before (no `mods`) | after | change |
|---|---|---|---|
| `.wasm` raw | 32,621,650 B | 42,492,930 B | +9.9 MB (+30%) |
| gzip -9 | 10,688,102 B | 13,092,869 B | +2.4 MB |
| brotli -q 11 | 6,803,929 B | 8,223,408 B | +1.4 MB |

- coords-hud tick under Pulley (1000 ticks, singleplayer world): mean 0.15 ms, p50 0.1 ms, p95
  0.3 ms, max 0.7 ms, against the 50 ms tick budget (timer resolution 0.1 ms).
- Loading three mods (coords-hud, test guest, test ui guest): about 620 ms cold (compile), 20 ms
  from the bytecode cache, 160 ms with one of three entries damaged.
- Not measured: low-end devices and Safari/Firefox (headless Chrome only).

## Order and dependencies

1. **A: WebGL** — independent; touches Rust renderer and Cargo only.
2. **B: launcher shell + responsive layout** — touches `web/` (HTML/CSS/JS) and `game/browser.rs`
   boot options.
3. **C: profile move** — needs B's Profile page and boot flow.
4. **D: touch** — needs B's boot flow (to pass `touch`) and settings page; otherwise `web/` plus
   the input adapter.
5. **E: mod code** — its step-1 spike touches only `crates/horizon-mods` and can start any
   time; steps 3–6 need B's Packs page and browser storage.

A, B and the E spike can run in parallel (different files). C, D and the rest of E after B.

## Coordination

- Another agent is active now. Each workflow: own worktree (`git worktree add .worktrees/<name>
  -b <branch> <current branch>`), check `git status`/`git log` of the base first, rebase before
  merging, fast-forward only.
- `web/` and `game/browser.rs` are the likely conflict points; check what the other agent is
  editing before starting B, C or D.
- AGENTS.md process if this goes upstream: check open PRs, `/claim` an issue, PRs under ~500
  lines, run `python3 tools/pr_ready.py`.

## Later

- If Workstream E's spike fails: mod code through `jco` instead. Heavy.
- Worlds and screenshots pages; touch layout editor.

## Open questions

None right now. All earlier questions are answered in the decisions table (D1–D10).

---

## Sources

Fetched 2026-11-01:

- Vasysik/horizon-android README (branch `android`) — https://github.com/Vasysik/horizon-android
- horizon-android CONTRIBUTING_ANDROID.md — https://raw.githubusercontent.com/Vasysik/horizon-android/android/CONTRIBUTING_ANDROID.md
- gfx-rs/wgpu README — https://github.com/gfx-rs/wgpu
- wgpu/Cargo.toml feature list — https://github.com/gfx-rs/wgpu/blob/trunk/wgpu/Cargo.toml
- gfx-rs/wgpu#6166, WebGL fallback fails in some browsers — https://github.com/gfx-rs/wgpu/issues/6166
- gfx-rs/wgpu#3017, backends shouldn't panic without a canvas context — https://github.com/gfx-rs/wgpu/issues/3017
- zed discussion #8203, GPUI WASM — https://github.com/zed-industries/zed/discussions/8203
- zed discussion #60629, Run Zed in the browser — https://github.com/zed-industries/zed/discussions/60629

- Wasmtime docs, Portable Interpretation (Pulley) — https://docs.wasmtime.dev/examples-pulley.html
- Wasmtime docs, Platform Support — https://docs.wasmtime.dev/stability-platform-support.html
- mytechnotalent/embedded-wasm (wasmtime + Pulley + component model on bare metal) — https://github.com/mytechnotalent/embedded-wasm
- Bytecode Alliance jco README — https://github.com/bytecodealliance/jco

Standard references, cited from knowledge (not fetched this session):

- MDN NavigatorUAData.mobile — https://developer.mozilla.org/en-US/docs/Web/API/NavigatorUAData/mobile
- MDN env() — https://developer.mozilla.org/en-US/docs/Web/CSS/env
- MDN CSS length units (dvh) — https://developer.mozilla.org/en-US/docs/Web/CSS/length
- W3C WCAG 2.2 SC 2.5.8 Target Size (Minimum) — https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html
- Apple HIG, Layout — https://developer.apple.com/design/human-interface-guidelines/layout

Local: `docs/browser-port-plan.md`, `docs/browser-implementation-plan.md`, both crates'
`Cargo.toml`, root `Cargo.toml`, `crates/horizon-client-render/src/gfx.rs` and
`gfx/{cull,flat,animate,timing}.rs`, `crates/horizon-client/src/title/profile_screen.rs`,
`title.rs`, `game/browser.rs`, `launcher/src/main.rs`, `launcher/src/skin_page.rs`, `web/`,
`.local/share/horizon-web-proxy/README.md`.

Content was rephrased for compliance with licensing restrictions.

[ha]: https://github.com/Vasysik/horizon-android
[ha-contrib]: https://raw.githubusercontent.com/Vasysik/horizon-android/android/CONTRIBUTING_ANDROID.md
[wgpu]: https://github.com/gfx-rs/wgpu
[wgpu-cargo]: https://github.com/gfx-rs/wgpu/blob/trunk/wgpu/Cargo.toml
[wgpu-6166]: https://github.com/gfx-rs/wgpu/issues/6166
[wgpu-3017]: https://github.com/gfx-rs/wgpu/issues/3017
[gpui-wasm]: https://github.com/zed-industries/zed/discussions/8203
[zed-browser]: https://github.com/zed-industries/zed/discussions/60629
[mdn-uad]: https://developer.mozilla.org/en-US/docs/Web/API/NavigatorUAData/mobile
[mdn-env]: https://developer.mozilla.org/en-US/docs/Web/CSS/env
[mdn-units]: https://developer.mozilla.org/en-US/docs/Web/CSS/length
[wcag-258]: https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html
[apple-hig]: https://developer.apple.com/design/human-interface-guidelines/layout
[jco]: https://github.com/bytecodealliance/jco
[pulley]: https://docs.wasmtime.dev/examples-pulley.html
[platform]: https://docs.wasmtime.dev/stability-platform-support.html
[embedded]: https://github.com/mytechnotalent/embedded-wasm
