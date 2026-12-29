// Microsoft sign-in and the Minecraft ownership check, run by the player's browser.
//
// The steps are the launcher's (docs/microsoft-account.md), device code included:
//   1. ask Microsoft for a device code; the player enters it at microsoft.com/link and signs in there
//   2. poll until Microsoft gives the token; 3. Xbox Live user token; 4. XSTS token for Minecraft's services
//   5. Minecraft token (login_with_xbox); 6. entitlements: does the account own the game; 7. profile: name and UUID
// A redirect back to this page is not possible: the launcher's app registration has no redirect URI (the device
// code needs none), and Microsoft refuses any address that is not registered.
//
// Who answers a web page (CORS): Microsoft's token endpoint, Xbox Live and XSTS do, so 2-4 go to them directly.
// The device-code endpoint and api.minecraftservices.com do not, so 1 and 5-7 go through this site's pass-through
// (web/mojang-assets-worker.js: /ms-api and /mc-api), which forwards and keeps nothing. Should Microsoft refuse
// to hand the token to a page, the poll goes through the pass-through too.
//
// No token is stored, here or there: the scope has no offline_access, so Microsoft issues no refresh token, and
// the tokens of one sign-in live in this function's variables until the answer (name, UUID, owned) is known.
// account.js keeps that answer for this page load only, and harness.js asks Mojang for nothing without it: the
// condition of council decision P45.
//
// The Azure app's client ID comes from <meta name="horizon-msa-client-id" content="..."> on the page, filled in
// when the page is deployed (as the launcher's is at build time). It is the launcher's: no other app is needed.
export const MSAUTH_API_BASE = "/mc-api";
export const MSAUTH_MS_BASE = "/ms-api";
const MSAUTH_AUTHORITY = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
const MSAUTH_SCOPE = "XboxLive.signin";
const MSAUTH_DEVICE_GRANT = "urn:ietf:params:oauth:grant-type:device_code";
const MSAUTH_LINK = "https://www.microsoft.com/link";
const MSAUTH_FORM = { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" };

export function msauthClientId(doc = globalThis.document) {
  return doc?.querySelector?.('meta[name="horizon-msa-client-id"]')?.getAttribute("content")?.trim() ?? "";
}
export function msauthConfigured(doc) {
  return Boolean(msauthClientId(doc));
}

// Where the player enters the code: Microsoft's own address, whatever the answer said.
function msauthLink(uri) {
  try {
    const url = new URL(uri);
    const host = url.hostname;
    if (url.protocol === "https:" && (host === "microsoft.com" || host.endsWith(".microsoft.com") || host === "login.live.com")) return url.href;
  } catch {}
  return MSAUTH_LINK;
}

// Step 1. Resolves { userCode, verificationUri, deviceCode, interval, expiresIn } (seconds).
export async function msauthDeviceCode({ clientId = msauthClientId(), fetcher = fetch, msBase = MSAUTH_MS_BASE, signal } = {}) {
  if (!clientId) throw new Error("Microsoft sign-in is not set up on this site.");
  let response;
  try {
    response = await fetcher(`${msBase}/devicecode`, { method: "POST", headers: MSAUTH_FORM, body: new URLSearchParams({ client_id: clientId, scope: MSAUTH_SCOPE }), signal });
  } catch {
    throw new Error("Microsoft could not be reached. Check your connection and try again.");
  }
  const data = await response.json().catch(() => ({}));
  if (!response.ok || !data.device_code || !data.user_code) throw new Error(`Microsoft did not start the sign-in${msauthWhy(response, data)}.`);
  return {
    userCode: String(data.user_code),
    verificationUri: msauthLink(data.verification_uri),
    deviceCode: String(data.device_code),
    interval: Math.max(1, Number(data.interval) || 5),
    expiresIn: Number(data.expires_in) || 900,
  };
}

// What a service said when it refused, for the message: the status and its own error name. Never a token.
function msauthWhy(response, data) {
  const said = [data?.error, data?.errorMessage, data?.XErr].find((v) => typeof v === "string" || typeof v === "number");
  return ` (${response.status}${said === undefined ? "" : `: ${String(said).slice(0, 120)}`})`;
}

// Microsoft's token endpoint answers a page, but keeps the right to hand tokens only to an app registered as a
// "single-page application" (AADSTS9002326/9002327). The first refusal moves this page's polls to the pass-through.
let msauthTokenDirect = true;
function msauthCrossOriginRefusal(data) {
  const codes = Array.isArray(data?.error_codes) ? data.error_codes : [];
  return codes.includes(9002326) || codes.includes(9002327) || /cross-origin/i.test(String(data?.error_description ?? ""));
}

// A wait that a cancelled sign-in ends at once.
function msauthSleep(ms, signal) {
  return new Promise((ok) => {
    const timer = setTimeout(ok, ms);
    signal?.addEventListener("abort", () => (clearTimeout(timer), ok()), { once: true });
  });
}

// Step 2: waits for the player to finish at Microsoft. Resolves { token, via } ("direct" or "pass-through").
export async function msauthWait(code, { clientId = msauthClientId(), fetcher = fetch, msBase = MSAUTH_MS_BASE, signal, sleep = msauthSleep, now = Date.now } = {}) {
  let interval = code.interval;
  const deadline = now() + code.expiresIn * 1000;
  for (;;) {
    await sleep(interval * 1000, signal);
    if (signal?.aborted) throw new Error("The sign-in was cancelled.");
    if (now() >= deadline) throw new Error("The code ran out before the sign-in was finished. Try again.");
    const direct = msauthTokenDirect;
    let response;
    let data;
    try {
      response = await fetcher(direct ? `${MSAUTH_AUTHORITY}/token` : `${msBase}/token`, {
        method: "POST",
        headers: MSAUTH_FORM,
        body: new URLSearchParams({ client_id: clientId, grant_type: MSAUTH_DEVICE_GRANT, device_code: code.deviceCode }),
        signal,
      });
      data = await response.json().catch(() => ({}));
    } catch {
      if (signal?.aborted) throw new Error("The sign-in was cancelled.");
      // An answer the browser would not let the page read: ask through the pass-through from now on.
      if (!direct) throw new Error("Microsoft could not be reached. Check your connection and try again.");
      msauthTokenDirect = false;
      continue;
    }
    if (response.ok && data.access_token) return { token: data.access_token, via: direct ? "direct" : "pass-through" };
    if (data.error === "authorization_pending") continue;
    if (data.error === "slow_down") {
      interval += 5;
      continue;
    }
    if (data.error === "authorization_declined") throw new Error("The sign-in was declined at Microsoft.");
    if (data.error === "expired_token") throw new Error("The code ran out before the sign-in was finished. Try again.");
    if (data.error === "bad_verification_code") throw new Error("Microsoft did not recognise the code. Try again.");
    if (direct && msauthCrossOriginRefusal(data)) {
      msauthTokenDirect = false;
      continue;
    }
    throw new Error(`Microsoft did not finish the sign-in${msauthWhy(response, data)}.`);
  }
}

// Why XSTS refused, in words, from Microsoft's XErr codes.
const MSAUTH_XERR = {
  2148916233: "This Microsoft account has no Xbox profile. Sign in once at xbox.com, then try again.",
  2148916235: "Xbox Live is not available in this account's country.",
  2148916236: "This account needs adult verification on xbox.com first.",
  2148916237: "This account needs adult verification on xbox.com first.",
  2148916238: "This is a child account. An adult has to add it to a Microsoft family first.",
};

async function msauthPostJson(fetcher, url, body, signal) {
  const response = await fetcher(url, {
    method: "POST",
    headers: { "Content-Type": "application/json", Accept: "application/json" },
    body: JSON.stringify(body),
    signal,
  });
  const data = await response.json().catch(() => ({}));
  return { response, data };
}

// Minecraft's services take only a few sign-ins at a time from one site (429 when it is too many): wait and ask again
// instead of failing, for up to ten minutes. The waits differ, so that everybody waiting does not come back at once.
const MSAUTH_TURN_MS = 10 * 60 * 1000;
async function msauthTurn(ask, { onStep, step, signal, sleep = msauthSleep, now = Date.now }) {
  const deadline = now() + MSAUTH_TURN_MS;
  for (let tries = 0; ; tries++) {
    const answer = await ask();
    if ((answer.response ?? answer).status !== 429 || now() >= deadline) return answer;
    onStep?.("queue");
    await sleep(6000 + Math.random() * Math.min(20000, 6000 + tries * 3000), signal);
    if (signal?.aborted) throw new Error("The sign-in was cancelled.");
    onStep?.(step);
  }
}

// Steps 3-7 from a Microsoft access token. Resolves { name, uuid, owned }. `onStep(name)` is told each step as it
// starts: "xbox", "xsts", "minecraft", "owns", "profile".
export async function msauthOwnership(msToken, { fetcher = fetch, apiBase = MSAUTH_API_BASE, onStep, signal, sleep, now } = {}) {
  const turn = (step, ask) => msauthTurn(ask, { onStep, step, signal, sleep, now });
  onStep?.("xbox");
  const xbl = await msauthPostJson(fetcher, "https://user.auth.xboxlive.com/user/authenticate", {
    Properties: { AuthMethod: "RPS", SiteName: "user.auth.xboxlive.com", RpsTicket: `d=${msToken}` },
    RelyingParty: "http://auth.xboxlive.com",
    TokenType: "JWT",
  }, signal);
  if (!xbl.response.ok || !xbl.data.Token) throw new Error(`Xbox Live did not accept the sign-in${msauthWhy(xbl.response, xbl.data)}.`);
  onStep?.("xsts");
  const xsts = await msauthPostJson(fetcher, "https://xsts.auth.xboxlive.com/xsts/authorize", {
    Properties: { SandboxId: "RETAIL", UserTokens: [xbl.data.Token] },
    RelyingParty: "rp://api.minecraftservices.com/",
    TokenType: "JWT",
  }, signal);
  if (!xsts.response.ok) throw new Error(MSAUTH_XERR[xsts.data.XErr] ?? `Xbox Live refused the sign-in${msauthWhy(xsts.response, xsts.data)}.`);
  const uhs = xsts.data.DisplayClaims?.xui?.[0]?.uhs;
  if (!xsts.data.Token || !uhs) throw new Error("Xbox Live's answer had no user.");
  onStep?.("minecraft");
  const mc = await turn("minecraft", () => msauthPostJson(fetcher, `${apiBase}/authentication/login_with_xbox`, { identityToken: `XBL3.0 x=${uhs};${xsts.data.Token}` }, signal));
  if (!mc.response.ok || !mc.data.access_token) throw new Error(`Minecraft's services did not accept the sign-in${msauthWhy(mc.response, mc.data)}.`);
  const auth = { Authorization: `Bearer ${mc.data.access_token}`, Accept: "application/json" };
  onStep?.("owns");
  const entitlementsResponse = await turn("owns", () => fetcher(`${apiBase}/entitlements/mcstore`, { headers: auth, signal }));
  if (!entitlementsResponse.ok) throw new Error(`Minecraft's services did not say what the account owns${msauthWhy(entitlementsResponse, {})}.`);
  const entitlements = await entitlementsResponse.json().catch(() => ({}));
  const items = Array.isArray(entitlements.items) ? entitlements.items.map((i) => i?.name) : [];
  const ownsGame = items.includes("game_minecraft") || items.includes("product_minecraft");
  onStep?.("profile");
  const profileResponse = await turn("profile", () => fetcher(`${apiBase}/minecraft/profile`, { headers: auth, signal }));
  const profile = profileResponse.ok ? await profileResponse.json().catch(() => ({})) : {};
  const named = typeof profile.name === "string" && typeof profile.id === "string";
  return { name: named ? profile.name : null, uuid: named ? profile.id : null, owned: ownsGame && named };
}

// The whole sign-in. `onCode({ userCode, verificationUri, expiresIn })` gets what the player needs to see (never the
// device code itself); `onStep` as in msauthOwnership, with "token" first. Resolves { name, uuid, owned }.
export async function msauthSignIn({ onCode, onStep, ...options } = {}) {
  const code = await msauthDeviceCode(options);
  onCode?.({ userCode: code.userCode, verificationUri: code.verificationUri, expiresIn: code.expiresIn });
  const { token } = await msauthWait(code, options);
  onStep?.("token");
  return msauthOwnership(token, { ...options, onStep });
}
