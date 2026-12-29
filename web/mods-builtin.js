// The mods built into this page's game, and which of them are on. The launcher chooses (the game's own
// Options > Mods cannot): all are off until switched on here, alone or as a modpack, a named set kept in
// this browser. Plain data and functions; the launcher draws them and session.js passes the choice to the game.

// The page's own list: { key, mods: [id], names: { id: name } } from build-single.py, or none.
export function builtinRead(doc = document) {
  try {
    const node = doc.getElementById("builtin-mods");
    const data = node ? JSON.parse(node.textContent) : null;
    if (!data || !Array.isArray(data.mods)) return null;
    return { key: data.key ?? null, mods: data.mods.filter((m) => typeof m === "string"), names: data.names ?? {} };
  } catch {
    return null;
  }
}

// "auto_gg" -> "Auto gg" when the page does not name it.
export function builtinTitle(builtin, id) {
  const name = builtin.names?.[id];
  if (name) return name;
  const words = id.replace(/[-_]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}

// The ids that are on, in the page's order, keeping only mods this page's game has.
export function modsOnIds(settings, builtin) {
  const on = new Set(Array.isArray(settings.modsOn) ? settings.modsOn : []);
  return builtin.mods.filter((id) => on.has(id));
}

export function modsToggle(settings, builtin, id) {
  const on = new Set(modsOnIds(settings, builtin));
  if (!builtin.mods.includes(id)) return { modsOn: [...on], modpack: settings.modpack ?? "" };
  if (!on.delete(id)) on.add(id);
  return { modsOn: builtin.mods.filter((m) => on.has(m)), modpack: "" };
}

export function modsAll(builtin, on) {
  return { modsOn: on ? [...builtin.mods] : [], modpack: "" };
}

// Saves the mods that are on as modpack `name` (an empty name is refused).
export function modpackSave(settings, builtin, name) {
  const clean = String(name ?? "").trim().slice(0, 40);
  if (!clean) return null;
  return { modpacks: { ...settings.modpacks, [clean]: modsOnIds(settings, builtin) }, modpack: clean };
}

// Turns on exactly a modpack's mods (ones this game no longer has are dropped).
export function modpackApply(settings, builtin, name) {
  const ids = settings.modpacks?.[name];
  if (!Array.isArray(ids)) return null;
  return { modsOn: builtin.mods.filter((id) => ids.includes(id)), modpack: name };
}

export function modpackDelete(settings, name) {
  const modpacks = { ...settings.modpacks };
  delete modpacks[name];
  return { modpacks, modpack: settings.modpack === name ? "" : settings.modpack };
}
