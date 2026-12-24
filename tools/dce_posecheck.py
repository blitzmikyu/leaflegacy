#!/usr/bin/env python3
"""Validate the pose-id -> stem table hypothesis against member existence.

Hypothesis: op31/32/33(operand0, operand1) loads {STEM[operand0]}{POSE:02}_{VAR}
where POSE is... hmm — wait. Re-examine: the wsprintf is '%s%02d_%d.cz1' with
args (stem_ptr, param_2, param_3?) or (stem_ptr, param_1, param_2)?
From disassembly: PUSH ECX=[ESP+0x198]=param_2; PUSH EDX=[ESP+0x19c]=param_3;
PUSH EAX=stem_ptr. So the format args in order: stem=stem_ptr, NN=param_2, d=param_3!

That means operand0 (param_1) selects ONLY the stem — and operand1 is the pose
number, operand2... wait no — the op only has 2 operands. Recheck calling widths:
op31 width 3 total = 2 operands. But FUN_00403990 takes param_1, param_2, param_3
(table value), param_4, param_5. So operand0=param_1 (pose/stem index), operand1=param_2 (the NN),
and param_3 = uVar24 = the table value at 0x28e40[param_1]!
"""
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

# Check: op31(6,2) -> stem=STEMS[6]='asa', member asa{NN:02}_{d} where NN=operand1=2, d=table[6]=?
# asa02_* exists with variations 1-6. So the variation d comes from the pose-variation table,
# initially 0?? but members start at _1. Hmm.
# Corpus op31 dominant tuples: (3,1),(4,7),(10,1),(2,1),(15,4),(3,4),(15,1),(13,1)
# Check existence with variation=1 fallback:
for op0, op1 in [(3,1),(4,7),(10,1),(2,1),(15,4),(3,4),(15,1),(13,1),(6,2),(1,1)]:
    stem = STEMS[op0] if op0 < len(STEMS) else "?"
    base = f"{stem}{op1:02d}"
    present = sorted(n for n in members if n.startswith(base))
    print(f"op31({op0},{op1}) -> {base}_*: {present[:8]}")
