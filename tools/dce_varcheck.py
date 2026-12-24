#!/usr/bin/env python3
"""Determine the op34 -> variation relationship empirically. For scripts where
op34(char, v) immediately precedes op31/32/33(char, pose), check which
variation members exist for {stem}{pose:02}_*."""
import struct

def parse_ar10_index(path):
    data = open(path, "rb").read()
    count, data_base, key = struct.unpack_from("<IIB", data, 4)
    pos = 13
    entries = []
    for _ in range(count):
        end = data.index(b"\x00", pos)
        name = data[pos:end].decode("cp932", errors="replace")
        pos = end + 1
        pos += 4
        entries.append(name)
    return entries

names = parse_ar10_index("/mnt/d/Devin/kotohako/games/comic-party-dce/game-data/BUSTUP.AR1")
members = set(n.lower() for n in names)

STEMS = ["XXX", "miz", "min", "yu", "eim", "aya", "asa", "rei", "chi", "iku", "kuh", "ban", "suz",
         "mak", "ota", "sub", "onn", "onb", "onc", "ona", "ter"]

# mz_c0101: op34(1,3) then op31(1,2) -> miz02_{3 or 4 or other}?
print("miz02 variations present:", sorted(n for n in members if n.startswith("miz02_")))
# as_d0301: op34(6,2) then op31(6,1) -> asa01_{2 or 3}?
print("asa01 variations present:", sorted(n for n in members if n.startswith("asa01_")))
# op34(2,10) in corpus -> min??_10 anywhere?
print("min variations with 8+:", sorted(n for n in members if n.startswith("min") and any(n.endswith(f"_{v}.cz1") for v in (8,9,10,11))))
# what about yu: op34 corpus has (15,x) a lot: sub variations?
print("sub01 variations:", sorted(n for n in members if n.startswith("sub01_")))
# Check max variation per stem.pose overall
import collections
maxvar = collections.defaultdict(int)
for n in members:
    base = n[:-4]
    stem = base[:3]
    rest = base[3:]
    if "_" in rest:
        pose, var = rest.split("_", 1)
        try:
            maxvar[(stem, int(pose))] = max(maxvar[(stem, int(pose))], int(var))
        except ValueError:
            pass
print()
print("sample max variations:", dict(list(maxvar.items())[:12]))
print("global max variation:", max(maxvar.values()))
