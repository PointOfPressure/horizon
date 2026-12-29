// The relays (horizon-web-proxy servers) that carry the game's connections to
// Minecraft servers. The list and the chosen relay are kept in localStorage; the
// launcher's Play and Servers pages show them, and the chosen relay is what
// `set_proxy` is given.
const RELAY_LIST_KEY = "horizon.relays";
const RELAY_CHOSEN_KEY = "horizon.proxy";
const RELAY_DEFAULT = { name: "This computer", url: "ws://127.0.0.1:25580" };
export function relayLoad() {
  try {
    const list = JSON.parse(localStorage.getItem(RELAY_LIST_KEY) ?? "null");
    if (Array.isArray(list) && list.length > 0 && list.every((r) => r && typeof r.url === "string")) {
      return list.map((r) => ({ name: String(r.name || r.url), url: r.url }));
    }
  } catch {}
  return [{ ...RELAY_DEFAULT }];
}
// `ws://host:port` or `wss://host:port`, without a trailing slash; else null.
export function relayNormalise(url) {
  const trimmed = String(url).trim().replace(/\/+$/, "");
  return /^wss?:\/\/[^\s/]+$/i.test(trimmed) ? trimmed : null;
}
// The relay in use: ?proxy= (`override`), else the one chosen on an earlier visit,
// else the first of the list.
export function relayChosen(override) {
  const list = relayLoad();
  const chosen = override ?? localStorage.getItem(RELAY_CHOSEN_KEY) ?? list[0].url;
  return relayNormalise(chosen) ?? list[0].url;
}
export function relaySetChosen(url) {
  localStorage.setItem(RELAY_CHOSEN_KEY, url);
}
// Adds (or renames) a relay and chooses it. Returns an error text, or null.
export function relayAdd(name, url) {
  const clean = relayNormalise(url);
  if (!clean) return "Use ws://host:port or wss://host:port";
  const list = relayLoad();
  const known = list.find((r) => r.url === clean);
  if (known) known.name = name.trim() || known.name;
  else list.push({ name: name.trim() || clean, url: clean });
  localStorage.setItem(RELAY_LIST_KEY, JSON.stringify(list));
  relaySetChosen(clean);
  return null;
}
// Removes a relay; the list never goes empty. The chosen relay falls back to the first.
export function relayRemove(url) {
  const list = relayLoad().filter((r) => r.url !== url);
  const kept = list.length > 0 ? list : [{ ...RELAY_DEFAULT }];
  localStorage.setItem(RELAY_LIST_KEY, JSON.stringify(kept));
  if (localStorage.getItem(RELAY_CHOSEN_KEY) === url) relaySetChosen(kept[0].url);
}
