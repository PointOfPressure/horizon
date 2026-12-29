// The launcher's own settings (localStorage), and the servers it lists.
const SETTINGS_KEY = "horizon.launcher.settings";
const SERVERS_KEY = "horizon.launcher.servers";
// The mods repository's Pages site first, then mod-builds/ beside the page as the backup.
export const SETTINGS_DEFAULT_BUILDS = "https://pxdns.github.io/horizon-mods-lib/ mod-builds/";
const SETTINGS_DEFAULT = {
  lang: "en_us",
  theme: "system", // system | light | dark
  renderer: "auto", // auto | webgpu | webgl
  touch: "auto", // auto | on | off
  touchScale: 100, // percent, 50 to 150
  olderServers: false, // join servers on older releases, translated by the game (experimental)
  modsOn: [], // the built-in mods that are on: all off until chosen in the launcher (mods-builtin.js)
  modpacks: {}, // saved sets of built-in mods, name -> ids
  modpack: "", // the modpack last picked
  nativeBuilds: SETTINGS_DEFAULT_BUILDS, // where the mod catalogue and the games built for mods are: tried in order (native.js)
  buildRepo: "", // the repository whose workflow builds them (cloud.js)
  buildRef: "browser-port", // the branch that has the workflow
  sound: "full", // basic | full: how much of Mojang's sound the launcher fetches (sounds.js)
  soundMusic: false, // also download the music (about 293 MB)
  langAll: false, // fetch every language, not only the chosen one (langs.js)
  soundBase: "", // the pass-through to Mojang's asset host; empty is this site's /mojang-assets/ (Developer tab)
  developer: false, // the Developer tab in Settings, switched on by pressing About seven times
  fullscreen: "on", // on | off: the launcher asks for full screen on a first tap or key
};
export const SETTINGS_LANGUAGES = [
  ["en_us", "English (US)"],
  ["en_gb", "English (UK)"],
  ["de_de", "Deutsch"],
  ["es_es", "Español"],
  ["fr_fr", "Français"],
  ["it_it", "Italiano"],
  ["nl_nl", "Nederlands"],
  ["pl_pl", "Polski"],
  ["pt_br", "Português (Brasil)"],
  ["ru_ru", "Русский"],
  ["tr_tr", "Türkçe"],
  ["uk_ua", "Українська"],
  ["ja_jp", "日本語"],
  ["ko_kr", "한국어"],
  ["zh_cn", "简体中文"],
];
export function settingsLoad() {
  try {
    const stored = JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? "{}");
    // The old default repository is not kept: the box starts empty.
    if (stored.buildRepo === "pxdns/Web-Horizon-Private") stored.buildRepo = "";
    const merged = { ...SETTINGS_DEFAULT, ...stored };
    merged.touchScale = Math.min(150, Math.max(50, Number(merged.touchScale) || 100));
    return merged;
  } catch {
    return { ...SETTINGS_DEFAULT };
  }
}
export function settingsSave(settings) {
  localStorage.setItem(SETTINGS_KEY, JSON.stringify(settings));
}
// Applies the theme: no attribute follows the system.
export function settingsApplyTheme(theme) {
  if (theme === "light" || theme === "dark") document.documentElement.dataset.theme = theme;
  else delete document.documentElement.dataset.theme;
}
// The renderer as a ?renderer= option for the game (the WebGL work reads it from the
// page's address): auto leaves the address as it is.
// The ?renderer= the page was opened with: auto goes back to it.
const settingsAddressRenderer = globalThis.location ? new URLSearchParams(location.search).get("renderer") : null;
export function settingsApplyRenderer(renderer) {
  const url = new URL(location.href);
  const wanted = renderer === "webgpu" || renderer === "webgl" ? renderer : settingsAddressRenderer;
  if (wanted) url.searchParams.set("renderer", wanted);
  else url.searchParams.delete("renderer");
  history.replaceState(history.state, "", url);
}
// Whether the effective renderer is WebGL (shader packs need WebGPU), from the
// choice and what the browser offers; `backend` is what a running game reported.
export function settingsIsWebgl(renderer, backend) {
  if (backend) return /webgl/i.test(backend);
  if (renderer === "webgl") return true;
  if (renderer === "webgpu") return false;
  if (settingsAddressRenderer) return settingsAddressRenderer.startsWith("webgl");
  // Auto: what the game used last time (a browser can have navigator.gpu and no
  // usable adapter), else whether the browser has WebGPU at all.
  try {
    const last = localStorage.getItem("horizon.backend");
    if (last) return /webgl/i.test(last);
  } catch {}
  return !("gpu" in navigator);
}
// What the launcher (and the game, the first time) says when Auto lands on WebGL.
export const UNSUPPORTED_TEXT =
  "Unsupported system: this browser or device has no usable WebGPU, so Web Horizon is running in WebGL compatibility mode. Expect severe lag and crashes.";
// The graphics API last written to `horizon.backend`: storing the same value again is a
// synchronous localStorage write, and a caller that runs every frame must cost nothing.
let writtenBackend = null;
// Remembers the graphics API a running game reported, for the launcher's greying.
export function settingsRememberBackend(backend) {
  if (!backend || backend === writtenBackend) return;
  try {
    localStorage.setItem("horizon.backend", backend);
    writtenBackend = backend;
  } catch {}
}
export function serversLoad() {
  try {
    const list = JSON.parse(localStorage.getItem(SERVERS_KEY) ?? "[]");
    if (Array.isArray(list)) {
      return list
        .filter((s) => s && typeof s.address === "string")
        .map((s) => ({
          name: String(s.name || s.address),
          address: s.address,
          relay: s.relay ?? "",
          version: typeof s.version === "string" ? s.version : "",
        }));
    }
  } catch {}
  return [];
}
export function serversSave(list) {
  localStorage.setItem(SERVERS_KEY, JSON.stringify(list));
}
// `host`, `host:port`, `[v6]:port` or ws(s)://host:port; returns the clean address or null.
export function serversNormalise(address) {
  const text = String(address).trim();
  if (/^wss?:\/\/[^\s/]+(\/[^\s]*)?$/i.test(text)) return text;
  return /^(\[[0-9a-f:]+\]|[a-z0-9]([a-z0-9.-]*[a-z0-9])?)(:\d{1,5})?$/i.test(text) ? text : null;
}
