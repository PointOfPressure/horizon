// zipRead over more entries than it inflates at once: every entry, in the directory's order, and a
// damaged one refused.
import assert from "node:assert/strict";
import { deflateRawSync } from "node:zlib";
import { zipRead } from "../zip.js";

// A zip of `entries` ([name, text, declared size]); odd ones stored, even ones deflated.
function zip(entries) {
  const locals = [];
  const central = [];
  let offset = 0;
  entries.forEach(([name, text, declared], i) => {
    const method = i % 2 ? 0 : 8;
    const full = Buffer.from(text);
    const data = method ? deflateRawSync(full) : full;
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(name.length, 26);
    const record = Buffer.alloc(46);
    record.writeUInt32LE(0x02014b50, 0);
    record.writeUInt16LE(method, 10);
    record.writeUInt32LE(data.length, 20);
    record.writeUInt32LE(declared ?? full.length, 24);
    record.writeUInt16LE(name.length, 28);
    record.writeUInt32LE(offset, 42);
    locals.push(local, Buffer.from(name), data);
    central.push(record, Buffer.from(name));
    offset += 30 + name.length + data.length;
  });
  const directory = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(offset, 16);
  return new Uint8Array(Buffer.concat([...locals, directory, end]));
}

const entries = Array.from({ length: 150 }, (_, i) => [`data/${i}.json`, `entry ${i} `.repeat(i + 1)]);
const files = await zipRead(zip(entries));
assert.deepEqual([...files.keys()], entries.map(([name]) => name));
for (const [name, text] of entries) assert.equal(Buffer.from(files.get(name)).toString(), text);
await assert.rejects(zipRead(zip([...entries, ["bad", "short", 99]])), /damaged zip entry bad/);
// One that unpacks to more than it declares is refused too.
await assert.rejects(zipRead(zip([["big", "x".repeat(1 << 20), 4]])), /damaged zip entry big/);
console.log("zip-check: ok");
