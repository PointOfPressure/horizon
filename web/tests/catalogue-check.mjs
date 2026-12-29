#!/usr/bin/env node
// The mod catalogue (web/catalogue.js) and the lookup that tries several addresses (web/native.js): fallback order,
// a catalogue of the wrong schema, the build key worked out from the catalogue against the one native.js makes from
// the files, and a file that does not match its hash. No browser: fetch is a stand-in.
//
//   node web/tests/catalogue-check.mjs
import assert from "node:assert/strict";
import { catalogueBases, catalogueBuilt, catalogueFile, catalogueKey, catalogueLoad } from "../catalogue.js";
import { nativeBases, nativeBuiltin, nativeHash, nativeKey, nativeLookup } from "../native.js";

globalThis.location = { href: "https://page.example/app/index.html" };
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
const bytes = (text) => new TextEncoder().encode(text);
const json = (value) => ({ ok: true, json: async () => value });
const files = { a: bytes("mod a"), b: bytes("mod b") };
const shaA = await nativeHash(files.a);
const shaB = await nativeHash(files.b);
const catalogue = (extra = {}) => ({
  schema: 1,
  mods: [
    { id: "a", name: "A", sha256: shaA, file: "mods/a.hnmod" },
    { id: "b", name: "B", sha256: shaB, file: "mods/b.hnmod" },
  ],
  builds: [],
  ...extra,
});

await test("addresses are made absolute, given a slash and listed once, in order", () => {
  assert.deepEqual(catalogueBases("https://one.example/m  two/, https://one.example/m/"), [
    "https://one.example/m/",
    "https://page.example/app/two/",
  ]);
  assert.deepEqual(nativeBases(""), ["https://page.example/app/mod-builds/"]);
  assert.deepEqual(nativeBases("https://x.example/p https://y.example/q/"), ["https://x.example/p/", "https://y.example/q/"]);
});

await test("the first catalogue that answers is used; a broken one falls through to the backup", async () => {
  const asked = [];
  const fetcher = async (url) => {
    asked.push(url);
    return url.startsWith("https://down.example/") ? { ok: false, status: 503 } : json(catalogue());
  };
  const got = await catalogueLoad(["https://down.example/", "https://backup.example/"], fetcher);
  assert.equal(got.base, "https://backup.example/");
  assert.equal(got.mods.length, 2);
  assert.deepEqual(asked, ["https://down.example/catalogue.json", "https://backup.example/catalogue.json"]);
});

await test("no address answering is one error that names each", async () => {
  const fetcher = async () => ({ ok: false, status: 404 });
  await assert.rejects(catalogueLoad(["https://a.example/", "https://b.example/"], fetcher), /a\.example.*HTTP 404.*b\.example.*HTTP 404/);
  await assert.rejects(catalogueLoad([], fetcher), /no mod catalogue address/);
});

await test("a catalogue of another schema is refused", async () => {
  await assert.rejects(catalogueLoad(["https://a.example/"], async () => json(catalogue({ schema: 2 }))), /schema 2/);
});

await test("the build key from the catalogue is the one made from the files, whatever the order", async () => {
  const cat = { base: "https://a.example/", ...catalogue() };
  const fromFiles = await nativeKey([{ bytes: files.a }, { bytes: files.b }]);
  assert.equal(await catalogueKey(cat, ["a", "b"]), fromFiles);
  assert.equal(await catalogueKey(cat, ["b", "a"]), fromFiles);
  assert.equal(await catalogueKey(cat, ["a", "nope"]), null, "an id the catalogue does not list has no key");
});

await test("whether a game is built for a set of mods", async () => {
  const key = await nativeKey([{ bytes: files.a }]);
  const cat = { base: "https://a.example/", ...catalogue({ builds: [{ key, mods: ["a"] }] }) };
  assert.deepEqual(await catalogueBuilt(cat, ["a"]), { key, built: true });
  assert.equal((await catalogueBuilt(cat, ["a", "b"])).built, false);
});

await test("a mod file is checked against its listed hash", async () => {
  const cat = { base: "https://a.example/", ...catalogue() };
  const serve = (body) => async () => ({ ok: true, arrayBuffer: async () => body.buffer.slice(body.byteOffset, body.byteOffset + body.byteLength) });
  const got = await catalogueFile(cat, cat.mods[0], serve(files.a));
  assert.equal(got.file, "a.hnmod");
  assert.deepEqual([...got.bytes], [...files.a]);
  await assert.rejects(catalogueFile(cat, cat.mods[0], serve(bytes("tampered"))), /does not match/);
});

await test("the lookup tries each address for the build, in order", async () => {
  const key = await nativeKey([{ bytes: files.a }]);
  const asked = [];
  const fetcher = async (url) => {
    asked.push(url);
    if (url.startsWith("https://first.example/")) return json({ builds: [] });
    if (url.startsWith("https://second.example/")) return json({ builds: [{ key, pkg: `${key}/pkg/`, mods: [] }] });
    return { ok: false, status: 404 };
  };
  const found = await nativeLookup([{ bytes: files.a }], "https://first.example/ https://second.example/", fetcher);
  assert.equal(found.error, null);
  assert.equal(found.build.pkg, `https://second.example/${key}/pkg/`);
  assert.deepEqual(asked, ["https://first.example/builds.json", "https://second.example/builds.json"]);
});

await test("no build anywhere says what each address said", async () => {
  const fetcher = async (url) => (url.startsWith("https://down.example/") ? { ok: false, status: 500 } : json({ builds: [] }));
  const found = await nativeLookup([{ bytes: files.a }], "https://down.example/ https://empty.example/", fetcher);
  assert.equal(found.build, null);
  assert.match(found.error, /down\.example.*HTTP 500.*empty\.example/);
});

await test("the built-in game is the build with the most mods, from the first address that lists one", async () => {
  const index = { builds: [{ key: "k1", pkg: "k1/pkg/", mods: ["a"] }, { key: "k2", pkg: "k2/pkg/", mods: ["a", "b", "c"] }] };
  const fetcher = async (url) => (url.startsWith("https://down.example/") ? { ok: false, status: 500 } : json(index));
  const best = await nativeBuiltin("https://down.example/ https://up.example/", fetcher);
  assert.equal(best.key, "k2");
  assert.equal(best.pkg, "https://up.example/k2/pkg/");
  assert.equal(await nativeBuiltin("https://down.example/", fetcher), null);
  assert.equal(await nativeBuiltin("https://up.example/", async () => json({ builds: [] })), null);
});

if (failures.length) {
  console.log(`${failures.length} failed`);
  process.exit(1);
}
console.log("all passed");
