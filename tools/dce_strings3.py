#!/usr/bin/env python3
"""Resolve the DCE display-string tables in .rdata."""
import struct

path = "/mnt/d/Devin/game-sources/Comic Party Renewal/disc1/BIN/COMIPART.EX_"
data = open(path, "rb").read()

def s(va):
    off = va - 0x400000
    end = data.index(b"\x00", off)
    return data[off:end].decode("cp932", "replace")

def u32(va):
    return struct.unpack_from("<I", data, va - 0x400000)[0]

# The full string region 0x4cc160..0x4cc210 — read everything as a hex+ascii dump
base = 0x4cc160 - 0x400000
region = data[base:base + 0xb0]
for i in range(0, len(region), 16):
    chunk = region[i:i+16]
    hexs = chunk.hex()
    asc = "".join(chr(b) if 32 <= b < 127 else "." for b in chunk)
    print(f"{0x4cc160+i:#x}: {hexs:<32} {asc}")

print()
# wsprintf format strings
for va in [0x4cc15c, 0x4cc204]:
    print(f"{va:#x}: {s(va)!r}")

print()
# String table: consecutive NUL-terminated strings starting at 0x4cc16c?
pos = 0x4cc160
print("== strings in order ==")
off = pos - 0x400000
while off < 0x4cc204 - 0x400000:
    end = data.index(b"\x00", off)
    txt = data[off:end].decode("cp932", "replace")
    if txt:
        print(f"{off+0x400000:#x}: {txt!r}")
    off = end + 1
