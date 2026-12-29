// The player's packs: mods (.hmod), resource packs, data packs and shader packs.
// The Packs page adds, orders, enables and removes them; they are kept in IndexedDB
// between visits and put in the game's folders before each Play. The game's own
// "Open Pack Folder" button uses the same store.
const PACK_DB = "voltan-packs";
const PACK_STORE = "packs";
const OLD_DB = "voltan-uploads"; // the first version's store, folded in once
const OLD_STORE = "files";
const PACK_MIGRATED_KEY = "horizon.launcher.packs-migrated";
// The Mods tab. Off, no mod (content or code) reaches the game, and mods already
// stored stay in IndexedDB untouched, so turning it off and on loses nothing.
export const MODS_ENABLED = true;
// The Data packs tab. Off, data packs already stored stay in IndexedDB untouched but are
// not listed or sent to the game.
export const DATAPACKS_ENABLED = false;
// Where each kind goes in the game's folders, and what the page accepts.
const ALL_PACK_KINDS = {
  // .hmod: content and WebAssembly code mods, run by the game. .hnmod: native mods
  // (Rust source patched into the game); kept and listed, but not yet run in the
  // page (docs/web-native-mods.md).
  mod: { dir: "horizon-mods", label: "Mods", accept: ".hmod,.hnmod", exts: [".hmod", ".hnmod"] },
  resource: { dir: "resourcepacks", label: "Resource packs", accept: ".zip", exts: [".zip"] },
  data: { dir: "datapacks", label: "Data packs", accept: ".zip", exts: [".zip"] },
  shader: { dir: "shaderpacks", label: "Shader packs", accept: ".hshader,.zip", exts: [".hshader", ".zip"] },
};
export const PACK_KINDS = Object.fromEntries(
  Object.entries(ALL_PACK_KINDS).filter(([kind]) => (MODS_ENABLED || kind !== "mod") && (DATAPACKS_ENABLED || kind !== "data")),
);
function packOpen(name, store, keyPath) {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(name, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(store, { keyPath });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}
async function packTransact(mode, work) {
  const db = await packOpen(PACK_DB, PACK_STORE, "id");
  try {
    return await new Promise((resolve, reject) => {
      const transaction = db.transaction(PACK_STORE, mode);
      const result = work(transaction.objectStore(PACK_STORE));
      transaction.oncomplete = () => resolve(result?.result);
      transaction.onerror = () => reject(transaction.error);
      transaction.onabort = () => reject(transaction.error);
    });
  } finally {
    db.close();
  }
}
// The kind of a file in a game folder (`resourcepacks`, ...), or null.
export function packKindOfFolder(folder) {
  const last = String(folder).replace(/\/+$/, "").split("/").pop();
  return Object.keys(PACK_KINDS).find((k) => PACK_KINDS[k].dir === last) ?? null;
}
// Where the game finds a pack.
export function packPath(pack) {
  return `${PACK_KINDS[pack.kind].dir}/${pack.file}`;
}
// What the game's options call a resource pack.
export function packGameId(pack) {
  return `file/${pack.file}`;
}
// Every pack, by kind then order (bottom first).
export async function packsAll() {
  let all = [];
  try {
    all = (await packTransact("readonly", (store) => store.getAll())) ?? [];
  } catch (error) {
    console.warn("Horizon: could not read the kept packs", error);
  }
  // Kinds switched off (mods and data packs, see MODS_ENABLED) stay stored but are not listed,
  // mounted or sent to the game.
  return all
    .filter((p) => p.kind in PACK_KINDS)
    .sort((a, b) => a.kind.localeCompare(b.kind) || a.order - b.order);
}
export async function packsList(kind) {
  return (await packsAll()).filter((p) => p.kind === kind);
}
function packCleanName(name) {
  return name.replace(/[\\/]/g, "_");
}
// Keeps `file` as a pack of `kind`. A name already used gets a number. Returns the record.
export async function packsAdd(kind, file) {
  const name = packCleanName(file.name);
  const ext = PACK_KINDS[kind].exts.find((e) => name.toLowerCase().endsWith(e));
  if (!ext) throw new Error(`${name}: ${PACK_KINDS[kind].label} are ${PACK_KINDS[kind].exts.join(" or ")} files`);
  const existing = await packsList(kind);
  const stem = name.slice(0, name.length - ext.length);
  let kept = name;
  for (let n = 2; existing.some((p) => p.file === kept); n++) kept = `${stem} (${n})${ext}`;
  const bytes = new Uint8Array(await file.arrayBuffer());
  const record = {
    id: crypto.randomUUID(),
    kind,
    name: kept.slice(0, kept.length - ext.length),
    file: kept,
    bytes,
    size: bytes.length,
    enabled: kind !== "data" && kind !== "shader",
    order: existing.reduce((top, p) => Math.max(top, p.order + 1), 0),
    added: Date.now(),
    meta: null,
  };
  await packTransact("readwrite", (store) => store.put(record));
  return record;
}
export async function packsUpdate(pack) {
  await packTransact("readwrite", (store) => store.put(pack));
}
export async function packsRemove(id) {
  await packTransact("readwrite", (store) => store.delete(id));
}
// Moves a pack up (+1) or down (-1) among the packs of its kind.
export async function packsMove(id, delta) {
  const all = await packsAll();
  const pack = all.find((p) => p.id === id);
  if (!pack) return;
  const same = all.filter((p) => p.kind === pack.kind);
  const from = same.indexOf(pack);
  const to = from + delta;
  if (to < 0 || to >= same.length) return;
  same.splice(to, 0, same.splice(from, 1)[0]);
  await Promise.all(same.map((p, order) => packsUpdate({ ...p, order })));
}
// The first version kept files by path; fold them in as packs once.
export async function packsMigrate() {
  if (localStorage.getItem(PACK_MIGRATED_KEY)) return;
  try {
    const db = await packOpen(OLD_DB, OLD_STORE, "path");
    const old = await new Promise((resolve, reject) => {
      const request = db.transaction(OLD_STORE, "readonly").objectStore(OLD_STORE).getAll();
      request.onsuccess = () => resolve(request.result ?? []);
      request.onerror = () => reject(request.error);
    });
    db.close();
    for (const { path, bytes } of old) {
      const kind = packKindOfFolder(path.split("/").slice(0, -1).join("/"));
      if (!kind) continue;
      const file = new File([bytes], path.split("/").pop());
      await packsAdd(kind, file).catch((error) => console.warn("Horizon: not migrated", path, error));
    }
    localStorage.setItem(PACK_MIGRATED_KEY, "1");
  } catch (error) {
    console.warn("Horizon: could not fold in the earlier packs", error);
  }
}
let packSink = null;
// The running game takes files the in-game picker adds: `add(path, bytes)`, or null.
export function packsSetSink(add) {
  packSink = add;
}
// The game's "Open Pack Folder" button (`horizonPickFiles(folder)`): the same store
// as the Packs page, so the pack is kept and listed there too.
export function installUploads() {
  window.horizonPickFiles = (folder) => {
    const kind = packKindOfFolder(folder);
    if (!kind) return;
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = true;
    input.accept = PACK_KINDS[kind].accept;
    input.addEventListener("change", async () => {
      for (const file of input.files) {
        try {
          const pack = await packsAdd(kind, file);
          packSink?.(packPath(pack), pack.bytes);
        } catch (error) {
          console.warn(`Horizon: could not keep ${file.name}`, error);
        }
      }
    });
    input.click();
  };
}
