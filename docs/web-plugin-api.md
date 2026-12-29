# Web plugin API (design proposal)

Status: **proposal, nothing built yet.** Written to be argued with before any code.

## Why

Native mods (`.hnmod`, docs/native-mods.md) change the game's Rust source and compile a whole new game. That is a
fine fit for the desktop launcher, where the player's machine builds the game, and a poor one for the web: the page
cannot compile Rust, so a mod means a cloud build, a stored build per mod set, and an import. It is hard to run a
mod against a compiled client, and every mod change is a rebuild.

Paper plugins work the other way round: **one server build, plugins loaded at start-up, written against an API.**
This proposal does that for the web client. The game is compiled once, with a plugin bridge built in; plugins are
JavaScript modules the launcher loads at run time, with no build.

Non-goals: keeping `.hnmod` working on the web (see "What happens to hnmods"); a sandbox strong enough for
untrusted code on day one (see "Trust"); anything for the desktop client (it keeps trait mods and mixins).

## It is mostly there already

Horizon already has the hard part, which is the hook points and the dispatch:

| What exists | Where |
|---|---|
| **420 named hook points**, each with a `contract`, a `side` and (for 266) the NeoForge event it mirrors | `native-hooks.json` |
| A **`Hooks` trait and its dispatch, generated** from that catalogue and the hook functions' signatures (`horizon_mod_api_gen`) | `crates/horizon-client/src/mod_api.rs`, `build.rs` |
| **Ordered dispatch** over `Box<dyn Hooks>`, with a mod that panics isolated from the rest | `mod_api.rs` (`mods()`, `entered`, the `Broken` test) |
| 155 **helpers** (read and change blocks, entities, levels, items) a hook can use | `native-hooks.json` `helpers` |

The catalogue today: **242 `listen`** hooks (observe), **113 `cancel`** (veto), **39 `collect`** (add to a list: HUD
layers, commands, minimap entries) and **26 `replace`** (change one value: zoom, FOV, shape). By side: 238 server,
44 client, 9 both, 129 unsided. The biggest families are `player` (86), `block` (29), `entity` (20), `living` (19),
`screen` (15) and `item` (13).

So the new work is **one more `impl Hooks`**: a bridge that forwards each hook to JavaScript listeners. Because the
trait and its dispatch are generated from the catalogue, the bridge can be generated from it as well, and every one
of the 420 hooks, and every hook added later, reaches plugins with no hand-written glue per hook.

```
 plugin.js ── api.on("block_changed", fn) ──►  registry (JS)        ◄── launcher loads plugins at run time
                                                   │
 game code ── native_block_changed(..) ──► Hooks::block_changed ──► JsBridge (impl Hooks, compiled in)
                                                   │                       │ no listener for this hook? return at once
                                                   ▼                       ▼
                                            other trait mods       calls the JS listeners in priority order,
                                                                   copies the event's changes back
```

## Paper, for a reader who knows it

| Paper | Here |
|---|---|
| `plugin.yml` | `plugin.json`: id, version, `apiVersion`, `main`, `depends`, `softDepends`, `loadBefore`, `capabilities` |
| `JavaPlugin.onEnable / onDisable` | `export default { onLoad, onEnable, onDisable }` |
| `@EventHandler(priority, ignoreCancelled)` | `api.on(name, handler, { priority, ignoreCancelled })` |
| `Cancellable` events | `event.cancel()` / `event.cancelled` on `cancel` hooks |
| `getServer().getScheduler()` | `api.scheduler.runTask / runLater / runTimer` (game ticks) |
| `registerCommand`, `CommandExecutor` | `api.commands.register(...)` (feeds the game's real command tree, so tab completion works) |
| `getConfig()`, the plugin data folder | `api.config` (JSON with defaults, reloadable) and `api.storage` (per-plugin IndexedDB) |
| `Bukkit.getPlayer(...)`, `World`, `Entity`, `ItemStack` | `api.players`, `api.world`, wrappers over the existing hook helpers |
| plugin jars in `plugins/` | the launcher's Mods tab, a "Plugins" section |

## A plugin

```
my-plugin/
  plugin.json        { "id": "example:veinminer", "version": "1.0.0", "apiVersion": 1, "main": "main.js",
                       "capabilities": ["world.write"] }
  main.js            export default { onEnable(api) { ... } }
```

```js
// Illustrative: event names are the catalogue's; the fields of each event come from its hook's signature.
export default {
  onEnable(api) {
    api.on("destroy_block", (event) => {            // a `cancel` hook: the plugin may veto
      if (!api.players.holding(event.player, "minecraft:diamond_pickaxe")) return;
      for (const pos of api.world.connected(event.pos, event.block)) api.world.breakBlock(pos, event.player);
    }, { priority: "normal", ignoreCancelled: true });

    api.on("hud", (event) => event.add({ corner: "top-left", text: () => `Combo x${combo}` }));   // a `collect` hook
    api.on("compute_fov", (event) => { event.value *= 0.9; });                                     // a `replace` hook
    api.commands.register("combo", (ctx) => ctx.reply(`x${combo}`));
  },
};
```

## Events

- **Names and sides are the catalogue's**, so there is one list for the Rust hooks, the docs and the plugin API. A
  generated reference page (`docs/api/plugin-events.md`) is built from `native-hooks.json` the same way the Rust
  trait is.
- **Contracts become the obvious JavaScript.** `listen`: observe. `cancel`: `event.cancel()` and
  `event.cancelled`. `collect`: `event.add(...)`. `replace`: assign `event.value` (the catalogue's `out` field names
  what is assigned).
- **Priorities** `lowest, low, normal, high, highest, monitor` as in Paper; `monitor` sees the final result and
  must not change it. Within a priority, plugins run in load order.
- **Handlers are synchronous.** A hook sits inside the game's tick or frame and waits for the answer, so a handler
  cannot return a promise that the game would wait for. Slow work goes through the scheduler.
- **Hook names follow the game's catalogue.** Upstream renamed several (`player_chat` is `server_chat`, `frame`,
  `tick`, `hud` and `key` are `render_frame_pre`, `client_tick_pre`, `render_gui_post` and `input_key`, `destroy_block`
  and `use_item` are `break_block` and `right_click_item`). A listener on an old name is still called, with the event in
  the old shape; the whole table is `PLUGIN_OLD_HOOKS` in `web/plugins.js`. The old `state` and `stack` fields are gone.
  New plugins use the new names, which `plugin_hooks()` lists.
- **Server hooks run in the integrated server.** Single player runs a server thread (docs/server-levels.md), so
  `server_chat`, `destroy_block`, `mob_killed` and the rest of the 238 server hooks fire there, as they would for a
  Paper plugin. On a remote server they do not fire: this is a client, and the API says so on each event (`side`).
- **What an event carries.** Plain values (numbers, strings, positions, ids) cross as they are. Objects the game
  owns (a level, an entity, a stack) cross as small handles with methods over the existing helpers, never as raw
  pointers, and are valid only for the call. This is where most of the design work is: see Phase 2.

## The API object

`api` is handed to `onEnable` and is per plugin, so everything it creates is undone on disable.

`on`, `off` · `log` · `config`, `storage` · `scheduler` (`runTask`, `runLater`, `runTimer`, in game ticks, cancelled
with the plugin) · `commands` · `players`, `entities`, `world`, `items`, `blocks` (reads, and writes behind the
`world.write` capability) · `ui` (HUD layers, screens, tooltips: the `collect` hooks, plus a small draw API over the
existing HUD batch) · `net` (the decoded play packets the client already hands to `native_client_packet`, and
sending, behind `net`) · `registry` (custom items and blocks, once the game can take them at run time).

## Trust and safety

A Paper plugin has the server's rights, and the admin's trust is the whole security model. A web plugin runs in the
page with the page's rights (it can reach the DOM, the network, `localStorage`), so:

1. **Day one: trust, stated plainly.** Installing a plugin shows what it asks for (`capabilities`), who published it
   and its hash, as the registry already does for mods. Capabilities gate the *API* (the plugin cannot call
   `world.write` without the grant); they do not stop a hostile script from using the page's own APIs.
2. **Isolation as a later step**, if untrusted plugins matter: run plugins in a hardened realm (SES compartments) so
   they only have `api`. This keeps the API unchanged. A Worker is the wrong tool here because handlers must answer
   synchronously.
3. **A broken plugin does not take the game down.** A handler that throws is caught and logged; after a number of
   errors in a row the plugin is disabled with a visible notice. A handler that runs too long in a hot hook is
   timed, warned about and eventually disabled (the budget is per hook family: a `tick` handler gets less than a
   `command` one).
4. **No listener, no cost.** The bridge keeps a bit per hook, set when a plugin listens. A hook nobody listens to
   returns before it builds an event. `frame` and `client_packet` run constantly, so this is the rule that keeps
   plugins from slowing a game that has none.

## Loading

- A **Plugins** section on the Mods tab: add a `.hplugin` (a zip of the folder above), a URL, or, for development,
  a folder on disk (File System Access API) that reloads when its files change.
- Plugins are stored in IndexedDB, enabled and ordered in the launcher, and loaded before the game starts.
  **No build, no key, no cloud workflow, and it runs on the plain client.** Enabling a plugin takes effect on the next
  Play, and a dev-folder plugin hot-reloads with the game running.
- `apiVersion` follows Paper's rule: a plugin written for a lower version keeps working; hooks are only ever added
  within a version, and a removal bumps it. The catalogue already carries a `version` per hook.

## What happens to hnmods

The web `.hnmod` pipeline (the Mods tab build flow, `web-native-mods.yml`, `tools/web_native_build.py`, the matrix
and compile workflows, `docs/web-native-mods.md`) exists only to compile mods into the game. This proposal makes it
unnecessary on the web. Recommendation: **keep it working, hidden behind the existing `MODS_ENABLED`-style switch,
until the plugin API runs the ports of the mods people use, then delete it in one PR.** Removing it first would leave
the web with no mods at all for a while. Desktop native mods are untouched.

The 53 horizon-mods-lib mods are mostly small. What each needs from the API decides its port: chat and HUD mods need
`ui`, tweak mods need `replace` hooks, mob and block mods need the server hooks, and the render mods (BetterGrassify,
ETF) need hooks the catalogue does not have (mesher and model internals), which is the honest limit of a
hook-based API.

## Phases

1. **The bridge (about a week).** One `JsBridge` mod in `horizon-client-web`, built in; the generator emits its
   dispatch from the catalogue; a plugin registry in JS; `on/off`, priorities, `cancel`, `replace`, `collect`
   contracts for hooks whose arguments are plain values; the "no listener, no cost" bits; error isolation. Acceptance:
   a plugin that cancels `server_chat` and one that scales `compute_fov` work in headless Chromium, and a game with
   no plugins is not slower (frame time, measured).
2. **Handles (the long part).** Generate the wrappers for the game objects hooks pass (level, entity, living, stack,
   block state) from the hook helpers. Acceptance: the 155 helpers are reachable from JS, with a test per object kind.
3. **The rest of the API object**: scheduler, commands (into the real tree), config, storage, `ui`, `net`.
4. **Loading in the launcher**: the Plugins section, `.hplugin`, the dev folder, hot reload, the trust notice.
5. **Port Veinminer and chat-heads as plugins**, then the rest of the mods people use, then remove the hnmod web
   pipeline.
6. **Reference docs generated** from the catalogue, and a plugin template repository.

## Open questions (need an answer before Phase 1)

1. **Trust level on day one.** Trust-and-warn (Paper's model, simplest) or SES from the start (safer, more work,
   and some plugin patterns break)?
2. **Language.** JavaScript modules only (TypeScript compiled by the plugin author), or also WebAssembly plugins for
   authors who want Rust? WebAssembly calls into the page cost a copy per event; I would start with JavaScript.
3. **Dedicated servers.** Should the same API later run in `horizon-server` (a plugin on the server, not the
   client)? The catalogue's server hooks make that possible; it needs a JavaScript engine there, so it is a separate
   decision.
4. **Mixin-only hooks.** Some native mods hook arbitrary functions, not catalogued hook points. For the web the
   rule would be: anything a plugin needs becomes a catalogued hook first. Agreed?
5. **Which mods to port first**, since that decides which hooks and `ui` pieces come first.
