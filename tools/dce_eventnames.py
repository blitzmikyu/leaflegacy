#!/usr/bin/env python3
"""Inventory EVENT.AR1 member names — what stem/ev/suffix shapes exist."""
import struct
import re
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
        entries.append(name)
    return entries

gd = "/mnt/d/Devin/kotohako/games/comic-party-dce/game-data"
names = parse_ar10_index(f"{gd}/EVENT.AR1")
pat = re.compile(r"^([a-z]+?)ev(\d+)((?:_\d+)?)$", re.I)
shapes = collections.Counter()
stems = collections.Counter()
suffixes = collections.Counter()
nonmatch = []
for n in names:
    base = n.rsplit(".", 1)[0]
    m = pat.match(base)
    if m:
        stems[m.group(1)] += 1
        suffixes[m.group(3) or "(none)"] += 1
    else:
        nonmatch.append(base)
        # general shape census
        shapes[re.sub(r"[a-z0-9]", "x", base.lower())[:24]] += 1
print("ev-pattern stems:", dict(stems.most_common(25)))
print()
print("suffix census:", dict(suffixes.most_common(25)))
print()
print(f"non-ev members: {len(nonmatch)}")
for n in nonmatch[:30]:
    print("  ", n)
