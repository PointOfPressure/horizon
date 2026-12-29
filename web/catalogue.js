// The mod catalogue: mods to browse and add with one click, and the games built for them (tools/web_catalogue.py).
//
// A catalogue lives at one or more addresses (Settings > Native mod builds, one per line or separated by spaces),
// tried in order: the first that answers is used, the next is the backup. Each holds `catalogue.json` (the mods and
// the builds), `builds.json` (the build tool's list, which native.js reads) and the files they name.
//
//   const catalogue = await catalogueLoad(bases);    // { base, mods, builds } or throws with every reason
//   const key = await catalogueKey(catalogue, ["a", "b"]);   // the build key for those mod ids
//   const file = await catalogueFile(catalogue, mod);        // { file, bytes } checked against its SHA-256

export const CATALOGUE_SCHEMA = 1;

function catalogueHex(buffer) {
  return [...new Uint8Array(buffer)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

// Addresses from the setting: absolute, with a trailing slash, no repeats.
export function catalogueBases(setting, origin = globalThis.location?.href ?? "http://localhost/") {
  const seen = new Set();
  for (const part of String(setting ?? "").split(/[\s,]+/)) {
    if (!part) continue;
    const text = part.endsWith("/") ? part : `${part}/`;
    try {
      seen.add(new URL(text, origin).href);
    } catch {}
  }
  return [...seen];
}

// The first address whose catalogue answers. Throws one error that says what each address did.
export async function catalogueLoad(bases, fetcher = fetch) {
  const reasons = [];
  for (const base of bases) {
    try {
      const response = await fetcher(`${base}catalogue.json`, { cache: "no-cache" });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const data = await response.json();
      if (data.schema !== CATALOGUE_SCHEMA) throw new Error(`a catalogue of schema ${data.schema}, this page reads ${CATALOGUE_SCHEMA}`);
      return { base, mods: data.mods ?? [], builds: data.builds ?? [] };
    } catch (error) {
      reasons.push(`${base}: ${error?.message ?? error}`);
    }
  }
  throw new Error(bases.length ? `no mod catalogue answered (${reasons.join("; ")})` : "no mod catalogue address is set");
}

// The build key of mods named by id: what native.js computes from the mod files, worked out from the hashes the
// catalogue lists, so nothing is downloaded to know it. Null when an id is not in the catalogue.
export async function catalogueKey(catalogue, ids) {
  const hashes = [];
  for (const id of ids) {
    const mod = catalogue.mods.find((m) => m.id === id);
    if (!mod) return null;
    hashes.push(mod.sha256);
  }
  return catalogueHex(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(hashes.sort().join("\n")))).slice(0, 16);
}

// Whether a game is built for exactly these mod ids.
export async function catalogueBuilt(catalogue, ids) {
  const key = await catalogueKey(catalogue, ids);
  return { key, built: key !== null && catalogue.builds.some((b) => b.key === key) };
}

// A mod's file, downloaded from the catalogue and checked against the hash it lists (a mismatch is refused: the
// build key, and so which game runs, depends on those exact bytes).
export async function catalogueFile(catalogue, mod, fetcher = fetch) {
  const response = await fetcher(new URL(mod.file, catalogue.base).href);
  if (!response.ok) throw new Error(`${mod.name ?? mod.id}: HTTP ${response.status}`);
  const bytes = new Uint8Array(await response.arrayBuffer());
  const sha = catalogueHex(await crypto.subtle.digest("SHA-256", bytes));
  if (sha !== mod.sha256) throw new Error(`${mod.name ?? mod.id}: the file does not match the catalogue's hash`);
  return { file: mod.file.split("/").pop(), bytes };
}
