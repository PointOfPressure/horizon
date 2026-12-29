# FastClient-style feature set: plan

A clean-room plan for a FastClient-style set of built-in modules on Horizon. Nothing of FastClient is decompiled, copied
or used (no jars, classes, textures, fonts or configs); every module is written for Horizon, or taken from MIT/CC0 sources
that are credited. Written before any code, from reading this repository.

## What Horizon already has (so nothing is rebuilt)

| Need | Where it is today |
|---|---|
| Modules and the mod menu | Native mods (`.hnmod`, horizon-mixins) with their own page in Options > Mods; `horizon-mods-lib` holds more than fifty of them. [native-mods.md](native-mods.md), [web-native-mods.md](web-native-mods.md) |
| Where the HUD renders | `native_hud` (a HEAD hook point): a mod gets the `HudBatch` and `Corners`; `corners.place(corner, w, h)` stacks boxes in a corner (the debug screen takes the top ones). Text with `native_text`, boxes with `native_fill`, widths with `native_text_width` |
| Per-module settings | `native_setting` / `native_set_setting`: one file per key under `horizon-mods/.horizon-mod-data/<id>/`. In the browser `crates/horizon-client-web/src/persist.rs` keeps those files in `localStorage` between visits (since commit 6a54dcdf0) |
| Keys | A mod names keys (`key.<id>.<name>` in `horizon-mods.txt`); Options > Controls > Key Binds lists them under Mods |
| Game and render path | Minecraft 26.3, Rust, wgpu (WebGPU, WebGL fallback in the browser); the browser build runs on one thread |
| Built-in extras | Full bright, own name tag, mouse tweaks, cosmetics (own, others, auras) are Horizon extras in `horizon-client-render/src/extras.rs` |
| Local skin and cape | The launcher's Profile page (name, skin, arms, cape) sends them to the game on every Play |

## The requested modules against that

| Module | Status | Where |
|---|---|---|
| FPS | exists | `fps-display`, `custom-hud` |
| Coordinates (+ biome, nether conversion) | built | `coords-plus` (position, biome, Nether and Overworld conversion); `custom-hud` and `info-hud` have plain coordinates |
| Direction / compass | exists | `custom-hud`, `info-hud` |
| Armor HUD (number/bar) | exists | `armor-hud` |
| Ping (Singleplayer offline) | exists | `ping-view` (check the offline text) |
| Keystrokes (WASD, space, LMB/RMB, CPS) | exists | `key-overlay`, `visual-keys`, `cps-counter` |
| Potion effects | exists | `effect-timer` (now with the time under each icon) |
| Clock, day, light, stopwatch | built | `aurora-hud` (game clock, day, light level, held count, time in this world) |
| Server address | to do | needs the connected address from the game |
| Speedometer | exists | `info-hud` |
| Memory usage | to do | the browser has no heap number the game can read without a JS call |
| Fullbright | exists | Horizon extra |
| Zoom (hold, scroll, smooth) | exists | `simple-zoom`, `zoomify` |
| Custom crosshair editor | built | `crosshair-editor` (shape, size, gap, thickness, colour or rainbow, outline, centre dot); `crosshair-indicator` only recolours |
| Toggle sprint / sneak with status | partly | `sprint-indicator` shows the status; the toggle is to do |
| Chat timestamps | exists | `chat-patches` |
| Auto-GG hotkey | built | `auto-gg` (one message, only when the player presses the key, with a pause between sends) |
| Cape and skin picker | exists in the launcher | Profile page; a picker of uploaded PNGs in game is to do |
| HUD editor (Right Shift: drag, snap, resize) | partly | Options > Mods > HUD boxes moves (Left, Right, Up, Down), hides and resets each corner box and keeps the layout; no drag, snap or resize yet, and a box is named by its corner and place, not by its mod |
| Skipped on purpose | | hit delay fix, reach, anything that gives a combat advantage |

## The HUD framework

The prompt asks for a `HudModule` base with an anchor and offset, scale, background, colour and chroma. Horizon's boxes are
placed by corner and stacked, with a fixed look. Two steps keep the existing mods working:

1. a shared placement and style settings file read by every HUD mod through one helper (offset, scale, background, colour,
   chroma), so each mod adds a few lines, not a framework; and
2. the HUD editor as a game screen that writes those settings.

Performance: every HUD mod draws into the one `HudBatch` the game submits once a frame; text widths are measured by the
game's own atlas. The 0.5 ms budget with every module on is measured, not assumed, before this ships.

## Where it stands

Built: coords-plus, aurora-hud, crosshair-editor, auto-gg, the effect timers' time under each icon, and the HUD boxes page. Not built: drag and snap in the HUD editor, the in-game picker for uploaded skins and capes, server address and memory usage (the hook points do not give a mod either), and a toggle for sprint and sneak.

## PRs, in order

1. Placement and style settings, the HUD editor, and the missing coordinate extras.
2. The remaining HUD modules (server address, memory if it can be read).
3. Crosshair editor, toggle sprint and sneak, Auto-GG.
4. The in-game skin and cape picker for uploaded PNGs.

Each lists what was added, what was skipped and why, and screenshots (title, mod menu, world, HUD editor).
