#!/usr/bin/env node
// The player's name belongs to the signed-in Microsoft account (web/account.js): the Profile page has no name field,
// and the name the launcher shows and the game joins with is the account's, whatever a saved profile or a quick
// profile holds. No browser.
//
//   node web/tests/profile-account-check.mjs
import assert from "node:assert/strict";

const store = new Map();
globalThis.localStorage = { getItem: (k) => store.get(k) ?? null, setItem: (k, v) => store.set(k, String(v)), removeItem: (k) => store.delete(k) };
const profile = await import("../profile.js");
const account = await import("../account.js");

// What the game was told, as a list of calls.
const game = () => {
  const calls = [];
  return {
    calls,
    set_profile: (...args) => calls.push(["set_profile", ...args]),
    clear_profile: () => calls.push(["clear_profile"]),
  };
};

// Signed out, no saved profile: the game is told to use its own generated name.
let wasm = game();
await profile.profileSend(wasm);
assert.deepEqual(wasm.calls, [["clear_profile"]]);
assert.match(profile.profileGameName(), /^Player\d{5}$/);

// Signed in, no saved profile: the account's name, Steve, no pictures.
account.accountSignIn("Alex_1");
assert.equal(profile.profileGameName(), "Alex_1");
wasm = game();
await profile.profileSend(wasm);
assert.deepEqual(wasm.calls, [["set_profile", "Alex_1", "steve", false, undefined, undefined]]);

// A profile saved earlier under another name (an old offline name, a quick profile) cannot change it.
store.set("horizon.launcher.profile", JSON.stringify({ name: "OldOfflineName", skin: "alex", slim: true, hasCape: false }));
assert.equal(profile.profileLoad().name, "Alex_1");
assert.equal(profile.profileGameName(), "Alex_1");
wasm = game();
await profile.profileSend(wasm);
assert.deepEqual(wasm.calls, [["set_profile", "Alex_1", "alex", true, undefined, undefined]], "the look is kept, the name is the account's");

// Signed out again, the saved profile is back to the name it was saved with.
account.accountSignOut();
assert.equal(profile.profileLoad().name, "OldOfflineName");
assert.equal(profile.profileGameName(), "OldOfflineName");

console.log("profile-account-check: ok");
