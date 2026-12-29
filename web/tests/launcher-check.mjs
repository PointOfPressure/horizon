#!/usr/bin/env node
// Layout check of the launcher at phone, tablet and desktop sizes: no horizontal
// scroll, the tab bar on narrow screens, every page reachable, touch targets of at
// least 44x44 CSS pixels on narrow screens. Saves a screenshot of every page.
//
//   node web/tests/launcher-check.mjs <web-dir | page.html> <shots-dir>
import { mkdirSync } from "node:fs";
import { openPage } from "./cdp.mjs";
const [target, shots] = process.argv.slice(2);
if (!target || !shots) {
  console.error("usage: launcher-check.mjs <web-dir | page.html> <shots-dir>");
  process.exit(2);
}
mkdirSync(shots, { recursive: true });
const sizes = [
  { name: "390x844", width: 390, height: 844, mobile: true, dpr: 3, touch: true },
  { name: "768x1024", width: 768, height: 1024, mobile: false, dpr: 2, touch: false },
  { name: "1280x800", width: 1280, height: 800, mobile: false, dpr: 1, touch: false },
];
const pages = ["play", "profile", "servers", "packs", "settings"];
const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
};
for (const size of sizes) {
  // A single-file page is served over http as well: a page from file:// cannot sign in or fetch from Mojang.
  const page = await openPage({ ...size, dir: target });
  try {
    await page.until("document.querySelector('#nav') !== null && document.querySelector('[data-page=play]') !== null", 60000);
    for (const id of pages) {
      await page.evaluate(`document.querySelector('[data-page="${id}"]').click()`);
      await page.until(`document.querySelector('#page').dataset.page === '${id}'`, 5000);
      if (id === "packs") await page.until("document.querySelector('[role=tabpanel] p') !== null", 5000);
      await new Promise((ok) => setTimeout(ok, 700));
      const metrics = JSON.parse(
        await page.evaluate(`JSON.stringify((() => {
          const root = document.documentElement;
          const nav = document.querySelector('#nav').getBoundingClientRect();
          const small = [...document.querySelectorAll('#launcher a, #launcher button, #launcher select, #launcher input[type=text], #launcher .switch, #launcher .segmented span')]
            .filter((e) => e.offsetParent !== null || getComputedStyle(e).position === 'fixed')
            .map((e) => ({ tag: e.tagName, text: (e.textContent || e.getAttribute('aria-label') || '').trim().slice(0, 24), r: e.getBoundingClientRect() }))
            .filter((x) => x.r.width > 1 && (x.r.width < 43.5 || x.r.height < 43.5))
            .map((x) => x.tag + ':' + x.text + ' ' + Math.round(x.r.width) + 'x' + Math.round(x.r.height));
          const play = document.querySelector('[data-action=play]');
          return {
            scrollW: root.scrollWidth, innerW: innerWidth, bodyScrollW: document.body.scrollWidth,
            navTop: nav.top, navBottom: nav.bottom, navLeft: nav.left, navW: nav.width, innerH: innerHeight,
            navPos: getComputedStyle(document.querySelector('#nav')).position,
            small,
            // Play is the right end of the dock (the profile is the rest of it), and the dock spans the page.
            dock: (() => { const dock = document.querySelector('.dock'); if (!play || !dock) return null; const d = dock.getBoundingClientRect(), p = play.getBoundingClientRect(), box = document.querySelector('#page'), cs = getComputedStyle(box); return { width: d.width, pageW: box.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight), gapRight: d.right - p.right, gapTop: p.top - d.top, gapBottom: d.bottom - p.bottom }; })(),
            labels: [...document.querySelectorAll('#nav a')].map((a) => a.textContent.trim()),
          };
        })())`),
      );
      check(metrics.scrollW <= metrics.innerW && metrics.bodyScrollW <= metrics.innerW, `${size.name} ${id}: no horizontal scroll (${metrics.scrollW}/${metrics.innerW})`);
      if (size.width < 600) {
        check(metrics.navPos === "fixed" && Math.abs(metrics.navBottom - metrics.innerH) < 2 && metrics.navW >= metrics.innerW - 1, `${size.name} ${id}: tab bar fixed at the bottom`);
        check(metrics.small.length === 0, `${size.name} ${id}: touch targets >= 44x44 ${metrics.small.length ? JSON.stringify(metrics.small) : ""}`);
        // The dock's border is 2px on each side.
        if (id === "play") check(metrics.dock !== null && metrics.dock.width >= metrics.dock.pageW - 2 && [metrics.dock.gapRight, metrics.dock.gapTop, metrics.dock.gapBottom].every((gap) => gap <= 4), `${size.name}: the dock spans the page and Play fills its end of it ${JSON.stringify(metrics.dock)}`);
      } else {
        check(metrics.navLeft === 0, `${size.name} ${id}: side bar on the left (${Math.round(metrics.navW)}px wide)`);
      }
      if (id === "play") check(JSON.stringify(metrics.labels) === JSON.stringify(["Play", "Profile", "Servers", "Packs", "Settings"]), `${size.name}: the five pages are in the navigation`);
      await page.screenshot(`${shots}/${size.name}-${id}.png`);
    }
  } finally {
    // No relay runs beside this test, so the browser logs each server ping as a refused connection.
    const errors = page.lines.filter((l) => /exception|browser-error/.test(l.kind) && !/WebSocket connection to 'ws:\/\/127\.0\.0\.1:25580\/.*ERR_CONNECTION_REFUSED/.test(l.text));
    check(errors.length === 0, `${size.name}: no page errors ${errors.length ? JSON.stringify(errors.slice(0, 3)) : ""}`);
    await page.close();
  }
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : "\nall checks passed");
process.exit(failures.length ? 1 : 0);
