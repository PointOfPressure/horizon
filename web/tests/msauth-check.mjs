#!/usr/bin/env node
// The browser sign-in (web/msauth.js) and the Minecraft-services pass-through (web/mojang-assets-worker.js):
// an account counts as owning the game only when Mojang's entitlements and profile say so, and the pass-through
// forwards only the three calls of that check and the two of the device-code sign-in. No network: Microsoft, Xbox
// and Mojang are stand-ins.
//
//   node web/tests/msauth-check.mjs
import assert from "node:assert/strict";
import { msauthDeviceCode, msauthOwnership, msauthSignIn, msauthWait } from "../msauth.js";
import worker, { microsoftHandle, minecraftApiHandle } from "../mojang-assets-worker.js";

const json = (status, body) => new Response(JSON.stringify(body), { status, headers: { "Content-Type": "application/json" } });
// A stand-in for every service in the chain. `items` are the entitlements, `profile` the profile answer.
function services({ items = [{ name: "product_minecraft" }, { name: "game_minecraft" }], profile = [200, { id: "abc123", name: "Steve_1" }], xsts = [200, null] } = {}) {
  const calls = [];
  const fetcher = async (url, options = {}) => {
    calls.push({ url: String(url), options });
    const u = String(url);
    if (u === "https://user.auth.xboxlive.com/user/authenticate") return json(200, { Token: "XBL", DisplayClaims: { xui: [{ uhs: "UHS" }] } });
    if (u === "https://xsts.auth.xboxlive.com/xsts/authorize") return xsts[1] ? json(xsts[0], xsts[1]) : json(200, { Token: "XSTS", DisplayClaims: { xui: [{ uhs: "UHS" }] } });
    if (u === "/mc-api/authentication/login_with_xbox") return json(200, { access_token: "MC" });
    if (u === "/mc-api/entitlements/mcstore") return json(200, { items });
    if (u === "/mc-api/minecraft/profile") return json(...profile);
    throw new Error("unexpected " + u);
  };
  return { fetcher, calls };
}

// An account that owns the game: name and UUID from the profile, owned.
let s = services();
assert.deepEqual(await msauthOwnership("MS", { fetcher: s.fetcher }), { name: "Steve_1", uuid: "abc123", owned: true });
const login = s.calls.find((c) => c.url.endsWith("login_with_xbox"));
assert.equal(JSON.parse(login.options.body).identityToken, "XBL3.0 x=UHS;XSTS");
assert.equal(s.calls.find((c) => c.url.endsWith("/entitlements/mcstore")).options.headers.Authorization, "Bearer MC");
// Minecraft's services are only reached through this site's pass-through.
assert.ok(s.calls.every((c) => !c.url.startsWith("https://api.minecraftservices.com")));

// A busy sign-in (429) waits for its turn and says so, instead of failing.
{
  let refusals = 2;
  const steps = [];
  const waits = [];
  const busy = async (url, options) => (String(url).endsWith("login_with_xbox") && refusals-- > 0 ? json(429, {}) : s.fetcher(url, options));
  const outcome = await msauthOwnership("MS", { fetcher: busy, onStep: (step) => steps.push(step), sleep: async (ms) => waits.push(ms) });
  assert.equal(outcome.owned, true);
  assert.equal(waits.length, 2);
  assert.ok(waits.every((ms) => ms >= 6000 && ms <= 26000));
  assert.deepEqual(steps, ["xbox", "xsts", "minecraft", "queue", "minecraft", "queue", "minecraft", "owns", "profile"]);
}

// No entitlement, or no Java profile: not owned.
s = services({ items: [] });
assert.equal((await msauthOwnership("MS", { fetcher: s.fetcher })).owned, false);
s = services({ profile: [404, { error: "NOT_FOUND" }] });
assert.equal((await msauthOwnership("MS", { fetcher: s.fetcher })).owned, false);

// XSTS refusals become words.
s = services({ xsts: [401, { XErr: 2148916238 }] });
await assert.rejects(msauthOwnership("MS", { fetcher: s.fetcher }), /child account/);

// ---- the device code (the launcher's flow; the app registration has no redirect address) ----
const ID = "00000000-1111-2222-3333-444444444444";
const TOKEN_URL = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
// A stand-in Microsoft: `answers` are the token endpoint's answers in turn; the rest of the chain as above.
function microsoft(answers, chain = services()) {
  const calls = [];
  const waits = [];
  const fetcher = async (url, options = {}) => {
    const u = String(url);
    if (u === "/ms-api/devicecode") {
      calls.push({ url: u, body: new URLSearchParams(String(options.body)) });
      return json(200, { user_code: "ABCD2345", device_code: "DEVICE", verification_uri: "https://www.microsoft.com/link", interval: 5, expires_in: 900 });
    }
    if (u === TOKEN_URL || u === "/ms-api/token") {
      calls.push({ url: u, body: new URLSearchParams(String(options.body)) });
      const next = answers.shift();
      if (next instanceof Error) throw next;
      return json(...next);
    }
    return chain.fetcher(url, options);
  };
  return { fetcher, calls, waits, sleep: async (ms) => void waits.push(ms), chain };
}
const pending = [400, { error: "authorization_pending" }];

// The request asks for Xbox sign-in only: no offline_access, so there is no refresh token to keep.
let m = microsoft([]);
const code = await msauthDeviceCode({ clientId: ID, fetcher: m.fetcher });
assert.deepEqual(code, { userCode: "ABCD2345", verificationUri: "https://www.microsoft.com/link", deviceCode: "DEVICE", interval: 5, expiresIn: 900 });
assert.deepEqual([...m.calls[0].body], [["client_id", ID], ["scope", "XboxLive.signin"]]);
await assert.rejects(msauthDeviceCode({ clientId: "", fetcher: m.fetcher }), /not set up/);
// The address the player is sent to is Microsoft's, whatever the answer says.
const lying = async () => json(200, { user_code: "A", device_code: "D", verification_uri: "https://microsoft.com.evil.example/link" });
assert.equal((await msauthDeviceCode({ clientId: ID, fetcher: lying })).verificationUri, "https://www.microsoft.com/link");

// Polling: pending waits, slow_down adds five seconds, then the token; Microsoft is asked directly.
m = microsoft([pending, [400, { error: "slow_down" }], pending, [200, { access_token: "MS" }]]);
assert.deepEqual(await msauthWait(code, { clientId: ID, fetcher: m.fetcher, sleep: m.sleep }), { token: "MS", via: "direct" });
assert.deepEqual(m.waits, [5000, 5000, 10000, 10000]);
assert.ok(m.calls.every((c) => c.url === TOKEN_URL));
assert.deepEqual([...m.calls[0].body], [["client_id", ID], ["grant_type", "urn:ietf:params:oauth:grant-type:device_code"], ["device_code", "DEVICE"]]);
// Refusals end the sign-in in words; no error carries the device code.
for (const [error, words] of [["authorization_declined", /declined/], ["expired_token", /ran out/], ["bad_verification_code", /did not recognise/], ["invalid_client", /did not finish the sign-in \(400: invalid_client\)/]]) {
  m = microsoft([pending, [400, { error, error_description: "DEVICE should not be repeated" }]]);
  const failure = await msauthWait(code, { clientId: ID, fetcher: m.fetcher, sleep: m.sleep }).catch((e) => e);
  assert.match(failure.message, words, error);
  assert.ok(!failure.message.includes("DEVICE"));
}
// The code's own lifetime ends the wait, and a cancelled sign-in stops asking.
let clock = 0;
m = microsoft([pending, pending, pending]);
await assert.rejects(msauthWait({ ...code, expiresIn: 12 }, { clientId: ID, fetcher: m.fetcher, sleep: async (ms) => void (clock += ms), now: () => clock }), /ran out/);
assert.equal(m.calls.length, 2);
const stop = new AbortController();
m = microsoft([pending, pending, pending]);
await assert.rejects(msauthWait(code, { clientId: ID, fetcher: m.fetcher, sleep: async () => void (m.calls.length === 1 && stop.abort()), signal: stop.signal }), /cancelled/);
assert.equal(m.calls.length, 1);

// The whole sign-in: the dialog is given the code to show (never the device code), then each step, then the answer.
m = microsoft([pending, [200, { access_token: "MS" }]]);
const shown = [];
const steps = [];
assert.deepEqual(await msauthSignIn({ clientId: ID, fetcher: m.fetcher, sleep: m.sleep, onCode: (c) => shown.push(c), onStep: (step) => steps.push(step) }), { name: "Steve_1", uuid: "abc123", owned: true });
assert.deepEqual(shown, [{ userCode: "ABCD2345", verificationUri: "https://www.microsoft.com/link", expiresIn: 900 }]);
assert.deepEqual(steps, ["token", "xbox", "xsts", "minecraft", "owns", "profile"]);
assert.equal(JSON.parse(m.chain.calls[0].options.body).Properties.RpsTicket, "d=MS");
// A failing Minecraft step says the status and Mojang's own words (an app Mojang has not approved is a 403).
const refused = services();
const refusing = (url, options) => (String(url).endsWith("login_with_xbox") ? json(403, { errorMessage: "Invalid app registration" }) : refused.fetcher(url, options));
await assert.rejects(msauthOwnership("MS", { fetcher: refusing }), /did not accept the sign-in \(403: Invalid app registration\)/);
// Entitlements that could not be read are an error, not "does not own".
const noAnswer = (url, options) => (String(url).endsWith("/entitlements/mcstore") ? json(500, {}) : refused.fetcher(url, options));
await assert.rejects(msauthOwnership("MS", { fetcher: noAnswer }), /did not say what the account owns \(500\)/);

// Should Microsoft refuse to hand a page the token (AADSTS9002326/9002327), or the browser hide the answer, the
// poll moves to this site's pass-through and stays there. (Last: the choice lasts for the page load.)
m = microsoft([pending, [400, { error: "invalid_request", error_codes: [9002326] }], [200, { access_token: "MS" }]]);
assert.deepEqual(await msauthWait(code, { clientId: ID, fetcher: m.fetcher, sleep: m.sleep }), { token: "MS", via: "pass-through" });
assert.deepEqual(m.calls.map((c) => c.url), [TOKEN_URL, TOKEN_URL, "/ms-api/token"]);
m = microsoft([pending, new TypeError("Failed to fetch")]);
await assert.rejects(msauthWait(code, { clientId: ID, fetcher: m.fetcher, sleep: m.sleep }), /could not be reached/);
assert.ok(m.calls.every((c) => c.url === "/ms-api/token"));

// Nothing that passes through is printed: every console call made while the pass-through works is counted.
const printed = [];
const consoleWas = {};
for (const kind of ["log", "info", "warn", "error", "debug", "trace"]) {
  consoleWas[kind] = console[kind];
  console[kind] = (...args) => printed.push([kind, ...args]);
}

// The pass-through: the three calls go to api.minecraftservices.com with only body and Authorization.
const seen = [];
const upstream = async (url, options) => (seen.push({ url, options }), json(200, { ok: 1 }));
const ask = (path, init = {}) => minecraftApiHandle(new Request(`https://playhorizon.dev${path}`, init), upstream);
let r = await ask("/mc-api/authentication/login_with_xbox", { method: "POST", body: '{"identityToken":"x"}', headers: { Cookie: "c=1", Authorization: "Bearer T" } });
assert.equal(r.status, 200);
assert.equal(seen.at(-1).url, "https://api.minecraftservices.com/authentication/login_with_xbox");
assert.equal(seen.at(-1).options.headers.get("Cookie"), null);
assert.equal(seen.at(-1).options.body, '{"identityToken":"x"}');
assert.equal(r.headers.get("Cache-Control"), "no-store");
r = await ask("/mc-api/entitlements/mcstore", { headers: { Authorization: "Bearer T" } });
assert.equal(seen.at(-1).options.headers.get("Authorization"), "Bearer T");
// A redirect from Mojang or Microsoft is neither followed nor passed on.
const elsewhere = async () => new Response(null, { status: 307, headers: { Location: "https://evil.example/x" } });
r = await minecraftApiHandle(new Request("https://playhorizon.dev/mc-api/minecraft/profile", { headers: { Authorization: "Bearer T" } }), elsewhere);
assert.deepEqual([r.status, r.headers.get("Location")], [502, null]);
r = await microsoftHandle(new Request("https://playhorizon.dev/ms-api/devicecode", { method: "POST", body: new URLSearchParams({ client_id: "00000000-1111-2222-3333-444444444444" }) }), elsewhere);
assert.deepEqual([r.status, r.headers.get("Location")], [502, null]);
// Anything else is refused before Mojang is contacted.
seen.length = 0;
for (const [path, init] of [["/mc-api/minecraft/profile/skins", {}], ["/mc-api/../session", {}], ["/mc-api/entitlements/mcstore", { method: "POST", body: "{}" }], ["/mc-api/authentication/login_with_xbox", {}]]) {
  const res = await ask(path, init);
  assert.ok(res.status === 404 || res.status === 405, path);
}
assert.equal(seen.length, 0);

// The Microsoft pass-through: only the device-code request and the device-code grant, rebuilt field by field.
const form = (path, fields, init = {}) => new Request(`https://playhorizon.dev${path}`, { method: "POST", body: new URLSearchParams(fields), headers: { Cookie: "c=1" }, ...init });
r = await microsoftHandle(form("/ms-api/devicecode", { client_id: ID, scope: "XboxLive.signin offline_access openid", tenant: "x" }), upstream);
assert.equal(r.status, 200);
assert.equal(seen.at(-1).url, "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode");
assert.equal(seen.at(-1).options.body, `client_id=${ID}&scope=XboxLive.signin`, "the scope is fixed: no refresh token can be asked for");
assert.equal(seen.at(-1).options.headers.Cookie, undefined);
assert.equal(r.headers.get("Cache-Control"), "no-store");
r = await microsoftHandle(form("/ms-api/token", { client_id: ID, grant_type: "urn:ietf:params:oauth:grant-type:device_code", device_code: "DEVICE", client_secret: "s" }), upstream);
assert.equal(seen.at(-1).url, "https://login.microsoftonline.com/consumers/oauth2/v2.0/token");
assert.equal(seen.at(-1).options.body, `client_id=${ID}&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&device_code=DEVICE`);
// Microsoft's refusal comes back as it is (a pending sign-in is a 400).
r = await microsoftHandle(form("/ms-api/token", { client_id: ID, grant_type: "urn:ietf:params:oauth:grant-type:device_code", device_code: "D" }), async () => json(400, { error: "authorization_pending" }));
assert.equal(r.status, 400);
assert.equal((await r.json()).error, "authorization_pending");
// Refused before Microsoft is contacted: other grants (a refresh token, a password, a code), other paths and
// methods, a client ID that is not one, and any client ID but the deployment's when that is set.
seen.length = 0;
const grant = "urn:ietf:params:oauth:grant-type:device_code";
for (const [request, only] of [
  [form("/ms-api/token", { client_id: ID, grant_type: "refresh_token", refresh_token: "R" })],
  [form("/ms-api/token", { client_id: ID, grant_type: "password", username: "u", password: "p" })],
  [form("/ms-api/token", { client_id: ID, grant_type: "authorization_code", code: "C" })],
  [form("/ms-api/token", { client_id: ID, grant_type: grant })],
  [form("/ms-api/authorize", { client_id: ID })],
  [form("/ms-api/devicecode/../token", { client_id: ID })],
  [new Request("https://playhorizon.dev/ms-api/devicecode")],
  [form("/ms-api/devicecode", { client_id: "not-an-id" })],
  [form("/ms-api/devicecode", { client_id: ID }), "99999999-1111-2222-3333-444444444444"],
  [form("/ms-api/token", { client_id: ID, grant_type: grant, device_code: "D" }), "99999999-1111-2222-3333-444444444444"],
]) {
  const res = await microsoftHandle(request, upstream, only);
  assert.ok([400, 404, 405].includes(res.status), `${request.method} ${request.url} -> ${res.status}`);
}
assert.equal(seen.length, 0);
// The Worker's entry sends each path to its handler and hands the deployment's client ID on.
const realFetch = globalThis.fetch;
globalThis.fetch = upstream;
try {
  assert.equal((await worker.fetch(form("/ms-api/devicecode", { client_id: ID }), { HORIZON_MSA_CLIENT_ID: ID })).status, 200);
  assert.equal(seen.at(-1).url, "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode");
  assert.equal((await worker.fetch(form("/ms-api/devicecode", { client_id: ID }), { HORIZON_MSA_CLIENT_ID: "99999999-1111-2222-3333-444444444444" })).status, 400);
  assert.equal((await worker.fetch(new Request("https://playhorizon.dev/mc-api/minecraft/profile"), {})).status, 200);
  assert.equal(seen.at(-1).url, "https://api.minecraftservices.com/minecraft/profile");
} finally {
  globalThis.fetch = realFetch;
}
Object.assign(console, consoleWas);
assert.deepEqual(printed, [], "the pass-through prints nothing, whatever passes or fails");
console.log("msauth-check: ok");
