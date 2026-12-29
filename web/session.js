// One Play: a fresh canvas and a freshly instantiated game, from the launcher's
// profile, server and packs, and its end. Quitting (the title screen's Quit Game, or
// the page asking) makes the game save, close its connection, stop its event loop and
// call `window.horizonQuit(reason)`; the page then removes the canvas, drops the
// instance and shows the launcher again. Nothing reloads, and nothing of the game is
// reused: the next Play starts a new instance from the compiled module.
import { packGameId, packPath, packsAll, packsSetSink } from "./uploads.js";
import { worldsAttach } from "./worlds.js";
import { profileSend } from "./profile.js";
import { keepCompiledMods, prepareMods } from "./mods.js";
import { buildsLoad } from "./builds.js";
import { builtinRead, modsOnIds } from "./mods-builtin.js";
import { nativeIs, nativeLookup, nativeMissingText } from "./native.js";
import { relayChosen } from "./relays.js";
import { pluginsAttach } from "./plugins.js";
import { harnessIngest } from "./harness.js";
import { soundGamePath, soundsEnsure, soundsMount, soundsSetSink, soundsWanted } from "./sounds.js";
import { langsEnsure, langsMount, langsSetSink } from "./langs.js";
import { settingsApplyRenderer, settingsIsWebgl, settingsRememberBackend, UNSUPPORTED_TEXT } from "./settings.js";
import { touchEffective, touchStart } from "./touch.js";
// A pointer move is handed to the game as one event, not one for each sample the browser
// coalesced into it (its movementX/Y are already their sum). A frame that took seconds (a
// world loading) comes with thousands of samples; winit queues an event for each and takes
// them off the queue by recursion, which overflows the stack. The error is swallowed by the
// task it runs in, the event loop stays locked, the game freezes and the queue grows until
// its memory runs out.
if (globalThis.PointerEvent?.prototype.getCoalescedEvents) {
  PointerEvent.prototype.getCoalescedEvents = function () {
    return [this];
  };
}

let sessionActive = null;
export function sessionRunning() {
  return sessionActive !== null;
}

// A reload, a closed tab or a typed address ends the Play where it stands, with whatever
// the game has not saved yet: while one runs the browser asks first (`beforeunload`), in
// its own words, which a page cannot change. The launcher goes away without asking.
function closeWarning(on) {
  if (on) window.addEventListener("beforeunload", warnBeforeClose);
  else window.removeEventListener("beforeunload", warnBeforeClose);
}

function warnBeforeClose(event) {
  // Only says the page would rather stay; the dialog is the browser's.
  event.preventDefault();
  event.returnValue = "";
  return "";
}

// While playing in full screen, Chromium can hand the page the browser's own shortcuts: without
// this, Ctrl+W (sprinting forward) closes the tab. Escape then leaves full screen only when held.
// Other browsers have no Keyboard Lock and keep their shortcuts.
function keyboardHold() {
  if (document.fullscreenElement) navigator.keyboard?.lock?.().catch(() => {});
  else navigator.keyboard?.unlock?.();
}

function keyboardRelease() {
  document.removeEventListener("fullscreenchange", keyboardHold);
  navigator.keyboard?.unlock?.();
}

// The game's own screens change the language, the resource packs and the mods too, and it
// keeps those choices in its folder. The launcher's choice goes in only when it changed since
// the last Play, or it would undo them.
const SENT_KEY = "horizon.selectionSent";
function selectionSend(wasm, selection) {
  let sent = {};
  try {
    sent = JSON.parse(localStorage.getItem(SENT_KEY) ?? "{}") ?? {};
  } catch {}
  const changed = {};
  for (const [key, value] of Object.entries(selection)) {
    // With built-in mods the launcher owns the whole mod list, and the game replaces it.
    const owned = selection.nativeMods && (key === "mods" || key === "nativeMods");
    if (owned || sent[key] !== JSON.stringify(value)) changed[key] = value;
    sent[key] = JSON.stringify(value);
  }
  wasm.set_pack_selection(JSON.stringify(changed));
  try {
    localStorage.setItem(SENT_KEY, JSON.stringify(sent));
  } catch {}
}

// `ctx`: makeInstance(), resources (the .hwp bytes), settings, join (a server address
// or undefined), version (the release the server runs, "" or undefined for Auto), relay (override or undefined), report (window.horizonBoot), root (the
// element that gets the canvas), onStart(), onEnd(reason, error).
export async function sessionStart(ctx) {
  if (sessionActive) return;
  const session = { done: false, raf: 0, canvas: null, wasm: null, client: null, touch: null, stopWorlds: null };
  sessionActive = session;
  ctx.onStart();
  closeWarning(true);
  document.addEventListener("fullscreenchange", keyboardHold);
  keyboardHold();
  try {
    // Native mods are built into the game: with some turned on, the game is the build made for
    // exactly those mods (native.js), not the plain one.
    const natives = (await packsAll()).filter((p) => p.kind === "mod" && p.enabled && nativeIs(p));
    let build = null;
    const pageHasMods = Boolean(document.getElementById("builtin-mods"));
    if (natives.length) {
      const found = await nativeLookup(natives, ctx.settings.nativeBuilds);
      if (found.build) {
        build = found.build;
        console.info(`Horizon: playing the build with native mods ${build.mods.map((m) => m.id).join(", ")} (${build.key})`);
      } else if (pageHasMods) {
        // No game for exactly the mods that are on, but this page's own game has every mod in it.
        console.info(`Horizon: no build for the mods that are on (${found.key}); playing this page's game, which has them built in`);
      } else {
        throw new Error(nativeMissingText(found));
      }
    } else if (pageHasMods) {
      // This page's own game has the mods compiled in (web/build-single.py --game-dir): nothing to fetch.
      console.info("Horizon: playing this page's game, which has the mods built in");
    }
    let wasm = await ctx.makeInstance(build ? (build.local ? { local: await buildsLoad(build.key) } : { pkg: build.pkg }) : undefined);
    // A game built before it could play from the Mojang download (loads_mojang_download) cannot start here.
    // The built-in mods are a default, so fall back to the plain game; mods the player turned on are a choice,
    // so say why instead.
    if (build && typeof wasm.loads_mojang_download !== "function") {
      if (natives.length) {
        throw new Error("The game built for these native mods is too old to play from your Mojang download. It has to be built again; until then, turn the native mods off on the Packs page.");
      }
      console.warn(`Horizon: the built-in mods' game (${build.key}) is too old for the Mojang download; playing the plain game`);
      wasm = await ctx.makeInstance(undefined);
    }
    session.wasm = wasm;
    settingsApplyRenderer(ctx.settings.renderer);
    wasm.set_proxy(relayChosen(ctx.relay));
    // Servers on older releases: translated by the game when this is on and the server's release is one it can.
    // Plugins: JavaScript that listens to the game's hooks. Development: ?plugin=<a plugin folder on this site, ending in "/">.
    await pluginsAttach(wasm, new URLSearchParams(location.search).getAll("plugin"));
    wasm.set_older_servers?.(Boolean(ctx.settings.olderServers));
    wasm.set_server_version?.(ctx.version ?? "");
    // Touch controls: the boot flag goes in before the game loads; the overlay itself
    // is made below, once the canvas exists, and answers later changes live.
    wasm.set_touch(touchEffective(ctx.settings.touch), ctx.settings.touchScale);
    // `?spikes=MS`: the spans of every frame slower than MS go to the console.
    const spikes = new URLSearchParams(location.search).get("spikes");
    wasm.set_spikes?.(spikes === null ? -1 : Number(spikes) || 0);
    // The launcher's profile (name, skin, arms, cape) goes in on every Play; the game
    // has no screen to change it.
    await profileSend(wasm);
    // Mojang's files come from the player's own download from Mojang (harness.js), every Play: they go into the
    // game's folder as they are, with the regroupings the game reads made from them. `ctx.resources` is only
    // Horizon's game data package, which run_game mounts beside them.
    {
      const status = document.getElementById("status");
      const say = (text) => {
        if (!status) return;
        status.textContent = text;
        status.hidden = text === "";
      };
      say("Loading the game's files…");
      try {
        const taken = await harnessIngest(wasm, {
          base: ctx.settings.soundBase || undefined,
          onProgress: (done, total) => say(`Loading the game's files… ${done} of ${total}`),
        });
        console.info(`Horizon: ${taken.files} game files taken in from Mojang's download`);
      } finally {
        say("");
      }
    }
    // The packs go in their folders before the game loads: a pack named in
    // options.txt must be there.
    const packs = await packsAll();
    for (const pack of packs) if (!(pack.kind === "mod" && nativeIs(pack))) wasm.add_uploaded_file(packPath(pack), pack.bytes);
    const webgl = settingsIsWebgl(ctx.settings.renderer, null);
    // What the launcher's Play page expected (and warned about) before this Play.
    const predictedWebgl = webgl;
    const on = (kind) => packs.filter((p) => p.kind === kind && p.enabled);
    const selection = {
      resourcePacks: on("resource").map(packGameId),
      mods: on("mod").filter((p) => !nativeIs(p)).map((p) => p.meta?.id).filter(Boolean),
      lang: ctx.settings.lang,
    };
    // This page's game has the mods built in: the launcher chooses which are on (all start off).
    const own = !build && builtinRead();
    if (own) selection.nativeMods = modsOnIds(ctx.settings, own);
    // Shader packs need WebGPU: a stored choice is kept but not sent on WebGL.
    if (!webgl) selection.shader = on("shader")[0]?.file ?? "";
    selectionSend(wasm, selection);
    packsSetSink((path, bytes) => wasm.add_uploaded_file(path, bytes));
    // The sounds the launcher has downloaded go in beside the package's files; ones still
    // arriving are handed over as they come.
    await soundsMount(wasm, ctx.settings);
    globalThis.horizonWantSound = soundsWanted(wasm);
    // Music that arrives now waits for the next Play: its bytes stay out of the game's memory.
    soundsSetSink((path, bytes) => {
      if (!path.startsWith("music/") && !path.startsWith("records/")) wasm.add_uploaded_file(soundGamePath(path), bytes);
    });
    // A download the launcher had not finished goes on while the game runs.
    soundsEnsure(ctx.settings);
    // Languages the package does not carry, fetched by the launcher (langs.js).
    await langsMount(wasm);
    langsSetSink((path, bytes) => wasm.add_uploaded_file(path, bytes));
    langsEnsure(ctx.settings);
    // Mod code: the enabled .hmod files go to the game's mod runtime (every package
    // given is turned on), with their kept bytecode when there is some.
    // Native mods are in the game already (the build above), so only .hmod mods without native code
    // go to the mod runtime.
    const enabledMods = on("mod").filter((p) => !nativeIs(p)).map((p) => ({ name: p.file, bytes: p.bytes }));
    if (enabledMods.length) await prepareMods(wasm, enabledMods);
    // Saved worlds go into the game's filesystem before it opens one, and keep
    // being written back as the game changes them.
    session.stopWorlds = await worldsAttach(wasm);
    const canvas = document.createElement("canvas");
    canvas.id = "horizon";
    canvas.tabIndex = 0;
    canvas.setAttribute("aria-label", "Web Horizon game");
    ctx.root.append(canvas);
    session.canvas = canvas;
    // ?debug=1: the player and the input state as JSON, for the browser tests.
    if (new URLSearchParams(location.search).get("debug") === "1") window.horizonDebug = () => wasm.debug_state();
    window.horizonQuit = (reason) => sessionEnd(session, ctx, reason === "error" ? "error" : "quit");
    // A panic aborts the game's WebAssembly instance: its state never turns to "error", and the
    // page would stay on a black canvas. The abort reaches the window as an uncaught RuntimeError,
    // and the game's panic hook has left its message in `horizonPanic` (console.rs).
    delete window.horizonPanic;
    const crashed = (event) => {
      const cause = event.error ?? event.reason;
      // The game asks for the pointer outside a click too (after closing a screen), and the
      // browser may refuse with a rejected promise; the next click asks again (game_app.rs).
      if (cause?.name === "NotAllowedError" && /pointer lock/i.test(cause.message)) event.preventDefault();
      if (!window.horizonPanic && !(cause instanceof WebAssembly.RuntimeError)) return;
      const text = String(window.horizonPanic ?? cause.message).split("\n").map((l) => l.trim()).filter(Boolean).join(" ");
      sessionEnd(session, ctx, "error", `the game crashed: ${text.length > 500 ? text.slice(0, 499) + "…" : text}`);
    };
    addEventListener("error", crashed);
    addEventListener("unhandledrejection", crashed);
    session.stopCrashWatch = () => {
      removeEventListener("error", crashed);
      removeEventListener("unhandledrejection", crashed);
    };
    const client = wasm.run_game("horizon", ctx.resources, ctx.join);
    session.client = client;
    session.touch = touchStart({ wasm, canvas, root: ctx.root, settings: ctx.settings });
    window.horizonClient = client;
    const poll = () => {
      if (session.done) return;
      const report = ctx.report;
      report.state = client.state;
      report.adapter = client.adapter;
      report.backend = client.backend;
      if (client.state === "running" && !session.backendSeen && report.backend) {
        session.backendSeen = true;
        // Once per Play: the write is a synchronous localStorage call, and doing it
        // on every frame held the page's thread.
        settingsRememberBackend(report.backend);
        // Auto landed on WebGL and the launcher did not see it coming (the browser
        // offers WebGPU but cannot open it): say so over the game, for a while. Next
        // time the launcher's Play page says it before Play.
        if (ctx.settings.renderer === "auto" && /webgl/i.test(report.backend) && !predictedWebgl) {
          const note = document.createElement("div");
          note.className = "game-warning";
          note.setAttribute("role", "alert");
          note.textContent = UNSUPPORTED_TEXT;
          ctx.root.append(note);
          session.warning = note;
          setTimeout(() => note.remove(), 10000);
        }
      }
      report.resources = client.resources;
      report.frames = client.frames;
      if (client.state === "error") {
        sessionEnd(session, ctx, "error", client.error);
        return;
      }
      session.touch?.frame();
      if (client.state === "running" && !session.kept) {
        session.kept = true;
        if (enabledMods.length) keepCompiledMods(wasm).catch(() => {});
      }
      ctx.onFrame?.(client);
      session.raf = requestAnimationFrame(poll);
    };
    session.raf = requestAnimationFrame(poll);
  } catch (error) {
    sessionEnd(session, ctx, "error", error?.message ?? String(error));
  }
}
// Asks the running game to end, as Quit Game does.
export function sessionQuit() {
  sessionActive?.client?.quit();
}
function sessionEnd(session, ctx, reason, error) {
  if (session.done) return;
  session.done = true;
  // The game calls this from inside its own event loop: leave that first.
  setTimeout(async () => {
    cancelAnimationFrame(session.raf);
    // Flush the world one last time (the game saved it before quitting) and
    // stop watching for changes, before the instance is dropped.
    if (session.stopWorlds) {
      try {
        await session.stopWorlds();
      } catch (error) {
        console.warn("Horizon: a world may not be fully saved", error);
      }
      session.stopWorlds = null;
    }
    // The touch overlay goes first: its listeners, timers and elements.
    session.touch?.stop();
    session.touch = null;
    session.warning?.remove();
    // On an error the loop may still run: ask it to stop, then drop it.
    if (reason === "error") {
      try {
        session.client?.quit();
      } catch {}
    }
    session.stopCrashWatch?.();
    session.stopCrashWatch = null;
    delete window.horizonQuit;
    delete window.horizonClient;
    delete window.horizonWantSound;
    delete window.horizonDebug;
    packsSetSink(null);
    soundsSetSink(null);
    langsSetSink(null);
    document.exitPointerLock?.();
    if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
    globalThis.horizonCloseAudio?.();
    globalThis.horizonTextInputEnd?.();
    session.canvas?.remove();
    session.canvas = null;
    keyboardRelease();
    session.client = null;
    session.wasm = null;
    sessionActive = null;
    closeWarning(false);
    ctx.report.state = "launcher";
    ctx.report.frames = 0;
    // The renderer's own words for this are the desktop's (drivers to install): say what a player can do here.
    const noGraphics = /No Vulkan or OpenGL graphics driver found|webgl2 not available/.test(String(error));
    ctx.onEnd(reason, noGraphics ? "This browser gave the game neither WebGPU nor WebGL 2. Turn on hardware acceleration in the browser's settings, restart it, and close other tabs that use 3D graphics." : error);
  }, 0);
}
