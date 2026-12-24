#!/usr/bin/env python3
"""Extract .rdata string constants referenced by the DCE display functions."""
import struct

path = "/mnt/d/Devin/game-sources/Comic Party Renewal/disc1/BIN/COMIPART.EX_"
data = open(path, "rb").read()

# rdata: vaddr == raddr (0xb7000), so VA 0x4cXXXX -> file offset 0xcXXXX
def read_cstr(va):
    off = va - 0x400000
    end = data.index(b"\x00", off)
    return data[off:end].decode("cp932", "replace")

# Format strings sighted in the decompilation
targets = {
    0x4cc140: "bg format (plain)",
    0x4cc14c: "bg format (tod variant)",
    0x4cc204: "pose/bustup format",
    # the DAT_004cc1xx stem table — these are the wsprintf %s inputs
}
for va, label in sorted(targets.items()):
    print(f"{va:#x} ({label}): {read_cstr(va)!r}")

print()
print("== stem table region 0x4cc1b8..0x4cc220 (the DAT entries loaded as u32/u16 pairs) ==")
# The decompilation loads DAT_004cc1b8..0x4cc21c as u32 values into locals —
# these are probably immediate format-string fragments or stem strings copied
# as inline constants. Read the raw region as bytes.
base = 0x4cc1b8 - 0x400000
region = data[base:base + 0x70]
print("raw hex:", region.hex())
print("as latin:", region)
