#!/usr/bin/env node
// The sign-in against the real services, on this machine: the page and the pass-through Worker (wrangler dev)
// behind one address, as a deployment's routes put them.
//
//   HORIZON_MSA_CLIENT_ID=<the launcher's client ID> node web/tests/signin-live.mjs <web-dir> [--probe] [--port 8788]
//
// <web-dir> is the assembled dev page (docs/browser-building.md: .local/web-dev). Without --probe it prints the
// address and waits: open it, press "Login with Microsoft" and finish at Microsoft with your own account.
// With --probe a headless Chromium goes as far as a page can without a person: Microsoft really gives a code for
// this client ID, every later call can be read from this page's origin, and Mojang's own refusal of a made-up
// token comes back through the pass-through. Nobody signs in and no token exists at any point.
// Wrangler: $HORIZON_WRANGLER, else `wrangler` on the PATH. Nothing is deployed.
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".wasm": "application/wasm", ".json": "application/json" };
const PASSED_ON = ["/mc-api/", "/ms-api/", "/mojang-assets/"];

// Serves `dir` with the client ID written into the page, and hands the pass-through's paths to `passThrough`
// (a function from a Request to a Response). `seen` gets "METHOD path" of every request. Resolves the server.
export function serveSite({ dir, clientId = "", passThrough, port = 0, seen = [] }) {
  const root = resolve(dir);
  const server = createServer(async (request, response) => {
    const url = new URL(request.url, "http://localhost");
    seen.push(`${request.method} ${url.pathname}`);
    try {
      if (PASSED_ON.some((prefix) => url.pathname.startsWith(prefix))) {
        const chunks = [];
        for await (const chunk of request) chunks.push(chunk);
        const headers = new Headers();
        for (const name of ["content-type", "authorization", "accept"]) if (request.headers[name]) headers.set(name, request.headers[name]);
        const body = ["GET", "HEAD"].includes(request.method) ? undefined : Buffer.concat(chunks);
        const answer = await passThrough(new Request(`http://pass-through${url.pathname}${url.search}`, { method: request.method, headers, body }));
        response.writeHead(answer.status, { "content-type": answer.headers.get("content-type") ?? "application/octet-stream", "cache-control": "no-store" });
        return response.end(Buffer.from(await answer.arrayBuffer()));
      }
      const path = normalize(join(root, url.pathname === "/" ? "index.html" : url.pathname));
      if (!path.startsWith(root + sep)) return response.writeHead(403).end();
      let bytes = readFileSync(path);
      if (path === join(root, "index.html")) bytes = Buffer.from(String(bytes).replace('name="horizon-msa-client-id" content=""', `name="horizon-msa-client-id" content="${clientId}"`));
      response.writeHead(200, { "content-type": TYPES[extname(path)] ?? "application/octet-stream", "cache-control": "no-store" });
      response.end(bytes);
    } catch {
      response.writeHead(404).end();
    }
  });
  return new Promise((ok) => server.listen(port, "127.0.0.1", () => ok(server)));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();

async function main() {
  const args = process.argv.slice(2);
  const dir = args.find((a) => !a.startsWith("--") && !/^\d+$/.test(a));
  const probe = args.includes("--probe");
  const port = Number(args[args.indexOf("--port") + 1]) || 8788;
  const clientId = (process.env.HORIZON_MSA_CLIENT_ID ?? "").trim();
  if (!dir || !/^[0-9a-f-]{36}$/.test(clientId)) {
    console.error("usage: HORIZON_MSA_CLIENT_ID=<client ID> signin-live.mjs <web-dir> [--probe] [--port 8788]");
    process.exit(2);
  }
  // The Worker, as Cloudflare would run it, on a port of its own.
  const workerPort = port + 1;
  // Wrangler keeps its working files (its local request traces among them) where it is started: in a temporary
  // folder that goes when this stops, not in the repository.
  const scratch = mkdtempSync(join(tmpdir(), "horizon-wrangler-"));
  const wrangler = spawn(
    process.env.HORIZON_WRANGLER ?? "wrangler",
    ["dev", fileURLToPath(new URL("../mojang-assets-worker.js", import.meta.url)), "--name", "web-horizon-pass-through", "--compatibility-date", "2026-01-01", "--ip", "127.0.0.1", "--port", String(workerPort), "--var", `HORIZON_MSA_CLIENT_ID:${clientId}`, "--show-interactive-dev-session=false"],
    { stdio: ["ignore", "pipe", "pipe"], cwd: scratch },
  );
  let log = "";
  wrangler.stdout.on("data", (chunk) => (log += chunk));
  wrangler.stderr.on("data", (chunk) => (log += chunk));
  const stop = () => {
    if (wrangler.exitCode === null) wrangler.kill("SIGINT");
    rmSync(scratch, { recursive: true, force: true });
  };
  process.on("exit", stop);
  for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => process.exit(130));
  const worker = `http://127.0.0.1:${workerPort}`;
  for (let tries = 0; ; tries++) {
    if (wrangler.exitCode !== null || tries > 120) throw new Error(`wrangler dev did not start:\n${log}`);
    if (await fetch(`${worker}/mojang-assets/`).then((r) => r.status === 404, () => false)) break;
    await new Promise((ok) => setTimeout(ok, 500));
  }
  const server = await serveSite({ dir, clientId, port, passThrough: async (request) => fetch(request.url.replace("http://pass-through", worker), { method: request.method, headers: request.headers, body: request.body ? await request.arrayBuffer() : undefined }) });
  const page = `http://localhost:${port}/`;
  if (!probe) {
    console.log(`
Web Horizon with the sign-in: ${page}
(from another computer: ssh -L ${port}:localhost:${port} <this machine>, then open the same address there;
 it has to be localhost: a plain http page on any other name is not a secure context, and the downloads' checksums need one)

 1. The page opens on "Sign in with Microsoft". Press "Login with Microsoft".
 2. A code of 8 characters appears, with "Waiting for you to finish at Microsoft…". Press "Open microsoft.com/link",
    enter the code, sign in with the account that owns Minecraft: Java Edition, and allow "Horizon".
 3. Back on the page, within about 5 seconds the line under the code changes by itself: Xbox Live, Minecraft's
    services, the ownership check, the profile. Then the dialog closes: "Signed in as <your Minecraft name>".
 4. Press Play: "Getting the game's data from Mojang" appears and the bars fill (the game, sounds, languages).
 5. Reload the page: your name is still there, but Play asks you to sign in again. That is meant: the answer
    "owns the game" is never written down.
 An account without the game ends at step 3 with "This Microsoft account does not own Minecraft: Java Edition."
 Anything else in red under the button is the step that failed, with the service's own status: note it down.

Ctrl+C stops the page and the Worker.`);
    return;
  }
  let failed = 0;
  const check = (ok, what) => (console.log(`${ok ? "ok  " : "FAIL"} ${what}`), ok || (failed += 1));
  const { openPage } = await import("./cdp.mjs");
  const browser = await openPage({ url: page });
  const requests = [];
  browser.onEvent((method, params) => {
    if (method === "Network.requestWillBeSent") requests.push({ id: params.requestId, method: params.request.method, url: params.request.url });
    if (method === "Network.responseReceived") Object.assign(requests.find((r) => r.id === params.requestId) ?? {}, { status: params.response.status });
  });
  try {
    await browser.send("Network.enable");
    await browser.until("document.querySelector('dialog.dialog button.primary') !== null", 120000);
    check((await browser.evaluate("document.querySelector('meta[name=horizon-msa-client-id]').content")) === clientId, "the page carries the client ID");
    check((await browser.evaluate("document.querySelector('dialog.dialog input') === null || document.querySelector('dialog.dialog input').closest('div').hidden")) === true, "no typed-name preview on a page that can sign in");
    // 1. The page's own button: a device code from Microsoft, through the pass-through.
    await browser.evaluate("document.querySelector('dialog.dialog button.primary').click()");
    await browser.until("document.querySelector('.signin-code')?.textContent.length > 0 || !document.querySelector('dialog.dialog .hint.error')?.hidden", 30000);
    const shown = await browser.evaluate("({ code: document.querySelector('.signin-code').textContent.length, link: document.querySelector('dialog.dialog a').href, error: document.querySelector('dialog.dialog .hint.error').textContent })");
    check(shown.code >= 6 && !shown.error, `Microsoft gave a device code for this client ID (${shown.code} characters shown${shown.error ? `; ${shown.error}` : ""})`);
    check(shown.link === "https://www.microsoft.com/link", `the player is sent to ${shown.link}`);
    check(requests.some((r) => r.url === `${page}ms-api/devicecode` && r.status === 200), "POST /ms-api/devicecode -> 200 (the Worker reached login.microsoftonline.com)");
    // 2. The page's own poll, straight to Microsoft: the answer is readable from this origin.
    await new Promise((ok) => setTimeout(ok, 7000));
    const poll = requests.find((r) => r.url === "https://login.microsoftonline.com/consumers/oauth2/v2.0/token" && r.method === "POST");
    check(poll?.status === 400, `the page polled Microsoft's token endpoint directly -> ${poll?.status} (authorization_pending is a 400)`);
    check((await browser.evaluate("document.querySelector('dialog.dialog [role=status]').textContent")).startsWith("Waiting for you"), "the page read that answer (CORS passed) and is still waiting for a person");
    check(!requests.some((r) => r.url.endsWith("/ms-api/token")), "the poll did not need the pass-through");
    // 3-7 need a token, and there is none. What can be shown: each service answers this origin, and says no.
    const ask = (expression) => browser.evaluate(`(async () => { try { ${expression} } catch (e) { return { thrown: String(e) }; } })()`, true);
    const post = (url, body) => ask(`const r = await fetch(${JSON.stringify(url)}, { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json" }, body: JSON.stringify(${JSON.stringify(body)}) }); return { status: r.status, body: (await r.text()).slice(0, 200) };`);
    const get = (url) => ask(`const r = await fetch(${JSON.stringify(url)}, { headers: { Authorization: "Bearer not-a-token", Accept: "application/json" } }); return { status: r.status, body: (await r.text()).slice(0, 200), cache: r.headers.get("cache-control") };`);
    const xbl = await post("https://user.auth.xboxlive.com/user/authenticate", { Properties: { AuthMethod: "RPS", SiteName: "user.auth.xboxlive.com", RpsTicket: "d=not-a-token" }, RelyingParty: "http://auth.xboxlive.com", TokenType: "JWT" });
    check(Number.isInteger(xbl.status) && xbl.status >= 400, `Xbox Live answered this origin and refused a made-up ticket -> ${xbl.status ?? xbl.thrown}`);
    const xsts = await post("https://xsts.auth.xboxlive.com/xsts/authorize", { Properties: { SandboxId: "RETAIL", UserTokens: ["not-a-token"] }, RelyingParty: "rp://api.minecraftservices.com/", TokenType: "JWT" });
    check(Number.isInteger(xsts.status) && xsts.status >= 400, `XSTS answered this origin and refused a made-up token -> ${xsts.status ?? xsts.thrown}`);
    const direct = await get("https://api.minecraftservices.com/entitlements/mcstore");
    check(Boolean(direct.thrown), `api.minecraftservices.com does not answer a page directly (${direct.thrown ?? direct.status}): the pass-through is needed`);
    const login = await post("/mc-api/authentication/login_with_xbox", { identityToken: "XBL3.0 x=0;not-a-token" });
    check([400, 401, 403].includes(login.status), `/mc-api/authentication/login_with_xbox -> Mojang's ${login.status} ${login.body ?? login.thrown}`);
    const owns = await get("/mc-api/entitlements/mcstore");
    check(owns.status === 401 && owns.cache === "no-store", `/mc-api/entitlements/mcstore with a made-up token -> Mojang's ${owns.status} (${owns.cache}) ${owns.body ?? owns.thrown}`);
    const profile = await get("/mc-api/minecraft/profile");
    check(profile.status === 401, `/mc-api/minecraft/profile with a made-up token -> Mojang's ${profile.status} ${profile.body ?? profile.thrown}`);
    // The page's own chain with a made-up Microsoft token stops at Xbox Live, in words.
    const chain = await ask(`const m = await import("/msauth.js"); try { await m.msauthOwnership("not-a-token"); return { said: "accepted" }; } catch (e) { return { said: e.message }; }`);
    check(/^Xbox Live did not accept the sign-in \(\d+/.test(chain.said ?? ""), `the page's chain with a made-up token: "${chain.said ?? chain.thrown}"`);
    const kept = await browser.evaluate("JSON.stringify([Object.entries(localStorage), Object.entries(sessionStorage)])");
    const code = await browser.evaluate("document.querySelector('.signin-code').textContent");
    check(!kept.includes(code) && !/not-a-token|accounts|device/i.test(kept), "the page's storage holds no code, token or account");
    // Leave the code unused.
    await browser.evaluate("[...document.querySelectorAll('dialog.dialog button')].find((b) => b.textContent === 'Start over').click()");
    const worst = requests.filter((r) => /mojang\.com|minecraft\.net|leaningtech/.test(new URL(r.url).hostname));
    check(worst.length === 0, `no request to Mojang's download hosts or CheerpJ during any of it (${worst.length})`);
    const noisy = log.split("\n").filter((line) => /not-a-token|device_code=|Bearer|identityToken/i.test(line));
    check(noisy.length === 0, `wrangler's output holds no token, code or request body (${log.split("\n").length} lines)`);
  } finally {
    await browser.close();
    server.close();
    stop();
  }
  console.log(failed ? `signin-live: ${failed} failed` : "signin-live: ok");
  process.exit(failed ? 1 : 0);
}
