#!/usr/bin/env node
// The sound tiers (web/sounds.js), from a small sounds.json: which event decides which
// tier, a file shared by two events takes the more important tier, event references and
// unsafe names are left out, and the settings pick the tiers. No browser or network.
//
//   node web/tests/sounds-check.mjs
import assert from "node:assert/strict";
import { soundPlan, soundTierOfEvent, soundTiers } from "../sounds.js";

assert.equal(soundTierOfEvent("ui.button.click"), "basic");
assert.equal(soundTierOfEvent("block.stone.break"), "basic");
assert.equal(soundTierOfEvent("entity.player.hurt"), "basic");
assert.equal(soundTierOfEvent("entity.generic.explode"), "basic");
assert.equal(soundTierOfEvent("entity.creeper.primed"), "more");
assert.equal(soundTierOfEvent("ambient.cave"), "more");
assert.equal(soundTierOfEvent("music.menu"), "music");
assert.equal(soundTierOfEvent("music_disc.cat"), "music");

const plan = soundPlan({
  "ui.button.click": { sounds: ["random/click"] },
  "entity.creeper.hurt": { sounds: ["mob/creeper/say1", { name: "minecraft:random/click" }] },
  "music.menu": { sounds: [{ name: "music/menu/menu1", stream: true }, "random/click"] },
  "block.alias": { sounds: [{ name: "block/stone/break1", type: "event" }] },
  "ambient.bad": { sounds: ["../escape", "Upper/Case", "ok/fine"] },
});
assert.deepEqual(plan.basic, ["random/click.ogg"]);
assert.deepEqual(plan.more.sort(), ["mob/creeper/say1.ogg", "ok/fine.ogg"]);
assert.deepEqual(plan.music, ["music/menu/menu1.ogg"]);

// The compressed sounds are gone: a setting saved as "compressed" or "off" by an older version means "Best".
assert.deepEqual(soundTiers({ sound: "compressed", soundMusic: true }), ["basic", "more", "music"]);
assert.deepEqual(soundTiers({ sound: "off", soundMusic: false }), ["basic", "more"]);
assert.deepEqual(soundTiers({ sound: "basic", soundMusic: false }), ["basic"]);
assert.deepEqual(soundTiers({ sound: "full", soundMusic: false }), ["basic", "more"]);
assert.deepEqual(soundTiers({ sound: "basic", soundMusic: true }), ["basic", "music"]);
assert.deepEqual(soundTiers({ soundMusic: false }), ["basic", "more"]);
console.log("ok   sound tiers");
