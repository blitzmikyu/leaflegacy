#!/usr/bin/env python3
"""Shared legacy-Leaf archive and script-container primitives.

Supported families:

* keyed LEAFPACK used by To Heart renewal / LVNS3
* fixed-record PAK1 version 2 used by Comic Party (1999)
* AR10 used by Comic Party DCE
* retail KCAP v2 used by Routes DVD
* Comic Party MES indexed text containers
* To Heart SCN compressed script containers
* Comic Party DCE SPT structural script records
* Routes SDT/Escript structural instructions and branch-safe resizing

The module intentionally works on bytes rather than owner-local paths.  It is a
format layer, not a game runtime and not a translation exporter.  CLI commands
at the bottom are maintainer conveniences for inspection and structural proof;
full game payloads must remain outside git.
"""

from __future__ import annotations

import argparse
import hashlib
import struct
import sys
from dataclasses import dataclass
from pathlib import Path
from typing import Sequence

try:
    from leaflegacy_escript import ESCRIPT_NAMES, ESCRIPT_SIGNATURES
    from leaflegacy_kusari_escript import ESCRIPT_KUSARI_NAMES, ESCRIPT_KUSARI_SIGNATURES
except ImportError:  # pragma: no cover - supports package-style imports
    from .leaflegacy_escript import ESCRIPT_NAMES, ESCRIPT_SIGNATURES
    from .leaflegacy_kusari_escript import ESCRIPT_KUSARI_NAMES, ESCRIPT_KUSARI_SIGNATURES

# SDT event-opcode table profiles. The Escript instruction encoding is shared
# across the generation, but each game compiles against its own event-opcode
# numbering: retail Routes uses a 210-entry table while Kusari (2005) uses a
# divergent 223-entry table identical only through opcode 236. System opcodes
# 0..41 are generation-invariant.
SDT_PROFILES = {
    'kcap-routes': (ESCRIPT_NAMES, ESCRIPT_SIGNATURES),
    'kusari': (ESCRIPT_KUSARI_NAMES, ESCRIPT_KUSARI_SIGNATURES),
}


class LeafLegacyFormatError(ValueError):
    """Raised when a legacy-Leaf binary structure is malformed."""


def _fail(message: str) -> None:
    raise LeafLegacyFormatError(message)


def _need(condition: bool, message: str) -> None:
    if not condition:
        _fail(message)


def _u16(data: bytes, offset: int) -> int:
    if offset < 0 or offset + 2 > len(data):
        _fail(f'u16 read outside input at {offset:#x}')
    return struct.unpack_from('<H', data, offset)[0]


def _u32(data: bytes, offset: int) -> int:
    if offset < 0 or offset + 4 > len(data):
        _fail(f'u32 read outside input at {offset:#x}')
    return struct.unpack_from('<I', data, offset)[0]


def _cp932_name(raw: bytes) -> str:
    return raw.split(b'\0', 1)[0].decode('cp932', 'replace')


def _encode_fixed_name(name: str, length: int, what: str) -> bytes:
    if '\0' in name:
        _fail(f'{what} contains NUL')
    raw = name.encode('cp932')
    if not raw:
        _fail(f'{what} is empty')
    if len(raw) > length:
        _fail(f'{what} is too long for a {length}-byte field: {name!r}')
    return raw.ljust(length, b'\0')


def _xor_add(data: bytes, key: bytes) -> bytes:
    if not key:
        _fail('encryption key is empty')
    return bytes((value + key[index % len(key)]) & 0xff for index, value in enumerate(data))


def _xor_sub(data: bytes, key: bytes) -> bytes:
    if not key:
        _fail('encryption key is empty')
    return bytes((value - key[index % len(key)]) & 0xff for index, value in enumerate(data))


# ---------------------------------------------------------------------------
# To Heart renewal / LVNS3 keyed LEAFPACK

TOHEART_LEAFPACK_KEY = bytes.fromhex('D1586A569A13A5F77C3E74')


@dataclass(frozen=True)
class LeafpackEntry:
    index: int
    name: str
    offset: int
    size: int
    next_offset: int


@dataclass(frozen=True)
class LeafpackArchive:
    entries: tuple[LeafpackEntry, ...]
    table_offset: int
    count: int


def encode_leafpack_name(name: str) -> bytes:
    """Encode a LEAFPACK 8.3 member name as its 12-byte table field."""
    if '\0' in name:
        _fail('LEAFPACK member name contains NUL')
    if '.' in name:
        stem, ext = name.rsplit('.', 1)
    else:
        stem, ext = name, ''
    try:
        stem_raw = stem.encode('cp932')
        ext_raw = ext.encode('cp932')
    except UnicodeEncodeError as exc:
        raise LeafLegacyFormatError(f'LEAFPACK member name is not CP932: {name!r}') from exc
    if not stem_raw or len(stem_raw) > 8 or len(ext_raw) > 3:
        _fail(f'LEAFPACK member name is outside 8.3 limits: {name!r}')
    return stem_raw.ljust(8, b' ') + ext_raw.ljust(3, b' ') + b'\0'


def parse_leafpack(data: bytes, key: bytes = TOHEART_LEAFPACK_KEY) -> LeafpackArchive:
    if len(data) < 10 or data[:8] != b'LEAFPACK':
        _fail('not a LEAFPACK archive')
    count = _u16(data, 8)
    table_size = count * 24
    if len(data) < 10 + table_size:
        _fail('truncated LEAFPACK table')
    table_offset = len(data) - table_size
    if table_offset < 10:
        _fail('LEAFPACK table overlaps header')
    table = _xor_sub(data[table_offset:], key)
    entries: list[LeafpackEntry] = []
    for index in range(count):
        record = table[index * 24:(index + 1) * 24]
        stem = record[:8].decode('cp932', 'replace').rstrip(' ')
        ext = record[8:11].decode('cp932', 'replace').rstrip(' ')
        name = stem + ('.' + ext if ext else '')
        offset, size, next_offset = struct.unpack_from('<III', record, 12)
        if offset < 10 or offset + size > table_offset:
            _fail(f'LEAFPACK member {name!r} is outside the payload area')
        entries.append(LeafpackEntry(index, name, offset, size, next_offset))
    return LeafpackArchive(tuple(entries), table_offset, count)


def extract_leafpack_member(data: bytes, entry: LeafpackEntry,
                            key: bytes = TOHEART_LEAFPACK_KEY) -> bytes:
    if entry.offset < 0 or entry.offset + entry.size > len(data):
        _fail(f'LEAFPACK member {entry.name!r} is outside the archive')
    return _xor_sub(data[entry.offset:entry.offset + entry.size], key)


def write_leafpack(rows: Sequence[tuple[str, bytes]],
                   key: bytes = TOHEART_LEAFPACK_KEY) -> bytes:
    """Write a canonical keyed LEAFPACK from ``(name, plaintext)`` rows."""
    out = bytearray(b'LEAFPACK' + struct.pack('<H', len(rows)))
    records: list[tuple[str, int, int, int]] = []
    encrypted_parts: list[bytes] = []
    position = len(out)
    for name, plaintext in rows:
        encrypted = _xor_add(plaintext, key)
        records.append((name, position, len(plaintext), position + len(plaintext)))
        encrypted_parts.append(encrypted)
        position += len(plaintext)
    for part in encrypted_parts:
        out += part
    plain_table = bytearray()
    for name, offset, size, next_offset in records:
        plain_table += encode_leafpack_name(name)
        plain_table += struct.pack('<III', offset, size, next_offset)
    out += _xor_add(bytes(plain_table), key)
    return bytes(out)


# ---------------------------------------------------------------------------
# Comic Party (1999) PAK1 version 2


@dataclass(frozen=True)
class Pak1Entry:
    index: int
    name: str
    stored_size: int
    compression: int
    offset: int


@dataclass(frozen=True)
class Pak1Archive:
    entries: tuple[Pak1Entry, ...]
    table_size: int


def parse_pak1v2(data: bytes) -> Pak1Archive:
    if len(data) < 4:
        _fail('truncated PAK1-v2 header')
    count = _u32(data, 0)
    table_size = 4 + count * 28
    if count > 1_000_000 or table_size > len(data):
        _fail('truncated or implausible PAK1-v2 index')
    entries: list[Pak1Entry] = []
    for index in range(count):
        pos = 4 + index * 28
        name = _cp932_name(data[pos:pos + 16])
        stored_size, compression, offset = struct.unpack_from('<III', data, pos + 16)
        if offset + stored_size > len(data):
            _fail(f'PAK1-v2 member {name!r} is outside the archive')
        entries.append(Pak1Entry(index, name, stored_size, compression, offset))
    return Pak1Archive(tuple(entries), table_size)


def pak1v2_lzss_decompress(data: bytes, output_size: int, capacity: int = 0x800) -> bytes:
    """Decode the custom PAK1-v2 LZSS variant validated on Comic Party."""
    if output_size < 0:
        _fail('negative PAK1-v2 output size')
    dictionary = bytearray(capacity)
    dictionary_position = 0
    dictionary_size = 0
    out = bytearray()
    position = 0
    control = 0
    while len(out) < output_size and position < len(data):
        control >>= 1
        if not (control & 0x100):
            control = data[position] | 0xff00
            position += 1
        if control & 1:
            if position >= len(data):
                break
            value = data[position]
            position += 1
            out.append(value)
            dictionary[dictionary_position] = value
            dictionary_position = (dictionary_position + 1) % capacity
            if dictionary_size < capacity:
                dictionary_size += 1
        else:
            if position + 1 >= len(data):
                break
            token = data[position] | (data[position + 1] << 8)
            position += 2
            source = token >> 4
            repeat = token & 15
            if repeat == 15:
                if position >= len(data):
                    break
                repeat += data[position]
                position += 1
            repeat += 3
            copy_start = len(out)
            for _ in range(repeat):
                if len(out) >= output_size or dictionary_size == 0:
                    break
                out.append(dictionary[source % max(1, dictionary_size)])
                source += 1
            for value in out[copy_start:]:
                dictionary[dictionary_position] = value
                dictionary_position = (dictionary_position + 1) % capacity
                if dictionary_size < capacity:
                    dictionary_size += 1
    if len(out) != output_size:
        _fail(f'PAK1-v2 LZSS underrun: got {len(out)} of {output_size} bytes')
    return bytes(out)


def pak1v2_literal_stored(payload: bytes) -> bytes:
    """Return a valid compressed-member stored form made only of literals.

    The runtime-overlay production path does not need a size-optimal compressor;
    this deterministic literal form is useful for private compatibility proofs.
    """
    stream = bytearray()
    for base in range(0, len(payload), 8):
        group = payload[base:base + 8]
        stream.append((1 << len(group)) - 1 if group else 0)
        stream += group
    stored_size = len(stream) + 8
    return struct.pack('<II', stored_size, len(payload)) + bytes(stream)


def extract_pak1v2_member(data: bytes, entry: Pak1Entry) -> bytes:
    if entry.offset < 0 or entry.offset + entry.stored_size > len(data):
        _fail(f'PAK1-v2 member {entry.name!r} is outside the archive')
    stored = data[entry.offset:entry.offset + entry.stored_size]
    if entry.compression == 0:
        return stored
    if entry.compression != 1:
        _fail(f'unsupported PAK1-v2 compression type {entry.compression} for {entry.name!r}')
    if len(stored) < 8:
        _fail(f'truncated PAK1-v2 compressed member {entry.name!r}')
    compressed_size, original_size = struct.unpack_from('<II', stored, 0)
    if compressed_size > len(stored) or compressed_size < 8:
        _fail(f'bad PAK1-v2 compressed size for {entry.name!r}')
    return pak1v2_lzss_decompress(stored[8:compressed_size], original_size)


def write_pak1v2(rows: Sequence[tuple[str, int, bytes]]) -> bytes:
    """Write a PAK1-v2 archive from ``(name, compression, stored_bytes)`` rows."""
    count = len(rows)
    position = 4 + count * 28
    table = bytearray()
    payload = bytearray()
    for name, compression, stored in rows:
        table += _encode_fixed_name(name, 15, 'PAK1-v2 member name') + b'\0'
        table += struct.pack('<III', len(stored), compression, position)
        payload += stored
        position += len(stored)
    return struct.pack('<I', count) + bytes(table) + bytes(payload)


# ---------------------------------------------------------------------------
# Comic Party DCE AR10


@dataclass(frozen=True)
class Ar10Entry:
    index: int
    name: str
    relative_offset: int
    absolute_offset: int


@dataclass(frozen=True)
class Ar10Archive:
    entries: tuple[Ar10Entry, ...]
    archive_key: int
    data_base: int


def parse_ar10(data: bytes) -> Ar10Archive:
    if len(data) < 13 or data[:4] != b'ar10':
        _fail('not an AR10 archive')
    count, data_base = struct.unpack_from('<II', data, 4)
    archive_key = data[12]
    position = 13
    entries: list[Ar10Entry] = []
    for index in range(count):
        try:
            end = data.index(0, position)
        except ValueError as exc:
            raise LeafLegacyFormatError('truncated AR10 member name') from exc
        name = data[position:end].decode('cp932', 'replace')
        position = end + 1
        if position + 4 > len(data):
            _fail('truncated AR10 index')
        relative = _u32(data, position)
        position += 4
        entries.append(Ar10Entry(index, name, relative, data_base + relative))
    if position != data_base:
        _fail(f'AR10 data base mismatch: directory ends at {position:#x}, header says {data_base:#x}')
    if data_base > len(data):
        _fail('AR10 data base is outside the archive')
    return Ar10Archive(tuple(entries), archive_key, data_base)


def split_ar10_stored(stored: bytes, archive_key: int) -> tuple[int, bytes, bytes]:
    """Split one stored AR10 member into size, member key, and ciphertext."""
    if len(stored) < 5:
        _fail('truncated AR10 member header')
    size = _u32(stored, 0)
    key_length = stored[4] ^ archive_key
    if key_length == 0:
        _fail('AR10 member key is empty')
    if 5 + key_length + size > len(stored):
        _fail('truncated AR10 member payload')
    return size, stored[5:5 + key_length], stored[5 + key_length:5 + key_length + size]


def extract_ar10_member(data: bytes, archive_key: int, entry: Ar10Entry) -> bytes:
    if entry.absolute_offset < 0 or entry.absolute_offset + 5 > len(data):
        _fail(f'AR10 member {entry.name!r} is outside the archive')
    size = _u32(data, entry.absolute_offset)
    key_length = data[entry.absolute_offset + 4] ^ archive_key
    end = entry.absolute_offset + 5 + key_length + size
    if end > len(data):
        _fail(f'truncated AR10 member {entry.name!r}')
    stored = data[entry.absolute_offset:end]
    size, key, encrypted = split_ar10_stored(stored, archive_key)
    return bytes(value ^ key[index % len(key)] for index, value in enumerate(encrypted))


def stored_ar10_member(data: bytes, archive_key: int, entry: Ar10Entry) -> bytes:
    size = _u32(data, entry.absolute_offset)
    key_length = data[entry.absolute_offset + 4] ^ archive_key
    end = entry.absolute_offset + 5 + key_length + size
    if end > len(data):
        _fail(f'truncated AR10 member {entry.name!r}')
    return data[entry.absolute_offset:end]


def encrypt_ar10_member(payload: bytes, member_key: bytes, archive_key: int) -> bytes:
    if not member_key:
        _fail('AR10 member key is empty')
    encrypted = bytes(value ^ member_key[index % len(member_key)]
                      for index, value in enumerate(payload))
    return struct.pack('<I', len(payload)) + bytes([len(member_key) ^ archive_key]) + member_key + encrypted


def write_ar10(rows: Sequence[tuple[str, bytes]], archive_key: int) -> bytes:
    """Write an AR10 archive from ``(name, stored_member_bytes)`` rows."""
    table = bytearray()
    position = 0
    for name, stored in rows:
        encoded = name.encode('cp932')
        if not encoded or b'\0' in encoded:
            _fail(f'bad AR10 member name {name!r}')
        table += encoded + b'\0' + struct.pack('<I', position)
        position += len(stored)
    data_base = 13 + len(table)
    out = bytearray(b'ar10' + struct.pack('<II', len(rows), data_base) + bytes([archive_key]) + bytes(table))
    if len(out) != data_base:
        _fail('internal AR10 data-base calculation mismatch')
    for _, stored in rows:
        out += stored
    return bytes(out)


# ---------------------------------------------------------------------------
# Routes DVD retail KCAP v2


@dataclass(frozen=True)
class KcapEntry:
    index: int
    entry_type: int
    name: str
    offset: int
    size: int


@dataclass(frozen=True)
class KcapArchive:
    entries: tuple[KcapEntry, ...]
    table_size: int


def parse_kcapv2(data: bytes) -> KcapArchive:
    if len(data) < 8 or data[:4] != b'KCAP':
        _fail('not a KCAP archive')
    count = _u32(data, 4)
    table_size = 8 + count * 36
    if count > 1_000_000 or table_size > len(data):
        _fail('truncated or implausible KCAP index')
    entries: list[KcapEntry] = []
    for index in range(count):
        pos = 8 + index * 36
        entry_type = _u32(data, pos)
        name = _cp932_name(data[pos + 4:pos + 28])
        offset, size = struct.unpack_from('<II', data, pos + 28)
        if offset + size > len(data):
            _fail(f'KCAP member {name!r} is outside the archive')
        entries.append(KcapEntry(index, entry_type, name, offset, size))
    return KcapArchive(tuple(entries), table_size)


def kcap_lzss_decompress(data: bytes, output_size: int) -> bytes:
    """Decode retail KCAP LZSS using its exact initial 4 KiB ring state.

    Retail evidence shows positions 0..4077 initialized to spaces while the
    final 18 bytes (4078..4095) remain zeroed static storage; insertion starts
    at 4078 (0xFEE). This differs both from a fully zeroed ring and from a
    fully space-filled ring.
    """
    dictionary = bytearray(4096)
    dictionary[:0xFEE] = b' ' * 0xFEE
    dictionary_position = 0xFEE
    out = bytearray()
    position = 0
    control = 0
    while len(out) < output_size and position < len(data):
        control >>= 1
        if not (control & 0x100):
            control = data[position] | 0xff00
            position += 1
        if control & 1:
            if position >= len(data):
                break
            value = data[position]
            position += 1
            out.append(value)
            dictionary[dictionary_position] = value
            dictionary_position = (dictionary_position + 1) & 0xfff
        else:
            if position + 1 >= len(data):
                break
            low = data[position]
            high = data[position + 1]
            position += 2
            source = low | ((high & 0xf0) << 4)
            repeat = (high & 15) + 3
            for _ in range(repeat):
                if len(out) >= output_size:
                    break
                value = dictionary[source]
                source = (source + 1) & 0xfff
                out.append(value)
                dictionary[dictionary_position] = value
                dictionary_position = (dictionary_position + 1) & 0xfff
    if len(out) != output_size:
        _fail(f'KCAP LZSS underrun: got {len(out)} of {output_size} bytes')
    return bytes(out)


def extract_kcapv2_member(data: bytes, entry: KcapEntry) -> bytes:
    if entry.offset < 0 or entry.offset + entry.size > len(data):
        _fail(f'KCAP member {entry.name!r} is outside the archive')
    stored = data[entry.offset:entry.offset + entry.size]
    if entry.size == 0:
        # Retail SDT.PAK has two zero-length sentinel rows whose type fields
        # contain uninitialized garbage rather than a valid KCAP type.
        return b''
    if entry.entry_type == 0:
        return stored
    if entry.entry_type != 1:
        _fail(f'unsupported KCAP entry type {entry.entry_type} for {entry.name!r}')
    if len(stored) < 8:
        _fail(f'truncated compressed KCAP member {entry.name!r}')
    compressed_size, original_size = struct.unpack_from('<II', stored, 0)
    if compressed_size != len(stored):
        _fail(f'KCAP compressed-size mismatch for {entry.name!r}')
    return kcap_lzss_decompress(stored[8:], original_size)


def write_kcapv2_uncompressed(rows: Sequence[tuple[int, str, bytes]]) -> bytes:
    """Write a KCAPv2 archive with payload rows in supported stored form.

    Rows are ``(original_type, name, plaintext)``.  Nonempty payload rows are
    deliberately emitted as type-0 stored files; zero-length sentinel rows keep
    their input type.  A compressor is intentionally outside the production
    overlay path.
    """
    count = len(rows)
    position = 8 + count * 36
    table = bytearray()
    payload = bytearray()
    for original_type, name, data in rows:
        encoded = name.encode('cp932')
        if not encoded or len(encoded) > 23 or b'\0' in encoded:
            _fail(f'bad KCAP member name {name!r}')
        entry_type = original_type if not data else 0
        offset = position
        table += struct.pack('<I', entry_type)
        table += encoded.ljust(24, b'\0')
        table += struct.pack('<II', offset, len(data))
        payload += data
        position += len(data)
    return b'KCAP' + struct.pack('<I', count) + bytes(table) + bytes(payload)


# ---------------------------------------------------------------------------
# Aruruu/Kusari-generation inner LAC archives
#
# The fan-disc generation (Aruruu to Asobo 2004, Kusari 2005) ships per-game
# .PAK archives in a `LAC\0` container rather than retail Routes' KCAPv2:
# u32 count, then 40-byte entries — 31-byte bitwise-NOT-obfuscated CP932 name,
# u8 compress flag at +31, u32 pack size at +32, u32 seek point at +36.
# Compressed members carry a u32 output-size prefix followed by the GPL LZSS
# variant (4 KiB ring zero-initialized, insertion at 4078, flags LSB-first) —
# zero-filled, unlike the retail KCAPv2 space-filled ring. Member names are
# padded with 0x8f bytes (bitwise-NOT of the 0x70 filler) past the NUL
# terminator; consumers must cut at the first NUL.


@dataclass(frozen=True)
class LacEntry:
    index: int
    name: str
    compressed: int
    pack_size: int
    offset: int


@dataclass(frozen=True)
class LacArchive:
    entries: tuple[LacEntry, ...]


def parse_lac_inner(data: bytes) -> LacArchive:
    if len(data) < 8 or data[:4] != b'LAC\0':
        _fail('not a LAC inner archive')
    count = _u32(data, 4)
    if count > 1_000_000 or 8 + count * 40 > len(data):
        _fail('truncated or implausible LAC index')
    entries: list[LacEntry] = []
    for index in range(count):
        base = 8 + index * 40
        raw_name = bytes((~b) & 0xFF for b in data[base:base + 31])
        name = raw_name.split(b'\0')[0].decode('cp932', 'replace')
        compressed = data[base + 31]
        pack_size, seek = struct.unpack_from('<II', data, base + 32)
        if seek + pack_size > len(data):
            _fail(f'LAC member {name!r} is outside the archive')
        entries.append(LacEntry(index, name, compressed, pack_size, seek))
    return LacArchive(tuple(entries))


def lac_lzss_decompress(data: bytes) -> bytes:
    """GPL readFile.cpp LZSS: Ns=4096 Fs=18 zero-init ring, r=Ns-Fs, flags LSB.

    Input carries a u32 output-size prefix before the compressed stream.
    """
    if len(data) < 4:
        _fail('truncated LAC LZSS input')
    out_size = _u32(data, 0)
    src = memoryview(data)[4:]
    ring = bytearray(4096)
    r = 4096 - 18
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
            r = (r + 1) % 4096
        else:
            if pos + 2 > len(src):
                break
            i = src[pos] | ((src[pos + 1] & 0xF0) << 4)
            length = (src[pos + 1] & 0x0F) + 3
            pos += 2
            for _ in range(length):
                b = ring[i % 4096]
                out.append(b)
                ring[r] = b
                r = (r + 1) % 4096
                i += 1
        flags >>= 1
        flag_bits -= 1
    if len(out) != out_size:
        _fail(f'LAC LZSS underrun: got {len(out)} of {out_size} bytes')
    return bytes(out)


def extract_lac_member(data: bytes, entry: LacEntry) -> bytes:
    if entry.offset < 0 or entry.offset + entry.pack_size > len(data):
        _fail(f'LAC member {entry.name!r} is outside the archive')
    blob = data[entry.offset:entry.offset + entry.pack_size]
    if entry.compressed:
        return lac_lzss_decompress(blob)
    return blob


# ---------------------------------------------------------------------------
# Comic Party (1999) MES indexed text container


@dataclass(frozen=True)
class MesDocument:
    count: int
    offsets: tuple[int, ...]
    metadata: bytes
    rows: tuple[bytes, ...]


def parse_mes(data: bytes) -> MesDocument:
    if len(data) < 4:
        _fail('truncated MES header')
    count = _u32(data, 0)
    if count > 1_000_000:
        _fail('implausible MES row count')
    fixed_size = 4 + count * 12
    if fixed_size > len(data):
        _fail('truncated MES index/metadata')
    offsets = struct.unpack_from('<' + 'I' * count, data, 4) if count else ()
    metadata = data[4 + count * 4:fixed_size]
    region_size = len(data) - fixed_size
    if count and offsets[0] != 0:
        _fail('MES first row offset is nonzero; leading data would not be representable')
    spans: list[bytes] = []
    previous = 0
    for index, offset in enumerate(offsets):
        if offset < previous or offset > region_size:
            _fail(f'MES row offset {index} is not ordered inside the data region')
        end = offsets[index + 1] if index + 1 < count else region_size
        if end < offset or end > region_size:
            _fail(f'MES row {index} has an invalid span')
        spans.append(data[fixed_size + offset:fixed_size + end])
        previous = offset
    return MesDocument(count, tuple(offsets), metadata, tuple(spans))


def build_mes(count: int, metadata: bytes, rows: Sequence[bytes]) -> bytes:
    if count != len(rows):
        _fail('MES count does not match row sequence')
    if len(metadata) != count * 8:
        _fail('MES metadata length is not eight bytes per row')
    offsets: list[int] = []
    region = bytearray()
    for row in rows:
        offsets.append(len(region))
        region += row
    return (struct.pack('<I', count)
            + (struct.pack('<' + 'I' * count, *offsets) if count else b'')
            + metadata
            + bytes(region))


def mes_row_text(row: bytes) -> str:
    """Decode the first NUL-terminated CP932 string in one MES row."""
    end = row.find(b'\0')
    if end < 0:
        end = len(row)
    return row[:end].decode('cp932', 'replace')


# ---------------------------------------------------------------------------
# Comic Party (1999) eve.dat event-control programs
#
# Recovered 2026-12-22 (see docs/leaflegacy-comic99-support.md). Evidence chain:
#
# * Container layout [proven]: u32 entry count, then ``count`` u32 offsets,
#   each a **word index** (not a byte offset) into the instruction region that
#   follows the table, so entry ``i`` starts at byte ``4 + count*4 +
#   offset[i]*4`` and extends for ``offset[i+1] - offset[i]`` words. The
#   implied final entry ends exactly at end-of-file in all ten corpus files.
# * Instruction set [proven]: Ghidra decompilation of the retail interpreter
#   loop ``FUN_00413e40`` in Comic.exe (1999, sha256 prefix 078ca1c5). The
#   interpreter is a switch over the raw u32 opcode value with cases up to
#   701; operand widths below are counted case-by-case from the pc-advance
#   pattern in the decompilation (``*(uint **)((int)param_1 + 0x9f218)`` is
#   the instruction pointer; branches write ``base + target*4`` where base is
#   the entry's first word, so branch operands are word indices inside the
#   current entry).
# * Corpus validation [proven]: parsing all 916 entries across the ten
#   heroine programs with the width table below, **915/916 entries parse
#   end-to-end and 2,947/2,947 branch targets land exactly on instruction
#   boundaries**. The single failure (comeve.dat entry 10) is an unreferenced
#   anomalous entry — no call in the corpus targets it, and its stream
#   uniquely violates the opcode-101 shape exactly once in 12,908 uses.
# * Semantics [partial]: per-opcode behavior is documented in the support
#   doc from the decompilation; this module encodes only the structural
#   table (widths + branch operands), not execution semantics.
#
# A second, byte-indexed dispatch exists in the binary (table VA 0x415940,
# 114 slots, 65 dense handlers) — it is NOT the eve.dat interpreter (the real
# interpreter dispatches on the raw u32 value in a compiled switch) and is
# attributed to a different subsystem; see the support doc.


@dataclass(frozen=True)
class EveEntry:
    index: int
    word_offset: int
    words: tuple[int, ...]


@dataclass(frozen=True)
class EveDocument:
    count: int
    entries: tuple[EveEntry, ...]
    region_words: int


# Operand widths (in u32 words following the opcode) for every opcode the
# retail interpreter implements, counted from the decompilation. Opcode 20
# (EV_CHOICE) is variable-length: its first operand is a count N followed by
# N further string-id words, total width 1+N. Use ``eve_opcode_width`` rather
# than indexing this map directly.
EVE_OPCODE_WIDTHS = {
    0: 0, 1: 1, 2: 1, 3: 1, 4: 2, 5: 2, 6: 1, 7: 1, 8: 1, 9: 1, 10: 1, 11: 1,
    14: 1, 15: 1, 16: 2, 20: -1, 21: 2, 30: 1, 31: 1, 32: 2, 33: 1, 34: 2,
    35: 0, 36: 1, 40: 1, 41: 3, 42: 4, 43: 0, 44: 0, 45: 3, 46: 2, 47: 1,
    50: 0, 51: 1, 52: 0, 53: 0, 54: 1, 55: 1, 60: 0, 61: 2, 62: 2, 63: 2,
    64: 1, 65: 1, 66: 2, 70: 0, 71: 0, 72: 0, 73: 0, 76: 0, 77: 0, 78: 1,
    79: 1, 80: 1, 81: 0, 90: 1, 91: 1, 100: 1, 101: 0, 102: 0, 110: 1,
    111: 0, 112: 1, 113: 0,
    300: 2, 301: 2, 302: 1, 303: 1, 304: 1, 305: 2, 306: 2,
    315: 3, 316: 3, 317: 3, 318: 3, 319: 3, 320: 3, 323: 3,
    451: 3, 452: 3, 453: 3, 454: 3, 455: 3, 456: 3, 457: 3, 458: 3, 459: 3,
    460: 3, 461: 3, 462: 3, 463: 3, 464: 3, 465: 3, 466: 3, 467: 3, 468: 3,
    469: 3, 470: 2, 471: 2, 472: 2, 473: 2, 474: 2, 475: 2,
    480: 2, 481: 2, 482: 2, 483: 2, 484: 2, 485: 2,
    490: 1, 500: 0, 501: 0, 600: 1, 601: 0, 700: 0, 701: 1,
}

# Branch instructions and which operand index carries the jump target (a
# word index inside the current entry). Validated: 2,947/2,947 corpus targets
# land on instruction boundaries. Opcode 31-34 call-family operands reference
# entry indices rather than word positions and are not in this map.
EVE_BRANCH_OPERAND = {
    30: 0, 21: 1, 36: 0,
    315: 2, 316: 2, 317: 2, 318: 2, 319: 2, 320: 2, 323: 2,
    451: 2, 452: 2, 453: 2, 454: 2, 455: 2, 456: 2, 457: 2, 458: 2, 459: 2,
    460: 2, 461: 2, 462: 2, 463: 2, 464: 2, 465: 2, 466: 2, 467: 2, 468: 2,
    469: 2, 470: 1, 471: 1, 472: 1, 473: 1, 474: 1, 475: 1,
    480: 1, 481: 1, 482: 1, 483: 1, 484: 1, 485: 1,
}

# Opcode 20 (EV_CHOICE): variable width 1 + count.
EVE_CHOICE_OPCODE = 20

# Opcode 51 (EV_MSG) consumes one immediate — almost always a MES row index
# of the paired heroine string table (zero out-of-range across the corpus).
EVE_MSG_OPCODE = 51


def eve_opcode_width(opcode: int, following: int | None = None) -> int | None:
    """Return the operand width in words for one eve.dat opcode.

    ``following`` is the word after the opcode, required for the
    variable-length choice opcode 20. Returns ``None`` for unknown opcodes.
    """
    width = EVE_OPCODE_WIDTHS.get(opcode)
    if width is None:
        return None
    if width >= 0:
        return width
    if following is None:
        return None
    return 1 + following


def parse_eve(data: bytes) -> EveDocument:
    """Parse the entry-index structure of a Comic Party (1999) eve.dat program.

    Validates the count/offset-table shape and slices each entry's word
    stream. Use ``parse_eve_entry`` for instruction-level parsing.
    """
    if len(data) < 4:
        _fail('truncated eve.dat header')
    count = _u32(data, 0)
    if count > 100_000:
        _fail('implausible eve.dat entry count')
    base = 4 + count * 4
    if base > len(data):
        _fail('truncated eve.dat offset table')
    offsets = struct.unpack_from('<' + 'I' * count, data, 4) if count else ()
    region_bytes = len(data) - base
    if region_bytes % 4:
        _fail('eve.dat instruction region is not word-aligned')
    region_words = region_bytes // 4
    for index, offset in enumerate(offsets):
        if index and offset < offsets[index - 1]:
            _fail(f'eve.dat entry offset {index} is not monotonically ordered')
        if offset > region_words:
            _fail(f'eve.dat entry offset {index} is outside the instruction region')
    entries: list[EveEntry] = []
    for index, offset in enumerate(offsets):
        end = offsets[index + 1] if index + 1 < count else region_words
        start_byte = base + offset * 4
        nwords = end - offset
        words = struct.unpack_from('<' + 'I' * nwords, data, start_byte) if nwords else ()
        entries.append(EveEntry(index, offset, tuple(words)))
    return EveDocument(count, tuple(entries), region_words)


@dataclass(frozen=True)
class EveInstruction:
    start_word: int
    opcode: int
    operands: tuple[int, ...]

    @property
    def end_word(self) -> int:
        return self.start_word + 1 + len(self.operands)


def parse_eve_entry(words: Sequence[int]) -> tuple[EveInstruction, ...]:
    """Parse one eve.dat entry into instructions using the proven width table.

    Raises LeafLegacyFormatError on unknown opcodes or truncated operands;
    corpus validation shows 915/916 entries parse cleanly (the one anomaly is
    documented in the module notes).
    """
    instructions: list[EveInstruction] = []
    position = 0
    count = len(words)
    while position < count:
        opcode = words[position]
        if opcode == EVE_CHOICE_OPCODE:
            if position + 1 >= count:
                _fail(f'eve choice opcode truncated at word {position}')
            width = 1 + words[position + 1]
        else:
            width = EVE_OPCODE_WIDTHS.get(opcode)
            if width is None or width < 0:
                _fail(f'unknown eve opcode {opcode} at word {position}')
        if position + 1 + width > count:
            _fail(f'eve instruction operands overrun at word {position}')
        operands = tuple(words[position + 1:position + 1 + width])
        instructions.append(EveInstruction(position, opcode, operands))
        position += 1 + width
    return tuple(instructions)


def eve_branch_targets(instructions: Sequence[EveInstruction]) -> list[int]:
    """Return the jump-target word indices of every branch instruction."""
    targets: list[int] = []
    for instruction in instructions:
        index = EVE_BRANCH_OPERAND.get(instruction.opcode)
        if index is not None and index < len(instruction.operands):
            targets.append(instruction.operands[index])
    return targets


def parse_eve(data: bytes) -> EveDocument:
    """Parse the entry-index structure of a Comic Party (1999) eve.dat program.

    This validates the count/offset-table shape and slices each entry's word
    stream. It does not validate instruction boundaries — see the module
    notes above for the recovery status.
    """
    if len(data) < 4:
        _fail('truncated eve.dat header')
    count = _u32(data, 0)
    if count > 100_000:
        _fail('implausible eve.dat entry count')
    base = 4 + count * 4
    if base > len(data):
        _fail('truncated eve.dat offset table')
    offsets = struct.unpack_from('<' + 'I' * count, data, 4) if count else ()
    region_bytes = len(data) - base
    if region_bytes % 4:
        # The corpus is always word-aligned; a trailing partial word means a
        # corrupted or mis-read input.
        _fail('eve.dat instruction region is not word-aligned')
    region_words = region_bytes // 4
    for index, offset in enumerate(offsets):
        if index and offset < offsets[index - 1]:
            _fail(f'eve.dat entry offset {index} is not monotonically ordered')
        if offset > region_words:
            _fail(f'eve.dat entry offset {index} is outside the instruction region')
    entries: list[EveEntry] = []
    for index, offset in enumerate(offsets):
        end = offsets[index + 1] if index + 1 < count else region_words
        start_byte = base + offset * 4
        nwords = end - offset
        words = struct.unpack_from('<' + 'I' * nwords, data, start_byte) if nwords else ()
        entries.append(EveEntry(index, offset, tuple(words)))
    return EveDocument(count, tuple(entries), region_words)


# ---------------------------------------------------------------------------
# To Heart renewal SCN compressed script container


@dataclass(frozen=True)
class ScnBlock:
    index: int
    plaintext: bytes
    container_offset: int
    compressed_size: int


def toheart_scn_lzss_decompress(data: bytes, output_size: int) -> tuple[bytes, int]:
    """Decode one inverted-bit LVNS/SCN LZSS stream.

    Returns ``(still-xored plaintext bytes, compressed bytes consumed)``.  The
    caller XORs every output byte with 0xff, matching the validated proof
    implementation.  Splitting the operation this way preserves exact consumed
    input accounting.
    """
    ring = bytearray(b'\xff' * 4096)
    ring_position = 0xFEE
    out = bytearray()
    position = 0
    while len(out) < output_size:
        if position >= len(data):
            _fail('SCN LZSS input underrun')
        flags = data[position]
        position += 1
        for bit in range(7, -1, -1):
            if len(out) >= output_size:
                break
            if not ((flags >> bit) & 1):
                if position >= len(data):
                    _fail('SCN LZSS literal underrun')
                value = data[position]
                position += 1
                out.append(value)
                ring[ring_position] = value
                ring_position = (ring_position + 1) & 0xfff
            else:
                if position + 1 >= len(data):
                    _fail('SCN LZSS pair underrun')
                first = data[position] ^ 0xff
                second = data[position + 1] ^ 0xff
                position += 2
                source = (first >> 4) | (second << 4)
                for copy_index in range((first & 15) + 3):
                    value = ring[(source + copy_index) & 0xfff]
                    out.append(value)
                    ring[ring_position] = value
                    ring_position = (ring_position + 1) & 0xfff
                    if len(out) >= output_size:
                        break
    return bytes(out), position


def parse_scn_container(data: bytes) -> tuple[ScnBlock, ...]:
    if data == b'\x01\x00':
        # Four retail To Heart renewal scripts are two-byte system/placeholder
        # entries rather than compressed containers.
        return ()
    if len(data) < 16:
        _fail('truncated SCN container header')
    blocks: list[ScnBlock] = []
    position = 16
    while position + 4 <= len(data):
        output_size = _u32(data, position)
        if output_size == 0:
            break
        compressed, consumed = toheart_scn_lzss_decompress(data[position + 4:], output_size)
        plaintext = bytes(value ^ 0xff for value in compressed)
        blocks.append(ScnBlock(len(blocks), plaintext, position, consumed))
        position = (position + 4 + consumed + 15) & ~15
    if position > len(data):
        _fail('SCN block alignment overruns container')
    if any(value != 0 for value in data[position:]):
        _fail('nonzero trailing data in SCN container')
    return tuple(blocks)


def _scn_literal_compress_xorred(plaintext: bytes) -> bytes:
    """Compress plaintext with valid literal-only inverted SCN LZSS."""
    xored = bytes(value ^ 0xff for value in plaintext)
    out = bytearray()
    for base in range(0, len(xored), 8):
        group = xored[base:base + 8]
        out.append(0)
        out += group
    return bytes(out)


def pack_scn_container(blocks: Sequence[bytes]) -> bytes:
    """Pack the two plaintext SCN blocks used by To Heart renewal.

    The output is structurally valid but not byte-identical to retail because
    it uses deterministic literal-only compression.  Use it for mutation and
    structural QA, not for claiming compressor equivalence.
    """
    if len(blocks) != 2:
        _fail('To Heart SCN containers currently expect exactly two blocks')
    header = bytearray(16)
    struct.pack_into('<H', header, 0, 1)
    body = bytearray()
    for index, block in enumerate(blocks):
        start = 16 + len(body)
        if index == 1:
            if start % 16:
                _fail('internal SCN block alignment error')
            struct.pack_into('<H', header, 2, start // 16)
        compressed = _scn_literal_compress_xorred(block)
        body += struct.pack('<I', len(block)) + compressed
        while (16 + len(body)) % 16:
            body += b'\0'
    return bytes(header) + bytes(body)


def split_indexed_block(block: bytes) -> tuple[bytes, ...]:
    if len(block) < 2:
        _fail('truncated indexed SCN block')
    count = _u16(block, 0)
    if 2 + count * 2 > len(block):
        _fail('truncated indexed SCN entry table')
    offsets = list(struct.unpack_from('<' + 'H' * count, block, 2)) if count else []
    entries: list[bytes] = []
    for index, start in enumerate(offsets):
        end = offsets[index + 1] if index + 1 < count else len(block)
        if start < 2 + count * 2 or end < start or end > len(block):
            _fail(f'invalid indexed SCN entry span {index}')
        entries.append(block[start:end])
    return tuple(entries)


def build_indexed_block(entries: Sequence[bytes]) -> bytes:
    count = len(entries)
    position = 2 + count * 2
    offsets: list[int] = []
    for entry in entries:
        if position > 0xffff:
            _fail('indexed SCN block offset exceeds u16')
        offsets.append(position)
        position += len(entry)
    if position > 0xffff:
        _fail('indexed SCN block exceeds u16 addressing')
    return (struct.pack('<H', count)
            + (struct.pack('<' + 'H' * count, *offsets) if count else b'')
            + b''.join(entries))


# ---------------------------------------------------------------------------
# Comic Party DCE SPT structural script records

SPT_SENTINEL = 0xCCCCCCCC
SPT_TEXT_OPS = (0x1A, 0x1D)
SPT_CHOICE_OP = 0x0A

# Decimal opcode keys; this is the validated binary argument-count ABI.
SPT_FIXED_ARG_COUNTS = {0: 0, 1: 1, 2: 1, 3: 1, 4: 2, 5: 2, 6: 1, 7: 1, 8: 1, 9: 1, 11: 2, 12: 1, 13: 1, 14: 2, 15: 1, 16: 2, 17: 0, 18: 1, 19: 1, 20: 3, 21: 4, 22: 3, 23: 2, 24: 1, 25: 0, 27: 0, 28: 0, 30: 0, 31: 2, 32: 2, 33: 2, 34: 2, 35: 1, 36: 1, 37: 0, 38: 0, 39: 0, 40: 0, 41: 0, 42: 0, 43: 1, 44: 1, 45: 0, 46: 0, 47: 1, 48: 0, 49: 1, 50: 1, 51: 1, 52: 0, 53: 1, 54: 0, 55: 1, 56: 0, 57: 2, 58: 2, 59: 1, 60: 1, 61: 1, 62: 2, 63: 2, 64: 3, 65: 3, 66: 3, 67: 3, 68: 3, 69: 3, 70: 3, 71: 3, 72: 3, 73: 3, 74: 3, 75: 3, 76: 3, 77: 2, 78: 2, 79: 2, 80: 2, 81: 2, 82: 2, 83: 2, 84: 2, 85: 2, 86: 2, 87: 2, 88: 2, 89: 2, 90: 2, 91: 1, 92: 0, 93: 0, 94: 1, 95: 0, 96: 1, 97: 0, 98: 0, 99: 0, 100: 0, 101: 0, 102: 0, 103: 1, 104: 1, 105: 1, 106: 1, 107: 1, 108: 1, 109: 1, 110: 1, 111: 1, 112: 1, 113: 1, 114: 1, 115: 1, 116: 0, 117: 1, 118: 1, 119: 0, 120: 2, 121: 2, 122: 0, 123: 0, 124: 2, 125: 1, 126: 1, 127: 0, 128: 1, 129: 1, 130: 0, 131: 0, 132: 1, 133: 1, 134: 0, 135: 1, 136: 0, 137: 0, 138: 0, 139: 1, 99999: 1}


@dataclass(frozen=True)
class SptString:
    data: bytes
    padding: bytes


@dataclass(frozen=True)
class SptRecord:
    opcode: int
    args: tuple[int, ...]
    strings: tuple[SptString, ...]
    start_word: int
    end_word: int
    choice_count: int | None = None


@dataclass(frozen=True)
class SptSegment:
    old_start: int
    records: tuple[SptRecord, ...]
    terminal: tuple[int, ...]


@dataclass(frozen=True)
class SptDocument:
    entries: tuple[int, ...]
    segments: tuple[SptSegment, ...]


def _spt_word_stream(body: bytes) -> tuple[int, ...]:
    if len(body) % 4:
        _fail('SPT body is not word-aligned')
    if not body:
        return ()
    return struct.unpack('<' + 'I' * (len(body) // 4), body)


def _decode_spt_record(words: tuple[int, ...], body: bytes, start: int) -> SptRecord:
    pc = start
    opcode = words[pc]
    pc += 1
    args: tuple[int, ...] = ()
    strings: list[SptString] = []
    choice_count: int | None = None

    def read_string() -> SptString:
        nonlocal pc
        length = words[pc]
        pc += 1
        stride = (length >> 2) + 1
        byte_pos = pc * 4
        byte_end = byte_pos + length
        stride_end = (pc + stride) * 4
        if byte_end > len(body) or stride_end > len(body):
            _fail('SPT string overruns body')
        raw = body[byte_pos:byte_end]
        padding = body[byte_end:stride_end]
        pc += stride
        return SptString(raw, padding)

    if opcode in SPT_TEXT_OPS:
        strings.append(read_string())
        if pc + 4 > len(words):
            _fail('SPT text record overruns trailing words')
        args = tuple(words[pc:pc + 4])
        pc += 4
    elif opcode == SPT_CHOICE_OP:
        choice_count = words[pc]
        pc += 1
        for _ in range(choice_count):
            strings.append(read_string())
    else:
        if opcode not in SPT_FIXED_ARG_COUNTS:
            _fail(f'unknown SPT opcode {opcode:#x} at word {start}')
        count = SPT_FIXED_ARG_COUNTS[opcode]
        if pc + count > len(words):
            _fail('SPT fixed record overruns body')
        args = tuple(words[pc:pc + count])
        pc += count
    return SptRecord(opcode, args, tuple(strings), start, pc, choice_count)


def parse_spt(data: bytes) -> SptDocument:
    if len(data) < 4:
        _fail('truncated SPT header')
    count = _u32(data, 0)
    if count > 1_000_000:
        _fail('implausible SPT entry count')
    body_offset = 4 * (count + 1)
    if body_offset > len(data):
        _fail('truncated SPT entry table')
    entries = struct.unpack_from('<' + 'I' * count, data, 4) if count else ()
    body = data[body_offset:]
    words = _spt_word_stream(body)
    valid_starts: set[int] = set()
    for entry in entries:
        if entry == SPT_SENTINEL:
            continue
        if entry % 4 or entry > len(body):
            _fail(f'SPT entry offset {entry:#x} is not a body word boundary')
        valid_starts.add(entry // 4)
    starts = sorted({0} | valid_starts)
    segments: list[SptSegment] = []
    for index, start in enumerate(starts):
        end = starts[index + 1] if index + 1 < len(starts) else len(words)
        pc = start
        records: list[SptRecord] = []
        terminal: tuple[int, ...] = ()
        while pc < end:
            if words[pc] in (0, 0x8C) and all(value in (0, 0x8C) for value in words[pc:end]):
                terminal = tuple(words[pc:end])
                pc = end
                break
            record = _decode_spt_record(words, body, pc)
            if record.end_word > end:
                _fail('SPT record crosses a segment boundary')
            records.append(record)
            pc = record.end_word
        if pc != end:
            _fail('SPT segment decode overrun')
        segments.append(SptSegment(start * 4, tuple(records), terminal))
    return SptDocument(tuple(entries), tuple(segments))


def write_spt(document: SptDocument) -> bytes:
    body = bytearray()
    start_map: dict[int, int] = {}
    for segment in document.segments:
        if segment.old_start in start_map:
            _fail('duplicate SPT segment start')
        start_map[segment.old_start] = len(body)
        for record in segment.records:
            body += struct.pack('<I', record.opcode)
            if record.opcode in SPT_TEXT_OPS:
                if len(record.strings) != 1:
                    _fail('SPT text record must have exactly one string')
                string = record.strings[0]
                stride = (len(string.data) >> 2) + 1
                expected_padding = stride * 4 - len(string.data)
                padding = string.padding if len(string.padding) == expected_padding else b'\0' * expected_padding
                body += struct.pack('<I', len(string.data)) + string.data + padding
                if len(record.args) != 4:
                    _fail('SPT text record must have four trailing words')
                body += struct.pack('<4I', *record.args)
            elif record.opcode == SPT_CHOICE_OP:
                if record.choice_count != len(record.strings):
                    _fail('SPT choice count does not match strings')
                body += struct.pack('<I', record.choice_count or 0)
                for string in record.strings:
                    stride = (len(string.data) >> 2) + 1
                    expected_padding = stride * 4 - len(string.data)
                    padding = string.padding if len(string.padding) == expected_padding else b'\0' * expected_padding
                    body += struct.pack('<I', len(string.data)) + string.data + padding
            else:
                expected = SPT_FIXED_ARG_COUNTS.get(record.opcode)
                if expected is None:
                    _fail(f'unknown SPT opcode {record.opcode:#x}')
                if len(record.args) != expected:
                    _fail(f'SPT opcode {record.opcode:#x} argument count mismatch')
                if record.args:
                    body += struct.pack('<' + 'I' * len(record.args), *record.args)
        for word in segment.terminal:
            body += struct.pack('<I', word)
    new_entries: list[int] = []
    for entry in document.entries:
        if entry == SPT_SENTINEL:
            new_entries.append(entry)
        else:
            if entry not in start_map:
                _fail(f'SPT entry {entry:#x} has no segment')
            new_entries.append(start_map[entry])
    header = struct.pack('<I', len(new_entries))
    if new_entries:
        header += struct.pack('<' + 'I' * len(new_entries), *new_entries)
    return header + bytes(body)


def spt_text_rows(document: SptDocument) -> list[dict[str, object]]:
    rows: list[dict[str, object]] = []
    for segment_index, segment in enumerate(document.segments):
        for record_index, record in enumerate(segment.records):
            if record.opcode in SPT_TEXT_OPS and record.strings:
                rows.append({
                    'segment': segment_index,
                    'record': record_index,
                    'opcode': record.opcode,
                    'text': record.strings[0].data.decode('cp932', 'replace'),
                    'trailing': record.args,
                })
            elif record.opcode == SPT_CHOICE_OP:
                rows.append({
                    'segment': segment_index,
                    'record': record_index,
                    'opcode': record.opcode,
                    'choices': [string.data.decode('cp932', 'replace') for string in record.strings],
                })
    return rows


def validate_spt_branch_targets(document: SptDocument) -> list[tuple[int, int]]:
    """Return invalid (opcode, entry_index) branch operands in an SPT file.

    DCE branches store entry-table indices, not byte offsets. Resize relocation
    therefore only rewrites the entry table; the logical index operands must
    continue to resolve to a non-sentinel entry.
    """
    errors: list[tuple[int, int]] = []
    for segment in document.segments:
        for record in segment.records:
            targets: list[int] = []
            if record.opcode == 0x0C and record.args:
                targets = [record.args[0]]
            elif record.opcode == 0x0B and len(record.args) >= 2:
                targets = [record.args[1]]
            elif 0x40 <= record.opcode <= 0x45 and len(record.args) >= 3:
                targets = [record.args[2]]
            for target in targets:
                if target >= len(document.entries) or document.entries[target] == SPT_SENTINEL:
                    errors.append((record.opcode, target))
    return errors


# ---------------------------------------------------------------------------
# Routes DVD SDT/Escript structural instructions

SDT_HEADER_SIZE = 1032
SDT_TEXT_OPCODE_NAMES = {
    'ESC_SETMESSAGE', 'ESC_SETMESSAGE2', 'ESC_ADDMESSAGE', 'ESC_ADDMESSAGE2',
    'ESC_SETSELECTMES', 'ESC_SETSELECTMESEX', 'ESC_SETTEXT', 'ESC_SETTEXTEX',
    'ESC_SETCHIPMESSAGE',
}

SDT_SYSTEM_LENGTHS = {
    1: 2, 2: 4, 3: 7, 4: 4, 5: 3, 6: 9, 7: 12, 8: 9, 9: 12,
    10: 7, 11: 6, 12: 3, 13: 3, 14: 3, 15: 3, 16: 4, 17: 7,
    18: 4, 19: 7, 20: 4, 21: 7, 22: 4, 23: 7, 24: 4, 25: 7,
    26: 4, 27: 7, 28: 4, 29: 7, 30: 4, 31: 7, 33: 2, 34: 2,
    35: 3, 36: 2, 37: 4, 38: 4, 39: 2,
}


@dataclass(frozen=True)
class SdtInstruction:
    offset: int
    opcode: int
    length: int
    name: str
    params: tuple[dict[str, object], ...]


@dataclass(frozen=True)
class SdtDocument:
    header: bytes
    code: bytes
    instructions: tuple[SdtInstruction, ...]


def _sdt_system_length(code: bytes, position: int, opcode: int) -> int:
    if opcode in SDT_SYSTEM_LENGTHS:
        return SDT_SYSTEM_LENGTHS[opcode]
    if opcode == 32:
        if position + 5 > len(code):
            _fail('truncated SDT Calc instruction')
        return 5 + _u16(code, position + 3)
    if opcode == 40:
        if position + 3 > len(code):
            _fail('truncated SDT Run instruction')
        return 3 + code[position + 2]
    if opcode == 41:
        return 2
    _fail(f'unknown SDT system opcode {opcode} at {position:#x}')
    return 0


def _read_sdt_number(code: bytes, position: int) -> tuple[dict[str, object], int]:
    if position >= len(code):
        _fail('truncated SDT numeric parameter')
    mode = code[position]
    position += 1
    if mode == 2:
        if position >= len(code):
            _fail('truncated SDT expression length')
        length = code[position]
        position += 1
        if position + length > len(code):
            _fail('truncated SDT expression bytes')
        raw = code[position:position + length]
        position += length
        return {'kind': 'expr', 'text': raw.decode('cp932', 'replace')}, position
    if position + 4 > len(code):
        _fail('truncated SDT numeric literal')
    value = struct.unpack_from('<i', code, position)[0]
    position += 4
    return {'kind': 'num', 'value': value, 'mode': 'reg' if mode == 0 else 'lit'}, position


def _decode_sdt_event(code: bytes, position: int, opcode: int,
                      signatures: Sequence[str] = ESCRIPT_SIGNATURES) -> tuple[int, tuple[dict[str, object], ...]]:
    index = opcode - 64
    if index < 0 or index >= len(signatures):
        _fail(f'unknown SDT event opcode {opcode:#x} at {position:#x}')
    signature = signatures[index]
    params: list[dict[str, object]] = []
    relative = 2
    for kind in signature:
        current = position + relative
        if kind in 'RAa':
            if current >= len(code):
                _fail('truncated SDT byte parameter')
            type_name = {'R': 'ESC_REG', 'A': 'ESC_ADD', 'a': 'ESC_ASC'}[kind]
            params.append({'type': type_name, 'value': code[current]})
            relative += 1
        elif kind == 'c':
            if current + 2 > len(code):
                _fail('truncated SDT count parameter')
            params.append({'type': 'ESC_CNT', 'value': _u16(code, current)})
            relative += 2
        elif kind == 'N':
            value, end = _read_sdt_number(code, current)
            params.append({'type': 'ESC_NUM', 'value': value})
            relative = end - position
        elif kind == 's':
            if current >= len(code):
                _fail('truncated SDT string length')
            length = code[current]
            if current + 1 + length > len(code):
                _fail('truncated SDT string bytes')
            raw = code[current + 1:current + 1 + length]
            params.append({'type': 'ESC_STR', 'value': raw.decode('cp932', 'replace'), 'raw_hex': raw.hex()})
            relative += 1 + length
        elif kind == 'S':
            if current + 2 > len(code):
                _fail('truncated SDT long-string length')
            length = _u16(code, current)
            if current + 2 + length > len(code):
                _fail('truncated SDT long-string bytes')
            raw = code[current + 2:current + 2 + length]
            params.append({'type': 'ESC_STR2', 'value': raw.decode('cp932', 'replace'), 'raw_hex': raw.hex()})
            relative += 2 + length
        elif kind == 'C':
            if current + 2 > len(code):
                _fail('truncated SDT comparison parameter')
            value, end = _read_sdt_number(code, current + 2)
            params.append({'type': 'ESC_CMP', 'value': {
                'reg': code[current], 'cmp': code[current + 1], 'value': value,
            }})
            relative = end - position
        else:  # pragma: no cover - table generation guard
            _fail(f'unknown generated SDT parameter kind {kind!r}')
    return relative, tuple(params)


def parse_sdt_instructions(code: bytes, profile: str = 'kcap-routes') -> tuple[SdtInstruction, ...]:
    names, signatures = SDT_PROFILES[profile]
    instructions: list[SdtInstruction] = []
    position = 0
    while position < len(code):
        if position + 2 > len(code):
            _fail(f'trailing byte in SDT instruction stream at {position:#x}')
        opcode = _u16(code, position)
        if opcode < 42:
            length = _sdt_system_length(code, position, opcode)
            index = opcode
            system_names = ('Start', 'End', 'MovR', 'MovV', 'Swap', 'Rand', 'IfR', 'IfV',
                            'IfElseR', 'IfElseV', 'Loop', 'Goto', 'Inc', 'Dec', 'Not', 'Neg',
                            'AddR', 'AddV', 'SubR', 'SubV', 'MulR', 'MulV', 'DivR', 'DivV',
                            'ModR', 'ModV', 'AndR', 'AndV', 'OrR', 'OrV', 'XorR', 'XorV',
                            'Calc', 'Pusha', 'Popa', 'Call', 'Ret', 'Wait', 'TWait', 'Run',
                            'SLoad', 'TStart')
            name = system_names[index] if index < len(system_names) else f'SYS{opcode}'
            params: tuple[dict[str, object], ...] = ()
        else:
            length, params = _decode_sdt_event(code, position, opcode, signatures)
            index = opcode - 64
            name = names[index] if 0 <= index < len(names) else f'EVENT{opcode}'
        if length <= 0 or position + length > len(code):
            _fail(f'SDT instruction at {position:#x} has invalid length {length}')
        instructions.append(SdtInstruction(position, opcode, length, name, params))
        position += length
    return tuple(instructions)


def parse_sdt(data: bytes, profile: str = 'kcap-routes') -> SdtDocument:
    if len(data) < SDT_HEADER_SIZE:
        _fail('truncated SDT header')
    if data[0:2] != b'L\0' or data[2:4] != b'F\0':
        _fail('bad SDT header magic')
    declared_size = _u32(data, 4)
    if declared_size != len(data):
        _fail(f'SDT declared size {declared_size} does not match input size {len(data)}')
    header = data[:SDT_HEADER_SIZE]
    code = data[SDT_HEADER_SIZE:]
    return SdtDocument(header, code, parse_sdt_instructions(code, profile))


def build_sdt(header: bytes, code: bytes) -> bytes:
    if len(header) != SDT_HEADER_SIZE:
        _fail('SDT header must be exactly 1032 bytes')
    updated = bytearray(header)
    struct.pack_into('<I', updated, 4, SDT_HEADER_SIZE + len(code))
    return bytes(updated) + code


def reassemble_sdt_code(code: bytes, instructions: Sequence[SdtInstruction],
                        replacements: dict[int, bytes] | None = None) -> bytes:
    """Reassemble instructions and remap IfV/Goto absolute byte targets.

    ``replacements`` maps an original instruction offset to a complete replacement
    instruction.  Replacement instructions must retain their original opcode;
    changing control-flow kind is outside this structural layer.
    """
    replacements = replacements or {}
    known_offsets = {instruction.offset for instruction in instructions}
    unknown_replacements = sorted(set(replacements) - known_offsets)
    if unknown_replacements:
        _fail(f'SDT replacement offsets are not instruction boundaries: {unknown_replacements!r}')
    pieces: list[tuple[SdtInstruction, bytes]] = []
    position_map: dict[int, int] = {}
    output_position = 0
    expected_offset = 0
    for instruction in instructions:
        if instruction.offset != expected_offset:
            _fail('SDT instruction sequence is not contiguous')
        piece = replacements.get(instruction.offset,
                                 code[instruction.offset:instruction.offset + instruction.length])
        if len(piece) < 2 or _u16(piece, 0) != instruction.opcode:
            _fail(f'SDT replacement at {instruction.offset:#x} changes the opcode')
        position_map[instruction.offset] = output_position
        pieces.append((instruction, bytes(piece)))
        output_position += len(piece)
        expected_offset = instruction.offset + instruction.length
    if expected_offset != len(code):
        _fail('SDT instruction sequence does not cover the code stream exactly')
    position_map[len(code)] = output_position
    new_code = bytearray().join(piece for _, piece in pieces)
    for instruction, piece in pieces:
        if instruction.opcode == 7:  # IfV, absolute target at instruction +8
            if len(piece) < 12:
                _fail('truncated IfV replacement')
            target = struct.unpack_from('<i', piece, 8)[0]
            if target not in position_map:
                _fail(f'IfV target {target:#x} is not an instruction boundary')
            struct.pack_into('<i', new_code, position_map[instruction.offset] + 8, position_map[target])
        elif instruction.opcode == 11:  # Goto, absolute target at instruction +2
            if len(piece) < 6:
                _fail('truncated Goto replacement')
            target = struct.unpack_from('<i', piece, 2)[0]
            if target not in position_map:
                _fail(f'Goto target {target:#x} is not an instruction boundary')
            struct.pack_into('<i', new_code, position_map[instruction.offset] + 2, position_map[target])
    return bytes(new_code)


def resize_sdt_instruction(data: bytes, instruction_offset: int, replacement: bytes) -> bytes:
    """Return a complete SDT file with one instruction replaced and branches remapped."""
    document = parse_sdt(data)
    new_code = reassemble_sdt_code(document.code, document.instructions,
                                   {instruction_offset: replacement})
    return build_sdt(document.header, new_code)


def sdt_text_rows(document: SdtDocument, profile: str = 'kcap-routes') -> list[dict[str, object]]:
    rows: list[dict[str, object]] = []
    names, _signatures = SDT_PROFILES[profile]
    text_opcodes = {64 + index for index, name in enumerate(names)
                    if name in SDT_TEXT_OPCODE_NAMES}
    for instruction in document.instructions:
        if instruction.opcode not in text_opcodes:
            continue
        string_params = [param for param in instruction.params
                         if param.get('type') in ('ESC_STR', 'ESC_STR2') and param.get('value')]
        rows.append({
            'offset': instruction.offset,
            'opcode': instruction.opcode,
            'name': instruction.name,
            'strings': [param['value'] for param in string_params],
            'string_raw_hex': [param.get('raw_hex', '') for param in string_params],
            'params': instruction.params,
        })
    return rows


# ---------------------------------------------------------------------------
# Maintainer CLI

ARCHIVE_FORMATS = ('leafpack', 'pak1v2', 'ar10', 'kcapv2')
CONTAINER_FORMATS = ('mes', 'scn', 'spt', 'sdt')


def _archive_entries(fmt: str, data: bytes):
    if fmt == 'leafpack':
        archive = parse_leafpack(data)
        return archive.entries, None
    if fmt == 'pak1v2':
        archive = parse_pak1v2(data)
        return archive.entries, None
    if fmt == 'ar10':
        archive = parse_ar10(data)
        return archive.entries, archive.archive_key
    if fmt == 'kcapv2':
        archive = parse_kcapv2(data)
        return archive.entries, None
    _fail(f'unknown archive format {fmt}')
    return (), None


def _extract_archive_member(fmt: str, data: bytes, entry, key: int | None) -> bytes:
    if fmt == 'leafpack':
        return extract_leafpack_member(data, entry)
    if fmt == 'pak1v2':
        return extract_pak1v2_member(data, entry)
    if fmt == 'ar10':
        return extract_ar10_member(data, key or 0, entry)
    if fmt == 'kcapv2':
        return extract_kcapv2_member(data, entry)
    _fail(f'unknown archive format {fmt}')
    return b''


def _safe_member_path(outdir: Path, name: str, index: int) -> Path:
    normalized = name.replace('\\', '/').lstrip('/')
    parts = [part for part in normalized.split('/') if part not in ('', '.')]
    if not parts or any(part == '..' or ':' in part for part in parts):
        normalized = f'{index:05d}_{Path(normalized).name or "member.bin"}'
        parts = [normalized]
    return outdir.joinpath(*parts)


def _cmd_list(args: argparse.Namespace) -> int:
    data = Path(args.archive).read_bytes()
    entries, _ = _archive_entries(args.format, data)
    for entry in entries:
        if args.format == 'leafpack':
            print(f'{entry.index:5d} {entry.size:10d} {entry.name}')
        elif args.format == 'pak1v2':
            print(f'{entry.index:5d} type={entry.compression} {entry.stored_size:10d} {entry.name}')
        elif args.format == 'ar10':
            print(f'{entry.index:5d} @{entry.relative_offset:10d} {entry.name}')
        else:
            print(f'{entry.index:5d} type={entry.entry_type} {entry.size:10d} {entry.name}')
    return 0


def _cmd_extract(args: argparse.Namespace) -> int:
    data = Path(args.archive).read_bytes()
    entries, key = _archive_entries(args.format, data)
    outdir = Path(args.outdir)
    outdir.mkdir(parents=True, exist_ok=True)
    for entry in entries:
        payload = _extract_archive_member(args.format, data, entry, key)
        target = _safe_member_path(outdir, entry.name, entry.index)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(payload)
    print(f'extracted {len(entries)} members to {outdir}')
    return 0


def _validate_archive(fmt: str, path: Path) -> int:
    data = path.read_bytes()
    entries, key = _archive_entries(fmt, data)
    extracted = 0
    total_bytes = 0
    stored_rows = []
    plain_rows = []
    for entry in entries:
        payload = _extract_archive_member(fmt, data, entry, key)
        extracted += 1
        total_bytes += len(payload)
        if fmt == 'leafpack':
            plain_rows.append((entry.name, payload))
        elif fmt == 'pak1v2':
            stored_rows.append((entry.name, entry.compression,
                                data[entry.offset:entry.offset + entry.stored_size]))
        elif fmt == 'ar10':
            stored_rows.append((entry.name, stored_ar10_member(data, key or 0, entry)))
        elif fmt == 'kcapv2':
            plain_rows.append((entry.entry_type, entry.name, payload))
    exact = None
    rebuilt_size = None
    if fmt == 'leafpack':
        rebuilt = write_leafpack(plain_rows)
        exact = rebuilt == data
        rebuilt_size = len(rebuilt)
    elif fmt == 'pak1v2':
        rebuilt = write_pak1v2(stored_rows)
        exact = rebuilt == data
        rebuilt_size = len(rebuilt)
    elif fmt == 'ar10':
        rebuilt = write_ar10(stored_rows, key or 0)
        exact = rebuilt == data
        rebuilt_size = len(rebuilt)
    elif fmt == 'kcapv2':
        rebuilt = write_kcapv2_uncompressed(plain_rows)
        rebuilt_size = len(rebuilt)
        reparsed = parse_kcapv2(rebuilt)
        exact = (len(reparsed.entries) == len(plain_rows)
                 and all(extract_kcapv2_member(rebuilt, row) == payload
                         for row, (_, _, payload) in zip(reparsed.entries, plain_rows)))
    print(f'{path.name}: entries={extracted} extracted_bytes={total_bytes} '
          f'rebuilt_size={rebuilt_size} roundtrip={"pass" if exact else "fail"} '
          f'sha256={hashlib.sha256(data).hexdigest()}')
    return 0 if exact else 1


def _validate_container(fmt: str, path: Path) -> int:
    data = path.read_bytes()
    if fmt == 'mes':
        document = parse_mes(data)
        rebuilt = build_mes(document.count, document.metadata, document.rows)
        detail = f'rows={document.count}'
    elif fmt == 'scn':
        blocks = parse_scn_container(data)
        if not blocks and data == b'\x01\x00':
            print(f'{path.name}: blocks=0 semantic_roundtrip=pass '
                  f'note=system-placeholder sha256={hashlib.sha256(data).hexdigest()}')
            return 0
        rebuilt = pack_scn_container([block.plaintext for block in blocks])
        reparsed = parse_scn_container(rebuilt)
        semantic = [block.plaintext for block in reparsed] == [block.plaintext for block in blocks]
        print(f'{path.name}: blocks={len(blocks)} semantic_roundtrip={"pass" if semantic else "fail"} '
              f'note=literal-compressor-output-differs sha256={hashlib.sha256(data).hexdigest()}')
        return 0 if semantic else 1
    elif fmt == 'spt':
        document = parse_spt(data)
        rebuilt = write_spt(document)
        detail = (f'entries={len(document.entries)} segments={len(document.segments)} '
                  f'text_rows={len(spt_text_rows(document))}')
    elif fmt == 'sdt':
        document = parse_sdt(data)
        code = reassemble_sdt_code(document.code, document.instructions)
        rebuilt = build_sdt(document.header, code)
        detail = (f'instructions={len(document.instructions)} '
                  f'text_rows={len(sdt_text_rows(document))}')
    else:
        _fail(f'unknown container format {fmt}')
    passed = rebuilt == data
    print(f'{path.name}: {detail} byte_roundtrip={"pass" if passed else "fail"} '
          f'sha256={hashlib.sha256(data).hexdigest()}')
    return 0 if passed else 1


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description='legacy Leaf format inspection/validation')
    sub = parser.add_subparsers(dest='command', required=True)

    list_parser = sub.add_parser('list', help='list archive members')
    list_parser.add_argument('format', choices=ARCHIVE_FORMATS)
    list_parser.add_argument('archive')
    list_parser.set_defaults(func=_cmd_list)

    extract_parser = sub.add_parser('extract', help='extract archive members')
    extract_parser.add_argument('format', choices=ARCHIVE_FORMATS)
    extract_parser.add_argument('archive')
    extract_parser.add_argument('outdir')
    extract_parser.set_defaults(func=_cmd_extract)

    validate_archive = sub.add_parser('validate-archive', help='validate archive parse/extract/rebuild')
    validate_archive.add_argument('format', choices=ARCHIVE_FORMATS)
    validate_archive.add_argument('archive', nargs='+')

    validate_container = sub.add_parser('validate-container', help='validate script container structure')
    validate_container.add_argument('format', choices=CONTAINER_FORMATS)
    validate_container.add_argument('container', nargs='+')

    args = parser.parse_args(argv)
    try:
        if args.command == 'validate-archive':
            status = 0
            for name in args.archive:
                status |= _validate_archive(args.format, Path(name))
            return status
        if args.command == 'validate-container':
            status = 0
            for name in args.container:
                status |= _validate_container(args.format, Path(name))
            return status
        return args.func(args)
    except (LeafLegacyFormatError, OSError, struct.error) as exc:
        print(f'error: {exc}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    raise SystemExit(main())
