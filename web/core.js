// The page's startup, shared by the development page (bootstrap.js, ES modules
// served over http) and the single-file page (web/build-single.py, one classic
// script that runs from file://).
//
// The launcher is the page: it opens first, and Play starts the game on a fresh
// canvas (session.js). Rust owns everything after that: winit's web backend sizes
// the canvas, delivers its events and drives frames, and Horizon's renderer draws
// through WebGPU. When the game ends the launcher is shown again, with no reload.
import { createLauncher } from "./launcher.js";
import { installUploads, packsMigrate } from "./uploads.js";
import { profileMountLoose } from "./profile.js";
import { gateOnChange, gateReady } from "./gate.js";
import { harnessIngest } from "./harness.js";
import { sessionStart } from "./session.js";
import { launcherFullscreenArm, touchPlayGesture } from "./touch.js";
import { settingsApplyTheme, settingsLoad } from "./settings.js";
import { pluginsAttach } from "./plugins.js";
const status = document.getElementById("status");
// iPhone Safari has no Pointer Lock. winit calls it unguarded, and the TypeError stops the game on its
// first frame, so give it functions that do nothing (touch controls never lock the pointer).
if (!document.exitPointerLock) document.exitPointerLock = () => {};
if (!Element.prototype.requestPointerLock) Element.prototype.requestPointerLock = () => {};
// Read by the browser smoke tests (web/tests/*.mjs).
const report = {
  state: "loading", // loading | launcher | (the game's: loading, running) | error
  adapter: null,
  backend: null,
  resources: null,
  frames: 0,
  error: null,
  launcher: "loading", // loading | ready | playing
  plays: 0,
};
window.horizonBoot = report;
function show(text, error = false) {
  status.textContent = text;
  status.hidden = text === "";
  status.classList.toggle("error", error);
}
function fail(message) {
  report.state = "error";
  report.error = String(message);
  show(`Web Horizon could not start:\n${report.error}`, true);
  console.error("Horizon web failed:", message);
}
// `makeInstance()` gives a new, initialised WebAssembly instance (its exports); it
// is called once for the launcher's own use and once for every Play, so a game that
// ended is dropped whole. `loadResources(show, version)` gives the resource package's bytes
// (or nothing); `params` is the page's query.
export async function boot({ makeInstance, loadResources, params }) {
  try {
    await start({ makeInstance, loadResources, params });
  } catch (error) {
    fail(error);
  }
}
async function start({ makeInstance, loadResources, params }) {
  if (!("gpu" in navigator) && !document.createElement("canvas").getContext("webgl2")) {
    fail("this browser has neither WebGPU nor WebGL 2. Use a current Chrome, Edge, Firefox or Safari.");
    return;
  }
  const settings = settingsLoad();
  settingsApplyTheme(settings.theme);
  show("Loading Web Horizon…");
  installUploads();
  await packsMigrate();
  // The launcher's own instance: version, pinging servers, reading a mod's manifest.
  launcherFullscreenArm(() => settingsLoad().fullscreen);
  const service = await makeInstance();
  // `?debug=1`: the plugin runtime on this instance, for web/tests/plugins-browser.mjs (no world or resources needed).
  if (params.get("debug") === "1") {
    window.horizonDebugPlugins = async (folders) => {
      const manager = await pluginsAttach(service, folders);
      return { service, manager };
    };
  }
  const brand = `Web Horizon - Vanilla ${service.game_version()} (Rust)`;
  document.title = brand;
  const launcher = createLauncher({
    service,
    brand,
    protocol: service.protocol_version(),
    params,
    report,
    play: (options) => play(options),
  });
  let resources = null;
  let ready = false;
  const play = async ({ join, relay, version } = {}) => {
    if (!ready || report.launcher === "playing") return;
    // Still inside the Play tap: the one moment full screen may be asked for.
    touchPlayGesture(settingsLoad().touch, settingsLoad().fullscreen);
    report.plays += 1;
    report.error = null;
    await sessionStart({
      makeInstance,
      resources,
      settings: settingsLoad(),
      join,
      version,
      relay: params.get("proxy") ?? relay ?? undefined,
      report,
      root: document.getElementById("game-root"),
      onStart: () => {
        report.launcher = "playing";
        report.state = "loading";
        document.body.classList.add("playing");
        launcher.hide();
      },
      onFrame: (client) => document.body.classList.toggle("running", client.state === "running"),
      onEnd: (reason, error) => {
        report.launcher = "ready";
        document.body.classList.remove("playing", "running");
        launcher.show(reason === "error" ? (error ?? "The game stopped.") : null);
      },
    });
  };
  report.state = "launcher";
  show("");
  launcher.show(null);
  launcher.setLoading("Loading the game files…");
  try {
    resources = await loadResources((text) => {
      launcher.setLoading(text);
      show(text);
    }, service.game_version());
  } catch (error) {
    launcher.setLoading(null, `The game files could not be loaded: ${error?.message ?? error}`);
    throw error;
  }
  show("");
  // The default skins for the Profile page's preview come from the resources.
  // The package is only Horizon's game data: the default skins are taken from the files downloaded from
  // Mojang, as soon as they are here.
  {
    let skinsTaken = false;
    const takeSkins = async () => {
      if (skinsTaken || !gateReady()) return;
      skinsTaken = true;
      try {
        await harnessIngest(service, { only: "assets/minecraft/textures/entity/player/" });
        profileMountLoose(service);
      } catch (error) {
        skinsTaken = false;
        console.warn("Horizon: default skins cannot be drawn:", error);
      }
    };
    gateOnChange(takeSkins);
    takeSkins();
  }
  ready = true;
  report.launcher = "ready";
  launcher.setLoading(null);
  // ?autoplay=1 starts the game at once, as the page did before the launcher
  // (the smoke tests); ?join=host:port joins that server.
  if (params.get("autoplay") === "1" || params.get("join")) {
    play({ join: params.get("join") ?? undefined });
  }
}
