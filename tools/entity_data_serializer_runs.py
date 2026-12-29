#!/usr/bin/env python3
"""The `entity_data_serializer` remap of an older release against the pinned one (docs/version-ports.md).

EntityDataSerializers numbers its serializers in registration order and is not a registry, so no data
generator report has it; adapter.rs sets it by hand per release. This reads that order out of the release's
server jar (the static initialiser's `register(SERIALIZER)` calls, named through Mojang's mappings) and prints
the `Remap::Runs` `up` and `down` tables against the pinned numbering in
crates/horizon-protocol/src/entity_data.rs, plus the serializers only one side has.

    python3 tools/entity_data_serializer_runs.py 1.21.8

The jar and mappings go to a temporary folder, deleted afterwards. Needs `javap` and network access to
Mojang. Releases from 26.1 on are not obfuscated and need no mappings (they are not needed: the pinned
numbering is read from the repository).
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

ROOT = Path(__file__).resolve().parents[1]
MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
CLASS = "net.minecraft.network.syncher.EntityDataSerializers"


def fetch_json(url):
    with urllib.request.urlopen(url, timeout=30) as r:
        return json.load(r)


def pinned():
    """{name: id} of the pinned numbering: `pub mod serializer` in entity_data.rs."""
    source = (ROOT / "crates/horizon-protocol/src/entity_data.rs").read_text()
    block = source[source.index("pub mod serializer {"):]
    block = block[: block.index("\n}\n")]
    return {m.group(1): int(m.group(2)) for m in re.finditer(r"pub const (\w+): i32 = (\d+);", block)}


def registration_order(release):
    work = Path(tempfile.mkdtemp(prefix="serializers-"))
    try:
        versions = {v["id"]: v["url"] for v in fetch_json(MANIFEST)["versions"]}
        downloads = fetch_json(versions[release])["downloads"]
        outer = work / "server.jar"
        urllib.request.urlretrieve(downloads["server"]["url"], outer)
        with zipfile.ZipFile(outer) as z:  # the bundler holds the real server jar
            inner = next((n for n in z.namelist() if re.fullmatch(r"META-INF/versions/[^/]+/server-.*\.jar", n)), None)
            jar = work / "inner.jar"
            jar.write_bytes(z.read(inner) if inner else outer.read_bytes())
        names, cls, registry, inside = {}, None, None, False
        if "server_mappings" in downloads:
            mappings = work / "mappings.txt"
            urllib.request.urlretrieve(downloads["server_mappings"]["url"], mappings)
            for line in mappings.read_text().splitlines():
                if line.startswith("#"):
                    continue
                if not line.startswith(" "):
                    inside = line.startswith(CLASS + " ")
                    if inside:
                        cls = line.split(" -> ")[1].rstrip(":")
                elif inside and "(" not in line:
                    m = re.match(r"\s*\S+ (\w+) -> (\w+)", line)
                    if m:
                        names[m.group(2)] = m.group(1)
                        if m.group(1) == "SERIALIZERS":
                            registry = m.group(2)
        else:
            cls = CLASS
        listing = subprocess.run(["javap", "-c", "-p", "-cp", str(jar), cls], capture_output=True, text=True).stdout
        order, pending = [], None
        for line in listing.splitlines():
            g = re.search(r"getstatic\s+#\d+\s+// Field (\w+):L([\w/$.]+);", line)
            if g and g.group(1) != registry:
                pending = (g.group(1), g.group(2))
                continue
            c = re.search(r"invokestatic\s+#\d+\s+// Method (?:[\w/$.]+\.)?\w+:\(L([\w/$.]+);\)V", line)
            if c and pending and c.group(1) == pending[1]:
                order.append(names.get(pending[0], pending[0]))
            pending = None
        return order
    finally:
        shutil.rmtree(work, ignore_errors=True)


def runs(pairs):
    """[(from, to, length)] collapsing consecutive ids that map to consecutive ids."""
    out = []
    for a, b in sorted(pairs):
        if out and out[-1][0] + out[-1][2] == a and out[-1][1] + out[-1][2] == b:
            out[-1][2] += 1
        else:
            out.append([a, b, 1])
    return [tuple(r) for r in out]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    release = sys.argv[1]
    old, new = registration_order(release), pinned()
    print(f"{release}: {len(old)} serializers; the pinned version has {len(new)}")
    up = [(i, new[n]) for i, n in enumerate(old) if n in new]
    print("up:  ", runs(up))
    print("down:", runs([(b, a) for a, b in up]))
    print("only in", release + ":", [n for n in old if n not in new])
    print("only in the pinned version:", [n for n in new if n not in old])


if __name__ == "__main__":
    main()
