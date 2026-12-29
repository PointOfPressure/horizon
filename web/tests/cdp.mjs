// A tiny Chrome DevTools Protocol driver for the launcher tests: serves a web
// directory or a single-file page, with the pass-through for Mojang's asset host (or opens a URL as it is), opens a headless Chromium with WebGPU, and
// gives `send`, `evaluate`, `screenshot` and the console lines. Node built-ins only
// (Node 22+ for the global WebSocket). Chromium: $HORIZON_CHROME, else Playwright's
// cached "Chrome for Testing".
import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { constants, homedir, tmpdir } from "node:os";
import { extname, join, normalize, resolve, sep } from "node:path";
import { mojangAssetsHandle } from "../mojang-assets-worker.js";
export const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));
// The browser must not outlive the script: a test stopped by a timeout or Ctrl+C left a headless
// Chrome drawing on the GPU for hours. SIGKILL of the script itself still leaves one.
export function killWithScript(child) {
  const kill = () => child.kill("SIGKILL");
  process.on("exit", kill);
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
    process.once(signal, () => process.exit(128 + constants.signals[signal]));
  }
}
export function findChrome() {
  if (process.env.HORIZON_CHROME) return process.env.HORIZON_CHROME;
  for (const dir of [join(homedir(), "Library/Caches/ms-playwright"), join(homedir(), ".cache/ms-playwright")]) {
    if (!existsSync(dir)) continue;
    for (const entry of readdirSync(dir).filter((e) => /^chromium-\d+$/.test(e)).sort().reverse()) {
      for (const candidate of [
        "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
        "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
        "chrome-linux/chrome",
        "chrome-linux64/chrome",
      ]) {
        const path = join(dir, entry, candidate);
        if (existsSync(path)) return path;
      }
    }
  }
  throw new Error("no Chromium found; set HORIZON_CHROME");
}
const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json",
};
function serve(root) {
  const single = statSync(root).isFile();
  const server = createServer(async (request, response) => {
    const url = new URL(request.url, "http://localhost");
    if (url.pathname.startsWith("/mojang-assets/")) {
      const answer = await mojangAssetsHandle(new Request(`http://pass-through${url.pathname}`, { method: request.method }));
      const body = await answer.arrayBuffer().catch(() => null);
      response.writeHead(body ? answer.status : 502, { "content-type": "application/octet-stream", "cache-control": "no-store" });
      return response.end(body ? Buffer.from(body) : "");
    }
    if (single && url.pathname !== "/") return response.writeHead(404).end();
    const path = single ? root : normalize(join(root, url.pathname === "/" ? "index.html" : url.pathname));
    if (path !== root && !path.startsWith(root + sep)) return response.writeHead(403).end();
    try {
      response.writeHead(200, {
        "content-type": types[extname(path)] ?? "application/octet-stream",
        "cache-control": "no-store",
      });
      response.end(readFileSync(path));
    } catch {
      response.writeHead(404).end();
    }
  });
  return new Promise((ok) => server.listen(0, "127.0.0.1", () => ok(server)));
}
// options: { dir | url, query, width, height, mobile, dpr, touch }
export async function openPage(options) {
  let server = null;
  let pageUrl = options.url;
  if (!pageUrl) {
    server = await serve(resolve(options.dir));
    pageUrl = `http://127.0.0.1:${server.address().port}/${options.query ?? ""}`;
  }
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
      "--allow-file-access-from-files",
      "--window-size=1280,800",
      // docs/browser-building.md: a GPU or software GL for headless machines.
      ...(process.env.HORIZON_CHROME_FLAGS ?? "").split(" ").filter(Boolean),
      "about:blank",
    ],
    { stdio: ["ignore", "ignore", "pipe"] },
  );
  killWithScript(chrome);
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
    chrome.on("exit", (code) => fail(new Error(`Chrome exited (${code}):\n${log}`)));
  });
  const port = new URL(browserWs).port;
  // The first page can be listed a moment after the browser's own address is.
  let target = null;
  for (let tries = 0; !target && tries < 50; tries++) {
    target = (await (await fetch(`http://127.0.0.1:${port}/json/list`)).json()).find((t) => t.type === "page");
    if (!target) await sleep(200);
  }
  if (!target) throw new Error("Chrome opened no page");
  const ws = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, fail) => ((ws.onopen = ok), (ws.onerror = fail)));
  let nextId = 1;
  const pending = new Map();
  const lines = [];
  ws.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && pending.has(message.id)) {
      pending.get(message.id)(message);
      pending.delete(message.id);
    } else if (message.method === "Runtime.consoleAPICalled") {
      const text = message.params.args.map((a) => a.value ?? a.description).join(" ");
      lines.push({ kind: message.params.type, text });
    } else if (message.method === "Log.entryAdded") {
      const { level, source, text } = message.params.entry;
      lines.push({ kind: `browser-${level}`, text: `(${source}) ${text}` });
    } else if (message.method === "Runtime.exceptionThrown") {
      lines.push({ kind: "exception", text: String(message.params.exceptionDetails.exception?.description) });
    }
  };
  const send = (method, params = {}) =>
    new Promise((ok, fail) => {
      const id = nextId++;
      pending.set(id, (m) => (m.error ? fail(new Error(`${method}: ${m.error.message}`)) : ok(m.result)));
      ws.send(JSON.stringify({ id, method, params }));
    });
  await send("Runtime.enable");
  await send("Log.enable");
  await send("Page.enable");
  await send("Emulation.setDeviceMetricsOverride", {
    width: options.width ?? 1280,
    height: options.height ?? 800,
    deviceScaleFactor: options.dpr ?? 1,
    mobile: Boolean(options.mobile),
  });
  if (options.touch) await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 5 });
  await send("Page.addScriptToEvaluateOnNewDocument", { source: "Error.stackTraceLimit = 200;" });
  // HORIZON_TEST_BLIND_POINTERS=1: touch pointer events report 0,0, as Brave on Android
  // does; their Touch Events keep the real positions.
  if (process.env.HORIZON_TEST_BLIND_POINTERS === "1") {
    await send("Page.addScriptToEvaluateOnNewDocument", {
      source: `for (const key of ["clientX", "clientY", "pageX", "pageY", "screenX", "screenY", "x", "y", "offsetX", "offsetY"]) {
        const d = Object.getOwnPropertyDescriptor(MouseEvent.prototype, key);
        if (!d) continue;
        Object.defineProperty(MouseEvent.prototype, key, {
          configurable: true,
          get() { return this instanceof PointerEvent && this.pointerType === "touch" ? 0 : d.get.call(this); },
        });
      }`,
    });
  }
  await send("Page.navigate", { url: pageUrl });
  const evaluate = async (expression, awaitPromise = false) => {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  };
  // Page navigations since the first: a reload shows up here.
  let navigations = 0;
  ws.addEventListener("message", ({ data }) => {
    const message = JSON.parse(data);
    if (message.method === "Page.frameNavigated" && !message.params.frame.parentId) navigations += 1;
  });
  return {
    send,
    evaluate,
    lines,
    // Every protocol event as it arrives, `fn(method, params)`: for a test that watches the network.
    onEvent(fn) {
      ws.addEventListener("message", ({ data }) => {
        const message = JSON.parse(data);
        if (message.method) fn(message.method, message.params);
      });
    },
    navigations: () => navigations,
    // Resident memory of this browser's processes in MB (renderers hold the wasm memory).
    rssMb() {
      const out = execFileSync("ps", ["-axo", "rss=,command="], { encoding: "utf8" });
      let kb = 0;
      for (const line of out.split("\n")) {
        if (line.includes(profile)) kb += Number(line.trim().split(/\s+/)[0]) || 0;
      }
      return Math.round(kb / 1024);
    },
    url: pageUrl,
    async until(expression, timeoutMs = 30000, every = 200) {
      const deadline = Date.now() + timeoutMs;
      for (;;) {
        const value = await evaluate(expression).catch(() => null);
        if (value) return value;
        if (Date.now() > deadline) throw new Error(`timed out waiting for: ${expression}`);
        await sleep(every);
      }
    },
    async screenshot(path) {
      const shot = await send("Page.captureScreenshot", { format: "png" });
      writeFileSync(path, Buffer.from(shot.data, "base64"));
    },
    async close() {
      ws.close();
      server?.close();
      if (chrome.exitCode === null) {
        const exited = new Promise((ok) => chrome.once("exit", ok));
        chrome.kill();
        await exited;
      }
      // Chrome's helpers can still be writing for a moment; a profile left in the temp folder harms nothing.
      try {
        rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
      } catch {}
    },
  };
}
