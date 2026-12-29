// The single-file page's start. This file is appended after the wasm-bindgen glue
// (wrapped as `makeGlue()`, so each Play gets an instance of its own) and the page's
// modules (relays, settings, uploads, profile, session, launcher, core) with their imports
// and exports removed. The WebAssembly is in the page, as base64 in an inert
// <script data-blob="..."> element, gzip-compressed. No Minecraft file is: the game's files
// are downloaded from Mojang by the player's browser (harness.js).

(function () {
  const params = new URLSearchParams(location.search);

  // Native where the browser has it (several times faster than the loop on a large blob).
  function base64Bytes(text) {
    if (Uint8Array.fromBase64) return Uint8Array.fromBase64(text);
    const binary = atob(text);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }

  // An embedded blob as a stream of its bytes, or nothing if the page has none. One
  // piece is decoded at a time and its text dropped at once, and nothing holds the
  // whole compressed blob: a phone's browser ends a tab that uses too much memory,
  // and the game's code and data are hundreds of megabytes unpacked.
  function blobStream(name) {
    const parts = [...document.querySelectorAll(`script[data-blob="${name}"]`)].sort(
      (a, b) => Number(a.dataset.index) - Number(b.dataset.index),
    );
    if (parts.length === 0) return undefined;
    const { gzip, rawSize, size } = parts[0].dataset;
    let next = 0;
    const packed = new ReadableStream({
      pull(controller) {
        const part = parts[next++];
        const bytes = base64Bytes(part.textContent);
        part.remove();
        controller.enqueue(bytes);
        if (next === parts.length) controller.close();
      },
    });
    return {
      size: Number(gzip ? rawSize : size),
      stream: gzip ? packed.pipeThrough(new DecompressionStream("gzip")) : packed,
    };
  }

  // The bytes of an embedded blob, in one array of the right size from the start.
  async function readBlob(name) {
    const blob = blobStream(name);
    if (!blob) return undefined;
    const out = new Uint8Array(blob.size);
    const reader = blob.stream.getReader();
    let at = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      out.set(value, at);
      at += value.length;
    }
    if (at !== out.length) throw new Error(`this page's ${name} is damaged: ${at} of ${out.length} bytes`);
    return out;
  }

  // The WebAssembly is compiled once; every instance (the launcher's own, one per
  // Play) comes from the compiled module with glue of its own.
  let compiled = null;
  // Games built with native mods in them (native.js) are not in this page: they are fetched from
  // their address (an http(s) page; file:// cannot fetch), compiled once each.
  const builds = new Map();
  boot({
    makeInstance: async (options) => {
      if (options?.local) {
        const id = `local:${options.local.key}`;
        let build = builds.get(id);
        if (!build) {
          build = { source: options.local.source, module: await WebAssembly.compile(options.local.wasm) };
          builds.set(id, build);
        }
        const wasm = new Function(`${build.source}\nreturn wasm_bindgen;`)();
        await wasm({ module_or_path: build.module });
        return wasm;
      }
      if (options?.pkg) {
        let build = builds.get(options.pkg);
        if (!build) {
          const [source, module] = await Promise.all([
            fetch(`${options.pkg}horizon_client_web.js`).then((r) => r.text()),
            WebAssembly.compileStreaming(fetch(`${options.pkg}horizon_client_web_bg.wasm`)),
          ]);
          build = { source, module };
          builds.set(options.pkg, build);
        }
        const wasm = new Function(`${build.source}\nreturn wasm_bindgen;`)();
        await wasm({ module_or_path: build.module });
        return wasm;
      }
      if (!compiled) {
        const blob = blobStream("wasm");
        if (!blob) throw new Error("this page has no WebAssembly inside");
        // Compiled as it unpacks: the unpacked code is never held in one piece.
        compiled = await WebAssembly.compileStreaming(
          new Response(blob.stream, { headers: { "content-type": "application/wasm" } }),
        );
      }
      const wasm = makeGlue();
      await wasm({ module_or_path: compiled });
      return wasm;
    },
    // Horizon's game data package, when the page was built with one (build-single.py checks it holds no
    // Mojang file). Mojang's files are the ones the player's browser downloaded from Mojang, and Play takes them
    // in (session.js, harness.js).
    loadResources: async (show) => {
      show("unpacking the game data…");
      return readBlob("package");
    },
    params,
  });
})();
