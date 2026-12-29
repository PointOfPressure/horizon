#!/usr/bin/env node
// Checks web/versions.js: what the Add server dialog offers while typing, and that the versions it calls
// supported or translated are the ones the game's Rust sources say (crates/horizon-protocol adapter).
//
//   node web/tests/versions-check.mjs
import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import {
  VERSION_GAME,
  VERSION_NATIVE,
  VERSION_RELEASES,
  VERSION_TRANSLATED,
  versionByProtocol,
  versionFind,
  versionIsAuto,
  versionNote,
  versionSuggest,
  versionSupport,
} from "../versions.js";
const failures = [];
const check = (ok, what) => {
  console.log(`${ok ? "ok  " : "FAIL"} ${what}`);
  if (!ok) failures.push(what);
};
const names = (text, limit) => versionSuggest(text, limit).map((v) => v.name);
const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");

// The Rust sources are the oracle for the protocol numbers.
const core = readFileSync(join(root, "crates/horizon-core/src/version.rs"), "utf8");
check(Number(/PROTOCOL_VERSION: i32 = (\d+);/.exec(core)?.[1]) === VERSION_NATIVE, "native protocol is the game's");
const dir = join(root, "crates/horizon-protocol/src/adapter");
const adapter = readdirSync(dir)
  .filter((f) => /^v[\d_]+\.rs$/.test(f))
  .map((f) => Number(/pub const PROTOCOL: i32 = (\d+);/.exec(readFileSync(join(dir, f), "utf8"))?.[1]));
check(/VANILLA_VERSION: &str = "([^"]+)";/.exec(core)?.[1] === VERSION_GAME, "the newest release listed is the game's");
check(adapter.length > 0, "found the adapter's version files");
check(
  [...adapter].sort().join() === [...VERSION_TRANSLATED].sort().join(),
  `translated protocols ${VERSION_TRANSLATED} match the adapter ${adapter}`,
);

check(names("", 3).join() === "26.4.1,26.4,26.3", "empty box offers the newest first");
check(names("1.2").slice(0, 3).join() === "1.21.11,1.21.10,1.21.9", "1.2 starts with the newest 1.21 releases");
check(names("1.2", 50).every((n) => n.startsWith("1.2")), "1.2 offers only names that start with it");
check(names("1.8", 5).join() === "1.8.9,1.8", "1.8 offers 1.8.9 and 1.8, not 1.21.8");
check(names("21", 3).join() === "1.21.11,1.21.10,1.21.9", "a bare 21 finds the 1.21 releases");
check(names("V1.20.4").join() === "1.20.4", "a leading v is ignored");
check(names("9.9").length === 0, "nothing matches 9.9");
check(names("auto").length === 0, "auto offers nothing");
check(names("21", 50).every((n) => n.startsWith("1.21")), "21 offers only 1.21 releases");

check(versionIsAuto("") && versionIsAuto("  Auto ") && !versionIsAuto("1.8"), "empty and auto are Auto");
check(versionFind("1.20.4")?.protocol === 765, "1.20.4 is protocol 765");
check(versionFind("1.7.10") === null, "an unlisted release is not found");
check(versionByProtocol(773)?.name === "1.21.10", "protocol 773 is named by its newest release");
check(versionByProtocol(1) === null, "an unknown protocol is not a release");
check(versionSupport(779) === "native" && versionSupport(777) === "translated" && versionSupport(775) === "translated" && versionSupport(47) === "planned", "support levels");
check(/cannot join/.test(versionNote("1.8.9")), "1.8.9 says it cannot be joined yet");
check(/translates/.test(versionNote("26.2")), "26.2 says it is translated");
check(/Auto/.test(versionNote("")), "an empty box says Auto");
check(/Pick a version/.test(versionNote("banana")), "an unknown name asks for a pick");

const seen = new Set();
check(
  VERSION_RELEASES.every(([n]) => !seen.has(n) && seen.add(n)),
  "no release listed twice",
);
let prev = Infinity;
check(
  VERSION_RELEASES.every(([, p]) => p <= prev && (prev = p) >= 0),
  "releases are newest first (protocol numbers never rise down the list)",
);
if (failures.length) {
  console.error(`\n${failures.length} failed`);
  process.exit(1);
}
