#!/usr/bin/env node
// The plugin manager (web/plugins.js) against what a plugin author and the game rely on: manifests, load order,
// priorities, cancelling, what a monitor may not do, a plugin that fails, and the game being told which hooks have
// listeners. No browser and no game: the manager knows neither.
//
//   node web/tests/plugins-check.mjs
import assert from "node:assert/strict";
import { PLUGIN_API_VERSION, pluginManifest, pluginOrder, pluginUrl, pluginsManager } from "../plugins.js";

const failures = [];
const test = async (name, fn) => {
  try {
    await fn();
    console.log(`ok   ${name}`);
  } catch (error) {
    console.log(`FAIL ${name}: ${error.message}`);
    failures.push(name);
  }
};

const HOOKS = ["frame", "tick", "compute_fov", "player_chat", "block_changed", "use_item"];
const manifest = (id, extra = {}) => ({ id, version: "1.0.0", apiVersion: 1, main: "main.js", ...extra });
const setup = (extra = {}) => {
  const told = [];
  const logs = [];
  let clock = 0;
  const manager = pluginsManager({
    hooks: HOOKS,
    setListening: (id, on) => told.push([HOOKS[id], on]),
    log: (level, id, ...args) => logs.push([level, id, args.join(" ")]),
    now: () => clock,
    ...extra,
  });
  return { manager, told, logs, advance: (ms) => (clock += ms) };
};
const plugin = async (manager, id, onEnable, extra = {}) => {
  await manager.load({ manifest: manifest(id, extra), module: { default: { onEnable } } });
};

await test("a manifest is checked and refused with every reason", () => {
  assert.equal(pluginManifest(manifest("example:veinminer")).id, "example:veinminer");
  assert.throws(() => pluginManifest({}), /"id" must be.*"version" is missing.*"apiVersion".*"main" is missing/);
  assert.throws(() => pluginManifest(manifest("Bad Id")), /"id" must be/);
  assert.throws(() => pluginManifest({ ...manifest("a"), apiVersion: PLUGIN_API_VERSION + 1 }), /needs plugin API/);
  assert.throws(() => pluginManifest({ ...manifest("a"), depends: "b" }), /"depends" must be a list/);
});

await test("plugins load after what they depend on, and before what they name", () => {
  const m = (id, extra) => pluginManifest(manifest(id, extra));
  const order = (list) => pluginOrder(list).map((p) => p.id);
  assert.deepEqual(order([m("a", { depends: ["b"] }), m("b")]), ["b", "a"]);
  assert.deepEqual(order([m("a"), m("b", { loadBefore: ["a"] })]), ["b", "a"]);
  assert.deepEqual(order([m("a", { softDepends: ["gone"] })]), ["a"], "a soft dependency that is not there is no problem");
  assert.deepEqual(order([m("x"), m("y"), m("z")]), ["x", "y", "z"], "ties keep the order given");
  assert.throws(() => order([m("a", { depends: ["nope"] })]), /a needs nope, which is not installed/);
  assert.throws(() => order([m("a", { depends: ["b"] }), m("b", { depends: ["a"] })]), /circle/);
});

await test("a hook with no listener is left alone, and the game is told when one gains or loses its last", async () => {
  const { manager, told } = setup();
  const data = { degrees: 70 };
  assert.equal(manager.dispatch("compute_fov", data), data, "nothing listens: the very same object comes back");
  let handler;
  await plugin(manager, "a", (api) => api.on("compute_fov", (handler = () => {})));
  await plugin(manager, "b", (api) => api.on("compute_fov", () => {}));
  await manager.enableAll();
  assert.deepEqual(told, [["compute_fov", true]], "told once, for the first listener");
  assert.equal(manager.listenerCount("compute_fov"), 2);
  await manager.disable("a");
  assert.deepEqual(told, [["compute_fov", true]], "one listener is left");
  await manager.disable("b");
  assert.deepEqual(told.at(-1), ["compute_fov", false]);
});

await test("listeners run lowest to highest, ties in load order, and the last word is the highest's", async () => {
  const { manager } = setup();
  const seen = [];
  const add = (id, priority) => plugin(manager, id, (api) => api.on("compute_fov", (e) => { seen.push(id); e.degrees = id; }, { priority }));
  await add("high", "high");
  await add("lowest", "lowest");
  await add("normal1", "normal");
  await add("normal2", "normal");
  await manager.enableAll();
  const out = manager.dispatch("compute_fov", { degrees: 0 });
  assert.deepEqual(seen, ["lowest", "normal1", "normal2", "high"]);
  assert.equal(out.degrees, "high");
});

await test("a listener can cancel, a later one can skip a cancelled event, and a plain event is not cancelled", async () => {
  const { manager } = setup();
  const seen = [];
  await plugin(manager, "a", (api) => {
    api.on("player_chat", (e) => { seen.push("a"); if (e.message === "spam") e.cancel(); }, { priority: "low" });
    api.on("player_chat", () => seen.push("b"), { priority: "high", ignoreCancelled: true });
    api.on("player_chat", () => seen.push("c"), { priority: "highest" });
  });
  await manager.enableAll();
  assert.equal(manager.dispatch("player_chat", { message: "hello" }).cancelled, undefined);
  assert.deepEqual(seen, ["a", "b", "c"]);
  seen.length = 0;
  assert.equal(manager.dispatch("player_chat", { message: "spam" }).cancelled, true);
  assert.deepEqual(seen, ["a", "c"], "ignoreCancelled skips b, a listener without it still runs");
});

await test("a monitor sees the final event but cannot change it or cancel it", async () => {
  const { manager } = setup();
  let saw;
  await plugin(manager, "a", (api) => {
    api.on("player_chat", (e) => { e.message = "changed"; });
    api.on("player_chat", (e) => { saw = { message: e.message, cancelled: e.cancelled }; e.message = "monitor"; e.cancel(); }, { priority: "monitor" });
  });
  await manager.enableAll();
  const out = manager.dispatch("player_chat", { message: "x" });
  assert.deepEqual(saw, { message: "changed", cancelled: false });
  assert.equal(out.message, "changed");
  assert.equal(out.cancelled, undefined);
});

await test("a hook that answers takes what the plugin sets as result", async () => {
  const { manager } = setup();
  await plugin(manager, "a", (api) => api.on("use_item", (e) => { e.result = false; }));
  await manager.enableAll();
  assert.equal(manager.dispatch("use_item", { count: 1 }).result, false);
});

await test("a listener that throws is logged and the others run; five in a row turns the plugin off", async () => {
  const { manager, logs, told } = setup();
  let good = 0;
  await plugin(manager, "bad", (api) => api.on("tick", () => { throw new Error("boom"); }));
  await plugin(manager, "good", (api) => api.on("tick", () => { good += 1; }));
  await manager.enableAll();
  for (let i = 0; i < 4; i += 1) manager.dispatch("tick", {});
  assert.equal(good, 4);
  assert.equal(manager.plugins().find((p) => p.id === "bad").state, "enabled");
  manager.dispatch("tick", {});
  const bad = manager.plugins().find((p) => p.id === "bad");
  assert.equal(bad.state, "failed");
  assert.match(bad.error, /5 errors in a row/);
  assert.equal(manager.listenerCount("tick"), 1, "only the good plugin is left listening");
  assert.ok(logs.some(([level, id, text]) => level === "error" && id === "bad" && /boom/.test(text)));
  assert.equal(good, 5, "the good plugin never missed an event");
  assert.deepEqual(told.filter(([h]) => h === "tick"), [["tick", true]]);
});

await test("a plugin that throws in onEnable is turned off with its reason, and the others start", async () => {
  const { manager } = setup();
  await plugin(manager, "broken", () => { throw new Error("no config"); });
  await plugin(manager, "fine", (api) => api.on("tick", () => {}));
  await manager.enableAll();
  const by = Object.fromEntries(manager.plugins().map((p) => [p.id, p]));
  assert.equal(by.broken.state, "failed");
  assert.equal(by.broken.error, "no config");
  assert.equal(by.fine.state, "enabled");
});

await test("a plugin whose dependency failed does not start", async () => {
  const { manager } = setup();
  await plugin(manager, "base", () => { throw new Error("x"); });
  await plugin(manager, "uses", () => {}, { depends: ["base"] });
  await manager.enableAll();
  const by = Object.fromEntries(manager.plugins().map((p) => [p.id, p]));
  assert.equal(by.uses.state, "failed");
  assert.match(by.uses.error, /needs base/);
});

await test("a listener for a hook that does not exist is refused with a suggestion", async () => {
  const { manager } = setup();
  await plugin(manager, "a", (api) => api.on("chat", () => {}));
  await manager.enableAll();
  assert.match(manager.plugins()[0].error, /there is no hook "chat"; did you mean "player_chat"\?/);
  const { manager: m2 } = setup();
  await plugin(m2, "b", (api) => api.on("tick", () => {}, { priority: "urgent" }));
  await m2.enableAll();
  assert.match(m2.plugins()[0].error, /priority "urgent"/);
});

await test("a listener that is slow in a hot hook is warned about once, and turned off when it keeps on", async () => {
  const { manager, logs, advance } = setup();
  await plugin(manager, "slow", (api) => api.on("frame", () => advance(5)));
  await manager.enableAll();
  manager.dispatch("frame", {});
  manager.dispatch("frame", {});
  assert.equal(logs.filter(([level, , text]) => level === "warn" && /took 5\.0 ms \(over 2 ms\)/.test(text)).length, 1);
  for (let i = 0; i < 60; i += 1) manager.dispatch("frame", {});
  assert.equal(manager.plugins()[0].state, "failed");
  assert.match(manager.plugins()[0].error, /time budget/);
});

await test("the game's JSON goes in and comes out, and bad JSON from the game gives null, not a throw", async () => {
  const { manager } = setup();
  await plugin(manager, "a", (api) => api.on("compute_fov", (e) => { e.degrees /= 2; e.camera[1] += 1; }));
  await manager.enableAll();
  const out = JSON.parse(manager.dispatchJson("compute_fov", JSON.stringify({ degrees: 70, camera: [1, 64, 2] })));
  assert.deepEqual(out, { degrees: 35, camera: [1, 65, 2] });
  assert.equal(manager.dispatchJson("compute_fov", "{nope"), null);
});

await test("loading a plugin twice, or one with no main object, is refused", async () => {
  const { manager } = setup();
  await plugin(manager, "a", () => {});
  await assert.rejects(plugin(manager, "a", () => {}), /already loaded/);
  await assert.rejects(manager.load({ manifest: manifest("b"), module: { default: 5 } }), /must export an object/);
});

await test("a listener on a hook's old name hears the hook that replaced it, in the old shape", async () => {
  const hooks = ["server_chat", "input_key"];
  const manager = pluginsManager({ hooks, log: () => {} });
  const seen = [];
  const key = (e) => seen.push([e.key, e.pressed]);
  let api_;
  await plugin(manager, "a", (api) => {
    api_ = api;
    api.on("player_chat", (e) => { if (e.message === "spam") e.cancel(); seen.push([e.name, e.message]); });
    api.on("key", key);
  });
  await manager.enableAll();
  const chat = (raw_text) => manager.dispatch("server_chat", { username: "Alex", raw_text });
  assert.equal(chat("hi").cancelled, undefined);
  assert.equal(chat("spam").cancelled, true);
  for (const action of ["press", "repeat", "release"]) manager.dispatch("input_key", { key: "key.keyboard.z", action });
  assert.deepEqual(seen, [["Alex", "hi"], ["Alex", "spam"], ["key.keyboard.z", true], ["key.keyboard.z", false]]);
  api_.off("key", key);
  assert.equal(manager.listenerCount("input_key"), 0);
});

await test("a plugin is only loaded from the page's own site", () => {
  const page = "https://play.example/index.html?plugin=x";
  assert.equal(pluginUrl("main.js", "plugins/a/", page), "https://play.example/plugins/a/main.js");
  for (const [path, base] of [
    ["plugin.json", "https://evil.example/a/"],
    ["plugin.json", "//evil.example/a/"],
    ["https://evil.example/main.js", "plugins/a/"],
    ["data:text/javascript,export default {}", "plugins/a/"],
  ]) assert.throws(() => pluginUrl(path, base, page), /own site/, `${path} ${base}`);
  // A page opened from a file has no origin to share.
  assert.throws(() => pluginUrl("data:text/javascript,1", "a/", "file:///tmp/web-client.html"));
});

if (failures.length) {
  console.error(`\n${failures.length} failed`);
  process.exit(1);
}
