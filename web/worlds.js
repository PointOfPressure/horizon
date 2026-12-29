// Singleplayer worlds between visits. The game keeps a world in its in-memory
// filesystem under /horizon/saves/ while it plays; this keeps every such file
// in IndexedDB, loads them back before a world opens, and writes the game's
// changes as they happen. localStorage is too small and too slow for region
// files, so worlds use IndexedDB (as the packs do), keyed by path.
const DB = "voltan-worlds";
const STORE = "files";

function worldsOpen() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(STORE, { keyPath: "path" });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function worldsTransact(mode, work) {
  const db = await worldsOpen();
  try {
    return await new Promise((resolve, reject) => {
      const transaction = db.transaction(STORE, mode);
      const result = work(transaction.objectStore(STORE));
      transaction.oncomplete = () => resolve(result?.result);
      transaction.onerror = () => reject(transaction.error);
      transaction.onabort = () => reject(transaction.error);
    });
  } finally {
    db.close();
  }
}

// Every kept world file: [{ path, bytes }]. A read failure is treated as none,
// so a broken store never stops the game from starting.
export async function worldsAll() {
  try {
    return (await worldsTransact("readonly", (store) => store.getAll())) ?? [];
  } catch (error) {
    console.warn("Horizon: could not read the saved worlds", error);
    return [];
  }
}

// Apply the game's world changes to the store: writes (bytes is a Uint8Array)
// and deletions (bytes is null). One transaction per batch keeps the writes
// in order and cheap.
async function worldsApply(changes) {
  if (!changes.length) return;
  await worldsTransact("readwrite", (store) => {
    for (const [path, bytes] of changes) {
      if (bytes === null) store.delete(path);
      // A fresh copy of the bytes: the Uint8Array views wasm memory, which the
      // transaction must not read from later.
      else store.put({ path, bytes: bytes.slice() });
    }
  });
}

// Loads the kept world files into a game instance before it opens a world, and
// keeps flushing its changes to IndexedDB until the game ends.
//
// `wasm` is the game instance; `getClient()` gives the running client (for its
// frame count) or null before it starts. Returns a stop function.
export async function worldsAttach(wasm) {
  for (const { path, bytes } of await worldsAll()) {
    try {
      wasm.add_saved_file(path.startsWith("/") ? path : `/${path}`, bytes);
    } catch (error) {
      console.warn(`Horizon: could not load the saved file ${path}`, error);
    }
  }

  let flushing = false;
  // Take the game's changes and write them. Never overlaps itself: a slow
  // write just means the next tick's batch is larger.
  const flush = async () => {
    if (flushing) return;
    const changes = wasm.take_saved_changes();
    if (!changes.length) return;
    flushing = true;
    try {
      await worldsApply(changes);
    } catch (error) {
      console.warn("Horizon: could not save the world to this browser", error);
    } finally {
      flushing = false;
    }
  };

  // Every two seconds while playing, and at once when the tab is hidden (a
  // closing tab gets one last chance to flush).
  const timer = setInterval(flush, 2000);
  const onHide = () => {
    if (document.visibilityState === "hidden") flush();
  };
  document.addEventListener("visibilitychange", onHide);

  return () => {
    clearInterval(timer);
    document.removeEventListener("visibilitychange", onHide);
    // A final flush of whatever the game wrote since the last tick.
    return flush();
  };
}
