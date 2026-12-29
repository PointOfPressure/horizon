// The launcher: Horizon's desktop launcher (launcher/src/*_page.rs) as a web page.
// Play, Profile, Servers, Packs and Settings; the desktop launcher's installs,
// updates, instances, console, agents, export and shortcut pages have no meaning in
// a browser and are left out. A side bar on wide screens, a bottom tab bar on narrow
// ones (style.css). Everything is plain DOM built from text nodes; nothing a player
// typed or a pack named is ever parsed as HTML.
import { PACK_KINDS, packsAdd, packsList, packsMove, packsRemove, packsUpdate } from "./uploads.js";
import { profileGameName, profileHead, profileLoad, profileQuickList, profileQuickRemove, profileQuickSave, profileQuickUse, profileRenderPage, profileSave, profileStoredWear } from "./profile.js";
import { FEATURED, serverCard, serverLogo } from "./serverlist.js";
import { heroAnimate } from "./hero.js";
import { soundOnChange, soundState, soundsClear, soundsEnsure, soundsKept } from "./sounds.js";
import { LANG_BUNDLED, langOnChange, langState, langsClear, langsEnsure, langsKept } from "./langs.js";
import { artApplyStone, artLandscape, artMark } from "./art.js";
import { skinViewer } from "./skinview.js";
import { versionFind } from "./versions.js";
import { relayAdd, relayChosen, relayLoad, relayRemove, relaySetChosen } from "./relays.js";
import { gateOnChange, gatePrepare, gateReady, gateRefresh, gateSignInDialog, gateStart } from "./gate.js";
import { accountList, accountLoad, accountRemove, accountSwitch } from "./account.js";
import {
  SETTINGS_LANGUAGES,
  settingsApplyRenderer,
  settingsApplyTheme,
  settingsIsWebgl,
  settingsLoad,
  settingsSave,
  SETTINGS_DEFAULT_BUILDS,
  UNSUPPORTED_TEXT,
} from "./settings.js";
// Pixelarticons (MIT, Gerrit Halfmann; crates/horizon-theme/icons/pixel): play, user,
// server, package, sliders, plus, trash, reload.
const LAUNCHER_ICONS = {
  play: '<path d="M15 11h-2V9h2zm0 4h-2v-2h2zm-2 2h-2v-2h2zm0-8h-2V7h2zm-2-2H9V5h2zM9 21H7V3h2zm6-8h2v-2h-2zm-6 4h2v2H9z"/>',
  profile: '<path d="M9 2h6v2H9zm0 8h6v2H9zm6-6h2v6h-2zM7 4h2v6H7zM4 18h2v4H4zm14 0h2v4h-2zM8 14h8v2H8zm-2 2h2v2H6zm10 0h2v2h-2z"/>',
  servers: '<path d="M6 7h4v2H6zm0 8h4v2H6zM2 5h2v14H2zm18 0h2v14h-2zM4 19h16v2H4zM4 3h16v2H4zm0 8h16v2H4z"/>',
  packs:
    '<path d="M10 20h4v2h-4zm0-16h4V2h-4zm0 6h4v2h-4zm4 8h4v2h-4zm0-12h4V4h-4zm0 2h4v2h-4zm4 8h4v2h-4zm0-8h4V6h-4zM6 18h4v2H6zM6 6h4V4H6zm0 2h4v2H6zm-4 8h4v2H2zm0-8h4V6H2z"/><path d="M2 6h2v12H2zm18 0h2v12h-2zm-8 6h2v8h-2zm-2-6h4v2h-4z"/>',
  settings: '<path d="M8 14H7v6H5v-6H2v-2h6v2Zm5 6h-2V10h2v10Zm9-2h-3v2h-2v-2h-1v-2h6v2Zm-3-4h-2V4h2v10ZM7 10H5V4h2v6Zm6-4h2v2H9V6h2V4h2v2Z"/>',
  grid: '<path d="M4 4h4v4H4zm6 0h4v4h-4zm6 0h4v4h-4zM4 10h4v4H4zm6 0h4v4h-4zm6 0h4v4h-4zM4 16h4v4H4zm6 0h4v4h-4zm6 0h4v4h-4z"/>',
  plus: '<path d="M13 11h7v2h-7v7h-2v-7H4v-2h7V4h2v7Z"/>',
  trash: '<path d="M18 22H6V20H18V22ZM9 6H15V4H17V6H22V8H20V20H18V8H6V20H4V8H2V6H7V4H9V6ZM15 4H9V2H15V4Z"/>',
  reload: '<path d="M16 4h2v6h-2zm-2-2h2v2h-2zm0 2h2v8h-2zM4 8H2v5h2z"/><path d="M4 6h16v2H4zm4 14H6v-6h2zm2 2H8v-2h2zm0-2H8v-8h2zm10-4h2v-5h-2z"/><path d="M20 18H4v-2h16z"/>',
};
const LAUNCHER_PAGES = [
  ["play", "Play"],
  ["profile", "Profile"],
  ["servers", "Servers"],
  ["packs", "Packs"],
  ["settings", "Settings"],
];
// Builds an element: h("button", { class: "x", onclick }, "text", child...).
function h(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props ?? {})) {
    if (value === undefined || value === null || value === false) continue;
    if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else if (key === "class") node.className = value;
    else if (key in node && key !== "list") node[key] = value;
    else node.setAttribute(key, value === true ? "" : value);
  }
  node.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}
// Appends the children that are something (a null or false is a part left out).
function put(parent, ...children) {
  parent.append(...children.flat().filter((c) => c !== null && c !== undefined && c !== false));
}
function icon(name) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("focusable", "false");
  svg.innerHTML = LAUNCHER_ICONS[name];
  return svg;
}
// Whether the page shows the dark palette (the theme setting or the system's).
function launcherDark() {
  const hex = getComputedStyle(document.documentElement).getPropertyValue("--page").trim();
  const n = parseInt(hex.replace("#", "").slice(0, 6), 16);
  if (Number.isNaN(n)) return matchMedia("(prefers-color-scheme: dark)").matches;
  return ((n >> 16) & 255) + ((n >> 8) & 255) + (n & 255) < 384;
}
function sizeText(bytes) {
  if (bytes >= 1048576) return `${(bytes / 1048576).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(bytes / 1024))} KB`;
}
// A page can be replaced by one registered here:
//   horizonLauncher.registerPage("profile", (root, context) => { ... })
const launcherRegistry = new Map();
globalThis.horizonLauncher = {
  registerPage(id, render) {
    launcherRegistry.set(id, render);
    globalThis.horizonLauncher.refresh?.();
  },
};
export function createLauncher({ service, brand, protocol, params, report, play }) {
  const root = document.getElementById("launcher");
  const toastBox = h("div", { id: "toast", role: "status", "aria-live": "polite" });
  const nav = h("nav", { id: "nav", "aria-label": "Main" });
  const page = h("main", { id: "page", tabindex: "-1" });
  let settings = settingsLoad();
  let current = "play";
  let loading = { text: "Loading…", error: null };
  let banner = null;
  // Play needs an account and the game's files from Mojang (gate.js): repaint when that answer changes.
  gateOnChange(() => {
    // The sounds and languages are named by the asset list from Mojang: once the files are here, fetch them.
    if (gateReady()) {
      soundsEnsure({ ...settings, sound: "basic" }); // the rest comes while the game runs (session.js)
      langsEnsure(settings);
    }
    if (current === "play") render();
  });
  gateStart(service.game_version());
  // No account kept on this device: the page opens on a sign-in the player cannot skip.
  if (!accountLoad()) queueMicrotask(() => gateSignInDialog({ h, toast, required: true, onDone: () => render() }));
  let packTab = "resource";
  let packBusy = 0;
  let settingsTab = "general";
  let aboutTaps = 0;
  let aboutTapTimer = 0;
  const links = new Map();
  const list = h("ul", { class: "nav-list" });
  for (const [id, label] of LAUNCHER_PAGES) {
    const link = h(
      "a",
      { href: `#${id}`, "data-page": id, onclick: (e) => (e.preventDefault(), go(id)) },
      icon(id),
      h("span", {}, label),
    );
    links.set(id, link);
    list.append(h("li", {}, link));
  }
  nav.append(
    h("div", { class: "brand" }, artMark(), h("span", { class: "wordmark" }, "Horizon"), h("span", { class: "sub" }, "Web")),
    list,
    h("p", { class: "nav-foot" }, `${service.game_version()} · Web Horizon · `, h("a", { href: "legal.html" }, "Legal and source")),
  );
  root.replaceChildren(nav, page, toastBox);
  artApplyStone();
  // The stone follows the theme: it is drawn from the page colour.
  matchMedia("(prefers-color-scheme: dark)").addEventListener("change", () => artApplyStone());
  function toast(text) {
    toastBox.textContent = text;
    toastBox.classList.add("on");
    clearTimeout(toast.timer);
    toast.timer = setTimeout(() => toastBox.classList.remove("on"), 4000);
  }
  function ask(message, confirm) {
    return new Promise((resolve) => {
      const dialog = h(
        "dialog",
        { class: "dialog", "aria-label": message },
        h("p", {}, message),
        h(
          "div",
          { class: "actions" },
          h("button", { type: "button", class: "button", onclick: () => dialog.close("cancel") }, "Cancel"),
          h("button", { type: "button", class: "button danger", onclick: () => dialog.close("ok") }, confirm),
        ),
      );
      dialog.addEventListener("close", () => (dialog.remove(), resolve(dialog.returnValue === "ok")));
      root.append(dialog);
      dialog.showModal();
    });
  }
  // The page header: the title in pixel type, then one muted line.
  function header(title, line) {
    return h("header", { class: "page-head" }, h("h1", {}, title), line ? h("p", { class: "lede" }, line) : null);
  }
  function field(label, control, hint) {
    const id = `f-${Math.random().toString(36).slice(2, 8)}`;
    control.id = id;
    return h(
      "div",
      { class: "field" },
      h("label", { for: id }, label),
      control,
      hint ? h("p", { class: "hint", id: `${id}-hint` }, hint) : null,
    );
  }
  function segmented(name, options, value, change) {
    const box = h("div", { class: "segmented", role: "radiogroup", "aria-label": name });
    for (const [key, label] of options) {
      box.append(
        h(
          "label",
          {},
          h("input", {
            type: "radio",
            name: `seg-${name}`,
            value: key,
            checked: key === value,
            onchange: () => change(key),
          }),
          h("span", {}, label),
        ),
      );
    }
    return box;
  }
  function select(options, value, change, label) {
    const node = h(
      "select",
      { "aria-label": label, onchange: () => change(node.value) },
      options.map(([key, text]) => h("option", { value: key, selected: key === value }, text)),
    );
    return node;
  }
  function saveSettings(patch) {
    settings = { ...settings, ...patch };
    settingsSave(settings);
    if ("theme" in patch) {
      settingsApplyTheme(settings.theme);
      artApplyStone();
    }
    if ("renderer" in patch) settingsApplyRenderer(settings.renderer);
    globalThis.horizonTouchSettings?.(settings);
  }
  // ---- Play --------------------------------------------------------------
  function profileSummary() {
    return profileLoad()?.name ?? null;
  }
  // Join a server from the featured list or the Servers page.
  function joinServer(server, relay) {
    play({ join: server.address, relay: relay || relayChosen(params.get("proxy") ?? undefined), version: versionFind(server.version)?.name });
  }
  // One featured server in a dialog: its card, opened from a logo in the Quick play strip.
  function featuredDialog(server) {
    const relay = relayChosen(params.get("proxy") ?? undefined);
    const list = h(
      "ol",
      { class: "server-list", "aria-label": server.name },
      serverCard(server, {
        h,
        service,
        relay,
        busy: Boolean(loading.text) || Boolean(loading.error),
        join: () => (dialog.close(), joinServer(server, relay)),
      }),
    );
    const dialog = h(
      "dialog",
      { class: "dialog wide", "aria-label": server.name },
      list,
      h(
        "div",
        { class: "actions" },
        h("a", { class: "button", href: "#servers", onclick: (e) => (e.preventDefault(), dialog.close(), go("servers")) }, "All servers"),
        h("button", { type: "button", class: "button", onclick: () => dialog.close() }, "Close"),
      ),
    );
    dialog.addEventListener("close", () => dialog.remove());
    root.append(dialog);
    dialog.showModal();
  }
  // The sound download's progress, as text; `element` is kept up to date while it is on the page.
  function soundText(kept) {
    if (soundState.running) {
      const percent = soundState.total ? Math.floor((soundState.done / soundState.total) * 100) : 0;
      return `Downloading sounds… ${percent}% (${(soundState.bytes / 1048576).toFixed(1)} MB)`;
    }
    if (soundState.error) return `Sounds could not be downloaded: ${soundState.error}`;
    if (kept) return `${kept.files.toLocaleString()} sounds kept (${(kept.bytes / 1048576).toFixed(1)} MB).${soundState.failed ? ` ${soundState.failed} could not be fetched.` : ""}`;
    return "";
  }
  function soundStatus() {
    const note = h("p", { class: "hint sound-status", "aria-live": "polite" }, soundText(null));
    const refresh = async () => {
      if (!note.isConnected) return stop?.();
      note.textContent = soundText(soundState.running ? null : await soundsKept());
    };
    const stop = soundOnChange(refresh);
    refresh();
    return note;
  }
  // The language download's progress as text, kept up to date while it is on the page.
  function langStatus() {
    const note = h("p", { class: "hint lang-status", "aria-live": "polite" }, "");
    const refresh = async () => {
      if (!note.isConnected) return stop?.();
      if (langState.running) {
        note.textContent = `Downloading languages… ${langState.done}/${langState.total}`;
        return;
      }
      const kept = await langsKept();
      note.textContent = langState.error
        ? `Languages could not be downloaded: ${langState.error}`
        : kept.count
          ? `${kept.count} downloaded ${kept.count === 1 ? "language" : "languages"} kept.${langState.failed ? ` ${langState.failed} could not be fetched.` : ""}`
          : "";
    };
    const stop = langOnChange(refresh);
    refresh();
    return note;
  }
  // On the Play page: a line while sounds download, gone when they are done.
  function soundNote() {
    if (!soundState.running) return null;
    const note = h("p", { class: "hint dock-note", "data-sound": "" }, soundText(null));
    const stop = soundOnChange(() => {
      if (!note.isConnected) return stop();
      if (soundState.running) note.textContent = soundText(null);
      else note.remove();
    });
    return note;
  }
  function renderPlay() {
    const webgl = settingsIsWebgl(settings.renderer, null);
    // Auto that lands on WebGL: the system has no usable WebGPU (a forced WebGL is the
    // player's own choice and gets only the plain note below).
    const unsupported = settings.renderer === "auto" && webgl;
    const note = webgl
      ? "WebGL compatibility mode. Shader packs are off."
      : settings.renderer === "auto" && !("gpu" in navigator)
        ? "This browser has no WebGPU. Web Horizon uses WebGL when it can."
        : "WebGPU";
    // Play opens the game at its main menu; servers are joined from the featured button
    // and the Servers page.
    const button = h(
      "button",
      {
        type: "button",
        class: "button primary play",
        "data-action": "play",
        disabled: Boolean(loading.text) || Boolean(loading.error),
        // Play first signs in if needed and fetches everything from Mojang (shown step by step), then starts.
        onclick: async () => {
          if (!(await gatePrepare({ h, version: service.game_version(), settings, toast }))) return;
          render();
          play({ relay: relayChosen(params.get("proxy") ?? undefined) });
        },
      },
      icon("play"),
      h("span", {}, loading.text ? "Loading…" : "Play"),
    );
    // The hero: the landscape, an animated layer over it, the title, and the player.
    const dark = launcherDark();
    const scene = artLandscape(h("canvas", { class: "scene", "aria-hidden": "true" }), dark);
    const fx = h("canvas", { class: "scene fx", "aria-hidden": "true" });
    const player = skinViewer({ texel: 5, label: "Your player", interactive: false, spin: false });
    profileStoredWear().then((wear) => player.set(wear)).catch(() => {});
    const name = profileSummary();
    const hero = h(
      "section",
      { class: dark ? "hero" : "hero dawn", "aria-label": "Horizon" },
      scene,
      fx,
      h(
        "div",
        { class: "hero-text" },
        h("h1", {}, "Horizon"),
        h("p", { class: "hero-sub" }, `Minecraft Java ${service.game_version()}, in your browser.`),
        h("ul", { class: "chips", "aria-label": "About this build" }, h("li", {}, service.game_version()), h("li", { "data-renderer": "", title: note }, webgl ? "WebGL" : "WebGPU"), h("li", {}, "Rust")),
      ),
      h("div", { class: "hero-player" }, h("span", { class: "nametag" }, name ?? profileGameName()), player.el),
    );
    heroAnimate(fx, dark);
    // The Quick play strip, floating under the hero: the featured servers' logos in a row.
    const featured = h(
      "nav",
      { class: "quickplay", "aria-label": "Quick play" },
      h("span", { class: "qp-label" }, icon("grid"), h("b", {}, "Quick play")),
      h("span", { class: "qp-sep", "aria-hidden": "true" }),
      h(
        "ul",
        { class: "qp-list" },
        FEATURED.map((server) =>
          h(
            "li",
            {},
            h(
              "button",
              { type: "button", class: "qp-item", "aria-label": `${server.name}. Quick play`, title: server.name, onclick: () => featuredDialog(server) },
              serverLogo(server),
            ),
          ),
        ),
      ),
    );
    // One dock: the profile on the left, Play flush against it on the right.
    const dock = h(
      "section",
      { class: "dock", "aria-label": "Start" },
      h(
        "a",
        { class: "dock-profile", href: "#profile", onclick: (e) => (e.preventDefault(), go("profile")), "aria-label": name ? `Profile ${name}. Edit` : "Make a profile" },
        profileHead(service),
        h(
          "span",
          { class: "main" },
          h("b", {}, accountLoad()?.name ?? name ?? "No account yet"),
          h("span", { class: "hint" }, accountLoad() ? "Tap to change your skin and cape." : "Sign in to play. Tap to open your profile."),
        ),
      ),
      button,
    );
    put(page,
      hero,
      featured,
      banner ? h("p", { class: "banner error", role: "alert" }, banner) : null,
      loading.error ? h("p", { class: "banner error", role: "alert" }, loading.error) : null,
      unsupported
        ? h("p", { class: "banner warning", role: "alert", "data-unsupported": "" }, UNSUPPORTED_TEXT)
        : null,
      dock,
      loading.text ? h("p", { class: "hint dock-note", "data-loading": "" }, loading.text) : null,
      soundNote(),
    );
  }
  // ---- Profile -----------------------------------------------------------
  function renderProfile() {
    put(page, header("Profile", "Pick your account, skin and cape. You wear them every time you press Play."), quickProfiles());
    const mount = h("div", { id: "profile-mount", "data-launcher-mount": "profile" });
    (launcherRegistry.get("profile") ?? profileRenderPage)(mount, { toast, ask, service, h, field, segmented });
    put(page, mount);
  }
  // Quick profiles: named copies of the saved profile, one press to switch.
  function quickProfiles() {
    // The accounts: each is a Microsoft account with its own saved look. Pressing one plays as it.
    const list = profileQuickList();
    const accounts = accountList();
    const activeName = accountLoad()?.name ?? null;
    const row = h("ul", { class: "quick-list", "aria-label": "Accounts" });
    const entry = (label, name, active, use, remove) =>
      h(
        "li",
        { class: active ? "quick active" : "quick" },
        h("button", { type: "button", class: "quick-use", "aria-pressed": String(Boolean(active)), title: `Play as ${name}`, onclick: use }, h("b", {}, name)),
        h("button", { type: "button", class: "quick-remove", "aria-label": `Remove account ${label}`, onclick: remove }, icon("trash")),
      );
    for (const q of list) {
      row.append(
        entry(
          q.label,
          q.name,
          q.name === activeName,
          async () => {
            const problem = await profileQuickUse(q.id);
            accountSwitch(q.name);
            gateRefresh();
            toast(problem ?? `Now playing as ${q.name}.`);
            go("profile");
          },
          async () => {
            if (!(await ask(`Remove the account ${q.label}?`, "Remove"))) return;
            await profileQuickRemove(q.id);
            accountRemove(q.name);
            gateRefresh();
            go("profile");
          },
        ),
      );
    }
    // Accounts signed in before this list existed have no saved look yet; they still switch and go.
    for (const a of accounts.filter((a) => !list.some((q) => q.name === a.name))) {
      row.append(
        entry(
          a.name,
          a.name,
          a.active,
          () => (accountSwitch(a.name), gateRefresh(), toast(`Now playing as ${a.name}.`), go("profile")),
          async () => {
            if (!(await ask(`Remove the account ${a.name}?`, "Remove"))) return;
            accountRemove(a.name);
            gateRefresh();
            go("profile");
          },
        ),
      );
    }
    const add = h(
      "button",
      {
        type: "button",
        class: "button primary",
        onclick: () =>
          gateSignInDialog({
            h,
            toast,
            onDone: async (account) => {
              // A new account starts with its own look (Steve); change it below and press Save.
              await profileSave({ name: account.name, skin: "steve", slim: false }, null, null);
              const problem = await profileQuickSave(account.name);
              if (problem) toast(problem);
              go("profile");
            },
          }),
      },
      icon("plus"),
      h("span", {}, "Add account"),
    );
    return h(
      "section",
      { class: "panel quick-panel", "aria-label": "Accounts" },
      h("h2", {}, "Accounts"),
      list.length || accounts.length ? row : h("p", { class: "hint" }, "No account yet."),
      add,
    );
  }
  // ---- Servers -----------------------------------------------------------
  // The Servers tab lists the featured servers only; there is no way to add your own.
  function renderServers() {
    const relay = relayChosen(params.get("proxy") ?? undefined);
    const busy = Boolean(loading.text) || Boolean(loading.error);
    const featured = h("ol", { class: "server-list", "aria-label": "Servers" });
    for (const server of FEATURED) {
      featured.append(serverCard(server, { h, service, relay, busy, join: () => joinServer(server, relay) }));
    }
    put(page,
      header("Servers", "Pick a server and join it. The game starts and connects for you."),
      featured,
      h("p", { class: "hint" }, "Connections go through a relay. Choose one in Settings."),
    );
  }
  function renderRelays() {
    const relays = relayLoad();
    const chosen = relayChosen(params.get("proxy") ?? undefined);
    const rows = h("ol", { class: "index-list", "aria-label": "Relays" });
    relays.forEach((relay, i) => {
      rows.append(
        h(
          "li",
          { class: "row" },
          h("span", { class: "index" }, String(i + 1).padStart(2, "0")),
          h("div", { class: "main" }, h("b", {}, relay.name), h("span", { class: "detail" }, relay.url)),
          h(
            "div",
            { class: "controls" },
            h(
              "button",
              {
                type: "button",
                class: "button",
                "aria-pressed": String(relay.url === chosen),
                onclick: () => (relaySetChosen(relay.url), go("settings")),
              },
              relay.url === chosen ? "In use" : "Use",
            ),
            relays.length > 1
              ? h(
                  "button",
                  {
                    type: "button",
                    class: "button danger",
                    "aria-label": `Remove relay ${relay.name}`,
                    onclick: () => (relayRemove(relay.url), go("settings")),
                  },
                  "Remove",
                )
              : null,
          ),
        ),
      );
    });
    const name = h("input", { type: "text", placeholder: "Name", autocomplete: "off", "aria-label": "Relay name" });
    const url = h("input", {
      type: "text",
      placeholder: "ws://host:25580",
      autocomplete: "off",
      autocapitalize: "off",
      spellcheck: false,
      "aria-label": "Relay address",
    });
    const error = h("p", { class: "banner error", role: "alert", hidden: true });
    return h(
      "section",
      { class: "form relays", "aria-label": "Relays" },
      h("h2", {}, "Relays"),
      h(
        "p",
        { class: "hint" },
        "A relay (horizon-web-proxy) carries the game's connection to a server. Add the address of one you run.",
      ),
      rows,
      h(
        "form",
        {
          class: "inline-form",
          onsubmit: (e) => {
            e.preventDefault();
            const problem = relayAdd(name.value, url.value);
            if (problem) {
              error.textContent = problem;
              error.hidden = false;
              return;
            }
            go("settings");
          },
        },
        name,
        url,
        h("button", { type: "submit", class: "button" }, "Add relay"),
        error,
      ),
    );
  }
  // ---- Packs -------------------------------------------------------------
  async function renderPacks() {
    const token = ++packBusy;
    const tabs = h("div", { class: "tabs", role: "tablist", "aria-label": "Pack kinds" });
    // Resource packs and shader packs only.
    const kinds = Object.keys(PACK_KINDS).filter((k) => k === "resource" || k === "shader");
    if (!kinds.includes(packTab)) packTab = kinds[0];
    const panel = h("div", { class: "tabpanel", role: "tabpanel", tabindex: "0", id: "pack-panel" });
    kinds.forEach((kind) => {
      tabs.append(
        h(
          "button",
          {
            type: "button",
            role: "tab",
            id: `tab-${kind}`,
            class: "tab",
            "aria-selected": String(kind === packTab),
            "aria-controls": "pack-panel",
            tabindex: kind === packTab ? 0 : -1,
            onclick: () => ((packTab = kind), go("packs")),
            onkeydown: (e) => {
              const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
              if (!step) return;
              packTab = kinds[(kinds.indexOf(kind) + step + kinds.length) % kinds.length];
              go("packs");
              requestAnimationFrame(() => document.getElementById(`tab-${packTab}`)?.focus());
            },
          },
          PACK_KINDS[kind].label,
        ),
      );
    });
    panel.setAttribute("aria-labelledby", `tab-${packTab}`);
    put(page, header("Packs", "Resource and shader packs. They stay in this browser and load when you press Play."), h("div", { class: "inventory" }, tabs, panel));
    const kind = packTab;
    const webgl = settingsIsWebgl(settings.renderer, null);
    const disabled = kind === "shader" && webgl;
    const packs = await packsList(kind);
    if (token !== packBusy || current !== "packs") return;
    const intro = {
      resource: "Resource packs (.zip). Packs higher in the list win.",
      shader: "Shader packs for WebGPU (.hshader). One is on at a time.",
    }[kind];
    const add = h("input", {
      type: "file",
      multiple: true,
      accept: PACK_KINDS[kind].accept,
      class: "visually-hidden",
      id: "pack-file",
      disabled,
      onchange: async () => {
        for (const file of add.files) {
          try {
            await packsAdd(kind, file);
          } catch (error) {
            toast(String(error?.message ?? error));
          }
        }
        go("packs");
      },
    });
    const drop = h(
      "div",
      { class: "drop" },
      h("label", { class: "button", for: "pack-file", tabindex: disabled ? -1 : 0, role: "button" }, "Add files"),
      h("span", { class: "hint" }, "or drop them here"),
    );
    drop.addEventListener("dragover", (e) => (e.preventDefault(), drop.classList.add("over")));
    drop.addEventListener("dragleave", () => drop.classList.remove("over"));
    drop.addEventListener("drop", async (e) => {
      e.preventDefault();
      drop.classList.remove("over");
      if (disabled) return;
      for (const file of e.dataTransfer.files) {
        try {
          await packsAdd(kind, file);
        } catch (error) {
          toast(String(error?.message ?? error));
        }
      }
      go("packs");
    });
    drop.addEventListener("keydown", (e) => (e.key === "Enter" || e.key === " ") && e.target.click?.());
    const rows = h("ol", { class: "index-list", "aria-label": PACK_KINDS[kind].label });
    // Highest priority first.
    const shown = [...packs].reverse();
    shown.forEach((pack, i) => {
      const detail = [sizeText(pack.size)];
      const title = pack.name;
      const move = async (delta) => {
        await packsMove(pack.id, delta);
        go("packs");
      };
      const toggle = h("input", {
        type: "checkbox",
        role: "switch",
        checked: pack.enabled && !disabled,
        disabled,
        "aria-label": `${title} on`,
        onchange: async () => {
          if (kind === "shader" && toggle.checked) {
            for (const other of packs) if (other.id !== pack.id && other.enabled) await packsUpdate({ ...other, enabled: false });
          }
          await packsUpdate({ ...pack, enabled: toggle.checked });
          go("packs");
        },
      });
      rows.append(
        h(
          "li",
          { class: "row" },
          h("span", { class: "index" }, String(i + 1).padStart(2, "0")),
          h(
            "div",
            { class: "main" },
            h("b", {}, title),
            h("span", { class: "detail" }, detail.join(" · ")),
          ),
          h(
            "div",
            { class: "controls" },
            h("label", { class: "switch" }, toggle, h("span", { class: "track", "aria-hidden": "true" })),
            kind === "resource"
              ? h(
                  "button",
                  { type: "button", class: "button icon", "aria-label": `Move ${title} up`, disabled: disabled || i === 0, onclick: () => move(1) },
                  "↑",
                )
              : null,
            kind === "resource"
              ? h(
                  "button",
                  {
                    type: "button",
                    class: "button icon",
                    "aria-label": `Move ${title} down`,
                    disabled: disabled || i === shown.length - 1,
                    onclick: () => move(-1),
                  },
                  "↓",
                )
              : null,
            h(
              "button",
              {
                type: "button",
                class: "button danger",
                "aria-label": `Delete ${title}`,
                disabled,
                onclick: async () => {
                  if (!(await ask(`Delete ${title}?`, "Delete"))) return;
                  await packsRemove(pack.id);
                  go("packs");
                },
              },
              "Delete",
            ),
          ),
        ),
      );
    });
    put(panel, 
      disabled ? h("p", { class: "banner", role: "note" }, "Shader packs need WebGPU") : null,
      h("p", { class: "hint" }, intro),
      packs.length === 0 ? h("p", { class: "empty" }, `No ${PACK_KINDS[kind].label.toLowerCase()} yet.`) : rows,
      h("div", { class: "drop-wrap", "aria-disabled": String(disabled) }, add, drop),
    );
    if (disabled) panel.classList.add("greyed");
    panel.setAttribute("aria-disabled", String(disabled));
  }

  // ---- Settings ----------------------------------------------------------
  // Tabs: General, About, and Developer once it is switched on (press About seven times).
  function renderSettings() {
    const detected = (() => {
      const coarse = matchMedia("(pointer: coarse)").matches || navigator.maxTouchPoints > 0;
      return coarse ? "Touch screen found" : "No touch screen found";
    })();
    const kinds = [["general", "General"], ["about", "About"], ...(settings.developer ? [["developer", "Developer"]] : [])];
    if (!kinds.some(([id]) => id === settingsTab)) settingsTab = "general";
    const tabs = h("div", { class: "tabs", role: "tablist", "aria-label": "Settings" });
    for (const [id, label] of kinds) {
      tabs.append(
        h("button", {
          type: "button",
          role: "tab",
          id: `stab-${id}`,
          class: "tab",
          "aria-selected": String(id === settingsTab),
          "aria-controls": "settings-panel",
          tabindex: id === settingsTab ? 0 : -1,
          onclick: () => {
            if (id === "about" && !settings.developer) {
              // Seven quick presses on About switch the Developer tab on.
              clearTimeout(aboutTapTimer);
              aboutTaps += 1;
              aboutTapTimer = setTimeout(() => (aboutTaps = 0), 2000);
              if (aboutTaps >= 7) {
                aboutTaps = 0;
                saveSettings({ developer: true });
                settingsTab = "developer";
                toast("Developer options are on.");
                return go("settings");
              }
              if (aboutTaps >= 4) toast(`${7 - aboutTaps} more ${7 - aboutTaps === 1 ? "press" : "presses"} to turn on developer options.`);
            }
            settingsTab = id;
            go("settings");
          },
          onkeydown: (e) => {
            const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
            if (!step) return;
            e.preventDefault();
            settingsTab = kinds[(kinds.findIndex(([k]) => k === settingsTab) + step + kinds.length) % kinds.length][0];
            go("settings");
            requestAnimationFrame(() => document.getElementById(`stab-${settingsTab}`)?.focus());
          },
        }, label),
      );
    }
    const panel = h("div", { class: "tabpanel", role: "tabpanel", tabindex: "0", id: "settings-panel", "aria-labelledby": `stab-${settingsTab}` });
    const general = () => [
      h(
        "section",
        { class: "form" },
        h("h2", {}, "Game"),
        field(
          "Language",
          select(
            SETTINGS_LANGUAGES.map(([code, name]) => [code, LANG_BUNDLED.includes(code) ? name : `${name} (download)`]),
            settings.lang,
            (value) => (saveSettings({ lang: value }), langsEnsure(settings), go("settings")),
            "Language",
          ),
          "The language the game starts in. Every language is fetched from Mojang when you press Play.",
        ),
        langStatus(),
        field(
          "Theme",
          segmented("Theme", [["system", "System"], ["light", "Light"], ["dark", "Dark"]], settings.theme, (value) => saveSettings({ theme: value })),
        ),
        field(
          "Renderer",
          segmented(
            "Renderer",
            [["auto", "Auto"], ["webgpu", "WebGPU"], ["webgl", "WebGL"]],
            settings.renderer,
            (value) => (saveSettings({ renderer: value }), go("settings")),
          ),
          settings.renderer === "webgl" || settingsIsWebgl(settings.renderer, null)
            ? "Compatibility mode: the basic Minecraft look, shader packs are off."
            : "Auto picks WebGPU when the browser has it, WebGL when it does not.",
        ),
        soundStatus(),
        field(
          "Touch controls",
          segmented("Touch controls", [["auto", "Auto"], ["on", "On"], ["off", "Off"]], settings.touch, (value) => saveSettings({ touch: value })),
          `Auto shows them on devices with a touch screen. ${detected}.`,
        ),
        field(
          "Full screen",
          segmented("Full screen", [["on", "On"], ["off", "Off"]], settings.fullscreen === "off" ? "off" : "on", (value) => saveSettings({ fullscreen: value })),
          "The launcher goes full screen on your first tap or key press. Esc leaves it, and it stays out until you reload.",
        ),
      ),
      renderRelays(),
    ];
    const about = () => [
      h(
        "section",
        { class: "form" },
        h("h2", {}, "Launcher data"),
        h("p", { class: "hint" }, "Settings, servers, relays and saved packs are kept in this browser."),
        h("button", {
          type: "button",
          class: "button danger",
          onclick: async () => {
            if (!(await ask("Clear all launcher data in this browser?", "Clear"))) return;
            for (const key of Object.keys(localStorage)) if (key.startsWith("horizon.")) localStorage.removeItem(key);
            for (const db of ["voltan-packs", "voltan-uploads", "voltan-profile"]) indexedDB.deleteDatabase(db);
            settings = settingsLoad();
            settingsApplyTheme(settings.theme);
            toast("Launcher data cleared.");
            go("settings");
          },
        }, "Clear launcher data"),
      ),
    ];
    const developer = () => [
      h(
        "section",
        { class: "form" },
        h("h2", {}, "Developer"),
        h("p", { class: "hint" }, "Experimental options for mods and for servers on older releases."),
        field(
          "Join older servers",
          segmented("Join older servers", [["off", "Off"], ["on", "On"]], settings.olderServers ? "on" : "off", (value) => (saveSettings({ olderServers: value === "on" }), go("settings"))),
          "Experimental. The game translates the packets of servers on 26.4, 26.3, 26.2, 26.1, 1.21.11, 1.21.10, 1.21.8, 1.21.6, 1.21.5, 1.21.4, 1.21.3, 1.21.1, 1.20.6, 1.20.4 and 1.20.2. With it Off, only servers on the game's own version can be joined.",
        ),
        field(
          "Sound source",
          h("input", {
            type: "text",
            value: settings.soundBase,
            placeholder: "Default: this site's /mojang-assets/ pass-through",
            "aria-label": "Mojang assets pass-through address",
            spellcheck: "false",
            onchange: (e) => (saveSettings({ soundBase: e.target.value.trim() }), soundsEnsure(settings), toast("Sound source saved.")),
          }),
          "Where sounds and languages are fetched through: an address ending in a slash that forwards <two hex digits>/<sha1> to Mojang's resources.download.minecraft.net. Every file is checked against Mojang's checksum, so a wrong address can only fail, not change a file.",
        ),
        field(
          "Kept sounds",
          h("button", {
            type: "button",
            class: "button",
            onclick: async () => {
              if (!(await ask("Remove the downloaded sounds from this browser?", "Remove"))) return;
              await soundsClear();
              toast("Sounds removed.");
              go("settings");
            },
          }, "Remove downloaded sounds"),
          "They download again when Sound is on.",
        ),
        field(
          "Kept languages",
          h("button", {
            type: "button",
            class: "button",
            onclick: async () => {
              if (!(await ask("Remove the downloaded languages from this browser?", "Remove"))) return;
              await langsClear();
              toast("Languages removed.");
              go("settings");
            },
          }, "Remove downloaded languages"),
          "The ten that come with the game stay. Others download again when picked.",
        ),
        field(
          "Developer options",
          h("button", {
            type: "button",
            class: "button",
            onclick: () => (saveSettings({ developer: false }), (settingsTab = "general"), go("settings")),
          }, "Turn off developer options"),
          "Hides this tab. The values here are kept.",
        ),
      ),
    ];
    put(panel, ...({ general, about, developer })[settingsTab]());
    put(page, header("Settings", "How the launcher looks and how the game starts."), h("div", { class: "inventory" }, tabs, panel));
  }
  // ---- Routing -----------------------------------------------------------
  function render() {
    for (const bar of root.querySelectorAll(".save-overlay")) bar.remove();
    page.replaceChildren();
    page.dataset.page = current;
    page.setAttribute("aria-label", LAUNCHER_PAGES.find(([id]) => id === current)[1]);
    for (const [id, link] of links) {
      if (id === current) link.setAttribute("aria-current", "page");
      else link.removeAttribute("aria-current");
    }
    ({ play: renderPlay, profile: renderProfile, servers: renderServers, packs: renderPacks, settings: renderSettings })[current]();
  }
  function go(id) {
    current = id;
    if (location.hash !== `#${id}`) history.replaceState(history.state, "", `#${id}`);
    render();
  }
  addEventListener("hashchange", () => {
    const id = location.hash.slice(1);
    if (links.has(id) && id !== current) go(id);
  });
  globalThis.horizonLauncher.refresh = () => render();
  return {
    show(error) {
      banner = error;
      soundsEnsure({ ...settings, sound: "basic" });
      langsEnsure(settings);
      root.hidden = false;
      document.body.classList.remove("playing");
      const id = location.hash.slice(1);
      current = error ? "play" : links.has(id) ? id : current;
      render();
      page.focus({ preventScroll: true });
    },
    hide() {
      root.hidden = true;
    },
    setLoading(text, error = null) {
      loading = { text, error };
      if (current === "play" || current === "servers") render();
    },
  };
}
