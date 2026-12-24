#!/usr/bin/env python3
"""Inventory candidate text-bearing graphics in legacy Leaf game archives.

The scanner is deliberately byte-oriented and owner-local.  It reads archives
without extracting game assets to disk, decodes enough image data to record
geometry/transparency/pixel evidence, and emits archive/member/frame/layer keys
compatible with the runtime-overlay image contract.  Committed evidence must
remain metadata and hashes only.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import re
import struct
import zlib
from concurrent.futures import ProcessPoolExecutor
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from pathlib import Path
from typing import Sequence

try:
    import numpy as _np
except ImportError:  # pragma: no cover - owner validation environment has numpy
    _np = None

try:
    import leaflegacy as ll
except ImportError:  # pragma: no cover - supports package-style imports
    from . import leaflegacy as ll


IMAGE_INVENTORY_FORMAT = 'leaflegacy-image-inventory-v1'
IMAGE_INVENTORY_SUMMARY_FORMAT = 'leaflegacy-image-inventory-summary-v1'

GAME_CONFIGS = {
    'routes': {
        'profile': 'kcap-routes',
        'pack_game': 'routes-dvd-jp',
        'archives': [
            {'path': 'Routes DVD/disc1/INSTALL/BAK.PAK', 'kind': 'kcapv2'},
            {'path': 'Routes DVD/disc1/INSTALL/GRP.PAK', 'kind': 'kcapv2'},
        ],
    },
    'toheart-renewal': {
        'profile': 'lvns3-toheart',
        'pack_game': 'toheart-renewal-jp',
        'archives': [
            {'path': 'ToHeart Renewal/disc1/INSTALL/LVNS3DAT.PAK', 'kind': 'leafpack'},
        ],
    },
    'comic-party-1999': {
        'profile': 'pak1-comic99',
        'pack_game': 'comic-party-1999-jp',
        'archive_glob': 'Comic Party/installed-voice/Group1/*.pak',
        'archive_kind': 'pak1v2',
        'skip_archives': {'sound.pak', 'voice.pak'},
    },
    'comic-party-dce': {
        'profile': 'ar10-comipa-dce',
        'pack_game': 'comic-party-dce-jp',
        'archives': [
            {'path': 'Comic Party Renewal/disc1/BIN/BG.AR1', 'kind': 'ar10'},
            {'path': 'Comic Party Renewal/disc1/BIN/BUSTUP.AR1', 'kind': 'ar10'},
            {'path': 'Comic Party Renewal/disc1/BIN/CHIP.AR1', 'kind': 'ar10'},
            {'path': 'Comic Party Renewal/disc1/BIN/EVENT.AR1', 'kind': 'ar10'},
            {'path': 'Comic Party Renewal/disc1/BIN/FRAME.AR1', 'kind': 'ar10'},
        ],
    },
}

IMAGE_EXTENSIONS = {'.bmp', '.bjr', '.lf2', '.lfg', '.grp', '.cz1'}


class LeafLegacyImageError(ValueError):
    """Raised when a legacy-Leaf image structure is malformed."""


def _fail(message: str) -> None:
    raise LeafLegacyImageError(message)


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


def sha256_bytes(data: bytes | bytearray | memoryview) -> str:
    return hashlib.sha256(data).hexdigest()


def canonical_json_bytes(value) -> bytes:
    return json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(',', ':')).encode('utf-8')


def utc_now() -> str:
    from datetime import datetime, timezone
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace('+00:00', 'Z')


@dataclass
class DecodedImage:
    image_format: str
    width: int
    height: int
    rgba: bytes | None
    bits_per_pixel: int
    channels: int
    alpha_mode: str
    bottom_up: bool = False
    position: tuple[int, int] | None = None
    backing_size: tuple[int, int] | None = None
    frame_count: int = 1
    extra: dict = field(default_factory=dict)
    warnings: list[str] = field(default_factory=list)


# ---------------------------------------------------------------------------
# Palette/pixel conversion helpers


def _palette_to_rgba(indices: bytes, width: int, height: int,
                     palette_entries: dict[int, tuple[int, int, int]],
                     alpha: bytes | None = None,
                     transparent_index: int | None = None,
                     bottom_up: bool = False) -> bytes:
    expected = width * height
    if len(indices) < expected:
        _fail(f'palette image underrun: got {len(indices)} of {expected} pixels')
    indices = indices[:expected]
    if alpha is not None:
        if len(alpha) < expected:
            _fail(f'alpha plane underrun: got {len(alpha)} of {expected} pixels')
        alpha = alpha[:expected]

    if _np is not None:
        index_array = _np.frombuffer(indices, dtype=_np.uint8).reshape((height, width))
        alpha_array = None
        if alpha is not None:
            alpha_array = _np.frombuffer(alpha, dtype=_np.uint8).reshape((height, width))
            if bottom_up:
                alpha_array = alpha_array[::-1]
        if bottom_up:
            index_array = index_array[::-1]
        palette = _np.zeros((256, 4), dtype=_np.uint8)
        palette[:, 3] = 255
        for index, (red, green, blue) in palette_entries.items():
            if 0 <= index < 256:
                palette[index] = (red, green, blue, 255)
        rgba = palette[index_array]
        if alpha_array is not None:
            rgba[:, :, 3] = alpha_array
        if transparent_index is not None:
            rgba[index_array == transparent_index, 3] = 0
        return rgba.tobytes()

    out = bytearray(expected * 4)
    if bottom_up:
        rows = [indices[(height - 1 - y) * width:(height - y) * width] for y in range(height)]
        indices = b''.join(rows)
        if alpha is not None:
            alpha_rows = [alpha[(height - 1 - y) * width:(height - y) * width] for y in range(height)]
            alpha = b''.join(alpha_rows)
    for pos, index in enumerate(indices):
        red, green, blue = palette_entries.get(index, (0, 0, 0))
        out[pos * 4] = red
        out[pos * 4 + 1] = green
        out[pos * 4 + 2] = blue
        if index == transparent_index:
            out[pos * 4 + 3] = 0
        elif alpha is not None:
            out[pos * 4 + 3] = alpha[pos]
        else:
            out[pos * 4 + 3] = 255
    return bytes(out)


def _indices_to_rgba_grayscale(indices: bytes, width: int, height: int,
                               palette_entries: dict[int, tuple[int, int, int]] | None = None,
                               alpha: bytes | None = None,
                               transparent_index: int | None = None,
                               bottom_up: bool = False) -> bytes:
    if palette_entries is None:
        palette_entries = {index: (index, index, index) for index in range(256)}
    return _palette_to_rgba(indices, width, height, palette_entries, alpha,
                            transparent_index, bottom_up)


# ---------------------------------------------------------------------------
# Leaf BMP and retail Routes BJR


def decode_leaf_bmp(data: bytes) -> DecodedImage:
    if len(data) < 54 or data[:2] != b'BM':
        _fail('not a BMP file')
    file_size = _u32(data, 2)
    if file_size > len(data):
        _fail('truncated BMP file')
    reserved1 = _u16(data, 6)
    pixel_offset = _u32(data, 10)
    dib_size = _u32(data, 14)
    if dib_size < 40:
        _fail(f'unsupported BMP DIB size {dib_size}')
    if len(data) < 14 + dib_size or pixel_offset < 14 + dib_size or pixel_offset > len(data):
        _fail('truncated BMP header/palette')
    width_raw, height_raw = struct.unpack_from('<ii', data, 18)
    if width_raw <= 0 or height_raw == 0:
        _fail(f'unsupported BMP dimensions {width_raw}x{height_raw}')
    width = width_raw
    height = abs(height_raw)
    planes = _u16(data, 26)
    bits_per_pixel = _u16(data, 28)
    compression = _u32(data, 30)
    if planes != 1:
        _fail(f'unsupported BMP plane count {planes}')
    if compression != 0:
        _fail(f'unsupported BMP compression {compression}')
    if bits_per_pixel not in (8, 24, 32):
        _fail(f'unsupported BMP bit depth {bits_per_pixel}')

    x_pels = _u32(data, 38)
    y_pels = _u32(data, 42)
    colors_used = _u32(data, 46)
    bytes_per_pixel = bits_per_pixel // 8
    row_stride = (width * bytes_per_pixel + 3) & ~3
    plane_bytes = row_stride * height
    has_alpha_plane = bits_per_pixel == 8 and reserved1 != 0
    required_bytes = plane_bytes * (2 if has_alpha_plane else 1)
    if len(data) - pixel_offset < required_bytes:
        _fail(f'truncated BMP payload: need {required_bytes} bytes at offset {pixel_offset}, '
              f'have {len(data) - pixel_offset}')

    bottom_up = height_raw > 0
    warnings: list[str] = []

    if _np is not None:
        plane = _np.frombuffer(data, dtype=_np.uint8, count=plane_bytes,
                               offset=pixel_offset).reshape((height, row_stride))
        if bits_per_pixel == 8:
            indices = plane[:, :width].copy()
            if bottom_up:
                indices = indices[::-1]
            palette_start = 14 + dib_size
            available_entries = (pixel_offset - palette_start) // 4
            declared_entries = 256 if colors_used == 0 else colors_used
            entry_count = min(available_entries, declared_entries, 256)
            if entry_count == 0:
                _fail('8-bit BMP has no palette entries')
            palette_raw = _np.frombuffer(data, dtype=_np.uint8, count=entry_count * 4,
                                         offset=palette_start).reshape((entry_count, 4))
            palette = _np.zeros((256, 4), dtype=_np.uint8)
            palette[:, 3] = 255
            palette[:entry_count, 0] = palette_raw[:, 2]
            palette[:entry_count, 1] = palette_raw[:, 1]
            palette[:entry_count, 2] = palette_raw[:, 0]
            rgba = palette[indices]
            if has_alpha_plane:
                alpha_plane = _np.frombuffer(data, dtype=_np.uint8, count=plane_bytes,
                                             offset=pixel_offset + plane_bytes)
                alpha_plane = alpha_plane.reshape((height, row_stride))[:, :width]
                rgba[:, :, 3] = alpha_plane
            rgba[indices == 0, 3] = 0
            rgba_bytes = rgba.tobytes()
        else:
            rows = plane[:, :width * bytes_per_pixel].copy()
            if bottom_up:
                rows = rows[::-1]
            pixels = rows.reshape((height, width, bytes_per_pixel))
            rgba = _np.empty((height, width, 4), dtype=_np.uint8)
            rgba[:, :, 0] = pixels[:, :, 2]
            rgba[:, :, 1] = pixels[:, :, 1]
            rgba[:, :, 2] = pixels[:, :, 0]
            rgba[:, :, 3] = pixels[:, :, 3] if bits_per_pixel == 32 else 255
            rgba_bytes = rgba.tobytes()
    else:  # pragma: no cover - exercised only on minimal Python installations
        palette_entries: dict[int, tuple[int, int, int]] = {}
        if bits_per_pixel == 8:
            palette_start = 14 + dib_size
            available_entries = (pixel_offset - palette_start) // 4
            declared_entries = 256 if colors_used == 0 else colors_used
            entry_count = min(available_entries, declared_entries, 256)
            if entry_count == 0:
                _fail('8-bit BMP has no palette entries')
            for index in range(entry_count):
                pos = palette_start + index * 4
                palette_entries[index] = (data[pos + 2], data[pos + 1], data[pos])
        rgba = bytearray(width * height * 4)
        for y in range(height):
            source_y = height - 1 - y if bottom_up else y
            row_start = pixel_offset + source_y * row_stride
            alpha_row_start = pixel_offset + plane_bytes + y * row_stride
            for x in range(width):
                out = (y * width + x) * 4
                if bits_per_pixel == 8:
                    color_index = data[row_start + x]
                    red, green, blue = palette_entries.get(color_index, (0, 0, 0))
                    alpha = 0 if color_index == 0 else (
                        data[alpha_row_start + x] if has_alpha_plane else 255)
                elif bits_per_pixel == 24:
                    pos = row_start + x * 3
                    red, green, blue, alpha = data[pos + 2], data[pos + 1], data[pos], 255
                else:
                    pos = row_start + x * 4
                    red, green, blue, alpha = data[pos + 2], data[pos + 1], data[pos], data[pos + 3]
                rgba[out:out + 4] = bytes((red, green, blue, alpha))
        rgba_bytes = bytes(rgba)

    semantic_metadata = reserved1 != 0
    position = (x_pels & 0xffff, y_pels & 0xffff) if semantic_metadata else None
    backing = (x_pels >> 16, y_pels >> 16) if semantic_metadata else None
    alpha_mode = 'none'
    if bits_per_pixel == 8:
        alpha_mode = 'alpha-plane+color-key0' if has_alpha_plane else 'color-key0'
    elif bits_per_pixel == 32:
        alpha_mode = 'alpha-channel'
    return DecodedImage(
        image_format='leaf-bmp',
        width=width,
        height=height,
        rgba=rgba_bytes,
        bits_per_pixel=bits_per_pixel,
        channels=4 if bits_per_pixel == 32 else (2 if has_alpha_plane else 1),
        alpha_mode=alpha_mode,
        bottom_up=bottom_up,
        position=position,
        backing_size=backing,
        extra={
            'bmp_file_size': file_size,
            'bmp_reserved1': reserved1,
            'bmp_reserved2': _u16(data, 8),
            'bmp_x_pels_per_meter_raw': x_pels,
            'bmp_y_pels_per_meter_raw': y_pels,
            'bmp_colors_used': colors_used,
            'bmp_pixel_offset': pixel_offset,
        },
        warnings=warnings,
    )


def _bjr_metrics(data: bytes) -> tuple[int, int, int, int]:
    if len(data) < 54 or data[:2] != b'BM':
        _fail('not a BJR/BMP file')
    pixel_offset = _u32(data, 10)
    width_raw, height_raw = struct.unpack_from('<ii', data, 18)
    bits_per_pixel = _u16(data, 28)
    compression = _u32(data, 30)
    if width_raw <= 0 or height_raw == 0 or bits_per_pixel != 24 or compression != 0:
        _fail(f'unsupported BJR geometry {width_raw}x{height_raw} '
              f'bpp={bits_per_pixel} compression={compression}')
    width = width_raw
    height = abs(height_raw)
    row_stride = width * 3 + width % 4
    required = pixel_offset + row_stride * height
    if required > len(data):
        _fail(f'truncated BJR payload: need {required} bytes, have {len(data)}')
    return width, height, row_stride, pixel_offset


def decrypt_leaf_bjr(data: bytes, member_name: str) -> bytes:
    """Decrypt retail Routes BJR row permutation using exact member casing."""
    width, height, row_stride, pixel_offset = _bjr_metrics(data)
    try:
        encoded = member_name.encode('cp932')
    except UnicodeEncodeError as exc:
        raise LeafLegacyImageError(f'BJR member name is not representable in CP932: {member_name!r}') from exc
    if not encoded:
        _fail('BJR member name is empty')
    key1 = 0x10000 - sum(encoded)
    key2 = sum(encoded)
    key3 = 0
    for value in encoded:
        key3 ^= value

    output = bytearray(data)
    y = key3 % height
    pixel_width = width * 3
    for output_row in range(height):
        y = (y + 7) % height
        source_start = pixel_offset + y * row_stride
        output_start = pixel_offset + output_row * row_stride
        source = data[source_start:source_start + pixel_width]
        if _np is not None:
            source_array = _np.frombuffer(source, dtype=_np.uint8).astype(_np.int32)
            plain = _np.empty_like(source_array)
            even = source_array[0::2]
            odd = source_array[1::2]
            plain[0::2] = (0x100ff - even - key1) % 256
            plain[1::2] = (odd - key2 + 0x10000) % 256
            output[output_start:output_start + pixel_width] = plain.astype(_np.uint8).tobytes()
        else:  # pragma: no cover
            row = bytearray(pixel_width)
            for x, source_value in enumerate(source):
                if x % 2 == 0:
                    row[x] = (0x100ff - source_value - key1) % 256
                else:
                    row[x] = (source_value - key2 + 0x10000) % 256
            output[output_start:output_start + pixel_width] = row
    return bytes(output)


def decode_leaf_bjr(data: bytes, member_name: str) -> DecodedImage:
    decrypted = decrypt_leaf_bjr(data, member_name)
    image = decode_leaf_bmp(decrypted)
    image.image_format = 'leaf-bjr'
    image.extra['decrypted_bmp_sha256'] = sha256_bytes(decrypted)
    image.extra['bjr_keyed_by_exact_member_name'] = True
    return image


# ---------------------------------------------------------------------------
# To Heart LF2/LFG


def leaf_custom_lzss_decompress(data: bytes, output_size: int,
                                return_consumed: bool = False) -> bytes | tuple[bytes, int]:
    """Decode the inverted-input Leaf 4 KiB LZSS used by LF2."""
    dictionary = bytearray(0x1000)
    dictionary_position = 0xfee
    out = bytearray()
    position = 0
    control = 0
    while len(out) < output_size and position < len(data):
        control = (control << 1) & 0xffff
        if not (control & 0x80):
            control = ((data[position] ^ 0xff) << 8) | 0xff
            position += 1
        if (control >> 15) & 1:
            if position >= len(data):
                break
            value = data[position] ^ 0xff
            position += 1
            out.append(value)
            dictionary[dictionary_position] = value
            dictionary_position = (dictionary_position + 1) & 0xfff
        else:
            if position + 2 > len(data):
                break
            token = ((data[position + 1] ^ 0xff) << 8) | (data[position] ^ 0xff)
            position += 2
            look_behind = token >> 4
            repetitions = (token & 0xf) + 3
            source = look_behind
            while repetitions and len(out) < output_size:
                value = dictionary[source & 0xfff]
                source += 1
                out.append(value)
                dictionary[dictionary_position] = value
                dictionary_position = (dictionary_position + 1) & 0xfff
                repetitions -= 1
    if len(out) != output_size:
        _fail(f'LF2 LZSS underrun: got {len(out)} of {output_size} bytes')
    if return_consumed:
        return bytes(out), position
    return bytes(out)


def decode_lf2(data: bytes) -> DecodedImage:
    if len(data) < 24 or data[:8] != b'LEAF256\0':
        _fail('not an LF2/LEAF256 image')
    x_offset, y_offset, width, height = struct.unpack_from('<HHHH', data, 8)
    data_offset = _u16(data, 16)
    transparent_raw = data[18]
    flags_raw = _u16(data, 20)
    palette_count = data[22]
    if width == 0 or height == 0:
        _fail(f'unsupported LF2 dimensions {width}x{height}')
    palette_end = 24 + palette_count * 3
    if data_offset < 24 or data_offset > len(data) or palette_end > len(data):
        _fail('truncated LF2 palette/header')
    palette_entries = {}
    for index in range(palette_count):
        pos = 24 + index * 3
        palette_entries[index] = (data[pos + 2], data[pos + 1], data[pos])
    pixel_count = width * height
    payload_offset = palette_end
    indices, consumed = leaf_custom_lzss_decompress(data[payload_offset:], pixel_count, True)
    transparent_index = transparent_raw if transparent_raw != 0xff else None
    rgba = _palette_to_rgba(indices, width, height, palette_entries,
                            transparent_index=transparent_index, bottom_up=True)
    consumed_end = payload_offset + consumed
    warnings = []
    if data_offset != payload_offset:
        warnings.append(f'header payload offset {data_offset} differs from palette-derived offset {payload_offset}')
    if consumed_end != len(data):
        warnings.append(f'compressed payload has {len(data) - consumed_end} trailing byte(s)')
    return DecodedImage(
        image_format='lf2',
        width=width,
        height=height,
        rgba=rgba,
        bits_per_pixel=8,
        channels=1,
        alpha_mode='palette-color-key' if transparent_index is not None else 'none',
        bottom_up=True,
        position=(x_offset, y_offset),
        backing_size=None,
        extra={
            'lf2_data_offset': data_offset,
            'lf2_palette_derived_payload_offset': payload_offset,
            'lf2_transparent_raw': transparent_raw,
            'lf2_header_byte19': data[19],
            'lf2_header_byte23': data[23],
            'lf2_flags_raw': flags_raw,
            'lf2_palette_count': palette_count,
            'lf2_compressed_consumed': consumed,
            'lf2_compressed_trailing': len(data) - consumed_end,
        },
        warnings=warnings,
    )


_LFG_PERMUTATION = bytes((
    0x00, 0x01, 0x10, 0x11, 0x02, 0x03, 0x12, 0x13, 0x20, 0x21, 0x30, 0x31, 0x22, 0x23, 0x32, 0x33,
    0x04, 0x05, 0x14, 0x15, 0x06, 0x07, 0x16, 0x17, 0x24, 0x25, 0x34, 0x35, 0x26, 0x27, 0x36, 0x37,
    0x40, 0x41, 0x50, 0x51, 0x42, 0x43, 0x52, 0x53, 0x60, 0x61, 0x70, 0x71, 0x62, 0x63, 0x72, 0x73,
    0x44, 0x45, 0x54, 0x55, 0x46, 0x47, 0x56, 0x57, 0x64, 0x65, 0x74, 0x75, 0x66, 0x67, 0x76, 0x77,
    0x08, 0x09, 0x18, 0x19, 0x0a, 0x0b, 0x1a, 0x1b, 0x28, 0x29, 0x38, 0x39, 0x2a, 0x2b, 0x3a, 0x3b,
    0x0c, 0x0d, 0x1c, 0x1d, 0x0e, 0x0f, 0x1e, 0x1f, 0x2c, 0x2d, 0x3c, 0x3d, 0x2e, 0x2f, 0x3e, 0x3f,
    0x48, 0x49, 0x58, 0x59, 0x4a, 0x4b, 0x5a, 0x5b, 0x68, 0x69, 0x78, 0x79, 0x6a, 0x6b, 0x7a, 0x7b,
    0x4c, 0x4d, 0x5c, 0x5d, 0x4e, 0x4f, 0x5e, 0x5f, 0x6c, 0x6d, 0x7c, 0x7d, 0x6e, 0x6f, 0x7e, 0x7f,
    0x80, 0x81, 0x90, 0x91, 0x82, 0x83, 0x92, 0x93, 0xa0, 0xa1, 0xb0, 0xb1, 0xa2, 0xa3, 0xb2, 0xb3,
    0x84, 0x85, 0x94, 0x95, 0x86, 0x87, 0x96, 0x97, 0xa4, 0xa5, 0xb4, 0xb5, 0xa6, 0xa7, 0xb6, 0xb7,
    0xc0, 0xc1, 0xd0, 0xd1, 0xc2, 0xc3, 0xd2, 0xd3, 0xe0, 0xe1, 0xf0, 0xf1, 0xe2, 0xe3, 0xf2, 0xf3,
    0xc4, 0xc5, 0xd4, 0xd5, 0xc6, 0xc7, 0xd6, 0xd7, 0xe4, 0xe5, 0xf4, 0xf5, 0xe6, 0xe7, 0xf6, 0xf7,
    0x88, 0x89, 0x98, 0x99, 0x8a, 0x8b, 0x9a, 0x9b, 0xa8, 0xa9, 0xb8, 0xb9, 0xaa, 0xab, 0xba, 0xbb,
    0x8c, 0x8d, 0x9c, 0x9d, 0x8e, 0x8f, 0x9e, 0x9f, 0xac, 0xad, 0xbc, 0xbd, 0xae, 0xaf, 0xbe, 0xbf,
    0xc8, 0xc9, 0xd8, 0xd9, 0xca, 0xcb, 0xda, 0xdb, 0xe8, 0xe9, 0xf8, 0xf9, 0xea, 0xeb, 0xfa, 0xfb,
    0xcc, 0xcd, 0xdc, 0xdd, 0xce, 0xcf, 0xde, 0xdf, 0xec, 0xed, 0xfc, 0xfd, 0xee, 0xef, 0xfe, 0xff,
))


def decode_lfg(data: bytes) -> DecodedImage:
    if len(data) < 48 or data[:8] != b'LEAFCODE':
        _fail('not an LFG/LEAFCODE image')
    x1, y1, x2, y2 = struct.unpack_from('<HHHH', data, 32)
    if x2 < x1 or y2 < y1:
        _fail(f'unsupported LFG tile rectangle {x1},{y1}-{x2},{y2}')
    width = (x2 - x1 + 1) * 8
    height = y2 - y1 + 1
    horizontal = data[40] != 0
    base_color = data[41]
    size_orig = _u32(data, 44)
    pixel_count = width * height
    if size_orig * 2 != pixel_count:
        _fail(f'LFG size mismatch: unpacked nibble count {size_orig * 2}, pixels {pixel_count}')

    palette_data = bytearray()
    for raw in data[8:32]:
        palette_data.append(raw & 0xf0)
        palette_data.append((raw << 4) & 0xff)
    palette_entries = {}
    for index in range(16):
        pos = index * 3
        palette_entries[index] = (palette_data[pos], palette_data[pos + 1], palette_data[pos + 2])

    compressed = data[48:]
    dictionary = bytearray(0x1000)
    dictionary_position = 0xfee
    indices = bytearray([base_color]) * pixel_count
    output_pointer = width * (height - 1)
    input_position = 0
    control = 0
    x = width
    y = height

    def move_pointer(pointer: int, x_value: int, y_value: int) -> tuple[int, int, int]:
        if horizontal:
            pointer += 2
            x_value -= 2
            if x_value <= 0:
                pointer -= width * 2
                y_value -= 1
                x_value = width
        else:
            pointer -= width
            y_value -= 1
            if y_value == 0:
                pointer += width * height + 2
                x_value -= 2
                y_value = height
        return pointer, x_value, y_value

    while 0 <= output_pointer < pixel_count and input_position < len(compressed):
        control = (control << 1) & 0xffff
        if not (control & 0x80):
            if input_position >= len(compressed):
                break
            control = (compressed[input_position] << 8) | 0xff
            input_position += 1
        if (control >> 15) & 1:
            if input_position >= len(compressed):
                break
            packed = _LFG_PERMUTATION[compressed[input_position]]
            input_position += 1
            dictionary[dictionary_position] = packed
            dictionary_position = (dictionary_position + 1) & 0xfff
            if output_pointer + 1 < pixel_count:
                indices[output_pointer] = packed >> 4
                indices[output_pointer + 1] = packed & 0xf
            output_pointer, x, y = move_pointer(output_pointer, x, y)
        else:
            if input_position + 2 > len(compressed):
                break
            token = compressed[input_position] | (compressed[input_position + 1] << 8)
            input_position += 2
            look_behind = token >> 4
            repetitions = (token & 0xf) + 3
            source = look_behind
            while repetitions and 0 <= output_pointer < pixel_count:
                packed = dictionary[source & 0xfff]
                source += 1
                dictionary[dictionary_position] = packed
                dictionary_position = (dictionary_position + 1) & 0xfff
                if output_pointer + 1 < pixel_count:
                    indices[output_pointer] = packed >> 4
                    indices[output_pointer + 1] = packed & 0xf
                output_pointer, x, y = move_pointer(output_pointer, x, y)
                repetitions -= 1

    rows = [indices[row * width:(row + 1) * width] for row in range(height)]
    indices = bytearray().join(reversed(rows))
    rgba = _palette_to_rgba(bytes(indices), width, height, palette_entries)
    return DecodedImage(
        image_format='lfg',
        width=width,
        height=height,
        rgba=rgba,
        bits_per_pixel=4,
        channels=1,
        alpha_mode='unknown',
        position=None,
        backing_size=None,
        extra={
            'lfg_tile_rectangle': [x1, y1, x2, y2],
            'lfg_horizontal_order': horizontal,
            'lfg_base_color': base_color,
            'lfg_compressed_consumed': input_position,
        },
        warnings=['lfg alpha/composition semantics are unresolved'],
    )


# ---------------------------------------------------------------------------
# Comic Party 1999 GRP/C16/MSK triplets


def parse_c16_palette(data: bytes) -> tuple[dict[int, tuple[int, int, int]], dict]:
    if len(data) < 2:
        _fail('truncated C16 palette')
    count = _u16(data, 0)
    entries: dict[int, tuple[int, int, int]] = {}
    position = 2
    for _ in range(count):
        if position + 4 > len(data):
            _fail('truncated C16 palette entries')
        index = data[position]
        blue, green, red = data[position + 1:position + 4]
        entries[index] = (red, green, blue)
        position += 4
    return entries, {
        'c16_count': count,
        'c16_trailing': len(data) - position,
        'c16_lowest_index': min(entries) if entries else None,
        'c16_highest_index': max(entries) if entries else None,
    }


def decode_grp(grp_data: bytes, c16_data: bytes | None = None,
               msk_data: bytes | None = None) -> DecodedImage:
    layout = None
    x_offset = y_offset = 0
    if len(grp_data) >= 8:
        x, y, width, height = struct.unpack_from('<HHHH', grp_data, 0)
        if width and height and len(grp_data) >= 8 + width * height:
            layout = 'positional-v2'
            x_offset, y_offset = x, y
            header_size = 8
    if layout is None and len(grp_data) >= 4:
        width, height = struct.unpack_from('<HH', grp_data, 0)
        if width and height and len(grp_data) >= 4 + width * height:
            layout = 'raw-v1'
            header_size = 4
    if layout is None:
        _fail(f'unrecognized GRP geometry for {len(grp_data)} bytes')

    pixel_count = width * height
    indices = grp_data[header_size:header_size + pixel_count]
    trailing = len(grp_data) - header_size - pixel_count
    warnings = []
    trailing_fixed_capacity = trailing > 0 and len(grp_data) % 1000 == 4
    if trailing > 0 and not trailing_fixed_capacity:
        warnings.append(f'GRP visible rectangle has {trailing} unexplained trailing byte(s)')
    palette_entries: dict[int, tuple[int, int, int]] | None = None
    palette_extra = {}
    if c16_data is not None:
        palette_entries, palette_extra = parse_c16_palette(c16_data)
    else:
        warnings.append('companion C16 palette is missing; grayscale fallback used')

    alpha = None
    mask_extra = {}
    alpha_mode = 'none-or-external-key'
    if msk_data is not None:
        if len(msk_data) < pixel_count:
            warnings.append(f'companion MSK underrun: got {len(msk_data)} of {pixel_count} bytes')
        else:
            if _np is not None:
                alpha = (255 - _np.frombuffer(msk_data[:pixel_count], dtype=_np.uint8)).astype(_np.uint8).tobytes()
            else:  # pragma: no cover
                alpha = bytes(255 - value for value in msk_data[:pixel_count])
            alpha_mode = 'inverted-msk-alpha'
            mask_extra['msk_trailing'] = len(msk_data) - pixel_count
        mask_extra['msk_size'] = len(msk_data)

    rgba = _indices_to_rgba_grayscale(indices, width, height, palette_entries, alpha)
    return DecodedImage(
        image_format='grp-c16-msk',
        width=width,
        height=height,
        rgba=rgba,
        bits_per_pixel=8,
        channels=1,
        alpha_mode=alpha_mode,
        position=(x_offset, y_offset),
        backing_size=None,
        extra={
            'grp_layout': layout,
            'grp_trailing': trailing,
            'grp_trailing_fixed_capacity': trailing_fixed_capacity,
            **palette_extra,
            **mask_extra,
        },
        warnings=warnings,
    )


# ---------------------------------------------------------------------------
# Comic Party DCE CZ10


def decode_cz10_frame(planar_width: int, height: int, channels: int,
                      payload: bytes) -> bytes:
    stride = planar_width * channels
    rows: list[bytes] = []
    position = 0
    last_line = bytearray(stride)
    controls = Counter()
    for y in range(height):
        if position >= len(payload):
            _fail(f'CZ10 row {y} is missing')
        control = payload[position]
        position += 1
        controls[control] += 1
        if control == 0:
            if position + stride > len(payload):
                _fail(f'CZ10 raw row {y} is truncated')
            line = bytearray(payload[position:position + stride])
            position += stride
        elif control in (1, 2, 3):
            if position + 2 > len(payload):
                _fail(f'CZ10 row {y} is missing its zlib size')
            compressed_size = struct.unpack_from('>H', payload, position)[0]
            position += 2
            if position + compressed_size > len(payload):
                _fail(f'CZ10 row {y} zlib chunk is truncated')
            try:
                line = bytearray(zlib.decompress(payload[position:position + compressed_size]))
            except zlib.error as exc:
                raise LeafLegacyImageError(f'CZ10 row {y} zlib decode failed') from exc
            position += compressed_size
        else:
            _fail(f'CZ10 row {y} has unknown control {control}')
        if len(line) != stride:
            _fail(f'CZ10 row {y} decoded to {len(line)} bytes, expected {stride}')
        if control == 2:
            if _np is not None:
                encoded = _np.frombuffer(bytes(line), dtype=_np.uint8).astype(_np.int32)
                reconstructed = _np.empty(stride, dtype=_np.int32)
                reconstructed[0] = encoded[0]
                if stride > 1:
                    reconstructed[1:] = (encoded[0] - _np.cumsum(encoded[1:], dtype=_np.int32)) % 256
                line = bytearray(reconstructed.astype(_np.uint8).tobytes())
            else:  # pragma: no cover
                for index in range(1, stride):
                    line[index] = (line[index - 1] - line[index]) & 0xff
        elif control == 3:
            if _np is not None:
                encoded = _np.frombuffer(bytes(line), dtype=_np.uint8).astype(_np.int32)
                previous = _np.frombuffer(bytes(last_line), dtype=_np.uint8).astype(_np.int32)
                line = bytearray(((previous - encoded) % 256).astype(_np.uint8).tobytes())
            else:  # pragma: no cover
                for index in range(stride):
                    line[index] = (last_line[index] - line[index]) & 0xff
        rows.append(bytes(line))
        last_line = line
    if position != len(payload):
        _fail(f'CZ10 frame has {len(payload) - position} trailing byte(s)')
    return b''.join(rows)


def decode_cz10(data: bytes, frame_index: int | None = None) -> list[DecodedImage]:
    if len(data) < 8 or data[:4] != b'cz10':
        _fail('not a CZ10 image')
    frame_count = _u32(data, 4)
    table_end = 8 + frame_count * 16
    if frame_count == 0 or table_end > len(data):
        _fail('truncated or empty CZ10 frame table')
    entries = []
    table_position = 8
    payload_position = table_end
    for index in range(frame_count):
        width, height, unknown, compressed_size, channels = struct.unpack_from('<HHIII', data, table_position)
        table_position += 16
        if width == 0 or height == 0 or channels == 0:
            _fail(f'unsupported CZ10 frame {index} geometry {width}x{height}x{channels}')
        if payload_position + compressed_size > len(data):
            _fail(f'truncated CZ10 frame {index} payload')
        payload = data[payload_position:payload_position + compressed_size]
        entries.append((index, width, height, unknown, channels, payload))
        payload_position += compressed_size

    wanted = range(frame_count) if frame_index is None else [frame_index]
    decoded = []
    for index, width, height, unknown, channels, payload in entries:
        if index not in wanted:
            continue
        planar = decode_cz10_frame(width, height, channels, payload)
        stride_pixels = width * height
        if channels == 4:
            if _np is not None:
                planes = _np.frombuffer(planar, dtype=_np.uint8).reshape((height, channels, width))
                interleaved = planes.transpose((0, 2, 1))
                rgba = _np.empty((height, width, 4), dtype=_np.uint8)
                rgba[:, :, 0] = interleaved[:, :, 2]
                rgba[:, :, 1] = interleaved[:, :, 1]
                rgba[:, :, 2] = interleaved[:, :, 0]
                rgba[:, :, 3] = interleaved[:, :, 3]
                rgba_bytes = rgba.tobytes()
            else:  # pragma: no cover
                rgba = bytearray(stride_pixels * 4)
                for y in range(height):
                    base = y * channels * width
                    for x in range(width):
                        blue = planar[base + x]
                        green = planar[base + width + x]
                        red = planar[base + width * 2 + x]
                        alpha = planar[base + width * 3 + x]
                        out = (y * width + x) * 4
                        rgba[out:out + 4] = bytes((red, green, blue, alpha))
                rgba_bytes = bytes(rgba)
            alpha_mode = 'alpha-channel'
        elif channels == 3:
            if _np is not None:
                planes = _np.frombuffer(planar, dtype=_np.uint8).reshape((height, channels, width))
                interleaved = planes.transpose((0, 2, 1))
                rgba = _np.empty((height, width, 4), dtype=_np.uint8)
                rgba[:, :, 0] = interleaved[:, :, 2]
                rgba[:, :, 1] = interleaved[:, :, 1]
                rgba[:, :, 2] = interleaved[:, :, 0]
                rgba[:, :, 3] = 255
                rgba_bytes = rgba.tobytes()
            else:  # pragma: no cover
                rgba = bytearray(stride_pixels * 4)
                for y in range(height):
                    base = y * channels * width
                    for x in range(width):
                        out = (y * width + x) * 4
                        rgba[out:out + 4] = bytes((planar[base + width * 2 + x],
                                                   planar[base + width + x],
                                                   planar[base + x], 255))
                rgba_bytes = bytes(rgba)
            alpha_mode = 'none'
        elif channels == 1:
            rgba_bytes = _indices_to_rgba_grayscale(planar, width, height)
            alpha_mode = 'none'
        else:
            _fail(f'unsupported CZ10 channel count {channels}')
        decoded.append(DecodedImage(
            image_format='cz10',
            width=width,
            height=height,
            rgba=rgba_bytes,
            bits_per_pixel=channels * 8,
            channels=channels,
            alpha_mode=alpha_mode,
            frame_count=frame_count,
            position=(unknown & 0xffff, (unknown >> 16) & 0xffff),
            extra={
                'cz10_frame_index': index,
                'cz10_unknown_field': unknown,
                'cz10_compressed_size': len(payload),
                'cz10_payload_sha256': sha256_bytes(payload),
                'cz10_table_trailing': len(data) - payload_position,
            },
        ))
    return decoded


# ---------------------------------------------------------------------------
# Text-likelihood heuristics


def analyze_rgba(rgba: bytes, width: int, height: int) -> dict:
    """Compute deterministic OCR-free texture/color features for review triage."""
    pixel_count = width * height
    if len(rgba) != pixel_count * 4:
        _fail(f'RGBA length mismatch: got {len(rgba)}, expected {pixel_count * 4}')
    if _np is None:  # pragma: no cover
        alpha = rgba[3::4]
        opaque = sum(1 for value in alpha if value) / max(1, pixel_count)
        return {
            'alpha_occupancy': round(opaque, 6),
            'partial_alpha_fraction': 0.0,
            'unique_color_count': 0,
            'unique_color_ratio': 0.0,
            'edge_density': 0.0,
            'horizontal_edge_density': 0.0,
            'vertical_edge_density': 0.0,
            'edge_orientation_balance': 0.0,
            'active_text_row_fraction': 0.0,
            'text_band_max_fraction': 0.0,
            'text_band_max_rows': 0,
            'dark_fraction': 0.0,
            'light_fraction': 0.0,
            'extreme_pair_fraction': 0.0,
            'feature_backend': 'minimal',
        }

    pixels = _np.frombuffer(rgba, dtype=_np.uint8).reshape((height, width, 4))
    alpha = pixels[:, :, 3]
    opaque_or_visible = alpha > 0
    alpha_occupancy = float(_np.mean(opaque_or_visible))
    partial_alpha = float(_np.mean((alpha > 0) & (alpha < 255)))

    rgb = pixels[:, :, :3].astype(_np.uint16)
    luminance = ((77 * rgb[:, :, 0] + 150 * rgb[:, :, 1] + 29 * rgb[:, :, 2]) >> 8).astype(_np.uint8)
    visible_luminance = luminance.astype(_np.int16)

    if width > 1:
        dx = _np.abs(_np.diff(visible_luminance, axis=1))
        horizontal_edge = (dx >= 32) & opaque_or_visible[:, 1:] & opaque_or_visible[:, :-1]
    else:
        horizontal_edge = _np.zeros((height, 0), dtype=bool)
    if height > 1:
        dy = _np.abs(_np.diff(visible_luminance, axis=0))
        vertical_edge = (dy >= 32) & opaque_or_visible[1:, :] & opaque_or_visible[:-1, :]
    else:
        vertical_edge = _np.zeros((0, width), dtype=bool)
    horizontal_density = float(_np.mean(horizontal_edge)) if horizontal_edge.size else 0.0
    vertical_density = float(_np.mean(vertical_edge)) if vertical_edge.size else 0.0
    if horizontal_edge.size and vertical_edge.size:
        edge_density = (horizontal_density + vertical_density) / 2.0
    else:
        edge_density = horizontal_density or vertical_density
    edge_peak = max(horizontal_density, vertical_density)
    edge_orientation_balance = (min(horizontal_density, vertical_density) / edge_peak) if edge_peak else 0.0

    if horizontal_edge.size:
        row_edge_density = _np.mean(horizontal_edge, axis=1)
        active_rows = (row_edge_density >= 0.015) & (row_edge_density <= 0.42)
        active_fraction = float(_np.mean(active_rows))
        longest = 0
        current = 0
        for active in active_rows:
            if active:
                current += 1
                longest = max(longest, current)
            else:
                current = 0
        band_fraction = longest / height
    else:
        active_fraction = 0.0
        band_fraction = 0.0

    dark_fraction = float(_np.mean((luminance < 72) & opaque_or_visible))
    light_fraction = float(_np.mean((luminance > 184) & opaque_or_visible))
    extreme_pair_fraction = min(dark_fraction, light_fraction)

    sample_limit = 65536
    step = max(1, int(math.sqrt(pixel_count / sample_limit)))
    sample = pixels[::step, ::step, :].reshape((-1, 4))
    packed = ((sample[:, 0].astype(_np.uint32) << 24) |
              (sample[:, 1].astype(_np.uint32) << 16) |
              (sample[:, 2].astype(_np.uint32) << 8) |
              sample[:, 3].astype(_np.uint32))
    unique = _np.unique(packed).shape[0]
    sampled_count = sample.shape[0]
    unique_ratio = unique / max(1, sampled_count)

    return {
        'alpha_occupancy': round(alpha_occupancy, 6),
        'partial_alpha_fraction': round(partial_alpha, 6),
        'unique_color_count': int(unique),
        'unique_color_ratio': round(unique_ratio, 6),
        'edge_density': round(edge_density, 6),
        'horizontal_edge_density': round(horizontal_density, 6),
        'vertical_edge_density': round(vertical_density, 6),
        'edge_orientation_balance': round(edge_orientation_balance, 6),
        'active_text_row_fraction': round(active_fraction, 6),
        'text_band_max_fraction': round(band_fraction, 6),
        'text_band_max_rows': int(round(band_fraction * height)),
        'dark_fraction': round(dark_fraction, 6),
        'light_fraction': round(light_fraction, 6),
        'extreme_pair_fraction': round(extreme_pair_fraction, 6),
        'feature_backend': 'numpy',
    }


def classify_name(game: str, archive_name: str, member_name: str) -> tuple[str, int, list[str]]:
    archive = archive_name.lower()
    member = member_name.lower()
    stem = member.rsplit('.', 1)[0]
    reasons: list[str] = []

    if game == 'routes':
        if stem.startswith('sys'):
            return 'system-ui', 82, ['routes sys* system chrome']
        if stem.startswith('bak'):
            return 'event-or-background', 6, ['routes bak* foreground/background overlay']
        if re.fullmatch(r't\d+', stem):
            return 'non-candidate-art', 5, ['routes t* animation strip pattern']
        if stem.startswith('op'):
            return 'title-menu', 56, ['routes op* opening/title art']
        if stem.startswith('jg'):
            return 'event-or-background', 6, ['routes jg* opening/effect art']
        if stem.startswith(('th', 'f')):
            return 'non-candidate-art', 5, ['routes thumbnail/bustup pattern']
        if stem.startswith(('tv', 'v', 'h', 's', 'c', 'end', 'karasu', 'sakura', 'e')):
            return 'event-or-background', 8, ['routes event/background naming pattern']
        return 'unknown', 12, ['unclassified routes image']

    if game == 'toheart-renewal':
        if member.endswith('.lfg'):
            if stem in ('leaf', 'light'):
                return 'title-menu', 55, ['LFG logo/effect resource']
            return 'unknown', 15, ['LFG image']
        if stem.startswith('title') or stem == 'op_name' or stem == 'leaf':
            return 'title-menu', 84, ['To Heart title/name art']
        if stem.startswith(('cmon', 'cweek', 'cbak')):
            return 'system-ui', 84, ['To Heart calendar/system art']
        if stem.startswith(('clno', 'csno')):
            return 'bitmap-font', 28, ['calendar digit glyph strip']
        if stem.startswith('oc_'):
            return 'system-ui', 70, ['To Heart option/system art']
        if stem.startswith(('h', 's', 'v')):
            return 'event-or-background', 8, ['To Heart event/background naming pattern']
        if stem.startswith('c'):
            return 'character-or-sprite', 5, ['To Heart character/sprite naming pattern']
        return 'unknown', 12, ['unclassified To Heart image']

    if game == 'comic-party-1999':
        if archive == 'font.pak':
            return 'bitmap-font', 18, ['Comic Party font archive']
        if archive == 'frame.pak':
            if stem.startswith('message'):
                return 'message-window', 86, ['Comic Party message window frame']
            if stem.startswith('name'):
                return 'name-plate', 86, ['Comic Party name plate']
            if re.fullmatch(r'(btn|gselbtn|inpkind)\d*', stem) or stem in ('genbtn', 'genup', 'gendown', 'genkoh'):
                return 'choice-button', 84, ['Comic Party button/choice art']
            return 'system-ui', 58, ['Comic Party frame/system archive']
        if stem == 'leaf' or archive == 'leaflogo.pak':
            return 'title-menu', 76, ['Leaf/title logo art']
        if archive == 'schedule.pak':
            return 'system-ui', 58, ['Comic Party schedule UI']
        if archive == 'param.pak':
            if stem.startswith(('bnum', 'number')):
                return 'bitmap-font', 30, ['numeric glyph strip']
            return 'system-ui', 52, ['Comic Party status/parameter UI']
        if archive in ('present.pak', 'price.pak', 'settle.pak'):
            if stem.startswith('number'):
                return 'bitmap-font', 30, ['numeric glyph strip']
            return 'system-ui', 52, ['Comic Party transaction/status UI']
        if archive in ('item.pak', 'movie.pak'):
            return 'system-ui', 50, ['Comic Party item/movie label art']
        if archive == 'ending.pak' and stem.startswith('list'):
            return 'system-ui', 52, ['ending list label art']
        if archive in ('eventcg.pak', 'back.pak', 'guest.pak', 'opening.pak'):
            return 'event-or-background', 8, ['Comic Party event/background archive']
        if archive in ('bustup.pak', 'cmkdate.pak', 'setting.pak'):
            return 'character-or-sprite', 5, ['Comic Party character/sprite archive']
        if archive in ('cmkmap.pak', 'comike.pak', 'festival.pak', 'newyear.pak', 'univfest.pak'):
            return 'simulation-or-event', 15, ['Comic Party simulation/event archive']
        return 'unknown', 12, ['unclassified Comic Party image']

    if game == 'comic-party-dce':
        if archive == 'frame.ar1':
            if stem == 'title' or stem.startswith('ti_'):
                return 'title-menu', 84, ['DCE title art']
            if stem == 'typemoji':
                return 'system-ui', 90, ['DCE typing/text-entry art']
            if stem == 'bg':
                return 'message-window', 64, ['DCE shared backing plate']
            if stem.startswith(('common', 'action', 'appli', 'binding', 'book', 'comipa', 'draw', 'guest', 'map', 'param')):
                return 'system-ui', 78, ['DCE frame/system archive']
            return 'system-ui', 62, ['DCE frame archive']
        if archive == 'event.ar1':
            return 'event-or-background', 8, ['DCE event archive']
        if archive == 'bg.ar1':
            return 'event-or-background', 6, ['DCE background archive']
        if archive == 'chip.ar1':
            return 'non-candidate-art', 4, ['DCE simulation chip character animation']
        if archive == 'bustup.ar1':
            return 'character-or-sprite', 5, ['DCE bustup archive']
        return 'unknown', 12, ['unclassified DCE image']

    return 'unknown', 10, ['unknown game']


def assess_text_likelihood(game: str, archive_name: str, member_name: str,
                           image: DecodedImage, features: dict) -> dict:
    category, base_score, reasons = classify_name(game, archive_name, member_name)
    width, height = image.width, image.height
    score = base_score
    pixel_reasons: list[str] = []

    edge = features.get('edge_density', 0.0)
    active_rows = features.get('active_text_row_fraction', 0.0)
    band = features.get('text_band_max_fraction', 0.0)
    unique_count = features.get('unique_color_count', 0)
    unique_ratio = features.get('unique_color_ratio', 0.0)
    occupancy = features.get('alpha_occupancy', 1.0)
    extreme_pair = features.get('extreme_pair_fraction', 0.0)

    label_geometry = width >= 32 and height <= 96 and width / max(1, height) >= 1.7
    if label_geometry:
        score += 9
        pixel_reasons.append('small wide label/button geometry')
    elif height <= 160 and width / max(1, height) >= 2.5:
        score += 4
        pixel_reasons.append('horizontal strip geometry')

    if unique_count and unique_count <= 96:
        score += 8
        pixel_reasons.append('limited palette/flat-color composition')
    elif unique_ratio < 0.025 and unique_count:
        score += 5
        pixel_reasons.append('low sampled unique-color ratio')
    elif unique_count > 12000 or unique_ratio > 0.28:
        score -= 10
        pixel_reasons.append('photographic/high-unique-color composition')

    orientation_balance = features.get('edge_orientation_balance', 1.0)
    oriented_edges = not (edge >= 0.025 and orientation_balance < 0.15)
    if 0.025 <= edge <= 0.24:
        if oriented_edges or edge < 0.04:
            score += 10
            pixel_reasons.append('moderate fine-edge density')
        else:
            score += 2
            pixel_reasons.append('anisotropic straight-line edge texture')
    elif edge > 0.24:
        if not oriented_edges:
            score -= 6
            pixel_reasons.append('dominant straight-line edge orientation')
        elif base_score >= 20:
            score += 3
            pixel_reasons.append('very dense edge texture')
        else:
            score -= 5
            pixel_reasons.append('dense non-label artwork texture')

    band_rows = features.get('text_band_max_rows', int(round(band * height)))
    if 0.03 <= active_rows <= 0.55 and oriented_edges:
        score += 8
        pixel_reasons.append('edge activity organized in horizontal rows')
    elif active_rows > 0.65 and base_score < 20 and width / max(1, height) < 1.7:
        score -= 8
        pixel_reasons.append('continuous full-height edge texture')
    if 6 <= band_rows <= 48 and height >= 12 and oriented_edges:
        score += 8
        pixel_reasons.append('glyph-height horizontal edge band')
    elif 48 < band_rows <= 96:
        score += 2
        pixel_reasons.append('broad horizontal edge band')
    elif band_rows > 120 and base_score < 20:
        score -= 6
        pixel_reasons.append('continuous tall artwork/texture band')
    if extreme_pair >= 0.015 and oriented_edges:
        score += 5
        pixel_reasons.append('strong light/dark stroke contrast')
    if occupancy < 0.82 and image.alpha_mode not in ('none', 'unknown'):
        score += 3
        pixel_reasons.append('sparse transparent overlay shape')
    light_fraction = features.get('light_fraction', 0.0)
    dark_fraction = features.get('dark_fraction', 0.0)
    if (light_fraction > 0.75 and 0.002 <= dark_fraction <= 0.08 and
            unique_ratio < 0.03 and 6 <= band_rows <= 48 and active_rows >= 0.02):
        score += 25
        pixel_reasons.append('sparse dark strokes on a dominant light field')
    aspect_ratio = width / max(1, height)
    if height <= 10 and aspect_ratio >= 20 and band_rows < 6:
        score -= 35
        pixel_reasons.append('hairline ornament/strip geometry')
    if (base_score < 20 and width <= 192 and height <= 160 and
            occupancy < 0.78 and aspect_ratio < 1.7):
        score -= 12
        pixel_reasons.append('sparse sprite-like geometry')
    if base_score < 20 and width <= 32 and height <= 32 and occupancy < 0.3:
        score -= 18
        pixel_reasons.append('tiny sparse icon/effect geometry')
    if aspect_ratio >= 8 and occupancy < 0.2 and base_score < 20:
        score -= 10
        pixel_reasons.append('sparse animation-strip geometry')
    if width >= 600 and height >= 400 and base_score < 20:
        score -= 8
        pixel_reasons.append('full-screen event/background geometry')
    if edge < 0.003 and unique_count <= 12:
        score -= 28
        pixel_reasons.append('nearly flat/uniform pixels')

    score = max(0, min(100, int(round(score))))
    if score >= 70:
        likelihood = 'high'
    elif score >= 40:
        likelihood = 'medium'
    else:
        likelihood = 'low'

    if category in ('event-or-background', 'simulation-or-event', 'unknown') and likelihood in ('medium', 'high'):
        review_category = 'embedded-event-text-review'
    else:
        review_category = category

    candidate = (likelihood in ('medium', 'high') and
                   category not in ('bitmap-font', 'character-or-sprite', 'non-candidate-art'))
    return {
        'score': score,
        'likelihood': likelihood,
        'candidate': candidate,
        'category': category,
        'review_category': review_category,
        'reasons': reasons + pixel_reasons,
    }


# ---------------------------------------------------------------------------
# Archive scanning/inventory rows


def _stored_member_bytes(data: bytes, archive, entry, kind: str) -> memoryview:
    if kind == 'leafpack':
        return memoryview(data)[entry.offset:entry.offset + entry.size]
    if kind == 'pak1v2':
        return memoryview(data)[entry.offset:entry.offset + entry.stored_size]
    if kind == 'ar10':
        size = ll._u32(data, entry.absolute_offset)
        key_length = data[entry.absolute_offset + 4] ^ archive.archive_key
        end = entry.absolute_offset + 5 + key_length + size
        return memoryview(data)[entry.absolute_offset:end]
    if kind == 'kcapv2':
        return memoryview(data)[entry.offset:entry.offset + entry.size]
    raise ValueError(f'unknown archive kind {kind!r}')


def _extract_member(data: bytes, archive, entry, kind: str) -> bytes:
    if kind == 'leafpack':
        return ll.extract_leafpack_member(data, entry)
    if kind == 'pak1v2':
        return ll.extract_pak1v2_member(data, entry)
    if kind == 'ar10':
        return ll.extract_ar10_member(data, archive.archive_key, entry)
    if kind == 'kcapv2':
        return ll.extract_kcapv2_member(data, entry)
    raise ValueError(f'unknown archive kind {kind!r}')


def _parse_archive(data: bytes, kind: str):
    if kind == 'leafpack':
        return ll.parse_leafpack(data)
    if kind == 'pak1v2':
        return ll.parse_pak1v2(data)
    if kind == 'ar10':
        return ll.parse_ar10(data)
    if kind == 'kcapv2':
        return ll.parse_kcapv2(data)
    raise ValueError(f'unknown archive kind {kind!r}')


def _compression_description(entry, kind: str) -> str:
    if kind == 'leafpack':
        return 'leafpack-xor'
    if kind == 'pak1v2':
        return 'stored' if entry.compression == 0 else f'pak1v2-lzss-type{entry.compression}'
    if kind == 'ar10':
        return 'ar10-member-xor'
    if kind == 'kcapv2':
        return 'stored' if entry.entry_type == 0 else f'kcap-lzss-type{entry.entry_type}'
    return 'unknown'


def _decode_image_payload(member_name: str, plaintext: bytes,
                          companions: dict[str, bytes] | None = None) -> list[DecodedImage]:
    lower = member_name.lower()
    if lower.endswith('.bmp'):
        return [decode_leaf_bmp(plaintext)]
    if lower.endswith('.bjr'):
        return [decode_leaf_bjr(plaintext, member_name)]
    if lower.endswith('.lf2'):
        return [decode_lf2(plaintext)]
    if lower.endswith('.lfg'):
        return [decode_lfg(plaintext)]
    if lower.endswith('.grp'):
        companions = companions or {}
        return [decode_grp(plaintext, companions.get('c16'), companions.get('msk'))]
    if lower.endswith('.cz1'):
        return decode_cz10(plaintext)
    return []


def _image_metadata(image: DecodedImage) -> dict:
    metadata = {
        'format': image.image_format,
        'width': image.width,
        'height': image.height,
        'bpp': image.bits_per_pixel,
        'channels': image.channels,
        'alpha': image.alpha_mode,
        'bottom_up': image.bottom_up,
        'frame_count': image.frame_count,
        'position': None if image.position is None else {'x': image.position[0], 'y': image.position[1]},
        'backing_size': None if image.backing_size is None else {
            'width': image.backing_size[0], 'height': image.backing_size[1]},
        'decoded_sha256': sha256_bytes(image.rgba) if image.rgba is not None else None,
        'pixel_format': 'rgba8-topdown' if image.rgba is not None else 'unavailable',
    }
    metadata.update(image.extra)
    if image.warnings:
        metadata['warnings'] = list(image.warnings)
    return metadata


def scan_archive(path: Path, logical_path: str, kind: str, game: str) -> tuple[list[dict], dict]:
    data = path.read_bytes()
    archive_sha256 = sha256_bytes(data)
    archive = _parse_archive(data, kind)
    entries = list(archive.entries)
    rows: list[dict] = []
    image_members = 0
    duplicate_names = {name for name, count in Counter(entry.name for entry in entries).items() if count > 1}

    companions: dict[str, dict[str, object]] = defaultdict(dict)
    if kind == 'pak1v2':
        for entry in entries:
            lower = entry.name.lower()
            stem, dot, ext = lower.rpartition('.')
            if dot and ext in ('grp', 'c16', 'msk'):
                companions[stem][ext] = entry

    for entry in entries:
        lower = entry.name.lower()
        ext = Path(lower).suffix
        if ext not in IMAGE_EXTENSIONS or ext in ('.c16', '.msk'):
            continue
        if ext in ('.c16', '.msk'):
            continue
        image_members += 1
        stored = _stored_member_bytes(data, archive, entry, kind)
        source_info = {
            'archive_path': logical_path,
            'archive_sha256': archive_sha256,
            'archive_member_index': entry.index,
            'archive_member_count': len(entries),
            'member_stored_size': len(stored),
            'member_stored_sha256': sha256_bytes(stored),
            'compression': _compression_description(entry, kind),
            'duplicate_member_name': entry.name in duplicate_names,
        }
        key = {
            'archive': path.name,
            'member': entry.name,
            'frame': 0,
            'layer': '',
        }
        base_row = {
            'format': IMAGE_INVENTORY_FORMAT,
            'game': game,
            'profile': GAME_CONFIGS[game]['profile'],
            'pack_game': GAME_CONFIGS[game]['pack_game'],
            'key': key,
            'source': source_info,
        }
        try:
            plaintext = _extract_member(data, archive, entry, kind)
            companion_payloads: dict[str, bytes] = {}
            stem = lower.rsplit('.', 1)[0]
            if ext == '.grp':
                for companion_ext in ('c16', 'msk'):
                    companion_entry = companions.get(stem, {}).get(companion_ext)
                    if companion_entry is not None:
                        companion_payloads[companion_ext] = _extract_member(data, archive, companion_entry, kind)
                        source_info[f'companion_{companion_ext}_member'] = companion_entry.name
                        source_info[f'companion_{companion_ext}_sha256'] = sha256_bytes(companion_payloads[companion_ext])
            source_info['member_plaintext_size'] = len(plaintext)
            source_info['member_plaintext_sha256'] = sha256_bytes(plaintext)
            decoded_frames = _decode_image_payload(entry.name, plaintext, companion_payloads)
            if not decoded_frames:
                continue
            for frame_number, image in enumerate(decoded_frames):
                if ext == '.cz1':
                    frame_number = image.extra['cz10_frame_index']
                row_key = dict(key)
                row_key['frame'] = frame_number
                row = dict(base_row)
                row['key'] = row_key
                row['source'] = dict(source_info)
                row['image'] = _image_metadata(image)
                if image.rgba is not None:
                    features = analyze_rgba(image.rgba, image.width, image.height)
                else:
                    features = {'feature_backend': 'unavailable'}
                row['assessment'] = assess_text_likelihood(game, path.name, entry.name, image, features)
                row['assessment']['features'] = features
                row['decode_status'] = 'ok'
                rows.append(row)
        except Exception as exc:
            row = dict(base_row)
            row['decode_status'] = 'error'
            row['error'] = f'{type(exc).__name__}: {exc}'
            row['image'] = {'format': ext.lstrip('.')}
            row['assessment'] = {
                'score': 0,
                'likelihood': 'low',
                'candidate': False,
                'category': 'decode-error',
                'review_category': 'decode-error',
                'reasons': ['decode failed before assessment'],
                'features': {},
            }
            rows.append(row)

    archive_report = {
        'path': logical_path,
        'name': path.name,
        'kind': kind,
        'size': len(data),
        'sha256': archive_sha256,
        'entry_count': len(entries),
        'image_member_count': image_members,
        'inventory_row_count': len(rows),
    }
    return rows, archive_report


def archive_specs_for_game(game: str, source_root: Path) -> list[tuple[Path, str, str]]:
    config = GAME_CONFIGS[game]
    if 'archives' in config:
        return [(source_root / item['path'], item['path'], item['kind']) for item in config['archives']]
    glob_pattern = config['archive_glob']
    kind = config['archive_kind']
    skipped = config.get('skip_archives', set())
    root_pattern, pattern = glob_pattern.split('/', 1)
    base = source_root / root_pattern
    paths = sorted((path for path in base.glob(pattern) if path.name.lower() not in skipped),
                   key=lambda item: item.name.lower())
    return [(path, path.relative_to(source_root).as_posix(), kind) for path in paths]


def _scan_archive_worker(arguments) -> tuple[list[dict], dict]:
    path_text, logical_path, kind, game = arguments
    return scan_archive(Path(path_text), logical_path, kind, game)


def scan_game(game: str, source_root: Path, jobs: int = 1) -> tuple[list[dict], dict]:
    if game not in GAME_CONFIGS:
        raise ValueError(f'unknown Leaf legacy game {game!r}')
    specs = archive_specs_for_game(game, source_root)
    for path, _, _ in specs:
        if not path.exists():
            raise FileNotFoundError(f'required owner-local archive missing: {path}')
    rows: list[dict] = []
    archive_reports = []
    if jobs > 1 and len(specs) > 1:
        arguments = [(str(path), logical_path, kind, game) for path, logical_path, kind in specs]
        with ProcessPoolExecutor(max_workers=jobs) as executor:
            results = list(executor.map(_scan_archive_worker, arguments))
    else:
        results = [scan_archive(path, logical_path, kind, game) for path, logical_path, kind in specs]
    for archive_rows, archive_report in results:
        rows.extend(archive_rows)
        archive_reports.append(archive_report)
    report = {
        'game': game,
        'profile': GAME_CONFIGS[game]['profile'],
        'pack_game': GAME_CONFIGS[game]['pack_game'],
        'archives': archive_reports,
    }
    return rows, report


def scan_games(games: Sequence[str], source_root: Path, jobs: int = 1) -> tuple[list[dict], list[dict]]:
    all_rows: list[dict] = []
    reports = []
    for game in games:
        rows, report = scan_game(game, source_root, jobs)
        all_rows.extend(rows)
        reports.append(report)
    return all_rows, reports


def _rows_digest(rows: Sequence[dict]) -> str:
    digest = hashlib.sha256()
    for row in rows:
        digest.update(canonical_json_bytes(row))
        digest.update(b'\n')
    return digest.hexdigest()


def summarize_inventory(rows: Sequence[dict], reports: Sequence[dict], generated_utc: str | None = None) -> dict:
    games = {}
    totals = Counter()
    for report in reports:
        game = report['game']
        game_rows = [row for row in rows if row['game'] == game]
        ok_rows = [row for row in game_rows if row.get('decode_status') == 'ok']
        candidate_rows = [row for row in ok_rows if row['assessment']['candidate']]
        categories = Counter(row['assessment']['review_category'] for row in ok_rows)
        likelihoods = Counter(row['assessment']['likelihood'] for row in ok_rows)
        formats = Counter(row['image'].get('format', 'unknown') for row in game_rows)
        alpha_modes = Counter(row['image'].get('alpha', 'unknown') for row in ok_rows)
        warning_counts = Counter()
        for row in ok_rows:
            warning_counts.update(row['image'].get('warnings', ()))
        multi_frame_keys = {
            (row['key']['archive'], row['key']['member'])
            for row in ok_rows if row['image'].get('frame_count', 1) > 1
        }
        structural_counts = Counter({
            'positioned_images': sum(1 for row in ok_rows if row['image'].get('position') is not None),
            'backing_size_images': sum(1 for row in ok_rows if row['image'].get('backing_size') is not None),
            'grp_trailing_positive': sum(1 for row in ok_rows if row['image'].get('grp_trailing', 0) > 0),
            'grp_trailing_fixed_capacity': sum(1 for row in ok_rows if row['image'].get('grp_trailing_fixed_capacity')),
            'msk_trailing_positive': sum(1 for row in ok_rows if row['image'].get('msk_trailing', 0) > 0),
            'c16_trailing_positive': sum(1 for row in ok_rows if row['image'].get('c16_trailing', 0) > 0),
            'lf2_compressed_trailing_positive': sum(1 for row in ok_rows if row['image'].get('lf2_compressed_trailing', 0) > 0),
            'multi_frame_members': len(multi_frame_keys),
            'rows_from_multi_frame_members': sum(1 for row in ok_rows if row['image'].get('frame_count', 1) > 1),
        })
        duplicate_rows = [row for row in ok_rows if row['source'].get('duplicate_member_name')]
        top_review = []
        for row in sorted(candidate_rows,
                          key=lambda item: (-item['assessment']['score'],
                                            item['key']['archive'], item['key']['member'], item['key']['frame']))[:40]:
            top_review.append({
                'key': row['key'],
                'sha256': row['source']['member_plaintext_sha256'],
                'decoded_sha256': row['image'].get('decoded_sha256'),
                'width': row['image'].get('width'),
                'height': row['image'].get('height'),
                'category': row['assessment']['review_category'],
                'score': row['assessment']['score'],
                'likelihood': row['assessment']['likelihood'],
            })
        games[game] = {
            'profile': report['profile'],
            'pack_game': report['pack_game'],
            'archives': report['archives'],
            'archive_count': len(report['archives']),
            'image_members_scanned': sum(item['image_member_count'] for item in report['archives']),
            'inventory_rows': len(game_rows),
            'decoded_frames': len(ok_rows),
            'candidate_frames': len(candidate_rows),
            'decode_errors': sum(1 for row in game_rows if row.get('decode_status') == 'error'),
            'duplicate_key_rows': len(duplicate_rows),
            'category_counts': dict(sorted(categories.items())),
            'likelihood_counts': dict(sorted(likelihoods.items())),
            'format_counts': dict(sorted(formats.items())),
            'alpha_mode_counts': dict(sorted(alpha_modes.items())),
            'warning_counts': dict(sorted(warning_counts.items())),
            'structural_counts': dict(sorted(structural_counts.items())),
            'inventory_rows_sha256': _rows_digest(game_rows),
            'top_review_keys': top_review,
        }
        totals.update({
            'archives': len(report['archives']),
            'image_members': games[game]['image_members_scanned'],
            'rows': len(game_rows),
            'decoded_frames': len(ok_rows),
            'candidate_frames': len(candidate_rows),
            'decode_errors': games[game]['decode_errors'],
        })
    return {
        'format': IMAGE_INVENTORY_SUMMARY_FORMAT,
        'generated_utc': generated_utc or utc_now(),
        'path_policy': 'owner-local absolute paths and image pixels are intentionally omitted',
        'games': games,
        'totals': dict(totals),
    }


def repo_root_from_tools() -> Path:
    return Path(__file__).resolve().parents[1]


def default_source_root() -> Path:
    return repo_root_from_tools().parent / 'game-sources'


def write_json(path: Path, value) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + '\n', encoding='utf-8')


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description='inventory candidate text-bearing images in owner-local legacy Leaf archives')
    parser.add_argument('--source-root', type=Path, default=default_source_root())
    sub = parser.add_subparsers(dest='command', required=True)

    inventory = sub.add_parser('inventory', help='scan configured games and emit metadata/hash inventory rows')
    inventory.add_argument('games', nargs='*', choices=sorted(GAME_CONFIGS),
                           help='games to scan; default is all configured games')
    inventory.add_argument('--rows-out', type=Path,
                           help='write detailed deterministic JSONL rows (local-only; do not commit)')
    inventory.add_argument('--summary-out', type=Path,
                           help='write hash-only summary JSON')
    inventory.add_argument('--candidates-only', action='store_true',
                           help='write only medium/high candidate rows to --rows-out')
    inventory.add_argument('--jobs', type=int, default=1,
                           help='parallel archive workers within each game (default 1)')

    args = parser.parse_args(argv)
    games = args.games or sorted(GAME_CONFIGS)
    rows, reports = scan_games(games, args.source_root, max(1, args.jobs))
    summary = summarize_inventory(rows, reports)

    if args.rows_out:
        args.rows_out.parent.mkdir(parents=True, exist_ok=True)
        with args.rows_out.open('w', encoding='utf-8', newline='\n') as output:
            for row in rows:
                if args.candidates_only and not row['assessment']['candidate']:
                    continue
                output.write(json.dumps(row, ensure_ascii=False, sort_keys=True, separators=(',', ':')))
                output.write('\n')
    if args.summary_out:
        write_json(args.summary_out, summary)

    for game in games:
        game_summary = summary['games'][game]
        print(f'{game}: members={game_summary["image_members_scanned"]} '
              f'frames={game_summary["decoded_frames"]} candidates={game_summary["candidate_frames"]} '
              f'errors={game_summary["decode_errors"]}')
    print('totals: ' + json.dumps(summary['totals'], sort_keys=True))
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
