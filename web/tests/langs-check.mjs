#!/usr/bin/env node
// The language downloads (web/langs.js): which languages a setting asks to fetch. Only en_us
// is in Mojang's jar, so it is never fetched; every other choice is, "all" takes Mojang's asset
// list, and odd names are refused. No browser or network.
//
//   node web/tests/langs-check.mjs
import assert from "node:assert/strict";
import { LANG_BUNDLED, langValid, langWanted } from "../langs.js";

assert.deepEqual(LANG_BUNDLED, ["en_us"]);
assert.ok(langValid("fr_fr") && langValid("lol_us") && langValid("bar"));
assert.ok(!langValid("../x") && !langValid("FR_FR") && !langValid("") && !langValid(null));

// The jar's language fetches nothing; any other one fetches just that (French included: it is not in the jar).
assert.deepEqual(langWanted({ lang: "en_us", langAll: false }, []), []);
assert.deepEqual(langWanted({ lang: "fr_fr", langAll: false }, []), ["fr_fr"]);
assert.deepEqual(langWanted({ lang: "it_it", langAll: false }, []), ["it_it"]);
// "All": Mojang's list minus en_us, plus the choice; bad names dropped.
assert.deepEqual(
  langWanted({ lang: "uk_ua", langAll: true }, ["en_us", "it_it", "nl_nl", "../evil", "fr_fr"]),
  ["fr_fr", "it_it", "nl_nl", "uk_ua"],
);
// "All" off ignores the list.
assert.deepEqual(langWanted({ lang: "en_us", langAll: false }, ["it_it", "nl_nl"]), []);
console.log("ok   language downloads");
