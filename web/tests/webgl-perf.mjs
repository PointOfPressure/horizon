// Frame rate of a built page on WebGL, in a world, at a phone's pixel ratio.
//
//   node web/tests/webgl-perf.mjs <page.html> [seconds] [dpr]
//
// Creates a world from the title screen (Create World's random seed, so run each build
// twice and compare the spread), waits for the chunks around the player to load, holds
// still, counts the frames the page drew in `seconds` and prints frames per second and
// the mean frame time. Headless Chrome's WebGL is SwiftShader, a CPU renderer: compare
// two builds with this, don't read the number as a phone's.
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";
import { openPage, sleep } from "./cdp.mjs";

const [target, secondsArg = "15", dprArg = "3"] = process.argv.slice(2);
if (!target) {
  console.error("usage: webgl-perf.mjs <page.html> [seconds] [dpr]");
  process.exit(2);
}
const seconds = Number(secondsArg);
const size = { width: 844, height: 390, dpr: Number(dprArg) };
const page = await openPage({
  url: `${pathToFileURL(resolve(target)).href}?debug=1&renderer=webgl${process.env.PERF_SPIKES ? `&spikes=${process.env.PERF_SPIKES}` : ""}`,
  width: size.width,
  height: size.height,
  dpr: size.dpr,
  mobile: true,
  touch: true,
});
try {
  await page.until("window.horizonBoot?.launcher === 'ready'", 240000, 500);
  await page.evaluate(
    "localStorage.setItem('horizon.launcher.settings', JSON.stringify({ touch: 'on', renderer: 'webgl' }))",
  );
  await page.evaluate("document.querySelector('[data-action=play]').click()");
  await page.until("window.horizonBoot.state === 'running' && window.horizonBoot.frames >= 30", 120000, 250);
  await sleep(1500);
  const say = (what) => process.env.PERF_SHOTS && console.error(`${new Date().toISOString().slice(11, 19)} ${what}`);
  say("game running");
  if (process.env.PERF_SHOTS) await page.screenshot(`${process.env.PERF_SHOTS}/title.png`);
  // Title -> Singleplayer -> Create New World (the GUI positions touch-check uses).
  let k = 1;
  while (size.width / (k + 1) >= 320 && size.height / (k + 1) >= 240) k += 1;
  // A tap (the menus take touches as clicks; the page's own mouse path needs focus).
  const click = async (x, y) => {
    await page.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y, id: 1 }] });
    await sleep(120);
    await page.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    await sleep(1500);
  };
  await click(size.width / 2, (Math.floor(size.height / k / 4) + 48 + 10) * k);
  if (process.env.PERF_SHOTS) await page.screenshot(`${process.env.PERF_SHOTS}/create.png`);
  await click(size.width / 2 - 80 * k, size.height - 18 * k);
  if (process.env.PERF_SHOTS) await page.screenshot(`${process.env.PERF_SHOTS}/after-create.png`);
  await page.until(
    "(() => { try { const d = JSON.parse(window.horizonDebug()); return d.screen === 'playing' && d.position; } catch { return false; } })()",
    120000,
    500,
  );
  // Let the chunks around the player load and mesh before counting.
  await sleep(Number(process.env.PERF_SETTLE_MS ?? 20000));
  const backend = await page.evaluate("window.horizonBoot.backend ?? window.horizonBoot.renderer ?? ''");
  const start = await page.evaluate("window.horizonBoot.frames");
  const t0 = Date.now();
  await sleep(seconds * 1000);
  const frames = (await page.evaluate("window.horizonBoot.frames")) - start;
  if (process.env.PERF_SHOTS) await page.screenshot(`${process.env.PERF_SHOTS}/world.png`);
  const elapsed = (Date.now() - t0) / 1000;
  const fps = frames / elapsed;
  console.log(
    JSON.stringify({ page: target, backend, dpr: size.dpr, frames, seconds: elapsed, fps: +fps.toFixed(2), frameMs: +(1000 / fps).toFixed(1) }),
  );
  // PERF_SPIKES=MS: the game's "slow frame" lines (?spikes=MS) of the counted
  // frames, summed per span: where the frame time goes.
  if (process.env.PERF_SPIKES) {
    const slow = page.lines.map((l) => l.text).filter((t) => t.includes("slow frame")).slice(-200);
    const sums = new Map();
    let total = 0;
    for (const line of slow) {
      const head = /slow frame ([\d.]+) ms/.exec(line);
      if (head) total += Number(head[1]);
      for (const [, name, ms] of line.matchAll(/([a-z_]+) ([\d.]+)(?:\/[\d.]+)?(?: ms)?/g)) {
        if (name === "frame" || name === "cpu" || name === "ticks") continue;
        sums.set(name, (sums.get(name) ?? 0) + Number(ms));
      }
    }
    const per = (ms) => +(ms / Math.max(1, slow.length)).toFixed(1);
    console.log(`slow frames: ${slow.length}, mean ${per(total)} ms; mean ms per span:`);
    for (const [name, ms] of [...sums].sort((a, b) => b[1] - a[1]).slice(0, 16)) console.log(`  ${name.padEnd(24)} ${per(ms)}`);
    if (slow[0]) console.log(`example: ${slow.at(-1).slice(0, 400)}`);
  }
} finally {
  await page.close();
}
