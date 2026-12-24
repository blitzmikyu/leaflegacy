import json
import struct
import sys
import tempfile
import unittest
import zlib
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))

import leaflegacy as ll
import leaflegacy_pack as pack
from leaflegacy_images import (
    IMAGE_INVENTORY_FORMAT,
    IMAGE_INVENTORY_SUMMARY_FORMAT,
    analyze_rgba,
    archive_specs_for_game,
    assess_text_likelihood,
    decode_cz10,
    decode_cz10_frame,
    decode_grp,
    decode_leaf_bmp,
    decode_leaf_bjr,
    decode_lf2,
    decode_lfg,
    decrypt_leaf_bjr,
    leaf_custom_lzss_decompress,
    scan_archive,
    summarize_inventory,
)


def lf2_literal_stream(payload):
    out = bytearray()
    for base in range(0, len(payload), 8):
        group = payload[base:base + 8]
        control = ((1 << len(group)) - 1) << (8 - len(group))
        out.append(control ^ 0xff)
        out.extend(value ^ 0xff for value in group)
    return bytes(out)


def bmp_header(width, height, bpp, pixel_offset, file_size):
    data = bytearray(54)
    data[:2] = b'BM'
    struct.pack_into('<I', data, 2, file_size)
    struct.pack_into('<I', data, 10, pixel_offset)
    struct.pack_into('<I', data, 14, 40)
    struct.pack_into('<i', data, 18, width)
    struct.pack_into('<i', data, 22, height)
    struct.pack_into('<H', data, 26, 1)
    struct.pack_into('<H', data, 28, bpp)
    return data


class Lf2Tests(unittest.TestCase):
    def test_custom_lzss_decodes_inverted_literal_stream(self):
        self.assertEqual(leaf_custom_lzss_decompress(lf2_literal_stream(b'abc'), 3), b'abc')

    def test_lf2_decodes_palette_position_transparency_and_bottom_up_rows(self):
        width, height = 2, 2
        palette_count = 2
        data_offset = 24 + palette_count * 3
        header = bytearray(b'LEAF256\0')
        header += struct.pack('<HHHH', 3, 4, width, height)
        header += struct.pack('<HHHH', data_offset, 2, 0, palette_count)
        header += bytes((0, 0, 10, 0, 0, 20))
        indices = bytes((0, 1, 2, 1))
        payload = bytes(header) + lf2_literal_stream(indices) + b'X'
        image = decode_lf2(payload)
        self.assertEqual((image.width, image.height), (width, height))
        self.assertEqual(image.position, (3, 4))
        self.assertIsNone(image.backing_size)
        self.assertEqual(image.alpha_mode, 'palette-color-key')
        self.assertEqual(image.extra['lf2_compressed_trailing'], 1)
        pixels = [tuple(image.rgba[index:index + 4]) for index in range(0, len(image.rgba), 4)]
        self.assertEqual(pixels, [
            (0, 0, 0, 0),
            (20, 0, 0, 255),
            (10, 0, 0, 255),
            (20, 0, 0, 255),
        ])

    def test_lf2_ff_transparent_byte_means_no_color_key(self):
        width, height = 1, 1
        palette_count = 255
        data_offset = 24 + palette_count * 3
        header = bytearray(b'LEAF256\0')
        header += struct.pack('<HHHH', 0, 0, width, height)
        header += struct.pack('<HHHH', data_offset, 0xff, 0, palette_count)
        for index in range(palette_count):
            header += bytes((index, index, index))
        payload = bytes(header) + lf2_literal_stream(bytes((254,)))
        image = decode_lf2(payload)
        self.assertIsNone(image.backing_size)
        self.assertEqual(image.alpha_mode, 'none')
        self.assertEqual(tuple(image.rgba), (254, 254, 254, 255))


class LfgTests(unittest.TestCase):
    def test_lfg_literal_only_image_decodes_dimensions_and_palette_indices(self):
        width, height = 8, 2
        data = bytearray(b'LEAFCODE')
        data += bytes(24)
        data += struct.pack('<HHHH', 0, 0, 0, 1)
        data += bytes((0, 0, 0, 0))
        data += struct.pack('<I', width * height // 2)
        data += b'\xff' + bytes(8)
        image = decode_lfg(bytes(data))
        self.assertEqual((image.width, image.height), (width, height))
        self.assertEqual(image.bits_per_pixel, 4)
        self.assertEqual(len(image.rgba), width * height * 4)
        self.assertIn('unresolved', image.warnings[0])


class LeafBmpTests(unittest.TestCase):
    def test_bmp_8bit_metadata_alpha_plane_and_zero_transparency(self):
        pixel_offset = 54 + 3 * 4
        file_size = pixel_offset + 16
        data = bmp_header(2, 2, 8, pixel_offset, file_size)
        struct.pack_into('<H', data, 6, 1)
        struct.pack_into('<I', data, 38, (32 << 16) | 3)
        struct.pack_into('<I', data, 42, (600 << 16) | 40)
        struct.pack_into('<I', data, 46, 3)
        data.extend(bytes((0, 0, 0, 0)))
        data.extend(bytes((20, 10, 5, 0)))
        data.extend(bytes((200, 100, 50, 0)))
        data.extend(bytes((0, 1, 0, 0)))
        data.extend(bytes((1, 2, 0, 0)))
        data.extend(bytes((77, 64, 0, 0)))
        data.extend(bytes((128, 255, 0, 0)))
        image = decode_leaf_bmp(bytes(data))
        self.assertEqual(image.position, (3, 40))
        self.assertEqual(image.backing_size, (32, 600))
        self.assertEqual(image.alpha_mode, 'alpha-plane+color-key0')
        pixels = [tuple(image.rgba[index:index + 4]) for index in range(0, len(image.rgba), 4)]
        self.assertEqual(pixels, [
            (5, 10, 20, 77),
            (50, 100, 200, 64),
            (0, 0, 0, 0),
            (5, 10, 20, 255),
        ])

    def test_bmp_32bit_alpha(self):
        data = bmp_header(1, 1, 32, 54, 58)
        data.extend(bytes((4, 3, 2, 77)))
        image = decode_leaf_bmp(bytes(data))
        self.assertEqual(tuple(image.rgba), (2, 3, 4, 77))
        self.assertEqual(image.alpha_mode, 'alpha-channel')


class BjrTests(unittest.TestCase):
    def test_bjr_retail_xor_roundtrip_uses_exact_member_name(self):
        name = 'h00001.BJR'
        width, height = 2, 2
        stride = width * 3 + width % 4
        pixel_offset = 54
        file_size = pixel_offset + stride * height
        plain = bmp_header(2, -2, 24, pixel_offset, file_size)
        plain.extend(bytes((1, 2, 3, 4, 5, 6, 0, 0)))
        plain.extend(bytes((7, 8, 9, 10, 11, 12, 0, 0)))

        encoded = name.encode('cp932')
        key1 = 0x10000 - sum(encoded)
        key2 = sum(encoded)
        key3 = 0
        for value in encoded:
            key3 ^= value
        self.assertEqual((key1, key2, key3), (64923, 613, 45))

        encrypted = bytearray(plain)
        y = key3 % height
        for output_row in range(height):
            y = (y + 7) % height
            source_start = pixel_offset + y * stride
            output_start = pixel_offset + output_row * stride
            for x in range(width * 3):
                value = plain[output_start + x]
                if x % 2 == 0:
                    encrypted[source_start + x] = (0xff - value - key1) % 256
                else:
                    encrypted[source_start + x] = (value + key2) % 256

        self.assertEqual(decrypt_leaf_bjr(bytes(encrypted), name), bytes(plain))
        image = decode_leaf_bjr(bytes(encrypted), name)
        pixels = [tuple(image.rgba[index:index + 4]) for index in range(0, len(image.rgba), 4)]
        self.assertEqual(pixels[0], (3, 2, 1, 255))
        self.assertEqual(pixels[-1], (12, 11, 10, 255))
        self.assertNotEqual(decrypt_leaf_bjr(bytes(encrypted), 'H00001.BJR'), bytes(plain))


class GrpTests(unittest.TestCase):
    def test_grp_triplet_decodes_position_palette_inverted_mask_and_trailing(self):
        width, height = 3, 2
        indices = bytes((1, 2, 0, 2, 1, 0))
        grp = struct.pack('<HHHH', 5, 7, width, height) + indices + b'trail'
        c16 = struct.pack('<H', 3)
        c16 += bytes((0, 0, 0, 0))
        c16 += bytes((1, 30, 20, 10))
        c16 += bytes((2, 60, 50, 40))
        msk = bytes((255, 0, 0, 0, 255, 0))
        image = decode_grp(grp, c16, msk)
        self.assertEqual((image.width, image.height), (width, height))
        self.assertEqual(image.position, (5, 7))
        self.assertIsNone(image.backing_size)
        self.assertEqual(image.alpha_mode, 'inverted-msk-alpha')
        self.assertEqual(image.extra['grp_trailing'], 5)
        pixels = [tuple(image.rgba[index:index + 4]) for index in range(0, len(image.rgba), 4)]
        self.assertEqual(pixels[:3], [
            (10, 20, 30, 0),
            (40, 50, 60, 255),
            (0, 0, 0, 255),
        ])

    def test_grp_raw_v1_font_layout(self):
        grp = struct.pack('<HH', 2, 1) + bytes((1, 2))
        c16 = struct.pack('<H', 2) + bytes((1, 0, 0, 9, 2, 0, 0, 8))
        image = decode_grp(grp, c16, None)
        self.assertEqual(image.extra['grp_layout'], 'raw-v1')
        self.assertEqual(tuple(image.rgba[:8]), (9, 0, 0, 255, 8, 0, 0, 255))

    def test_grp_round_capacity_trailing_is_structural_metadata_not_a_warning(self):
        width, height = 3, 2
        grp = struct.pack('<HHHH', 0, 0, width, height) + bytes(width * height) + bytes(990)
        self.assertEqual(len(grp) % 1000, 4)
        image = decode_grp(grp, None, None)
        self.assertEqual(image.extra['grp_trailing'], 990)
        self.assertTrue(image.extra['grp_trailing_fixed_capacity'])
        self.assertNotIn('unexplained trailing', ' '.join(image.warnings))


class Cz10Tests(unittest.TestCase):
    def make_cz10(self, frames):
        table = bytearray(b'cz10' + struct.pack('<I', len(frames)))
        payloads = []
        for width, height, channels, payload in frames:
            position_field = 313 | (164 << 16)
            table += struct.pack('<HHIII', width, height, position_field, len(payload), channels)
            payloads.append(payload)
        return bytes(table) + b''.join(payloads)

    def test_cz10_multiframe_planar_bgra_decodes_to_rgba(self):
        payload0 = b'\0' + bytes((1, 5, 2, 6, 3, 7, 4, 8))
        payload1 = b'\0' + bytes((9, 13, 10, 14, 11, 15, 12, 16))
        data = self.make_cz10([(2, 1, 4, payload0), (2, 1, 4, payload1)])
        frames = decode_cz10(data)
        self.assertEqual(len(frames), 2)
        self.assertEqual([frame.extra['cz10_frame_index'] for frame in frames], [0, 1])
        self.assertEqual([frame.frame_count for frame in frames], [2, 2])
        self.assertEqual(tuple(frames[0].rgba[:8]), (3, 2, 1, 4, 7, 6, 5, 8))
        self.assertEqual(tuple(frames[1].rgba[:8]), (11, 10, 9, 12, 15, 14, 13, 16))
        self.assertEqual(frames[0].position, (313, 164))
        self.assertEqual(frames[0].extra['cz10_unknown_field'], 313 | (164 << 16))

    def test_cz10_zlib_and_inverse_difference_rows(self):
        width, height, channels = 2, 3, 1
        stride = width * channels
        rows = [bytes((10, 20)), bytes((30, 35)), bytes((50, 60))]
        payload = bytearray()
        compressed = zlib.compress(rows[0])
        payload += b'\x01' + struct.pack('>H', len(compressed)) + compressed
        diff2 = bytes((rows[1][0], (rows[0][0] - rows[1][0]) & 0xff))
        # control 2 reconstructs current[i] = current[i-1] - encoded[i]
        encoded2 = bytes((rows[1][0], (rows[1][0] - rows[1][1]) & 0xff))
        compressed = zlib.compress(encoded2)
        payload += b'\x02' + struct.pack('>H', len(compressed)) + compressed
        encoded3 = bytes(((rows[1][0] - rows[2][0]) & 0xff,
                          (rows[1][1] - rows[2][1]) & 0xff))
        compressed = zlib.compress(encoded3)
        payload += b'\x03' + struct.pack('>H', len(compressed)) + compressed
        self.assertEqual(decode_cz10_frame(width, height, channels, bytes(payload)), b''.join(rows))


class AssessmentTests(unittest.TestCase):
    def test_name_rules_mark_explicit_system_assets_as_candidates(self):
        rgba = bytes((0, 0, 0, 255)) * (80 * 26)
        image = decode_grp(struct.pack('<HHHH', 232, 432, 80, 26) + bytes(80 * 26), None, None)
        features = analyze_rgba(image.rgba, image.width, image.height)
        assessment = assess_text_likelihood('comic-party-1999', 'frame.pak', 'btn00.grp', image, features)
        self.assertEqual(assessment['category'], 'choice-button')
        self.assertTrue(assessment['candidate'])
        self.assertIn(assessment['likelihood'], ('medium', 'high'))


class InventoryScanTests(unittest.TestCase):
    def make_grp_triplet(self):
        width, height = 4, 2
        grp = struct.pack('<HHHH', 232, 432, width, height) + bytes((1, 2, 1, 2, 2, 1, 2, 1))
        c16 = struct.pack('<H', 2) + bytes((1, 30, 20, 10, 2, 60, 50, 40))
        msk = bytes((0,) * (width * height))
        return grp, c16, msk

    def test_scan_archive_emits_overlay_contract_key_and_hash_only_metadata(self):
        grp, c16, msk = self.make_grp_triplet()
        archive_bytes = ll.write_pak1v2([
            ('btn00.grp', 0, grp),
            ('btn00.c16', 0, c16),
            ('btn00.msk', 0, msk),
        ])
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'frame.pak'
            path.write_bytes(archive_bytes)
            rows, report = scan_archive(path, 'test/frame.pak', 'pak1v2', 'comic-party-1999')
        self.assertEqual(len(rows), 1)
        row = rows[0]
        self.assertEqual(row['key'], {
            'archive': 'frame.pak',
            'member': 'btn00.grp',
            'frame': 0,
            'layer': '',
        })
        self.assertEqual(pack.canonical_image_key(row['key']), row['key'])
        self.assertEqual(row['format'], IMAGE_INVENTORY_FORMAT)
        self.assertEqual(row['decode_status'], 'ok')
        self.assertEqual(row['image']['width'], 4)
        self.assertEqual(row['image']['height'], 2)
        self.assertEqual(row['image']['position'], {'x': 232, 'y': 432})
        self.assertEqual(row['image']['alpha'], 'inverted-msk-alpha')
        self.assertEqual(row['assessment']['category'], 'choice-button')
        self.assertTrue(row['assessment']['candidate'])
        self.assertEqual(len(row['source']['member_plaintext_sha256']), 64)
        self.assertEqual(report['image_member_count'], 1)
        self.assertNotIn(str(path.parent), row['source']['archive_path'])

    def test_archive_glob_logical_path_preserves_nested_owner_layout(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            group = root / 'Comic Party' / 'installed-voice' / 'Group1'
            group.mkdir(parents=True)
            (group / 'font.pak').write_bytes(b'')
            (group / 'sound.pak').write_bytes(b'')
            specs = archive_specs_for_game('comic-party-1999', root)
        self.assertEqual(len(specs), 1)
        self.assertEqual(specs[0][1], 'Comic Party/installed-voice/Group1/font.pak')

    def test_duplicate_member_names_are_preserved_but_flagged_as_nonunique_keys(self):
        grp, c16, msk = self.make_grp_triplet()
        archive_bytes = ll.write_pak1v2([
            ('font0.grp', 0, grp),
            ('font0.grp', 0, grp),
            ('font0.c16', 0, c16),
            ('font0.msk', 0, msk),
        ])
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'font.pak'
            path.write_bytes(archive_bytes)
            rows, _ = scan_archive(path, 'test/font.pak', 'pak1v2', 'comic-party-1999')
        self.assertEqual(len(rows), 2)
        self.assertTrue(all(row['source']['duplicate_member_name'] for row in rows))
        self.assertEqual(len({pack.canonical_key_string(row['key']) for row in rows}), 1)
        self.assertNotEqual(rows[0]['source']['archive_member_index'], rows[1]['source']['archive_member_index'])

    def test_summary_is_deterministic_and_uses_fixed_overlay_key_material(self):
        grp, c16, msk = self.make_grp_triplet()
        archive_bytes = ll.write_pak1v2([
            ('btn00.grp', 0, grp),
            ('btn00.c16', 0, c16),
            ('btn00.msk', 0, msk),
        ])
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'frame.pak'
            path.write_bytes(archive_bytes)
            rows, archive_report = scan_archive(path, 'test/frame.pak', 'pak1v2', 'comic-party-1999')
        report = {
            'game': 'comic-party-1999',
            'profile': 'pak1-comic99',
            'pack_game': 'comic-party-1999-jp',
            'archives': [archive_report],
        }
        first = summarize_inventory(rows, [report], '2000-01-01T00:00:00Z')
        second = summarize_inventory(rows, [report], '2000-01-01T00:00:00Z')
        self.assertEqual(first, second)
        self.assertEqual(first['format'], IMAGE_INVENTORY_SUMMARY_FORMAT)
        game = first['games']['comic-party-1999']
        self.assertEqual(game['decoded_frames'], 1)
        self.assertEqual(game['candidate_frames'], 1)
        self.assertEqual(game['top_review_keys'][0]['key']['frame'], 0)
        encoded = json.dumps(first, ensure_ascii=False)
        self.assertNotIn('/mnt/d/Devin/game-sources', encoded)


if __name__ == '__main__':
    unittest.main()
