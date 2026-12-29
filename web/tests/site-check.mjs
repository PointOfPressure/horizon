#!/usr/bin/env node
// The website pages' data helpers (web/site.js): loading site.json and grouping/searching the docs.
// `site.js` builds DOM only inside siteStart, so the helpers run under Node.
import assert from "node:assert/strict";
const { siteLoad, siteGroups } = await import("../site.js");
let failed = 0;
const test = async (name, fn) => {
  try {
    await fn();
    console.log(`ok   ${name}`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}: ${e.message}`);
  }
};
const data = {
  groups: ["Legal and policy", "Game systems", "Reference"],
  docs: {
    "docs/dmca": { title: "DMCA and takedowns", path: "docs/dmca.md", group: "Legal and policy", html: "" },
    "docs/anticheat": { title: "Anticheat", path: "docs/anticheat.md", group: "Game systems", html: "" },
    "docs/api/shaders": { title: "Shader packs", path: "docs/api/shaders.md", group: "Reference", html: "" },
  },
};
const json = (body, ok = true, status = 200) => ({ ok, status, json: async () => body });
await test("the groups come in the order the data lists them", () => {
  assert.deepEqual(siteGroups(data).map(([g]) => g), ["Legal and policy", "Game systems", "Reference"]);
});
await test("a search matches the title or the path and drops empty groups", () => {
  assert.deepEqual(siteGroups(data, "dmca").map(([g, rows]) => [g, rows.map(([id]) => id)]), [["Legal and policy", ["docs/dmca"]]]);
  assert.deepEqual(siteGroups(data, "API/SHADERS").map(([g]) => g), ["Reference"]);
  assert.deepEqual(siteGroups(data, "nothing like this"), []);
});
await test("a site file is read, and a missing or wrong one is an error", async () => {
  assert.equal((await siteLoad(async () => json(data))).groups.length, 3);
  await assert.rejects(siteLoad(async () => json({}, false, 404)), /HTTP 404/);
  await assert.rejects(siteLoad(async () => json({ nope: 1 })), /not a site file/);
});
if (failed) process.exit(1);
console.log("all passed");
