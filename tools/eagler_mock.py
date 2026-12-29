#!/usr/bin/env python3
"""A stand-in for an EaglerXServer plugin, for testing the browser client.

Speaks the plugin's WebSocket side as horizon_protocol::eagler expects it
(Eagler protocol 5: version exchange, login, MOTD query) and then bridges the
player to a plain TCP Minecraft server, doing the handshake, login start and
login acknowledgement itself as the real proxy does.

    python3 tools/eagler_mock.py [--listen 127.0.0.1:25590] [--backend 127.0.0.1:25574]
                                 [--deny REASON] [--icon]

The backend must be offline-mode (target/debug/examples/offline_server).
Standard library only.
"""
import argparse
import asyncio
import base64
import hashlib
import os
import struct
import json

GUID = b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"


def varint(n):
    out = bytearray()
    n &= 0xFFFFFFFF
    while True:
        if n & ~0x7F == 0:
            out.append(n)
            return bytes(out)
        out.append((n & 0x7F) | 0x80)
        n >>= 7


def mc_string(s):
    b = s.encode()
    return varint(len(b)) + b


def offline_uuid(name):
    d = bytearray(hashlib.md5(("OfflinePlayer:" + name).encode()).digest())
    d[6] = (d[6] & 0x0F) | 0x30
    d[8] = (d[8] & 0x3F) | 0x80
    return bytes(d)


async def ws_read(reader):
    """The next (opcode, payload) of a client frame; joins fragments."""
    message = b""
    opcode = None
    while True:
        h = await reader.readexactly(2)
        fin, op = h[0] & 0x80, h[0] & 0x0F
        masked, n = h[1] & 0x80, h[1] & 0x7F
        if n == 126:
            n = struct.unpack(">H", await reader.readexactly(2))[0]
        elif n == 127:
            n = struct.unpack(">Q", await reader.readexactly(8))[0]
        mask = await reader.readexactly(4) if masked else b"\0\0\0\0"
        data = bytearray(await reader.readexactly(n))
        for i in range(n):
            data[i] ^= mask[i % 4]
        if op in (8, 9, 10):
            return op, bytes(data)
        if opcode is None:
            opcode = op
        message += bytes(data)
        if fin:
            return opcode, message


def ws_frame(opcode, payload):
    n = len(payload)
    head = bytes([0x80 | opcode])
    if n < 126:
        head += bytes([n])
    elif n < 65536:
        head += bytes([126]) + struct.pack(">H", n)
    else:
        head += bytes([127]) + struct.pack(">Q", n)
    return head + payload


async def handle(reader, writer, args):
    request = await reader.readuntil(b"\r\n\r\n")
    headers = {}
    for line in request.decode().split("\r\n")[1:]:
        if ":" in line:
            k, v = line.split(":", 1)
            headers[k.strip().lower()] = v.strip()
    key = headers.get("sec-websocket-key", "")
    accept = base64.b64encode(hashlib.sha1(key.encode() + GUID).digest()).decode()
    writer.write(
        (
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
            f"Connection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        ).encode()
    )
    await writer.drain()

    def send(payload, text=False):
        writer.write(ws_frame(1 if text else 2, payload.encode() if text else payload))

    async def message():
        while True:
            op, data = await ws_read(reader)
            if op == 8:
                raise EOFError
            if op == 9:
                writer.write(ws_frame(10, data))
                continue
            if op in (1, 2):
                return op, data

    try:
        op, data = await message()
        if op == 1:  # the MOTD query
            data_obj = {"motd": ["Eagler mock", "bridging to Horizon"], "online": 1, "max": 20, "players": ["Alex"]}
            if args.icon:
                data_obj["icon"] = True
            send(json.dumps({"name": "EaglerMock", "type": "motd", "data": data_obj}), text=True)
            if args.icon:
                px = bytearray()
                for y in range(64):
                    for x in range(64):
                        px += bytes([x * 4, y * 4, 128, 255])
                send(bytes(px))
            await writer.drain()
            await message()
            return
        # CLIENT_VERSION
        assert data[0] == 0x01, data[:4]
        send(bytes([0x02, 0, 5, 0x03, 0x09, 5]) + b"Mock!" + bytes([1]) + b"1" + bytes([0, 0, 0, 0]))
        await writer.drain()
        op, data = await message()
        assert data[0] == 0x04
        n = data[1]
        name = data[2 : 2 + n].decode()
        if args.deny:
            reason = json.dumps({"text": args.deny}).encode()
            send(bytes([0x06]) + struct.pack(">H", len(reason)) + reason)
            await writer.drain()
            return
        uuid = offline_uuid(name)
        send(bytes([0x05, len(name)]) + name.encode() + uuid + bytes([0, 0]))
        await writer.drain()
        # PROFILE_DATA (optional) then FINISH_LOGIN
        while True:
            op, data = await message()
            if data[0] == 0x07:
                print("profile data:", data[1], "entries,", len(data), "bytes", flush=True)
            if data[0] == 0x08:
                break
        host, port = args.backend.rsplit(":", 1)
        br, bw = await asyncio.open_connection(host, int(port))
        # handshake (login intent), login start
        hs = varint(0) + varint(777) + mc_string("mock") + struct.pack(">H", 25565) + varint(2)
        bw.write(varint(len(hs)) + hs)
        ls = varint(0) + mc_string(name) + uuid
        bw.write(varint(len(ls)) + ls)
        await bw.drain()
        # relay login until LoginFinished, answering the acknowledgement; the
        # backend may set compression, which the mock does not support.
        async def read_frame():
            n, shift = 0, 0
            while True:
                b = (await br.readexactly(1))[0]
                n |= (b & 0x7F) << shift
                shift += 7
                if not b & 0x80:
                    break
            return await br.readexactly(n)

        frame = await read_frame()
        assert frame[0] == 0x02, f"expected LoginFinished, got {frame[0]:#x}"
        ack = varint(3)
        bw.write(varint(len(ack)) + ack)
        await bw.drain()
        send(bytes([0x09]))
        await writer.drain()

        async def down():
            while True:
                f = await read_frame()
                send(f)
                await writer.drain()

        async def up():
            while True:
                op, data = await message()
                if data and data[0] == 0xEE:
                    # a plugin message: answer texture requests with presets
                    if len(data) > 2 and data[1] == 0x03:
                        req = data[2]
                        send(bytes([0xEE, 0x05, req, 0, 0]))
                        await writer.drain()
                    continue
                bw.write(varint(len(data)) + data)
                await bw.drain()

        await asyncio.gather(down(), up())
    except (EOFError, asyncio.IncompleteReadError, ConnectionError):
        pass
    finally:
        writer.close()


async def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--listen", default="127.0.0.1:25590")
    ap.add_argument("--backend", default="127.0.0.1:25574")
    ap.add_argument("--deny")
    ap.add_argument("--icon", action="store_true")
    args = ap.parse_args()
    host, port = args.listen.rsplit(":", 1)
    server = await asyncio.start_server(lambda r, w: handle(r, w, args), host, int(port))
    print(f"eagler mock on ws://{args.listen}/ -> {args.backend}", flush=True)
    async with server:
        await server.serve_forever()


asyncio.run(main())
