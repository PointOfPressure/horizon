# Sodium and Horizon's renderer

Sodium is a Fabric mod that replaces Minecraft's OpenGL chunk renderer. Horizon has no such renderer to replace: its
client draws with wgpu and is already built the way Sodium is, so there is nothing to port. This page says what was
checked and what is left to measure.

## What Horizon already does (from `crates/horizon-client-render/src/`)

| Technique Sodium is known for | In Horizon |
|---|---|
| Chunk meshing off the render thread | `streaming.rs`: a worker pool generates, lights and meshes (one thread in the browser) |
| Culling on the GPU, indirect draws | `gfx/gpu_culling.rs`, `gfx/cull.rs`, `gfx/cull.wgsl`, `gfx.rs` (multi-draw indirect) |
| Occlusion culling | `gfx/occlusion.rs` |
| One big allocation for chunk geometry | `gfx/arena.rs`, `gfx/resident.rs`, `gfx/upload.rs`, `gfx/page_runs.rs` |
| Far terrain at lower cost | `lod.rs`, `gfx/lod.rs` |
| Hidden-face removal while meshing | `mesher.rs` (vanilla's neighbour culling), `mesher/leaf_culling.rs` |

## What is not possible

Sodium's code cannot be used. It is Java against OpenGL and Fabric, and it is not under one of the licences this
repository accepts (CONTRIBUTING.md, "Only original code": MIT, BSD-2, BSD-3, Apache-2.0, ISC, zlib, 0BSD, MIT-0,
Unlicense, CC0). Its ideas are public and Horizon already uses them.

## What is left

Measure before changing anything: `web/tests/webgl-perf.mjs` reports frames per second and the mean frame time of the browser build, and the `horizon-bench` crate holds the benchmark report format. A
change goes in only when a measurement shows a gap, in the WebGL fallback first, since WebGPU carries the GPU-driven path.
