// The game's languages: the ten most played come in the resource package, the rest are
// fetched by the launcher when they are wanted and kept in this browser.
//
// A language picked in Settings that is not in the package is fetched at once (about
// 0.6 MB). "All languages" fetches every one, so the game's own language list works
// without the launcher too. The files are Mojang's own, found by their SHA-1 in the asset index the
// launcher downloaded from Mojang and checked against it (harness.js, the same way as the sounds;
// `settings.soundBase` changes the pass-through's address). They are kept in IndexedDB and are
// handed to the game on every Play, and live while it runs.
import { HARNESS_ASSET_PARALLEL, HARNESS_ASSET_BASE, harnessAllowed, harnessAssetFetch, harnessAssets, harnessPool, harnessWhy } from "./harness.js";

// In the game's own files. Mojang's client jar carries en_us alone (harness.js takes it in); every other
// language is fetched from Mojang's asset list.
export const LANG_BUNDLED = ["en_us"];
const LANG_DB = "voltan-langs";
const LANG_PARALLEL = HARNESS_ASSET_PARALLEL;
// Where the game reads a language: the mounted package's folder (game_app.rs RESOURCE_ROOT).
const LANG_GAME_ROOT = "/horizon/resources/assets/minecraft/lang/";

function langOpen() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(LANG_DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore("files", { keyPath: "code" });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function langTx(db, mode, work) {
  return new Promise((resolve, reject) => {
    const tx = db.transaction("files", mode);
    const result = work(tx.objectStore("files"));
    tx.oncomplete = () => resolve(result?.result);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error);
  });
}

// A language code as the game names its files: lower case letters, digits and underscores.
export function langValid(code) {
  return typeof code === "string" && /^[a-z0-9_]{2,16}$/.test(code);
}

// The codes a setting asks to have fetched: every one with "all", else the chosen one when
// the package does not carry it. `available` is the mirror's list (used only for "all").
export function langWanted(settings, available) {
  const wanted = new Set();
  if (settings.langAll) for (const code of available) if (langValid(code)) wanted.add(code);
  if (langValid(settings.lang)) wanted.add(settings.lang);
  for (const code of LANG_BUNDLED) wanted.delete(code);
  return [...wanted].sort();
}

// The language codes Mojang's asset index lists (minecraft/lang/<code>.json).
export function langCodes(assets) {
  const codes = [];
  for (const path of assets.keys()) {
    const match = /^minecraft\/lang\/([a-z0-9_]+)\.json$/.exec(path);
    if (match && langValid(match[1])) codes.push(match[1]);
  }
  return codes;
}

// ---- Download state, shown by the launcher ---------------------------------------------
export const langState = { running: false, done: 0, total: 0, failed: 0, why: "", error: "" };
const langListeners = new Set();
export function langOnChange(listener) {
  langListeners.add(listener);
  return () => langListeners.delete(listener);
}
function langNotify() {
  for (const listener of langListeners) listener(langState);
}

let langSink = null;
// While a game runs, languages that arrive are given to it too: `sink(path, bytes)`.
export function langsSetSink(sink) {
  langSink = sink;
}
let langAgain = false;
let langLatest = null;

// Fetches what the settings ask for and is not kept yet. Safe to call at any time.
export async function langsEnsure(settings, { signal } = {}) {
  langLatest = settings;
  if (langState.running) {
    langAgain = true;
    return;
  }
  const base = settings.soundBase || HARNESS_ASSET_BASE;
  // Needs the asset list from Mojang: until the game's files are downloaded there is nothing to fetch. And
  // nothing is fetched for an account that was not found to own the game (harness.js).
  const assets = await harnessAssets().catch(() => null);
  if (!assets || !harnessAllowed()) return;
  Object.assign(langState, { running: true, done: 0, total: 0, failed: 0, why: "", error: "" });
  let db;
  try {
    db = await langOpen();
    const available = settings.langAll ? langCodes(assets) : [];
    const have = new Set(await langTx(db, "readonly", (s) => s.getAllKeys()));
    const queue = langWanted(settings, available).filter((code) => !have.has(code));
    langState.total = queue.length;
    if (queue.length) langNotify();
    const outcome = await harnessPool(
      queue,
      LANG_PARALLEL,
      async (code) => {
        const entry = assets.get(`minecraft/lang/${code}.json`);
        if (!entry) throw new Error("not in Mojang's asset list");
        const bytes = await harnessAssetFetch(base, entry, signal);
        // Only a JSON object is kept: a page of HTML or an error must not reach the game.
        const parsed = JSON.parse(new TextDecoder().decode(bytes));
        if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("not a language file");
        await langTx(db, "readwrite", (s) => s.put({ code, bytes }));
        try {
          langSink?.(`${LANG_GAME_ROOT}${code}.json`, bytes);
        } catch {}
      },
      {
        signal,
        onDone: (failed) => {
          langState.failed = failed;
          langState.done += 1;
          if (langState.done % 10 === 0 || langState.done === langState.total) langNotify();
        },
      },
    );
    Object.assign(langState, outcome);
  } catch (error) {
    if (!signal?.aborted) langState.error = harnessWhy(error);
  } finally {
    db?.close();
    langState.running = false;
    langNotify();
  }
  if (langAgain && !signal?.aborted) {
    langAgain = false;
    await langsEnsure(langLatest);
  }
}

// What is kept: { count, codes }.
export async function langsKept() {
  let db;
  try {
    db = await langOpen();
    const codes = (await langTx(db, "readonly", (s) => s.getAllKeys())) ?? [];
    return { count: codes.length, codes };
  } catch {
    return { count: 0, codes: [] };
  } finally {
    db?.close();
  }
}

export async function langsClear() {
  const db = await langOpen();
  try {
    await langTx(db, "readwrite", (s) => s.clear());
  } finally {
    db.close();
  }
}

// Before the game starts: every kept language goes in the game's folders. Returns how many.
export async function langsMount(wasm) {
  let db;
  try {
    db = await langOpen();
    const all = (await langTx(db, "readonly", (s) => s.getAll())) ?? [];
    for (const { code, bytes } of all) {
      if (langValid(code)) wasm.add_uploaded_file(`${LANG_GAME_ROOT}${code}.json`, bytes);
    }
    return all.length;
  } catch (error) {
    console.warn("Horizon: could not add the kept languages", error);
    return 0;
  } finally {
    db?.close();
  }
}
