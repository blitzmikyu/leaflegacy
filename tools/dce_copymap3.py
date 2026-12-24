#!/usr/bin/env python3
"""Decode FUN_00403390's stem + suffix table copy layouts."""
path = "/mnt/d/Devin/game-sources/Comic Party Renewal/disc1/BIN/COMIPART.EX_"
data = open(path, "rb").read()

def read_bytes(va, n):
    return data[va - 0x400000: va - 0x400000 + n]

def read_cstr_at(va):
    off = va - 0x400000
    end = data.index(b"\x00", off)
    return data[off:end].decode("cp932", "replace")

# Stem table: stride-4 copies at ESP+0x78..0xc0 (dword copies of the stem strings)
stem_pairs = [
    (0x78, 0x4cc200), (0x7c, 0x4cc1f8), (0x8c, 0x4cc1f4), (0x84, 0x4cc1f0),
    (0x88, 0x4cc1ec), (0x98, 0x4cc1e8), (0x90, 0x4cc1e4), (0x94, 0x4cc1e0),
    (0xa4, 0x4cc1dc), (0x9c, 0x4cc1d8), (0xa0, 0x4cc1d4), (0xb0, 0x4cc1d0),
    (0xa8, 0x4cc1cc), (0xac, 0x4cc1c8), (0xbc, 0x4cc1c4), (0xb4, 0x4cc1c0),
    (0xb8, 0x4cc1bc), (0xc0, 0x4cc1b8),
]
print("FUN_00403390 stem table (stride-4, esp 0x78 base):")
stems = {}
for esp, va in stem_pairs:
    idx = (esp - 0x78) // 4
    raw = read_bytes(va, 4)
    stem = raw.split(b"\x00")[0].decode("cp932", "replace")
    stems[idx] = stem
for i in range(19):
    print(f"  idx {i}: {stems.get(i, '?')!r}")

# But the loader LEA uses [ESP + EDX*4 + 0x7c] — meaning effective base is 0x78
# (LEA target is +0x7c + idx*4 minus one slot? param already -1 adjusted at the call)

# Suffix table: byte-wise copies at ESP+0x24..0x70 — each entry is a 4-byte
# '_N' string. The copies are fragmented (u16/u8). Reconstruct by file order:
# the compiler copied consecutive 4-byte entries in REVERSE file order.
# Simplest correct reading: file order at 0x4cc16c..0x4cc1b4 is _19,_18,_16,_17,
# _15,_13,_14,_12,_10,_11,_9,_8,_7,_6,_5,_4,_3,_2,_1 and the in-memory copy
# reverses the order since it's built for index arithmetic.
print()
print("Suffix strings in file order 0x4cc16c..0x4cc1b7:")
off = 0x4cc16c - 0x400000
fileorder = []
while off < 0x4cc1b8 - 0x400000:
    end = data.index(b"\x00", off)
    txt = data[off:end].decode("cp932", "replace")
    if txt:
        fileorder.append((hex(off + 0x400000), txt))
    off = end + 1
for va, txt in fileorder:
    print(f"  {va}: {txt!r}")

# ESP layout: entries at 0x24,0x28,...? The u16 copies: 0x2c<-0x4cc1b0(_2), 0x38<-0x4cc1a4(_5),
# 0x44<-0x4cc198(_8), and dword copies 0x50<-0x4cc190(_11),0x4c<-0x4cc18c(_10),0x54<-0x4cc188(_12),
# 0x58<-0x4cc180(_13),0x5c<-0x4cc184(_14),0x60<-0x4cc17c(_15),0x64<-0x4cc174(_16),0x68<-0x4cc178(_17),
# 0x6c<-0x4cc170(_18),0x70<-0x4cc16c(_19)
print()
print("ESP offset -> suffix (from copy pairs):")
suffix_esp = {
    0x2c: "_2", 0x38: "_5", 0x44: "_8", 0x50: "_11", 0x4c: "_10",
    0x54: "_12", 0x58: "_13", 0x5c: "_14", 0x60: "_15", 0x64: "_16",
    0x68: "_17", 0x6c: "_18", 0x70: "_19",
}
# stride-4 table starting at 0x24? idx=(esp-0x24)/4: 0x24=0?, 0x28=1?, 0x2c=2->'_2' YES!
# So suffix[idx] = '_' + str(idx) for idx>=1, and idx 0/1 are empty/padding.
for esp in range(0x24, 0x74, 4):
    idx = (esp - 0x24) // 4
    print(f"  idx {idx} (esp {esp:#x}): {suffix_esp.get(esp, '(byte-copy or empty)')!r}")
