#!/usr/bin/env node
// The plugin bridge in a real browser: the game's compiled WebAssembly, the page's plugin manager, and plugins
// loaded the way a developer loads them (`?plugin=<folder>/`). No world and no resource package: the game's own
// hook dispatch is reached through the probes `plugin_probe_fov` and `plugin_probe_chat`.
//
//   node web/tests/plugins-browser.mjs <web-client.html>
//
// Chromium: Playwright's (`require('playwright')`), or $HORIZON_CHROME.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";

const page_file = process.argv[2];
if (!page_file) {
  console.error("usage: plugins-browser.mjs <web-client.html>");
  process.exit(2);
}
const { chromium } = createRequire(import.meta.url)("playwright");

const plugins = {
  "/fov/plugin.json": { id: "test:fov", version: "1.0.0", apiVersion: 1, main: "main.js" },
  "/fov/main.js": `export default { onEnable(api) { api.on("compute_fov", (event) => { event.degrees *= 0.5; }); } };`,
  "/chat/plugin.json": { id: "test:chat", version: "1.0.0", apiVersion: 1, main: "main.js" },
  "/chat/main.js": `export default { onEnable(api) { api.on("server_chat", (event) => { if (event.raw_text.includes("spam")) event.cancel(); }); } };`,
  "/old/plugin.json": { id: "test:old", version: "1.0.0", apiVersion: 1, main: "main.js" },
  "/old/main.js": `export default { onEnable(api) { api.on("player_chat", (event) => { if (event.message.includes("spam")) event.cancel(); }); } };`,
  "/broken/plugin.json": { id: "test:broken", version: "1.0.0", apiVersion: 1, main: "main.js" },
  "/broken/main.js": `export default { onEnable(api) { api.on("compute_fov", () => { throw new Error("on purpose"); }, { priority: "lowest" }); } };`,
};
const server = createServer((request, response) => {
  const path = new URL(request.url, "http://x").pathname;
  if (path === "/") return response.writeHead(200, { "content-type": "text/html" }).end(readFileSync(page_file));
  const body = plugins[path];
  if (body === undefined) return response.writeHead(404).end();
  const json = typeof body !== "string";
  response
    .writeHead(200, { "content-type": json ? "application/json" : "text/javascript", "cache-control": "no-store" })
    .end(json ? JSON.stringify(body) : body);
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
const origin = `http://127.0.0.1:${server.address().port}`;

const browser = await chromium.launch({
  executablePath: process.env.HORIZON_CHROME || undefined,
  args: ["--enable-unsafe-webgpu", "--no-sandbox"],
});
const failures = [];
const logs = [];
const check = (name, fn) => {
  try {
    fn();
    console.log(`ok   ${name}`);
  } catch (error) {
    console.log(`FAIL ${name}: ${error.message}`);
    failures.push(name);
  }
};
try {
  const page = await browser.newPage();
  page.on("console", (m) => logs.push(`${m.type()}: ${m.text()}`));
  page.on("pageerror", (e) => logs.push(`pageerror: ${e.message}`));
  await page.goto(`${origin}/?debug=1`);
  await page.waitForFunction(() => typeof window.horizonDebugPlugins === "function", null, { timeout: 120000 });

  // One page-side helper set: attach the runtime, time a probe.
  const run = (source, arg) => page.evaluate(new Function("arg", `return (async () => { ${source} })();`), arg);
  const attach = await run(
    `const { service, manager } = await window.horizonDebugPlugins([]);
     window.t = { service, manager };
     return { hooks: service.plugin_hooks().length, fov: service.plugin_describe("compute_fov"), nope: service.plugin_describe("no_such_hook") ?? null };`,
  );
  check("the game exports its hooks and describes them", () => {
    assert.ok(attach.hooks >= 400, `${attach.hooks} hooks`);
    const fov = JSON.parse(attach.fov);
    assert.equal(fov.kind, "listen", "compute_fov returns nothing: a plugin changes its degrees field");
    assert.equal(fov.fields.find((f) => f.name === "degrees")?.writable, true);
    assert.equal(attach.nope, null);
  });

  const probe = (n = 1) =>
    run(
      `const { service } = window.t; const n = arg;
       const fov = service.plugin_probe_fov(70);
       const spam = service.plugin_probe_chat("Steve", "buy spam");
       const hello = service.plugin_probe_chat("Steve", "hello");
       const start = performance.now();
       let sink = 0;
       for (let i = 0; i < n; i++) sink += service.plugin_probe_fov(70);
       return { fov, spam, hello, nsPerCall: ((performance.now() - start) * 1e6) / n, sink };`,
      n,
    );

  const bare = await probe(200000);
  check("with no plugins the game's value is untouched and nothing is cancelled", () => {
    assert.equal(bare.fov, 70);
    assert.equal(bare.spam, false);
    assert.equal(bare.hello, false);
  });
  console.log(`     no plugins: ${bare.nsPerCall.toFixed(0)} ns per compute_fov dispatch`);

  // Load plugin folders through the same path ?plugin= uses: a second attach on the same instance.
  await run(
    `const { manager } = await window.horizonDebugPlugins([arg + "/fov/", arg + "/chat/"]);
     window.t.manager = manager;`,
    origin,
  );
  const withPlugins = await probe(200000);
  check("a plugin that halves compute_fov's degrees changes the game's value", () => assert.equal(withPlugins.fov, 35));
  check("a plugin cancels server_chat for one message and not another", () => {
    assert.equal(withPlugins.spam, true);
    assert.equal(withPlugins.hello, false);
  });
  console.log(`     with a listener: ${withPlugins.nsPerCall.toFixed(0)} ns per compute_fov dispatch`);

  await run(`await window.t.manager.disable("test:fov"); await window.t.manager.disable("test:chat");`);
  const after = await probe(200000);
  check("disabling the plugins gives the game its own values back", () => {
    assert.equal(after.fov, 70);
    assert.equal(after.spam, false);
  });
  check("a hook nobody listens to costs the same as before any plugin", () => {
    assert.ok(after.nsPerCall < bare.nsPerCall * 2 + 200, `${after.nsPerCall} vs ${bare.nsPerCall} ns`);
  });

  await run(`window.t.manager = (await window.horizonDebugPlugins([arg + "/old/"])).manager;`, origin);
  const old = await probe();
  check("a plugin written for an old hook name (player_chat) still cancels", () => {
    assert.equal(old.spam, true);
    assert.equal(old.hello, false);
  });
  await run(`await window.t.manager.disable("test:old");`);

  const broken = await run(
    `const { manager } = await window.horizonDebugPlugins([arg + "/broken/"]);
     window.t.manager = manager;
     const { service } = window.t;
     const values = [];
     for (let i = 0; i < 8; i++) values.push(service.plugin_probe_fov(70));
     return { values };`,
    origin,
  );
  check("a plugin that throws leaves the game's value alone", () => {
    assert.ok(broken.values.every((v) => v === 70), broken.values.join(","));
  });
} finally {
  await browser.close();
  server.close();
}
if (failures.length) {
  console.log(logs.slice(-30).join("\n"));
  console.log(`${failures.length} failed`);
  process.exit(1);
}
console.log("all passed");
