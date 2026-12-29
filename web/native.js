// Native mods (.hnmod, or a .hmod that holds native code) in the page.
//
// A native mod is Rust source that horizon-mixins patches into the game before it is compiled, and a
// page cannot compile Rust. So a game with the mods in it is built elsewhere (tools/web_native_build.py,
// run by .github/workflows/web-native-mods.yml) and the page loads that game instead of the plain one.
// This file finds it: the build for the mods that are turned on is named by a key, the first 16 hex
// digits of the SHA-256 of the mods' file hashes, sorted and joined with newlines (the build tool computes
// the same), and listed in `builds.json` beside the builds.
//
//   const found = await nativeLookup(mods, settings.nativeBuilds);
//   found.build   // { key, pkg: "https://…/mod-builds/<key>/pkg/", mods: […] } or null
//   found.key     // the key of the mods, for a build that is missing
import { buildsInfo } from "./builds.js";
const MARKER = new TextEncoder().encode("horizon-native.json");

function hex(buffer) {
  return [...new Uint8Array(buffer)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

async function sha256(bytes) {
  return hex(await crypto.subtle.digest("SHA-256", bytes));
}

// The SHA-256 of a mod file, as build.json lists it.
export function nativeHash(bytes) {
  return sha256(bytes);
}

// Whether a stored pack is a native mod: an .hnmod, or a .hmod whose zip has horizon-native.json
// (file names sit unpacked in a zip's directory, so a byte search finds it).
export function nativeIs(pack) {
  if (pack.file.endsWith(".hnmod")) return true;
  if (!pack.file.endsWith(".hmod")) return false;
  const bytes = pack.bytes;
  outer: for (let i = 0; i + MARKER.length <= bytes.length; i++) {
    for (let j = 0; j < MARKER.length; j++) if (bytes[i + j] !== MARKER[j]) continue outer;
    return true;
  }
  return false;
}

// The build key of these mods ({bytes} each).
export async function nativeKey(mods) {
  const hashes = await Promise.all(mods.map((m) => sha256(m.bytes)));
  return (await sha256(new TextEncoder().encode(hashes.sort().join("\n")))).slice(0, 16);
}

// The addresses builds are looked for at, in order: absolute, with a trailing slash. The setting holds one or
// several (separated by spaces, commas or new lines); the first that has the build wins, the others are backups.
export function nativeBases(setting) {
  const parts = String(setting ?? "").split(/[\s,]+/).filter(Boolean);
  const bases = [];
  for (const part of parts.length ? parts : ["mod-builds/"]) {
    const href = new URL(part.endsWith("/") ? part : `${part}/`, location.href).href;
    if (!bases.includes(href)) bases.push(href);
  }
  return bases;
}

// The first address (kept for what shows one).
export function nativeBase(setting) {
  return nativeBases(setting)[0];
}

// The build for `mods`: one kept in this browser (builds.js), else one listed at the setting's addresses, tried in
// order. Never throws: `error` says why there is none to use.
export async function nativeLookup(mods, setting, fetcher = fetch) {
  const key = await nativeKey(mods);
  const kept = await buildsInfo(key);
  if (kept) return { key, build: { ...kept, local: true }, error: null };
  const reasons = [];
  for (const base of nativeBases(setting)) {
    try {
      const response = await fetcher(`${base}builds.json`, { cache: "no-cache" });
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      const index = await response.json();
      const build = (index.builds ?? []).find((b) => b.key === key);
      if (build) return { key, build: { ...build, pkg: new URL(build.pkg, base).href }, error: null };
      const sizes = (index.builds ?? []).map((b) => b.mods?.length).filter(Boolean);
      const known = sizes.length ? `; it has ${sizes.length === 1 ? "a game" : "games"} built for ${sizes.join(" and ")} mods` : "";
      reasons.push(`no build for these mods (key ${key}) at ${base}${known}`);
    } catch (error) {
      reasons.push(`no list of mod builds at ${base}builds.json (${error?.message ?? error})`);
    }
  }
  return { key, build: null, error: reasons.join("; ") };
}

// The game with the most mods built in, from the first address that lists one: what Play loads when the player has
// turned no mod on (Settings > Built-in mods). Null when no address lists a build; the plain game runs then.
export async function nativeBuiltin(setting, fetcher = fetch) {
  for (const base of nativeBases(setting)) {
    try {
      const response = await fetcher(`${base}builds.json`, { cache: "no-cache" });
      if (!response.ok) continue;
      const index = await response.json();
      const best = (index.builds ?? []).filter((b) => b.pkg && Array.isArray(b.mods)).sort((a, b) => b.mods.length - a.mods.length)[0];
      if (best) return { ...best, pkg: new URL(best.pkg, base).href };
    } catch {}
  }
  return null;
}

// What to tell a player whose mods have no build.
export function nativeMissingText(found) {
  return (
    `${found.error}. Native mods are built into the game before it runs, so each set of mods needs its own build. ` +
    "Turn on exactly the mods of a published build (Packs → Mods → Browse mods → Add all gives the full set), or start " +
    "“web native mods” (GitHub Actions) with these mod files and put the result where this page is (docs/web-native-mods.md)."
  );
}
