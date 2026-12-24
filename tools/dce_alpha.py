#!/usr/bin/env python3
"""Check alpha coverage of event cels: opaque full-screen or transparent cards?"""
import struct
import zlib
import sys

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

def decode_frame0_alpha(plain):
    """Decode frame 0 rows, return alpha-channel stats."""
    fc = struct.unpack_from("<I", plain, 4)[0]
    w, h, unk, csize, ch = struct.unpack_from("<HHIII", plain, 8)
    table_end = 8 + fc * 16
    payload = plain[table_end:table_end + csize]
    stride = w * ch
    pos = 0
    alpha_total = 0
    alpha_count = 0
    transparent = 0
    opaque = 0
    last = bytearray(stride)
    for y in range(h):
        control = payload[pos]
        pos += 1
        if control == 0:
            line = bytearray(payload[pos:pos+stride])
            pos += stride
        else:
            clen = struct.unpack_from(">H", payload, pos)[0]
            pos += 2
            line = bytearray(zlib.decompress(payload[pos:pos+clen]))
            pos += clen
        if control == 2:
            for i in range(1, stride):
                line[i] = (line[i-1] - line[i]) & 0xff
        elif control == 3:
            for i in range(stride):
                line[i] = (last[i] - line[i]) & 0xff
        last = line
        if ch == 4:
            # alpha plane is the 4th plane of the row band
            for x in range(w):
                a = line[w*3 + x]
                alpha_total += a
                alpha_count += 1
                if a == 0:
                    transparent += 1
                elif a == 255:
                    opaque += 1
    return w, h, ch, alpha_count, transparent, opaque, alpha_total / max(alpha_count, 1)

gd = "/mnt/d/Devin/kotohako/games/comic-party-dce/game-data"
data, entries, key = parse_ar10_index(f"{gd}/EVENT.AR1")
byname = {n.lower(): p for n, p in entries}

for name in ["minev25_1.cz1", "banev02.cz1", "minev11_3.cz1", "asaev03_7.cz1", "minev02.cz1", "all_comp1.cz1"]:
    if name not in byname:
        print(name, "absent")
        continue
    plain = decrypt_member(data, byname[name], key)
    w, h, ch, count, transparent, opaque, mean = decode_frame0_alpha(plain)
    print(f"{name}: {w}x{h} ch={ch} transparent={transparent*100//max(count,1)}% opaque={opaque*100//max(count,1)}% mean-alpha={mean:.0f}")
