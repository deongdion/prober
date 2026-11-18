"""Generates engine/data/android-res.bin from jadx's Android framework resource data.

Usage: python tools/gen_android_res.py <jadx checkout>

Reads jadx-core/src/main/resources/android/{res-map.txt, attrs.xml, attrs_manifest.xml}
(Apache-2.0, from the Android SDK) and writes one raw-deflated UTF-8 text file:

    R <id hex8> <type>/<name>          framework resource names, by id
    A <attr> <enum|flag> <value>=<name> ...   value names of framework attributes

Later A lines replace earlier ones for the same attribute, as in jadx.
"""
import pathlib
import sys
import xml.etree.ElementTree as ET
import zlib

src = pathlib.Path(sys.argv[1]) / "jadx-core/src/main/resources/android"
out = pathlib.Path(__file__).resolve().parent.parent / "engine/data/android-res.bin"

lines = []
for line in (src / "res-map.txt").read_text(encoding="utf-8").splitlines():
    if not line.strip():
        continue
    rid, name = line.split("=", 1)
    lines.append(f"R {int(rid, 16):08x} {name}")

attrs = {}
for f in ["attrs.xml", "attrs_manifest.xml"]:
    root = ET.parse(src / f).getroot()
    for attr in root.iter("attr"):
        name = attr.get("name")
        values = []
        kind = None
        for child in attr:
            if child.tag in ("enum", "flag"):
                kind = kind or child.tag
                v = child.get("value")
                if v is None:
                    continue
                values.append((int(v, 0) & 0xFFFFFFFF, child.get("name")))
        if name and kind and values:
            attrs[name] = (kind, values)
for name in sorted(attrs):
    kind, values = attrs[name]
    lines.append(f"A {name} {kind} " + " ".join(f"{v:x}={n}" for v, n in values))

data = ("\n".join(lines) + "\n").encode("utf-8")
c = zlib.compressobj(9, zlib.DEFLATED, -15)
out.write_bytes(c.compress(data) + c.flush())
print(f"{len(lines)} lines, {len(data)} -> {out.stat().st_size} bytes")
