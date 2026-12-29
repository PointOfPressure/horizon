#!/usr/bin/env node
// The pass-through for Mojang's asset host (web/mojang-assets-worker.js): it forwards exactly one kind of request,
// to exactly one host, and keeps nothing. No network: the upstream fetch is a stand-in.
//
//   node web/tests/mojang-assets-worker-check.mjs
import assert from "node:assert/strict";
import { mojangAssetsHandle, mojangBatchHandle } from "../mojang-assets-worker.js";

const hash = "ab" + "c".repeat(38);
const seen = [];
const upstream = (status = 200, body = "OGG") => async (url, options) => {
  seen.push({ url, options });
  return new Response(status === 200 ? body : "no", { status, headers: status === 200 ? { "Content-Length": String(body.length) } : {} });
};
const ask = (path, method = "GET", fetcher = upstream()) => mojangAssetsHandle(new Request(`https://playhorizon.dev${path}`, { method }), fetcher);

// The one allowed request goes to Mojang's host, and the answer is not cacheable.
let response = await ask(`/mojang-assets/ab/${hash}`);
assert.equal(response.status, 200);
assert.equal(await response.text(), "OGG");
assert.equal(seen.at(-1).url, `https://resources.download.minecraft.net/ab/${hash}`);
// A redirect from upstream is neither followed nor passed on. ("manual" is the mode a Worker has for that: with
// "error" the fetch itself throws there, and every request ended in a 502.)
assert.equal(seen.at(-1).options.redirect, "manual");
const elsewhere = async () => new Response(null, { status: 302, headers: { Location: "https://evil.example/x" } });
response = await ask(`/mojang-assets/ab/${hash}`, "GET", elsewhere);
assert.equal(response.status, 502);
assert.equal(response.headers.get("Location"), null);
response = await ask(`/mojang-assets/ab/${hash}`);
assert.equal(response.headers.get("Cache-Control"), "no-store");
assert.equal(response.headers.get("Content-Length"), "3");
assert.equal(response.headers.get("X-Content-Type-Options"), "nosniff");

// HEAD asks upstream with HEAD and returns no body.
response = await ask(`/mojang-assets/ab/${hash}`, "HEAD");
assert.equal(response.status, 200);
assert.equal(seen.at(-1).options.method, "HEAD");
assert.equal(await response.text(), "");

// Everything else is refused before Mojang is contacted.
seen.length = 0;
for (const path of [
  "/",
  "/mojang-assets/",
  `/mojang-assets/ab/${hash}/extra`,
  `/mojang-assets/ab/${hash}.ogg`,
  `/mojang-assets/ab/${"C".repeat(40)}`, // upper case
  `/mojang-assets/ab/${"c".repeat(39)}`, // too short
  `/mojang-assets/zz/${hash}`,
  `/mojang-assets/cd/${hash}`, // the folder is not the hash's first two digits
  `/mojang-assets/ab%2f${hash}`, // an encoded slash does not make the two parts
  `/other/ab/${hash}`,
]) {
  assert.equal((await ask(path)).status, 404, path);
}
for (const method of ["POST", "PUT", "DELETE", "PATCH"]) {
  response = await mojangAssetsHandle(new Request(`https://playhorizon.dev/mojang-assets/ab/${hash}`, { method, body: "x" }), upstream());
  assert.equal(response.status, 405, method);
  assert.equal(response.headers.get("Allow"), "GET, HEAD");
}
assert.equal(seen.length, 0, "a refused request never reaches Mojang");

// Upstream trouble: a missing file is 404, anything else (and an unreachable host) is 502, never a body of Mojang's error page.
assert.equal((await ask(`/mojang-assets/ab/${hash}`, "GET", upstream(404))).status, 404);
assert.equal((await ask(`/mojang-assets/ab/${hash}`, "GET", upstream(500))).status, 502);
assert.equal((await ask(`/mojang-assets/ab/${hash}`, "GET", async () => { throw new Error("down"); })).status, 502);

// A batch: the files in the order asked, a missing one marked, and only well-formed names.
{
  const names = Array.from({ length: 12 }, (_, i) => i.toString(16).padStart(40, "0"));
  const files = async (url) => (url.endsWith(names[3]) ? new Response("no", { status: 404 }) : new Response(url.slice(-2).repeat(3)));
  const batch = (h, method = "GET") => mojangBatchHandle(new Request(`https://playhorizon.dev/mojang-assets/batch?h=${h}`, { method }), files);
  const all = new Uint8Array(await (await batch(names.join(","))).arrayBuffer());
  const view = new DataView(all.buffer);
  let at = 0;
  for (const [i, name] of names.entries()) {
    const size = view.getUint32(at);
    at += 4;
    if (i === 3) {
      assert.equal(size, 0xffffffff);
      continue;
    }
    assert.equal(new TextDecoder().decode(all.slice(at, at + size)), name.slice(-2).repeat(3));
    at += size;
  }
  assert.equal(at, all.length);
  assert.equal((await batch("")).status, 400);
  assert.equal((await batch("../x")).status, 400);
  assert.equal((await batch(Array(49).fill(hash).join(","))).status, 400);
  assert.equal((await batch(hash, "POST")).status, 405);
}

console.log("mojang-assets-worker-check: ok");
