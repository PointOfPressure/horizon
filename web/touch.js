// Touch controls: an HTML overlay above the game's canvas.
//
// Detection is by capability, never by user agent: a coarse primary pointer, or a touch
// screen with no fine pointer beside it, turns them on in Auto; a touch on a laptop that
// has both turns them on live. The overlay turns Pointer Events into the game's own
// input through wasm exports (touch_move, touch_look, touch_button, touch_pointer ...,
// see crates/horizon-client-web/src/touch_api.rs). The controls follow horizon-android
// (github.com/Vasysik/horizon-android, docs/android.md "Touch controls"): four schemes
// (joystick or D-pad, crosshair or tap to interact), drag-to-look, Bedrock's buttons, a
// top row (F3, chat, pause, settings, F5) and a "..." drawer of other keys (F1-F12,
// Hold F3), a hotbar strip over the game's own hotbar, and a layout editor: every
// button's position, size and opacity per scheme, built-ins hidden or restored, and
// custom buttons that hold any keyboard key. Behind a screen, touches become mouse
// clicks. The soft keyboard types through a hidden <input>. Nothing here outlives the
// Play: touchStart returns a handle whose stop() removes every listener, timer and element.
//
// Mojang's touch textures dress the buttons: the player's browser fetches them from Mojang's own
// bedrock-samples repository and keeps them (harness.js harnessTouchTextures); none ships with the
// page. Without them, or for one that fails to decode, a CSS/SVG glyph is drawn instead.
import { harnessTouchTextures } from "./harness.js";
const TOUCH_JOY_RADIUS = 56; // CSS px at 100 %
// `?touchdebug=1`: a red dot where the browser says the finger is (position: fixed,
// so it is in viewport coordinates) and the numbers the joystick is placed from.
const TOUCH_DEBUG = /[?&]touchdebug=1\b/.test(location.search);
// Whether a pointer event carries the finger's position. Some phone browsers send a
// touch's pointerdown with clientX = clientY = 0 (seen on a real phone with the debug
// readout); the corner pixel itself is never a place a thumb starts from.
function touchHasPosition(event) {
  return event.clientX !== 0 || event.clientY !== 0;
}
// What the debug readout knows: the last pointer and Touch Event positions.
const touchDebugState = { pointer: "none yet", touch: "none yet", blind: false, stick: "hidden" };
globalThis.addEventListener?.("pointerdown", (e) => {
  if (TOUCH_DEBUG) touchDebugState.pointer = `${e.type} ${e.pointerType} ${Math.round(e.clientX)},${Math.round(e.clientY)}`;
}, true);
function touchDebugTouch(event) {
  const t = event.changedTouches[0];
  if (t) touchDebugState.touch = `${event.type} ${Math.round(t.clientX)},${Math.round(t.clientY)}`;
  touchDebugPaint();
}
function touchDebugShow(point, box, stick, blind) {
  touchDebugState.blind = blind;
  requestAnimationFrame(() => {
    const s = stick.getBoundingClientRect();
    touchDebugState.stick = stick.hidden
      ? "hidden"
      : `centre ${Math.round(s.left + s.width / 2)},${Math.round(s.top + s.height / 2)} size ${Math.round(s.width)}`;
    touchDebugState.overlay = `${Math.round(box.left)},${Math.round(box.top)}`;
    touchDebugPaint(point);
  });
}
function touchDebugPaint(point) {
  let dot = document.getElementById("touch-debug-dot");
  let text = document.getElementById("touch-debug-text");
  if (!dot) {
    dot = document.createElement("div");
    dot.id = "touch-debug-dot";
    dot.style.cssText =
      "position:fixed;width:14px;height:14px;margin:-7px 0 0 -7px;border-radius:50%;" +
      "background:red;z-index:99999;pointer-events:none";
    text = document.createElement("pre");
    text.id = "touch-debug-text";
    text.style.cssText =
      "position:fixed;left:50%;top:4px;transform:translateX(-50%);margin:0;padding:4px 6px;" +
      "font:11px/1.3 monospace;background:#000c;color:#fff;z-index:99999;pointer-events:none";
    document.body.append(dot, text);
  }
  if (point) {
    dot.style.left = `${point[0]}px`;
    dot.style.top = `${point[1]}px`;
  }
  const s = touchDebugState;
  text.textContent = [
    `pointer: ${s.pointer}`,
    `touch:   ${s.touch}`,
    `blind ${s.blind}  stick ${s.stick}  overlay ${s.overlay ?? "?"}`,
    `inner ${innerWidth}x${innerHeight} dpr ${devicePixelRatio}`,
    navigator.userAgent.slice(0, 70),
  ].join("\n");
}
const TOUCH_TAP_MS = 200;
const TOUCH_HOLD_MS = 350;
const TOUCH_SLOP = 10;
const TOUCH_VIEWPORT_PLAY =
  "width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover, interactive-widget=resizes-content";
let touchSeen = false; // a touch pointer was seen on a device that Auto left off
// Counted for the leak check: every listener the overlay adds is removed on stop().
const touchStats = { added: 0, removed: 0, timers: 0, taps: 0, holds: 0 };
globalThis.horizonTouchStats = touchStats;
// The glyphs of the fallback (24x24 viewBox, drawn with currentColor).
const TOUCH_GLYPHS = {
  jump: '<path d="M12 4l7 8h-4.5v8h-5v-8H5z" fill="currentColor"/>',
  sneak: '<path d="M12 20l-7-8h4.5V4h5v8H19z" fill="currentColor"/>',
  attack: '<path d="M4 20L18 6m0 0h-5m5 0v5" stroke="currentColor" stroke-width="3" fill="none" stroke-linecap="square"/>',
  use: '<rect x="6" y="6" width="12" height="12" stroke="currentColor" stroke-width="3" fill="none"/><rect x="10" y="10" width="4" height="4" fill="currentColor"/>',
  inventory:
    '<path d="M4 8h16v12H4zM8 8V5h8v3M4 13h16" stroke="currentColor" stroke-width="2.5" fill="none"/>',
  chat: '<path d="M4 5h16v11h-8l-5 4v-4H4z" stroke="currentColor" stroke-width="2.5" fill="none"/>',
  pause: '<path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" fill="currentColor"/>',
  more: '<circle cx="5" cy="12" r="2.4" fill="currentColor"/><circle cx="12" cy="12" r="2.4" fill="currentColor"/><circle cx="19" cy="12" r="2.4" fill="currentColor"/>',
  fullscreen: '<path d="M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5" stroke="currentColor" stroke-width="2.5" fill="none"/>',
  back: '<path d="M14 5l-7 7 7 7M7 12h13" stroke="currentColor" stroke-width="2.8" fill="none"/>',
  drop: '<path d="M12 4v10m0 0l-4-4m4 4l4-4M5 19h14" stroke="currentColor" stroke-width="2.6" fill="none"/>',
  perspective: '<path d="M2 12s4-7 10-7 10 7 10 7-4 7-10 7S2 12 2 12z" stroke="currentColor" stroke-width="2.4" fill="none"/><circle cx="12" cy="12" r="3" fill="currentColor"/>',
  split: '<path d="M12 3v18M4 7l8 5-8 5" stroke="currentColor" stroke-width="2.5" fill="none"/>',
  sprint: '<path d="M13 3l-7 11h5l-1 7 7-11h-5z" fill="currentColor"/>',
  settings: '<circle cx="12" cy="12" r="3.2" stroke="currentColor" stroke-width="2.4" fill="none"/><path d="M12 2.5v3.5M12 18v3.5M2.5 12H6M18 12h3.5M5.3 5.3l2.5 2.5M16.2 16.2l2.5 2.5M5.3 18.7l2.5-2.5M16.2 7.8l2.5-2.5" stroke="currentColor" stroke-width="2.4"/>',
};
// Which texture dresses which control: [normal, pressed].
const TOUCH_TEXTURE_OF = {
  sprint: ["sprint", "sprint_pressed"],
  jump: ["jump", "jump_pressed"],
  sneak: ["sneak", "sneak_pressed"],
  attack: ["attack", "attack_pressed"],
  use: ["interact", "interact_pressed"],
};
// The small buttons (the top row and its pop-over): Bedrock's dark HUD square with
// its icon. `null`: no Bedrock icon exists, the glyph is drawn on the square.
const TOUCH_ICON_OF = {
  pause: "pause_icon",
  chat: "comment",
  inventory: "inventory_icon",
  more: "more-dots",
  back: "arrow_left_white",
  perspective: "perspective",
  settings: "gear",
  debug: null,
  fullscreen: null,
  drop: null,
  split: null,
};
// Hand-drawn pixel icons (one character per pixel, "#" = lit) for the buttons Bedrock's
// textures do not cover, or draw too small to read: crisp at any size.
const TOUCH_PIX = {
  fullscreen: ["###....###", "#........#", "#........#", "..........", "..........", "..........", "..........", "#........#", "#........#", "###....###"],
  back: ["....#....", "...##....", "..###....", ".########", "#########", ".########", "..###....", "...##....", "....#...."],
  inventory: ["############", "#..........#", "#..........#", "############", "#....##....#", "#....##....#", "#..........#", "#..........#", "#..........#", "############"],
  drop: ["....##....", "....##....", "....##....", "..######..", "...####...", "....##....", "..........", "##########", "##########"],
  split: ["....##....", "....##....", "....##....", "....##....", "....##....", "....##....", "....##....", "....##....", "....##...."],
};
function touchPixSvg(rows) {
  const h = rows.length;
  const w = rows[0].length;
  let d = "";
  rows.forEach((row, y) => {
    for (const run of row.matchAll(/#+/g)) d += `M${run.index} ${y}h${run[0].length}v1h-${run[0].length}z`;
  });
  return `<svg viewBox="0 0 ${w} ${h}" width="100%" height="100%" shape-rendering="crispEdges" focusable="false"><path d="${d}" fill="currentColor"/></svg>`;
}
// Capability. `auto` is a coarse primary pointer, or touch points with no fine pointer
// at all; navigator.userAgentData and the user agent are not looked at.
export function touchDetect() {
  const coarse = matchMedia("(pointer: coarse)").matches;
  const fine = matchMedia("(any-pointer: fine)").matches;
  const points = (navigator.maxTouchPoints ?? 0) > 0;
  return { coarse, fine, points, auto: coarse || (points && !fine) };
}
export function touchEffective(mode) {
  if (mode === "on") return true;
  if (mode === "off") return false;
  return touchDetect().auto || touchSeen;
}
// The textures as { name: dataUrl }: Mojang's own, fetched from Mojang's repository by this browser and kept after
// (harness.js). {} when none can be had (offline on a first visit): the overlay then draws plain glyphs.
async function touchTexturesRead() {
  try {
    return await harnessTouchTextures();
  } catch {
    return {};
  }
}
// Keeps the textures that decode.
async function touchTexturesCheck(map) {
  const good = {};
  await Promise.all(
    Object.entries(map).map(
      ([name, url]) =>
        new Promise((done) => {
          const image = new Image();
          image.onload = () => {
            if (image.naturalWidth > 0) good[name] = url;
            done();
          };
          image.onerror = () => done();
          image.src = url;
        }),
    ),
  );
  return good;
}
function touchEl(tag, props = {}, children = []) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (key === "class") node.className = value;
    else if (key === "text") node.textContent = value;
    else node.setAttribute(key, value);
  }
  node.append(...children);
  return node;
}
function touchGlyph(name) {
  const span = touchEl("span", { class: "touch-glyph", "aria-hidden": "true" });
  span.innerHTML = `<svg viewBox="0 0 24 24" width="100%" height="100%" focusable="false">${TOUCH_GLYPHS[name] ?? ""}</svg>`;
  return span;
}
// A key as the page can make it: a DOM KeyboardEvent on the canvas, which winit turns
// into a real key event (the game's text screens read winit's KeyEvent, which cannot
// be built from outside winit).
// A US layout: the physical key of a character, and whether Shift makes it.
const TOUCH_KEYS_PLAIN = "`1234567890-=[]\\;',./ ";
const TOUCH_KEYS_SHIFT = '~!@#$%^&*()_+{}|:"<>? ';
const TOUCH_KEYS_CODE = ["Backquote", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8", "Digit9", "Digit0", "Minus", "Equal", "BracketLeft", "BracketRight", "Backslash", "Semicolon", "Quote", "Comma", "Period", "Slash", "Space"];
function touchKeyOf(char) {
  if (/^[a-z]$/.test(char)) return [`Key${char.toUpperCase()}`, false];
  if (/^[A-Z]$/.test(char)) return [`Key${char}`, true];
  let at = TOUCH_KEYS_PLAIN.indexOf(char);
  if (at >= 0) return [TOUCH_KEYS_CODE[at], false];
  at = TOUCH_KEYS_SHIFT.indexOf(char);
  if (at >= 0) return [TOUCH_KEYS_CODE[at], true];
  return ["", false];
}
// ---- the layout: horizon-android's editable controls --------------------------------
// Every control has a centre (fractions of the overlay's width and height), a size (a
// fraction of the overlay's short side, times the launcher's touch size) and an
// opacity, saved per control scheme. Defaults are horizon-android's
// (crates/horizon-client-render/src/touch/layout.rs).
const TOUCH_PREFS_KEY = "horizon.touch.controls";
export const TOUCH_SCHEMES = [
  { id: "joy-cross", label: "Joystick & aim crosshair", dpad: false, crosshair: true },
  { id: "joy-tap", label: "Joystick & tap to interact", dpad: false, crosshair: false },
  { id: "dpad-tap", label: "D-pad & tap to interact", dpad: true, crosshair: false },
  { id: "dpad-cross", label: "D-pad & aim crosshair", dpad: true, crosshair: true },
];
// [id, label, x, y, size]
const TOUCH_CONTROLS = [
  ["move", "Movement", 0.13, 0.76, 0.32],
  ["sprint", "Sprint", 0.72, 0.78, 0.105],
  ["jump", "Jump / fly up", 0.92, 0.78, 0.16],
  ["sneak", "Sneak / fly down", 0.81, 0.86, 0.115],
  ["attack", "Attack / mine", 0.8, 0.64, 0.16],
  ["use", "Use / place", 0.92, 0.52, 0.16],
  ["more", "More keys", 0.38, 0.055, 0.075],
  ["chat", "Chat", 0.46, 0.055, 0.075],
  ["pause", "Pause", 0.5, 0.055, 0.075],
  ["settings", "Touch settings", 0.54, 0.055, 0.075],
  ["perspective", "Camera perspective (F5)", 0.58, 0.055, 0.075],
  ["inventory", "Inventory", 0.73, 0.95, 0.075],
  ["offhand", "Swap hands", 0.8, 0.96, 0.075],
  ["shield", "Raise shield", 0.92, 0.36, 0.12],
];
// The D-pad schemes: sneak sits in the pad's centre, jump on the right.
// The top row's buttons, and the closest two of them sit (a fraction of the width).
const TOUCH_ROW = ["more", "chat", "pause", "settings", "perspective"];
const TOUCH_ROW_STEP = 0.04;
const TOUCH_DPAD_PLACE = { sneak: [0.13, 0.76, 0.1], jump: [0.9, 0.78, 0.14] };
const TOUCH_MAX_CUSTOM = 32;
const TOUCH_PREFS_DEFAULT = {
  scheme: 0,
  sensitivity: 1,
  leftHanded: false,
  sprintButton: true,
  sprintToggle: true,
  sneakToggle: true,
  joystickSprint: true,
  dynamicJoystick: false,
  attackLook: true,
  layouts: {},
  custom: [],
};
const TOUCH_FLAGS = ["leftHanded", "sprintButton", "sprintToggle", "sneakToggle", "joystickSprint", "dynamicJoystick", "attackLook"];
function touchClamp(value, lo, hi, fallback) {
  const v = Number(value);
  return value !== undefined && value !== null && Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : fallback;
}
export function touchPrefsLoad() {
  let stored = {};
  try {
    stored = JSON.parse(localStorage.getItem(TOUCH_PREFS_KEY) ?? "{}") ?? {};
  } catch {}
  const p = { ...TOUCH_PREFS_DEFAULT, ...stored };
  p.scheme = Math.round(touchClamp(p.scheme, 0, TOUCH_SCHEMES.length - 1, 0));
  p.sensitivity = touchClamp(p.sensitivity, 0.1, 3, 1);
  for (const flag of TOUCH_FLAGS) if (typeof p[flag] !== "boolean") p[flag] = TOUCH_PREFS_DEFAULT[flag];
  p.layouts = p.layouts && typeof p.layouts === "object" && !Array.isArray(p.layouts) ? p.layouts : {};
  p.custom = Array.isArray(p.custom)
    ? p.custom.filter((c) => c && typeof c.id === "string" && typeof c.code === "string").slice(0, TOUCH_MAX_CUSTOM)
    : [];
  return p;
}
function touchPrefsSave(prefs) {
  try {
    localStorage.setItem(TOUCH_PREFS_KEY, JSON.stringify(prefs));
  } catch {}
}
function touchDefaultPlace(id, scheme) {
  if (TOUCH_SCHEMES[scheme].dpad && TOUCH_DPAD_PLACE[id]) return TOUCH_DPAD_PLACE[id];
  const row = TOUCH_CONTROLS.find((c) => c[0] === id);
  return row ? [row[2], row[3], row[4]] : [0.5, 0.42, 0.1];
}
function touchDefaultShown(id, prefs) {
  if (id === "attack" || id === "use") return TOUCH_SCHEMES[prefs.scheme].crosshair;
  if (id === "offhand" || id === "shield") return false;
  if (id === "sprint") return prefs.sprintButton;
  return true;
}
function touchPlace(prefs, id) {
  const saved = prefs.layouts[TOUCH_SCHEMES[prefs.scheme].id]?.[id] ?? {};
  const [x, y, size] = touchDefaultPlace(id, prefs.scheme);
  return {
    x: touchClamp(saved.x, 0.025, 0.975, x),
    y: touchClamp(saved.y, 0.025, 0.975, y),
    size: touchClamp(saved.size, 0.045, 0.45, size),
    opacity: touchClamp(saved.opacity, 0.1, 1, 0.65),
    shown: typeof saved.shown === "boolean" ? saved.shown : touchDefaultShown(id, prefs),
  };
}
function touchPlaceSet(prefs, id, patch) {
  const key = TOUCH_SCHEMES[prefs.scheme].id;
  prefs.layouts[key] ??= {};
  prefs.layouts[key][id] = { ...prefs.layouts[key][id], ...patch };
}
// The keys a custom button can hold: [code, key, label].
const TOUCH_KEY_CHOICES = (() => {
  const list = [];
  for (const c of "ABCDEFGHIJKLMNOPQRSTUVWXYZ") list.push([`Key${c}`, c.toLowerCase(), c]);
  for (let d = 1; d <= 10; d++) list.push([`Digit${d % 10}`, String(d % 10), String(d % 10)]);
  for (let f = 1; f <= 12; f++) list.push([`F${f}`, `F${f}`, `F${f}`]);
  list.push(
    ["Space", " ", "Space"], ["ShiftLeft", "Shift", "Shift"], ["ControlLeft", "Control", "Ctrl"],
    ["AltLeft", "Alt", "Alt"], ["Tab", "Tab", "Tab"], ["Escape", "Escape", "Esc"], ["Enter", "Enter", "Enter"],
    ["Backspace", "Backspace", "Bksp"], ["ArrowUp", "ArrowUp", "↑"], ["ArrowDown", "ArrowDown", "↓"],
    ["ArrowLeft", "ArrowLeft", "←"], ["ArrowRight", "ArrowRight", "→"], ["Backquote", "`", "`"],
    ["Minus", "-", "-"], ["Equal", "=", "="], ["BracketLeft", "[", "["], ["BracketRight", "]", "]"],
    ["Semicolon", ";", ";"], ["Quote", "'", "'"], ["Comma", ",", ","], ["Period", ".", "."], ["Slash", "/", "/"],
  );
  return list;
})();
// Icons horizon-android crops from Bedrock's gui.png (256x256): [x, y, w, h].
const TOUCH_ATLAS_OF = { chat: [200, 82, 18, 18], debug: [236, 82, 18, 18], perspective: [236, 46, 18, 18] };
// Starts the overlay for one Play. `env`: { wasm, canvas, root, settings }.
export function touchStart(env) {
  const { wasm, canvas, root } = env;
  const handle = { settings: env.settings, node: null, stopped: false };
  const cleanups = [];
  let textures = {};
  let overlay = null; // { node, frame(), destroy() }
  let lastEffective = null;
  let metaOriginal = null;
  let prefs = touchPrefsLoad();
  const listen = (target, type, fn, options) => {
    target.addEventListener(type, fn, options);
    touchStats.added += 1;
    cleanups.push(() => {
      target.removeEventListener(type, fn, options);
      touchStats.removed += 1;
    });
  };
  const scaleOf = () => Math.min(150, Math.max(50, Number(handle.settings.touchScale) || 100));
  // A fresh overlay for a changed scheme or a finished edit (outside the handler
  // that asked for it, which belongs to the old overlay).
  let rebuildTimer = 0;
  const rebuild = (options = {}) => {
    clearTimeout(rebuildTimer);
    rebuildTimer = setTimeout(() => {
      if (handle.stopped || !overlay) return;
      overlay.destroy();
      overlay = build(options);
      handle.node = overlay.node;
    }, 0);
  };
  // ---- the page while playing -------------------------------------------------
  const pageLock = () => {
    const meta = document.querySelector('meta[name="viewport"]');
    if (meta && metaOriginal === null) {
      metaOriginal = meta.getAttribute("content");
      meta.setAttribute("content", TOUCH_VIEWPORT_PLAY);
    }
    document.documentElement.style.overscrollBehavior = "none";
  };
  const pageUnlock = () => {
    const meta = document.querySelector('meta[name="viewport"]');
    if (meta && metaOriginal !== null) meta.setAttribute("content", metaOriginal);
    metaOriginal = null;
    document.documentElement.style.overscrollBehavior = "";
  };
  // ---- building the overlay ---------------------------------------------------
  function build(options = {}) {
    const call = (name, ...args) => {
      if (handle.stopped) return;
      try {
        wasm[name](...args);
      } catch (error) {
        console.warn(`touch: ${name} failed`, error);
      }
    };
    const own = []; // cleanups of this overlay only
    const ownListen = (target, type, fn, options) => {
      target.addEventListener(type, fn, options);
      touchStats.added += 1;
      own.push(() => {
        target.removeEventListener(type, fn, options);
        touchStats.removed += 1;
      });
    };
    const ownTimers = new Set();
    const ownLater = (fn, ms) => {
      const id = setTimeout(() => {
        ownTimers.delete(id);
        fn();
      }, ms);
      ownTimers.add(id);
      touchStats.timers += 1;
      return id;
    };
    const ownClear = (id) => {
      clearTimeout(id);
      ownTimers.delete(id);
    };
    let context = -1;
    let editing = null; // { draft, selected } while the layout editor is open
    const cur = () => editing?.draft ?? prefs;
    const scheme = TOUCH_SCHEMES[prefs.scheme];
    const sens = () => prefs.sensitivity;
    const node = touchEl("div", { id: "touch", "data-context": "3", "data-scheme": scheme.id });
    node.style.setProperty("--touch-scale", String(scaleOf() / 100));
    const textured = Object.keys(textures).length > 0;
    node.classList.toggle("tex", textured);
    // ---- keys the game has no touch name for: DOM key events on the canvas (winit
    // reads them as real keys, with the player's own key bindings).
    const held = new Map(); // code -> key
    const keyEvent = (code, key, down) => {
      if (down) held.set(code, key);
      else held.delete(code);
      try {
        canvas.dispatchEvent(new KeyboardEvent(down ? "keydown" : "keyup", { key, code, bubbles: true, cancelable: true }));
      } catch {}
    };
    const keyTap = (code, key) => {
      keyEvent(code, key, true);
      keyEvent(code, key, false);
    };
    // ---- dressing a button
    const icon = (el, name) => {
      const image = touchEl("span", { class: "touch-icon", "aria-hidden": "true" });
      const atlas = TOUCH_ATLAS_OF[name];
      if (atlas && textures.gui_atlas) {
        const [x, y, w, h] = atlas;
        image.classList.add("atlas");
        image.style.setProperty("--icon", `url("${textures.gui_atlas}")`);
        image.style.backgroundSize = `${(256 / w) * 100}% ${(256 / h) * 100}%`;
        image.style.backgroundPosition = `${(x / (256 - w)) * 100}% ${(y / (256 - h)) * 100}%`;
      } else if (TOUCH_ICON_OF[name] && textures[TOUCH_ICON_OF[name]]) {
        image.style.setProperty("--icon", `url("${textures[TOUCH_ICON_OF[name]]}")`);
      } else {
        return false;
      }
      el.classList.add("has-icon");
      el.append(image);
      return true;
    };
    // Every small button is Bedrock's dark HUD square (drawn in CSS, bevel and all).
    const frame = (el) => el.classList.add("mc-btn");
    const pix = (el, name) => {
      const image = touchEl("span", { class: "touch-icon pix", "aria-hidden": "true" });
      image.innerHTML = touchPixSvg(TOUCH_PIX[name]);
      el.classList.add("has-icon");
      el.append(image);
    };
    // A big textured control ([normal, pressed]) or a framed small one with an icon
    // or a text label.
    const button = (name, label, extra = "", { tex = TOUCH_TEXTURE_OF[name], text = null } = {}) => {
      const el = touchEl("button", { type: "button", class: `touch-btn touch-${name} ${extra}`.trim(), "aria-label": label, "data-btn": name });
      if (text !== null) {
        el.classList.add("text");
        el.append(touchEl("span", { class: "touch-label", text }));
        frame(el);
        return el;
      }
      el.append(touchGlyph(name));
      if (tex && textures[tex[0]]) {
        el.classList.add("has-tex");
        el.style.setProperty("--tex", `url("${textures[tex[0]]}")`);
        el.style.setProperty("--tex-down", `url("${textures[tex[1]] ?? textures[tex[0]]}")`);
      } else if (name in TOUCH_PIX) {
        frame(el);
        pix(el, name);
      } else if (name in TOUCH_ICON_OF || name in TOUCH_ATLAS_OF) {
        frame(el);
        icon(el, name);
      }
      return el;
    };
    // ---- the zones under the controls
    const lookZone = touchEl("div", { class: "touch-zone touch-look-zone touch-play" });
    const moveZone = touchEl("div", { class: "touch-zone touch-move-zone touch-play" });
    const menuZone = touchEl("div", { class: "touch-zone touch-menu-zone" });
    // Where a pointer event happened. Some Android browsers (Brave, seen with the debug
    // readout) report every touch's pointer events at 0,0, while their Touch Events
    // carry the real position. The overlay keeps the last Touch Event position of each
    // zone, and a pointer event without a position uses its zone's. Once a pointer
    // event has come without a position, this browser is "blind": the zones then follow
    // the fingers from Touch Events (onTouchMove), and their pointer events only start
    // and end a gesture.
    const zonePositions = new Map();
    const positionZones = [lookZone, moveZone, menuZone];
    const onTouchMove = new Map();
    let blind = false;
    const noteTouches = (event) => {
      for (const t of event.changedTouches) {
        const zone = positionZones.find((z) => z.contains(t.target));
        if (!zone) continue;
        const point = [t.clientX, t.clientY];
        zonePositions.set(zone, point);
        if (blind && event.type !== "touchend" && event.type !== "touchcancel") onTouchMove.get(zone)?.(point);
      }
      if (TOUCH_DEBUG) touchDebugTouch(event);
    };
    for (const type of ["touchstart", "touchmove", "touchend", "touchcancel"]) {
      ownListen(node, type, noteTouches, { capture: true, passive: true });
    }
    const pointOf = (event) => (touchHasPosition(event) ? [event.clientX, event.clientY] : null);
    const startPoint = (event, zone) => {
      const point = pointOf(event);
      if (point === null) {
        blind = true;
        zonePositions.delete(zone);
      }
      return point;
    };
    const lastPoint = (event, zone) => pointOf(event) ?? zonePositions.get(zone) ?? null;
    const releasers = [];
    // ---- the placed controls
    const controls = new Map(); // id -> { id, el, box: [x, y, w, h] in overlay px, place }
    const controlsLayer = touchEl("div", { class: "touch-controls touch-play" });
    let sprintLatched = false; // the Sprint toggle is on: the stick's edge leaves it alone
    const sprintAt = () => (prefs.joystickSprint && !sprintLatched ? 1 : 0.9);
    // Movement: a joystick (fixed at its place, or floating where the thumb lands) or
    // Bedrock's D-pad.
    let moveEl;
    if (!scheme.dpad) {
      const stick = touchEl("div", { class: "touch-stick touch-ctl", "data-ctl": "move" }, [touchEl("div", { class: "touch-knob" })]);
      if (textures.joystick_frame) stick.style.setProperty("--tex-frame", `url("${textures.joystick_frame}")`);
      if (textures.joystick_knob) stick.style.setProperty("--tex-knob", `url("${textures.joystick_knob}")`);
      if (textures.joystick_frame && textures.joystick_knob) stick.classList.add("has-tex");
      const knob = stick.firstChild;
      moveEl = stick;
      positionZones.push(stick);
      let id = null;
      let origin = null; // the stick's centre in viewport px, once known
      const box = () => controls.get("move").box;
      const home = () => {
        const r = node.getBoundingClientRect();
        const b = box();
        return [r.left + b[0] + b[2] / 2, r.top + b[1] + b[3] / 2];
      };
      const place = (point) => {
        const r = node.getBoundingClientRect();
        const b = box();
        stick.style.left = `${point[0] - r.left - b[2] / 2}px`;
        stick.style.top = `${point[1] - r.top - b[3] / 2}px`;
        origin = point;
        if (TOUCH_DEBUG) touchDebugShow(point, r, stick, blind);
      };
      const set = (point) => {
        if (origin === null) {
          if (prefs.dynamicJoystick) place(point);
          else origin = home();
        }
        const radius = box()[2] * 0.4;
        let dx = point[0] - origin[0];
        let dy = point[1] - origin[1];
        const length = Math.hypot(dx, dy);
        if (length > radius) {
          dx = (dx / length) * radius;
          dy = (dy / length) * radius;
        }
        knob.style.transform = `translate(${dx}px, ${dy}px)`;
        const k = sprintAt();
        stick.classList.toggle("sprint", k === 1 && Math.hypot(dx, dy) / radius >= 0.95);
        stick.classList.add("pressed");
        call("touch_move", (dx / radius) * k, (-dy / radius) * k);
      };
      const end = (event) => {
        if (id === null || (event && event.pointerId !== id)) return;
        id = null;
        origin = null;
        stick.classList.remove("sprint", "pressed");
        knob.style.transform = "";
        if (prefs.dynamicJoystick) layoutAll();
        call("touch_move", 0, 0);
      };
      const begin = (zone) => (event) => {
        if (id !== null) return;
        event.preventDefault();
        event.stopPropagation();
        id = event.pointerId;
        try {
          zone.setPointerCapture(id);
        } catch {}
        origin = null;
        const point = startPoint(event, zone);
        if (point) set(point);
      };
      for (const zone of prefs.dynamicJoystick ? [moveZone, stick] : [stick]) {
        ownListen(zone, "pointerdown", begin(zone));
        ownListen(zone, "pointermove", (event) => {
          if (event.pointerId !== id) return;
          const point = pointOf(event);
          if (point) set(point);
        });
        onTouchMove.set(zone, (point) => {
          if (id !== null) set(point);
        });
        ownListen(zone, "pointerup", end);
        ownListen(zone, "pointercancel", end);
        ownListen(zone, "lostpointercapture", end);
      }
      releasers.push(() => end(null));
    } else {
      const dpad = touchEl("div", { class: "touch-dpad touch-ctl", "data-ctl": "move" });
      const vectors = { up: [0, 1], up_left: [-1, 1], up_right: [1, 1], left: [-1, 0], right: [1, 0], down: [0, -1] };
      const cells = {};
      for (const name of Object.keys(vectors)) {
        const cell = touchEl("span", { class: `touch-dcell d-${name}`, "aria-hidden": "true" });
        if (textures[`controls_${name}`]) {
          cell.classList.add("has-tex");
          cell.style.setProperty("--tex", `url("${textures[`controls_${name}`]}")`);
          cell.style.setProperty("--tex-down", `url("${textures[`controls_${name}_pressed`] ?? textures[`controls_${name}`]}")`);
        }
        cells[name] = cell;
        dpad.append(cell);
      }
      moveEl = dpad;
      positionZones.push(dpad);
      let id = null;
      let dir = null;
      const dirAt = (point) => {
        const r = dpad.getBoundingClientRect();
        const dx = point[0] - (r.left + r.width / 2);
        const dy = r.top + r.height / 2 - point[1];
        if (Math.hypot(dx, dy) < r.width * 0.12) return null;
        const a = (Math.atan2(dy, dx) * 180) / Math.PI;
        if (a >= 67.5 && a < 112.5) return "up";
        if (a >= 22.5 && a < 67.5) return "up_right";
        if (a >= 112.5 && a < 157.5) return "up_left";
        if (a >= -67.5 && a < 22.5) return "right";
        if (a >= 157.5 || a < -112.5) return "left";
        return "down";
      };
      const setDir = (next) => {
        if (next === dir) return;
        dir = next;
        for (const [name, cell] of Object.entries(cells)) cell.classList.toggle("pressed", name === dir);
        dpad.classList.toggle("diag", dir === "up" || dir === "up_left" || dir === "up_right");
        dpad.classList.toggle("pressed", dir !== null);
        const v = dir ? vectors[dir] : [0, 0];
        // Below the stick's sprint edge: the D-pad walks, as Bedrock's does.
        const k = v[0] && v[1] ? 0.9 / Math.SQRT2 : 0.9;
        call("touch_move", v[0] * k, v[1] * k);
      };
      const end = (event) => {
        if (id === null || (event && event.pointerId !== id)) return;
        id = null;
        setDir(null);
      };
      ownListen(dpad, "pointerdown", (event) => {
        if (id !== null) return;
        event.preventDefault();
        event.stopPropagation();
        id = event.pointerId;
        try {
          dpad.setPointerCapture(id);
        } catch {}
        const point = startPoint(event, dpad);
        if (point) setDir(dirAt(point));
      });
      ownListen(dpad, "pointermove", (event) => {
        if (event.pointerId !== id) return;
        const point = pointOf(event);
        if (point) setDir(dirAt(point));
      });
      onTouchMove.set(dpad, (point) => {
        if (id !== null) setDir(dirAt(point));
      });
      ownListen(dpad, "pointerup", end);
      ownListen(dpad, "pointercancel", end);
      ownListen(dpad, "lostpointercapture", end);
      releasers.push(() => end(null));
    }
    controlsLayer.append(moveEl);
    controls.set("move", { id: "move", el: moveEl });
    // A button held while pressed; `look`: dragging it also turns the camera.
    const hold = (el, down, up, look = false) => {
      let id = null;
      let last = null;
      const end = (event) => {
        if (id === null || (event && event.pointerId !== id)) return;
        id = null;
        last = null;
        el.classList.remove("pressed");
        up();
      };
      const moved = (point) => {
        if (!look) return;
        if (last === null) {
          last = point;
          return;
        }
        const dx = point[0] - last[0];
        const dy = point[1] - last[1];
        last = point;
        if (dx || dy) call("touch_look", dx * sens(), dy * sens());
      };
      ownListen(el, "pointerdown", (event) => {
        if (id !== null) return;
        event.preventDefault();
        event.stopPropagation();
        id = event.pointerId;
        try {
          el.setPointerCapture(id);
        } catch {}
        last = pointOf(event);
        if (last === null) blind = true;
        el.classList.add("pressed");
        down();
      });
      ownListen(el, "pointermove", (event) => {
        if (event.pointerId !== id) return;
        const point = pointOf(event);
        if (point) moved(point);
      });
      if (look) {
        positionZones.push(el);
        onTouchMove.set(el, (point) => {
          if (id !== null) moved(point);
        });
      }
      ownListen(el, "pointerup", end);
      ownListen(el, "pointercancel", end);
      ownListen(el, "lostpointercapture", end);
      return () => end(null);
    };
    // A button that is one press: it runs on release over it.
    const tap = (el, run) => {
      ownListen(el, "pointerdown", (event) => {
        event.preventDefault();
        event.stopPropagation();
        el.classList.add("pressed");
      });
      const done = () => el.classList.remove("pressed");
      ownListen(el, "pointerup", (event) => {
        if (!el.classList.contains("pressed")) return;
        event.preventDefault();
        event.stopPropagation();
        done();
        run();
      });
      ownListen(el, "pointercancel", done);
      ownListen(el, "pointerleave", done);
      ownListen(el, "click", (event) => event.preventDefault());
    };
    // A button that stays on until pressed again.
    const relatch = []; // puts latched toggles back after the game saw a real focus loss
    const toggle = (el, set) => {
      let on = false;
      const flip = (next) => {
        on = next;
        el.classList.toggle("on", on);
        el.setAttribute("aria-pressed", String(on));
        set(on);
      };
      relatch.push(() => {
        if (on) set(true);
      });
      el.setAttribute("aria-pressed", "false");
      ownListen(el, "pointerdown", (event) => {
        event.preventDefault();
        event.stopPropagation();
        flip(!on);
      });
      ownListen(el, "click", (event) => event.preventDefault());
      releasers.push(() => {
        if (on) flip(false);
      });
    };
    const key = (name) => () => {
      call("touch_button", name, true);
      call("touch_button", name, false);
    };
    const add = (id, el) => {
      el.classList.add("touch-ctl");
      el.dataset.ctl = id;
      controlsLayer.append(el);
      controls.set(id, { id, el });
      return el;
    };
    const dpadTex = (name) => (scheme.dpad ? [`controls_${name}_dpad`, `controls_${name}_dpad_pressed`] : TOUCH_TEXTURE_OF[name]);
    {
      const sprint = add("sprint", button("sprint", "Sprint"));
      if (prefs.sprintToggle) {
        toggle(sprint, (on) => {
          sprintLatched = on;
          call("touch_button", "sprint", on);
        });
      }
      else releasers.push(hold(sprint, () => call("touch_button", "sprint", true), () => call("touch_button", "sprint", false)));
      const jump = add("jump", button("jump", "Jump", "", { tex: dpadTex("jump") }));
      releasers.push(hold(jump, () => call("touch_button", "jump", true), () => call("touch_button", "jump", false)));
      // Sneak: a toggle (it stays down until pressed again) unless Touch settings say hold.
      const sneak = add("sneak", button("sneak", "Sneak", "", { tex: dpadTex("sneak") }));
      if (prefs.sneakToggle) toggle(sneak, (on) => call("touch_button", "sneak", on));
      else releasers.push(hold(sneak, () => call("touch_button", "sneak", true), () => call("touch_button", "sneak", false)));
      const attack = add("attack", button("attack", "Attack"));
      releasers.push(hold(attack, () => call("touch_attack", true), () => call("touch_attack", false), prefs.attackLook));
      const use = add("use", button("use", "Use or place"));
      releasers.push(hold(use, () => call("touch_use", true), () => call("touch_use", false), prefs.attackLook));
      const shield = add("shield", button("shield", "Raise shield", "", { text: "Shield" }));
      releasers.push(hold(shield, () => call("touch_use", true), () => call("touch_use", false)));
      const offhand = add("offhand", button("offhand", "Swap hands", "", { text: "Swap" }));
      tap(offhand, () => keyTap("KeyF", "f"));
      tap(add("pause", button("pause", "Pause")), () => call("touch_back"));
      tap(add("inventory", button("inventory", "Inventory")), key("inventory"));
      tap(add("chat", button("chat", "Chat")), () => {
        armKeyboard();
        key("chat")();
      });
      tap(add("perspective", button("perspective", "Change camera")), key("perspective"));
      tap(add("settings", button("settings", "Touch settings")), () => openPanel());
      const more = add("more", button("more", "More keys"));
      more.setAttribute("aria-expanded", "false");
      tap(more, () => (drawer.hidden ? openDrawer() : closeDrawer()));
    }
    // Custom keys: the key is held while the finger is down.
    const addCustom = (custom) => {
      const el = add(custom.id, button("custom", `Key ${custom.label}`, "", { text: custom.label }));
      releasers.push(hold(el, () => keyEvent(custom.code, custom.key, true), () => keyEvent(custom.code, custom.key, false)));
      return el;
    };
    for (const custom of prefs.custom) addCustom(custom);
    // Places every control from the layout (the editor's draft while editing).
    // On a narrow screen the default top row's buttons, placed as fractions of the width,
    // would cover each other: spread them about Pause until they clear. A row the player
    // has edited is left as saved.
    function spreadTopRow(W, p) {
      const saved = p.layouts[TOUCH_SCHEMES[p.scheme].id] ?? {};
      const row = TOUCH_ROW.map((id) => controls.get(id)).filter(Boolean);
      if (row.length < 2 || TOUCH_ROW.some((id) => saved[id]?.x !== undefined || saved[id]?.y !== undefined)) return;
      const wide = Math.max(...row.map((c) => Math.max(c.box[2], c.el.offsetWidth))) + 4;
      const k = wide / (TOUCH_ROW_STEP * W);
      if (k <= 1) return;
      for (const c of row) {
        const offset = (p.leftHanded ? -1 : 1) * (c.place.x - 0.5);
        const cx = Math.min(W - wide / 2, Math.max(wide / 2, (0.5 + offset * k) * W));
        c.box[0] = cx - c.box[2] / 2;
        c.el.style.left = `${c.box[0]}px`;
      }
    }
    function layoutAll() {
      const W = node.clientWidth;
      const H = node.clientHeight;
      if (!W || !H) return;
      const p = cur();
      const unit = Math.min(W, H) * (scaleOf() / 100);
      for (const c of controls.values()) {
        const place = touchPlace(p, c.id);
        c.place = place;
        // A finger needs 44 px, whatever the screen's short side.
        const px = c.id === "move" ? place.size * unit : Math.max(44, place.size * unit);
        const x = p.leftHanded ? 1 - place.x : place.x;
        const cx = Math.min(W - px / 2, Math.max(px / 2, x * W));
        const cy = Math.min(H - px / 2, Math.max(px / 2, place.y * H));
        c.box = [cx - px / 2, cy - px / 2, px, px];
        c.el.style.left = `${c.box[0]}px`;
        c.el.style.top = `${c.box[1]}px`;
        c.el.style.width = `${px}px`;
        c.el.style.height = `${px}px`;
        c.el.style.setProperty("--px", `${px}px`);
        c.el.style.opacity = String(place.opacity);
        c.el.hidden = !place.shown;
      }
      spreadTopRow(W, p);
      // The floating joystick starts on the movement side.
      moveZone.classList.toggle("right", p.leftHanded);
      moveZone.hidden = !prefs.dynamicJoystick || scheme.dpad;
    }
    // Look: drag turns. Tap schemes: a short tap uses, a still hold attacks.
    {
      let id = null;
      let last = [0, 0];
      let start = [0, 0];
      let began = 0;
      let travelled = 0;
      let timer = 0;
      let holding = false;
      const tapping = !scheme.crosshair;
      const end = (event) => {
        if (id === null || (event && event.pointerId !== id)) return;
        id = null;
        ownClear(timer);
        if (holding) {
          holding = false;
          call("touch_attack", false);
        } else if (tapping && event?.type === "pointerup" && event.timeStamp - began < TOUCH_TAP_MS && travelled < TOUCH_SLOP) {
          touchStats.taps += 1;
          call("touch_use", true);
          call("touch_use", false);
        }
      };
      ownListen(lookZone, "pointerdown", (event) => {
        if (id !== null) return;
        event.preventDefault();
        id = event.pointerId;
        try {
          lookZone.setPointerCapture(id);
        } catch {}
        last = start = startPoint(event, lookZone);
        began = event.timeStamp;
        travelled = 0;
        if (tapping) {
          timer = ownLater(() => {
            if (id !== null && travelled < TOUCH_SLOP) {
              holding = true;
              touchStats.holds += 1;
              call("touch_attack", true);
            }
          }, TOUCH_HOLD_MS);
        }
      });
      const drag = (point) => {
        if (last === null) {
          last = start = point;
          return;
        }
        const dx = point[0] - last[0];
        const dy = point[1] - last[1];
        last = point;
        travelled = Math.max(travelled, Math.hypot(point[0] - start[0], point[1] - start[1]));
        if (dx || dy) call("touch_look", dx * sens(), dy * sens());
      };
      ownListen(lookZone, "pointermove", (event) => {
        if (event.pointerId !== id) return;
        const point = pointOf(event);
        if (point) drag(point);
      });
      onTouchMove.set(lookZone, (point) => {
        if (id !== null) drag(point);
      });
      ownListen(lookZone, "pointerup", end);
      ownListen(lookZone, "pointercancel", end);
      ownListen(lookZone, "lostpointercapture", end);
      releasers.push(() => end(null));
    }
    // Menus: a touch is the mouse. A second finger scrolls. The "right click" chip makes
    // the next press a right click (split a stack).
    let rightNext = false;
    const rightChip = button("split", "Right click on the next touch", "touch-rmb touch-menu-only");
    ownListen(rightChip, "click", (event) => {
      event.preventDefault();
      rightNext = !rightNext;
      rightChip.classList.toggle("on", rightNext);
      rightChip.setAttribute("aria-pressed", String(rightNext));
    });
    rightChip.setAttribute("aria-pressed", "false");
    {
      const pointers = new Map();
      let main = null;
      let scrollBy = 0;
      const rect = () => canvas.getBoundingClientRect();
      // Canvas pixels (the renderer's), which are not CSS pixels on a dense screen.
      const at = (point) => {
        const box = rect();
        const k = box.width ? canvas.width / box.width : 1;
        return [(point[0] - box.left) * k, (point[1] - box.top) * k];
      };
      // The menus find what is under the cursor when they draw: the cursor goes there
      // first, and the press follows a couple of frames later.
      const menuPress = (press, point) => {
        const [x, y] = at(point);
        press.at = [x, y];
        call("touch_pointer", x, y, 1, press.button);
        press.pressed = new Promise((done) => {
          requestAnimationFrame(() => requestAnimationFrame(() => {
            call("touch_pointer", x, y, 0, press.button);
            done();
          }));
        });
      };
      const menuMove = (point) => {
        if (main === null) return;
        if (main.pressed === null) {
          menuPress(main, point);
          return;
        }
        const [x, y] = at(point);
        call("touch_pointer", x, y, 1, main.button);
      };
      onTouchMove.set(menuZone, menuMove);
      ownListen(menuZone, "pointerdown", (event) => {
        event.preventDefault();
        pointers.set(event.pointerId, event.clientY);
        try {
          menuZone.setPointerCapture(event.pointerId);
        } catch {}
        if (main === null) {
          main = { id: event.pointerId, button: rightNext ? 2 : 0, pressed: null };
          const point = startPoint(event, menuZone);
          if (point) menuPress(main, point);
          if (rightNext) {
            rightNext = false;
            rightChip.classList.remove("on");
            rightChip.setAttribute("aria-pressed", "false");
          }
        }
      });
      ownListen(menuZone, "pointermove", (event) => {
        if (!pointers.has(event.pointerId)) return;
        if (event.pointerId === main?.id) {
          const point = pointOf(event);
          if (point) menuMove(point);
        } else if (touchHasPosition(event)) {
          // The second finger: its vertical travel scrolls (about 24 px a line).
          scrollBy += event.clientY - pointers.get(event.pointerId);
          while (Math.abs(scrollBy) >= 24) {
            call("touch_scroll", Math.sign(scrollBy));
            scrollBy -= Math.sign(scrollBy) * 24;
          }
        }
        pointers.set(event.pointerId, event.clientY);
      });
      const up = (event) => {
        if (!pointers.has(event.pointerId)) return;
        pointers.delete(event.pointerId);
        if (event.pointerId === main?.id) {
          const done = main;
          main = null;
          const point = lastPoint(event, menuZone);
          if (done.pressed === null && point) menuPress(done, point);
          if (done.pressed !== null) {
            const [x, y] = point ? at(point) : done.at;
            done.pressed.then(() => call("touch_pointer", x, y, 2, done.button));
          }
          // A screen that already takes text: a tap raises the keyboard in this gesture.
          armKeyboard(context === 2);
        }
        if (pointers.size === 0) scrollBy = 0;
      };
      ownListen(menuZone, "pointerup", up);
      ownListen(menuZone, "pointercancel", up);
      ownListen(menuZone, "lostpointercapture", up);
      releasers.push(() => {
        if (main && main.pressed !== null) {
          const done = main;
          const [x, y] = done.at;
          done.pressed.then(() => call("touch_pointer", x, y, 2, done.button));
        }
        main = null;
        pointers.clear();
      });
    }
    // Behind a screen: back and full screen, top right (not part of the layout).
    const menuBar = touchEl("div", { class: "touch-menubar" });
    const back = button("back", "Back", "touch-menu-only");
    const fullscreen = button("fullscreen", "Full screen");
    tap(back, () => call("touch_back"));
    tap(fullscreen, () => touchFullscreenToggle());
    menuBar.append(back, fullscreen);
    // ---- hotbar strip over the game's own hotbar
    const strip = touchEl("div", { class: "touch-hotbar touch-play", role: "group", "aria-label": "Hotbar" });
    const slots = [];
    for (let i = 0; i < 9; i++) slots.push(touchEl("button", { type: "button", class: "touch-slot", "aria-label": `Hotbar slot ${i + 1}`, "data-slot": String(i) }));
    strip.append(...slots);
    {
      let id = null;
      let from = 0;
      let swiped = false;
      let startSlot = 0;
      const slotWidth = () => strip.getBoundingClientRect().width / 9 || 40;
      const slotAt = (event) => {
        const box = strip.getBoundingClientRect();
        return Math.min(8, Math.max(0, Math.floor(((event.clientX - box.left) / box.width) * 9)));
      };
      ownListen(strip, "pointerdown", (event) => {
        if (id !== null) return;
        event.preventDefault();
        event.stopPropagation();
        id = event.pointerId;
        try {
          strip.setPointerCapture(id);
        } catch {}
        swiped = false;
        if (touchHasPosition(event)) {
          from = event.clientX;
          startSlot = slotAt(event);
        } else {
          blind = true;
          zonePositions.delete(strip);
          from = null;
          const slot = event.target.closest?.("[data-slot]");
          startSlot = slot ? Number(slot.dataset.slot) : 0;
        }
      });
      const swipe = (x) => {
        if (from === null) {
          from = x;
          return;
        }
        const moved = x - from;
        if (Math.abs(moved) >= slotWidth()) {
          swiped = true;
          call("touch_hotbar_step", moved < 0);
          from = x;
        }
      };
      ownListen(strip, "pointermove", (event) => {
        if (event.pointerId !== id || !touchHasPosition(event)) return;
        swipe(event.clientX);
      });
      positionZones.push(strip);
      onTouchMove.set(strip, (point) => {
        if (id !== null) swipe(point[0]);
      });
      const end = (event) => {
        if (event.pointerId !== id) return;
        id = null;
        if (!swiped && event.type === "pointerup") call("touch_hotbar", startSlot);
      };
      ownListen(strip, "pointerup", end);
      ownListen(strip, "pointercancel", end);
      ownListen(strip, "lostpointercapture", end);
    }
    // ---- panels: plain HTML in the overlay; they scroll and take ordinary clicks.
    const sheet = (cls, title) => {
      const el = touchEl("div", { class: `touch-sheet ${cls}`, hidden: "", role: "dialog", "aria-label": title });
      ownListen(el, "pointerdown", (event) => event.stopPropagation());
      return el;
    };
    // A press on a panel button must not move keyboard focus off the game canvas: the
    // game reads that blur as "window unfocused" and keeps opening its pause menu.
    const refocus = () => {
      const active = document.activeElement;
      if (active && active !== canvas && active !== document.body && active.tagName !== "INPUT") active.blur();
      if (document.activeElement !== canvas) {
        try {
          canvas.focus({ preventScroll: true });
        } catch {}
      }
    };
    const chip = (text, run, cls = "") => {
      const el = touchEl("button", { type: "button", class: `touch-chip ${cls}`.trim(), text, tabindex: "-1" });
      ownListen(el, "mousedown", (event) => event.preventDefault());
      ownListen(el, "click", (event) => {
        event.preventDefault();
        run(el);
        refocus();
      });
      return el;
    };
    // Touching anything in the overlay gives the game its focus back (winit then sends
    // Focused(true) before the 500 ms pause timer fires).
    ownListen(node, "pointerdown", () => {
      if (document.activeElement !== canvas && !document.activeElement?.matches?.("input, textarea")) refocus();
    }, { capture: true });
    ownListen(canvas, "focus", () => {
      for (const again of relatch) again();
    });
    ownListen(node, "focusin", (event) => {
      if (!event.target?.matches?.("input, textarea")) refocus();
    });
    const head = (title, close) => {
      const x = chip("✕", close, "touch-close");
      x.setAttribute("aria-label", "Close");
      return touchEl("div", { class: "touch-sheet-head" }, [touchEl("h2", { text: title }), x]);
    };
    const range = (label, min, max, step, value, show, onInput) => {
      const out = touchEl("output", { text: show(value) });
      const input = touchEl("input", { type: "range", min: String(min), max: String(max), step: String(step), value: String(value), "aria-label": label });
      ownListen(input, "input", () => {
        out.textContent = show(Number(input.value));
        onInput(Number(input.value));
      });
      return touchEl("label", { class: "touch-range" }, [touchEl("span", { text: label }), input, out]);
    };
    const check = (label, on, set) => {
      const el = chip(label, () => {
        const next = el.getAttribute("aria-pressed") !== "true";
        el.setAttribute("aria-pressed", String(next));
        set(next);
      }, "touch-check");
      el.setAttribute("aria-pressed", String(on));
      return el;
    };
    // The "..." drawer: the keys a phone has no button for.
    const drawer = sheet("touch-drawer touch-play", "More keys");
    let holdF3 = false;
    {
      const fkeys = touchEl("div", { class: "touch-keys" });
      for (let f = 1; f <= 12; f++) fkeys.append(chip(`F${f}`, () => keyTap(`F${f}`, `F${f}`)));
      const f3 = check("Hold F3", false, (on) => {
        holdF3 = on;
        keyEvent("F3", "F3", on);
      });
      drawer.append(
        head("More", () => closeDrawer()),
        fkeys,
        touchEl("div", { class: "touch-row" }, [
          f3,
          chip("Drop item", key("drop")),
          chip("Swap hands", () => keyTap("KeyF", "f")),
          chip("Full screen", () => touchFullscreenToggle()),
        ]),
        touchEl("div", { class: "touch-row" }, [
          chip("Customize layout", () => openEditor(), "primary"),
          chip("Touch settings", () => openPanel()),
        ]),
      );
      releasers.push(() => {
        if (holdF3) {
          holdF3 = false;
          f3.setAttribute("aria-pressed", "false");
          keyEvent("F3", "F3", false);
        }
      });
    }
    function openDrawer() {
      closePanel();
      drawer.hidden = false;
      // Bedrock's "..." menu drops down from its own button.
      const more = controls.get("more");
      const W = node.clientWidth;
      const width = Math.min(430, W - 16);
      const left = Math.min(W - width - 8, Math.max(8, more.box[0] + more.box[2] / 2 - width / 2));
      drawer.style.width = `${width}px`;
      drawer.style.left = `${left}px`;
      drawer.style.top = `${more.box[1] + more.box[3] + 6}px`;
      drawer.style.maxHeight = `${node.clientHeight - more.box[1] - more.box[3] - 14}px`;
      controls.get("more").el.setAttribute("aria-expanded", "true");
    }
    function closeDrawer() {
      drawer.hidden = true;
      controls.get("more")?.el.setAttribute("aria-expanded", "false");
    }
    // Touch settings (horizon-android's Options > Controls > Touch Controls).
    const panel = sheet("touch-panel touch-play", "Touch controls");
    const save = (patch, structural = false) => {
      prefs = { ...prefs, ...patch };
      touchPrefsSave(prefs);
      if (structural) rebuild({ panel: true });
      else layoutAll();
    };
    {
      const schemes = touchEl("div", { class: "touch-row" });
      TOUCH_SCHEMES.forEach((s, i) => {
        const el = chip(s.label, () => save({ scheme: i }, true), "touch-check");
        el.setAttribute("aria-pressed", String(i === prefs.scheme));
        schemes.append(el);
      });
      const scaleSave = (value) => {
        handle.settings = { ...handle.settings, touchScale: value };
        try {
          const storeKey = "horizon.launcher.settings";
          const stored = JSON.parse(localStorage.getItem(storeKey) ?? "{}") ?? {};
          localStorage.setItem(storeKey, JSON.stringify({ ...stored, touchScale: value }));
        } catch {}
        try {
          wasm.set_touch(true, value);
        } catch {}
        node.style.setProperty("--touch-scale", String(value / 100));
        layoutAll();
      };
      panel.append(
        head("Touch controls", () => closePanel()),
        touchEl("h3", { text: "Control scheme" }),
        schemes,
        range("Look sensitivity", 10, 300, 5, Math.round(prefs.sensitivity * 100), (v) => `${v}%`, (v) => save({ sensitivity: v / 100 })),
        range("Button size", 50, 150, 5, scaleOf(), (v) => `${v}%`, scaleSave),
        touchEl("h3", { text: "Options" }),
        touchEl("div", { class: "touch-row" }, [
          check("Left-handed", prefs.leftHanded, (on) => save({ leftHanded: on })),
          check("Sprint button", prefs.sprintButton, (on) => {
            // The setting is the default; drop each scheme's own choice for sprint.
            for (const layout of Object.values(prefs.layouts)) if (layout?.sprint) delete layout.sprint.shown;
            save({ sprintButton: on });
          }),
          check("Toggle sprint (tap on/off)", prefs.sprintToggle, (on) => save({ sprintToggle: on }, true)),
          check("Toggle sneak (tap on/off)", prefs.sneakToggle, (on) => save({ sneakToggle: on }, true)),
          check("Sprint at joystick edge", prefs.joystickSprint, (on) => save({ joystickSprint: on })),
          check("Floating joystick", prefs.dynamicJoystick, (on) => save({ dynamicJoystick: on }, true)),
          check("Attack/use buttons turn camera", prefs.attackLook, (on) => save({ attackLook: on }, true)),
        ]),
        touchEl("div", { class: "touch-row" }, [
          chip("Customize layout", () => openEditor(), "primary"),
          chip("Reset this layout", () => {
            delete prefs.layouts[scheme.id];
            save({});
          }),
        ]),
      );
    }
    function openPanel() {
      closeDrawer();
      for (const release of releasers) release();
      panel.hidden = false;
    }
    function closePanel() {
      panel.hidden = true;
    }
    // ---- the layout editor: drag a control to move it; the bar sizes, fades,
    // removes and adds them. Done saves, Cancel restores.
    const editLayer = touchEl("div", { class: "touch-edit-layer", hidden: "" });
    const editBar = touchEl("div", { class: "touch-edit-bar", hidden: "", role: "toolbar", "aria-label": "Customize layout" });
    ownListen(editBar, "pointerdown", (event) => event.stopPropagation());
    const addSheet = sheet("touch-add", "Add buttons");
    const keySheet = sheet("touch-keypick", "Choose a key");
    const editName = touchEl("strong", { class: "touch-edit-name", text: "Tap or drag a button" });
    const sizeRow = range("Size", 45, 450, 5, 100, (v) => `${Math.round(v / 10)}`, (v) => {
      if (editing?.selected) touchPlaceSet(editing.draft, editing.selected, { size: v / 1000 });
      layoutAll();
    });
    const opRow = range("Opacity", 10, 100, 5, 65, (v) => `${v}%`, (v) => {
      if (editing?.selected) touchPlaceSet(editing.draft, editing.selected, { opacity: v / 100 });
      layoutAll();
    });
    const removeChip = chip("Remove", () => {
      const id = editing?.selected;
      if (!id || id === "move") return;
      const custom = editing.draft.custom.findIndex((c) => c.id === id);
      if (custom >= 0) {
        editing.draft.custom.splice(custom, 1);
        for (const layout of Object.values(editing.draft.layouts)) delete layout?.[id];
        controls.get(id)?.el.remove();
        controls.delete(id);
      } else {
        touchPlaceSet(editing.draft, id, { shown: false });
      }
      select(null);
      layoutAll();
    }, "danger");
    const keyChip = chip("Change key", () => openKeys(editing?.selected));
    {
      const flip = chip("⇅", () => editBar.classList.toggle("bottom"), "touch-flip");
      flip.setAttribute("aria-label", "Move this bar");
      editBar.append(
        touchEl("div", { class: "touch-row" }, [
          editName,
          chip("Add buttons…", () => openAdd()),
          chip("Reset", () => {
            delete editing.draft.layouts[scheme.id];
            select(null);
            layoutAll();
          }),
          chip("Cancel", () => closeEditor(false)),
          chip("Done", () => closeEditor(true), "primary"),
          flip,
        ]),
        touchEl("div", { class: "touch-row touch-edit-sel" }, [sizeRow, opRow, keyChip, removeChip]),
      );
    }
    function select(id) {
      if (!editing) return;
      editing.selected = id;
      for (const c of controls.values()) c.el.classList.toggle("sel", c.id === id);
      editBar.classList.toggle("has-sel", id !== null);
      const custom = editing.draft.custom.find((c) => c.id === id);
      keyChip.hidden = !custom;
      removeChip.hidden = id === "move";
      if (id === null) {
        editName.textContent = "Tap or drag a button";
        return;
      }
      const place = touchPlace(editing.draft, id);
      editName.textContent = custom ? `Key ${custom.label}` : (TOUCH_CONTROLS.find((c) => c[0] === id)?.[1] ?? id);
      sizeRow.querySelector("input").value = String(Math.round(place.size * 1000));
      sizeRow.querySelector("output").textContent = String(Math.round(place.size * 100));
      opRow.querySelector("input").value = String(Math.round(place.opacity * 100));
      opRow.querySelector("output").textContent = `${Math.round(place.opacity * 100)}%`;
    }
    function openAdd() {
      const list = touchEl("div", { class: "touch-row" });
      for (const [id, label] of TOUCH_CONTROLS) {
        if (touchPlace(editing.draft, id).shown) continue;
        list.append(chip(label, () => {
          touchPlaceSet(editing.draft, id, { shown: true });
          addSheet.hidden = true;
          layoutAll();
          select(id);
        }));
      }
      if (!list.childElementCount) list.append(touchEl("p", { class: "touch-note", text: "Every built-in button is already on screen." }));
      const full = editing.draft.custom.length >= TOUCH_MAX_CUSTOM;
      addSheet.replaceChildren(
        head("Add buttons", () => (addSheet.hidden = true)),
        touchEl("h3", { text: "Built-in" }),
        list,
        touchEl("h3", { text: "Custom key" }),
        touchEl("p", { class: "touch-note", text: "A button that holds a keyboard key while your finger is down, using your key bindings." }),
        full ? touchEl("p", { class: "touch-note", text: `Up to ${TOUCH_MAX_CUSTOM} custom buttons.` }) : chip("Add a custom key…", () => openKeys(null), "primary"),
      );
      addSheet.hidden = false;
    }
    // Picks a key for a new custom button (`id` null) or an existing one. A physical
    // key pressed while it is open is taken too.
    let keySheetOff = null;
    function openKeys(id) {
      if (!editing) return;
      const pick = ([code, keyName, label]) => {
        keySheet.hidden = true;
        keySheetOff?.();
        addSheet.hidden = true;
        const custom = editing.draft.custom.find((c) => c.id === id);
        if (custom) {
          Object.assign(custom, { code, key: keyName, label });
          // The old button holds its old key until Done rebuilds it.
          controls.get(id).el.querySelector(".touch-label").textContent = label;
          select(id);
          return;
        }
        const made = { id: `k${Date.now().toString(36)}${Math.random().toString(36).slice(2, 5)}`, code, key: keyName, label };
        editing.draft.custom.push(made);
        addCustom(made);
        layoutAll();
        select(made.id);
      };
      const grid = touchEl("div", { class: "touch-keys" });
      for (const choice of TOUCH_KEY_CHOICES) grid.append(chip(choice[2], () => pick(choice)));
      keySheet.replaceChildren(
        head("Choose a key", () => {
          keySheet.hidden = true;
          keySheetOff?.();
        }),
        touchEl("p", { class: "touch-note", text: "Tap a key, or press one on a keyboard." }),
        grid,
      );
      keySheetOff?.();
      const physical = (event) => {
        if (!event.code || event.repeat || !event.isTrusted) return;
        event.preventDefault();
        event.stopPropagation();
        const known = TOUCH_KEY_CHOICES.find((c) => c[0] === event.code);
        pick(known ?? [event.code, event.key, event.key.length === 1 ? event.key.toUpperCase() : event.code]);
      };
      globalThis.addEventListener("keydown", physical, true);
      touchStats.added += 1;
      keySheetOff = () => {
        globalThis.removeEventListener("keydown", physical, true);
        touchStats.removed += 1;
        keySheetOff = null;
      };
      keySheet.hidden = false;
    }
    function openEditor() {
      if (editing || context !== 0) return;
      for (const release of releasers) release();
      closeDrawer();
      closePanel();
      editing = { draft: structuredClone(prefs), selected: null };
      node.classList.add("editing");
      editLayer.hidden = false;
      editBar.hidden = false;
      layoutAll();
      select(null);
    }
    function closeEditor(keep) {
      if (!editing) return;
      if (keep) {
        prefs = editing.draft;
        touchPrefsSave(prefs);
      }
      keySheetOff?.();
      editing = null;
      node.classList.remove("editing");
      editLayer.hidden = true;
      editBar.hidden = true;
      addSheet.hidden = true;
      keySheet.hidden = true;
      rebuild();
    }
    {
      // Dragging in the editor: Touch Events where there are any (they carry the
      // position on every browser), the mouse's pointer events otherwise.
      let drag = null;
      const hit = (point) => {
        const r = node.getBoundingClientRect();
        const x = point[0] - r.left;
        const y = point[1] - r.top;
        let best = null;
        for (const c of controls.values()) {
          if (c.el.hidden || !c.box) continue;
          const [bx, by, bw, bh] = c.box;
          if (x >= bx && x <= bx + bw && y >= by && y <= by + bh && (!best || bw * bh < best.box[2] * best.box[3])) best = c;
        }
        return best;
      };
      const down = (point, id) => {
        if (drag || !editing) return;
        const c = hit(point);
        select(c?.id ?? null);
        if (!c) return;
        drag = { id, cid: c.id, start: point, from: [c.place.x, c.place.y] };
      };
      const move = (point, id) => {
        if (!drag || drag.id !== id || !editing) return;
        const W = node.clientWidth || 1;
        const H = node.clientHeight || 1;
        const sign = editing.draft.leftHanded ? -1 : 1;
        touchPlaceSet(editing.draft, drag.cid, {
          x: Math.min(0.975, Math.max(0.025, drag.from[0] + (sign * (point[0] - drag.start[0])) / W)),
          y: Math.min(0.975, Math.max(0.025, drag.from[1] + (point[1] - drag.start[1]) / H)),
        });
        layoutAll();
      };
      const up = (id) => {
        if (drag && drag.id === id) drag = null;
      };
      ownListen(editLayer, "touchstart", (event) => {
        event.preventDefault();
        const t = event.changedTouches[0];
        if (t) down([t.clientX, t.clientY], `t${t.identifier}`);
      }, { passive: false });
      ownListen(editLayer, "touchmove", (event) => {
        event.preventDefault();
        for (const t of event.changedTouches) move([t.clientX, t.clientY], `t${t.identifier}`);
      }, { passive: false });
      for (const type of ["touchend", "touchcancel"]) {
        ownListen(editLayer, type, (event) => {
          for (const t of event.changedTouches) up(`t${t.identifier}`);
        });
      }
      ownListen(editLayer, "pointerdown", (event) => {
        event.preventDefault();
        if (event.pointerType === "touch") return;
        try {
          editLayer.setPointerCapture(event.pointerId);
        } catch {}
        down([event.clientX, event.clientY], `p${event.pointerId}`);
      });
      ownListen(editLayer, "pointermove", (event) => {
        if (event.pointerType !== "touch") move([event.clientX, event.clientY], `p${event.pointerId}`);
      });
      ownListen(editLayer, "pointerup", (event) => up(`p${event.pointerId}`));
    }
    // ---- soft keyboard
    const input = touchEl("input", {
      id: "touch-text",
      type: "text",
      autocomplete: "off",
      autocapitalize: "off",
      autocorrect: "off",
      spellcheck: "false",
      enterkeyhint: "send",
      "aria-label": "Type here",
    });
    let armedUntil = 0;
    // Whether the input got its focus inside a gesture: iOS shows the keyboard only then.
    let focusedByTap = false;
    function armKeyboard(focusNow = true) {
      armedUntil = performance.now() + 700;
      if (!focusNow) return;
      try {
        // Focused by the frame tick: a second focus() does nothing, so let go first.
        if (document.activeElement === input && !focusedByTap) input.blur();
        input.focus({ preventScroll: true });
        focusedByTap = true;
      } catch {}
    }
    const send = (name, init = {}) => {
      for (const type of ["keydown", "keyup"]) {
        canvas.dispatchEvent(new KeyboardEvent(type, { key: name, code: init.code ?? "", bubbles: true, cancelable: true, ...init }));
      }
    };
    const typeText = (text) => {
      for (const char of text) {
        const [code, shiftKey] = touchKeyOf(char);
        send(char, { code, shiftKey });
      }
    };
    // The input takes the page's focus from the canvas, and winit then tells the game its
    // window lost focus (which stops its input): say the window is still focused, and give
    // the canvas the focus back when the keyboard goes.
    ownListen(input, "focus", () => canvas.dispatchEvent(new FocusEvent("focus")));
    ownListen(input, "blur", () => {
      focusedByTap = false;
      try {
        canvas.focus({ preventScroll: true });
      } catch {}
    });
    let composing = false;
    ownListen(input, "compositionstart", () => {
      composing = true;
    });
    ownListen(input, "compositionend", (event) => {
      composing = false;
      if (event.data) typeText(event.data);
      input.value = "";
    });
    ownListen(input, "beforeinput", (event) => {
      if (composing || event.isComposing) return;
      if (event.inputType === "deleteContentBackward") {
        event.preventDefault();
        send("Backspace", { code: "Backspace" });
      } else if (event.inputType === "insertLineBreak" || event.inputType === "insertParagraph") {
        event.preventDefault();
        send("Enter", { code: "Enter" });
      } else if (event.inputType === "insertText" && event.data) {
        event.preventDefault();
        typeText(event.data);
      }
    });
    ownListen(input, "keydown", (event) => {
      // A hardware keyboard on a tablet: the keys it has no text for.
      const named = { Enter: "Enter", Backspace: "Backspace", Escape: "Escape", ArrowLeft: "ArrowLeft", ArrowRight: "ArrowRight", ArrowUp: "ArrowUp", ArrowDown: "ArrowDown", Tab: "Tab", Delete: "Delete" }[event.key];
      if (named && !event.isComposing && event.keyCode !== 229) {
        event.preventDefault();
        send(named, { code: named });
      }
    });
    ownListen(input, "input", () => {
      if (!composing) input.value = "";
    });
    // Keys still held when a screen opens or the overlay goes are let go.
    releasers.push(() => {
      for (const [code, keyName] of [...held]) keyEvent(code, keyName, false);
    });
    // ---- portrait notice
    const rotate = touchEl("div", { class: "touch-rotate", role: "status", text: "Rotate your device for the best view" });
    node.append(lookZone, moveZone, controlsLayer, strip, menuZone, menuBar, rightChip, drawer, panel, editLayer, editBar, addSheet, keySheet, rotate, input);
    // The overlay is above the canvas, below nothing.
    root.append(node);
    layoutAll();
    ownListen(globalThis, "resize", () => layoutAll());
    ownListen(globalThis, "orientationchange", () => ownLater(layoutAll, 250));
    if (options.panel) openPanel();
    // ---- per-frame upkeep
    let hotbarKey = "";
    let sizeKey = "";
    const portrait = matchMedia("(orientation: portrait)");
    const frameTick = () => {
      if (handle.stopped) return;
      let now = 3;
      try {
        now = wasm.touch_context();
      } catch {}
      if (now !== context) {
        const before = context;
        context = now;
        node.dataset.context = String(now);
        if (now !== 0) {
          // A screen opened: let go of everything held, close the editor.
          for (const release of releasers) release();
          closeDrawer();
          if (editing) closeEditor(false);
        }
        if (now === 2) armKeyboard(false);
        if (before === 2 && now !== 2 && document.activeElement === input) input.blur();
      }
      if (context === 2 && document.activeElement !== input && performance.now() < armedUntil) input.focus({ preventScroll: true });
      if (context !== 2 && document.activeElement === input && performance.now() > armedUntil) input.blur();
      // The overlay's size changed without a resize event (a toolbar went away).
      const size = `${node.clientWidth}x${node.clientHeight}`;
      if (size !== sizeKey) {
        sizeKey = size;
        layoutAll();
      }
      // The hotbar strip lies over the game's own hotbar.
      try {
        const box = canvas.getBoundingClientRect();
        const k = canvas.width ? box.width / canvas.width : 1;
        const rect = Array.from(wasm.touch_hotbar_rect(), (v) => v * k);
        const keyed = rect.join(",");
        if (keyed !== hotbarKey && rect.length === 4 && rect[2] > 0) {
          hotbarKey = keyed;
          strip.style.left = `${rect[0]}px`;
          strip.style.top = `${rect[1]}px`;
          strip.style.width = `${rect[2]}px`;
          strip.style.height = `${rect[3]}px`;
          strip.style.bottom = "auto";
          strip.style.transform = "none";
        }
      } catch {}
      // Only over gameplay: in a menu it would cover the menu.
      rotate.hidden = !(context === 0 && portrait.matches && Math.min(innerWidth, innerHeight) < 600);
    };
    return {
      node,
      frame: frameTick,
      setScale() {
        node.style.setProperty("--touch-scale", String(scaleOf() / 100));
        layoutAll();
      },
      destroy() {
        for (const release of releasers) {
          try {
            release();
          } catch {}
        }
        keySheetOff?.();
        for (const id of ownTimers) clearTimeout(id);
        ownTimers.clear();
        for (const off of own) off();
        own.length = 0;
        if (document.activeElement === input) input.blur();
        node.remove();
      },
    };
  }
  // ---- turning the overlay on and off ---------------------------------------------
  function apply() {
    if (handle.stopped) return;
    const effective = touchEffective(handle.settings.touch);
    const scale = scaleOf();
    try {
      wasm.set_touch(effective, scale);
    } catch (error) {
      console.warn("touch: set_touch failed", error);
    }
    if (effective && !overlay) {
      overlay = build();
      pageLock();
    } else if (!effective && overlay) {
      overlay.destroy();
      overlay = null;
      pageUnlock();
    } else if (overlay) {
      overlay.setScale();
    }
    lastEffective = effective;
    handle.node = overlay?.node ?? null;
  }
  // Boot: the textures are read (and checked) first, then the flag goes in.
  const ready = touchTexturesRead()
    .then(touchTexturesCheck)
    .then((good) => {
      if (handle.stopped) return;
      textures = good;
      apply();
    });
  // Live changes: the media queries, a touch on a device Auto left off, the launcher's
  // settings hook.
  for (const query of ["(pointer: coarse)", "(any-pointer: fine)"]) listen(matchMedia(query), "change", apply);
  listen(
    document,
    "pointerdown",
    (event) => {
      if (event.pointerType === "touch" && !touchSeen && !overlay && handle.settings.touch === "auto") {
        touchSeen = true;
        apply();
      }
    },
    { capture: true },
  );
  // A focus move inside the page (a tap on an overlay button, the soft keyboard's text
  // field) is not the game losing focus: winit's own "blur" listener on the canvas never
  // sees it, so held sprint/sneak stay held and the pause menu does not open. A real loss
  // (another app, a hidden tab) still goes through. Capture on window runs first.
  listen(
    window,
    "blur",
    (event) => {
      if (event.target !== canvas || !overlay) return;
      if (document.visibilityState !== "visible" || !document.hasFocus()) return;
      event.stopImmediatePropagation();
      const next = event.relatedTarget;
      if (!next?.matches?.("input, textarea, [contenteditable]")) {
        setTimeout(() => {
          if (overlay && document.hasFocus() && !document.activeElement?.matches?.("input, textarea")) {
            try {
              canvas.focus({ preventScroll: true });
            } catch {}
          }
        }, 0);
      }
    },
    { capture: true },
  );
  // Keep the screen on while a game runs (Screen Wake Lock). The browser drops the lock
  // whenever the page is hidden, so it is asked for again when the page comes back.
  let wakeLock = null;
  const wake = async () => {
    if (handle.stopped || wakeLock || document.visibilityState !== "visible" || !navigator.wakeLock?.request) return;
    try {
      wakeLock = await navigator.wakeLock.request("screen");
      wakeLock.addEventListener?.("release", () => {
        wakeLock = null;
      });
      if (handle.stopped) wakeLock.release().catch(() => {});
    } catch {
      wakeLock = null; // refused (no gesture yet, low battery): the next tap tries again
    }
  };
  wake();
  listen(document, "visibilitychange", () => wake());
  listen(document, "pointerup", () => wake(), { capture: true });
  cleanups.push(() => {
    wakeLock?.release?.().catch(() => {});
    wakeLock = null;
  });
  // No pinch-zoom, no pull-to-refresh, no long-press menu while playing.
  // The panels scroll, and their sliders drag.
  const stop = (event) => {
    // A move the browser will not let go of (a scroll already under way) cannot be cancelled.
    if (overlay && event.cancelable && !event.target?.closest?.(".touch-sheet, .touch-edit-bar")) event.preventDefault();
  };
  listen(document, "touchmove", stop, { passive: false });
  for (const type of ["gesturestart", "gesturechange", "gestureend"]) listen(document, type, stop);
  listen(canvas, "contextmenu", (event) => event.preventDefault());
  listen(root, "contextmenu", (event) => event.preventDefault());
  globalThis.horizonTouchSettings = (settings) => {
    handle.settings = { ...handle.settings, ...settings };
    apply();
  };
  Object.defineProperty(globalThis, "horizonTouch", {
    configurable: true,
    get: () => ({
      effective: lastEffective,
      setting: handle.settings.touch,
      size: scaleOf(),
      stats: { ...touchStats },
      setMode: (mode) => globalThis.horizonTouchSettings({ touch: mode }),
      setScale: (value) => globalThis.horizonTouchSettings({ touchScale: value }),
    }),
  });
  handle.ready = ready;
  handle.frame = () => overlay?.frame();
  handle.stop = () => {
    if (handle.stopped) return;
    handle.stopped = true;
    clearTimeout(rebuildTimer);
    overlay?.destroy();
    overlay = null;
    pageUnlock();
    for (const off of cleanups) off();
    cleanups.length = 0;
    delete globalThis.horizonTouchSettings;
    delete globalThis.horizonTouch;
    try {
      screen.orientation?.unlock?.();
    } catch {}
  };
  return handle;
}
// The first touch of Play asks for full screen, and then for landscape where the
// browser allows it. Called from the Play click, which is the user gesture.
export function touchPlayGesture(mode, fullscreen = "on") {
  if (touchEffective(mode) || fullscreen !== "off") touchFullscreenEnter();
}
// The launcher (desktop and phone) goes full screen on the first tap or key, once. If the
// player leaves full screen, it does not ask again until the page is reloaded.
export function launcherFullscreenArm(setting) {
  let leftByPlayer = false;
  let wasFull = false;
  const standalone = matchMedia("(display-mode: fullscreen), (display-mode: standalone)").matches;
  if (standalone || /[?&]nofullscreen\b/.test(location.search)) return;
  document.addEventListener("fullscreenchange", () => {
    if (wasFull && !document.fullscreenElement) leftByPlayer = true;
    wasFull = Boolean(document.fullscreenElement);
  });
  const ask = (event) => {
    if (leftByPlayer || document.fullscreenElement || setting() === "off") return;
    if (event.type === "keydown" && (event.key === "Escape" || event.key === "Shift" || event.key === "Control" || event.key === "Alt" || event.key === "Meta")) return;
    touchFullscreenEnter();
  };
  document.addEventListener("pointerup", ask, { capture: true });
  document.addEventListener("keydown", ask, { capture: true });
}
function touchFullscreenEnter() {
  const element = document.documentElement;
  if (document.fullscreenElement || !element.requestFullscreen) return;
  try {
    Promise.resolve(element.requestFullscreen({ navigationUI: "hide" }))
      .then(() => screen.orientation?.lock?.("landscape"))
      .catch(() => {});
  } catch {}
}
function touchFullscreenToggle() {
  if (document.fullscreenElement) document.exitFullscreen?.().catch(() => {});
  else touchFullscreenEnter();
}
