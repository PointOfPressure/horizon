// A Cloudflare Worker: the pass-through for Mojang's asset host.
//
// Mojang serves the game's sounds, music and languages from resources.download.minecraft.net, a host that sends no
// CORS headers, so a page cannot read it. Route `playhorizon.dev/mojang-assets/*` to this Worker and the page
// asks its own origin instead (web/harness.js, HARNESS_ASSET_BASE).
//
// It forwards one kind of request and keeps nothing:
//   GET or HEAD /mojang-assets/<xx>/<sha1>  ->  https://resources.download.minecraft.net/<xx>/<sha1>
// where <sha1> is 40 lowercase hex digits and <xx> its first two. Any other path, method or host is refused, so it
// cannot be used as an open proxy. The response is marked no-store and the upstream request asks Cloudflare not to
// cache it: no copy of Mojang's files stays on this site's side. The page checks every file against the SHA-1 in
// Mojang's asset index, so this Worker is not trusted for integrity either.
//
// A redirect from upstream is never followed ("manual": Workers have no "error" mode, the fetch itself would throw)
// and never passed on: it becomes a 502.
//
// Deploy (not done by the repository; needs a Cloudflare account): wrangler deploy with a route for the path above.
// Add a rate-limiting rule for that route in the dashboard so the bandwidth cannot be used by others for free.
//
// It also forwards the three Minecraft-services calls of the ownership check (web/msauth.js), which that host
// sends without CORS headers either. Route `playhorizon.dev/mc-api/*` here too:
//   POST /mc-api/authentication/login_with_xbox   GET /mc-api/entitlements/mcstore   GET /mc-api/minecraft/profile
// Only those, only to api.minecraftservices.com, with only the body and the Authorization header passed on. The
// player's tokens pass through and are never logged or kept; the answers are no-store.
//
// And the start of the Microsoft sign-in, whose device-code endpoint sends no CORS headers. Route
// `playhorizon.dev/ms-api/*` here as well:
//   POST /ms-api/devicecode   POST /ms-api/token
// to login.microsoftonline.com/consumers/oauth2/v2.0. The body is rebuilt from three fields: the client ID (only
// the one in the HORIZON_MSA_CLIENT_ID variable when it is set), the fixed scope XboxLive.signin (no
// offline_access, so no refresh token exists), and for /token the device-code grant alone. The page asks
// Microsoft's token endpoint directly and uses /ms-api/token only if Microsoft refuses to answer a page.
//
// Nothing here writes to a log, a cache, KV or any other store, and there is no console call in this file.
const API_UPSTREAM = "https://api.minecraftservices.com";
const API_ROUTES = new Map([
  ["/mc-api/authentication/login_with_xbox", "POST"],
  ["/mc-api/entitlements/mcstore", "GET"],
  ["/mc-api/minecraft/profile", "GET"],
]);

// `upstream` is the fetch to use (a test passes its own).
export async function minecraftApiHandle(request, upstream = fetch) {
  const path = new URL(request.url).pathname;
  const method = API_ROUTES.get(path);
  if (!method) return new Response("Not found", { status: 404 });
  if (request.method !== method) return new Response("Method not allowed", { status: 405, headers: { Allow: method } });
  const headers = new Headers({ Accept: "application/json" });
  const auth = request.headers.get("Authorization");
  if (auth) headers.set("Authorization", auth);
  let body;
  if (method === "POST") {
    headers.set("Content-Type", "application/json");
    body = await request.text();
    if (body.length > 8192) return new Response("Too large", { status: 413 });
  }
  let response;
  try {
    response = await upstream(`${API_UPSTREAM}${path.slice("/mc-api".length)}`, { method, headers, body, redirect: "manual", cf: { cacheTtl: 0, cacheEverything: false } });
  } catch {
    return new Response("Minecraft's services could not be reached", { status: 502 });
  }
  if (response.status >= 300 && response.status < 400) return new Response("Minecraft's services sent the request elsewhere", { status: 502 });
  return new Response(await response.text(), {
    status: response.status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" },
  });
}

const MS_UPSTREAM = "https://login.microsoftonline.com/consumers/oauth2/v2.0";
const MS_CLIENT_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const MS_SCOPE = "XboxLive.signin";
const MS_DEVICE_GRANT = "urn:ietf:params:oauth:grant-type:device_code";

// `upstream` is the fetch to use (a test passes its own); `onlyClientId` is the deployment's client ID, if set.
export async function microsoftHandle(request, upstream = fetch, onlyClientId = "") {
  const path = new URL(request.url).pathname;
  if (path !== "/ms-api/devicecode" && path !== "/ms-api/token") return new Response("Not found", { status: 404 });
  if (request.method !== "POST") return new Response("Method not allowed", { status: 405, headers: { Allow: "POST" } });
  const text = await request.text();
  if (text.length > 8192) return new Response("Too large", { status: 413 });
  const asked = new URLSearchParams(text);
  const clientId = asked.get("client_id") ?? "";
  if (!MS_CLIENT_ID.test(clientId) || (onlyClientId && clientId !== onlyClientId)) return new Response("Bad request", { status: 400 });
  let body;
  if (path === "/ms-api/devicecode") {
    body = new URLSearchParams({ client_id: clientId, scope: MS_SCOPE });
  } else {
    const deviceCode = asked.get("device_code") ?? "";
    if (asked.get("grant_type") !== MS_DEVICE_GRANT || !deviceCode) return new Response("Bad request", { status: 400 });
    body = new URLSearchParams({ client_id: clientId, grant_type: MS_DEVICE_GRANT, device_code: deviceCode });
  }
  let response;
  try {
    response = await upstream(`${MS_UPSTREAM}${path.slice("/ms-api".length)}`, {
      method: "POST",
      headers: { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" },
      body: body.toString(),
      redirect: "manual",
      cf: { cacheTtl: 0, cacheEverything: false },
    });
  } catch {
    return new Response("Microsoft could not be reached", { status: 502 });
  }
  if (response.status >= 300 && response.status < 400) return new Response("Microsoft sent the request elsewhere", { status: 502 });
  return new Response(await response.text(), {
    status: response.status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" },
  });
}

const ASSET_PATH = /^\/mojang-assets\/([0-9a-f]{2})\/([0-9a-f]{40})$/;
const UPSTREAM = "https://resources.download.minecraft.net/";

// `upstream` is the fetch to use (a test passes its own).
export async function mojangAssetsHandle(request, upstream = fetch) {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response("Method not allowed", { status: 405, headers: { Allow: "GET, HEAD" } });
  }
  const match = ASSET_PATH.exec(new URL(request.url).pathname);
  if (!match || !match[2].startsWith(match[1])) return new Response("Not found", { status: 404 });
  let response;
  try {
    response = await upstream(`${UPSTREAM}${match[1]}/${match[2]}`, {
      method: request.method,
      redirect: "manual",
      cf: { cacheTtl: 0, cacheEverything: false },
    });
  } catch {
    return new Response("Mojang could not be reached", { status: 502 });
  }
  if (!response.ok) return new Response("Not found upstream", { status: response.status === 404 ? 404 : 502 });
  const headers = new Headers({
    "Content-Type": "application/octet-stream",
    "Cache-Control": "no-store",
    "X-Content-Type-Options": "nosniff",
  });
  const length = response.headers.get("Content-Length");
  if (length) headers.set("Content-Length", length);
  return new Response(request.method === "HEAD" ? null : response.body, { status: 200, headers });
}

// GET /mojang-assets/batch?h=<sha1>,<sha1>…  -> up to 48 of the same files in one answer, in the order asked: each
// one's length (4 bytes, big-endian; 0xffffffff = not available), then its bytes. The same host, the same check of
// every name, nothing kept.
const BATCH_MAX = 48; // a free Worker may ask for 50 files a request
const BATCH_AHEAD = 5; // a Worker may hold six connections open
export function mojangBatchHandle(request, upstream = fetch) {
  if (request.method !== "GET") return new Response("Method not allowed", { status: 405, headers: { Allow: "GET" } });
  const hashes = (new URL(request.url).searchParams.get("h") ?? "").split(",");
  if (hashes.length > BATCH_MAX || !hashes.every((hash) => /^[0-9a-f]{40}$/.test(hash))) return new Response("Bad request", { status: 400 });
  const ask = async (hash) => {
    try {
      const response = await upstream(`${UPSTREAM}${hash.slice(0, 2)}/${hash}`, { redirect: "manual", cf: { cacheTtl: 0, cacheEverything: false } });
      if (response.ok) return new Uint8Array(await response.arrayBuffer());
      await response.body?.cancel();
    } catch {}
    return null;
  };
  const waiting = [];
  let next = 0;
  const body = new ReadableStream({
    async pull(controller) {
      while (waiting.length < BATCH_AHEAD && next < hashes.length) waiting.push(ask(hashes[next++]));
      if (!waiting.length) return controller.close();
      const bytes = await waiting.shift();
      const head = new Uint8Array(4);
      new DataView(head.buffer).setUint32(0, bytes ? bytes.length : 0xffffffff);
      controller.enqueue(head);
      if (bytes?.length) controller.enqueue(bytes);
    },
  });
  return new Response(body, {
    headers: { "Content-Type": "application/octet-stream", "Cache-Control": "no-store", "X-Content-Type-Options": "nosniff" },
  });
}

export default {
  fetch(request, env) {
    const path = new URL(request.url).pathname;
    if (path.startsWith("/mc-api/")) return minecraftApiHandle(request);
    if (path.startsWith("/ms-api/")) return microsoftHandle(request, fetch, String(env?.HORIZON_MSA_CLIENT_ID ?? "").trim());
    if (path === "/mojang-assets/batch") return mojangBatchHandle(request);
    return mojangAssetsHandle(request);
  },
};
