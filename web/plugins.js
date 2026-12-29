// Plugins: JavaScript modules that listen to the game's hooks (docs/web-plugin-api.md).
//
// The game is compiled once with a bridge (crates/horizon-plugin-bridge) that hands every hook to this manager; a
// plugin is loaded at run time and needs no build. This file is the manager: it knows nothing of the page, so it runs
// the same under Node (web/tests/plugins-check.mjs).
//
//   const manager = pluginsManager({ hooks: wasm.plugin_hooks(), setListening: wasm.plugin_set_listening, describe });
//   wasm.plugin_set_dispatch((hook, json) => manager.dispatchJson(hook, json));
//   await manager.load({ manifest, module });          // a plugin: plugin.json's contents, and its main module
//
// A plugin:
//   export default {
//     onEnable(api) { api.on("compute_fov", (event) => { event.degrees *= 0.9; }); },
//   };

// The version of the plugin API this page speaks: a plugin written for a lower one keeps working.
export const PLUGIN_API_VERSION = 1;

// Paper's order: LOWEST runs first and HIGHEST last, so the last word is the highest's; MONITOR sees the result and
// may not change it.
export const PLUGIN_PRIORITIES = ["lowest", "low", "normal", "high", "highest", "monitor"];

// Hooks that run every frame or packet: a plugin that is slow in one of them is felt at once.
const HOT_HOOKS = new Set(["frame", "tick", "client_packet", "visuals", "hud", "render_hand", "gui_layer_pre", "gui_layer_post"]);
const BUDGET_MS = { hot: 2, other: 10 };
// A plugin that throws this many times in a row, or runs over its budget this many times, is turned off.
const MAX_ERRORS_IN_A_ROW = 5;
const MAX_SLOW_RUNS = 50;

// Hook names the game had before the 26.4.1 merge renamed them. A plugin that listens to one is given the event in the
// shape it had then: `from` makes it out of the new hook's event, `cancelled` names the field that cancelled it too,
// and `skip` leaves out what the old hook never reported. (Where the old name is still a hook, this is not used.)
const pluginClick = (e) => ({ pos: e.click?.pos, face: e.click?.face });
export const PLUGIN_OLD_HOOKS = {
  frame: { hook: "render_frame_pre" },
  tick: { hook: "client_tick_pre" },
  player_tick: { hook: "player_tick_pre" },
  hud: { hook: "render_gui_post" },
  key: { hook: "input_key", from: (e) => ({ key: e.key, pressed: e.action !== "release" }), skip: (e) => e.action === "repeat" },
  wheel: { hook: "mouse_scrolling", from: (e) => ({ steps: e.accumulated?.[1] }), cancelled: "claimed" },
  player_chat: { hook: "server_chat", from: (e) => ({ player: e.player, name: e.username, message: e.raw_text }) },
  destroy_block: { hook: "break_block", from: (e) => ({ pos: e.pos }), cancelled: "canceled" },
  place_block: { hook: "entity_place", from: (e) => ({ pos: e.pos }) },
  use_item: { hook: "right_click_item", from: () => ({}), cancelled: "claimed" },
  use_item_on: { hook: "right_click_block", from: pluginClick, cancelled: "claimed" },
  interact_entity: { hook: "entity_interact_specific", from: (e) => ({ entity: e.entity, kind: e.kind }), cancelled: "claimed" },
  item_dropped: { hook: "item_toss", from: (e) => ({ player: e.player }) },
};

// `handler`, written for the old hook, as a listener of the hook that replaced it.
function pluginOldListener(old, handler) {
  return (event) => {
    if (old.skip?.(event)) return undefined;
    if (!old.from) return handler(event);
    const view = old.from(event);
    Object.defineProperty(view, "cancel", { value: () => event.cancel(), enumerable: false });
    Object.defineProperty(view, "cancelled", { get: () => event.cancelled, set: (v) => { event.cancelled = v; }, enumerable: false });
    if (old.cancelled) view[old.cancelled] = event.cancelled;
    const answer = handler(view);
    // A plugin may set the old field instead of calling cancel().
    if (old.cancelled && view[old.cancelled] === true) event.cancel();
    return answer;
  };
}

const PLUGIN_ID_RULE = /^[a-z0-9][a-z0-9_.-]*(:[a-z0-9][a-z0-9_.\/-]*)?$/;

// The manifest (plugin.json), checked: a plugin is refused with the reason, not half-loaded.
export function pluginManifest(raw) {
  const problems = [];
  const m = raw && typeof raw === "object" ? raw : {};
  const text = (key) => (typeof m[key] === "string" && m[key].trim() ? m[key].trim() : null);
  const id = text("id");
  if (!id || id.length > 64 || !PLUGIN_ID_RULE.test(id)) problems.push('"id" must be lower case letters, digits, "_", "." and "-", at most 64 (for example "example:veinminer")');
  const version = text("version");
  if (!version) problems.push('"version" is missing');
  if (!Number.isInteger(m.apiVersion) || m.apiVersion < 1) problems.push('"apiVersion" must be a whole number, 1 or more');
  else if (m.apiVersion > PLUGIN_API_VERSION) problems.push(`it needs plugin API ${m.apiVersion}; this game speaks ${PLUGIN_API_VERSION}`);
  const main = text("main");
  if (!main) problems.push('"main" is missing');
  const list = (key) => {
    const value = m[key] ?? [];
    if (!Array.isArray(value) || value.some((x) => typeof x !== "string")) {
      problems.push(`"${key}" must be a list of plugin ids`);
      return [];
    }
    return value;
  };
  const depends = list("depends");
  const softDepends = list("softDepends");
  const loadBefore = list("loadBefore");
  const capabilities = list("capabilities");
  if (problems.length) throw new Error(`plugin.json: ${problems.join("; ")}`);
  return { id, version, apiVersion: m.apiVersion, main, depends, softDepends, loadBefore, capabilities, name: text("name") ?? id };
}

// The plugins in the order to load them: every plugin after what it depends on, and before what it says to load
// before; ties keep the order given. A missing hard dependency or a cycle is an error naming the plugin.
export function pluginOrder(manifests) {
  const byId = new Map(manifests.map((m) => [m.id, m]));
  for (const m of manifests) {
    for (const dep of m.depends) {
      if (!byId.has(dep)) throw new Error(`${m.id} needs ${dep}, which is not installed`);
    }
  }
  const after = new Map(manifests.map((m) => [m.id, new Set([...m.depends, ...m.softDepends.filter((d) => byId.has(d))])]));
  for (const m of manifests) {
    for (const first of m.loadBefore) if (byId.has(first)) after.get(first).add(m.id);
  }
  const out = [];
  const state = new Map();
  const visit = (id, path) => {
    if (state.get(id) === "done") return;
    if (state.get(id) === "busy") throw new Error(`plugins depend on each other in a circle: ${[...path, id].join(" -> ")}`);
    state.set(id, "busy");
    for (const dep of after.get(id)) visit(dep, [...path, id]);
    state.set(id, "done");
    out.push(byId.get(id));
  };
  for (const m of manifests) visit(m.id, []);
  return out;
}

function pluginNearest(name, names) {
  const close = names.filter((n) => n.includes(name) || name.includes(n) || n.replace(/_/g, "") === name.replace(/_/g, ""));
  return close.slice(0, 4);
}

// The manager. `hooks`: the names the game can hand over, in the order of their ids. `setListening(id, on)` is told when a
// hook gains its first listener and loses its last, so the game can skip the hooks nobody listens to.
export function pluginsManager({ hooks, setListening = () => {}, log = (level, id, ...args) => console[level]?.(`[${id}]`, ...args), now = () => performance.now() }) {
  const ids = new Map(hooks.map((name, id) => [name, id]));
  const listeners = new Map(); // hook -> [{ plugin, handler, priority, ignoreCancelled, rank }]
  const plugins = new Map(); // id -> record

  const rank = (priority) => PLUGIN_PRIORITIES.indexOf(priority);
  // A hook's current name, for one a plugin still calls by its old name.
  const current = (hook) => (!ids.has(hook) && Object.hasOwn(PLUGIN_OLD_HOOKS, hook) && ids.has(PLUGIN_OLD_HOOKS[hook].hook) ? PLUGIN_OLD_HOOKS[hook] : null);

  const add = (record, name, given, options) => {
    const old = current(name);
    const hook = old ? old.hook : name;
    let handler = given;
    if (old && typeof given === "function") {
      handler = pluginOldListener(old, given);
      record.renamed.push({ name, given, hook, handler });
    }
    if (!ids.has(hook)) {
      const close = pluginNearest(hook, hooks);
      throw new Error(`there is no hook "${hook}"${close.length ? `; did you mean ${close.map((c) => `"${c}"`).join(", ")}?` : ""}`);
    }
    if (typeof handler !== "function") throw new Error(`the listener for "${hook}" must be a function`);
    const priority = options.priority ?? "normal";
    if (rank(priority) < 0) throw new Error(`priority "${priority}" is not one of ${PLUGIN_PRIORITIES.join(", ")}`);
    const list = listeners.get(hook) ?? [];
    const entry = { plugin: record, handler, priority, ignoreCancelled: Boolean(options.ignoreCancelled), rank: rank(priority) };
    // After the listeners of the same or a lower rank, so within a priority the load order stands.
    let at = list.length;
    while (at > 0 && list[at - 1].rank > entry.rank) at -= 1;
    list.splice(at, 0, entry);
    listeners.set(hook, list);
    record.listening.push([hook, handler]);
    if (list.length === 1) setListening(ids.get(hook), true);
  };
  const remove = (record, name, given) => {
    const at_ = record.renamed.findIndex((r) => r.name === name && r.given === given);
    const [renamed] = at_ < 0 ? [] : record.renamed.splice(at_, 1);
    const hook = renamed?.hook ?? name;
    const handler = renamed?.handler ?? given;
    const list = listeners.get(hook);
    if (!list) return;
    const at = list.findIndex((l) => l.plugin === record && l.handler === handler);
    if (at < 0) return;
    list.splice(at, 1);
    record.listening = record.listening.filter(([h, f]) => !(h === hook && f === handler));
    if (list.length === 0) {
      listeners.delete(hook);
      setListening(ids.get(hook), false);
    }
  };

  const failed = (record, reason) => {
    for (const [hook, handler] of [...record.listening]) remove(record, hook, handler);
    record.state = "failed";
    record.error = reason;
    log("error", record.manifest.id, `turned off: ${reason}`);
  };

  const apiFor = (record) => ({
    id: record.manifest.id,
    version: record.manifest.version,
    apiVersion: PLUGIN_API_VERSION,
    log: {
      info: (...a) => log("info", record.manifest.id, ...a),
      warn: (...a) => log("warn", record.manifest.id, ...a),
      error: (...a) => log("error", record.manifest.id, ...a),
    },
    // Listen to a hook. `options`: { priority, ignoreCancelled }.
    on: (hook, handler, options = {}) => add(record, hook, handler, options),
    off: (hook, handler) => remove(record, hook, handler),
    // The hooks the game has, and what a plugin can do with one.
    hooks: () => [...hooks],
  });

  const dispatch = (hook, data) => {
    const list = listeners.get(hook);
    if (!list || list.length === 0) return data;
    const hot = HOT_HOOKS.has(hook);
    const budget = hot ? BUDGET_MS.hot : BUDGET_MS.other;
    let cancelled = false;
    const event = { ...data };
    Object.defineProperty(event, "cancel", { value: () => { cancelled = true; }, enumerable: false });
    Object.defineProperty(event, "cancelled", { get: () => cancelled, set: (v) => { cancelled = Boolean(v); }, enumerable: false });
    for (const entry of [...list]) {
      if (entry.plugin.state !== "enabled") continue;
      if (entry.ignoreCancelled && cancelled) continue;
      // A monitor sees the final event and cannot change it.
      let given = event;
      if (entry.priority === "monitor") {
        // A copy: whatever the monitor sets is dropped, and cancelling does nothing.
        given = JSON.parse(JSON.stringify(event));
        Object.defineProperty(given, "cancel", { value: () => {}, enumerable: false });
        Object.defineProperty(given, "cancelled", { get: () => cancelled, set: () => {}, enumerable: false });
      }
      const started = now();
      try {
        entry.handler(given);
        entry.plugin.errors = 0;
      } catch (error) {
        entry.plugin.errors += 1;
        log("error", entry.plugin.manifest.id, `"${hook}" listener threw:`, error);
        if (entry.plugin.errors >= MAX_ERRORS_IN_A_ROW) failed(entry.plugin, `${MAX_ERRORS_IN_A_ROW} errors in a row`);
        continue;
      }
      const took = now() - started;
      if (took > budget) {
        entry.plugin.slow += 1;
        if (entry.plugin.slow === 1) log("warn", entry.plugin.manifest.id, `"${hook}" listener took ${took.toFixed(1)} ms (over ${budget} ms)`);
        if (entry.plugin.slow >= MAX_SLOW_RUNS) failed(entry.plugin, `over its time budget ${MAX_SLOW_RUNS} times`);
      }
    }
    // What goes back: the event's own fields, and what the plugin decided.
    const out = {};
    for (const key of Object.keys(event)) out[key] = event[key];
    if (cancelled) out.cancelled = true;
    return out;
  };

  return {
    // Load one plugin: its manifest (plugin.json's contents) and its main module (`{ default }` or the object).
    async load({ manifest, module }) {
      const m = pluginManifest(manifest);
      if (plugins.has(m.id)) throw new Error(`plugin ${m.id} is already loaded`);
      const main = module?.default ?? module;
      if (!main || typeof main !== "object") throw new Error(`${m.id}: its main module must export an object (export default { onEnable(api) {} })`);
      const record = { manifest: m, main, state: "loaded", listening: [], renamed: [], errors: 0, slow: 0, error: null };
      plugins.set(m.id, record);
      return record;
    },
    // Enable the loaded plugins, in dependency order. One that fails is turned off with its reason; the rest go on.
    async enableAll() {
      const order = pluginOrder([...plugins.values()].map((r) => r.manifest));
      for (const m of order) {
        const record = plugins.get(m.id);
        if (record.state !== "loaded") continue;
        const missing = m.depends.filter((d) => plugins.get(d)?.state !== "enabled");
        if (missing.length) {
          failed(record, `needs ${missing.join(", ")}, which did not start`);
          continue;
        }
        const api = apiFor(record);
        try {
          record.state = "enabled"; // so its listeners run from onEnable on
          await record.main.onLoad?.(api);
          await record.main.onEnable?.(api);
          log("info", m.id, `enabled (${m.version})`);
        } catch (error) {
          failed(record, `${error?.message ?? error}`);
        }
      }
    },
    async disable(id) {
      const record = plugins.get(id);
      if (!record || record.state !== "enabled") return;
      try {
        await record.main.onDisable?.(apiFor(record));
      } catch (error) {
        log("error", id, "onDisable threw:", error);
      }
      for (const [hook, handler] of [...record.listening]) remove(record, hook, handler);
      record.state = "disabled";
    },
    // What the game calls: the event as an object in, the event as the plugins left it out.
    dispatch,
    dispatchJson(hook, json) {
      try {
        return JSON.stringify(dispatch(hook, JSON.parse(json)));
      } catch (error) {
        log("error", "plugins", `dispatching "${hook}" failed:`, error);
        return null;
      }
    },
    plugins: () => [...plugins.values()].map((r) => ({ id: r.manifest.id, version: r.manifest.version, name: r.manifest.name, state: r.state, error: r.error, capabilities: r.manifest.capabilities })),
    listenerCount: (hook) => listeners.get(hook)?.length ?? 0,
  };
}

// `path` resolved against `base`, refused unless it is on the page's own origin. A plugin runs with everything the
// page can do (the sign-in dialog, what this browser keeps), and `?plugin=` comes from a link anyone can send, so
// code from another site is never loaded.
export function pluginUrl(path, base, page = globalThis.location?.href) {
  const url = new URL(path, new URL(base, page));
  const own = new URL(page);
  if (!/^https?:$/.test(url.protocol) || url.origin !== own.origin) {
    throw new Error(`a plugin is only loaded from this page's own site, not from ${url.href.slice(0, 200)}`);
  }
  return url.href;
}

// A plugin in a folder at `base` (a URL ending in "/", on this page's origin): plugin.json and the module it names.
// For development.
export async function pluginsLoadFolder(manager, base) {
  const folder = pluginUrl(base, globalThis.location?.href);
  const manifest = await (await fetch(pluginUrl("plugin.json", folder), { redirect: "error" })).json();
  const module = await import(/* @vite-ignore */ pluginUrl(manifest.main, folder));
  return manager.load({ manifest, module });
}

// Connects the manager to a game instance (the wasm module) and starts the plugins: `folders` are URLs of plugin
// folders on the page's own origin (for development: `?plugin=<folder>/` on the page). Returns the manager, also at `globalThis.horizonPlugins`
// for the console; null when this build of the game has no plugin bridge.
export async function pluginsAttach(wasm, folders = [], log) {
  if (typeof wasm.plugin_hooks !== "function") return null;
  wasm.plugin_install?.();
  const manager = pluginsManager({
    hooks: [...wasm.plugin_hooks()],
    setListening: (id, on) => wasm.plugin_set_listening(id, on),
    ...(log ? { log } : {}),
  });
  wasm.plugin_set_dispatch((hook, json) => manager.dispatchJson(hook, json));
  for (const base of folders) {
    try {
      await pluginsLoadFolder(manager, base);
    } catch (error) {
      console.error(`[plugins] ${base}:`, error);
    }
  }
  await manager.enableAll();
  globalThis.horizonPlugins = manager;
  return manager;
}
