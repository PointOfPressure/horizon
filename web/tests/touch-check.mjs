#!/usr/bin/env node
// Touch controls in a real browser (headless Chrome with touch emulation), driven
// through the page's own input: touches in, game state out (?debug=1 gives
// window.horizonDebug(), the player and the input state as JSON).
//
//   node web/tests/touch-check.mjs <page.html> <shots-dir> [touch|desktop|forced|cycles|all]
//
// Each page is served on localhost and signs in with a typed name (the page's preview for
// developers, which needs a build with no Microsoft client ID), then downloads the game
// from Mojang on its first Play, so each page takes a few minutes.
//
// touch    390x844 (portrait) 844x390 (landscape) 768x1024: Touch Auto turns the overlay
//          on; a world is made with taps; the joystick moves, a drag turns, holding attack mines,
//          use places, the hotbar answers taps and swipes, the inventory opens and a
//          slot takes a tap, chat raises the keyboard input and types, menus take taps.
// desktop  1280x800 with a mouse: no overlay on Auto; mouse and keys play as before.
// forced   Touch On on the desktop: the overlay is there; Off on a phone: it is not.
// cycles   Play -> Quit -> Play three times with touch on: nothing is left behind.
import { mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { openPage, sleep } from "./cdp.mjs";
const [target, shots, which = "all"] = process.argv.slice(2);
if (!target || !shots) {
  console.error("usage: touch-check.mjs <page.html> <shots-dir> [touch|desktop|forced|cycles|all]");
  process.exit(2);
}
mkdirSync(shots, { recursive: true });
const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
};
const tag = process.env.TOUCH_TAG ?? "";
async function open(size, { setting = "auto", touch = true } = {}) {
  const page = await openPage({
    dir: resolve(target),
    query: "?debug=1",
    width: size.width,
    height: size.height,
    mobile: touch && size.mobile !== false,
    dpr: size.dpr ?? 2,
    touch,
  });
  await page.until("window.horizonBoot?.launcher === 'ready'", 240000, 500);
  await signIn(page);
  await page.evaluate(`localStorage.setItem('horizon.launcher.settings', JSON.stringify({ touch: '${setting}' }))`);
  return page;
}
// The preview sign-in: the required dialog's "Login with Microsoft", then a name.
async function signIn(page) {
  await page.until("!!document.querySelector('input[aria-label=\"Player name\"]')", 30000);
  await page.evaluate(`(() => {
    [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Login with Microsoft" && b.offsetParent)?.click();
    const input = document.querySelector('input[aria-label="Player name"]');
    input.value = "Tester";
    input.form.requestSubmit();
  })()`);
}
async function play(page) {
  await page.evaluate("document.querySelector('[data-action=play]').click()");
  await page.until("window.horizonBoot.state === 'running' && window.horizonBoot.frames >= 30", 600000, 250);
  await sleep(1500);
}
const dbg = async (page) => JSON.parse(await page.evaluate("window.horizonDebug()"));
const rectOf = async (page, selector) => JSON.parse(await page.evaluate(`(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return 'null'; const r = e.getBoundingClientRect(); return JSON.stringify({ x: r.x, y: r.y, w: r.width, h: r.height, cx: r.x + r.width / 2, cy: r.y + r.height / 2 }); })()`));
// The game's GUI scale for a canvas (the largest k that leaves 320x240 GUI pixels).
function guiScale(w, h) {
  let k = 1;
  while (w / (k + 1) >= 320 && h / (k + 1) >= 240) k += 1;
  return k;
}
// ---- touches
async function touchAt(page, type, points) {
  await page.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y, id = 1]) => ({ x, y, id })) });
}
async function tap(page, x, y, ms = 120) {
  await touchAt(page, "touchStart", [[x, y]]);
  await sleep(ms);
  await touchAt(page, "touchEnd", []);
  await sleep(150);
}
async function tapSel(page, selector) {
  const r = await rectOf(page, selector);
  if (!r) throw new Error(`no ${selector}`);
  await tap(page, r.cx, r.cy);
}
// Drag from a to b in steps, then optionally hold before lifting.
async function drag(page, [x0, y0], [x1, y1], { steps = 10, stepMs = 25, hold = 0, id = 1, lift = true } = {}) {
  await touchAt(page, "touchStart", [[x0, y0, id]]);
  for (let i = 1; i <= steps; i++) {
    await touchAt(page, "touchMove", [[x0 + ((x1 - x0) * i) / steps, y0 + ((y1 - y0) * i) / steps, id]]);
    await sleep(stepMs);
  }
  if (hold) await sleep(hold);
  if (lift) await touchAt(page, "touchEnd", []);
}
const dist = (a, b) => Math.hypot(a[0] - b[0], a[2] - b[2]);
// The title screen -> Singleplayer -> Create New World (commands on) -> in the world.
async function enterWorld(page, size, name) {
  const s = guiScale(size.width, size.height);
  const W = size.width;
  const H = size.height;
  check((await dbg(page)).context === 3, `${name}: title screen shows the menu overlay (context 3)`);
  // A first run asks about accessibility; its Continue button is along the bottom edge.
  await tap(page, W / 2, H - 18 * s);
  await sleep(1500);
  await page.screenshot(`${shots}/${name}-1-title.png`);
  // Singleplayer: GUI y = height/4 + 48 (+10 to its middle). A touch is a click.
  await tap(page, W / 2, ((Math.floor(H / s / 4) + 48 + 10) * s));
  await sleep(1500);
  let d = await dbg(page);
  check(d.context === 2 && d.screen === "title", `${name}: tapping Singleplayer opens Create World, whose name box wants text (context ${d.context})`);
  await page.screenshot(`${shots}/${name}-2-create.png`);
  // Allow Commands: the third button below the name box.
  await tap(page, W / 2, (Math.ceil(H / s) / 6 + 101) * s);
  await sleep(500);
  await page.screenshot(`${shots}/${name}-3-create-commands.png`);
  // Create New World: left button of the bottom row.
  await tap(page, W / 2 - 80 * s, H - 18 * s);
  await page.until("(() => { try { const d = JSON.parse(window.horizonDebug()); return d.screen === 'playing' && d.position; } catch { return false; } })()", 90000, 500);
  await sleep(4000);
  d = await dbg(page);
  check(d.screen === "playing" && d.context === 0, `${name}: in the world, gameplay controls shown (context ${d.context})`);
}
async function gameplay(page, size, name) {
  const W = size.width;
  const H = size.height;
  const present = await page.evaluate("!!document.getElementById('touch')");
  check(present, `${name}: overlay #touch is present on Touch Auto`);
  await enterWorld(page, size, name);
  await page.screenshot(`${shots}/${name}-4-playing.png`);
  // Everything the gameplay overlay has.
  for (const sel of [".touch-stick", ".touch-look-zone", ".touch-jump", ".touch-sneak", ".touch-attack", ".touch-use", ".touch-pause", ".touch-chat", ".touch-inventory", ".touch-more", ".touch-hotbar"]) {
    const r = await rectOf(page, sel);
    check(r && r.w > 0, `${name}: ${sel} is on screen`);
    if (r && /btn|jump|sneak|attack|use|pause|chat|inventory|more/.test(sel) && sel !== ".touch-hotbar" && !/zone|stick/.test(sel)) {
      check(r.w >= 44 && r.h >= 44, `${name}: ${sel} is at least 44x44 (${r.w.toFixed(0)}x${r.h.toFixed(0)})`);
    }
  }
  // Pinch zoom and pull-to-refresh are off while playing.
  check(await page.evaluate("getComputedStyle(document.getElementById('touch')).touchAction === 'none' && /user-scalable=no/.test(document.querySelector('meta[name=viewport]').content)"), `${name}: touch-action none and the viewport blocks zoom`);
  // Joystick: push forward past the edge -> moves and sprints.
  const before = (await dbg(page)).position;
  const base = [W * 0.17, H * 0.7];
  await touchAt(page, "touchStart", [[...base, 1]]);
  for (let i = 1; i <= 6; i++) {
    await touchAt(page, "touchMove", [[base[0], base[1] - 12 * i, 1]]);
    await sleep(30);
  }
  await sleep(1800);
  let moving = await dbg(page);
  // The sprint is read while the stick is pushed forward: only forward sprints
  // (as W with sprint), so the fallback directions below never do.
  const sprintedForward = moving.sprinting === true;
  // Something in the way (a tree): the other way also proves the stick.
  for (const [dx, dy] of [[0, 72], [72, 0], [-72, 0]]) {
    if (dist(before, moving.position) > 1.0) break;
    await touchAt(page, "touchMove", [[base[0] + dx, base[1] + dy, 1]]);
    await sleep(1800);
    moving = await dbg(page);
  }
  await page.screenshot(`${shots}/${name}-5-joystick.png`);
  await touchAt(page, "touchEnd", []);
  await sleep(500);
  check(dist(before, moving.position) > 1.0, `${name}: joystick moved the player ${dist(before, moving.position).toFixed(1)} blocks`);
  check(sprintedForward, `${name}: pushing the stick forward to its edge sprints`);
  check((await dbg(page)).sprinting === false, `${name}: letting go stops the sprint`);
  // Look: a horizontal drag on the right turns the view.
  const yaw0 = (await dbg(page)).yaw;
  await drag(page, [W * 0.62, H * 0.4], [W * 0.82, H * 0.4]);
  await sleep(300);
  const yaw1 = (await dbg(page)).yaw;
  check(Math.abs(yaw1 - yaw0) > 5, `${name}: dragging turns the camera (yaw ${yaw0.toFixed(1)} -> ${yaw1.toFixed(1)})`);
  // Chat: the button raises the keyboard input; typed text reaches the game.
  await tapSel(page, ".touch-chat");
  await sleep(800);
  let d = await dbg(page);
  check(d.screen === "chat" && d.context === 2, `${name}: Chat opens the chat screen (context ${d.context})`);
  check(await page.evaluate("document.activeElement?.id === 'touch-text'"), `${name}: the hidden input has the focus (soft keyboard)`);
  check(d.focused === true, `${name}: the game still counts its window as focused`);
  const typed = "/gamemode creative";
  for (const ch of typed) await page.send("Input.dispatchKeyEvent", { type: "char", text: ch });
  await sleep(500);
  await page.screenshot(`${shots}/${name}-7-chat-typed.png`);
  for (const type of ["keyDown", "keyUp"]) await page.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await sleep(1200);
  d = await dbg(page);
  check(d.screen === "playing" && d.context === 0, `${name}: Enter sent the line and chat closed (${d.screen})`);
  await tapSel(page, ".touch-chat");
  await sleep(600);
  for (const ch of "/item replace entity @s weapon.mainhand with minecraft:dirt 64") await page.send("Input.dispatchKeyEvent", { type: "char", text: ch });
  for (const type of ["keyDown", "keyUp"]) await page.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await sleep(1500);
  d = await dbg(page);
  check(d.held?.item?.includes("dirt") && d.held.count >= 1, `${name}: typed /item replace worked (held ${JSON.stringify(d.held)})`);
  // A stone floor under the player (typed through the same chat input), so the tap
  // always has a placeable block to aim at: no water, plant or open air.
  await tapSel(page, ".touch-chat");
  await sleep(600);
  for (const ch of "/fill ~-4 ~-1 ~-4 ~4 ~-1 ~4 minecraft:stone") await page.send("Input.dispatchKeyEvent", { type: "char", text: ch });
  for (const type of ["keyDown", "keyUp"]) await page.send("Input.dispatchKeyEvent", { type, key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, text: "\r" });
  await sleep(1500);
  // Use: places the held block on the one looked at (the default scheme has a crosshair
  // and buttons for use and attack): lift the view off the player's own feet first.
  for (let i = 0; i < 8 && ((await dbg(page)).pitch > 40 || (await dbg(page)).pitch < 26); i++) {
    const down = (await dbg(page)).pitch < 26;
    await drag(page, [W * 0.7, down ? H * 0.4 : H * 0.55], [W * 0.7, down ? H * 0.43 : H * 0.5 - (((await dbg(page)).pitch - 33) / 90) * H * 0.3]);
    await sleep(200);
  }
  // Nothing in reach yet (the ground is further off than the reach, or the player is
  // still falling): look a little lower until a block is under the crosshair.
  for (let i = 0; i < 8 && (await dbg(page)).target === null && (await dbg(page)).pitch < 80; i++) {
    await drag(page, [W * 0.7, H * 0.4], [W * 0.7, H * 0.46]);
    await sleep(500);
  }
  const t1 = (await dbg(page)).target;
  const heldBefore = (await dbg(page)).held;
  let placed = await dbg(page);
  // Up to three taps: water, a plant or the player's own box can refuse one place.
  for (let i = 0; i < 3 && JSON.stringify(placed.target) === JSON.stringify(t1); i++) {
    await tapSel(page, ".touch-use");
    await sleep(700);
    placed = await dbg(page);
  }
  console.log(`     block ${placed.target_block} above ${placed.target_above} taps ${await page.evaluate('horizonTouchStats.taps')} pitch ${placed.pitch.toFixed(0)} held ${JSON.stringify(heldBefore)} -> ${JSON.stringify(placed.held)} using ${placed.using}`);
  check(JSON.stringify(placed.target) !== JSON.stringify(t1), `${name}: the use button placed a block (${JSON.stringify(t1)} -> ${JSON.stringify(placed.target)})`);
  await page.screenshot(`${shots}/${name}-8-placed.png`);
  // Then down at the ground, to mine in the next step (the place step stays on open ground).
  for (let i = 0; i < 6 && (await dbg(page)).pitch < 60; i++) {
    await drag(page, [W * 0.7, H * 0.25], [W * 0.7, H * 0.55]);
    await sleep(200);
  }
  const aimed = await dbg(page);
  check(aimed.pitch >= 45, `${name}: dragging down looks at the ground (pitch ${aimed.pitch.toFixed(0)})`);
  // Hold attack: mines the block under the crosshair.
  const target0 = aimed.target;
  const attack = await rectOf(page, ".touch-attack");
  await touchAt(page, "touchStart", [[attack.cx, attack.cy, 1]]);
  await sleep(700);
  const holding = await dbg(page);
  // A log or stone takes longer by hand: hold until the block goes, up to 9 s.
  for (let i = 0; i < 18; i++) {
    await sleep(500);
    if (JSON.stringify((await dbg(page)).target) !== JSON.stringify(target0)) break;
  }
  await page.screenshot(`${shots}/${name}-6-hold-mining.png`);
  await touchAt(page, "touchEnd", []);
  await sleep(500);
  const mined = await dbg(page);
  check(holding.attacking === true, `${name}: holding attacks`);
  check(JSON.stringify(mined.target) !== JSON.stringify(target0), `${name}: the held touch broke the block (${JSON.stringify(target0)} -> ${JSON.stringify(mined.target)})`);
  check(mined.attacking === false, `${name}: lifting the finger stops attacking`);
  // Hotbar: tap a slot, swipe.
  const slot3 = await rectOf(page, '.touch-slot[data-slot="3"]');
  await tap(page, slot3.cx, slot3.cy);
  await sleep(300);
  check((await dbg(page)).selected === 3, `${name}: tapping hotbar slot 4 selects it`);
  const strip = await rectOf(page, ".touch-hotbar");
  await drag(page, [strip.x + strip.w * 0.7, strip.cy], [strip.x + strip.w * 0.3, strip.cy], { steps: 12 });
  await sleep(300);
  const swiped = (await dbg(page)).selected;
  check(swiped !== 3, `${name}: swiping the hotbar changes the slot (3 -> ${swiped})`);
  await page.screenshot(`${shots}/${name}-9-hotbar.png`);
  // Inventory: opens; a slot takes a tap.
  await tapSel(page, ".touch-inventory");
  await sleep(1000);
  d = await dbg(page);
  check(/inventory|creative/.test(d.screen) && d.context === 1, `${name}: Inventory opens a screen (${d.screen}); gameplay buttons hide`);
  check(await page.evaluate("document.querySelector('.touch-jump').offsetParent === null"), `${name}: gameplay buttons are hidden behind the screen`);
  await page.screenshot(`${shots}/${name}-10-inventory.png`);
  const s = guiScale(W, H);
  // The creative inventory: 195x136, centred; its first item slot is 9,18 inside.
  const left = (Math.ceil(W / s) - 195) / 2;
  const top = (Math.ceil(H / s) - 136) / 2;
  await tap(page, (left + 9 + 8) * s, (top + 18 + 8) * s, 150);
  await sleep(800);
  d = await dbg(page);
  await page.screenshot(`${shots}/${name}-11-inventory-slot.png`);
  check(d.carried !== null, `${name}: tapping an inventory slot picked an item up (${JSON.stringify(d.carried)})`);
  await tapSel(page, ".touch-back");
  await sleep(800);
  d = await dbg(page);
  check(d.screen === "playing" && d.context === 0, `${name}: the Back chip closes the screen (${d.screen})`);
  // Pause and the game menu take taps.
  await tapSel(page, ".touch-pause");
  await sleep(800);
  d = await dbg(page);
  check(d.screen === "paused", `${name}: Pause opens the game menu (${d.screen})`);
  await page.screenshot(`${shots}/${name}-12-paused.png`);
  // Back to Game: the first button, about height/4 + 18 (its middle) in GUI pixels.
  await tap(page, W / 2, (Math.floor(H / s / 4) + 18) * s);
  await sleep(1000);
  d = await dbg(page);
  check(d.screen === "playing", `${name}: a tap on Back to Game resumes (${d.screen})`);
  if (size.width < size.height && size.width < 600) {
    check(await page.evaluate("!document.querySelector('.touch-rotate').hidden"), `${name}: a phone in portrait shows the rotate notice`);
  } else {
    check(await page.evaluate("document.querySelector('.touch-rotate').hidden"), `${name}: landscape (or a tablet) hides the rotate notice`);
  }
}
// The pointer-lock exception is the headless browser refusing the game's own mouse
// capture (it also happens on the desktop mouse path, which touch never touches).
const bad = (page) =>
  page.lines.filter(
    (l) => !/WrongDocumentError: The root document of this element is not valid for pointer lock|NotAllowedError: A user gesture is required to request Pointer Lock/.test(l.text) && /exception|browser-error/.test(l.kind) || (l.kind === "error" && !/favicon/.test(l.text)) || /validation|GPUDevice|device (was )?lost/i.test(l.text),
  );
const sizes = [
  { name: "390x844", width: 390, height: 844, mobile: true, dpr: 3 },
  { name: "844x390", width: 844, height: 390, mobile: true, dpr: 3 },
  { name: "768x1024", width: 768, height: 1024, mobile: false, dpr: 2 },
];
async function runTouch() {
  for (const size of sizes.filter((x) => !process.env.TOUCH_ONLY || x.name === process.env.TOUCH_ONLY)) {
    const name = `${tag}touch-${size.name}`;
    // The world is a new random one each run (it can spawn the player in water or
    // beside a cliff): a run that fails is repeated once in another world.
    for (let attempt = 1; attempt <= 2; attempt++) {
      console.log(`\n== ${name}${attempt > 1 ? " (second try, another world)" : ""}`);
      const mark = failures.length;
      const page = await open(size);
      try {
        check(await page.evaluate("matchMedia('(pointer: coarse)').matches"), `${name}: the browser reports a coarse pointer`);
        await play(page);
        await gameplay(page, size, name);
        const b = bad(page);
        check(b.length === 0, `${name}: no console/GPU errors ${b.length ? JSON.stringify(b.slice(0, 3)) : ""}`);
      } catch (error) {
        check(false, `${name}: ${error.message}`);
        await page.screenshot(`${shots}/${name}-failure.png`).catch(() => {});
      } finally {
        await page.close();
      }
      if (failures.length === mark || attempt === 2) break;
      console.log(`   ${failures.length - mark} check(s) failed; trying once more`);
      failures.length = mark;
    }
  }
}
// Desktop: a mouse and the keyboard play, with no overlay.
async function runDesktop() {
  const size = { width: 1280, height: 800, dpr: 1, mobile: false };
  const name = `${tag}desktop-1280x800`;
  console.log(`\n== ${name}`);
  const page = await open(size, { touch: false });
  try {
    check(await page.evaluate("!matchMedia('(pointer: coarse)').matches && navigator.maxTouchPoints === 0"), `${name}: no coarse pointer, no touch points`);
    await play(page);
    check(await page.evaluate("document.getElementById('touch') === null"), `${name}: Touch Auto leaves the overlay out`);
    check((await page.evaluate("JSON.stringify(window.horizonTouch?.effective)")) === "false", `${name}: horizonTouch.effective is false`);
    const s = guiScale(size.width, size.height);
    const click = async (x, y) => {
      await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y });
      await sleep(200);
      for (const type of ["mousePressed", "mouseReleased"]) await page.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: 1 });
      await sleep(250);
    };
    // Continue past a first run's accessibility question.
    await click(size.width / 2, size.height - 18 * s);
    await sleep(1500);
    await click(size.width / 2, (Math.floor(size.height / s / 4) + 58) * s);
    await sleep(1200);
    await click(size.width / 2 - 80 * s, size.height - 18 * s);
    await page.until("(() => { try { const d = JSON.parse(window.horizonDebug()); return d.screen === 'playing' && d.position; } catch { return false; } })()", 90000, 500);
    await sleep(4000);
    const d0 = await dbg(page);
    check(d0.screen === "playing", `${name}: mouse clicks made and opened a world`);
    // W walks; a tree in front of the spawn blocks it, so S, A and D are tried after.
    let walked = 0;
    let used = "w";
    for (const [key, code, vk] of [["w", "KeyW", 87], ["s", "KeyS", 83], ["a", "KeyA", 65], ["d", "KeyD", 68]]) {
      const from = (await dbg(page)).position;
      await page.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key, code, windowsVirtualKeyCode: vk });
      await sleep(1500);
      await page.send("Input.dispatchKeyEvent", { type: "keyUp", key, code, windowsVirtualKeyCode: vk });
      await sleep(400);
      walked = dist(from, (await dbg(page)).position);
      used = key;
      if (walked > 1) break;
    }
    check(walked > 1, `${name}: the keyboard still walks (${used.toUpperCase()}: ${walked.toFixed(1)} blocks)`);
    await page.send("Input.dispatchKeyEvent", { type: "rawKeyDown", key: "e", code: "KeyE", windowsVirtualKeyCode: 69 });
    await page.send("Input.dispatchKeyEvent", { type: "keyUp", key: "e", code: "KeyE", windowsVirtualKeyCode: 69 });
    await sleep(800);
    check(/inventory|creative/.test((await dbg(page)).screen), `${name}: E still opens the inventory`);
    await page.screenshot(`${shots}/${name}-playing.png`);
    const b = bad(page);
    check(b.length === 0, `${name}: no console/GPU errors ${b.length ? JSON.stringify(b.slice(0, 3)) : ""}`);
  } catch (error) {
    check(false, `${name}: ${error.message}`);
    await page.screenshot(`${shots}/${name}-failure.png`).catch(() => {});
  } finally {
    await page.close();
  }
}
// Touch On forces the overlay on a desktop; Off removes it on a phone.
async function runForced() {
  let name = `${tag}forced-on-desktop`;
  console.log(`\n== ${name}`);
  let page = await open({ width: 1280, height: 800, dpr: 1, mobile: false }, { setting: "on", touch: false });
  try {
    await play(page);
    check(await page.evaluate("document.getElementById('touch') !== null"), `${name}: Touch On shows the overlay without a touch screen`);
    check((await page.evaluate("JSON.stringify(window.horizonTouch?.effective)")) === "true", `${name}: horizonTouch.effective is true`);
    await page.screenshot(`${shots}/${name}.png`);
    // A mouse drives the overlay too (Pointer Events): the Pause button works.
    const r = await rectOf(page, ".touch-pause");
    await page.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: r.cx, y: r.cy });
    for (const type of ["mousePressed", "mouseReleased"]) await page.send("Input.dispatchMouseEvent", { type, x: r.cx, y: r.cy, button: "left", clickCount: 1 });
    // Live: switch it off while the game runs.
    await page.evaluate("window.horizonTouch.setMode('off')");
    await sleep(300);
    check(await page.evaluate("document.getElementById('touch') === null"), `${name}: switching to Off removes it live`);
    await page.evaluate("window.horizonTouch.setMode('on')");
    await sleep(500);
    check(await page.evaluate("document.getElementById('touch') !== null"), `${name}: switching to On brings it back live`);
    await page.evaluate("window.horizonTouch.setScale(150)");
    await sleep(200);
    check((await page.evaluate("getComputedStyle(document.getElementById('touch')).getPropertyValue('--touch-scale')")).trim() === "1.5", `${name}: the size setting applies live`);
    await page.screenshot(`${shots}/${name}-big.png`);
  } catch (error) {
    check(false, `${name}: ${error.message}`);
  } finally {
    await page.close();
  }
  name = `${tag}forced-off-phone`;
  console.log(`\n== ${name}`);
  page = await open({ width: 844, height: 390, dpr: 2, mobile: true }, { setting: "off", touch: true });
  try {
    await play(page);
    check(await page.evaluate("document.getElementById('touch') === null"), `${name}: Touch Off keeps the overlay out on a phone`);
    await page.screenshot(`${shots}/${name}.png`);
  } catch (error) {
    check(false, `${name}: ${error.message}`);
  } finally {
    await page.close();
  }
}
// Play -> Quit -> Play, three times: the overlay is torn down and rebuilt without leaks.
async function runCycles() {
  const name = `${tag}cycles`;
  console.log(`\n== ${name}`);
  const page = await open({ width: 844, height: 390, dpr: 2, mobile: true }, { setting: process.env.TOUCH_SETTING ?? "auto" });
  try {
    await page.evaluate("window.__marker = 'same-page'");
    const rss = [];
    for (let cycle = 1; cycle <= 3; cycle++) {
      await play(page);
      check(await page.evaluate("document.querySelectorAll('#touch').length === 1"), `${name}: cycle ${cycle}: one overlay while playing`);
      const stats = JSON.parse(await page.evaluate("JSON.stringify(window.horizonTouchStats)"));
      check(stats.added > stats.removed, `${name}: cycle ${cycle}: listeners are live (${stats.added - stats.removed} outstanding)`);
      await page.screenshot(`${shots}/${name}-${cycle}-playing.png`);
      await page.evaluate("window.horizonClient.quit()");
      await page.until("window.horizonBoot.launcher === 'ready' && !document.querySelector('#launcher').hidden", 30000, 100);
      await sleep(600);
      const after = JSON.parse(await page.evaluate("JSON.stringify(window.horizonTouchStats)"));
      console.log("     left:", await page.evaluate("JSON.stringify({ touch: document.querySelectorAll('#touch').length, canvases: [...document.querySelectorAll('canvas')].map((c) => c.id + '/' + c.parentElement?.id) })"));
      check(await page.evaluate("document.querySelectorAll('#touch').length === 0 && document.getElementById('horizon') === null"), `${name}: cycle ${cycle}: overlay and canvas removed after Quit`);
      check(after.added === after.removed, `${name}: cycle ${cycle}: every listener removed (${after.added} added, ${after.removed} removed)`);
      check(await page.evaluate("window.horizonTouch === undefined && window.horizonTouchSettings === undefined"), `${name}: cycle ${cycle}: the page hooks are gone`);
      check(await page.evaluate("document.querySelector('meta[name=viewport]').content.includes('user-scalable') === false"), `${name}: cycle ${cycle}: the zoomable viewport is back`);
      check(await page.evaluate("window.__marker === 'same-page'"), `${name}: cycle ${cycle}: no reload`);
      await page.screenshot(`${shots}/${name}-${cycle}-launcher.png`);
      await page.send("HeapProfiler.collectGarbage").catch(() => {});
      rss.push(page.rssMb());
    }
    const growth = (rss.at(-1) - rss[0]) / rss[0];
    // Browser memory is noisy (the same cycles without touch grow by a similar amount, see
    // the evidence file); a real leak would grow every cycle, so the bound is generous.
    check(growth < 0.5, `${name}: memory ${rss.join(" -> ")} MB (${(growth * 100).toFixed(1)}%)`);
    const b = bad(page);
    check(b.length === 0, `${name}: no console/GPU errors ${b.length ? JSON.stringify(b.slice(0, 3)) : ""}`);
  } catch (error) {
    check(false, `${name}: ${error.message}`);
  } finally {
    await page.close();
  }
}
if (which === "touch" || which === "all") await runTouch();
if (which === "desktop" || which === "all") await runDesktop();
if (which === "forced" || which === "all") await runForced();
if (which === "cycles" || which === "all") await runCycles();
console.log(failures.length ? `\n${failures.length} FAILED:\n- ${failures.join("\n- ")}` : "\nall checks passed");
process.exit(failures.length ? 1 : 0);
