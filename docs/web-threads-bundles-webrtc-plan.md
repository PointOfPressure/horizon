# Web build: worker threads, render bundles and play with friends

This plan covers three pieces of work for the browser build (`crates/horizon-client-web`,
`web/`). Each phase is its own set of PRs, under the usual ~500-line guideline, and each can
start on its own: phase 2 does not need phase 1, and phase 3 does not need either.

| Phase | What players get | Size |
|---|---|---|
| 1. Worker threads, allocator, unwinding panics | Smooth frames while terrain loads; world ticks never hold a frame up | Large (weeks) |
| 2. Background pipeline compile, render bundles | No hitch when a new shader is first used; fewer GPU calls per frame in every browser | Medium |
| 3. Play with friends over WebRTC | Share a browser world with friends in their browsers | Medium to large |

## Where the web build is today

- **One thread.** The page runs a single WebAssembly instance on its main thread. The job
  pool runs inline: `ChunkStreamer::update` (`crates/horizon-client-render/src/streaming.rs`)
  calls `horizon_threads::jobs::pool().run_inline(Duration::ZERO)`, one job per frame,
  because a single chunk's generation can take ~200 ms. `ChunkStreamer::wait` only drains
  results on wasm.
- **Single player runs in the page's frames.** `game/integrated.rs` keeps the browser's server
  in `Integrated::inline` and ticks it between frames instead of on a server thread.
- **No network guests.** The web LAN server's only client is single player's own window over
  a memory pipe: `wait_alive` in `lan/conn.rs` skips the keep-alive thread on wasm, and nothing
  accepts a remote connection.
- **Storage.** Worlds are kept in IndexedDB; options, the server list and mod data in
  `localStorage` (`crates/horizon-client-web/src/persist.rs`).
- **GPU.** A lost device sets `device_lost` (`horizon-client-render/src/gfx.rs`). Browsers have
  no multi-draw, so terrain multi-draws fall back to one `drawIndexedIndirect` per section.
- **Packaging.** `web/build-single.py` builds one HTML file with the module gzip-compressed and
  base64-encoded inline; the public site is a static host (GitHub Pages).
- **Networking.** `horizon-web-proxy` bridges a page's WebSocket to a server's TCP
  (`/connect?host=H&port=P`).

## Phase 1: worker threads, the allocator and unwinding panics

Goal: chunk generation, lighting and meshing run on Web Workers that share the page's memory,
and single player's server runs on its own worker, as the native game runs them on threads.

### 1.1 Threaded build

- Build `wasm32-unknown-unknown` with `+atomics,+bulk-memory,+mutable-globals` and
  `-Zbuild-std=std,panic_abort` (nightly, pinned in a `rust-toolchain` file used only by the
  web build). Shared memory needs a maximum memory size: start at 4 GiB.
- Keep a `--no-threads` build that is today's build, for hosts that cannot isolate the page.
- `web/build-single.py` gets `--threads` (later the default) and writes the same single file.
  The worker script is embedded too and started from a `Blob` URL; the compiled
  `WebAssembly.Module` and the shared `WebAssembly.Memory` are posted to each worker.

### 1.2 Cross-origin isolation

`SharedArrayBuffer` needs `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp`.

- `web/dev-server.py` sends both headers.
- Static hosts that cannot set headers (GitHub Pages) get them from a small service worker
  that adds them to the site's own responses; the page registers it when
  `crossOriginIsolated` is false and reloads once. Service workers need HTTPS.
- Check every cross-origin fetch the page makes (sound mirror, language mirror, skins,
  server icons, the proxy) still works under `require-corp`: each needs CORS or
  `Cross-Origin-Resource-Policy`. List the ones that break and fix or proxy them.
- When the page is not isolated, the launcher starts the `--no-threads` game and says why in
  its diagnostics panel.

### 1.3 Threads for `std::thread`

- `std::thread::spawn` on wasm starts a worker that runs the closure on the shared memory
  (thread-local storage and a stack per worker). Put this behind a small platform module
  (`horizon_threads` already owns thread naming and priorities) so game code keeps calling
  `std::thread::spawn` and `horizon_threads` as it does natively.
- **The page's thread must never block.** Browsers forbid `Atomics.wait` there, which
  `std::sync::Mutex` and `Condvar` use when contended. Audit what the page's thread locks
  that workers also lock (job pool queues, streaming results, the integrated server's
  `Flags`, the network channels) and make those spin briefly instead of waiting on the page's
  thread only. Workers keep real waits.
- Every `#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]` single-thread
  workaround gets a threaded path:
  - `streaming.rs`: drop `run_inline` in the threaded build; `wait` uses `recv_timeout`
    on workers. Needs a wasm clock that works off the page's thread (`web-time` or
    `performance.now()` through the worker's global).
  - `game/integrated.rs`: run the server on a worker as natively; the window joins it
    through the memory pipe as today. Remove `Integrated::inline` from the threaded build.
  - `lan/conn.rs`: `wait_alive` can use its keep-alive thread again.
  - Region file writes and sound decoding move to workers, as natively.
- Worker count: half the cores, at most 3, with the existing Worker Threads setting (and an
  env override) to change it. The page's thread keeps a frame budget for taking in finished
  work (start at 4 ms) and for mesh uploads (the existing Upload Budget setting).

### 1.4 Allocator

Rust's wasm allocator is one global lock. With several workers allocating chunk data, that
lock is the bottleneck, and the page's thread spins on it.

- A `#[global_allocator]` for the threaded web build: per-thread caches of freed small blocks
  (size classes up to 64 KiB), backed by a few independent heaps each behind its own lock
  (one for the page's thread, a shared set for workers, one for blocks of 1 MiB and more).
  Freed pages return to a common pool any heap can take from.
- Measure with the existing `HORIZON_SPIKES` frame log before and after; keep the allocator
  only if it beats the default under worker load.

### 1.5 Unwinding panics

Today a panic aborts, so a panic in a chunk job or a server tick kills the whole tab, and a
dead worker leaves the locks it held taken.

- Build std with `panic_unwind` and WebAssembly exception handling
  (`-Cpanic=unwind`, `+exception-handling`), so `catch_unwind` works where the game already
  catches panics natively (chunk jobs, server ticks).
- Every JavaScript callback wasm-bindgen and winit register must be unwind-safe. Check
  `winit`'s web callbacks and the game's own `Closure`s.
- Keep an abort build (`--abort`) for comparison; the one-thread build stays abort.

### Done when

- Terrain loads on workers while the frame stays under 16 ms on a mid-range laptop in
  Chrome, measured with `HORIZON_SPIKES=25` at render distance 12.
- Single player's tick time shows on F3 from its own thread, and a slow tick does not drop
  frames.
- A forced panic in a chunk job is logged and the game keeps running.
- GitHub Pages (HTTPS) loads the threaded build after one reload; plain HTTP or an
  unisolated page falls back to the one-thread build with a diagnostics note.
- Firefox and Safari 26+ load the threaded build or fall back cleanly.

## Phase 2: background pipeline compile and render bundles

Both are changes to wgpu's WebGPU backend. Vendor `wgpu` (as `third_party/wgpu-hal` already
is) and patch it there, with each change behind an env switch so it can be ruled out.

### 2.1 Pipelines compile in the background

Creating a render or compute pipeline synchronously stalls the frame while the browser
compiles the shader, which shows as a hitch the first time something new is drawn
(an entity, a weather effect, the menu blur, a post chain).

- Use `createRenderPipelineAsync` / `createComputePipelineAsync` for pipelines made while
  playing. The pipeline handle exists at once; until the browser finishes, draws with it are
  skipped (or use a fallback pipeline where skipping would look wrong).
- Pipelines needed for the first frame (terrain, sky, HUD) stay synchronous at startup.
- Callers to check: `gfx/entity_outline.rs`, `gfx/weather.rs`, `menu_blur.rs`,
  `post_chain.rs` and anything else that makes pipelines after the renderer starts.

### 2.2 Render bundles for terrain draws

Every WebGPU call is a call out of the module and a command the browser's GPU process
decodes. Without multi-draw, terrain issues one `drawIndexedIndirect` per section.

- In the WebGPU backend, record each fixed stretch (start with 16 entries) of a multi-draw's
  indirect buffer into a `GPURenderBundle` the first time it is drawn with a given pipeline
  and bindings, and replay the bundle on later frames. A bundle reads the indirect
  parameters when it executes, so it stays correct whatever the buffer holds that frame.
- Invalidate a cached bundle when its pipeline, bind groups, vertex/index buffers or the
  indirect buffer itself change.
- `HORIZON_WEB_BUNDLES=0` issues every draw, to compare or rule bundles out.

### Done when

- No frame over 50 ms the first time a new entity, weather or menu blur appears
  (`HORIZON_SPIKES`).
- Render-pass calls per frame in a newly loaded world drop by at least half, counted with
  the browser's WebGPU capture or a counter in the backend.
- Terrain looks identical with bundles on and off (compare screenshots).

## Phase 3: play with friends over WebRTC

Goal: a world played in one browser can be shared with friends in theirs. Browsers connect to
each other directly over a WebRTC data channel; a relay only introduces them.

### 3.1 Signalling relay in `horizon-web-proxy`

- **Rooms.** A host page opens a room (`/room?host`) over WebSocket and gets a short code in
  Play with Friends' format (`K7QM-3XPD`, reuse `horizon-friends`' code alphabet). A friend's
  page joins with `/room?join=CODE`. The relay forwards each guest's SDP offer to the host and
  the host's answer back, plus ICE candidates, keyed by a per-guest id. It never carries game
  bytes.
- **Fallback pipe.** When both networks block a direct connection, both pages connect a pipe
  through the relay (`/pipe?token=T`) and the game's bytes go through it. Bound pipes
  (`--max-pipes`, default 32, 0 turns them off) and say plainly in the docs that those bytes
  are the game's own protocol, unencrypted on the relay, as on a LAN.
- Limits: `--no-rooms`, `--max-rooms`, `--max-guests`, idle timeouts, a cap on message size,
  and the existing `--origin` check. Codes expire when the host leaves.
- Tests in the crate for room lifetime, unknown codes, guest limits and pipe pairing.

### 3.2 Browser side

- A data-channel transport beside the existing WebSocket one (`crates/horizon-client-web/src/ws.rs`,
  `net.rs`): ordered, reliable channel; reads by message; writes split into 64 KiB messages;
  hold writes while `bufferedAmount` is over a threshold; close the peer connection with the
  channel.
- STUN servers from `horizon-friends`' list, overridable (`HORIZON_STUN_SERVERS`, `none` for
  the local network only).
- **Join a Friend** in Multiplayer takes the code, uses the relay set in the launcher, and joins
  over the data channel (or the pipe).

### 3.3 The web LAN host accepts guests

This is the largest part: today the web server only serves its own window.

- The LAN host's handshake, login, configuration and the read/write loops in
  `lan/conn.rs` need a form that runs without blocking threads on the page. Natively they
  keep their threads. On the web, either:
  - with phase 1, each guest's connection runs on a worker as natively; or
  - without it, make those loops async and drive each guest's channel from the page's event
    loop.
- `game/lan.rs`: the web host listens on no port; *Start Sharing* in Play with Friends opens a
  room and shows its code; each incoming data channel becomes a guest connection.
- Keep-alives for remote guests (`wait_alive`) must run on the web too: a remote guest can
  time out, unlike the memory pipe.
- Chunk sending is batched per tick and waits on the guest's acknowledgement; a host with a
  high render distance fills a friend's view slowly. Document this.
- All new UI text goes through translation keys (`Text::tr`, `lang::get`) and the launcher's
  `tr` / `trf`.

### Done when

- Two Chrome profiles: the host shares a world, the guest joins with the code over a data
  channel, the host sees the guest, both can place and break blocks and see each other move.
- Same test with the pipe forced, and with Firefox as the guest.
- Leaving and rejoining works; a host closing the tab disconnects guests with a clear reason.
- Natively, `lan_bot` integration tests and the `lan` / `net` unit tests still pass, and
  `python3 tools/lan_e2e.py --check chest` still passes.

## Testing every phase

- `python3 tools/pr_ready.py --quick` for fmt, clippy and touched crates' tests.
- A web build with `web/build-single.py`, played on the dev server (`--lan` for HTTPS), in
  Chrome, Firefox and Safari 26+.
- `HORIZON_SPIKES=25` frame logs before and after, pasted into the PR.
- Native behaviour must not change: none of this runs outside the web build.
