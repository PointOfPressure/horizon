// The harness: gets the game's files from Mojang's own servers into this browser, and nothing else.
//
// Web Horizon ships no Minecraft file: no texture, sound, language file, data pack or jar is part of the
// page, the launcher or any release. What the page does hold is code that, on the player's device, asks
// Mojang for the client jar and the asset index (the same files the official launcher downloads), checks
// them against the SHA-1 Mojang publishes, and keeps them in this browser's IndexedDB. They are never
// uploaded anywhere. Later steps (unpacking, preparing, running) read them from here.
//
// The addresses all come from Mojang's version manifest, and only https addresses on Mojang's own
// hosts are followed. Mojang can change a host or its CORS rules at any time; a passing failure (a dropped
// connection, a busy server, damaged bytes) is retried against the same address, and nothing is ever retried
// against another source.
import { accountMayDownload } from "./account.js";
import { zipRead } from "./zip.js";
const HARNESS_MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const HARNESS_SUFFIXES = [".mojang.com", ".minecraft.net"];
const HARNESS_DB = "horizon-mojang";

// What the UI reads. `kept` is `{ version, at, client: { size, sha1 }, assetIndex: { size, sha1 } }` once the
// files are on this device.
export const harnessState = { running: false, text: "", done: 0, total: 0, error: null, kept: null };
const harnessListeners = new Set();
let harnessAbort = null;

export function harnessOnChange(fn) {
  harnessListeners.add(fn);
  return () => harnessListeners.delete(fn);
}
function harnessEmit() {
  for (const fn of [...harnessListeners]) fn(harnessState);
}

// Whether `url` is an https address on one of Mojang's hosts.
export function harnessUrlOk(url) {
  try {
    const parsed = new URL(url);
    return parsed.protocol === "https:" && HARNESS_SUFFIXES.some((suffix) => parsed.hostname.endsWith(suffix));
  } catch {
    return false;
  }
}

// The manifest entry for a release id, or null.
export function harnessFindVersion(manifest, id) {
  const versions = Array.isArray(manifest?.versions) ? manifest.versions : [];
  return versions.find((entry) => entry?.id === id) ?? null;
}

// Lowercase hex SHA-1 of the bytes (the hash Mojang publishes for its downloads).
export async function harnessSha1(bytes) {
  const digest = new Uint8Array(await globalThis.crypto.subtle.digest("SHA-1", bytes));
  return Array.from(digest, (b) => b.toString(16).padStart(2, "0")).join("");
}

function harnessOpen() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(HARNESS_DB, 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore("files");
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}
async function harnessTx(mode, run) {
  const db = await harnessOpen();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction("files", mode);
      const request = run(tx.objectStore("files"));
      tx.oncomplete = () => resolve(request?.result);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error ?? new Error("storage was refused"));
    });
  } finally {
    db.close();
  }
}

// The bytes kept under `name` ("client.jar", "assets.json"), or undefined.
export function harnessRead(name) {
  return harnessTx("readonly", (store) => store.get(`file:${name}`));
}

// Reads what is kept for `version` into harnessState.kept (null when nothing, or another version).
export async function harnessLoadKept(version) {
  const meta = await harnessTx("readonly", (store) => store.get("meta")).catch(() => null);
  harnessState.kept = meta && meta.version === version ? meta : null;
  harnessEmit();
  return harnessState.kept;
}

export async function harnessClear() {
  await harnessTx("readwrite", (store) => store.clear());
  harnessIndexCache = null;
  harnessState.kept = null;
  harnessState.error = null;
  harnessEmit();
}

export function harnessCancel() {
  harnessAbort?.abort();
}

// Council decision P45: the page asks Mojang for nothing, and hands none of its files to the game, until the
// active account was found to own Minecraft: Java Edition (account.js). Every request to Mojang and every start
// of the game with its files goes through this one check, whatever part of the page asked.
export function harnessAllowed() {
  return accountMayDownload();
}
function harnessGate() {
  if (!harnessAllowed()) throw new Error("Sign in with a Microsoft account that owns Minecraft: Java Edition first.");
}

// ---- Retrying -------------------------------------------------------------------------------
//
// The pauses before each further attempt, and how long a request may bring nothing before it is given up.
export const HARNESS_RETRY_DELAYS = [400, 1200, 3000, 6000];
const HARNESS_STALL_MS = 30000;
const HARNESS_ASSET_TIMEOUT_MS = 120000;

function harnessHttpError(what, status) {
  return Object.assign(new Error(`${what}: ${status}`), { status });
}
// Whether another attempt can help: not for a refusal (404, 403, 400…) or a full or closed browser storage.
function harnessTransient(error) {
  const status = error?.status;
  return status === undefined || status === 408 || status === 425 || status === 429 || status >= 500;
}
function harnessWait(ms, signal) {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(signal.reason);
    const stop = () => (clearTimeout(timer), reject(signal.reason));
    const timer = setTimeout(() => (signal?.removeEventListener("abort", stop), resolve()), ms);
    signal?.addEventListener("abort", stop, { once: true });
  });
}
// `attempt(signal, alive)` until it succeeds, a failure that will not pass, the last pause, or `signal`. `alive()`
// restarts the stall clock. `onRetry(error, next, attempts)` says what is being waited out.
export async function harnessRetry(attempt, { signal, stallMs = HARNESS_STALL_MS, onRetry } = {}) {
  for (let tries = 0; ; tries++) {
    if (signal?.aborted) throw signal.reason;
    const one = new AbortController();
    const forward = () => one.abort(signal.reason);
    signal?.addEventListener("abort", forward, { once: true });
    let timer;
    const alive = () => {
      clearTimeout(timer);
      timer = setTimeout(() => one.abort(new Error("the connection stopped responding")), stallMs);
    };
    try {
      alive();
      return await attempt(one.signal, alive);
    } catch (thrown) {
      if (signal?.aborted) throw signal.reason;
      const error = one.signal.aborted ? one.signal.reason : thrown;
      if (tries >= HARNESS_RETRY_DELAYS.length || !harnessTransient(error)) throw error;
      onRetry?.(error, tries + 2, HARNESS_RETRY_DELAYS.length + 1);
      await harnessWait(HARNESS_RETRY_DELAYS[tries], signal);
    } finally {
      clearTimeout(timer);
      signal?.removeEventListener("abort", forward);
    }
  }
}

// The sentence for a failure: the browser's own "Failed to fetch" / "Load failed" says nothing to a player.
export function harnessWhy(error) {
  if (error?.name === "QuotaExceededError") return "this browser has no room left to keep the files (free some space, or leave private browsing)";
  if (error instanceof TypeError) return `no answer (check the connection; a content blocker can also stop it): ${error.message}`;
  return String(error?.message ?? error);
}

function harnessRetryText(error, next, attempts) {
  harnessStep(`Connection problem (${harnessWhy(error)}). Trying again, attempt ${next} of ${attempts}…`);
}

async function harnessJson(url, signal) {
  harnessGate();
  if (!harnessUrlOk(url)) throw new Error(`refusing an address that is not Mojang's: ${url}`);
  return harnessRetry(async (one) => {
    const response = await fetch(url, { signal: one });
    if (!response.ok) throw harnessHttpError(new URL(url).hostname, response.status);
    return response.json();
  }, { signal, onRetry: harnessRetryText });
}

// Downloads `url` into one array, counting bytes into the state, and checks its length and SHA-1. A download that
// breaks off goes on from the bytes already here (an HTTP Range request); one the server or browser will not resume,
// or whose bytes turn out damaged, starts again from the beginning.
async function harnessDownload(url, expected, signal, step) {
  harnessGate();
  if (!harnessUrlOk(url)) throw new Error(`refusing an address that is not Mojang's: ${url}`);
  const base = harnessState.done;
  let chunks = [];
  let size = 0;
  let resume = true;
  const restart = () => {
    chunks = [];
    size = 0;
    harnessState.done = base;
  };
  return harnessRetry(async (one, alive) => {
    harnessStep(step);
    const ranged = resume && size > 0;
    let response;
    try {
      response = await fetch(url, ranged ? { signal: one, headers: { Range: `bytes=${size}-` } } : { signal: one });
    } catch (error) {
      // A browser that asks leave for the Range header first, and is refused, gets the whole file instead.
      if (ranged && !one.aborted) resume = false;
      throw error;
    }
    if (ranged && response.status === 416) restart();
    if (!response.ok) throw response.status === 416 ? new Error("the server would not resume the download") : harnessHttpError(new URL(url).hostname, response.status);
    if (ranged && response.status !== 206) restart();
    const reader = response.body.getReader();
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      alive();
      chunks.push(value);
      size += value.length;
      harnessState.done += value.length;
      harnessEmit();
    }
    // Short: the next attempt asks for the rest.
    if (size < expected.size) throw new Error(`${expected.label}: got ${size} bytes, expected ${expected.size}`);
    const bytes = new Uint8Array(size);
    let at = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, at);
      at += chunk.length;
    }
    if (size !== expected.size || (await harnessSha1(bytes)) !== expected.sha1) {
      restart();
      throw new Error(`${expected.label}: the download does not match Mojang's checksum`);
    }
    return bytes;
  }, { signal, onRetry: harnessRetryText });
}

// ---- The game's other assets: sounds, music, languages ---------------------------------------
//
// Mojang's asset index (kept above) names every one of them by a SHA-1; the file itself lives at
// resources.download.minecraft.net/<first two hex digits>/<sha1>. That host sends no CORS headers, so a
// page cannot read it directly. A pass-through on this site's own origin (tools/mojang-assets-worker.js in
// production, web/dev-server.py in development) forwards GET requests for exactly that path and stores
// nothing. The proxy is not trusted: every file is checked against the SHA-1 from the index, so what the game
// receives is Mojang's file or nothing.
//
// `base` is the proxy's address, ending in a slash.
export const HARNESS_ASSET_BASE = "/mojang-assets/";
const HARNESS_HASH = /^[0-9a-f]{40}$/;
let harnessIndexCache = null;

// The asset index as a Map of path ("minecraft/sounds/mob/pig/say1.ogg") -> { hash, size }, from the copy kept
// by harnessRun; null when the game's files have not been downloaded yet.
export async function harnessAssets() {
  const kept = harnessState.kept;
  if (!kept) return null;
  if (harnessIndexCache?.sha1 === kept.assetIndex.sha1) return harnessIndexCache.map;
  const bytes = await harnessRead("assets.json");
  if (!bytes) return null;
  const objects = JSON.parse(new TextDecoder().decode(bytes))?.objects ?? {};
  const map = new Map();
  for (const [path, entry] of Object.entries(objects)) {
    if (HARNESS_HASH.test(String(entry?.hash)) && Number.isSafeInteger(entry?.size)) map.set(path, { hash: entry.hash, size: entry.size });
  }
  harnessIndexCache = { sha1: kept.assetIndex.sha1, map };
  return map;
}

// The proxy address of the file with this SHA-1.
export function harnessAssetUrl(base, hash) {
  if (!HARNESS_HASH.test(String(hash))) throw new Error("not a SHA-1");
  return `${base || HARNESS_ASSET_BASE}${hash.slice(0, 2)}/${hash}`;
}

// Many small files in one request (GET <base>batch?h=<sha1>,<sha1>…): a first download is about 5,000 files, and a
// request each is slow for the player and uses up the pass-through's daily allowance. The answer is each file in
// turn: its length (4 bytes, big-endian; 0xffffffff = not available), then its bytes. Whatever a batch does not
// bring, or brings damaged, is asked for on its own afterwards, with the usual retries.
// More than the lanes can carry at once, so a full batch is always waiting when a lane comes free.
export const HARNESS_ASSET_PARALLEL = 640;
const HARNESS_BATCH_FILES = 48;
const HARNESS_BATCH_BYTES = 2 * 1048576;
const HARNESS_BATCH_LANES = 6;
const HARNESS_BATCH_MISSING = 0xffffffff;
const harnessBatchQueue = [];
let harnessBatchLanes = 0;
let harnessBatchOff = false; // a pass-through without the batch address (web/dev-server.py)
let harnessBatchTimer = 0;

async function harnessBatchRun(jobs) {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), HARNESS_ASSET_TIMEOUT_MS);
  try {
    const response = await fetch(`${HARNESS_ASSET_BASE}batch?h=${jobs.map((job) => job.entry.hash).join(",")}`, { signal: abort.signal });
    if (response.status === 404 || response.status === 405) harnessBatchOff = true;
    if (!response.ok) return;
    const all = new Uint8Array(await response.arrayBuffer());
    const view = new DataView(all.buffer);
    let at = 0;
    for (const job of jobs) {
      if (at + 4 > all.length) break;
      const size = view.getUint32(at);
      at += 4;
      if (size === HARNESS_BATCH_MISSING) continue;
      if (at + size > all.length) break;
      const bytes = all.slice(at, at + size);
      at += size;
      if (size === job.entry.size && (await harnessSha1(bytes)) === job.entry.hash) job.resolve(bytes);
    }
  } catch {
    // Every file still waiting is asked for on its own.
  } finally {
    clearTimeout(timer);
    for (const job of jobs) job.resolve(null);
  }
}
function harnessBatchPump() {
  harnessBatchTimer = 0;
  while (harnessBatchLanes < HARNESS_BATCH_LANES && harnessBatchQueue.length) {
    const jobs = [];
    let bytes = 0;
    while (harnessBatchQueue.length && jobs.length < HARNESS_BATCH_FILES) {
      const next = harnessBatchQueue[0];
      if (next.signal?.aborted || harnessBatchOff) {
        harnessBatchQueue.shift().resolve(null);
        continue;
      }
      if (jobs.length && bytes + next.entry.size > HARNESS_BATCH_BYTES) break;
      bytes += next.entry.size;
      jobs.push(harnessBatchQueue.shift());
    }
    if (!jobs.length) continue;
    if (jobs.length === 1) {
      jobs[0].resolve(null); // one file on its own needs no batch
      continue;
    }
    harnessBatchLanes += 1;
    harnessBatchRun(jobs).finally(() => {
      harnessBatchLanes -= 1;
      harnessBatchTimer ||= setTimeout(harnessBatchPump, 25);
    });
  }
}
// The file from a batch, or null when it has to be asked for on its own.
function harnessBatched(entry, signal) {
  if (harnessBatchOff) return null;
  return new Promise((resolve) => {
    harnessBatchQueue.push({ entry, signal, resolve });
    // A moment for the other files of the same round to join.
    harnessBatchTimer ||= setTimeout(harnessBatchPump, 5);
  });
}

// The bytes of an index entry, fetched through the proxy and checked against its size and SHA-1.
export async function harnessAssetFetch(base, entry, signal) {
  harnessGate();
  const url = harnessAssetUrl(base, entry.hash);
  if (!base || base === HARNESS_ASSET_BASE) {
    const batched = await harnessBatched(entry, signal);
    if (signal?.aborted) throw signal.reason;
    if (batched) return batched;
  }
  return harnessRetry(async (one) => {
    const response = await fetch(url, { signal: one });
    if (!response.ok) throw harnessHttpError(`asset ${entry.hash.slice(0, 8)}`, response.status);
    const bytes = new Uint8Array(await response.arrayBuffer());
    if (bytes.length !== entry.size || (await harnessSha1(bytes)) !== entry.hash) {
      throw new Error(`asset ${entry.hash.slice(0, 8)} does not match Mojang's checksum`);
    }
    return bytes;
  }, { signal, stallMs: HARNESS_ASSET_TIMEOUT_MS });
}

// Runs `work(item)` over `queue`, `parallel` at a time. It gives up on the rest when the browser cannot keep any
// more, or when this many files in a row failed (no connection, or no pass-through): asking for thousands more
// would take hours and end the same way. `onDone()` follows every item. Resolves { failed, why }.
const HARNESS_GIVE_UP_AFTER = 12;
export async function harnessPool(queue, parallel, work, { signal, onDone } = {}) {
  let next = 0;
  let failed = 0;
  let row = 0;
  let why = "";
  let stop = false;
  const worker = async () => {
    while (next < queue.length && !stop && !signal?.aborted) {
      const item = queue[next++];
      try {
        await work(item);
        row = 0;
      } catch (error) {
        if (signal?.aborted) return;
        failed += 1;
        row += 1;
        why = error?.status === 404 ? `${harnessWhy(error)} (if every file answers this, the site serving Web Horizon has no pass-through for Mojang's files at /mojang-assets/)` : harnessWhy(error);
        if (row >= HARNESS_GIVE_UP_AFTER || error?.name === "QuotaExceededError") stop = true;
      }
      onDone?.(failed);
    }
  };
  await Promise.all(Array.from({ length: parallel }, worker));
  // What was never asked for is missing too.
  if (stop) failed += queue.length - next;
  return { failed, why };
}

// ---- Taking the assets in -------------------------------------------------------------------
//
// Nothing is compiled, converted or repacked in the browser. The files Mojang gave us are put, as they are, where
// the game looks for them (`/horizon/resources`, the game's in-memory folder): the jar's assets/ and data/ folders
// and pack.png, and the few files Mojang ships beside the jar rather than in it (the full title panorama, Unifont,
// the built-in resource packs, sounds.json, pack.mcmeta), which replace the jar's placeholders of the same name.
// The jar's Java classes are Mojang's code, not a resource: they are never read, let alone mounted. Sounds and
// languages are mounted by sounds.js and langs.js.
const HARNESS_ROOT = "/horizon/resources/";

// Whether a path inside the client jar is a resource the game reads.
export function harnessJarWanted(name) {
  if (name.endsWith(".class")) return false;
  return name.startsWith("assets/") || name.startsWith("data/") || name === "pack.png";
}

// Where an asset-index entry goes in the game's folder, or null when the game does not take it from here
// (sounds and languages have their own downloads; icons and Realms pictures are not the game's).
export function harnessIndexPath(key) {
  if (key === "pack.mcmeta") return "assets/pack.mcmeta";
  if (!key.startsWith("minecraft/")) return null;
  if (key.startsWith("minecraft/sounds/") || key.startsWith("minecraft/lang/")) return null;
  return `assets/${key}`;
}

// The game reads some of the jar's data/ files regrouped (horizon-prepare's worldgen bundles and tag files): each is
// `{"minecraft:<path>": <the file's text>}` over every `<prefix><path>.json`, in name order. They are made here, on
// the player's device, from the jar they downloaded; none ships with the page.
const HARNESS_WORLDGEN_BUNDLES = [
  ["noises", "worldgen/noise"],
  ["densities", "worldgen/density_function"],
  ["rules", "worldgen/material_rule"],
  ["conditions", "worldgen/material_condition"],
  ["settings", "worldgen/noise_settings"],
  ["carvers", "worldgen/carver"],
  ["biomes", "worldgen/biome"],
  ["world_presets", "worldgen/world_preset"],
  ["features", "worldgen/feature"],
  ["placed_features", "worldgen/placed_feature"],
  ["state_providers", "worldgen/block_state_provider"],
  ["biome_tags", "tags/worldgen/biome"],
  ["feature_tags", "tags/worldgen/feature"],
  ["block_tags", "tags/block"],
  ["fluid_tags", "tags/fluid"],
  ["processor_lists", "worldgen/processor_list"],
  ["template_pools", "worldgen/template_pool"],
  ["structures", "worldgen/structure"],
  ["structure_sets", "worldgen/structure_set"],
];
// The same regrouping kept at the top of the game's folder.
const HARNESS_TOP_BUNDLES = [
  ["block-tags.json", "tags/block"],
  ["damage-types.json", "damage_type"],
  ["damage-tags.json", "tags/damage_type"],
];
const HARNESS_STRUCTURES = "data/minecraft/structure/";

// `{"minecraft:<path>": text}` for the jar's `data/minecraft/<folder>/**.json`, keys in name order.
function harnessResources(files, folder, decoder) {
  const prefix = `data/minecraft/${folder}/`;
  const names = [...files.keys()].filter((n) => n.startsWith(prefix) && n.endsWith(".json")).sort();
  const out = {};
  for (const name of names) out[`minecraft:${name.slice(prefix.length, -5)}`] = decoder.decode(files.get(name));
  return out;
}

// The derived files, as [path, bytes] in the game's folder: worldgen bundles, the top-level tag and damage files,
// and the structure templates (copied as they are). `files` is the jar's entries by name.
export function harnessDerived(files) {
  const decoder = new TextDecoder();
  const encoder = new TextEncoder();
  const out = [];
  for (const [name, folder] of HARNESS_WORLDGEN_BUNDLES) {
    const bundle = harnessResources(files, folder, decoder);
    if (!Object.keys(bundle).length) throw new Error(`the downloaded game has no data/minecraft/${folder}`);
    out.push([`worldgen/${name}.json`, encoder.encode(JSON.stringify(bundle))]);
  }
  for (const [file, folder] of HARNESS_TOP_BUNDLES) {
    out.push([file, encoder.encode(`${JSON.stringify(harnessResources(files, folder, decoder), null, 2)}\n`)]);
  }
  for (const [name, bytes] of files) {
    if (!name.startsWith(HARNESS_STRUCTURES) || !name.endsWith(".nbt")) continue;
    const path = `worldgen/structure/minecraft/${name.slice(HARNESS_STRUCTURES.length)}`;
    if (harnessPathOk(path)) out.push([path, bytes]);
  }
  return out;
}

// The mob, chest and sign models (entity-models.json): Mojang's designs, which the jar holds as code. The game's
// own instance reads them out of the downloaded jar (`entity_models`, horizon-entity-models), once per jar; the
// result is kept beside the jar. Null when this build cannot (an older game) or the reading failed: the game then
// starts without them.
async function harnessEntityModels(wasm, jar, kept) {
  const key = `models:${kept.client.sha1}`;
  const cached = await harnessTx("readonly", (store) => store.get(key)).catch(() => undefined);
  if (cached) return cached;
  if (typeof wasm.entity_models !== "function") return null;
  try {
    const models = new Uint8Array(wasm.entity_models(jar));
    await harnessTx("readwrite", (store) => store.put(models, key)).catch(() => {});
    return models;
  } catch (error) {
    console.warn("Horizon: the entity models could not be read from the jar; the game starts without them:", error);
    return null;
  }
}

// A path that stays inside the game's folder.
function harnessPathOk(path) {
  return path.length > 0 && path.length <= 512 && !path.startsWith("/") && !path.includes("\\") && path.split("/").every((p) => p !== "" && p !== "." && p !== "..");
}

// Puts the downloaded game files into the instance `wasm` (its add_uploaded_file). `only` limits it to paths that
// start with a prefix ("assets/minecraft/textures/entity/player/" for the launcher's own instance, which only
// needs the default skins). `onProgress(done, total)` is called as files go in. Resolves to { files, bytes }.
export async function harnessIngest(wasm, { only = "", base, onProgress } = {}) {
  harnessGate();
  const kept = harnessState.kept;
  if (!kept) throw new Error("the game's files have not been downloaded from Mojang yet");
  const jar = await harnessRead("client.jar");
  const assets = await harnessAssets();
  if (!jar || !assets) throw new Error("the downloaded game files are missing from this browser; download them again");
  const fromJar = await zipRead(jar, (name) => harnessJarWanted(name) && name.startsWith(only));
  const fromIndex = [];
  for (const [key, entry] of assets) {
    const path = harnessIndexPath(key);
    if (path && harnessPathOk(path) && path.startsWith(only)) fromIndex.push([path, entry]);
  }
  // The game-ready regroupings of the jar's own files (only for a whole ingest, not a folder of it).
  const derived = only ? [] : harnessDerived(fromJar);
  const total = fromJar.size + fromIndex.length + derived.length;
  let done = 0;
  let size = 0;
  const put = (path, bytes) => {
    wasm.add_uploaded_file(`${HARNESS_ROOT}${path}`, bytes);
    done += 1;
    size += bytes.length;
    if (done % 200 === 0 || done === total) onProgress?.(done, total);
  };
  for (const [path, bytes] of fromJar) if (harnessPathOk(path)) put(path, bytes);
  for (const [path, bytes] of derived) put(path, bytes);
  if (!only) {
    const models = await harnessEntityModels(wasm, jar, kept);
    if (models) put("entity-models.json", models);
  }
  // Mojang's own copies of the files the jar only holds placeholders for go in after it, over it.
  let next = 0;
  const worker = async () => {
    while (next < fromIndex.length) {
      const [path, entry] = fromIndex[next++];
      // Kept by harnessAssetsEnsure when Play prepared the game; fetched here only if it is not.
      const kept = await harnessTx("readonly", (store) => store.get(`asset:${entry.hash}`)).catch(() => undefined);
      put(path, kept ?? (await harnessAssetFetch(base, entry)));
    }
  };
  await Promise.all(Array.from({ length: 4 }, worker));
  onProgress?.(done, total);
  return { files: done, bytes: size };
}

// ---- Mojang's touch-control textures ----------------------------------------------------------------
//
// The touch overlay dresses its buttons in Bedrock Edition's own control textures, which Mojang publishes in its
// official sample repository (github.com/Mojang/bedrock-samples). They are fetched from there, at one pinned
// revision, by the player's browser, checked against the Git object id each file has at that revision, and kept
// in this browser like the game's files. None ships with the page; one that cannot be had is drawn as a plain
// glyph instead (touch.js).
export const HARNESS_TOUCH_REVISION = "46ba6ea985fb5a92d79a9419198f10dda14c199d";
const HARNESS_TOUCH_BASE = `https://raw.githubusercontent.com/Mojang/bedrock-samples/${HARNESS_TOUCH_REVISION}/resource_pack/textures/`;
// [the name touch.js asks for, the file under resource_pack/textures/, its Git object id at the revision]
const HARNESS_TOUCH_FILES = [
  ["jump", "ui/jump.png", "c680defa5618a55cc9319008b6839bc310f4c048"],
  ["jump_pressed", "ui/jump_pressed.png", "80491cfcefca3d10a4c55716131f4819c920b960"],
  ["sneak", "ui/sneak.png", "10a83b2ab415da2f12dd156452563069e0d21f79"],
  ["sneak_pressed", "ui/sneak_pressed.png", "7ccf29444d99a144382f038e3463f744633f732b"],
  ["sprint", "ui/sprint.png", "feac835b4cfefcae57cc7f40810bdda039a5b14c"],
  ["sprint_pressed", "ui/sprint_pressed.png", "811d438b7e8c433bfff9bf3c9e20b21450d8dd21"],
  ["attack", "ui/attack.png", "851e5e076366e6f328fc452d94269fcd39b14b76"],
  ["attack_pressed", "ui/attack_pressed.png", "6e0b72f47dc819ee3e34735d4f9f10519a0acd5d"],
  ["interact", "ui/interact.png", "75d677e3346003c489d9aeb45e5b612cef157e95"],
  ["interact_pressed", "ui/interact_pressed.png", "c1253f5994d9b834c5c9c2cd8bb4d2242d4e4ffc"],
  ["joystick_frame", "ui/joystick_frame.png", "79a291966875ffe9dbe726cef6cdb460b4cb6475"],
  ["joystick_knob", "ui/joystick_knob.png", "d6a6e22c6317bf2a6212309a9bb3d5d2bfcb4dd1"],
  ["pause_icon", "ui/pause_icon.png", "440c5d29902b31496b5f3862cad78eb487f4c59d"],
  ["more-dots", "ui/more-dots.png", "db8fe214873e731c978f10772e30d2fc89afec5a"],
  ["gear", "ui/gear.png", "51702eb09569a005895eba2f2e6a06f7c83fcaf3"],
  ["button_borderless_light", "ui/button_borderless_light.png", "e407be537858e72f7e0969a91ad698f93f30a94c"],
  ["button_borderless_dark", "ui/button_borderless_dark.png", "f1399fc98c1d5bc6ce009f8131c96e681db282b7"],
  ["button_borderless_darkpressed", "ui/button_borderless_darkpressed.png", "8c951c5d90067b6a045cdd417eb420bccf12a482"],
  ["comment", "ui/comment.png", "2c80c24c1b8f34a4868a55efc00e5b3aa7ee71d8"],
  ["inventory_icon", "ui/inventory_icon.png", "3211a9d6306384c97255bae8f827d91f85118473"],
  ["arrow_left_white", "ui/arrow_left_white.png", "40722329e145f7ec85f6f7f2d3898194573eace5"],
  ["perspective", "ui/perspective.png", "1e43f75d4cb2d3bc60e6c905bf59f25ed5fd0e38"],
  ["controls_up", "gui/controls/up.png", "c9af5691a4dfb7c619b64357b3e532480ddc5d54"],
  ["controls_up_pressed", "gui/controls/up_pressed.png", "ffccffb0b0b6600c29b9c09b9d19f6345d12e41c"],
  ["controls_down", "gui/controls/down.png", "c505ec42adf8af62bbd5365013fd247c43e26a48"],
  ["controls_down_pressed", "gui/controls/down_pressed.png", "8e0de1b0bb6da51cb8bb810c7f4809993fd0a6e1"],
  ["controls_left", "gui/controls/left.png", "95f60e6921581522c8af579aad392e29a451d6cd"],
  ["controls_left_pressed", "gui/controls/left_pressed.png", "43fbd103b15fec82929d20831f76635ab701fcc0"],
  ["controls_right", "gui/controls/right.png", "7e483e8f73d9dcf00eea3055c28bd130d8ea1c9b"],
  ["controls_right_pressed", "gui/controls/right_pressed.png", "db24e6ddd4415080bc53ddbfbb69547df47990f2"],
  ["controls_up_left", "gui/controls/up_left.png", "db73c3b3d25b1708899bcd8a4f0446ac8cf61243"],
  ["controls_up_left_pressed", "gui/controls/up_left_pressed.png", "33754ea218888ee04dd0bf3e6defd04050dc1e82"],
  ["controls_up_right", "gui/controls/up_right.png", "051f8285d4a560c5b5125df3c2246a9e0a34de25"],
  ["controls_up_right_pressed", "gui/controls/up_right_pressed.png", "1e9a226697bb0519aaba85b7ccf1236ad4c59c70"],
  ["controls_jump_dpad", "gui/controls/jump_dpad.png", "e47714fa62d35de4c97a5ac64d1363c9a888eb51"],
  ["controls_jump_dpad_pressed", "gui/controls/jump_dpad_pressed.png", "01491ffa2f5b44eda1d05a49ff32183514e7e89a"],
  ["controls_sneak_dpad", "gui/controls/sneak_dpad.png", "1b2457438707bfa8a8e1a41aec10372eead0fc65"],
  ["controls_sneak_dpad_pressed", "gui/controls/sneak_dpad_pressed.png", "43a47534be17b99090a1fa3070b2d346240db1e5"],
  ["gui_atlas", "gui/gui.png", "5d04a69162490540ed07849f926ff434f06294c5"],
];

// The Git object id of a file's bytes: SHA-1 of "blob <length>\0" and the bytes.
export async function harnessGitBlob(bytes) {
  const head = new TextEncoder().encode(`blob ${bytes.length}\0`);
  const all = new Uint8Array(head.length + bytes.length);
  all.set(head);
  all.set(bytes, head.length);
  return harnessSha1(all);
}

function harnessDataUrl(bytes) {
  let text = "";
  for (let i = 0; i < bytes.length; i += 0x8000) text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return `data:image/png;base64,${btoa(text)}`;
}

let harnessTouchLoading = null;
// The touch textures as { name: data URL }, fetched from Mojang's repository the first time and kept after.
// A file that cannot be fetched or does not match is left out. Never rejects.
export function harnessTouchTextures() {
  // Not remembered: the next call, after a sign-in, fetches them.
  if (!harnessAllowed()) return Promise.resolve({});
  harnessTouchLoading ??= (async () => {
    const out = {};
    let next = 0;
    const worker = async () => {
      while (next < HARNESS_TOUCH_FILES.length) {
        const [name, file, blob] = HARNESS_TOUCH_FILES[next++];
        const key = `touch:${blob}`;
        try {
          let bytes = await harnessTx("readonly", (store) => store.get(key)).catch(() => undefined);
          if (!bytes) {
            const response = await fetch(`${HARNESS_TOUCH_BASE}${file}`);
            if (!response.ok) throw new Error(String(response.status));
            bytes = new Uint8Array(await response.arrayBuffer());
            if ((await harnessGitBlob(bytes)) !== blob) throw new Error("does not match Mojang's repository");
            await harnessTx("readwrite", (store) => store.put(bytes, key)).catch(() => {});
          }
          out[name] = harnessDataUrl(bytes);
        } catch (error) {
          console.info(`Horizon: touch texture ${file} not available (${error?.message ?? error}); a plain glyph is drawn`);
        }
      }
    };
    await Promise.all(Array.from({ length: 6 }, worker));
    // A run that got none (offline) is not remembered, so the next Play tries again.
    if (!Object.keys(out).length) harnessTouchLoading = null;
    return out;
  })();
  return harnessTouchLoading;
}

function harnessStep(text) {
  harnessState.text = text;
  harnessEmit();
}

// Gets the client jar and the asset index of `version` from Mojang and keeps them. Rejects with the reason;
// the same reason is left in harnessState.error for the page.
export async function harnessRun(version) {
  if (harnessState.running) return;
  harnessAbort = new AbortController();
  const { signal } = harnessAbort;
  Object.assign(harnessState, { running: true, text: "", done: 0, total: 0, error: null });
  harnessEmit();
  try {
    harnessStep("Asking Mojang which files this version needs…");
    const entry = harnessFindVersion(await harnessJson(HARNESS_MANIFEST, signal), version);
    if (!entry) throw new Error(`Mojang's list has no version ${version}`);
    const info = await harnessJson(entry.url, signal);
    const client = info?.downloads?.client;
    const index = info?.assetIndex;
    if (!client || !index) throw new Error("Mojang's description of this version has no client download");
    harnessState.total = client.size + index.size;
    const jar = await harnessDownload(client.url, { label: "client jar", size: client.size, sha1: client.sha1 }, signal, "Downloading the game from Mojang…");
    const assets = await harnessDownload(index.url, { label: "asset index", size: index.size, sha1: index.sha1 }, signal, "Downloading the asset list from Mojang…");
    harnessStep("Keeping the files in this browser…");
    const meta = {
      version,
      at: Date.now(),
      client: { size: client.size, sha1: client.sha1 },
      assetIndex: { size: index.size, sha1: index.sha1 },
    };
    await harnessTx("readwrite", (store) => {
      store.put(jar, "file:client.jar");
      store.put(assets, "file:assets.json");
      return store.put(meta, "meta");
    });
    harnessState.kept = meta;
    harnessStep("");
  } catch (error) {
    harnessState.error = signal.aborted ? "Cancelled." : harnessWhy(error);
    harnessStep("");
    throw error;
  } finally {
    harnessState.running = false;
    harnessAbort = null;
    harnessEmit();
  }
}

// Makes sure every other file the game takes from Mojang's asset list (the title panorama, fonts, built-in packs,
// pack.mcmeta; sounds and languages have their own downloads) is kept in this browser. Safe to call again: what is
// kept is skipped. `onProgress(done, total, bytes)` is called as files come in. Resolves { failed, why }: how many
// files are still missing (0 when all are here) and the last reason.
export async function harnessAssetsEnsure({ base, onProgress, signal } = {}) {
  const assets = await harnessAssets();
  if (!assets) throw new Error("the asset list from Mojang is not here yet");
  const wanted = new Map();
  for (const [key, entry] of assets) {
    const path = harnessIndexPath(key);
    if (path && harnessPathOk(path)) wanted.set(entry.hash, entry);
  }
  const have = new Set(await harnessTx("readonly", (store) => store.getAllKeys()));
  const queue = [...wanted.values()].filter((entry) => !have.has(`asset:${entry.hash}`));
  const total = queue.length;
  let done = 0;
  let bytes = 0;
  onProgress?.(done, total, bytes);
  const outcome = await harnessPool(
    queue,
    HARNESS_ASSET_PARALLEL,
    async (entry) => {
      const data = await harnessAssetFetch(base, entry, signal);
      await harnessTx("readwrite", (store) => store.put(data, `asset:${entry.hash}`));
      bytes += data.length;
    },
    {
      signal,
      onDone: () => {
        done += 1;
        if (done % 5 === 0 || done === total) onProgress?.(done, total, bytes);
      },
    },
  );
  onProgress?.(done, total, bytes);
  return outcome;
}
