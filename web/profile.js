// The player's profile: the offline name, skin, arms and cape, edited on the launcher's
// Profile page and handed to the game on every Play (`set_profile`). The game has no
// screen for it. A profile is stored in two places: the small facts in localStorage
// (`horizon.launcher.profile`) and the PNG bytes in IndexedDB (`voltan-profile`).
// With no stored profile the game keeps its default name and skin.
import { skinViewer } from "./skinview.js";
import { accountCapes, accountLoad } from "./account.js";
const PROFILE_KEY = "horizon.launcher.profile";
const PROFILE_DB = "voltan-profile";
const PROFILE_STORE = "blobs";
const PROFILE_CHARACTERS = ["steve", "alex", "ari", "efe", "kai", "makena", "noor", "sunny", "zuri"];
const PROFILE_PNG_MAX = 1024 * 1024;
const PROFILE_PNG_SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
export const PROFILE_NAME_RULE =
  "A name is 1 to 16 characters: letters, digits and symbols, no spaces, accents or emoji.";

// Vanilla's StringUtil.isValidPlayerName (checked in the 26.3 jar): at most 16 chars,
// each one above 32 and below 127; and not empty, as the login sends at least one. This
// is horizon_client::offline_name::is_valid, which set_profile checks again.
export function profileNameError(name) {
  if (name.length === 0) return `Enter a name. ${PROFILE_NAME_RULE}`;
  if (name.length > 16) return `That name is ${name.length} characters. ${PROFILE_NAME_RULE}`;
  for (let i = 0; i < name.length; i += 1) {
    const code = name.charCodeAt(i);
    if (code <= 32 || code >= 127) {
      return code === 32
        ? `A name cannot have a space. ${PROFILE_NAME_RULE}`
        : `A name cannot have “${name[i]}”. ${PROFILE_NAME_RULE}`;
    }
  }
  return null;
}

// Offline names are generated as `Player` and five digits (offline_name::generate).
export function profileGenerateName() {
  return `Player${String(Math.floor(Math.random() * 100000)).padStart(5, "0")}`;
}

// The name the game will join with: the saved profile's, else the generated one it keeps
// in localStorage (`horizon.name`, which persist.rs reads), made now if there is none yet
// so the launcher shows the same name the game then uses.
export function profileGameName() {
  // The signed-in Microsoft account's name always wins: it is not the player's to change here.
  const account = accountLoad();
  if (account) return account.name;
  const saved = profileLoad()?.name;
  if (saved) return saved;
  try {
    const kept = localStorage.getItem("horizon.name");
    if (kept && !profileNameError(kept)) return kept;
    const made = profileGenerateName();
    localStorage.setItem("horizon.name", made);
    return made;
  } catch {
    return profileGenerateName();
  }
}
// ---- PNG checks (launcher/src/skins.rs: read_skin, read_cape) ----------------------
// Returns { bytes, width, height } or throws an Error with the sentence to show.
export function profileCheckPng(bytes, kind) {
  if (bytes.length > PROFILE_PNG_MAX) throw new Error("That picture is over 1 MB.");
  const isPng = PROFILE_PNG_SIGNATURE.every((b, i) => bytes[i] === b);
  if (!isPng || bytes.length < 33) throw new Error("That file is not a PNG picture.");
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const width = view.getUint32(16);
  const height = view.getUint32(20);
  if (kind === "skin" && !(width === 64 && (height === 64 || height === 32))) {
    throw new Error(`A skin is 64×64 (or the older 64×32) pixels; this one is ${width}×${height}.`);
  }
  if (kind === "cape" && !((width === 64 && height === 32) || (width === 22 && height === 17))) {
    throw new Error(`A cape is 64×32 (or the older 22×17) pixels; this one is ${width}×${height}.`);
  }
  return { bytes, width, height };
}

// ---- Storage -------------------------------------------------------------------------
function profileDb() {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(PROFILE_DB, 1);
    request.onupgradeneeded = () => request.result.createObjectStore(PROFILE_STORE, { keyPath: "id" });
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function profileBlobs(work) {
  const db = await profileDb();
  try {
    return await new Promise((resolve, reject) => {
      const transaction = db.transaction(PROFILE_STORE, "readwrite");
      const result = work(transaction.objectStore(PROFILE_STORE));
      transaction.oncomplete = () => resolve(result?.result);
      transaction.onerror = () => reject(transaction.error);
      transaction.onabort = () => reject(transaction.error);
    });
  } finally {
    db.close();
  }
}

// The stored profile's facts, or null before the player saved one.
export function profileLoad() {
  try {
    const stored = JSON.parse(localStorage.getItem(PROFILE_KEY) ?? "null");
    if (!stored || profileNameError(String(stored.name ?? ""))) return null;
    const skin = stored.skin === "custom" || PROFILE_CHARACTERS.includes(stored.skin) ? stored.skin : "steve";
    // The name is the signed-in account's when there is one, whatever an older save or a quick profile holds.
    return { name: accountLoad()?.name ?? stored.name, skin, slim: Boolean(stored.slim), hasCape: Boolean(stored.hasCape) };
  } catch {
    return null;
  }
}

// The PNG bytes kept for the stored profile: { skin, cape } (each a Uint8Array or null).
export async function profilePictures() {
  const out = { skin: null, cape: null };
  try {
    await profileBlobs((store) => {
      for (const id of ["skin", "cape"]) {
        const request = store.get(id);
        request.onsuccess = () => (out[id] = request.result?.bytes ?? null);
      }
    });
  } catch {}
  return out;
}

export async function profileSave(profile, skinBytes, capeBytes) {
  await profileBlobs((store) => {
    for (const [id, bytes] of [["skin", skinBytes], ["cape", capeBytes]]) {
      if (bytes) store.put({ id, bytes });
      else store.delete(id);
    }
  });
  localStorage.setItem(
    PROFILE_KEY,
    JSON.stringify({ name: profile.name, skin: profile.skin, slim: profile.slim, hasCape: Boolean(capeBytes) }),
  );
}

export async function profileForget() {
  localStorage.removeItem(PROFILE_KEY);
  // The game's copies go too: it makes a new name and wears Steve (persist.rs keeps them).
  localStorage.removeItem("horizon.name");
  localStorage.removeItem("horizon.file:/horizon/horizon-player.txt");
  try {
    // Only the saved profile's pictures: the quick profiles keep theirs.
    await profileBlobs((store) => {
      store.delete("skin");
      store.delete("cape");
    });
  } catch {}
}

// Gives the game the stored profile, or tells it there is none (session.js, before
// run_game). A refusal from the game (it checks the pictures again) is thrown.
export async function profileSend(wasm) {
  const stored = profileLoad();
  if (!stored) {
    // No saved look: the game still joins as the signed-in account, wearing Steve.
    const account = accountLoad();
    if (account) wasm.set_profile(account.name, "steve", false, undefined, undefined);
    else wasm.clear_profile();
    return;
  }
  const pictures = await profilePictures();
  const skin = stored.skin === "custom" && pictures.skin ? "custom" : stored.skin === "custom" ? "steve" : stored.skin;
  wasm.set_profile(
    stored.name,
    skin,
    stored.slim,
    skin === "custom" ? pictures.skin : undefined,
    stored.hasCape ? (pictures.cape ?? undefined) : undefined,
  );
}

// ---- Pictures --------------------------------------------------------------------
async function profileImageData(bytes) {
  const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  const context = canvas.getContext("2d");
  context.drawImage(bitmap, 0, 0);
  const data = context.getImageData(0, 0, bitmap.width, bitmap.height);
  bitmap.close();
  return data;
}

// Whether the launcher's own instance has the game's resources (the default skins).
const profileResources = { service: null, ready: false, listeners: [] };

// The launcher's own instance has the default skins: harness.js took them in from the files downloaded from
// Mojang. Whatever waited for the skins (the preview, the Play summary's head) is told now.
export function profileMountLoose(service) {
  profileResources.service = service;
  profileResources.ready = true;
  for (const listener of profileResources.listeners.splice(0)) listener();
}

// The skin's PNG bytes for a look: the picked picture, or the default character's from
// the mounted resources (null until they are mounted).
function profileSkinBytes(look, skinBytes) {
  if (look.skin === "custom") return skinBytes ?? null;
  if (!profileResources.ready) return null;
  const index = Math.max(0, PROFILE_CHARACTERS.indexOf(look.skin));
  return profileResources.service.default_skin_png(index, look.slim);
}

// Object URLs for the 3D viewer, kept by the bytes they were made from.
const profileUrls = new WeakMap();
function profileUrl(bytes) {
  if (!bytes) return null;
  let url = profileUrls.get(bytes);
  if (!url) {
    url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
    profileUrls.set(bytes, url);
  }
  return url;
}
const profilePngSize = (bytes) => {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  return [view.getUint32(16), view.getUint32(20)];
};

// What the 3D viewer wears for a look: { url, slim, legacy, cape, capeSize } or null.
export function profileWear(look, skinBytes, capeBytes) {
  const bytes = profileSkinBytes(look, skinBytes);
  if (!bytes) return null;
  const [, height] = profilePngSize(bytes);
  return {
    url: profileUrl(bytes),
    slim: look.slim,
    legacy: height === 32,
    cape: capeBytes ? profileUrl(capeBytes) : null,
    capeSize: capeBytes ? profilePngSize(capeBytes) : null,
  };
}

// The stored profile as the viewer wears it, once its pictures and the default skins
// can be read: `then(wear)` (null with nothing to show).
export async function profileStoredWear() {
  const look = profileLoad() ?? { skin: "steve", slim: false, hasCape: false };
  const pictures = look.skin === "custom" || look.hasCape ? await profilePictures() : { skin: null, cape: null };
  if (!profileResources.ready && look.skin !== "custom") {
    await new Promise((done) => profileResources.listeners.push(done));
  }
  return profileWear(look, pictures.skin, look.hasCape ? pictures.cape : null);
}

// The face of a skin (the head's front, the hat over it) on an 8x8 canvas, shown large
// and pixelated: the Play summary, and the skin slots on the Profile page.
function profileFace(className = "head") {
  const canvas = document.createElement("canvas");
  canvas.width = 8;
  canvas.height = 8;
  canvas.className = className;
  canvas.setAttribute("aria-hidden", "true");
  return canvas;
}
async function profilePaintFace(canvas, bytes) {
  if (!bytes) return;
  const skin = await profileImageData(bytes);
  const face = new ImageData(8, 8);
  for (let y = 0; y < 8; y += 1) {
    for (let x = 0; x < 8; x += 1) {
      const at = (y * 8 + x) * 4;
      for (const [u, v, under] of [[8, 8, true], [40, 8, false]]) {
        const from = ((v + y) * skin.width + u + x) * 4;
        if (under || skin.data[from + 3] > 0) {
          face.data.set(skin.data.subarray(from, from + 3), at);
          face.data[at + 3] = 255;
        }
      }
    }
  }
  canvas.getContext("2d").putImageData(face, 0, 0);
}

// The head of the stored profile's skin, for the Play page's summary.
export function profileHead(service) {
  const canvas = profileFace();
  const stored = profileLoad();
  const draw = async () => {
    const look = stored ?? { skin: "steve", slim: false };
    const pictures = look.skin === "custom" ? await profilePictures() : null;
    await profilePaintFace(canvas, profileSkinBytes(look, pictures?.skin));
  };
  const start = () => draw().catch(() => {});
  if (!profileResources.ready) profileResources.listeners.push(start);
  start();
  return canvas;
}

// ---- The Profile page ---------------------------------------------------------------
// The player in 3D on the left (drag to turn, drop a PNG on it), the name, the skins as
// inventory slots, the arms, the cape and Save on the right.
// `mount`: the page's element; `ctx`: { toast, ask, h, field, segmented } from the launcher.
const PROFILE_NAMES = { steve: "Steve", alex: "Alex", ari: "Ari", efe: "Efe", kai: "Kai", makena: "Makena", noor: "Noor", sunny: "Sunny", zuri: "Zuri" };

export function profileRenderPage(mount, ctx) {
  const { toast, ask, h, field, segmented } = ctx;
  const stored = profileLoad();
  const draft = {
    name: accountLoad()?.name ?? stored?.name ?? profileGenerateName(),
    skin: stored?.skin === "custom" ? "steve" : (stored?.skin ?? "steve"),
    slim: stored?.slim ?? false,
    source: stored?.skin === "custom" ? "custom" : "default",
    skinBytes: null,
    capeBytes: null,
    saved: Boolean(stored),
    dirty: false,
  };
  const messages = { name: null, skin: null, cape: null, form: null };
  const viewer = skinViewer({ texel: 9, label: "Your player in 3D. Drag, or use the arrow keys, to turn it." });
  const tag = h("span", { class: "nametag", "aria-hidden": "true" });

  const look = () => ({ skin: draft.source === "custom" ? "custom" : draft.skin, slim: draft.slim });
  const redraw = () => {
    viewer.set(profileWear(look(), draft.skinBytes, draft.capeBytes));
    tag.textContent = draft.name || "?";
  };
  const say = (node, text) => {
    node.textContent = text ?? "";
    node.hidden = !text;
  };
  const changed = () => {
    draft.dirty = true;
    bar.hidden = false;
  };

  // A picked or dropped PNG: checked as the game will, then worn.
  const take = async (kind, file) => {
    if (!file) return;
    try {
      const checked = profileCheckPng(new Uint8Array(await file.arrayBuffer()), kind);
      if (kind === "skin") {
        draft.skinBytes = checked.bytes;
        draft.source = "custom";
      } else draft.capeBytes = checked.bytes;
      messages[kind] = null;
      changed();
    } catch (error) {
      messages[kind] = error.message;
    }
    render();
  };

  // ---- the stage: the player, its name tag, the motion and the drop target
  const walk = h("button", {
    type: "button",
    class: "button small",
    "aria-pressed": "false",
    onclick: () => {
      const on = walk.getAttribute("aria-pressed") !== "true";
      walk.setAttribute("aria-pressed", String(on));
      walk.textContent = on ? "Stand" : "Walk";
      viewer.setMotion(on ? "walk" : "idle");
    },
  }, "Walk");
  const front = h("button", { type: "button", class: "button small", onclick: () => viewer.turnTo(0) }, "Front");
  const backView = h("button", { type: "button", class: "button small", onclick: () => viewer.turnTo(180) }, "Back");
  const stage = h(
    "div",
    { class: "stage panel" },
    h("div", { class: "stage-view" }, tag, viewer.el),
    h("div", { class: "stage-tools", role: "group", "aria-label": "Preview" }, front, backView, walk),
    h("p", { class: "hint stage-hint" }, "Drag to turn. Drop a skin PNG here."),
  );
  stage.addEventListener("dragover", (e) => (e.preventDefault(), stage.classList.add("over")));
  stage.addEventListener("dragleave", () => stage.classList.remove("over"));
  stage.addEventListener("drop", (e) => {
    e.preventDefault();
    stage.classList.remove("over");
    take("skin", e.dataTransfer.files?.[0]);
  });

  const status = h("span", { class: "unsaved-text" });
  const bar = h("div", { class: "save-overlay", role: "region", "aria-label": "Unsaved changes", hidden: true });
  const form = h("div", { class: "profile-form" });

  const render = () => {
    const active = mount.contains(document.activeElement) ? document.activeElement : null;
    const again = active?.getAttribute("aria-label") ? `[aria-label="${active.getAttribute("aria-label")}"]` : null;
    const note = (id, key) => {
      const node = h("p", { class: "hint error", id, role: "alert", hidden: true });
      say(node, messages[key]);
      return node;
    };
    const account = accountLoad();
    // The capes this Minecraft account owns, to pick one (or none). They come from the account itself.
    const capeChoices = () => {
      const own = account ? accountCapes(account.name) : [];
      if (!own.length) return h("p", { class: "hint" }, "This account has no capes.");
      const pick = (bytes) => {
        draft.capeBytes = bytes;
        changed();
        render();
      };
      const current = draft.capeBytes ? own.find((c) => c.png === bytesToBase64(draft.capeBytes))?.id ?? null : null;
      return h(
        "div",
        { class: "slots", role: "radiogroup", "aria-label": "Cape" },
        h("button", { type: "button", class: "slot", role: "radio", "aria-checked": String(!draft.capeBytes), onclick: () => pick(null) }, "None"),
        own.map((c) =>
          h("button", { type: "button", class: "slot", role: "radio", "aria-checked": String(current === c.id), onclick: () => pick(base64ToBytes(c.png)) }, c.alias || "Cape"),
        ),
      );
    };
    const skinError = note("profile-skin-error", "skin");
    const capeError = note("profile-cape-error", "cape");
    const formError = h("p", { class: "banner error", role: "alert", hidden: true });
    say(formError, messages.form);

    // The skins as inventory slots: the nine characters, then your own picture.
    const skinFile = h("input", { type: "file", accept: "image/png", class: "visually-hidden", id: "profile-skin-file", "aria-describedby": "profile-skin-error" });
    skinFile.addEventListener("change", () => {
      const file = skinFile.files?.[0];
      skinFile.value = "";
      take("skin", file);
    });
    const slots = h("div", { class: "slots", role: "radiogroup", "aria-label": "Skin" });
    for (const id of PROFILE_CHARACTERS) {
      const face = profileFace("slot-face");
      const paint = () => profilePaintFace(face, profileSkinBytes({ skin: id, slim: id === "alex" })).catch(() => {});
      if (profileResources.ready) paint();
      else profileResources.listeners.push(paint);
      const chosen = draft.source === "default" && draft.skin === id;
      slots.append(
        h(
          "button",
          {
            type: "button",
            class: "slot",
            role: "radio",
            "aria-checked": String(chosen),
            "aria-label": PROFILE_NAMES[id],
            tabindex: chosen || (draft.source === "custom" && id === "steve") ? 0 : -1,
            onclick: () => {
              draft.source = "default";
              draft.skin = id;
              // Alex is the one character slim by default.
              draft.slim = id === "alex";
              messages.skin = null;
              changed();
              render();
            },
          },
          face,
          h("span", { class: "slot-name" }, PROFILE_NAMES[id]),
        ),
      );
    }
    const ownFace = profileFace("slot-face");
    if (draft.skinBytes) profilePaintFace(ownFace, draft.skinBytes).catch(() => {});
    const own = h(
      "button",
      {
        type: "button",
        class: `slot own${draft.skinBytes ? "" : " empty"}`,
        role: "radio",
        "aria-checked": String(draft.source === "custom"),
        "aria-label": draft.skinBytes ? "Your skin" : "Upload a skin",
        tabindex: draft.source === "custom" ? 0 : -1,
        onclick: () => {
          if (draft.skinBytes && draft.source !== "custom") {
            draft.source = "custom";
            changed();
            render();
          } else skinFile.click();
        },
      },
      draft.skinBytes ? ownFace : h("span", { class: "slot-plus", "aria-hidden": "true" }, "+"),
      h("span", { class: "slot-name" }, draft.skinBytes ? "Yours" : "Upload"),
    );
    slots.append(own);
    // Arrow keys move between slots, as in a radio group.
    slots.addEventListener("keydown", (e) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      const all = [...slots.querySelectorAll(".slot")];
      const at = all.indexOf(document.activeElement);
      all[(at + step + all.length) % all.length]?.focus();
    });


    const save = h("button", { type: "button", class: "button primary", onclick: () => doSave() }, "Save profile");
    const reset = draft.saved ? h("button", { type: "button", class: "button ghost", onclick: () => doReset() }, "Reset profile") : null;
    // The Save bar floats over the page, and only once something was edited.
    status.textContent = "You have unsaved changes.";
    status.className = "unsaved-text";
    bar.hidden = !draft.dirty;
    bar.replaceChildren(status, save);
    if (!bar.isConnected) (document.getElementById("launcher") ?? document.body).append(bar);

    form.replaceChildren(
      formError,
      h(
        "section",
        { class: "panel" },
        h("h2", {}, "Skin"),
        slots,
        skinFile,
        h("p", { class: "hint" }, draft.source === "custom" ? "Your own picture: 64×64 or 64×32 pixels, up to 1 MB." : "Or upload your own 64×64 PNG, or drop it on your player."),
        skinError,
        h(
          "div",
          { class: "field" },
          h("span", { class: "label" }, "Arms"),
          segmented("Arms", [["wide", "Wide"], ["slim", "Slim"]], draft.slim ? "slim" : "wide", (key) => {
            draft.slim = key === "slim";
            changed();
            redraw();
          }),
        ),
      ),
      h(
        "section",
        { class: "panel" },
        h("h2", {}, "Cape"),
        capeChoices(),
        capeError,
      ),
      reset ? h("div", { class: "row-actions" }, reset) : null,
    );
    redraw();
    if (again) mount.querySelector(again)?.focus();
  };

  const doSave = async () => {
    messages.form = null;
    if (draft.source === "custom" && !draft.skinBytes) {
      messages.skin = "Upload a skin picture, or pick a character.";
      render();
      mount.querySelector(".slot.own")?.focus?.();
      return;
    }
    try {
      // The name is the signed-in account's; signed out, the look is kept under a generated one.
      const name = accountLoad()?.name ?? (draft.name || profileGenerateName());
      await profileSave(
        { name, skin: draft.source === "custom" ? "custom" : draft.skin, slim: draft.slim },
        draft.source === "custom" ? draft.skinBytes : null,
        draft.capeBytes,
      );
      draft.saved = true;
      draft.dirty = false;
      messages.skin = null;
      render();
      toast("Profile saved. You wear it the next time you press Play.");
    } catch (error) {
      messages.form = `The profile could not be saved: ${error?.message ?? error}`;
      render();
    }
  };

  const doReset = async () => {
    if (!(await ask("Remove your saved profile? The game will use a generated name and Steve.", "Reset"))) return;
    await profileForget();
    Object.assign(draft, { name: accountLoad()?.name ?? profileGenerateName(), skin: "steve", slim: false, source: "default", skinBytes: null, capeBytes: null, saved: false, dirty: false });
    Object.assign(messages, { name: null, skin: null, cape: null, form: null });
    render();
    toast("Profile reset.");
  };

  mount.replaceChildren(h("div", { class: "profile-grid" }, stage, form));
  render();
  if (!profileResources.ready) {
    profileResources.listeners.push(() => {
      if (mount.isConnected) redraw();
    });
  }
  // The saved pictures come from IndexedDB.
  if (stored) {
    profilePictures().then((pictures) => {
      draft.skinBytes = pictures.skin;
      draft.capeBytes = stored.hasCape ? pictures.cape : null;
      if (draft.source === "custom" && !draft.skinBytes) draft.source = "default";
      if (mount.isConnected) render();
    });
  }
}

// ---- Quick profiles ------------------------------------------------------------------
// Named copies of the saved profile (name, skin, arms, cape) to switch between in one
// press. The facts are in localStorage; each one's PNGs sit in the same IndexedDB as the
// profile's, under `qskin:<id>` and `qcape:<id>`.
const QUICK_KEY = "horizon.launcher.quickprofiles";
const QUICK_MAX = 12;

export function profileQuickList() {
  try {
    const list = JSON.parse(localStorage.getItem(QUICK_KEY) ?? "[]");
    if (!Array.isArray(list)) return [];
    return list
      .filter((q) => q && typeof q.id === "string" && typeof q.name === "string" && !profileNameError(q.name))
      .map((q) => ({
        id: q.id,
        label: String(q.label || q.name).slice(0, 32),
        name: q.name,
        skin: q.skin === "custom" || PROFILE_CHARACTERS.includes(q.skin) ? q.skin : "steve",
        slim: Boolean(q.slim),
        hasCape: Boolean(q.hasCape),
      }));
  } catch {
    return [];
  }
}

// Keeps the saved profile under `label` (the same label again replaces it). Returns an
// error text, or null.
export async function profileQuickSave(label) {
  const stored = profileLoad();
  if (!stored) return "Save your profile first, then keep it as a quick profile.";
  const clean = String(label).trim().slice(0, 32) || stored.name;
  const list = profileQuickList();
  const known = list.find((q) => q.label.toLowerCase() === clean.toLowerCase());
  if (!known && list.length >= QUICK_MAX) return `You can keep up to ${QUICK_MAX} quick profiles.`;
  const id = known?.id ?? `q${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  const pictures = await profilePictures();
  await profileBlobs((store) => {
    for (const [kind, bytes] of [["qskin", pictures.skin], ["qcape", stored.hasCape ? pictures.cape : null]]) {
      if (bytes) store.put({ id: `${kind}:${id}`, bytes });
      else store.delete(`${kind}:${id}`);
    }
  });
  const entry = { id, label: clean, name: stored.name, skin: stored.skin, slim: stored.slim, hasCape: stored.hasCape && Boolean(pictures.cape) };
  localStorage.setItem(QUICK_KEY, JSON.stringify(known ? list.map((q) => (q.id === id ? entry : q)) : [...list, entry]));
  return null;
}

// Makes the quick profile the saved profile. Returns an error text, or null.
export async function profileQuickUse(id) {
  const quick = profileQuickList().find((q) => q.id === id);
  if (!quick) return "That quick profile is gone.";
  const out = { skin: null, cape: null };
  await profileBlobs((store) => {
    for (const kind of ["skin", "cape"]) {
      const request = store.get(`q${kind}:${id}`);
      request.onsuccess = () => (out[kind] = request.result?.bytes ?? null);
    }
  });
  const custom = quick.skin === "custom" && out.skin;
  await profileSave(
    { name: quick.name, skin: quick.skin === "custom" && !custom ? "steve" : quick.skin, slim: quick.slim },
    custom ? out.skin : null,
    quick.hasCape ? out.cape : null,
  );
  return null;
}

export async function profileQuickRemove(id) {
  localStorage.setItem(QUICK_KEY, JSON.stringify(profileQuickList().filter((q) => q.id !== id)));
  try {
    await profileBlobs((store) => {
      store.delete(`qskin:${id}`);
      store.delete(`qcape:${id}`);
    });
  } catch {}
}

function bytesToBase64(bytes) {
  let text = "";
  for (const b of bytes) text += String.fromCharCode(b);
  return btoa(text);
}
function base64ToBytes(text) {
  return Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
}
