import assert from "node:assert/strict";
import { builtinRead, builtinTitle, modpackApply, modpackDelete, modpackSave, modsAll, modsOnIds, modsToggle } from "../mods-builtin.js";

const doc = (text) => ({ getElementById: () => (text === null ? null : { textContent: text }) });
assert.equal(builtinRead(doc(null)), null);
assert.equal(builtinRead(doc("not json")), null);
const builtin = builtinRead(doc(JSON.stringify({ key: "k", mods: ["auto_gg", "zoomify", "armor-hud"], names: { zoomify: "Zoomify" } })));
assert.deepEqual(builtin.mods, ["auto_gg", "zoomify", "armor-hud"]);
assert.equal(builtinTitle(builtin, "zoomify"), "Zoomify");
assert.equal(builtinTitle(builtin, "auto_gg"), "Auto gg");
assert.equal(builtinTitle(builtin, "armor-hud"), "Armor hud");

// All off until chosen; unknown ids are ignored; the page's order is kept.
let s = { modsOn: [], modpacks: {}, modpack: "" };
assert.deepEqual(modsOnIds(s, builtin), []);
assert.deepEqual(modsOnIds({ ...s, modsOn: ["zoomify", "gone", "auto_gg"] }, builtin), ["auto_gg", "zoomify"]);
s = { ...s, ...modsToggle(s, builtin, "zoomify") };
assert.deepEqual(s.modsOn, ["zoomify"]);
s = { ...s, ...modsToggle(s, builtin, "auto_gg") };
assert.deepEqual(s.modsOn, ["auto_gg", "zoomify"]);
assert.deepEqual(modsToggle(s, builtin, "nope").modsOn, ["auto_gg", "zoomify"]);

// A modpack is the set that was on; applying it replaces the choice; a toggle leaves the modpack.
assert.equal(modpackSave(s, builtin, "  "), null);
s = { ...s, ...modpackSave(s, builtin, "PvP") };
assert.deepEqual(s.modpacks.PvP, ["auto_gg", "zoomify"]);
assert.equal(s.modpack, "PvP");
s = { ...s, ...modsAll(builtin, false) };
assert.deepEqual([s.modsOn, s.modpack], [[], ""]);
s = { ...s, ...modpackApply(s, builtin, "PvP") };
assert.deepEqual([s.modsOn, s.modpack], [["auto_gg", "zoomify"], "PvP"]);
assert.equal(modpackApply(s, builtin, "none"), null);
s = { ...s, ...modsToggle(s, builtin, "armor-hud") };
assert.equal(s.modpack, "");
assert.deepEqual(modsAll(builtin, true).modsOn, builtin.mods);
// A modpack from an older build drops mods this game lacks.
assert.deepEqual(modpackApply({ modpacks: { Old: ["zoomify", "removed"] } }, builtin, "Old").modsOn, ["zoomify"]);
s = { ...s, ...modpackDelete(s, "PvP") };
assert.deepEqual([Object.keys(s.modpacks), s.modpack], [[], ""]);
console.log("mods-builtin: ok");
