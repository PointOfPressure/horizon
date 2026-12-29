// Games built with native mods (native.js), kept in the browser (IndexedDB) so a build made once plays
// without any hosting: the web native mods workflow's zip is imported here (by the launcher's cloud
// build, or the player picking the file) and Play loads the game from it.
import { zipRead } from "./zip.js";
const BUILDS_DB = "voltan-builds";
const BUILDS_STORE = "builds";

function buildsOpen() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(BUILDS_DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(BUILDS_STORE, { keyPath: "key" });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function buildsTransact(mode, work) {
  const db = await buildsOpen();
  try {
    return await new Promise((resolve, reject) => {
      const tx = db.transaction(BUILDS_STORE, mode);
      const result = work(tx.objectStore(BUILDS_STORE));
      tx.oncomplete = () => resolve(result?.result);
      tx.onerror = () => reject(tx.error);
      tx.onabort = () => reject(tx.error);
    });
  } finally {
    db.close();
  }
}

// What build.json says of the build for `key`, or undefined (also when storage is unavailable).
export async function buildsInfo(key) {
  try {
    const record = await buildsTransact("readonly", (store) => store.get(key));
    return record?.info;
  } catch {
    return undefined;
  }
}

// The game of the build for `key`, as makeInstance takes it: { key, source (the glue's text), wasm (bytes) }.
export async function buildsLoad(key) {
  const record = await buildsTransact("readonly", (store) => store.get(key));
  if (!record) throw new Error(`no stored build ${key}`);
  return { key, source: record.source, wasm: record.wasm };
}

// Every stored build's build.json.
export async function buildsList() {
  try {
    const all = (await buildsTransact("readonly", (store) => store.getAll())) ?? [];
    return all.map((r) => r.info);
  } catch {
    return [];
  }
}

export async function buildsRemove(key) {
  await buildsTransact("readwrite", (store) => store.delete(key));
}

// Keeps the builds in a web native mods zip (builds.json beside <key>/build.json and <key>/pkg/).
// Returns the keys kept.
export async function buildsImport(zipBytes) {
  const files = await zipRead(zipBytes);
  const index = files.get("builds.json");
  if (!index) throw new Error("this zip has no builds.json: it is not a web native mods build");
  const decoder = new TextDecoder();
  const builds = JSON.parse(decoder.decode(index)).builds ?? [];
  const kept = [];
  for (const entry of builds) {
    const key = String(entry.key ?? "");
    if (!/^[0-9a-f]{16}$/.test(key)) throw new Error(`bad build key ${key}`);
    const glue = files.get(`${key}/pkg/horizon_client_web.js`);
    const wasm = files.get(`${key}/pkg/horizon_client_web_bg.wasm`);
    if (!glue || !wasm) throw new Error(`build ${key} is missing its game files`);
    const infoFile = files.get(`${key}/build.json`);
    const info = infoFile ? JSON.parse(decoder.decode(infoFile)) : entry;
    await buildsTransact("readwrite", (store) =>
      store.put({ key, info, source: decoder.decode(glue), wasm: wasm.slice().buffer, added: Date.now() }),
    );
    kept.push(key);
  }
  if (!kept.length) throw new Error("this zip holds no builds");
  return kept;
}
