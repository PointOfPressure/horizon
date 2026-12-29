#!/usr/bin/env node
// End-to-end check of .hmod code mods in the browser build (headless Chromium,
// WebGPU): the real game, a singleplayer world, real mods through
// `set_mod_packages`, the IndexedDB bytecode cache and the sandbox limits.
//
//   node web/tests/mods-e2e.mjs <wasm-bindgen out dir> <mods dir> <horizon-26.3.hwp> [scenario...]
//
// <mods dir> holds coords_hud.hmod, horizon_mods_test_guest.hmod and
// horizon_mods_test_ui_guest.hmod (what `cargo test -p horizon-mods --test
// sandbox` writes to target/mods-test/mods). Scenarios, run in order in one
// browser profile (default: cold warm corrupt spin grow perf):
//   cold     first launch: mods compile, bytecode goes to IndexedDB; HUD panel,
//            ui events, storage, quota
//   warm     second launch: bytecode from the cache (nothing to compile),
//            storage survived the reload
//   corrupt  a damaged cache entry falls back to compiling
//   spin     an endless loop is stopped by fuel; the frame loop keeps going
//   grow     a 1 GiB allocation is refused; the game keeps going
//   perf     coords-hud alone: ms per mod tick over 1000 ticks
// Prints a JSON report; exits 1 if any check failed.
//
// Chromium: $HORIZON_CHROME, else Playwright's cached "Chrome for Testing".
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import { basename, dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { killWithScript } from "./cdp.mjs";

const [pkgDir, modsDir, hwpPath, ...only] = process.argv.slice(2);
if (!pkgDir || !modsDir || !hwpPath) {
  console.error("usage: mods-e2e.mjs <pkg-dir> <mods-dir> <resources.hwp> [scenario...]");
  process.exit(2);
}
const webDir = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const pkg = resolve(pkgDir);
const mods = resolve(modsDir);
const shots = process.env.HORIZON_E2E_SHOTS;
// Creating a world on the title screen at 1280x720 (see boot-screenshot.mjs).
const worldClicks = (process.env.HORIZON_WORLD_CLICKS ?? "638,665;638,354;400,667")
  .split(";")
  .map((pair) => pair.split(",").map(Number));

const HUD = "coords_hud.hmod";
const GUEST = "horizon_mods_test_guest.hmod";
const UI = "horizon_mods_test_ui_guest.hmod";
const scenarios = {
  cold: { mods: [HUD, GUEST, UI], clear: true },
  warm: { mods: [HUD, GUEST, UI] },
  corrupt: { mods: [HUD, GUEST, UI], corrupt: HUD },
  spin: { mods: [HUD, GUEST] },
  grow: { mods: [HUD, GUEST] },
  perf: { mods: [HUD] },
};
const order = only.length ? only : Object.keys(scenarios);

function findChrome() {
  if (process.env.HORIZON_CHROME) return process.env.HORIZON_CHROME;
  for (const dir of [join(homedir(), "Library/Caches/ms-playwright"), join(homedir(), ".cache/ms-playwright")]) {
    if (!existsSync(dir)) continue;
    for (const entry of readdirSync(dir).filter((e) => /^chromium-\d+$/.test(e)).sort().reverse()) {
      for (const candidate of [
        "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
        "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
        "chrome-linux/chrome",
      ]) {
        const path = join(dir, entry, candidate);
        if (existsSync(path)) return path;
      }
    }
  }
  throw new Error("no Chromium found; set HORIZON_CHROME");
}

// The page: the real core.js, with a bootstrap that hands the scenario's mods to
// the game through web/mods.js before it starts, as a launcher would.
const bootstrap = `
import "./audio.js";
import init, * as wasm from "./pkg/horizon_client_web.js";
import { boot } from "./core.js";
import * as mods from "./mods.js";
const params = new URLSearchParams(location.search);
window.wasmApi = wasm;
window.modsApi = mods;
async function loadResources(show) {
  show("loading resources…");
  const resources = new Uint8Array(await (await fetch("/resources.hwp")).arrayBuffer());
  if (params.get("clear")) await mods.clearCompiled();
  const files = [];
  for (const name of (params.get("mods") ?? "").split(",").filter(Boolean)) {
    files.push({ name, bytes: new Uint8Array(await (await fetch("/mods/" + name)).arrayBuffer()) });
  }
  const corrupt = params.get("corrupt");
  if (corrupt) {
    const file = files.find((f) => f.name === corrupt);
    await mods.putCompiled(wasm.mod_cache_key(file.bytes), new Uint8Array(4096).fill(7));
  }
  window.modPrep = await mods.prepareMods(wasm, files);
  window.modPrepAt = performance.now();
  return resources;
}
boot({ init, wasm, loadResources, params });
`;
const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
};
const server = createServer((request, response) => {
  const path = new URL(request.url, "http://localhost").pathname;
  const send = (file, type) => {
    try {
      response.writeHead(200, { "content-type": type ?? types[extname(file)] ?? "application/octet-stream" });
      response.end(readFileSync(file));
    } catch {
      response.writeHead(404).end();
    }
  };
  if (path === "/") return send(join(webDir, "index.html"));
  if (path === "/bootstrap.js") {
    response.writeHead(200, { "content-type": types[".js"] });
    return void response.end(bootstrap);
  }
  if (path === "/resources.hwp") return send(resolve(hwpPath), "application/octet-stream");
  if (path.startsWith("/pkg/")) return send(join(pkg, basename(path)));
  if (path.startsWith("/mods/")) return send(join(mods, basename(path)));
  if (/^\/[\w.-]+\.(js|css)$/.test(path)) return send(join(webDir, path.slice(1)));
  response.writeHead(404).end();
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));

const profile = mkdtempSync(join(tmpdir(), "horizon-chrome-"));
const chrome = spawn(
  findChrome(),
  [
    "--headless=new",
    "--no-first-run",
    "--no-default-browser-check",
    `--user-data-dir=${profile}`,
    "--remote-debugging-port=0",
    "--enable-unsafe-webgpu",
    "--window-size=1280,720",
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
killWithScript(chrome);
const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
const failures = [];
const results = {};
function check(scenario, name, ok, detail) {
  (results[scenario] ??= {}).checks ??= {};
  results[scenario].checks[name] = ok ? "ok" : `FAILED${detail === undefined ? "" : `: ${JSON.stringify(detail)}`}`;
  if (!ok) failures.push(`${scenario}: ${name}`);
  console.error(`${ok ? "ok  " : "FAIL"} ${scenario}: ${name}${ok || detail === undefined ? "" : ` ${JSON.stringify(detail).slice(0, 300)}`}`);
}

let code = 1;
try {
  const browserWs = await new Promise((ok, fail) => {
    let log = "";
    const timer = setTimeout(() => fail(new Error(`Chrome did not start:\n${log}`)), 15000);
    chrome.stderr.on("data", (chunk) => {
      log += chunk;
      const match = /DevTools listening on (ws:\/\/\S+)/.exec(log);
      if (match) {
        clearTimeout(timer);
        ok(match[1]);
      }
    });
  });
  const port = new URL(browserWs).port;
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const ws = new WebSocket(targets.find((t) => t.type === "page").webSocketDebuggerUrl);
  await new Promise((ok, fail) => ((ws.onopen = ok), (ws.onerror = fail)));
  let nextId = 1;
  const pending = new Map();
  let consoleLines = [];
  ws.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && pending.has(message.id)) {
      pending.get(message.id)(message);
      pending.delete(message.id);
    } else if (message.method === "Runtime.consoleAPICalled") {
      consoleLines.push(message.params.args.map((a) => a.value ?? a.description).join(" "));
    } else if (message.method === "Runtime.exceptionThrown") {
      consoleLines.push(`exception: ${message.params.exceptionDetails.exception?.description}`);
    }
  };
  const send = (method, params = {}) =>
    new Promise((ok, fail) => {
      const id = nextId++;
      pending.set(id, (m) => (m.error ? fail(new Error(`${method}: ${m.error.message}`)) : ok(m.result)));
      ws.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  await send("Runtime.enable");
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 720, deviceScaleFactor: 1, mobile: false });
  const click = async (x, y) => {
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
    await sleep(100);
    for (const type of ["mousePressed", "mouseReleased"]) {
      await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
    }
  };
  const until = async (what, test, ms = 120000) => {
    const end = Date.now() + ms;
    for (;;) {
      const value = await test();
      if (value) return value;
      if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
      await sleep(100);
    }
  };

  let ticksMs = [];
  const report = async () => {
    const r = JSON.parse(await evaluate("wasmApi.mods_report()")) ?? {};
    ticksMs.push(...(r.tick_ms ?? []));
    return r;
  };
  const frames = () => evaluate("horizonClient.frames");
  const status = (r, id) => r.mods?.find((m) => m.id === id)?.status;
  const command = (line) => evaluate(`wasmApi.run_mod_command(${JSON.stringify(line)})`);
  // The last chat line the mods wrote that matches, after the command was run.
  const said = async (pattern) => (await report()).log?.find((l) => pattern.test(l));
  const run = async (line, pattern, ms = 15000) => {
    await command(line);
    return until(`"${pattern}" after /${line.slice(0, 40)}`, () => said(pattern), ms);
  };

  for (const name of order) {
    const spec = scenarios[name];
    if (!spec) throw new Error(`no scenario ${name}`);
    const out = (results[name] = { checks: {} });
    consoleLines = [];
    ticksMs = [];
    const query = new URLSearchParams({ mods: spec.mods.join(","), ...(spec.clear ? { clear: "1" } : {}), ...(spec.corrupt ? { corrupt: spec.corrupt } : {}) });
    await send("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/?${query}` });
    const t0 = Date.now();
    try {
      await until("the game to run", async () => {
        const boot = JSON.parse((await evaluate("JSON.stringify(window.horizonBoot ?? null)")) ?? "null");
        if (boot?.state === "error") throw new Error(`boot error: ${boot.error}`);
        return boot?.state === "running" && boot.frames >= 30;
      });
      out.boot_ms = Date.now() - t0;
      out.prep = JSON.parse(await evaluate("JSON.stringify(window.modPrep)"));
      for (const [x, y] of worldClicks) {
        await click(x, y);
        await sleep(1500);
      }
      await until("a world with ticking mods", async () => (await report()).ticks > 20, 180000);
      const r0 = await report();
      out.load_ms = r0.load_ms;
      out.mods = r0.mods;
      const keep = await evaluate("modsApi.keepCompiledMods(wasmApi)");
      out.compiled = keep;

      if (name === "cold") {
        check(name, "all three mods running", r0.mods.length === 3 && r0.mods.every((m) => m.status === "Running"), r0.mods);
        check(name, "nothing came from the cache", out.prep.cached === 0, out.prep);
        check(name, "bytecode compiled for every mod", keep === 3, keep);
        const entries = await evaluate(
          `new Promise((ok, fail) => { const r = indexedDB.open("horizon-mods", 1); r.onsuccess = () => { const q = r.result.transaction("bytecode").objectStore("bytecode").count(); q.onsuccess = () => ok(q.result); }; r.onerror = () => fail(r.error); })`,
        );
        check(name, "bytecode is in IndexedDB", entries === 3, entries);
        const hud = await until("the coords-hud panel", async () => {
          const r = await report();
          return r.panels.flat().length ? r.panels.flat() : null;
        });
        check(name, "HUD panel shows XYZ and Facing", hud.some((l) => l.startsWith("XYZ")) && hud.some((l) => l.startsWith("Facing")), hud);
        if (shots) writeFileSync(join(shots, "mods-hud.png"), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
        const hello = await run("hello world", /hello world after \d+ ticks/);
        check(name, "a mod command reaches the guest", !!hello, hello);
        // ui events: open the guest's screen, click Done, the guest hears `closed`.
        await command("ui_screen");
        const open = await until("the mod screen", async () => (await report()).screen);
        const [dx, dy] = open;
        await sleep(500);
        await click(dx, dy);
        const closed = await until("the guest's `closed` reply", () => said(/closed/), 10000).catch(() => null);
        check(name, "a click on the mod screen reaches the guest", !!closed, { done: open, log: (await report()).log });
        check(name, "the mod screen closed", (await report()).screen === null);
        const saved = await run("save abc", /saved/).catch(() => null);
        check(name, "storage write accepted", !!saved, saved);
        const kept = await evaluate(`Object.keys(localStorage).filter((k) => k.includes(".horizon-mod-data/test_guest/note"))`);
        check(name, "storage is mirrored to localStorage", kept.length === 1, kept);
        const big = await run(`save_key big ${"x".repeat(5 << 20)}`, /MiB|too much storage/).catch(() => null);
        check(name, "over-quota write refused", !!big, big);
        const f1 = await frames();
        await sleep(500);
        check(name, "frames keep advancing", (await frames()) > f1);
      }

      if (name === "warm") {
        check(name, "all three mods running", r0.mods.length === 3 && r0.mods.every((m) => m.status === "Running"), r0.mods);
        check(name, "every mod found its bytecode in the cache", out.prep.cached === 3, out.prep);
        check(name, "nothing needed compiling (loaded from cache)", keep === 0, keep);
        const hud = await until("the coords-hud panel", async () => {
          const r = await report();
          return r.panels.flat().length ? r.panels.flat() : null;
        });
        check(name, "HUD panel works from cached bytecode", hud.some((l) => l.startsWith("XYZ")), hud);
        await command("load");
        const loaded = await until("load", () => said(/abc/), 10000).catch(() => null);
        check(name, "storage survived a page reload", !!loaded, loaded);
        out.cold_load_ms = results.cold?.load_ms;
        if (results.cold?.load_ms) check(name, "load is clearly faster than cold", r0.load_ms < results.cold.load_ms / 2, [r0.load_ms, results.cold.load_ms]);
      }

      if (name === "corrupt") {
        check(name, "all three mods running despite a corrupt entry", r0.mods.length === 3 && r0.mods.every((m) => m.status === "Running"), r0.mods);
        check(name, "the damaged mod was compiled again, the others cached", out.prep.cached === 3 && keep === 1, [out.prep, keep]);
      }

      if (name === "spin") {
        const before = await frames();
        const t = Date.now();
        await command("spin");
        const stopped = await until("spin to be stopped", async () => /Failed/.test(status(await report(), "test_guest") ?? ""), 15000).catch(() => null);
        out.spin_stop_ms = Date.now() - t;
        check(name, "the endless loop was stopped by fuel", !!stopped, await report());
        await sleep(1000);
        check(name, "frames kept advancing", (await frames()) > before + 5, [before, await frames()]);
        check(name, "the other mod still runs", /Running/.test(status(await report(), "coords_hud") ?? ""));
      }

      if (name === "grow") {
        await command("grow");
        const crashed = await until("grow to be refused", async () => /Failed/.test(status(await report(), "test_guest") ?? ""), 15000).catch(() => null);
        check(name, "a 1 GiB allocation crashed only the mod", !!crashed, await report());
        const before = await frames();
        await sleep(1000);
        check(name, "frames kept advancing", (await frames()) > before + 5);
      }

      if (name === "perf") {
        ticksMs = [];
        await until("1000 mod ticks", async () => {
          await report();
          return ticksMs.length >= 1000;
        }, 300000);
        const s = ticksMs.slice(0, 1000).sort((a, b) => a - b);
        const mean = s.reduce((a, b) => a + b, 0) / s.length;
        out.tick_ms = { n: s.length, mean, p50: s[500], p95: s[950], max: s[s.length - 1], budget_ms: 50 };
        check(name, "coords-hud tick well inside the 50 ms budget", s[950] < 50, out.tick_ms);
      }
      const bad = consoleLines.filter((l) => /panicked|RuntimeError|unreachable/.test(l));
      check(name, "no panic in the console", bad.length === 0, bad.slice(0, 3));
    } catch (error) {
      check(name, "scenario ran", false, String(error.message ?? error));
      if (shots) writeFileSync(join(shots, `mods-${name}-fail.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
      out.console = consoleLines.slice(-15);
    }
  }
  console.log(JSON.stringify({ results, failures }, null, 2));
  code = failures.length ? 1 : 0;
} catch (error) {
  console.error(error);
} finally {
  server.close();
  chrome.kill();
  await sleep(300);
  rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}
process.exit(code);
