// Code mods (.hmod) for the page: the bytecode cache.
//
// The game compiles a mod's WebAssembly to Pulley bytecode on first load (slow, a
// second or more per mod). The compiled bytes are kept here, in IndexedDB, under
// the key `wasm.mod_cache_key(hmodBytes)` (a hash of the .hmod and the runtime
// version, so a new build never reads an old build's bytecode), and handed back
// to the game next time. The game only trusts them when they deserialize and
// falls back to compiling when they do not.
//
//   const loaded = await prepareMods(wasm, [{ name: "coords-hud", bytes }]);
//   const client = wasm.run_game("horizon", resources, join);   // after set_mod_packages
//   ... once the game has started:
//   await keepCompiledMods(wasm);

const MODS_DB_NAME = "horizon-mods";
const MODS_STORE = "bytecode";

function openDb() {
  return new Promise((ok, fail) => {
    const request = indexedDB.open(MODS_DB_NAME, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(MODS_STORE);
    request.onsuccess = () => ok(request.result);
    request.onerror = () => fail(request.error);
  });
}

async function transact(mode, run) {
  const db = await openDb();
  try {
    return await new Promise((ok, fail) => {
      const tx = db.transaction(MODS_STORE, mode);
      const result = run(tx.objectStore(MODS_STORE));
      tx.oncomplete = () => ok(result.result);
      tx.onerror = () => fail(tx.error);
      tx.onabort = () => fail(tx.error);
    });
  } finally {
    db.close();
  }
}

/** The bytecode kept under `key`, or undefined (also when storage is unavailable). */
export async function getCompiled(key) {
  try {
    const bytes = await transact("readonly", (store) => store.get(key));
    return bytes ? new Uint8Array(bytes) : undefined;
  } catch {
    return undefined;
  }
}

/** Keep `bytes` under `key`. Failures (private mode, quota) only cost a recompile. */
export async function putCompiled(key, bytes) {
  try {
    await transact("readwrite", (store) => store.put(bytes, key));
    return true;
  } catch {
    return false;
  }
}

/** Forget every kept bytecode. */
export async function clearCompiled() {
  try {
    await transact("readwrite", (store) => store.clear());
  } catch {}
}

/**
 * Hand the game its mods before `run_game`: `files` is `[{name, bytes}]`, each
 * with its cached bytecode when this page kept one. Returns how many came from
 * the cache.
 */
export async function prepareMods(wasm, files) {
  let cached = 0;
  const packages = [];
  for (const { name, bytes } of files) {
    const compiled = await getCompiled(wasm.mod_cache_key(bytes));
    if (compiled) cached += 1;
    packages.push({ name, bytes, compiled });
  }
  wasm.set_mod_packages(packages);
  return { cached, total: files.length };
}

/** Keep what the game compiled; call it once the game has loaded its mods. */
export async function keepCompiledMods(wasm) {
  const fresh = wasm.take_compiled_mods();
  for (const { key, bytes } of fresh) await putCompiled(key, bytes);
  return fresh.length;
}
