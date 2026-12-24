#!/usr/bin/env python3
"""Corpus operand distribution scan for the visual ops. Uses the width table
from the leaflegacy rust implementation (mirrored here) to walk every script
and collect operand tuples for ops 19/20/21/22/31/32/33/34/23/24."""
import struct
import collections
import sys

sys.path.insert(0, "/mnt/d/Devin/kotohako/tools")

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

def decrypt_member(data, abspos, key):
    size = struct.unpack_from("<I", data, abspos)[0]
    klen = data[abspos + 4] ^ key
    kstart = abspos + 5
    keyb = data[kstart:kstart + klen]
    ct = data[kstart + klen:kstart + klen + size]
    return bytes(b ^ keyb[i % klen] for i, b in enumerate(ct))

# Width table (operands following the opcode word) — from the recovered table.
# Variable-length ops need custom walking: 10 (choice) and 26/29 (text).
FIXED = {
    0: 0, 1: 1, 2: 1, 3: 1, 4: 2, 5: 2, 6: 1, 7: 1, 8: 1, 9: 1,
    11: 2, 12: 1, 13: 1, 14: 2, 15: 1, 16: 2, 17: 0, 18: 1,
    19: 1, 20: 3, 21: 4, 22: 3, 23: 2, 24: 1,
    25: 0, 27: 0, 28: 0, 30: 0,
    31: 2, 32: 2, 33: 2, 34: 2, 35: 1, 36: 1,
    37: 0, 38: 0, 39: 0, 40: 0, 43: 1, 44: 1, 45: 0, 46: 0,
    47: 1, 48: 0, 49: 1, 50: 1, 51: 1, 52: 0, 53: 1, 54: 0, 55: 1, 56: 0,
    57: 2, 58: 2, 59: 1, 60: 1, 61: 1, 62: 2, 63: 2,
    **{op: 3 for op in range(64, 77)},
    70: 3, 77: 2, 78: 2,
    **{op: 2 for op in range(79, 91)},
    91: 1, 92: 0, 93: 0, 94: 1, 95: 0, 96: 1,
    97: 0, 98: 0, 99: 0, 100: 0, 101: 0, 102: 0, 103: 1,
    104: 1, 105: 1, 106: 1, 107: 1, 108: 1, 109: 1, 110: 1, 111: 1, 112: 1,
    113: 1, 114: 1, 115: 1, 116: 0, 117: 1, 118: 1, 119: 0,
    120: 2, 121: 2, 122: 0, 123: 0, 124: 2, 125: 1, 126: 1, 127: 0, 128: 1,
    129: 1, 130: 0, 131: 0, 132: 1, 133: 1, 134: 0, 135: 1, 136: 0, 137: 0,
    138: 0, 139: 1,
    99999: 1,
}

def walk_script(words):
    """Yield (word_offset, opcode, operands) by width-walking. Stops at unknown."""
    pc = 0
    n = len(words)
    while pc < n:
        op = words[pc]
        if op in (26, 29):
            if pc + 1 >= n:
                return
            length = words[pc + 1]
            stride = (length >> 2) + 1
            operands = None  # variable shape
            yield pc, op, None
            pc += 2 + stride + 4
            continue
        if op == 10:
            if pc + 1 >= n:
                return
            count = words[pc + 1]
            scan = pc + 2
            for _ in range(count):
                if scan >= n:
                    return
                length = words[scan]
                scan += 1 + (length >> 2) + 1
            yield pc, op, None
            pc = scan
            continue
        w = FIXED.get(op)
        if w is None:
            return  # unknown — stop this script
        operands = words[pc + 1: pc + 1 + w]
        yield pc, op, operands
        pc += 1 + w

gd = "/mnt/d/Devin/kotohako/games/comic-party-dce/game-data"
data, entries, key = parse_ar10_index(f"{gd}/SCRIPT.AR1")

want = {19, 20, 21, 22, 23, 24, 31, 32, 33, 34}
dist = {op: collections.Counter() for op in want}
scanned = 0
for name, abspos in entries:
    plain = decrypt_member(data, abspos, key)
    # entry table: count at 0, then count+1 u32s total incl count
    count = struct.unpack_from("<I", plain, 0)[0]
    body_off = 4 * (count + 1)
    body = plain[body_off:]
    words = struct.unpack(f"<{len(body)//4}I", body[: len(body) // 4 * 4])
    scanned += 1
    for pc, op, operands in walk_script(words):
        if op in want and operands is not None:
            dist[op][tuple(operands)] += 1

print(f"scanned {scanned} scripts")
for op in sorted(want):
    print(f"\n== op{op}: {sum(dist[op].values())} uses, {len(dist[op])} distinct operand tuples")
    # per-operand-position distribution
    if not dist[op]:
        continue
    width = len(next(iter(dist[op])))
    for pos in range(width):
        vals = collections.Counter()
        for tup, c in dist[op].items():
            vals[tup[pos]] += c
        top = vals.most_common(12)
        print(f"  operand{pos}: top {top}")
    for tup, c in dist[op].most_common(8):
        print(f"  {tup}: {c}")
