#!/usr/bin/env node
// A fake Minecraft server that answers the server-list ping, for testing the
// browser client and horizon-web-proxy without a real server.
//
//   node web/tests/fake-server.mjs [port] [motd]
//
// It implements the status protocol on its own (VarInt framing, handshake,
// status request, ping), independently of Horizon's Rust code, so the browser
// build is checked against a second implementation. Login is not implemented:
// a client that asks to log in is disconnected.

import { createServer } from "node:net";

const port = Number(process.argv[2] ?? 25570);
const motd = process.argv[3] ?? "Horizon test server";

function varint(value) {
  const bytes = [];
  do {
    let byte = value & 0x7f;
    value >>>= 7;
    if (value) byte |= 0x80;
    bytes.push(byte);
  } while (value);
  return Buffer.from(bytes);
}

function readVarint(buffer, at) {
  let value = 0;
  for (let i = 0; i < 5; i++) {
    if (at + i >= buffer.length) return null;
    const byte = buffer[at + i];
    value |= (byte & 0x7f) << (7 * i);
    if (!(byte & 0x80)) return [value, at + i + 1];
  }
  throw new Error("VarInt too long");
}

function packet(id, payload) {
  const body = Buffer.concat([varint(id), payload]);
  return Buffer.concat([varint(body.length), body]);
}

function string(text) {
  const bytes = Buffer.from(text, "utf8");
  return Buffer.concat([varint(bytes.length), bytes]);
}

const status = {
  version: { name: "26.4.1", protocol: 779 },
  players: {
    max: 20,
    online: 3,
    sample: [{ name: "Alex", id: "00000000-0000-0000-0000-000000000001" }],
  },
  description: { text: motd },
};

createServer((socket) => {
  let buffer = Buffer.alloc(0);
  let state = "handshake";
  socket.setNoDelay(true);
  socket.on("error", () => {});
  socket.on("data", (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    for (;;) {
      const length = readVarint(buffer, 0);
      if (!length || buffer.length < length[1] + length[0]) return;
      const body = buffer.subarray(length[1], length[1] + length[0]);
      buffer = buffer.subarray(length[1] + length[0]);
      const [id, at] = readVarint(body, 0);
      const payload = body.subarray(at);
      if (state === "handshake" && id === 0) {
        const [protocol, a] = readVarint(payload, 0);
        const [hostLength, b] = readVarint(payload, a);
        const intent = readVarint(payload, b + hostLength + 2)[0];
        console.log(`handshake: protocol ${protocol}, intent ${intent}`);
        if (intent !== 1) return socket.end();
        state = "status";
      } else if (state === "status" && id === 0) {
        socket.write(packet(0, string(JSON.stringify(status))));
      } else if (state === "status" && id === 1) {
        socket.write(packet(1, payload));
      } else {
        return socket.end();
      }
    }
  });
}).listen(port, "127.0.0.1", () => console.log(`fake server on 127.0.0.1:${port}`));
