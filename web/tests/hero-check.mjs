#!/usr/bin/env node
// The launcher's hero animation (web/hero.js) must not run while it cannot be seen: the launcher is hidden, not
// removed, while a game plays, so its canvas stays in the page. No browser: a fake canvas, frame queue and
// IntersectionObserver stand in, and the checks look at what the animation drew and asked for.
//
//   node web/tests/hero-check.mjs
import assert from "node:assert/strict";

const failures = [];
const test = async (name, fn) => {
  try {
    await fn();
    console.log(`ok   ${name}`);
  } catch (error) {
    console.log(`FAIL ${name}: ${error.message}`);
    failures.push(name);
  }
};

// A page of one frame queue, one clock and (optionally) one observer.
function world({ observer = true } = {}) {
  const state = { draws: 0, queue: new Map(), nextId: 1, clock: 1000, watcher: null, disconnected: 0, requested: 0 };
  globalThis.document = { hidden: false };
  globalThis.matchMedia = () => ({ matches: false }); // no request for reduced motion
  globalThis.performance = { now: () => state.clock };
  globalThis.requestAnimationFrame = (cb) => {
    state.requested += 1;
    const id = state.nextId++;
    state.queue.set(id, cb);
    return id;
  };
  globalThis.cancelAnimationFrame = (id) => state.queue.delete(id);
  if (observer) {
    globalThis.IntersectionObserver = class {
      constructor(cb) {
        state.watcher = cb;
      }
      observe() {}
      disconnect() {
        state.disconnected += 1;
      }
    };
  } else {
    delete globalThis.IntersectionObserver;
  }
  const g = new Proxy({}, { get: () => () => {}, set: () => true });
  const fill = () => (state.draws += 1);
  const context = new Proxy(g, { get: (_, key) => (key === "fillRect" ? fill : () => {}), set: () => true });
  state.canvas = { width: 0, height: 0, isConnected: true, getContext: () => context };
  // One frame: the callbacks queued now run, with the clock moved on by `ms` (a 24 fps draw needs 41 or more).
  state.frame = (ms = 50) => {
    state.clock += ms;
    const callbacks = [...state.queue.values()];
    state.queue.clear();
    for (const cb of callbacks) cb(state.clock);
  };
  state.show = (on) => state.watcher([{ isIntersecting: on }]);
  return state;
}

const { heroAnimate } = await import("../hero.js");

await test("while it can be seen, it draws and asks for the next frame", () => {
  const w = world();
  heroAnimate(w.canvas, true);
  w.frame();
  assert.ok(w.draws > 0, "drew");
  assert.equal(w.queue.size, 1, "asked for the next frame");
});

await test("hidden: nothing is drawn and no frame is asked for", () => {
  const w = world();
  heroAnimate(w.canvas, true);
  w.frame();
  w.show(false);
  assert.equal(w.queue.size, 0, "the pending frame was cancelled");
  const before = { draws: w.draws, requested: w.requested };
  for (let i = 0; i < 20; i++) w.frame();
  assert.equal(w.draws, before.draws);
  assert.equal(w.requested, before.requested);
});

await test("shown again: it starts once, and draws again", () => {
  const w = world();
  heroAnimate(w.canvas, false);
  w.show(false);
  w.show(true);
  w.show(true);
  assert.equal(w.queue.size, 1, "one frame asked for, not two");
  const before = w.draws;
  w.frame();
  assert.ok(w.draws > before);
});

await test("a canvas that starts hidden never runs", () => {
  const w = world();
  heroAnimate(w.canvas, true);
  w.show(false);
  const before = w.requested;
  for (let i = 0; i < 5; i++) w.frame();
  assert.equal(w.requested, before);
  assert.equal(w.draws, 0);
});

await test("the animation stays at about 24 frames a second", () => {
  const w = world();
  heroAnimate(w.canvas, true);
  w.frame(50);
  const one = w.draws;
  w.frame(10);
  assert.equal(w.draws, one, "a frame 10 ms later is skipped");
  w.frame(50);
  assert.ok(w.draws > one);
});

await test("a canvas taken out of the page stops it and lets go of the observer", () => {
  const w = world();
  heroAnimate(w.canvas, true);
  w.canvas.isConnected = false;
  w.frame();
  assert.equal(w.queue.size, 0);
  assert.equal(w.disconnected, 1);
});

await test("the stop function ends it", () => {
  const w = world();
  const stop = heroAnimate(w.canvas, true);
  stop();
  assert.equal(w.queue.size, 0);
  assert.equal(w.disconnected, 1);
});

await test("without IntersectionObserver it animates as before", () => {
  const w = world({ observer: false });
  heroAnimate(w.canvas, true);
  w.frame();
  assert.ok(w.draws > 0);
  assert.equal(w.queue.size, 1);
});

if (failures.length) {
  console.log(`${failures.length} failed`);
  process.exit(1);
}
console.log("all passed");
