#!/usr/bin/env node
// Browser smoke test for the WebGPU boot frame.
//
// Serves a built web directory (index.html, bootstrap.js, style.css, pkg/),
// opens it in a headless Chromium with WebGPU enabled, waits until the page
// reports frames presented through WebGPU, and saves a screenshot.
//
//   node web/tests/boot-screenshot.mjs <web-dir> <screenshot.png>
//
// Chromium: $HORIZON_CHROME, else Playwright's cached "Chrome for Testing".
// Uses only Node built-ins (Node 22+ for the global WebSocket).

import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync, existsSync } from "node:fs";
import { createServer } from "node:http";
import { homedir, tmpdir } from "node:os";
import { extname, join, normalize, resolve, sep } from "node:path";
import { killWithScript } from "./cdp.mjs";

const [webDir, screenshotPath] = process.argv.slice(2);
if (!webDir || !screenshotPath) {
  console.error("usage: boot-screenshot.mjs <web-dir> <screenshot.png>");
  process.exit(2);
}
const root = resolve(webDir);
const timeoutMs = Number(process.env.HORIZON_BOOT_TIMEOUT_MS ?? 30000);
const minFrames = 30;

function findChrome() {
  if (process.env.HORIZON_CHROME) return process.env.HORIZON_CHROME;
  const cache = join(homedir(), "Library/Caches/ms-playwright");
  const linuxCache = join(homedir(), ".cache/ms-playwright");
  for (const dir of [cache, linuxCache]) {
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

const types = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".json": "application/json",
};

const server = createServer((request, response) => {
  const url = new URL(request.url, "http://localhost");
  const path = normalize(join(root, url.pathname === "/" ? "index.html" : url.pathname));
  if (path !== root && !path.startsWith(root + sep)) {
    response.writeHead(403).end();
    return;
  }
  try {
    const body = readFileSync(path);
    response.writeHead(200, { "content-type": types[extname(path)] ?? "application/octet-stream" });
    response.end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
// HORIZON_URL: a page to open as it is (a single-file page from file://).
const pageUrl =
  process.env.HORIZON_URL ??
  `http://127.0.0.1:${server.address().port}/${process.env.HORIZON_QUERY ?? ""}`;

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
    // HORIZON_CHROME_FLAGS: more flags, such as software GL for a WebGL run on a headless machine.
    ...(process.env.HORIZON_CHROME_FLAGS ?? "").split(/\s+/).filter(Boolean),
    "about:blank",
  ],
  { stdio: ["ignore", "ignore", "pipe"] },
);
killWithScript(chrome);

async function cleanup() {
  server.close();
  if (chrome.exitCode === null) {
    const exited = new Promise((ok) => chrome.once("exit", ok));
    chrome.kill();
    await exited;
  }
  // Chrome's helpers can still be flushing the profile for a moment.
  rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 });
}

const sleep = (ms) => new Promise((ok) => setTimeout(ok, ms));

try {
  // Chrome prints "DevTools listening on ws://..." once the port is open.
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
  const targets = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
  const page = targets.find((t) => t.type === "page");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((ok, fail) => {
    ws.onopen = ok;
    ws.onerror = fail;
  });
  let nextId = 1;
  const pending = new Map();
  const consoleLines = [];
  ws.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.id && pending.has(message.id)) {
      pending.get(message.id)(message);
      pending.delete(message.id);
    } else if (message.method === "Runtime.consoleAPICalled") {
      const line = message.params.args.map((a) => a.value ?? a.description).join(" ");
      consoleLines.push(line);
      // HORIZON_LIVE: lines as they come, for a page that never finishes.
      if (process.env.HORIZON_LIVE) console.error(line.split("\n")[0].slice(0, 300));
    } else if (message.method === "Log.entryAdded") {
      // WebGPU validation errors and warnings arrive here, not on the console.
      const { level, source, text } = message.params.entry;
      consoleLines.push(`browser ${level} (${source}): ${text}`);
    } else if (message.method === "Debugger.paused") {
      // HORIZON_STACK: where a hung page is, from the paused call frames.
      const frames = message.params.callFrames.map((f) => f.functionName || `(${f.location.lineNumber}:${f.location.columnNumber})`);
      consoleLines.push(`stack: ${frames.slice(0, 60).join(" < ")}`);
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

  await send("Runtime.enable");
  await send("Log.enable");
  await send("Page.enable");
  // A fixed 1280x720 CSS viewport at 1x, independent of the headless window.
  await send("Emulation.setDeviceMetricsOverride", {
    width: 1280,
    height: 720,
    deviceScaleFactor: 1,
    mobile: false,
  });
  // Whole stacks for panics: a Rust frame is often deeper than the default 10.
  await send("Page.addScriptToEvaluateOnNewDocument", { source: "Error.stackTraceLimit = 200;" });
  await send("Page.navigate", { url: pageUrl });

  const deadline = Date.now() + timeoutMs;
  let report = null;
  while (Date.now() < deadline) {
    const { result } = await send("Runtime.evaluate", {
      expression: "JSON.stringify(window.horizonBoot ?? null)",
      returnByValue: true,
    });
    report = JSON.parse(result.value ?? "null");
    const waitData = process.env.HORIZON_WAIT_GAMEDATA === "1";
    if (report?.state === "error") break;
    if (report?.state === "running" && report.frames >= minFrames && (!waitData || report.gameData)) break;
    await sleep(250);
  }
  // HORIZON_BEFORE: an async expression awaited before any clicks or keys, to wait for
  // something the page must reach first (such as joining a server).
  if (process.env.HORIZON_BEFORE && report?.state === "running") {
    await send("Runtime.evaluate", {
      expression: process.env.HORIZON_BEFORE,
      awaitPromise: true,
      returnByValue: true,
    });
  }
  // HORIZON_CLICKS="x,y;x,y": left clicks in CSS pixels after the start, each
  // followed by a pause, to exercise the screen's buttons.
  const clicks = (process.env.HORIZON_CLICKS ?? "")
    .split(";")
    .filter(Boolean)
    .map((pair) => pair.split(",").map(Number));
  if (report?.state === "running") {
    for (const [x, y] of clicks) {
      await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await sleep(100);
      for (const type of ["mousePressed", "mouseReleased"]) {
        await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      }
      await sleep(700);
    }
    // HORIZON_KEYS: keys after the clicks, separated by spaces; a single
    // character types itself, a longer token is a key name (Backspace,
    // Escape, Tab, Enter). "Backspace*9" repeats a key.
    const named = {
      Backspace: 8,
      Tab: 9,
      Enter: 13,
      Escape: 27,
    };
    const keys = (process.env.HORIZON_KEYS ?? "").split(" ").filter(Boolean);
    for (const token of keys) {
      const [name, times] = token.split("*");
      for (let i = 0; i < Number(times ?? 1); i++) {
        const single = [...name].length === 1;
        const code = single
          ? /[a-z]/i.test(name)
            ? `Key${name.toUpperCase()}`
            : /[0-9]/.test(name)
              ? `Digit${name}`
              : "Space"
          : name;
        const base = { key: name, code, windowsVirtualKeyCode: named[name] ?? name.toUpperCase().charCodeAt(0) };
        await send("Input.dispatchKeyEvent", { type: single ? "keyDown" : "rawKeyDown", ...base, ...(single ? { text: name } : {}) });
        await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
        await sleep(30);
      }
    }
    // HORIZON_HOLD="w:1500;look:100,0;Space:300;wait:500": steps after the keys. `click:x,y` clicks, `tap:Escape` presses a named key once, `name:ms`
    // holds a key down for that long, `look:dx,dy` turns the view by a mouse
    // movement (the page's horizonClient.look), `wait:ms` waits.
    for (const step of (process.env.HORIZON_HOLD ?? "").split(";").filter(Boolean)) {
      const [what, arg] = step.split(":");
      if (what === "wait") {
        await sleep(Number(arg));
      } else if (what === "click") {
        const [x, y] = arg.split(",").map(Number);
        await send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
        await sleep(100);
        for (const type of ["mousePressed", "mouseReleased"]) {
          await send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
        }
        await sleep(300);
      } else if (what === "tap") {
        const named = { Escape: 27, Enter: 13, Tab: 9, Backspace: 8 };
        const base = { key: arg, code: arg, windowsVirtualKeyCode: named[arg] ?? arg.toUpperCase().charCodeAt(0) };
        await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base });
        await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
        await sleep(300);
      } else if (what === "look") {
        const [dx, dy] = arg.split(",").map(Number);
        await send("Runtime.evaluate", { expression: `window.horizonClient.look(${dx}, ${dy})` });
      } else {
        const single = [...what].length === 1;
        const code = single ? (/[a-z]/i.test(what) ? `Key${what.toUpperCase()}` : "Space") : what;
        const base = { key: single ? what : " ", code, windowsVirtualKeyCode: single ? what.toUpperCase().charCodeAt(0) : 32 };
        await send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...base });
        await sleep(Number(arg));
        await send("Input.dispatchKeyEvent", { type: "keyUp", ...base });
      }
    }
    if (keys.length) await sleep(500);
    if (clicks.length || keys.length || process.env.HORIZON_HOLD) {
      const { result } = await send("Runtime.evaluate", {
        expression: "JSON.stringify(window.horizonBoot ?? null)",
        returnByValue: true,
      });
      const before = report.frames;
      report = JSON.parse(result.value ?? "null");
      // Still drawing after the clicks: a panic would have stopped the frames.
      if (report.frames <= before) report.state = "stalled after clicks";
    }
  }
  // HORIZON_AWAIT: an async expression the page awaits; its value, or the error it
  // throws, is printed as `await`.
  if (process.env.HORIZON_AWAIT) {
    const { result, exceptionDetails } = await send("Runtime.evaluate", {
      expression: process.env.HORIZON_AWAIT,
      awaitPromise: true,
      returnByValue: true,
    });
    consoleLines.push(
      `await: ${exceptionDetails ? `ERROR ${exceptionDetails.exception?.value ?? exceptionDetails.text}` : result.value}`,
    );
  }
  // HORIZON_EVAL: an expression evaluated in the page at the end, printed as `eval`.
  if (process.env.HORIZON_EVAL) {
    const { result } = await send("Runtime.evaluate", {
      expression: `String(${process.env.HORIZON_EVAL})`,
      returnByValue: true,
    });
    consoleLines.push(`eval: ${result.value}`);
  }
  if (process.env.HORIZON_STACK) {
    await send("Debugger.enable");
    await send("Debugger.pause");
    await sleep(3000);
    await send("Debugger.resume").catch(() => {});
  }
  const shot = await send("Page.captureScreenshot", { format: "png" });
  writeFileSync(screenshotPath, Buffer.from(shot.data, "base64"));
  console.log(JSON.stringify({ report, console: consoleLines, screenshot: screenshotPath }, null, 2));
  ws.close();
  if (report?.state !== "running" || report.frames < minFrames) {
    process.exitCode = 1;
  }
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  await cleanup();
}
