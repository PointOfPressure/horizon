#!/usr/bin/env python3
"""A packets report for a release whose data generator has none (1.20.6 and older), read out of its server jar.

    python3 tools/packet_ids_from_jar.py 1.20.6 /tmp/versions/1.20.6/datagen/reports/packets.json

The data generator only writes `packets.json` from 1.21. Before that, the packets of each connection state are
still registered in order (each `*Protocols` class lists the `*PacketTypes` constants it adds, and a packet's id is
its place in that list), so the report is rebuilt from the bytecode: the names from the `*PacketTypes` constants'
static initialiser, the order from the registration methods, the direction from which factory made the constant.
The output is shaped like the generator's: {state: {direction: {"minecraft:name": {"protocol_id": n}}}}, which
generate_packet_id_adapter.py reads. Run on 1.21.1, where the generator has a report, it reproduces it exactly
(tests/test_packet_ids_from_jar.py checks that when the data is there).

Needs `javap` and network access to Mojang; the jar and the mappings go to a temporary folder. The jars of 1.20.5
and later are obfuscated, so the names come through Mojang's mappings; releases from 1.20.5 on register their packets
this way. Older ones (a `ConnectionProtocol` enum) are not handled.
"""
import json
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile
from pathlib import Path

MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
PACKAGE = "net.minecraft.network.protocol"
STATES = {
    "handshake": ("handshake", "Handshake"),
    "status": ("status", "Status"),
    "login": ("login", "Login"),
    "configuration": ("configuration", "Configuration"),
    "play": ("game", "Game"),
}


def fetch_json(url):
    with urllib.request.urlopen(url, timeout=30) as r:
        return json.load(r)


def read_mappings(path):
    """({deobfuscated class: obfuscated}, {deobfuscated class: {deobfuscated method: obfuscated}})."""
    classes, methods, current = {}, {}, None
    for line in Path(path).read_text().splitlines():
        if line.startswith("#"):
            continue
        if not line.startswith(" "):
            deob, obf = line.rstrip(":").split(" -> ")
            classes[deob] = obf
            current = deob
        elif "(" in line:
            m = re.match(r"\s+(?:\d+:\d+:)*\S+ (\w+)\(.*\) -> (\w+)", line)
            if m:
                methods.setdefault(current, {})[m.group(1)] = m.group(2)
    return classes, methods


def javap(jar, cls):
    out = subprocess.run(["javap", "-c", "-p", "-cp", str(jar), cls], capture_output=True, text=True).stdout
    methods, name = {}, None
    for line in out.splitlines():
        if re.match(r"^  \S.*\);$", line) or re.match(r"^  static \{\};", line):
            name = line.strip()
            methods[name] = []
        elif name is not None:
            methods[name].append(line)
    return methods


def packet_types(jar, classes, methods, deob):
    """{field: (name, direction)} of a `*PacketTypes` class, from its static initialiser."""
    obf = classes[deob]
    factories = {methods.get(deob, {}).get("createClientbound"): "clientbound", methods.get(deob, {}).get("createServerbound"): "serverbound"}
    found, name = {}, None
    for line in javap(jar, obf).get("static {};", []):
        s = re.search(r'// String (\w+)$', line)
        if s:
            name = s.group(1)
        f = re.search(r"invokestatic\s+#\d+\s+// Method (?:[\w/$.]+\.)?(\w+):\(Ljava/lang/String;\)", line)
        if f:
            direction = factories.get(f.group(1))
        p = re.search(r"putstatic\s+#\d+\s+// Field (\w+):", line)
        if p and name:
            found[p.group(1)] = (name, direction)
            name = None
    return found


def registration_order(jar, type_classes, obf_protocols):
    """For each method of a `*Protocols` class, the packet type constants it uses, in order, as (class, field):
    the state's own `*PacketTypes` and the shared ones (common, cookie, ping)."""
    result = []
    pattern = re.compile(r"getstatic\s+#\d+\s+// Field (" + "|".join(re.escape(c) for c in type_classes) + r")\.(\w+):")
    for lines in javap(jar, obf_protocols).values():
        used = [(m.group(1), m.group(2)) for line in lines if (m := pattern.search(line))]
        if used:
            result.append(used)
    return result


def build(release, out):
    work = Path(tempfile.mkdtemp(prefix="packet-ids-"))
    try:
        versions = {v["id"]: v["url"] for v in fetch_json(MANIFEST)["versions"]}
        downloads = fetch_json(versions[release])["downloads"]
        outer = work / "server.jar"
        urllib.request.urlretrieve(downloads["server"]["url"], outer)
        with zipfile.ZipFile(outer) as z:
            inner = next((n for n in z.namelist() if re.fullmatch(r"META-INF/versions/[^/]+/server-.*\.jar", n)), None)
            jar = work / "inner.jar"
            jar.write_bytes(z.read(inner) if inner else outer.read_bytes())
        urllib.request.urlretrieve(downloads["server_mappings"]["url"], work / "mappings.txt")
        classes, methods = read_mappings(work / "mappings.txt")
        report = {}
        # Every constant of every packet types class, by (obfuscated class, field).
        types = {}
        shared = [f"{PACKAGE}.common.CommonPacketTypes", f"{PACKAGE}.cookie.CookiePacketTypes", f"{PACKAGE}.ping.PingPacketTypes"]
        for deob in shared + [f"{PACKAGE}.{p}.{n}PacketTypes" for p, n in STATES.values()]:
            if deob in classes:
                for field, entry in packet_types(jar, classes, methods, deob).items():
                    types[(classes[deob], field)] = entry
        type_classes = sorted({c for c, _ in types})
        for state, (package, prefix) in STATES.items():
            protocols_name = f"{PACKAGE}.{package}.{prefix}Protocols"
            if protocols_name not in classes:
                sys.exit(f"{release} has no {protocols_name}: it does not register its packets this way")
            report[state] = {"clientbound": {}, "serverbound": {}}
            for used in registration_order(jar, type_classes, classes[protocols_name]):
                used = [u for u in used if u in types]
                if not used:
                    continue
                direction = types[used[0]][1]
                names = []
                for u in used:
                    name = types[u][0]
                    # The bundle is not a packet of its own: it adds the delimiter that opens the list.
                    if name == "bundle":
                        name = "bundle_delimiter"
                    if name not in names:
                        names.append(name)
                report[state][direction] = {f"minecraft:{n}": {"protocol_id": i} for i, n in enumerate(names)}
        Path(out).parent.mkdir(parents=True, exist_ok=True)
        Path(out).write_text(json.dumps(report, indent=2, sort_keys=True))
        return report
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    report = build(sys.argv[1], sys.argv[2])
    for state, directions in report.items():
        print(state, {d: len(p) for d, p in directions.items()})


if __name__ == "__main__":
    main()
