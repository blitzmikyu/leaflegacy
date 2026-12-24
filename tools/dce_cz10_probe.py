#!/usr/bin/env python3
"""Probe cz10 frame tables across the DCE archives: frame counts, geometry."""
import struct
import collections

def parse_ar10_index(path):
    data = open(path, "rb").read()
    count, data_base, key = struct.unpack_from("<IIB", data, 4)
    pos = 13
    entries = []
    for _ in range(count):
        end = data.index(b"\x00", pos)
        name = data[pos:end].decode("cp932", errors="replace")
        pos = end + 1
        rel = struct.unpack_from("<I", data, pos)[0]
        pos += 4
        entries.append((name, data_base + rel))
    return data, entries, key

def decrypt_member(data, abspos, key, limit=None):
    size = struct.unpack_from("<I", data, abspos)[0]
    klen = data[abspos + 4] ^ key
    kstart = abspos + 5
    keyb = data[kstart:kstart + klen]
    ct = data[kstart + klen:kstart + klen + size]
    return bytes(b ^ keyb[i % klen] for i, b in enumerate(ct))

gd = "/mnt/d/Devin/kotohako/games/comic-party-dce/game-data"

for archive in ["BUSTUP.AR1", "BG.AR1"]:
    data, entries, key = parse_ar10_index(f"{gd}/{archive}")
    print(f"== {archive} ==")
    fcounts = collections.Counter()
    chans = collections.Counter()
    geoms = collections.Counter()
    samples = []
    for name, abspos in entries:
        plain = decrypt_member(data, abspos, key)
        fc = struct.unpack_from("<I", plain, 4)[0]
        fcounts[fc] += 1
        w, h, unk, csize, ch = struct.unpack_from("<HHIII", plain, 8)
        chans[ch] += 1
        geoms[(w, h)] += 1
        if len(samples) < 4 or fc > 1 and len(samples) < 8:
            # multi-frame: dump all frame header entries
            rows = []
            for f in range(min(fc, 8)):
                off = 8 + f * 16
                fw, fh, funk, fcs, fch = struct.unpack_from("<HHIII", plain, off)
                rows.append(f"f{f}: {fw}x{fh} unk={funk:#x} ch={fch} csize={fcs}")
            samples.append((name, fc, rows))
    print("  frame-count census:", dict(fcounts.most_common(8)))
    print("  channel census:", dict(chans))
    print("  top geometries:", dict(geoms.most_common(6)))
    for name, fc, rows in samples[:6]:
        print(f"  {name} frames={fc}")
        for r in rows:
            print("   ", r)
