// A small zip reader for the builds the web native mods workflow publishes (native.js): stored or
// deflate entries, no encryption, no zip64. Names are checked so a build cannot name a path outside
// itself. Deflate goes through the browser's DecompressionStream.
const ZIP_MAX_TOTAL = 512 * 1024 * 1024;

function zipU16(view, at) {
  return view.getUint16(at, true);
}
function zipU32(view, at) {
  return view.getUint32(at, true);
}

// Written straight into the stream: a Blob per entry cost more than inflating the thousands of small ones.
// Stops as soon as more than `full` bytes come out: an entry that declares a small size and unpacks to gigabytes
// must not be held in memory before it is refused.
async function zipInflate(data, full, name) {
  const stream = new DecompressionStream("deflate-raw");
  const writer = stream.writable.getWriter();
  // A damaged entry is reported by the reading side.
  writer.write(data).catch(() => {});
  writer.close().catch(() => {});
  const reader = stream.readable.getReader();
  const chunks = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > full) {
      reader.cancel().catch(() => {});
      throw new Error(`damaged zip entry ${name}`);
    }
    chunks.push(value);
  }
  const out = new Uint8Array(size);
  let at = 0;
  for (const chunk of chunks) {
    out.set(chunk, at);
    at += chunk.length;
  }
  return out;
}

// Entries inflating at once: one at a time spends most of the time between the stream's tasks.
const ZIP_PARALLEL = 64;

// The files of a zip as a Map of name -> Uint8Array. `keep(name)` picks the entries to read at all: the others are
// neither inflated nor counted (the client jar is 41 MB of which the game uses a fraction).
export async function zipRead(bytes, keep = () => true) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let end = -1;
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 22 - 65535); i--) {
    if (zipU32(view, i) === 0x06054b50) {
      end = i;
      break;
    }
  }
  if (end < 0) throw new Error("not a zip file (no end of directory)");
  const count = zipU16(view, end + 10);
  let at = zipU32(view, end + 16);
  const files = new Map();
  let pending = [];
  const finish = async () => {
    const inflated = await Promise.all(pending.map((entry) => entry.data));
    pending.forEach(({ name, full }, i) => {
      if (inflated[i].length !== full) throw new Error(`damaged zip entry ${name}`);
      files.set(name, inflated[i]);
    });
    pending = [];
  };
  let total = 0;
  const decoder = new TextDecoder();
  for (let n = 0; n < count; n++) {
    if (zipU32(view, at) !== 0x02014b50) throw new Error("damaged zip directory");
    const flags = zipU16(view, at + 8);
    const method = zipU16(view, at + 10);
    const size = zipU32(view, at + 20);
    const full = zipU32(view, at + 24);
    const nameLength = zipU16(view, at + 28);
    const extraLength = zipU16(view, at + 30);
    const commentLength = zipU16(view, at + 32);
    const local = zipU32(view, at + 42);
    const name = decoder.decode(bytes.subarray(at + 46, at + 46 + nameLength));
    at += 46 + nameLength + extraLength + commentLength;
    if (name.endsWith("/")) continue;
    if (flags & 1) throw new Error("encrypted zip entries are not supported");
    if (size === 0xffffffff || full === 0xffffffff) throw new Error("zip64 is not supported");
    if (name.startsWith("/") || name.includes("\\") || name.split("/").some((p) => p === ".." || p === "")) {
      throw new Error(`unsafe path in zip: ${name}`);
    }
    if (!keep(name)) continue;
    total += full;
    if (total > ZIP_MAX_TOTAL) throw new Error("zip expands beyond 512 MiB");
    if (zipU32(view, local) !== 0x04034b50) throw new Error("damaged zip entry");
    const start = local + 30 + zipU16(view, local + 26) + zipU16(view, local + 28);
    const data = bytes.subarray(start, start + size);
    if (method !== 0 && method !== 8) throw new Error(`zip method ${method} is not supported`);
    // The name takes its place in the Map now: callers see the directory's order.
    files.set(name, data);
    pending.push({ name, full, data: method === 8 ? zipInflate(data, full, name) : data });
    if (pending.length === ZIP_PARALLEL) await finish();
  }
  await finish();
  return files;
}
