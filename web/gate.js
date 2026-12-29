// Sign-in and getting the game's files from Mojang. gateReady() says whether both are done; gateOnChange()
// reports when that answer changes; gatePrepare() is what Play runs first.
import { accountLoad, accountMayDownload, accountNameError, accountPreviewAllowed, accountSignIn, accountSignInOwned, accountSignOut } from "./account.js";
import { msauthConfigured, msauthSignIn } from "./msauth.js";
import { soundOnChange, soundState, soundsEnsure } from "./sounds.js";
import { langOnChange, langState, langsEnsure } from "./langs.js";
import { harnessAssetsEnsure, harnessCancel, harnessLoadKept, harnessOnChange, harnessRun, harnessState, harnessWhy } from "./harness.js";

const gateListeners = new Set();
let gateKey = "";

// Whether Play may start: an account found to own the game on this page load, and the game's files here.
export function gateReady() {
  return accountMayDownload() && Boolean(harnessState.kept);
}

// Calls `fn` when gateReady() or the download's running flag changes (not on every progress tick).
export function gateOnChange(fn) {
  gateListeners.add(fn);
  return () => gateListeners.delete(fn);
}
export function gateRefresh() {
  gateNotify();
}
let gatePreparing = false;
function gateNotify() {
  // While Play is fetching, the page is not rebuilt: the progress sits on it.
  if (gatePreparing) return false;
  const account = accountLoad();
  const key = `${gateReady()}|${harnessState.running}|${account?.name ?? ""}|${Boolean(account?.owned)}`;
  if (key === gateKey) return false;
  gateKey = key;
  for (const fn of [...gateListeners]) fn();
  return true;
}

function gateMegabytes(bytes) {
  return `${(bytes / 1048576).toFixed(1)} MB`;
}

export function gateSignOut() {
  accountSignOut();
  gateNotify();
}

// What the dialog says while each step of the sign-in runs (msauth.js).
const GATE_STEPS = {
  token: "Microsoft has signed you in…",
  xbox: "Asking Xbox Live…",
  xsts: "Asking Xbox Live for Minecraft's services…",
  minecraft: "Signing in to Minecraft's services…",
  queue: "Lots of people are signing in. Waiting for your turn, keep this page open…",
  owns: "Checking that the account owns Minecraft: Java Edition…",
  profile: "Reading the Minecraft profile…",
};

// The "Sign in with Microsoft" dialog. "Login with Microsoft" asks Microsoft for a code, shows it with the address
// to enter it at (microsoft.com/link), and waits there until the player has signed in; then the account is checked
// for the game and `onDone(account)` runs. A page with no Microsoft client ID on a developer's own machine gets the
// PREVIEW instead: a typed name, no service contacted.
// With `required` the dialog cannot be dismissed (Esc and Cancel are off); launcher.js uses that at page load when
// no account is kept.
export function gateSignInDialog({ h, toast, onDone, required = false }) {
  const input = h("input", { type: "text", autocomplete: "off", spellcheck: false, maxLength: 16, placeholder: "Player name", "aria-label": "Player name" });
  const error = h("p", { class: "hint error", role: "alert", hidden: true });
  const preview = accountPreviewAllowed();
  const loginError = h("p", { class: "hint error", role: "alert", hidden: true });
  let waiting = null;
  const nameStep = h(
    "div",
    { hidden: required || !preview },
    h("p", { class: "hint" }, "Preview: Microsoft sign-in is not connected yet, and nothing is sent anywhere. Enter the name your Minecraft account would have."),
    input,
    error,
    h(
      "div",
      { class: "actions" },
      required ? null : h("button", { type: "button", class: "button", onclick: () => dialog.close("cancel") }, "Cancel"),
      h("button", { type: "submit", class: "button primary" }, "Sign in"),
    ),
  );
  const codeText = h("output", { class: "signin-code", "aria-label": "Your code" });
  const codeLink = h("a", { class: "button primary", target: "_blank", rel: "noopener noreferrer" }, "Open microsoft.com/link");
  const codeStatus = h("p", { class: "hint", role: "status" });
  const codeStep = h(
    "div",
    { hidden: true },
    h("p", { class: "hint" }, "Enter this code at Microsoft and sign in with the account that owns Minecraft: Java Edition. This page goes on by itself when you are done."),
    codeText,
    codeStatus,
    h(
      "div",
      { class: "actions" },
      h("button", { type: "button", class: "button", onclick: () => waiting?.abort() }, "Start over"),
      h("button", { type: "button", class: "button", onclick: () => navigator.clipboard?.writeText(codeText.textContent).then(() => toast("Code copied."), () => {}) }, "Copy code"),
      codeLink,
    ),
  );
  const show = (step) => {
    for (const each of [loginStep, codeStep, nameStep]) each.hidden = each !== step;
  };
  const signIn = async () => {
    const mine = (waiting = new AbortController());
    loginError.hidden = true;
    loginButton.disabled = true;
    try {
      const outcome = await msauthSignIn({
        signal: mine.signal,
        onCode: ({ userCode, verificationUri }) => {
          codeText.textContent = userCode;
          codeLink.href = verificationUri;
          codeStatus.textContent = "Waiting for you to finish at Microsoft…";
          show(codeStep);
        },
        onStep: (step) => (codeStatus.textContent = GATE_STEPS[step] ?? ""),
      });
      const account = accountSignInOwned(outcome);
      gateNotify();
      dialog.close("ok");
      toast(`Signed in as ${account.name}.`);
      onDone?.(account);
    } catch (e) {
      // "Start over" and a closed dialog stop the sign-in: that is not an error to show.
      loginError.textContent = String(e?.message ?? e);
      loginError.hidden = mine.signal.aborted;
      show(loginStep);
    } finally {
      waiting = null;
      loginButton.disabled = false;
    }
  };
  const loginButton = h(
    "button",
    {
      type: "button",
      class: "button primary",
      onclick: () => {
        if (msauthConfigured()) return void signIn();
        if (!preview) {
          loginError.textContent = "Microsoft sign-in is not set up on this site yet.";
          loginError.hidden = false;
          return;
        }
        show(nameStep);
        input.focus();
      },
    },
    "Login with Microsoft",
  );
  const loginStep = h(
    "div",
    { hidden: !required && preview },
    h("p", { class: "hint" }, "Sign in with the Microsoft account that owns Minecraft: Java Edition to use Web Horizon."),
    loginError,
    h("div", { class: "actions" }, required || preview ? null : h("button", { type: "button", class: "button", onclick: () => dialog.close("cancel") }, "Cancel"), loginButton),
  );
  const dialog = h(
    "dialog",
    { class: "dialog", "aria-label": "Sign in with Microsoft" },
    h(
      "form",
      {
        onsubmit: (e) => {
          e.preventDefault();
          if (nameStep.hidden) return;
          const problem = accountNameError(input.value);
          error.textContent = problem;
          error.hidden = !problem;
          if (problem) return;
          const account = accountSignIn(input.value);
          gateNotify();
          dialog.close("ok");
          toast(`Signed in as ${account.name} (preview).`);
          onDone?.(account);
        },
      },
      h("h2", {}, "Sign in with Microsoft"),
      loginStep,
      codeStep,
      nameStep,
    ),
  );
  if (required) dialog.addEventListener("cancel", (e) => e.preventDefault());
  dialog.addEventListener("close", () => (waiting?.abort(), dialog.remove()));
  (document.getElementById("launcher") ?? document.body).append(dialog);
  dialog.showModal();
  if (!required && preview) input.focus();
  return dialog;
}

// Loads what is already kept for `version`; call once at start.
export async function gateStart(version) {
  await harnessLoadKept(version).catch(() => {});
  gateNotify();
}

// What Play does first: sign in if there is no account, then fetch everything the game needs from Mojang
// (the game itself and its asset list, the core sounds, the chosen language) and show each step.
// Resolves true when all of it is here, false when the player cancels or something could not be fetched.
// The progress covers the launcher: over the Play page's picture alone its last steps, the error and the buttons
// were cut off.
export async function gatePrepare({ h, version, settings, toast }) {
  if (!accountMayDownload()) {
    // A dismissed dialog (Esc or Cancel) leaves things as they were.
    await new Promise((resolve) => gateSignInDialog({ h, toast, required: false }).addEventListener("close", resolve));
    if (!accountMayDownload()) return false;
  }
  // What the first minutes need: the core sounds and the chosen language. The rest comes while the game runs
  // (session.js), and a music track the first time it plays (soundsWanted).
  const first = { ...settings, sound: "basic", soundMusic: false };
  const rows = {
    game: h("progress", { max: 1, value: 0, "aria-label": "Game files" }),
    sounds: h("progress", { max: 1, value: 0, "aria-label": "Sounds" }),
    langs: h("progress", { max: 1, value: 0, "aria-label": "Languages" }),
    other: h("progress", { max: 1, value: 0, "aria-label": "Other game assets" }),
  };
  const texts = { game: h("span", { class: "hint" }, "Waiting"), sounds: h("span", { class: "hint" }, "Waiting"), langs: h("span", { class: "hint" }, "Waiting"), other: h("span", { class: "hint" }, "Waiting") };
  const row = (key, title) => h("div", { class: "gate-step" }, h("h3", {}, title), rows[key], texts[key]);
  const error = h("p", { class: "banner error", role: "alert", hidden: true });
  let cancelled = false;
  let again = false;
  const abort = new AbortController();
  const cancelButton = h("button", { type: "button", class: "button", onclick: () => ((cancelled = true), harnessCancel(), abort.abort(), closeOverlay()) }, "Cancel");
  const retryButton = h("button", { type: "button", class: "button primary", hidden: true, onclick: () => ((again = true), closeOverlay()) }, "Try again");
  const dialog = h(
    "div",
    { class: "gate-overlay", role: "group", "aria-label": "Getting the game's data" },
    h("h2", {}, "Getting the game's data from Mojang"),
    h("p", { class: "hint" }, "Nothing of Minecraft ships with Web Horizon. Your browser downloads it from Mojang and keeps it here. The game starts when everything is in."),
    row("game", "Game and asset list"),
    row("sounds", "Sounds"),
    row("langs", "Languages"),
    row("other", "Textures, fonts and packs"),
    error,
    h(
      "div",
      { class: "actions" },
      cancelButton,
      retryButton,
    ),
  );
  let closeResolve = null;
  const closed = new Promise((resolve) => (closeResolve = resolve));
  const closeOverlay = () => {
    dialog.remove();
    closeResolve();
  };
  gatePreparing = true;
  (document.getElementById("launcher") ?? document.body).append(dialog);
  const mb = (n) => `${(n / 1048576).toFixed(1)} MB`;
  const paintGame = () => {
    rows.game.max = harnessState.total || 1;
    rows.game.value = harnessState.kept ? rows.game.max : harnessState.done;
    texts.game.textContent = harnessState.kept && !harnessState.running ? "Done" : harnessState.text ? `${harnessState.text} ${harnessState.total ? `${mb(harnessState.done)} of ${mb(harnessState.total)}` : ""}` : "Waiting";
  };
  const paintSounds = () => {
    rows.sounds.max = soundState.total || 1;
    rows.sounds.value = soundState.done;
    texts.sounds.textContent = soundState.total ? `${soundState.done} of ${soundState.total} sounds (${mb(soundState.bytes)})${soundState.failed ? `, ${soundState.failed} failed` : ""}` : soundState.running ? "Checking what is kept…" : "Waiting";
  };
  const paintLangs = () => {
    rows.langs.max = langState.total || 1;
    rows.langs.value = langState.done;
    texts.langs.textContent = langState.total ? `${langState.done} of ${langState.total} languages${langState.failed ? `, ${langState.failed} failed` : ""}` : langState.running ? "Checking what is kept…" : "Waiting";
  };
  const paintOther = (done, total, bytes) => {
    rows.other.max = total || 1;
    rows.other.value = done;
    texts.other.textContent = total ? `${done} of ${total} files (${mb(bytes)})` : "All kept";
  };
  const stops = [harnessOnChange(paintGame), soundOnChange(paintSounds), langOnChange(paintLangs)];
  const settled = (running, onChange) =>
    new Promise((resolve) => {
      if (!running()) return resolve();
      const stop = onChange(() => {
        if (!running()) (stop(), resolve());
      });
    });
  try {
    if (!harnessState.kept) await harnessRun(version);
    paintGame();
    // A running download from the settings page is waited for, then asked again with everything on.
    await settled(() => soundState.running, soundOnChange);
    await soundsEnsure(first, { signal: abort.signal });
    await settled(() => soundState.running, soundOnChange);
    paintSounds();
    // Not even the list of sounds came: asking for everything else would only fail later.
    const fetchFailed = (why) => new Error(`The game's files could not all be fetched from Mojang (${why}). What did arrive is kept: Try again fetches only the rest.`);
    if (soundState.error && !cancelled) throw fetchFailed(soundState.error);
    await settled(() => langState.running, langOnChange);
    await langsEnsure(first, { signal: abort.signal });
    await settled(() => langState.running, langOnChange);
    paintLangs();
    if (langState.error && !cancelled) throw fetchFailed(langState.error);
    if (cancelled) return false;
    texts.other.textContent = "Checking what is kept…";
    const other = await harnessAssetsEnsure({ base: settings.soundBase || undefined, onProgress: paintOther, signal: abort.signal });
    if (cancelled) return false;
    const failed = other.failed + soundState.failed + langState.failed;
    if (failed) {
      const why = other.why || soundState.why || langState.why;
      throw new Error(`${failed} files could not be fetched from Mojang (${why}). What did arrive is kept: Try again fetches only the rest.`);
    }
    gateNotify();
    return true;
  } catch (e) {
    if (!cancelled) {
      error.textContent = harnessState.error || harnessWhy(e);
      error.hidden = false;
      cancelButton.textContent = "Close";
      retryButton.hidden = false;
      await closed;
    }
  } finally {
    for (const stop of stops) stop();
    dialog.remove();
    gatePreparing = false;
    gateNotify();
  }
  return again ? gatePrepare({ h, version, settings, toast }) : false;
}
