#!/usr/bin/env node
// The browser smoke test: the built page signs in with the localhost preview name, creates a world, saves and quits,
// reloads, and opens the world again. It fails on any panic, page error or console error.
//
//   node web/tests/smoke.mjs <web-client.html> [--boot-only] [--browser chromium|firefox|webkit]
//                            [--port N] [--profile DIR] [--shots DIR]
//
// The full run needs a page with the game data (web/build-single.py without --no-data) and downloads the game from
// Mojang into the browser profile (--profile keeps it between runs). --boot-only needs neither: it loads the page,
// signs in and reloads, so it runs on a --no-data page in CI. Playwright: require("playwright") (NODE_PATH).
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { parseArgs } from "node:util";

const { values: args, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    "boot-only": { type: "boolean", default: false },
    browser: { type: "string", default: "chromium" },
    port: { type: "string", default: "0" },
    profile: { type: "string" },
    shots: { type: "string" },
  },
});
if (positionals.length !== 1) {
  console.error("usage: smoke.mjs <web-client.html> [--boot-only] [--browser B] [--port N] [--profile DIR] [--shots DIR]");
  process.exit(2);
}
const playwright = createRequire(import.meta.url)("playwright");

// Where the game's buttons are on a 1280x800 canvas. A layout change upstream makes a step time out, with a screenshot.
const VIEW = { width: 1280, height: 800 };
const BUTTON = {
  welcomeContinue: [638, 748], // the first run's accessibility screen
  singleplayer: [638, 371],
  createWorld: [402, 749], // Create World's "Create New World"
  saveAndQuit: [640, 555], // the game menu's "Save and Quit to Title"
  firstWorld: [640, 205], // the world list's first row
  playSelected: [402, 674], // "Play Selected World"
};
const MINUTE = 60_000;

// A first run asks Mojang for thousands of files, and now and then one fails: that is not the page breaking.
async function download(hash) {
  for (let attempt = 1; ; attempt++) {
    try {
      const upstream = await fetch(`https://resources.download.minecraft.net/${hash}`);
      if (upstream.status < 500 || attempt === 5) return { status: upstream.status, body: Buffer.from(await upstream.arrayBuffer()) };
    } catch (error) {
      if (attempt === 5) {
        console.error(`smoke: Mojang download of ${hash} failed: ${error.cause?.code ?? error.message}`);
        return { status: 502 };
      }
    }
    await new Promise((done) => setTimeout(done, attempt * 1000));
  }
}

const page_ = readFileSync(positionals[0]);
const server = createServer(async (request, response) => {
  const asset = /^\/mojang-assets\/([0-9a-f]{2}\/[0-9a-f]{40})$/.exec(request.url);
  if (asset) {
    const { status, body } = await download(asset[1]);
    return response.writeHead(status).end(body);
  }
  const path = request.url.split("?")[0];
  if (path === "/favicon.ico") return response.writeHead(204).end();
  if (path !== "/") return response.writeHead(404).end();
  response.writeHead(200, { "content-type": "text/html", "cache-control": "no-store" }).end(page_);
});
await new Promise((ok) => server.listen(Number(args.port), "127.0.0.1", ok));
// `localhost`: the preview sign-in is only offered there. `debug=1`: window.horizonDebug(), the game's own report.
// SMOKE_URL: a page that is served already (a deployment run locally), instead of the file.
const url = process.env.SMOKE_URL || `http://localhost:${server.address().port}/?debug=1`;

const profile = args.profile ?? mkdtempSync(join(tmpdir(), "horizon-smoke-"));
const shots = args.shots ?? mkdtempSync(join(tmpdir(), "horizon-smoke-shots-"));
mkdirSync(shots, { recursive: true });
const options = { headless: true, viewport: VIEW };
if (args.browser === "chromium") {
  Object.assign(options, { channel: "chromium", args: ["--enable-unsafe-webgpu", "--enable-features=Vulkan", "--use-angle=vulkan", "--ignore-gpu-blocklist"] });
} else if (args.browser === "firefox") {
  options.firefoxUserPrefs = { "webgl.force-enabled": true, "dom.webgpu.enabled": true };
}
if (process.env.HORIZON_CHROME && args.browser === "chromium") options.executablePath = process.env.HORIZON_CHROME;
const context = await playwright[args.browser].launchPersistentContext(profile, options);
const page = context.pages()[0] ?? (await context.newPage());

const errors = [];
const log = [];
page.on("console", (message) => {
  const where = message.location()?.url ?? "";
  const text = `${message.type()} ${message.text()}${message.type() === "error" && where ? ` (${where.slice(0, 200)})` : ""}`;
  log.push(text);
  // A download the browser dropped, which the page asks for again (it says so itself if it gives up).
  if (/^Failed to load resource: net::ERR_/.test(message.text()) && /\/mojang-assets\/|mojang\.com|minecraft\.net/.test(where)) return;
  // A world that could not be saved is only a warning in the page.
  if (message.type() === "error" || /panic|could not save/i.test(message.text())) errors.push(text.slice(0, 4000));
});
page.on("pageerror", (error) => errors.push(`pageerror ${String(error.stack ?? error).slice(0, 4000)}`));
page.on("crash", () => errors.push("the page crashed"));

let step = "start";
const say = (text) => console.log(`smoke: ${(step = text)}`);
const pause = (ms) => page.waitForTimeout(ms);
const stopOnError = () => {
  if (errors.length) throw new Error("the page reported an error");
};
async function until(what, check, limit) {
  for (const end = Date.now() + limit; Date.now() < end; await pause(500)) {
    stopOnError();
    const value = await check();
    if (value) return value;
  }
  throw new Error(`timed out waiting for ${what}`);
}
const boot = () => page.evaluate(() => ({ ...window.horizonBoot, text: (document.body.innerText.match(/(crashed|loading the game:|could not)[^]{0,300}/) ?? [""])[0] }));
const game = () => page.evaluate(() => (window.horizonDebug ? JSON.parse(window.horizonDebug() || "null") : null));
async function shot(name) {
  // A WebGPU canvas is blank in a headless screenshot; read the canvas itself, in the frame that draws it.
  const data = await page.evaluate(() => new Promise((done) => {
    const canvas = document.querySelector("canvas#horizon");
    if (!canvas) return done(null);
    requestAnimationFrame(() => done(canvas.toDataURL()));
    setTimeout(() => done(null), 5000);
  })).catch(() => null);
  if (data?.length > 100) writeFileSync(join(shots, `${name}.png`), Buffer.from(data.split(",")[1], "base64"));
  else await page.screenshot({ path: join(shots, `${name}.png`) }).catch(() => {});
}
async function click(button, wait = 2000) {
  await page.mouse.move(...BUTTON[button]);
  await pause(200);
  await page.mouse.click(...BUTTON[button], { delay: 100 });
  await pause(wait);
  stopOnError();
}
const launcherReady = () => until("the launcher", async () => (await boot()).launcher === "ready", 2 * MINUTE);

async function signIn() {
  await launcherReady();
  await pause(2000);
  await page.evaluate(() => {
    [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Login with Microsoft" && b.offsetParent)?.click();
    const name = document.querySelector('input[aria-label="Player name"]');
    if (name) {
      name.value = "Tester";
      name.form.requestSubmit();
    }
  });
  await until("the preview sign-in", () => page.evaluate(() => ![...document.querySelectorAll("dialog[open] input[aria-label='Player name']")].length), MINUTE);
  await pause(2000);
}
const press = () => page.evaluate(() => document.querySelector("[data-action=play]")?.click());
async function play() {
  await press();
  // The first Play downloads the game from Mojang, then asks for Play again.
  await until("the game to draw", async () => {
    const state = await boot();
    if (state.text) throw new Error(state.text.replace(/\s+/g, " "));
    if (state.launcher === "ready" && !state.plays) await press();
    return state.frames > 30;
  }, 15 * MINUTE);
  await pause(5000);
  stopOnError();
}
const playing = () => until("the world", async () => {
  const state = await game();
  return state?.context === 0 && state.position ? state : null;
}, 5 * MINUTE);
const savedFiles = () => page.evaluate(() => new Promise((done, fail) => {
  const open = indexedDB.open("voltan-worlds", 1);
  open.onupgradeneeded = () => open.result.createObjectStore("files", { keyPath: "path" });
  open.onerror = () => fail(open.error);
  open.onsuccess = () => {
    const keys = open.result.transaction("files").objectStore("files").getAllKeys();
    keys.onsuccess = () => done(keys.result);
  };
}));

async function bootOnly() {
  say("load the page and sign in");
  await page.goto(url);
  await signIn();
  say("reload");
  await page.reload();
  await launcherReady();
  await pause(3000);
  stopOnError();
}

async function full() {
  say("load the page and sign in");
  await page.goto(url);
  await signIn();
  // A kept --profile keeps the download; an earlier run's world would change which screens come up.
  await page.evaluate(() => new Promise((done) => {
    const request = indexedDB.deleteDatabase("voltan-worlds");
    request.onsuccess = request.onerror = done;
  }));
  await page.reload();
  await signIn();
  say("start the game (the first run downloads it from Mojang)");
  await play();
  await shot("1-title");

  say("create a world");
  await click("welcomeContinue");
  await click("singleplayer", 5000);
  await shot("2-create");
  await click("createWorld");
  await playing();
  await pause(10_000);
  // Something only the player's saved data can bring back.
  await page.keyboard.press("Digit5", { delay: 100 });
  await pause(2000);
  const before = await game();
  if (before.selected !== 4) throw new Error(`the hotbar did not change: ${JSON.stringify(before)}`);
  await shot("3-world");

  say("save and quit");
  await page.keyboard.press("Escape", { delay: 100 });
  await pause(2000);
  await shot("4-menu");
  await click("saveAndQuit", 3000);
  await until("the title screen", async () => (await game())?.context === 3, 2 * MINUTE);
  await until("the world in the browser's storage", async () => {
    const files = await savedFiles();
    return files.some((f) => f.endsWith("/level.dat")) && files.some((f) => f.endsWith(".mca") || f.endsWith(".linear"));
  }, MINUTE);
  // The page writes the game's changes every two seconds.
  await pause(5000);
  const files = await savedFiles();
  console.log(`smoke: ${files.length} files saved`);

  say("reload");
  await page.reload();
  await signIn();
  say("open the world again");
  await play();
  await click("singleplayer", 5000);
  await shot("5-worlds");
  await click("firstWorld", 1000);
  await click("playSelected", 1000);
  await playing();
  // Long enough for the terrain to load, and for a world that opens and then fails to show it.
  await pause(15_000);
  const after = await playing();
  await shot("6-reopened");
  const moved = Math.hypot(after.position[0] - before.position[0], after.position[2] - before.position[2]);
  if (after.selected !== 4 || moved > 2) {
    throw new Error(`the saved player did not come back: before ${JSON.stringify(before)}, after ${JSON.stringify(after)}`);
  }
}

let failure = null;
try {
  await (args["boot-only"] ? bootOnly() : full());
  await pause(2000);
  stopOnError();
} catch (error) {
  failure = `at "${step}": ${error.message}`;
  await shot("failed");
  writeFileSync(join(shots, "console.log"), log.join("\n"));
  console.error(`smoke: ${failure}\n${[...new Set(errors)].slice(0, 10).join("\n")}\nsmoke: screenshots and console in ${shots}`);
} finally {
  await context.close().catch(() => {});
  server.close();
  if (!args.profile) rmSync(profile, { recursive: true, force: true });
}
if (!failure) console.log(`smoke: passed (${args["boot-only"] ? "boot only" : "create, save, reload, reopen"}); screenshots in ${shots}`);
process.exit(failure ? 1 : 0);
