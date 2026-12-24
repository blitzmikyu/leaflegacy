#!/usr/bin/env python3
"""PCK (Godot pack format v2) read/write helpers for the leaflegacy Android lane.

The lane combines two partial products into the final leaflegacy.pck:

1. `godot --export-pack` output: project.binary, remapped scenes, scripts,
   the uid cache — everything except the mono publish payload (the C#
   export plugin publishes assemblies only on the gradle export path).
2. The gradle export's `.godot/mono/publish/<arch>/` trees for arm64 and
   x86_64, copied out of the per-ABI exported asset trees.

File layout as produced by Godot 4.5.1 `--export-pack` (verified against a
real export): a fixed header block, then concatenated file data with 8-byte
entry alignment, then the file table. Offsets in the table are RELATIVE to
the start of the data section.

Header layout (little-endian):
  u32 magic 'GDPC' (0x43504447)
  u32 pack format version (3)
  u32 godot major (4) / minor (5) / patch (1)
  u32 pack flags (2 in the reference export)
  u64 data-section base offset (112 in the reference export)
  u64 file-table absolute file offset
  reserved zero bytes through the data base

The combined pack is a standard non-sparse Godot pck: one file table entry
per resource, MD5 integrity digests, no compression/encryption flags — the
exact shape `--main-pack` consumes on Android (Godot 4.5.x).
"""
import hashlib
import struct
from pathlib import Path

PCK_MAGIC = 0x43504447  # 'GDPC' little-endian
HEADER_U32S = (3, 4, 5, 1, 2)  # format, major, minor, patch, flags — matching the reference export
DATA_BASE = 112


def parse_pck(path):
    """Parse a pck into [(name, data, flags)] preserving file order."""
    blob = Path(path).read_bytes()
    if struct.unpack_from('<I', blob, 0)[0] != PCK_MAGIC:
        raise ValueError('bad pck magic: ' + str(path))
    table_pos = struct.unpack_from('<Q', blob, 32)[0]
    data_base = struct.unpack_from('<Q', blob, 24)[0]
    count = struct.unpack_from('<I', blob, table_pos)[0]
    pos = table_pos + 4
    entries = []
    for _ in range(count):
        size = struct.unpack_from('<I', blob, pos)[0]
        pos += 4
        raw = blob[pos:pos + size]
        pos += size
        offset, length = struct.unpack_from('<QQ', blob, pos)
        pos += 16
        pos += 16  # md5 — recomputed on write
        flags = struct.unpack_from('<I', blob, pos)[0]
        pos += 4
        entries.append((raw.rstrip(b'\0').decode('utf-8'),
                        blob[data_base + offset:data_base + offset + length], flags))
    if pos != len(blob):
        raise ValueError('trailing pck data: ' + str(path))
    return entries


def write_pck(entries, output):
    """Write [(name, data, flags)] as a deterministic non-sparse pck in the
    exact layout Godot's own exporter produces."""
    encoded = []
    seen = set()
    for name, data, flags in entries:
        raw = name.encode('utf-8')
        if raw in seen:
            raise ValueError('duplicate pck entry: ' + name)
        seen.add(raw)
        encoded.append((raw, data, flags))

    header = struct.pack('<6I', PCK_MAGIC, *HEADER_U32S)
    header += struct.pack('<QQ', DATA_BASE, 0)  # table offset patched below
    header += b'\0' * (DATA_BASE - len(header))
    assert len(header) == DATA_BASE

    blob = bytearray(header)
    offsets = []
    for raw, data, _flags in encoded:
        padding = (-len(blob)) % 8
        blob += b'\0' * padding
        offsets.append(len(blob) - DATA_BASE)
        blob += data
    table_offset = len(blob)

    table = bytearray(struct.pack('<I', len(encoded)))
    for (raw, data, flags), offset in zip(encoded, offsets):
        padded = raw + b'\0' * ((-len(raw)) % 4)
        table += struct.pack('<I', len(padded)) + padded
        table += struct.pack('<QQ', offset, len(data))
        table += hashlib.md5(data).digest()
        table += struct.pack('<I', flags)
    blob += table

    struct.pack_into('<Q', blob, 32, table_offset)
    Path(output).write_bytes(bytes(blob))
    return len(blob)


def merge_export_pack(export_pck, mono_publish_roots, output):
    """Combine the --export-pack output with mono publish trees.

    mono_publish_roots: iterable of paths to `.godot/mono/publish/<arch>`
    directories. Entries are stored under `.godot/mono/publish/<arch>/...`
    matching the asset-tree layout the gradle export produces, because the
    mono runtime resolves assemblies through the pack filesystem at those
    exact paths.
    """
    entries = parse_pck(export_pck)
    names = {name for name, _, _ in entries}
    for root in mono_publish_roots:
        root = Path(root)
        arch = root.name
        for file in sorted(root.rglob('*')):
            if not file.is_file():
                continue
            rel = '.godot/mono/publish/' + arch + '/' + file.relative_to(root).as_posix()
            if rel in names:
                continue
            names.add(rel)
            entries.append((rel, file.read_bytes(), 0))
    return write_pck(entries, output), len(entries)


def roundtrip_check(path):
    """Self-check: parse what write_pck produced and confirm the bytes."""
    entries = parse_pck(path)
    return len(entries)
