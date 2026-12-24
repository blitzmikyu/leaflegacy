#!/usr/bin/env python3
"""Extractor for Leaf master-installer LAC archives (Aruruu/Kusari disc1Data.LAC)
and the inner per-game .PAK archives documented in the GPL readFile.cpp evidence.

Master LAC: 'LAC\\0' + u32 count, entries at stride 120 from offset 8:
  name null-padded plaintext (may contain backslash subdirs), +0x4c size,
  +0x50 size2 (equal when uncompressed), +0x58 absolute data offset.
Inner .PAK: 'LAC\\0' + u32 count, 40-byte entries:
  fname[31] bitwise-NOT obfuscated, bCompress u8 @+31, pack_size u32 @+32,
  seekPoint u32 @+36. Compressed members: u32 outsize prefix + LZSS
  (Ns=4096, Fs=18, zero-initialized ring, r starts at Ns-Fs, flags LSB-first).
"""
import struct
import sys
import os


def read_master_entries(path):
    with open(path, 'rb') as f:
        head = f.read(8)
        assert head[:4] == b'LAC\0', f'not a LAC archive: {head!r}'
        count = struct.unpack('<I', head[4:8])[0]
        entries = []
        for i in range(count):
            f.seek(8 + i * 120)
            raw = f.read(120)
            if len(raw) < 120:
                break
            name = raw[:0x4c].split(b'\0')[0].decode('cp932', errors='replace')
            size = struct.unpack('<I', raw[0x4c:0x50])[0]
            size2 = struct.unpack('<I', raw[0x50:0x54])[0]
            offset = struct.unpack('<I', raw[0x58:0x5c])[0]
            entries.append({'name': name, 'size': size, 'size2': size2, 'offset': offset})
        return entries


def extract_master_member(path, entry, out_path):
    with open(path, 'rb') as f:
        f.seek(entry['offset'])
        data = f.read(entry['size'])
    os.makedirs(os.path.dirname(out_path) or '.', exist_ok=True)
    with open(out_path, 'wb') as f:
        f.write(data)
    return len(data)


def lzss_decompress(data):
    """GPL readFile.cpp LZSS: Ns=4096 Fs=18 zero-init ring, r=Ns-Fs, flags LSB."""
    if len(data) < 4:
        raise ValueError('truncated lzss input')
    out_size = struct.unpack('<I', data[:4])[0]
    src = memoryview(data)[4:]
    Ns, Fs = 4096, 18
    ring = bytearray(Ns)
    r = Ns - Fs
    out = bytearray()
    pos = 0
    flags = 0
    flag_bits = 0
    while len(out) < out_size and pos < len(src):
        if flag_bits == 0:
            flags = src[pos]
            pos += 1
            flag_bits = 8
        if flags & 1:
            b = src[pos]
            pos += 1
            out.append(b)
            ring[r] = b
            r = (r + 1) % Ns
        else:
            if pos + 2 > len(src):
                break
            i = src[pos] | ((src[pos + 1] & 0xF0) << 4)
            length = (src[pos + 1] & 0x0F) + 3
            pos += 2
            for _ in range(length):
                b = ring[i % Ns]
                out.append(b)
                ring[r] = b
                r = (r + 1) % Ns
                i += 1
        flags >>= 1
        flag_bits -= 1
    return bytes(out)


def read_pak_entries(path):
    with open(path, 'rb') as f:
        data = f.read()
    assert data[:4] == b'LAC\0', f'not a PAK: {data[:4]!r}'
    count = struct.unpack('<I', data[4:8])[0]
    entries = []
    for i in range(count):
        base = 8 + i * 40
        raw = data[base:base + 40]
        if len(raw) < 40:
            break
        name = bytes((~b) & 0xFF for b in raw[:31]).split(b'\0')[0].decode('cp932', errors='replace')
        compressed = raw[31]
        pack_size = struct.unpack('<I', raw[32:36])[0]
        seek = struct.unpack('<I', raw[36:40])[0]
        entries.append({'name': name, 'compressed': compressed, 'pack_size': pack_size, 'offset': seek})
    return data, entries


def extract_pak_member(data, entry):
    blob = data[entry['offset']:entry['offset'] + entry['pack_size']]
    if entry['compressed']:
        return lzss_decompress(blob)
    return blob


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    cmd = sys.argv[1]
    if cmd == 'list-master':
        for e in read_master_entries(sys.argv[2]):
            print(f"{e['offset']:>12} {e['size']:>12} {e['name']}")
    elif cmd == 'extract-master':
        entries = read_master_entries(sys.argv[2])
        pattern = sys.argv[3].lower()
        out_dir = sys.argv[4]
        for e in entries:
            if pattern in e['name'].lower():
                safe = e['name'].replace('\\', '__').replace('/', '_')
                size = extract_master_member(sys.argv[2], e, os.path.join(out_dir, safe))
                print(f"extracted {e['name']} -> {safe} ({size} bytes)")
    elif cmd == 'list-pak':
        _, entries = read_pak_entries(sys.argv[2])
        for e in entries:
            print(f"{e['offset']:>10} {e['pack_size']:>10} comp={e['compressed']} {e['name']}")
    elif cmd == 'extract-pak':
        data, entries = read_pak_entries(sys.argv[2])
        out_dir = sys.argv[3]
        os.makedirs(out_dir, exist_ok=True)
        for e in entries:
            blob = extract_pak_member(data, e)
            out = os.path.join(out_dir, e['name'])
            with open(out, 'wb') as f:
                f.write(blob)
            print(f"{e['name']}: {len(blob)} bytes")
    return 0


if __name__ == '__main__':
    sys.exit(main() or 0)
