#!/usr/bin/env node
// The sign-in gate in a real browser (council decision P45): on a page that can sign in, an account that was not
// found to own the game on this page load gets nothing from Mojang and no game. Checked by watching every request
// the page makes: a fresh visit, a reload, a visit with the account and "owned" written into localStorage by hand,
// one with the game's files written into IndexedDB by hand, and `?autoplay=1` in each. The last part is the
// control: once the page's memory holds the answer, the same page does ask Mojang.
//
//   node web/tests/gate-check.mjs <web-dir>      (the assembled dev page, docs/browser-building.md)
//
// Nothing real is contacted: Mojang, Microsoft, Xbox and CheerpJ's hosts are blocked in the browser, and this
// site's pass-through is a stand-in that answers 404.
import { openPage, sleep } from "./cdp.mjs";
import { serveSite } from "./signin-live.mjs";

const dir = process.argv[2];
if (!dir) {
  console.error("usage: gate-check.mjs <web-dir>");
  process.exit(2);
}
let failed = 0;
const check = (ok, what) => (console.log(`${ok ? "ok  " : "FAIL"} ${what}`), ok || (failed += 1));

const seen = [];
const server = await serveSite({ dir, clientId: "00000000-1111-2222-3333-444444444444", seen, passThrough: async () => new Response("stand-in", { status: 404 }) });
const site = `http://127.0.0.1:${server.address().port}/`;
const browser = await openPage({ url: "about:blank" });
const outside = [];
browser.onEvent((method, params) => {
  if (method === "Network.requestWillBeSent" && !params.request.url.startsWith(site) && /^https?:/.test(params.request.url)) outside.push(params.request.url);
});
await browser.send("Network.enable");
await browser.send("Network.setBlockedURLs", { urls: ["*mojang.com*", "*minecraft.net*", "*minecraftservices.com*", "*leaningtech.com*", "*microsoftonline.com*", "*live.com*", "*xboxlive.com*", "*githubusercontent.com*"] });

// What the gate is there to stop, since the last call: requests to Mojang's hosts (the jar, the asset list, the
// touch textures on Mojang's GitHub), to CheerpJ, and to this site's pass-through for Mojang's assets.
let marks = [0, 0];
function asked() {
  const mojang = outside.slice(marks[0]).filter((url) => /(^|\.)(mojang\.com|minecraft\.net|leaningtech\.com|githubusercontent\.com)$/.test(new URL(url).hostname));
  const passed = seen.slice(marks[1]).filter((line) => line.includes(" /mojang-assets/"));
  marks = [outside.length, seen.length];
  return [...mojang, ...passed];
}
const page = (expression) => browser.evaluate(`(async () => { ${expression} })()`, true);
async function open(query = "") {
  await browser.send("Page.navigate", { url: `${site}${query}` });
  await browser.until("window.horizonBoot?.launcher === 'ready' && document.querySelector('[data-action=play]') !== null", 120000);
  await sleep(1500);
}
const playing = () => browser.evaluate("document.body.classList.contains('playing') || window.horizonBoot.launcher === 'playing'");
const signInShown = () => browser.evaluate("[...document.querySelectorAll('dialog.dialog[open] button')].some((b) => b.textContent === 'Login with Microsoft' && !b.closest('div[hidden]'))");
async function pressPlay() {
  await browser.evaluate("document.querySelector('[data-action=play]').click()");
  await sleep(1500);
}
// One visit: open, press Play, then the same address with ?autoplay=1 (which starts the game without Play).
async function visit(what, { dialogAtOnce }) {
  await open();
  if (dialogAtOnce) check(await signInShown(), `${what}: the page opens on the sign-in`);
  check((await browser.evaluate("document.querySelector('dialog.dialog input') === null || document.querySelector('dialog.dialog input').closest('div').hidden")) === true, `${what}: no typed name is taken`);
  await pressPlay();
  check(await signInShown(), `${what}: Play asks for the sign-in`);
  check((await playing()) === false, `${what}: Play starts no game`);
  await open("?autoplay=1");
  await sleep(1500);
  check((await playing()) === false, `${what}: ?autoplay=1 starts no game`);
  const requests = asked();
  check(requests.length === 0, `${what}: nothing was asked of Mojang or CheerpJ${requests.length ? ` (${requests.slice(0, 3).join(", ")})` : ""}`);
}

try {
  await visit("a first visit", { dialogAtOnce: true });
  await browser.send("Page.reload");
  await visit("after a reload", { dialogAtOnce: true });

  // The account, and every way an "owned" answer could be spelled, written into the page's storage by hand.
  await page(`
    const owned = { owned: true, uuid: "069a79f444e94726a5befca90e38aaf5", at: Date.now() };
    localStorage.setItem("horizon.accounts", JSON.stringify({ list: [{ name: "Steve_1", ...owned }], active: "Steve_1", owned: true }));
    localStorage.setItem("horizon.accounts.owned", JSON.stringify({ Steve_1: owned }));
    localStorage.setItem("horizon.account", JSON.stringify({ name: "Steve_1", ...owned }));
    sessionStorage.setItem("horizon.accounts.owned", JSON.stringify({ Steve_1: owned }));
    localStorage.setItem("horizon.launcher.settings", JSON.stringify({ lang: "de_de", langAll: true, sound: "full" }));
  `);
  await open();
  check((await page(`return (await import("/account.js")).accountLoad()?.name`)) === "Steve_1", "tampered localStorage: the page reads the written account's name");
  await visit("tampered localStorage", { dialogAtOnce: false });

  // The game's files written into IndexedDB by hand, as if downloaded: an asset list naming a language and the
  // sound list, so that the page has something it would fetch at once, and a jar it would hand to the game.
  const version = await page(`return document.title.match(/Vanilla (\\S+)/)[1]`);
  await page(`
    const sha = "a".repeat(40);
    const index = { objects: { "minecraft/lang/de_de.json": { hash: sha, size: 2 }, "minecraft/sounds.json": { hash: "b".repeat(40), size: 2 } } };
    const db = await new Promise((ok, no) => { const r = indexedDB.open("horizon-mojang", 1); r.onupgradeneeded = () => r.result.createObjectStore("files"); r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
    await new Promise((ok, no) => {
      const tx = db.transaction("files", "readwrite");
      const store = tx.objectStore("files");
      store.put({ version: ${JSON.stringify(version)}, at: Date.now(), owned: true, client: { size: 4, sha1: sha }, assetIndex: { size: 4, sha1: sha } }, "meta");
      store.put(new Uint8Array([80, 75, 5, 6, ...new Array(18).fill(0)]), "file:client.jar");
      store.put(new TextEncoder().encode(JSON.stringify(index)), "file:assets.json");
      store.put({ owned: true, name: "Steve_1" }, "owned");
      tx.oncomplete = ok;
      tx.onerror = () => no(tx.error);
    });
    db.close();
  `);
  await open();
  check((await page(`return (await import("/harness.js")).harnessState.kept?.version`)) === version, "tampered IndexedDB: the page takes the written files as kept");
  check((await page(`return (await import("/gate.js")).gateReady()`)) === false, "tampered IndexedDB: kept files and a written account do not make Play ready");
  await visit("tampered IndexedDB", { dialogAtOnce: false });
  // The page's own functions refuse too, whoever calls them.
  const refusals = await page(`
    const harness = await import("/harness.js");
    const said = [];
    for (const call of [() => harness.harnessRun(${JSON.stringify(version)}), () => harness.harnessAssetFetch(undefined, { hash: "a".repeat(40), size: 2 }), () => harness.harnessIngest({ add_uploaded_file() { said.push("MOUNTED"); } })]) {
      said.push(await call().then(() => "accepted", (e) => e.message));
    }
    return said;
  `);
  check(refusals.length === 3 && refusals.every((said) => /^Sign in with a Microsoft account/.test(said)), `the download, the asset fetch and the hand-over to the game each refuse (${refusals.map((s) => s.slice(0, 24)).join(" | ")})`);
  check(asked().length === 0, "and none of them asked Mojang");

  // The control: the answer in the page's memory (what a finished sign-in leaves) is what opens the gate, and
  // the requests this test watches for do appear then.
  await page(`(await import("/account.js")).accountSignInOwned({ name: "Steve_1", uuid: "069a79f444e94726a5befca90e38aaf5", owned: true }); (await import("/gate.js")).gateRefresh();`);
  await sleep(2000);
  const fetched = asked();
  check(fetched.some((line) => line.includes(" /mojang-assets/")), `control: with the answer in memory the page fetches Mojang's assets (${fetched.length} requests)`);
  await page(`await (await import("/harness.js")).harnessClear();`);
  await pressPlay();
  const download = asked();
  check(download.some((url) => url.startsWith("https://piston-meta.mojang.com/")), `control: and Play asks Mojang for the game (${download[0] ?? "nothing"})`);
  await browser.send("Page.reload");
  await sleep(500);
  await open();
  check((await page(`return (await import("/account.js")).accountLoad()?.owned`)) === false, "control: a reload forgets the answer");
} finally {
  await browser.close();
  server.close();
}
console.log(failed ? `gate-check: ${failed} failed` : "gate-check: ok");
process.exit(failed ? 1 : 0);
