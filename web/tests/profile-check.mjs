#!/usr/bin/env node
// The launcher's Profile page: the preview sign-in the page opens on and the names it refuses,
// layout at phone, tablet and desktop sizes, refused skin pictures, and that a saved profile reaches
// the game on every Play (read from the game's own horizon-player.txt, which the page mirrors into
// localStorage), through Play -> Quit -> change -> Play. The Play part downloads the game from Mojang
// (network needed; the test's server is the pass-through).
//
//   node web/tests/profile-check.mjs <web-dir | page.html> <shots-dir>
import { deflateSync } from "node:zlib";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openPage, sleep } from "./cdp.mjs";

const [target, shots] = process.argv.slice(2);
if (!target || !shots) {
  console.error("usage: profile-check.mjs <web-dir | page.html> <shots-dir>");
  process.exit(2);
}
mkdirSync(shots, { recursive: true });
const scratch = mkdtempSync(join(tmpdir(), "horizon-profile-pngs-"));
const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
};

// ---- Test pictures -------------------------------------------------------------------
const crcTable = Array.from({ length: 256 }, (_, n) => {
  let c = n;
  for (let k = 0; k < 8; k += 1) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c >>> 0;
});
const crc = (bytes) => {
  let c = 0xffffffff;
  for (const b of bytes) c = crcTable[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
};
function chunk(type, data) {
  const body = Buffer.concat([Buffer.from(type), data]);
  const out = Buffer.alloc(8 + data.length + 4);
  out.writeUInt32BE(data.length, 0);
  body.copy(out, 4);
  out.writeUInt32BE(crc(body), 8 + data.length);
  return out;
}
function png(width, height, pixel) {
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(height, 4);
  header.set([8, 6, 0, 0, 0], 8);
  const raw = Buffer.alloc((width * 4 + 1) * height);
  for (let y = 0; y < height; y += 1) {
    for (let x = 0; x < width; x += 1) raw.set(pixel(x, y), y * (width * 4 + 1) + 1 + x * 4);
  }
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk("IHDR", header),
    chunk("IDAT", deflateSync(raw)),
    chunk("IEND", Buffer.alloc(0)),
  ]);
}
// A recognisable skin: the head green, the body blue, arms red, legs yellow.
const colour = (x, y) => {
  if (y < 16 && x < 32) return [60, 190, 70, 255];
  if (y >= 16 && y < 32 && x >= 16 && x < 40) return [50, 90, 220, 255];
  if (x >= 40 && y >= 16 && y < 32) return [220, 60, 60, 255];
  if (y >= 16 && y < 32) return [230, 200, 40, 255];
  if (y >= 48 && x >= 16 && x < 32) return [230, 200, 40, 255];
  if (y >= 48 && x >= 32) return [220, 60, 60, 255];
  return [0, 0, 0, 0];
};
const files = {
  skin: join(scratch, "skin-64x64.png"),
  skin32: join(scratch, "skin-64x32.png"),
  badSkin: join(scratch, "skin-63x64.png"),
  notPng: join(scratch, "not-a-png.png"),
};
writeFileSync(files.skin, png(64, 64, colour));
writeFileSync(files.skin32, png(64, 32, colour));
writeFileSync(files.badSkin, png(63, 64, colour));
writeFileSync(files.notPng, "GIF89a, not a picture");

const sizes = [
  { name: "390x844", width: 390, height: 844, mobile: true, dpr: 3, touch: true },
  { name: "768x1024", width: 768, height: 1024, mobile: false, dpr: 2, touch: false },
  { name: "1280x800", width: 1280, height: 800, mobile: false, dpr: 1, touch: false },
];
async function fileInput(page, selector, path) {
  const { root } = await page.send("DOM.getDocument", { depth: 1 });
  const { nodeId } = await page.send("DOM.querySelector", { nodeId: root.nodeId, selector });
  if (!nodeId) throw new Error(`no ${selector}`);
  await page.send("DOM.setFileInputFiles", { nodeId, files: [path] });
}
const text = (page, selector) =>
  page.evaluate(`document.querySelector(${JSON.stringify(selector)})?.textContent ?? null`);
const gameFile = async (page) =>
  page.evaluate(`(() => {
    const raw = localStorage.getItem('horizon.file:/horizon/horizon-player.txt');
    return raw === null ? null : atob(raw);
  })()`);
const stored = (page) => page.evaluate("localStorage.getItem('horizon.launcher.profile')");
// A new browser profile opens on the sign-in; this is the page's answer to it (no client ID, on localhost).
async function openSignIn(page) {
  await page.until("document.querySelector('dialog[open] button.primary') !== null", 120000);
  await page.evaluate("[...document.querySelectorAll('dialog[open] button')].find((b) => b.textContent === 'Login with Microsoft').click()");
}
// The preview sign-in dialog: fill the name and press Sign in.
const dialogSignIn = (page, value) =>
  page.evaluate(`(() => {
    const dialog = document.querySelector('dialog[open]');
    const input = dialog.querySelector('input[type=text]');
    input.value = ${JSON.stringify(value)};
    [...dialog.querySelectorAll('button')].find((b) => b.textContent === 'Sign in').click();
  })()`);
async function openProfile(page) {
  await page.evaluate("document.querySelector('[data-page=profile]').click()");
  await page.until("document.querySelector('#profile-skin-file') !== null", 10000);
}
async function savePage(page) {
  await page.evaluate("[...document.querySelectorAll('.save-overlay button')].find((b) => b.textContent === 'Save profile').click()");
  await sleep(500);
}

for (const size of sizes) {
  const page = await openPage({ ...size, dir: target });
  try {
    // The sign-in dialog refuses what Minecraft would (the preview stands in for Microsoft's profile name).
    await openSignIn(page);
    for (const value of ["", "ab", "two words", "SeventeenChars_xx", "Zoë"]) {
      await dialogSignIn(page, value);
      const message = await text(page, "dialog[open] [role=alert]:not([hidden])");
      check(/3 to 16/.test(message ?? ""), `${size.name}: name ${JSON.stringify(value)} refused: ${message}`);
    }
    await page.screenshot(`${shots}/profile-${size.name}-sign-in.png`);
    await dialogSignIn(page, "Ok_Name_1");
    await page.until("document.querySelector('dialog[open]') === null", 5000);
    await openProfile(page);
    await sleep(500);
    await page.screenshot(`${shots}/profile-${size.name}-default.png`);
    const metrics = JSON.parse(
      await page.evaluate(`JSON.stringify((() => {
        const small = [...document.querySelectorAll('#launcher a, #launcher button, #launcher select, #launcher input[type=text], #launcher .segmented span')]
          .filter((e) => e.offsetParent !== null)
          .map((e) => ({ tag: e.tagName, text: (e.textContent || e.getAttribute('aria-label') || '').trim().slice(0, 24), r: e.getBoundingClientRect() }))
          .filter((x) => x.r.width > 1 && (x.r.width < 43.5 || x.r.height < 43.5))
          .map((x) => x.tag + ':' + x.text + ' ' + Math.round(x.r.width) + 'x' + Math.round(x.r.height));
        return { scrollW: document.documentElement.scrollWidth, innerW: innerWidth, small,
          account: document.querySelector('.quick.active b')?.textContent ?? document.querySelector('.quick b')?.textContent ?? null,
          nameField: document.querySelector('#profile-mount input[type=text]') !== null };
      })())`),
    );
    check(metrics.scrollW <= metrics.innerW, `${size.name}: no horizontal scroll (${metrics.scrollW}/${metrics.innerW})`);
    if (size.mobile) check(metrics.small.length === 0, `${size.name}: touch targets >= 44x44 ${JSON.stringify(metrics.small)}`);
    check(metrics.account === "Ok_Name_1", `${size.name}: signed in, the page shows the account's name (${metrics.account})`);
    check(!metrics.nameField, `${size.name}: there is no name field: the name comes from the account`);
    check((await stored(page)) === null, `${size.name}: nothing is stored before Save`);

    // Refused pictures.
    await fileInput(page, "#profile-skin-file", files.badSkin);
    await sleep(400);
    let skinMessage = await text(page, "#profile-skin-error");
    check(/64×64.*63×64/.test(skinMessage ?? ""), `${size.name}: 63x64 skin refused: ${skinMessage}`);
    await fileInput(page, "#profile-skin-file", files.notPng);
    await sleep(400);
    skinMessage = await text(page, "#profile-skin-error");
    check(/not a PNG/.test(skinMessage ?? ""), `${size.name}: a non-PNG skin refused: ${skinMessage}`);
    check((await stored(page)) === null, `${size.name}: a refused picture is not stored`);
    await page.screenshot(`${shots}/profile-${size.name}-bad-pictures.png`);
    // A good 64x32 skin: worn by the 3D player (a blob URL on its faces) and kept by Save.
    await fileInput(page, "#profile-skin-file", files.skin32);
    await sleep(600);
    check(((await text(page, "#profile-skin-error")) ?? "") === "", `${size.name}: 64x32 skin accepted`);
    const worn = JSON.parse(await page.evaluate(`JSON.stringify((() => {
      const model = document.querySelector('.stage-view .sv-model');
      return { skin: /blob:/.test(getComputedStyle(model).getPropertyValue('--skin')), faces: model.querySelectorAll('.sv-face').length };
    })())`));
    check(worn.skin && worn.faces >= 36, `${size.name}: the 3D player wears the picked skin (${JSON.stringify(worn)})`);
    await page.screenshot(`${shots}/profile-${size.name}-custom-preview.png`);
    await savePage(page);
    const facts = JSON.parse((await stored(page)) ?? "null");
    check(facts?.name === "Ok_Name_1" && facts.skin === "custom", `${size.name}: the saved profile carries the account's name and the skin ${JSON.stringify(facts)}`);
  } catch (error) {
    console.error(error);
    failures.push(`${size.name}: ${error}`);
    await page.screenshot(`${shots}/failure-${size.name}.png`).catch(() => {});
    console.log(JSON.stringify(page.lines.slice(-15), null, 1));
  } finally {
    await page.close();
  }
}

// ---- A saved profile reaches the game on every Play (desktop size) ------------------
{
  const page = await openPage({ width: 1280, height: 800, dir: target });
  const play = async (label) => {
    await page.until("window.horizonBoot?.launcher === 'ready'", 240000, 500);
    await page.evaluate("document.querySelector('[data-page=play]').click()");
    await page.until("document.querySelector('[data-action=play]') && !document.querySelector('[data-action=play]').disabled", 10000);
    await page.evaluate("document.querySelector('[data-action=play]').click()");
    // The first Play downloads the whole game, sounds and music included.
    await page.until("window.horizonBoot.state === 'running' && window.horizonBoot.frames >= 30", 1500000, 1000);
    await sleep(1500);
    await page.screenshot(`${shots}/title-${label}.png`);
  };
  const quit = async () => {
    await page.evaluate("window.horizonClient.quit()");
    await page.until("window.horizonBoot.launcher === 'ready' && !document.querySelector('#launcher').hidden", 30000, 100);
    await sleep(500);
  };
  try {
    await openSignIn(page);
    await dialogSignIn(page, "Tester_01");
    await page.until("document.querySelector('dialog[open]') === null", 5000);

    // Play with no saved profile: the account's name, wearing Steve.
    await play("no-profile");
    let file = await gameFile(page);
    check(/name:Tester_01/.test(file ?? "") && /skin:steve/.test(file) && /slim:false/.test(file), `Play with no profile: the account's name, wearing Steve (${JSON.stringify(file)})`);
    await quit();

    // Save a profile: a custom 64x64 skin and slim arms.
    await openProfile(page);
    await fileInput(page, "#profile-skin-file", files.skin);
    await sleep(300);
    await page.evaluate("document.querySelector('input[name=\"seg-Arms\"][value=\"slim\"]').click()");
    await savePage(page);
    await sleep(400);
    await page.screenshot(`${shots}/profile-1280x800-saved.png`);
    const facts = JSON.parse((await stored(page)) ?? "null");
    check(facts?.name === "Tester_01" && facts.skin === "custom" && facts.slim === true, `saved facts ${JSON.stringify(facts)}`);

    await play("profile-1");
    file = await gameFile(page);
    check(/name:Tester_01/.test(file ?? "") && /skin:custom/.test(file) && /slim:true/.test(file), `Play 1: the game's player file has the profile (${JSON.stringify(file)})`);
    check((await page.evaluate("localStorage.getItem('horizon.name')")) === "Tester_01", "Play 1: the join name is Tester_01");
    await quit();

    // Change the arms between two Plays.
    await openProfile(page);
    await sleep(800);
    await page.evaluate("document.querySelector('input[name=\"seg-Arms\"][value=\"wide\"]').click()");
    await savePage(page);
    await play("profile-2");
    file = await gameFile(page);
    check(/name:Tester_01/.test(file ?? "") && /slim:false/.test(file), `Play 2: the changed arms arrived (${JSON.stringify(file)})`);
    await quit();

    // Reset to default: the next Play wears Steve again.
    await openProfile(page);
    await page.evaluate("[...document.querySelectorAll('#profile-mount button')].find((b) => b.textContent === 'Reset profile').click()");
    await page.until("document.querySelector('dialog[open]') !== null", 5000);
    await page.evaluate("[...document.querySelectorAll('dialog[open] button')].find((b) => b.textContent === 'Reset').click()");
    await sleep(600);
    check((await stored(page)) === null, "Reset to default clears the stored profile");
    await play("reset");
    file = await gameFile(page);
    check(/skin:steve/.test(file ?? "") && /slim:false/.test(file), `Play 3 after Reset: Steve again (${JSON.stringify(file)})`);
    await quit();
    check(page.navigations() <= 1, `no page reload (${page.navigations()} navigation)`);
    const bad = page.lines.filter(
      (l) => (/exception|browser-error/.test(l.kind) || (l.kind === "error" && !/favicon/.test(l.text)) || /validation|GPUDevice|device (was )?lost/i.test(l.text)) && !/127\.0\.0\.1:25580/.test(l.text),
    );
    check(bad.length === 0, `no console/GPU errors ${bad.length ? JSON.stringify(bad.slice(0, 5)) : ""}`);
  } catch (error) {
    console.error(error);
    failures.push(String(error));
    await page.screenshot(`${shots}/failure-play.png`).catch(() => {});
    console.log(await page.evaluate("document.querySelector('.gate-overlay')?.innerText ?? ''").catch(() => ""));
    console.log(JSON.stringify(page.lines.slice(-25), null, 1));
  } finally {
    await page.close();
  }
}
console.log(failures.length ? `\n${failures.length} check(s) failed` : "\nall checks passed");
process.exit(failures.length ? 1 : 0);
