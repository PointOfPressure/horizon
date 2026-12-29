#!/usr/bin/env node
// The harness and the preview account (web/harness.js, web/account.js): the address rules, the checksum
// check, what is kept and what is refused. A fake Mojang and an in-memory IndexedDB stand in for the network and
// the browser, so no Minecraft file is involved.
//
//   node web/tests/harness-check.mjs
import assert from "node:assert/strict";
import { createHash } from "node:crypto";

// ---- localStorage and a minimal IndexedDB (one store, get/put/clear) ----
const local = new Map();
globalThis.localStorage = { getItem: (k) => local.get(k) ?? null, setItem: (k, v) => local.set(k, String(v)), removeItem: (k) => local.delete(k) };
const disk = new Map();
globalThis.indexedDB = {
  open() {
    const request = {};
    queueMicrotask(() => {
      request.result = {
        createObjectStore() {},
        close() {},
        transaction() {
          const tx = {};
          const store = {
            get: (key) => ({ result: disk.get(key) }),
            put: (value, key) => (disk.set(key, value), { result: key }),
            clear: () => (disk.clear(), { result: undefined }),
          };
          tx.objectStore = () => store;
          queueMicrotask(() => queueMicrotask(() => tx.oncomplete?.()));
          return tx;
        },
      };
      request.onupgradeneeded?.();
      request.onsuccess?.();
    });
    return request;
  },
};

const harness = await import("../harness.js");
const account = await import("../account.js");
// The pauses between attempts, shortened: what is retried is what is under test, not how long it waits.
harness.HARNESS_RETRY_DELAYS.splice(0, 4, 1, 1, 1, 1);

// ---- account: Minecraft's name rule, kept on this device only ----
assert.equal(account.accountLoad(), null);
assert.notEqual(account.accountNameError("ab"), "");
assert.notEqual(account.accountNameError("has space"), "");
assert.notEqual(account.accountNameError("a".repeat(17)), "");
assert.equal(account.accountNameError("Steve_01"), "");
assert.throws(() => account.accountSignIn("x"), /3 to 16/);
assert.deepEqual(account.accountSignIn("  Alex  "), { name: "Alex", preview: true });
assert.deepEqual(account.accountLoad(), { name: "Alex", preview: true, owned: false });
// A preview account never unlocks Mojang's downloads on a real site, only on a developer's own machine, and
// there only while the page has no Microsoft client ID (second argument: whether it has one).
assert.equal(account.accountMayDownload("playhorizon.dev", false), false);
assert.equal(account.accountMayDownload("localhost", false), true);
assert.equal(account.accountMayDownload("localhost", true), false, "a page that can sign in takes no typed name");
// Nothing in storage can say "owned": the flag an earlier version kept, and anything shaped like an answer, is ignored.
local.set("horizon.accounts.owned", JSON.stringify({ Alex: { owned: true, uuid: "u", at: 1 } }));
local.set("horizon.accounts", JSON.stringify({ list: [{ name: "Alex", owned: true, uuid: "u" }], active: "Alex", owned: true }));
assert.equal(account.accountLoad().owned, false);
assert.equal(account.accountMayDownload("playhorizon.dev", true), false);
// A real sign-in that found no ownership keeps nothing; one that did unlocks the downloads anywhere.
assert.throws(() => account.accountSignInOwned({ name: "Bea_2", uuid: "u", owned: false }), /does not own/);
assert.equal(account.accountMayDownload("playhorizon.dev", true), false);
assert.deepEqual(account.accountSignInOwned({ name: "Bea_2", uuid: "u2", owned: true }), { name: "Bea_2", preview: false, owned: true, uuid: "u2" });
assert.equal(account.accountMayDownload("playhorizon.dev", true), true);
assert.ok(!JSON.stringify([...local.values()]).includes("u2"), "the answer is not written to storage");
// Another kept name is not owned because one account is; signing out forgets the answer.
assert.equal(account.accountSwitch("Alex"), true);
assert.equal(account.accountMayDownload("playhorizon.dev", true), false);
account.accountRemove("Bea_2");
account.accountSignIn("Bea_2");
assert.equal(account.accountLoad().owned, false, "a name typed after signing out is a preview again");
account.accountRemove("Bea_2");
assert.equal(account.accountSwitch("Alex"), true);
assert.ok(!JSON.stringify([...local.values()]).includes("token"), "no token is kept");
account.accountSignOut();
assert.equal(account.accountLoad(), null);
local.set("horizon.account", JSON.stringify({ name: "no good!" }));
assert.equal(account.accountLoad(), null, "a damaged saved account is not trusted");

// ---- addresses: https on Mojang's hosts only ----
assert.ok(harness.harnessUrlOk("https://piston-data.mojang.com/v1/objects/x/client.jar"));
assert.ok(harness.harnessUrlOk("https://resources.download.minecraft.net/ab/abcd"));
assert.ok(!harness.harnessUrlOk("http://piston-data.mojang.com/x"), "plain http");
assert.ok(!harness.harnessUrlOk("https://evil.example/piston-data.mojang.com"), "a lookalike path");
assert.ok(!harness.harnessUrlOk("https://mojang.com.evil.example/x"), "a lookalike host");
assert.ok(!harness.harnessUrlOk("https://notmojang.com/x"), "a host that only ends like Mojang's");
assert.ok(!harness.harnessUrlOk("not a url"));

// ---- manifest lookup and SHA-1 (the published test vector for "abc") ----
const manifest = { versions: [{ id: "26.4", url: "u4" }, { id: "26.3", url: "u3" }] };
assert.equal(harness.harnessFindVersion(manifest, "26.3").url, "u3");
assert.equal(harness.harnessFindVersion(manifest, "1.0"), null);
assert.equal(harness.harnessFindVersion({}, "26.3"), null);
assert.equal(await harness.harnessSha1(new TextEncoder().encode("abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");

// ---- a run against a fake Mojang ----
const sha1 = (bytes) => createHash("sha1").update(bytes).digest("hex");
const jar = new Uint8Array(5000).map((_, i) => (i * 7) & 255);
// Two stand-in assets and the index that names them, as Mojang's asset index does (path -> hash and size).
const oggBytes = new Uint8Array(300).map((_, i) => (i * 13) & 255);
const langBytes = new TextEncoder().encode('{"language.name":"Deutsch"}');
const objects = {
  "minecraft/sounds/mob/pig/say1.ogg": { hash: sha1(oggBytes), size: oggBytes.length },
  "minecraft/lang/de_de.json": { hash: sha1(langBytes), size: langBytes.length },
  "minecraft/lang/fr_fr.json": { hash: sha1(new TextEncoder().encode("x")), size: 1 },
  "minecraft/lang/not valid.json": { hash: sha1(langBytes), size: langBytes.length },
  "minecraft/sounds/bad.ogg": { hash: "NOT-A-HASH", size: 3 },
};
const index = new TextEncoder().encode(JSON.stringify({ objects }));
const assetBodies = new Map([
  [sha1(oggBytes), oggBytes],
  [sha1(langBytes), langBytes],
]);
let jarServed = jar;
let versionHost = "piston-meta.mojang.com";
const calls = [];
globalThis.fetch = async (url) => {
  calls.push(String(url));
  const body = (bytes) => ({ ok: true, status: 200, body: { getReader: () => { let sent = false; return { read: async () => (sent ? { done: true } : ((sent = true), { done: false, value: bytes })) }; } } });
  const json = (value) => ({ ok: true, status: 200, json: async () => value });
  if (String(url).endsWith("version_manifest_v2.json")) return json({ versions: [{ id: "26.3", url: `https://${versionHost}/v/26.3.json` }] });
  if (String(url).includes("/v/26.3.json")) {
    return json({
      downloads: { client: { url: "https://piston-data.mojang.com/c.jar", size: jar.length, sha1: sha1(jar) } },
      assetIndex: { url: "https://piston-meta.mojang.com/a.json", size: index.length, sha1: sha1(index) },
    });
  }
  const asset = /\/([0-9a-f]{2})\/([0-9a-f]{40})$/.exec(String(url));
  if (asset && assetBodies.has(asset[2])) {
    const bytes = assetBodies.get(asset[2]);
    return { ok: true, status: 200, arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length) };
  }
  if (String(url).endsWith("c.jar")) return body(jarServed);
  if (String(url).endsWith("a.json")) return body(index);
  return { ok: false, status: 404 };
};

// ---- the gate: without an account found to own the game, Mojang is asked for nothing ----
// (No account here, and this is not a developer's page: node has no location.)
const somewhere = { hash: sha1(oggBytes), size: oggBytes.length };
await assert.rejects(harness.harnessRun("26.3"), /Sign in with a Microsoft account/);
await assert.rejects(harness.harnessAssetFetch(undefined, somewhere), /Sign in with a Microsoft account/);
assert.deepEqual(await harness.harnessTouchTextures(), {});
assert.deepEqual(calls, [], "not one request was made");
assert.equal(disk.size, 0);
// A typed name changes nothing here.
account.accountSignIn("Alex");
await assert.rejects(harness.harnessRun("26.3"), /Sign in with a Microsoft account/);
assert.deepEqual(calls, []);
account.accountSignOut();
// From here on: an account that owns the game.
account.accountSignInOwned({ name: "Owner_1", uuid: "o1", owned: true });

// A jar that changed on the way is refused and nothing is kept.
jarServed = jar.map((b, i) => (i === 100 ? b ^ 1 : b));
await assert.rejects(harness.harnessRun("26.3"), /checksum/);
assert.equal(harness.harnessState.kept, null);
assert.match(harness.harnessState.error, /checksum/);
assert.equal(disk.size, 0, "a refused download leaves nothing behind");
assert.equal(harness.harnessState.running, false);

// A manifest that points off Mojang's hosts is not followed.
jarServed = jar;
versionHost = "evil.example";
calls.length = 0;
await assert.rejects(harness.harnessRun("26.3"), /not Mojang's/);
assert.ok(!calls.some((url) => url.includes("evil.example")), "the foreign address was never requested");
versionHost = "piston-meta.mojang.com";

// A version Mojang does not list is said plainly.
await assert.rejects(harness.harnessRun("0.0"), /no version 0\.0/);

// The good run keeps both files, verified, and reports it.
await harness.harnessRun("26.3");
assert.equal(harness.harnessState.kept.version, "26.3");
assert.equal(harness.harnessState.kept.client.sha1, sha1(jar));
assert.deepEqual(await harness.harnessRead("client.jar"), jar);
assert.deepEqual(await harness.harnessRead("assets.json"), index);
assert.equal(harness.harnessState.error, null);

// ---- sounds and languages: named by Mojang's index, fetched through the pass-through, checked ----
const assets = await harness.harnessAssets();
assert.equal(assets.get("minecraft/sounds/mob/pig/say1.ogg").size, oggBytes.length);
assert.ok(!assets.has("minecraft/sounds/bad.ogg"), "an index entry without a real SHA-1 is dropped");
const langs = await import("../langs.js");
assert.deepEqual(langs.langCodes(assets).sort(), ["de_de", "fr_fr"], "only well-formed language entries");

calls.length = 0;
const pig = assets.get("minecraft/sounds/mob/pig/say1.ogg");
assert.deepEqual(await harness.harnessAssetFetch(undefined, pig), oggBytes);
assert.equal(calls[0], `/mojang-assets/${pig.hash.slice(0, 2)}/${pig.hash}`, "by default through this site's own address");
await harness.harnessAssetFetch("https://example.test/p/", pig);
assert.equal(calls[1], `https://example.test/p/${pig.hash.slice(0, 2)}/${pig.hash}`, "a custom address is used as given");
// A pass-through that changes a byte cannot get a file into the game.
assetBodies.set(pig.hash, oggBytes.map((b, i) => (i === 5 ? b ^ 1 : b)));
await assert.rejects(harness.harnessAssetFetch(undefined, pig), /checksum/);
assetBodies.set(pig.hash, oggBytes.subarray(0, 100));
await assert.rejects(harness.harnessAssetFetch(undefined, pig), /checksum/, "a short file");
assetBodies.set(pig.hash, oggBytes);
// A hash that is not 40 hex digits never becomes part of an address.
assert.throws(() => harness.harnessAssetUrl("/x/", "../../etc/passwd"), /not a SHA-1/);
assert.throws(() => harness.harnessAssetUrl("/x/", "AB".repeat(20)), /not a SHA-1/, "upper case");
// Without the downloaded files there is no asset list, so nothing is fetched.
harness.harnessState.kept = null;
assert.equal(await harness.harnessAssets(), null);
await harness.harnessLoadKept("26.3");

// ---- taking the assets in: the jar's resources and Mojang's side files, as they are, and no code ----
// A zip with stored entries, enough for the reader (it does not check CRCs).
const zipOf = (files) => {
  const enc = new TextEncoder();
  const parts = [];
  const central = [];
  let offset = 0;
  for (const [name, data] of files) {
    const n = enc.encode(name);
    const local = new Uint8Array(30 + n.length);
    const lv = new DataView(local.buffer);
    lv.setUint32(0, 0x04034b50, true);
    lv.setUint32(18, data.length, true);
    lv.setUint32(22, data.length, true);
    lv.setUint16(26, n.length, true);
    local.set(n, 30);
    const entry = new Uint8Array(46 + n.length);
    const ev = new DataView(entry.buffer);
    ev.setUint32(0, 0x02014b50, true);
    ev.setUint32(20, data.length, true);
    ev.setUint32(24, data.length, true);
    ev.setUint16(28, n.length, true);
    ev.setUint32(42, offset, true);
    entry.set(n, 46);
    parts.push(local, data);
    central.push(entry);
    offset += local.length + data.length;
  }
  const dir = central.reduce((sum, e) => sum + e.length, 0);
  const end = new Uint8Array(22);
  const dv = new DataView(end.buffer);
  dv.setUint32(0, 0x06054b50, true);
  dv.setUint16(10, files.length, true);
  dv.setUint32(12, dir, true);
  dv.setUint32(16, offset, true);
  const all = [...parts, ...central, end];
  const out = new Uint8Array(all.reduce((sum, p) => sum + p.length, 0));
  let at = 0;
  for (const p of all) (out.set(p, at), (at += p.length));
  return out;
};
const text = (s) => new TextEncoder().encode(s);
const placeholder = text("1x1 placeholder");
const panorama = new Uint8Array(64).map((_, i) => i);
const unifont = text('{"providers":[]}');
const ingestJar = zipOf([
  ["assets/minecraft/lang/en_us.json", text('{"a":"b"}')],
  ["assets/minecraft/textures/block/stone.png", text("stone")],
  ["assets/minecraft/textures/gui/title/background/panorama_0.png", placeholder],
  ["assets/minecraft/textures/entity/player/wide/steve.png", text("steve")],
  ["data/minecraft/loot_table/blocks/stone.json", text("{}")],
  ["pack.png", text("icon")],
  ["net/minecraft/client/Minecraft.class", text("CAFEBABE")],
  ["com/mojang/Thing.class", text("CAFEBABE")],
  ["assets/minecraft/Odd.class", text("CAFEBABE")],
  ["META-INF/MANIFEST.MF", text("x")],
  ["version.json", text("{}")],
  // One file in each folder the game reads regrouped (horizon-prepare's WORLDGEN_BUNDLES), plus extras to check order.
  ...[
    "worldgen/noise", "worldgen/density_function", "worldgen/material_rule", "worldgen/material_condition",
    "worldgen/noise_settings", "worldgen/carver", "worldgen/biome", "worldgen/world_preset", "worldgen/feature",
    "worldgen/placed_feature", "worldgen/block_state_provider", "tags/worldgen/biome", "tags/worldgen/feature",
    "tags/block", "tags/fluid", "worldgen/processor_list", "worldgen/template_pool", "worldgen/structure",
    "worldgen/structure_set", "damage_type", "tags/damage_type",
  ].map((folder) => [`data/minecraft/${folder}/one.json`, text(`{"folder":"${folder}"}`)]),
  ["data/minecraft/tags/block/sub/zeta.json", text('{"values":["minecraft:stone"]}')],
  ["data/minecraft/tags/block/alpha.json", text('{"values":["#minecraft:sub/zeta"]}')],
  ["data/minecraft/tags/block/readme.txt", text("not a tag")],
  ["data/minecraft/structure/village/plains/houses/a.nbt", text("NBT-A")],
  ["data/minecraft/structure/igloo/top.nbt", text("NBT-B")],
]);
const ingestBodies = new Map();
const side = (key, bytes) => {
  ingestBodies.set(sha1(bytes), bytes);
  return [key, { hash: sha1(bytes), size: bytes.length }];
};
const ingestIndex = Object.fromEntries([
  side("minecraft/textures/gui/title/background/panorama_0.png", panorama),
  side("minecraft/font/include/unifont.json", unifont),
  side("minecraft/sounds.json", text("{}")),
  side("pack.mcmeta", text('{"pack":{}}')),
  side("minecraft/sounds/mob/pig/say1.ogg", text("ogg")),
  side("minecraft/lang/de_de.json", text("{}")),
  side("icons/icon_16x16.png", text("icon")),
  side("realms/textures/gui/images/1.png", text("realms")),
  side("minecraft/../../escape.png", text("evil")),
]);
for (const [hash, bytes] of ingestBodies) assetBodies.set(hash, bytes);
const savedDisk = new Map(disk);
disk.set("file:client.jar", ingestJar);
disk.set("file:assets.json", text(JSON.stringify({ objects: ingestIndex })));
harness.harnessState.kept = { version: "26.3", at: 0, client: { size: ingestJar.length, sha1: "x" }, assetIndex: { size: 1, sha1: "ingest-test" } };

const mounted = new Map();
const fakeGame = { add_uploaded_file: (path, bytes) => mounted.set(path, bytes) };
const progress = [];
// Files kept from an earlier visit do not start the game by themselves: signed out, nothing is handed over,
// and the sounds and languages are not fetched either.
account.accountSignOut();
calls.length = 0;
await assert.rejects(harness.harnessIngest(fakeGame), /Sign in with a Microsoft account/);
await (await import("../sounds.js")).soundsEnsure({ sound: "full", soundMusic: true });
await langs.langsEnsure({ lang: "de_de", langAll: true });
assert.equal(mounted.size, 0);
assert.deepEqual(calls, [], "kept files without an owner: no request, nothing mounted");
account.accountSignInOwned({ name: "Owner_1", uuid: "o1", owned: true });
const taken = await harness.harnessIngest(fakeGame, { onProgress: (done, total) => progress.push([done, total]) });
const R = "/horizon/resources/";
assert.deepEqual(mounted.get(`${R}assets/minecraft/textures/block/stone.png`), text("stone"), "the jar's assets, byte for byte");
assert.deepEqual(mounted.get(`${R}data/minecraft/loot_table/blocks/stone.json`), text("{}"), "the jar's data");
assert.deepEqual(mounted.get(`${R}pack.png`), text("icon"));
assert.deepEqual(mounted.get(`${R}assets/minecraft/lang/en_us.json`), text('{"a":"b"}'), "en_us comes with the jar");
assert.deepEqual(mounted.get(`${R}assets/minecraft/textures/gui/title/background/panorama_0.png`), panorama, "Mojang's full panorama replaces the jar's placeholder");
assert.deepEqual(mounted.get(`${R}assets/minecraft/font/include/unifont.json`), unifont);
assert.ok(mounted.has(`${R}assets/minecraft/sounds.json`) && mounted.has(`${R}assets/pack.mcmeta`), "the side files go where the game reads them");
assert.ok(![...mounted.keys()].some((p) => /\.class$|META-INF|net\/minecraft|com\/mojang|version\.json/.test(p)), "Mojang's code is never mounted");
assert.ok(![...mounted.keys()].some((p) => /sounds\/mob|lang\/de_de|icons|realms|escape/.test(p)), "sounds, other languages, icons, Realms and unsafe paths are not taken here");
assert.ok([...mounted.keys()].every((p) => p.startsWith(R) && !p.includes("..")), "everything stays in the game's folder");
assert.equal(taken.files, mounted.size + 1, "one path is written twice: the panorama, placeholder then Mojang's full file");
assert.deepEqual(progress.at(-1), [taken.files, taken.files], "progress ends complete");

// The regroupings the game reads, made from the jar's own files: name order, the files' own text, nothing else.
const json = (path) => JSON.parse(new TextDecoder().decode(mounted.get(`${R}${path}`)));
assert.deepEqual(json("block-tags.json"), {
  "minecraft:alpha": '{"values":["#minecraft:sub/zeta"]}',
  "minecraft:one": '{"folder":"tags/block"}',
  "minecraft:sub/zeta": '{"values":["minecraft:stone"]}',
});
assert.deepEqual(Object.keys(json("block-tags.json")), ["minecraft:alpha", "minecraft:one", "minecraft:sub/zeta"], "keys in name order");
assert.deepEqual(json("worldgen/block_tags.json"), json("block-tags.json"), "the same tags in the world generator's bundle");
assert.deepEqual(json("worldgen/noises.json"), { "minecraft:one": '{"folder":"worldgen/noise"}' });
assert.deepEqual(json("damage-types.json"), { "minecraft:one": '{"folder":"damage_type"}' });
assert.deepEqual(json("damage-tags.json"), { "minecraft:one": '{"folder":"tags/damage_type"}' });
assert.equal([...mounted.keys()].filter((p) => p.startsWith(`${R}worldgen/`) && p.endsWith(".json")).length, 19, "every bundle");
assert.deepEqual(mounted.get(`${R}worldgen/structure/minecraft/village/plains/houses/a.nbt`), text("NBT-A"), "templates copied as they are");
assert.deepEqual(mounted.get(`${R}worldgen/structure/minecraft/igloo/top.nbt`), text("NBT-B"));
// A jar missing one of those folders is refused, rather than starting a world generator with a hole in it.
assert.throws(() => harness.harnessDerived(new Map([["data/minecraft/worldgen/noise/one.json", text("{}")]])), /no data\/minecraft\/worldgen\/density_function/);

// `only` takes in just a folder (the launcher's own instance needs the default skins and nothing else).
mounted.clear();
const skins = await harness.harnessIngest(fakeGame, { only: "assets/minecraft/textures/entity/player/" });
assert.deepEqual([...mounted.keys()], [`${R}assets/minecraft/textures/entity/player/wide/steve.png`]);
assert.equal(skins.files, 1);

// The entity models are read from the jar by the game's own instance, once per jar, and kept.
let reads = 0;
const reader = {
  add_uploaded_file: (path, bytes) => mounted.set(path, bytes),
  entity_models: (jarBytes) => {
    reads += 1;
    assert.equal(jarBytes.length, ingestJar.length, "the reader gets the downloaded jar");
    return text('{"minecraft:pig#main":{}}');
  },
};
mounted.clear();
await harness.harnessIngest(reader);
assert.deepEqual(mounted.get(`${R}entity-models.json`), text('{"minecraft:pig#main":{}}'));
mounted.clear();
await harness.harnessIngest(reader);
assert.equal(reads, 1, "read once, then taken from the browser's copy");
assert.deepEqual(mounted.get(`${R}entity-models.json`), text('{"minecraft:pig#main":{}}'));
// A reader that fails leaves the game to start without models; nothing is kept for that jar.
for (const key of [...disk.keys()]) if (key.startsWith("models:")) disk.delete(key);
const broken = { add_uploaded_file: (path, bytes) => mounted.set(path, bytes), entity_models: () => { throw new Error("bad jar"); } };
mounted.clear();
const warn = console.warn;
console.warn = () => {};
await harness.harnessIngest(broken);
console.warn = warn;
assert.ok(!mounted.has(`${R}entity-models.json`));
assert.ok(![...disk.keys()].some((key) => key.startsWith("models:")));

// A side file Mojang's index lists but the pass-through changed is refused, not mounted.
mounted.clear();
assetBodies.set(sha1(panorama), panorama.map((b) => b ^ 1));
await assert.rejects(harness.harnessIngest(fakeGame), /checksum/);
assetBodies.set(sha1(panorama), panorama);

// Nothing downloaded, nothing to take in.
harness.harnessState.kept = null;
await assert.rejects(harness.harnessIngest(fakeGame), /not been downloaded/);
disk.clear();
for (const [key, value] of savedDisk) disk.set(key, value);

// The path rules on their own.
assert.ok(harness.harnessJarWanted("assets/minecraft/x.png") && harness.harnessJarWanted("data/minecraft/x.json") && harness.harnessJarWanted("pack.png"));
assert.ok(!harness.harnessJarWanted("net/minecraft/X.class") && !harness.harnessJarWanted("assets/minecraft/X.class") && !harness.harnessJarWanted("META-INF/x"));
assert.equal(harness.harnessIndexPath("minecraft/font/unifont.zip"), "assets/minecraft/font/unifont.zip");
assert.equal(harness.harnessIndexPath("pack.mcmeta"), "assets/pack.mcmeta");
assert.equal(harness.harnessIndexPath("minecraft/sounds/x.ogg"), null);
assert.equal(harness.harnessIndexPath("realms/lang/en_us.json"), null);

// What is kept is found again, only for the same version, and can be removed.
harness.harnessState.kept = null;
assert.equal((await harness.harnessLoadKept("26.3")).client.size, jar.length);
assert.equal(await harness.harnessLoadKept("26.4"), null);
await harness.harnessLoadKept("26.3");
await harness.harnessClear();
assert.equal(harness.harnessState.kept, null);
assert.equal(disk.size, 0);

// ---- touch textures: from Mojang's own repository at the pinned revision, checked by Git object id ----
// `git hash-object` of "hello\n" is ce01362...
assert.equal(await harness.harnessGitBlob(text("hello\n")), "ce013625030ba8dba906f756967f9e9ca394464a");
const { readFileSync, existsSync } = await import("node:fs");
const realJump = new URL("../../.local/private-web/touch/jump.png", import.meta.url);
const touchCalls = [];
globalThis.fetch = async (url) => {
  touchCalls.push(String(url));
  if (String(url).endsWith("/ui/jump.png") && existsSync(realJump)) {
    const bytes = new Uint8Array(readFileSync(realJump));
    return { ok: true, status: 200, arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length) };
  }
  if (String(url).endsWith("/ui/sneak.png")) return { ok: true, status: 200, arrayBuffer: async () => text("not Mojang's sneak").buffer };
  return { ok: false, status: 404 };
};
const touch = await harness.harnessTouchTextures();
const base = `https://raw.githubusercontent.com/Mojang/bedrock-samples/${harness.HARNESS_TOUCH_REVISION}/resource_pack/textures/`;
assert.equal(touchCalls.length, 39, "every texture is asked for once");
assert.ok(touchCalls.every((url) => url.startsWith(base)), "only Mojang's repository, at the pinned revision");
assert.ok(!("sneak" in touch), "a file that does not match Mojang's is left out");
if (existsSync(realJump)) {
  assert.match(touch.jump, /^data:image\/png;base64,iVBORw0KGgo/, "Mojang's real file is taken");
  assert.equal(await harness.harnessTouchTextures(), touch, "fetched once per page");
} else {
  // No file matched (this checkout has no local copy of Mojang's): nothing is remembered, so the next Play tries again.
  assert.ok(!("jump" in touch));
  touchCalls.length = 0;
  await harness.harnessTouchTextures();
  assert.equal(touchCalls.length, 39, "a run that got nothing is tried again");
}

// ---- a passing failure is retried, a refusal is not, and a broken download goes on where it stopped ----
const answer = (bytes) => ({ ok: true, status: 200, arrayBuffer: async () => bytes.slice().buffer });
const flaky = text("a file behind a bad connection");
const flakyEntry = { hash: sha1(flaky), size: flaky.length };
let asked = 0;
globalThis.fetch = async () => {
  asked += 1;
  if (asked === 1) throw new TypeError("Failed to fetch");
  if (asked === 2) return { ok: false, status: 502 };
  return answer(flaky);
};
assert.deepEqual(await harness.harnessAssetFetch(undefined, flakyEntry), flaky);
assert.equal(asked, 3);
asked = 0;
globalThis.fetch = async () => ((asked += 1), { ok: false, status: 404 });
await assert.rejects(harness.harnessAssetFetch(undefined, flakyEntry), /404/);
assert.equal(asked, 1, "a file that is not there is not asked for again");

// With nothing answering, a long queue is given up rather than asked for file by file.
asked = 0;
const given = await harness.harnessPool(Array.from({ length: 500 }, () => flakyEntry), 4, (entry) => harness.harnessAssetFetch(undefined, entry));
assert.equal(given.failed, 500, "every file that is missing is counted");
assert.ok(asked < 30, `asked ${asked} times`);
assert.match(given.why, /pass-through/);

// The jar breaks off half way: the rest is asked for with Range, and the whole is checked.
const ranges = [];
let cut = true;
globalThis.fetch = async (url, options) => {
  const reply = (bytes, status = 200) => ({
    ok: true,
    status,
    body: { getReader: () => { let step = 0; return { read: async () => {
      step += 1;
      if (step === 1) return { done: false, value: bytes };
      if (cut && status === 200 && bytes.length < jar.length) { cut = false; throw new TypeError("network error"); }
      return { done: true };
    } }; } },
  });
  if (String(url).endsWith("version_manifest_v2.json")) return { ok: true, status: 200, json: async () => ({ versions: [{ id: "26.3", url: "https://piston-meta.mojang.com/v.json" }] }) };
  if (String(url).endsWith("v.json")) return { ok: true, status: 200, json: async () => ({ downloads: { client: { url: "https://piston-data.mojang.com/c.jar", size: jar.length, sha1: sha1(jar) } }, assetIndex: { url: "https://piston-meta.mojang.com/a.json", size: index.length, sha1: sha1(index) } }) };
  if (String(url).endsWith("a.json")) return reply(index);
  const range = options?.headers?.Range;
  ranges.push(range ?? null);
  if (range) return reply(jar.subarray(Number(/bytes=(\d+)-/.exec(range)[1])), 206);
  return reply(cut ? jar.subarray(0, 2000) : jar);
};
account.accountSignInOwned({ name: "Owner_1", uuid: "o1", owned: true });
await harness.harnessRun("26.3");
assert.deepEqual(ranges, [null, "bytes=2000-"]);
assert.deepEqual(await harness.harnessRead("client.jar"), jar);
assert.equal(harness.harnessState.done, harness.harnessState.total);

console.log("harness-check: ok");
