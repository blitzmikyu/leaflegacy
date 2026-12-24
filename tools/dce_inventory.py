#!/usr/bin/env python3
"""Inventory the DCE media archives: names, shapes, format magics."""
import struct
import sys
import collections

def parse_ar10_index(path):
    data = open(path, "rb").read()
    assert data[:4] == b"ar10", path
    count, data_base, key = struct.unpack_from("<IIB", data, 4)
    pos = 13
    names = []
    for _ in range(count):
        end = data.index(b"\x00", pos)
        name = data[pos:end].decode("cp932", errors="replace")
        pos = end + 1
        rel = struct.unpack_from("<I", data, pos)[0]
        pos += 4
        names.append((name, rel, data_base + rel))
    return data, names, key

def decrypt_member(data, abspos, key):
    size = struct.unpack_from("<I", data, abspos)[0]
    klen = data[abspos + 4] ^ key
    kstart = abspos + 5
    keyb = data[kstart:kstart + klen]
    ct = data[kstart + klen:kstart + klen + size]
    return bytes(b ^ keyb[i % klen] for i, b in enumerate(ct))

gd = "/mnt/d/Devin/kotohako/games/comic-party-dce/game-data"
for archive in ["BG.AR1", "BUSTUP.AR1", "EVENT.AR1", "CHIP.AR1", "FRAME.AR1", "SE.AR1"]:
    data, names, key = parse_ar10_index(f"{gd}/{archive}")
    print(f"== {archive}: {len(names)} members, key={key}")
    # magic census of first bytes
    magics = collections.Counter()
    exts = collections.Counter()
    samples = []
    for name, rel, abspos in names[: len(names)]:
        ext = name.rsplit(".", 1)[-1].lower() if "." in name else "(none)"
        exts[ext] += 1
    for name, rel, abspos in names[:6]:
        plain = decrypt_member(data, abspos, key)
        magics[plain[:4]] += 1
        samples.append((name, len(plain), plain[:8].hex()))
    print("  extensions:", dict(exts.most_common(6)))
    for s in samples[:4]:
        print("  sample:", s)
    # full magic census on up to 60 members
    mc = collections.Counter()
    for name, rel, abspos in names[:60]:
        plain = decrypt_member(data, abspos, key)
        mc[plain[:4]] += 1
    print("  magic census (first 60):", {k: v for k, v in mc.items()})
