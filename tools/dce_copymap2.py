#!/usr/bin/env python3
"""Definitive FUN_00403990 stem-table copy layout."""
path = "/mnt/d/Devin/game-sources/Comic Party Renewal/disc1/BIN/COMIPART.EX_"
data = open(path, "rb").read()

def read4(va):
    return data[va - 0x400000: va - 0x400000 + 4]

pairs = [
    (0x28, 0x4cc21c), (0x34, 0x4cc1fc), (0x2c, 0x4cc200), (0x3c, 0x4cc1ec),
    (0x30, 0x4cc1f8), (0x48, 0x4cc1e0), (0x36, 0x4cc1fe), (0x38, 0x4cc1f0),
    (0x54, 0x4cc1d4), (0x40, 0x4cc1f4), (0x44, 0x4cc1e4), (0x60, 0x4cc1c8),
    (0x4c, 0x4cc1e8), (0x50, 0x4cc1d8), (0x6c, 0x4cc1bc), (0x58, 0x4cc1dc),
    (0x5c, 0x4cc218), (0x78, 0x4cc214), (0x64, 0x4cc1d0), (0x68, 0x4cc1c0),
    (0x70, 0x4cc1c4), (0x74, 0x4cc1b8),
]

table = {}
for esp, va in pairs:
    idx = (esp - 0x28) // 4
    raw = read4(va)
    stem = raw.split(b"\x00")[0].decode("cp932", "replace")
    # u16/u8 partial copies for 2-char stems
    if idx in table:
        table[idx] = table[idx]  # keep first (dword copies are authoritative)
    table[idx] = stem

print("DCE stem table indexed by remapped pose id (definitive):")
stems = []
for i in range(21):
    stem = table.get(i, "?")
    stems.append(stem)
    print(f"  {i}: {stem!r}")
print()
print("rust array:")
print("[" + ", ".join(f'"{s}"' for s in stems) + "]")

# Same analysis for FUN_00403390 (the event-cel loader): table copy base differs.
# There the stem table base was ESP+0x78 with -1 stride — check quickly:
# LEA EAX, [ESP + EDX*0x4 + 0x24] and LEA EAX, [ESP + EDX*0x4 + 0x7c]
# 0x7c - 0x78 = 4 so stem base is 0x78? and suffix base 0x20/0x24.
print()
print("(event-cel stem/suffix tables need their own copy analysis — see lane doc)")
