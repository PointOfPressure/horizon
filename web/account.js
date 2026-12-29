// The accounts. A real sign-in (web/msauth.js) ends in the answer of the ownership check: name, UUID, owned. That
// answer lives in this page's memory only (`accountOwnedNow`): nothing in localStorage or IndexedDB can say "owned", so
// editing them unlocks nothing, and every visit proves ownership again before Mojang is asked for a file. Only
// the names are remembered on the device (for the profile and the look). No token is kept anywhere.
//
// The PREVIEW sign-in (a typed name; no Microsoft or Mojang service is contacted) is for a developer's own
// machine: it counts only on localhost and only while the page has no Microsoft client ID.
//
// Several accounts can be kept; one is the active one (the one Play uses).
import { msauthConfigured } from "./msauth.js";
const ACCOUNTS_KEY = "horizon.accounts";
const OLD_ACCOUNT_KEY = "horizon.account";
const ACCOUNT_NAME = /^[A-Za-z0-9_]{3,16}$/;

function accountsRead() {
  try {
    const value = JSON.parse(localStorage.getItem(ACCOUNTS_KEY) ?? "null");
    if (value && Array.isArray(value.list)) {
      const list = [...new Set(value.list.map((a) => String(a?.name)).filter((n) => ACCOUNT_NAME.test(n)))];
      return { list, active: list.includes(value.active) ? value.active : (list[0] ?? null) };
    }
    // The single account of an earlier version moves into the list.
    const old = JSON.parse(localStorage.getItem(OLD_ACCOUNT_KEY) ?? "null");
    if (old && ACCOUNT_NAME.test(String(old.name))) return { list: [old.name], active: old.name };
  } catch {}
  return { list: [], active: null };
}
function accountsWrite({ list, active }) {
  localStorage.setItem(ACCOUNTS_KEY, JSON.stringify({ list: list.map((name) => ({ name })), active }));
  localStorage.removeItem(OLD_ACCOUNT_KEY);
}

// The accounts whose ownership Mojang confirmed since this page was opened: name -> UUID. Memory only.
const accountOwnedNow = new Map();
const ACCOUNT_LOCAL_HOSTS = ["localhost", "127.0.0.1", "[::1]"];

// The active account, `{ name, preview, owned, uuid }`, or null. `owned` is true only after a real sign-in on
// this page load found that the Microsoft account owns Minecraft: Java Edition.
export function accountLoad() {
  const { active } = accountsRead();
  if (!active) return null;
  return accountOwnedNow.has(active) ? { name: active, preview: false, owned: true, uuid: accountOwnedNow.get(active) } : { name: active, preview: true, owned: false };
}

// Keeps the outcome of a real sign-in (msauthOwnership) and makes it the active account. Throws when the account
// does not own the game: nothing is kept then.
export function accountSignInOwned({ name, uuid, owned }) {
  if (!owned || !ACCOUNT_NAME.test(String(name ?? ""))) throw new Error("This Microsoft account does not own Minecraft: Java Edition.");
  const state = accountsRead();
  if (!state.list.includes(name)) state.list.push(name);
  accountsWrite({ list: state.list, active: name });
  accountOwnedNow.set(name, uuid);
  return accountLoad();
}

// Whether this page may ask Mojang for the game's files, and hand them to the game, for the active account: it
// was found to own the game on this page load. The one exception is the preview on a developer's own machine
// (localhost, and no Microsoft client ID on the page).
export function accountMayDownload(host = globalThis.location?.hostname ?? "", configured = msauthConfigured()) {
  const account = accountLoad();
  if (!account) return false;
  return account.owned || (!configured && ACCOUNT_LOCAL_HOSTS.includes(host));
}
// The same question for the preview alone: is a typed name enough here?
export function accountPreviewAllowed(host = globalThis.location?.hostname ?? "", configured = msauthConfigured()) {
  return !configured && ACCOUNT_LOCAL_HOSTS.includes(host);
}

// Every kept account, the active one marked: [{ name, active, preview }].
export function accountList() {
  const { list, active } = accountsRead();
  return list.map((name) => ({ name, active: name === active, preview: true }));
}

// Why `name` cannot be used, or "" when it can. The rule is Minecraft's own: 3 to 16 letters, digits, underscores.
export function accountNameError(name) {
  return ACCOUNT_NAME.test(String(name ?? "").trim()) ? "" : "Use 3 to 16 letters, digits or underscores.";
}

// Preview only: remembers the name and makes it the active account. Returns the account.
export function accountSignIn(name) {
  const trimmed = String(name ?? "").trim();
  const problem = accountNameError(trimmed);
  if (problem) throw new Error(problem);
  const state = accountsRead();
  if (!state.list.includes(trimmed)) state.list.push(trimmed);
  accountsWrite({ list: state.list, active: trimmed });
  return { name: trimmed, preview: true };
}

// Makes a kept account the active one. Returns whether it exists.
export function accountSwitch(name) {
  const state = accountsRead();
  if (!state.list.includes(name)) return false;
  accountsWrite({ list: state.list, active: name });
  return true;
}

// Forgets one account (the active one passes to the first that is left).
export function accountRemove(name) {
  accountOwnedNow.delete(name);
  const state = accountsRead();
  const list = state.list.filter((n) => n !== name);
  accountsWrite({ list, active: state.active === name ? (list[0] ?? null) : state.active });
}

// Forgets the active account.
export function accountSignOut() {
  const { active } = accountsRead();
  if (active) accountRemove(active);
}

// The capes the account owns, from its Minecraft profile: [{ id, alias, png }] (png is base64). The preview
// sign-in has no Minecraft profile to read, so it has none; the real sign-in fills them in.
export function accountCapes(name) {
  try {
    const all = JSON.parse(localStorage.getItem("horizon.account.capes") ?? "{}");
    const list = all?.[name];
    return Array.isArray(list) ? list.filter((c) => c && typeof c.id === "string" && typeof c.png === "string") : [];
  } catch {
    return [];
  }
}
