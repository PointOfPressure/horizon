// The game's sounds: Mojang's originals, fetched by the launcher in tiers and kept in this browser.
// Nothing is bundled with the page, so a sound the launcher has not fetched yet is silent. Whenever the
// launcher or the game is open, the launcher fetches the sounds, most important first, and the game
// uses each one the next time it is loaded (and all of them from the next Play):
//   basic  menu and interface, blocks, items, the player, weather: about 34 MB
//   more   mobs and cave ambience: about 49 MB
//   music  music and discs: about 293 MB, only when asked for
// The files are Mojang's own: the asset index the launcher downloaded from Mojang (harness.js) names
// each sound by its SHA-1, the file is fetched through this site's pass-through (`settings.soundBase`
// changes its address) and checked against that SHA-1. Nothing is added to the repository or the
// package. Files are kept in IndexedDB and handed to the game on every Play.
import { HARNESS_ASSET_BASE, HARNESS_ASSET_PARALLEL, harnessAllowed, harnessAssetFetch, harnessAssets, harnessPool, harnessWhy } from "./harness.js";
const SOUND_DB = "voltan-sounds";
const SOUND_TIER_ORDER = ["basic", "more", "music"];
const SOUND_PARALLEL = HARNESS_ASSET_PARALLEL;
// Where the game finds a sound: the mounted package's folder (game_app.rs RESOURCE_ROOT).
const SOUND_GAME_ROOT = "/horizon/resources/assets/minecraft/sounds/";

function soundOpen() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(SOUND_DB, 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore("files", { keyPath: "path" });
      request.result.createObjectStore("meta", { keyPath: "key" });
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function soundTx(db, store, mode, work) {
  return new Promise((resolve, reject) => {
    const tx = db.transaction(store, mode);
    const result = work(tx.objectStore(store));
    tx.oncomplete = () => resolve(result?.result);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

// Keeps many small files quickly: everything that is waiting goes into one transaction. One each made the
// downloads wait for the storage.
function soundWriter(db) {
  let waiting = [];
  let busy = false;
  const flush = async () => {
    busy = true;
    while (waiting.length) {
      const now = waiting;
      waiting = [];
      try {
        await soundTx(db, "files", "readwrite", (store) => {
          for (const { row } of now) store.put(row);
        });
        for (const { ok } of now) ok();
      } catch (error) {
        for (const { fail } of now) fail(error);
      }
    }
    busy = false;
  };
  return (row) =>
    new Promise((ok, fail) => {
      waiting.push({ row, ok, fail });
      if (!busy) flush();
    });
}

// The tier a sound event belongs to.
export function soundTierOfEvent(event) {
  const top = event.split(".")[0];
  if (top === "music" || top === "music_disc") return "music";
  if (top === "ambient") return "more";
  if (top === "entity" && !event.startsWith("entity.player.") && !event.startsWith("entity.generic.")) return "more";
  return "basic";
}

// { basic: [path...], more: [...], music: [...] } from sounds.json: every file under
// the tier of the most important event that uses it. Paths are relative to `sounds/`
// and end in `.ogg`.
export function soundPlan(soundsJson) {
  const best = new Map();
  for (const [event, value] of Object.entries(soundsJson ?? {})) {
    const tier = SOUND_TIER_ORDER.indexOf(soundTierOfEvent(event));
    for (const entry of value?.sounds ?? []) {
      const object = typeof entry === "object" && entry !== null;
      if (object && entry.type === "event") continue;
      const name = String(object ? entry.name : entry).replace(/^minecraft:/, "");
      if (!/^[a-z0-9_./-]+$/.test(name) || name.includes("..")) continue;
      const path = `${name}.ogg`;
      if (!best.has(path) || tier < best.get(path)) best.set(path, tier);
    }
  }
  const plan = { basic: [], more: [], music: [] };
  for (const [path, tier] of best) plan[SOUND_TIER_ORDER[tier]].push(path);
  return plan;
}

// The tiers a setting asks for: "basic", or "full" (the default; so is anything else, such as the
// "compressed" and "off" of older versions, which no longer exist), and music on or off.
export function soundTiers(settings) {
  const tiers = ["basic"];
  if (settings.sound !== "basic") tiers.push("more");
  if (settings.soundMusic) tiers.push("music");
  return tiers;
}

// ---- Download state, shown by the launcher --------------------------------------------
export const soundState = { running: false, done: 0, total: 0, bytes: 0, failed: 0, why: "", error: "" };
const soundListeners = new Set();
export function soundOnChange(listener) {
  soundListeners.add(listener);
  return () => soundListeners.delete(listener);
}
function soundNotify() {
  for (const listener of soundListeners) listener(soundState);
}

let soundSink = null;
// While a game runs, files that arrive are given to it too: `sink(path, bytes)`.
export function soundsSetSink(sink) {
  soundSink = sink;
}
let soundAgain = false;
let soundLatest = null;

// sounds.json of the downloaded version, from Mojang's index (kept by its SHA-1, so another version
// gets its own copy).
async function soundJson(db, base, assets, signal) {
  const entry = assets.get("minecraft/sounds.json");
  if (!entry) throw new Error("Mojang's asset list has no sounds.json");
  const key = `sounds.json|${entry.hash}`;
  const kept = await soundTx(db, "meta", "readonly", (s) => s.get(key)).catch(() => null);
  if (kept?.json) return kept.json;
  const json = JSON.parse(new TextDecoder().decode(await harnessAssetFetch(base, entry, signal)));
  await soundTx(db, "meta", "readwrite", (s) => s.put({ key, json })).catch(() => {});
  return json;
}

// Downloads what the settings ask for and is not kept yet. Safe to call again at any
// time (a second call during a download runs once more when the first is done). `signal` stops it.
export async function soundsEnsure(settings, { signal } = {}) {
  soundLatest = settings;
  if (soundState.running) {
    soundAgain = true;
    return;
  }
  const tiers = soundTiers(settings);
  if (!tiers.length) {
    soundNotify();
    return;
  }
  // "Data saver" asks pages not to fetch big things on their own.
  if (navigator.connection?.saveData) return;
  const base = settings.soundBase || HARNESS_ASSET_BASE;
  // Needs the asset list from Mojang: until the game's files are downloaded there is nothing to fetch. And
  // nothing is fetched for an account that was not found to own the game (harness.js).
  const assets = await harnessAssets().catch(() => null);
  if (!assets || !harnessAllowed()) return;
  Object.assign(soundState, { running: true, done: 0, total: 0, bytes: 0, failed: 0, why: "", error: "" });
  soundNotify();
  let db;
  try {
    db = await soundOpen();
    const plan = soundPlan(await soundJson(db, base, assets, signal));
    const have = new Set(await soundTx(db, "files", "readonly", (s) => s.getAllKeys()));
    // Most important first: basic, then more, then music.
    const queue = tiers
      .sort((a, b) => SOUND_TIER_ORDER.indexOf(a) - SOUND_TIER_ORDER.indexOf(b))
      .flatMap((tier) => plan[tier])
      .filter((path) => !have.has(path));
    soundState.total = queue.length;
    soundNotify();
    const keep = soundWriter(db);
    const outcome = await harnessPool(
      queue,
      SOUND_PARALLEL,
      async (path) => {
        const entry = assets.get(`minecraft/sounds/${path}`);
        if (!entry) throw new Error("not in Mojang's asset list");
        const bytes = await harnessAssetFetch(base, entry, signal);
        await keep({ path, bytes });
        soundState.bytes += bytes.length;
        try {
          soundSink?.(path, bytes);
        } catch {}
      },
      {
        signal,
        onDone: (failed) => {
          soundState.failed = failed;
          soundState.done += 1;
          if (soundState.done % 8 === 0 || soundState.done === soundState.total) soundNotify();
        },
      },
    );
    Object.assign(soundState, outcome);
  } catch (error) {
    if (!signal?.aborted) soundState.error = harnessWhy(error);
  } finally {
    db?.close();
    soundState.running = false;
    soundNotify();
  }
  if (soundAgain && !signal?.aborted) {
    soundAgain = false;
    await soundsEnsure(soundLatest);
  }
}

// What is kept: { files, bytes }.
export async function soundsKept() {
  let db;
  try {
    db = await soundOpen();
    let files = 0;
    let bytes = 0;
    await new Promise((resolve, reject) => {
      const request = db.transaction("files", "readonly").objectStore("files").openCursor();
      request.onsuccess = () => {
        const cursor = request.result;
        if (!cursor) return resolve();
        files += 1;
        bytes += cursor.value.bytes.length;
        cursor.continue();
      };
      request.onerror = () => reject(request.error);
    });
    return { files, bytes };
  } catch {
    return { files: 0, bytes: 0 };
  } finally {
    db?.close();
  }
}

export async function soundsClear() {
  const db = await soundOpen();
  try {
    await soundTx(db, "files", "readwrite", (s) => s.clear());
  } finally {
    db.close();
  }
}

// Music is some 300 MB: too much to hold in the game's memory. The game gets each track as an empty
// file (so it knows the track exists) and asks for the bytes when it plays one (soundsWanted).
// The game's `horizonWantSound(path)`: true once nothing more will come of `path`. The first call
// for a track fetches its bytes from the browser's store into the game.
export function soundsWanted(wasm, base = HARNESS_ASSET_BASE) {
  const tracks = new Map();
  return (path) => {
    const name = path.replace(/^assets\/minecraft\/sounds\//, "");
    if (tracks.has(name)) return tracks.get(name);
    tracks.set(name, false);
    (async () => {
      let db;
      try {
        db = await soundOpen();
        const kept = await soundTx(db, "files", "readonly", (s) => s.get(name));
        let bytes = kept?.bytes;
        if (!bytes) {
          // Not on this device yet: from Mojang now, and kept for the next time.
          const entry = (await harnessAssets())?.get(`minecraft/sounds/${name}`);
          if (entry) {
            bytes = await harnessAssetFetch(base, entry);
            await soundTx(db, "files", "readwrite", (s) => s.put({ path: name, bytes })).catch(() => {});
          }
        }
        if (bytes) wasm.add_uploaded_file(`${SOUND_GAME_ROOT}${name}`, bytes);
      } catch (error) {
        console.warn(`Horizon: could not load ${name}`, error);
      } finally {
        db?.close();
        tracks.set(name, true);
      }
    })();
    return false;
  };
}

// Before the game starts: the kept files go in the game's folders, the music as placeholders.
// Returns how many were added.
export async function soundsMount(wasm, settings) {
  const tiers = soundTiers(settings);
  if (!tiers.length) return 0;
  let db;
  try {
    db = await soundOpen();
    const assets = await harnessAssets().catch(() => null);
    if (!assets) return 0;
    const plan = soundPlan(await soundJson(db, settings.soundBase || HARNESS_ASSET_BASE, assets).catch(() => ({})));
    const wanted = new Set(tiers.flatMap((tier) => plan[tier]));
    // Music costs no memory until it plays.
    const music = new Set(plan.music);
    let added = 0;
    // A track that is not kept yet is there too, as the same empty file: it is fetched when it plays (soundsWanted).
    for (const path of plan.music) {
      wasm.add_uploaded_file(`${SOUND_GAME_ROOT}${path}`, new Uint8Array());
      added += 1;
    }
    await new Promise((resolve, reject) => {
      const request = db.transaction("files", "readonly").objectStore("files").openCursor();
      request.onsuccess = () => {
        const cursor = request.result;
        if (!cursor) return resolve();
        if (wanted.has(cursor.value.path) && !music.has(cursor.value.path)) {
          wasm.add_uploaded_file(`${SOUND_GAME_ROOT}${cursor.value.path}`, cursor.value.bytes);
          added += 1;
        }
        cursor.continue();
      };
      request.onerror = () => reject(request.error);
    });
    return added;
  } catch (error) {
    console.warn("Horizon: could not add the kept sounds", error);
    return 0;
  } finally {
    db?.close();
  }
}

// The path a sound has in the game, for the live sink.
export function soundGamePath(path) {
  return `${SOUND_GAME_ROOT}${path}`;
}
