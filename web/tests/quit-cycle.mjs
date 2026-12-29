#!/usr/bin/env node
// Play -> Quit -> Play, three times in one page: each Play reaches the title screen,
// each Quit returns to the launcher with no reload, no canvas left behind, no
// audio contexts left open, no WebGPU or console errors, and memory that does not
// grow from cycle to cycle.
//
//   node web/tests/quit-cycle.mjs <web-dir | page.html> <shots-dir> [cycles]
// HORIZON_QUIT_CLICK="x,y": click this point on the title screen (Quit Game) in
// the last cycle instead of calling horizonClient.quit().
import { mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { openPage, sleep } from "./cdp.mjs";
const [target, shots, cyclesArg] = process.argv.slice(2);
if (!target || !shots) {
  console.error("usage: quit-cycle.mjs <web-dir | page.html> <shots-dir> [cycles]");
  process.exit(2);
}
mkdirSync(shots, { recursive: true });
const cycles = Number(cyclesArg ?? 3);
const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
};
const isFile = target.endsWith(".html");
const page = await openPage({
  width: 1280,
  height: 800,
  ...(isFile ? { url: pathToFileURL(resolve(target)).href } : { dir: target }),
});
const rss = [];
try {
  await page.until("window.horizonBoot?.launcher === 'ready'", 240000, 500);
  await page.evaluate("window.__marker = 'same-page'");
  console.log("launcher ready; memory", page.rssMb(), "MB");
  for (let cycle = 1; cycle <= cycles; cycle++) {
    await page.evaluate("document.querySelector('[data-action=play]').click()");
    await page.until("window.horizonBoot.state === 'running' && window.horizonBoot.frames >= 30", 120000, 250);
    await sleep(1500);
    const report = JSON.parse(await page.evaluate("JSON.stringify(window.horizonBoot)"));
    check(report.state === "running", `cycle ${cycle}: the game runs (${report.adapter}, ${report.frames} frames)`);
    check((await page.evaluate("document.querySelectorAll('canvas#horizon').length")) === 1, `cycle ${cycle}: one canvas`);
    await page.screenshot(`${shots}/cycle-${cycle}-title.png`);
    const click = process.env.HORIZON_QUIT_CLICK;
    if (click && cycle === cycles) {
      // HORIZON_QUIT_PRE: clicks (x,y;x,y) first, such as closing a screen.
      for (const point of [...(process.env.HORIZON_QUIT_PRE ?? "").split(";").filter(Boolean), click]) {
        const [x, y] = point.split(",").map(Number);
        await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
        await sleep(150);
        for (const type of ["mousePressed", "mouseReleased"]) {
          await page.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
        }
        await sleep(900);
      }
    } else {
      await page.evaluate("window.horizonClient.quit()");
    }
    await page.until("window.horizonBoot.launcher === 'ready' && document.querySelector('#launcher') && !document.querySelector('#launcher').hidden", 30000, 100);
    await sleep(500);
    check((await page.evaluate("document.querySelectorAll('canvas#horizon').length")) === 0, `cycle ${cycle}: canvas removed after Quit`);
    check((await page.evaluate("(globalThis.horizonAudioContexts ?? []).length")) === 0, `cycle ${cycle}: no audio context left`);
    check((await page.evaluate("window.__marker")) === "same-page", `cycle ${cycle}: same page (no reload)`);
    check((await page.evaluate("window.horizonClient === undefined")), `cycle ${cycle}: the game is dropped`);
    await page.screenshot(`${shots}/cycle-${cycle}-launcher.png`);
    await page.send("HeapProfiler.collectGarbage").catch(() => {});
    await sleep(1500);
    rss.push(page.rssMb());
    console.log(`cycle ${cycle} done; browser memory ${rss.at(-1)} MB`);
  }
  check(page.navigations() <= 1, `no page reload (${page.navigations()} navigation)`);
  const bad = page.lines.filter(
    (l) => /exception|browser-error/.test(l.kind) || (l.kind === "error" && !/favicon/.test(l.text)) || /validation|GPUDevice|device (was )?lost/i.test(l.text),
  );
  check(bad.length === 0, `no console/GPU errors ${bad.length ? JSON.stringify(bad.slice(0, 5)) : ""}`);
  const growth = rss.length > 1 ? (rss.at(-1) - rss[0]) / rss[0] : 0;
  check(growth < 0.25, `memory after cycle ${rss.length} within 25% of cycle 1 (${rss.join(" -> ")} MB, ${(growth * 100).toFixed(1)}%)`);
  console.log("console lines:", page.lines.length);
} catch (error) {
  console.error(error);
  failures.push(String(error));
  await page.screenshot(`${shots}/failure.png`).catch(() => {});
  console.log(JSON.stringify(page.lines.slice(-25), null, 1));
} finally {
  await page.close();
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : "\nall checks passed");
process.exit(failures.length ? 1 : 0);
