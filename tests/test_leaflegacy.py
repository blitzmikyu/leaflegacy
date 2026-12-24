import struct
import sys
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))

from leaflegacy import (
    LeafLegacyFormatError,
    SPT_CHOICE_OP,
    SPT_SENTINEL,
    SptDocument,
    SptRecord,
    SptSegment,
    SptString,
    build_indexed_block,
    build_mes,
    build_sdt,
    encrypt_ar10_member,
    extract_ar10_member,
    extract_kcapv2_member,
    extract_leafpack_member,
    extract_pak1v2_member,
    pak1v2_lzss_decompress,
    kcap_lzss_decompress,
    main as leaflegacy_main,
    mes_row_text,
    pack_scn_container,
    pak1v2_literal_stored,
    parse_ar10,
    parse_kcapv2,
    parse_leafpack,
    parse_mes,
    parse_pak1v2,
    parse_scn_container,
    parse_sdt,
    parse_spt,
    resize_sdt_instruction,
    sdt_text_rows,
    split_indexed_block,
    spt_text_rows,
    write_ar10,
    write_kcapv2_uncompressed,
    write_leafpack,
    write_pak1v2,
    validate_spt_branch_targets,
    write_spt,
)


class LeafpackTests(unittest.TestCase):
    def test_leafpack_round_trip_is_byte_exact_and_decrypts_members(self):
        rows = [('0001.SCN', b'first script'), ('0002.SCN', b''), ('SYSTEM', b'abc')]
        archive_bytes = write_leafpack(rows)
        archive = parse_leafpack(archive_bytes)
        self.assertEqual(archive.count, 3)
        self.assertEqual([entry.name for entry in archive.entries], [row[0] for row in rows])
        self.assertEqual([extract_leafpack_member(archive_bytes, entry) for entry in archive.entries],
                         [row[1] for row in rows])
        rebuilt = write_leafpack([(entry.name, extract_leafpack_member(archive_bytes, entry))
                                  for entry in archive.entries])
        self.assertEqual(rebuilt, archive_bytes)

    def test_leafpack_rejects_bad_magic_and_long_83_names(self):
        with self.assertRaisesRegex(LeafLegacyFormatError, 'not a LEAFPACK'):
            parse_leafpack(b'not leafpack')
        with self.assertRaisesRegex(LeafLegacyFormatError, '8.3'):
            write_leafpack([('TOOLONGNAME.SCN', b'x')])


class Pak1v2Tests(unittest.TestCase):
    def test_pak1v2_extracts_raw_and_literal_compressed_members(self):
        compressed_payload = b'abcdefgh compressed payload'
        compressed = pak1v2_literal_stored(compressed_payload)
        rows = [('alpha.mes', 0, b'raw payload'), ('beta.mes', 1, compressed)]
        archive_bytes = write_pak1v2(rows)
        archive = parse_pak1v2(archive_bytes)
        self.assertEqual(len(archive.entries), 2)
        self.assertEqual(extract_pak1v2_member(archive_bytes, archive.entries[0]), b'raw payload')
        self.assertEqual(extract_pak1v2_member(archive_bytes, archive.entries[1]), compressed_payload)
        stored_rows = []
        for entry in archive.entries:
            stored_rows.append((entry.name, entry.compression,
                                archive_bytes[entry.offset:entry.offset + entry.stored_size]))
        self.assertEqual(write_pak1v2(stored_rows), archive_bytes)

    def test_pak1v2_lzss_decodes_a_backreference(self):
        # Three literal bits followed by one reference bit: literals abc, then
        # a position-zero three-byte copy, yielding abcabc.
        self.assertEqual(pak1v2_lzss_decompress(b'\x07abc\x00\x00', 6), b'abcabc')

    def test_pak1v2_rejects_truncated_index(self):
        with self.assertRaisesRegex(LeafLegacyFormatError, 'truncated or implausible'):
            parse_pak1v2(struct.pack('<I', 1) + b'too short')


class Ar10Tests(unittest.TestCase):
    def test_ar10_round_trip_is_byte_exact_and_decrypts_members(self):
        archive_key = 0x5A
        stored_one = encrypt_ar10_member(b'first script', b'member-key', archive_key)
        stored_two = encrypt_ar10_member(b'', b'k', archive_key)
        archive_bytes = write_ar10([('EV000.SPT', stored_one), ('EMPTY.SPT', stored_two)], archive_key)
        archive = parse_ar10(archive_bytes)
        self.assertEqual(archive.archive_key, archive_key)
        self.assertEqual(extract_ar10_member(archive_bytes, archive_key, archive.entries[0]), b'first script')
        self.assertEqual(extract_ar10_member(archive_bytes, archive_key, archive.entries[1]), b'')
        stored_rows = []
        for entry in archive.entries:
            size = struct.unpack_from('<I', archive_bytes, entry.absolute_offset)[0]
            key_len = archive_bytes[entry.absolute_offset + 4] ^ archive_key
            end = entry.absolute_offset + 5 + key_len + size
            stored_rows.append((entry.name, archive_bytes[entry.absolute_offset:end]))
        self.assertEqual(write_ar10(stored_rows, archive_key), archive_bytes)

    def test_ar10_rejects_data_base_mismatch(self):
        archive_key = 1
        stored = encrypt_ar10_member(b'x', b'k', archive_key)
        good = write_ar10([('A', stored)], archive_key)
        bad = bytearray(good)
        struct.pack_into('<I', bad, 8, len(good) + 1)
        with self.assertRaisesRegex(LeafLegacyFormatError, 'data base mismatch'):
            parse_ar10(bytes(bad))


class Kcapv2Tests(unittest.TestCase):
    def make_compressed_archive(self, payload_stream, original_size):
        compressed_size = len(payload_stream) + 8
        stored = struct.pack('<II', compressed_size, original_size) + payload_stream
        table_size = 8 + 36
        table = struct.pack('<I', 1) + b'00010.SDT'.ljust(24, b'\0') + struct.pack('<II', table_size, len(stored))
        return b'KCAP' + struct.pack('<I', 1) + table + stored

    def test_kcap_lzss_initial_ring_prefix_is_space_filled(self):
        # Control bit zero means a back-reference. Position zero/length three
        # before any literal input must produce spaces, not NUL bytes.
        self.assertEqual(kcap_lzss_decompress(b'\x00\x00\x00', 3), b'   ')

    def test_kcap_lzss_initial_ring_tail_is_zeroed_static_storage(self):
        # Position 4095 is inside the final 18 bytes that retail initialization
        # leaves as zeroed static storage. A three-byte copy then wraps into
        # the space-filled prefix, giving NUL/space/space.
        self.assertEqual(kcap_lzss_decompress(b'\x00\xff\xf0', 3), b'\x00  ')

    def test_kcap_extracts_compressed_literals(self):
        stream = b'\x07abc'
        archive_bytes = self.make_compressed_archive(stream, 3)
        archive = parse_kcapv2(archive_bytes)
        self.assertEqual(extract_kcapv2_member(archive_bytes, archive.entries[0]), b'abc')

    def test_kcap_uncompressed_write_round_trip_and_zero_sentinel_type(self):
        rows = [(1, '00010.SDT', b'script bytes'), (0xDEAD, '9998.SDT', b'')]
        archive_bytes = write_kcapv2_uncompressed(rows)
        archive = parse_kcapv2(archive_bytes)
        self.assertEqual(archive.entries[0].entry_type, 0)
        self.assertEqual(archive.entries[1].entry_type, 0xDEAD)
        self.assertEqual(extract_kcapv2_member(archive_bytes, archive.entries[0]), b'script bytes')
        self.assertEqual(extract_kcapv2_member(archive_bytes, archive.entries[1]), b'')


class MesTests(unittest.TestCase):
    def test_mes_round_trip_and_resize_reoffsets_rows(self):
        metadata = bytes(range(16))
        rows = [b'alpha\0tail', b'beta\0tail']
        original = build_mes(2, metadata, rows)
        document = parse_mes(original)
        self.assertEqual(document.rows, tuple(rows))
        self.assertEqual(build_mes(document.count, document.metadata, document.rows), original)
        self.assertEqual(mes_row_text(document.rows[0]), 'alpha')

        resized_rows = [b'[EN]' + rows[0], rows[1]]
        resized = build_mes(2, metadata, resized_rows)
        resized_document = parse_mes(resized)
        self.assertEqual(resized_document.rows, tuple(resized_rows))
        self.assertEqual(resized_document.metadata, metadata)
        self.assertEqual(resized_document.offsets[1], len(resized_rows[0]))

    def test_mes_rejects_unrepresentable_leading_data(self):
        bad = struct.pack('<II', 1, 1) + bytes(8) + b'xx'
        with self.assertRaisesRegex(LeafLegacyFormatError, 'first row offset'):
            parse_mes(bad)


class EveTests(unittest.TestCase):
    """Comic Party (1999) eve.dat structural parse tests.

    The eve.dat VM opcode table is binary-proven (Comic.exe byte-index table
    at VA 0x415940 validating exactly 62 opcodes of the 0..113 space) but
    instruction-boundary segmentation is not; these tests pin the entry-index
    structure and the push-immediate-aware scan behavior only.
    """

    @staticmethod
    def build_document(entry_words):
        offsets = []
        words = []
        position = 0
        for entry in entry_words:
            offsets.append(position)
            words.extend(entry)
            position += len(entry)
        blob = (struct.pack('<I', len(entry_words))
                + struct.pack('<' + 'I' * len(offsets), *offsets)
                + struct.pack('<' + 'I' * len(words), *words))
        return blob

    def test_parse_eve_slices_word_indexed_entries(self):
        from leaflegacy import parse_eve
        entries = [
            (40, 8, 70, 101, 51, 700, 71, 0),
            (110, 4, 40, 1, 111, 0),
            (51, 1234, 100, 5, 71, 0),
        ]
        document = parse_eve(self.build_document(entries))
        self.assertEqual(document.count, 3)
        self.assertEqual([entry.words for entry in document.entries],
                         [tuple(entry) for entry in entries])
        # Offsets are word indices, not byte offsets: entry 1 starts after
        # entry 0's eight words.
        self.assertEqual(document.entries[1].word_offset, 8)

    def test_parse_eve_last_entry_extends_to_end_of_file(self):
        from leaflegacy import parse_eve
        document = parse_eve(self.build_document([(1, 2), (3, 4, 5)]))
        self.assertEqual(document.entries[-1].words, (3, 4, 5))

    def test_parse_eve_rejects_truncated_unaligned_and_unordered(self):
        from leaflegacy import parse_eve
        blob = self.build_document([(1, 2, 3, 4)])
        with self.assertRaises(LeafLegacyFormatError):
            parse_eve(blob[:6])
        with self.assertRaisesRegex(LeafLegacyFormatError, 'word-aligned'):
            parse_eve(blob + b'\x01')
        bad = struct.pack('<I', 2) + struct.pack('<II', 10, 2) + bytes(64)
        with self.assertRaisesRegex(LeafLegacyFormatError, 'monotonically'):
            parse_eve(bad)
        out_of_region = struct.pack('<I', 1) + struct.pack('<I', 999) + bytes(16)
        with self.assertRaisesRegex(LeafLegacyFormatError, 'outside'):
            parse_eve(out_of_region)

    def test_parse_eve_entry_uses_decompilation_width_table(self):
        from leaflegacy import parse_eve_entry, eve_branch_targets
        # 51 X = message row; 100 X = text-mode; 71/0 = terminators
        instructions = parse_eve_entry((51, 1234, 100, 5, 71, 0))
        self.assertEqual([(i.opcode, i.operands) for i in instructions],
                         [(51, (1234,)), (100, (5,)), (71, ()), (0, ())])
        self.assertEqual(instructions[1].start_word, 2)
        # unconditional jump 30 T carries its target in operand 0
        jump = parse_eve_entry((30, 4, 51, 1000, 71, 0))
        self.assertEqual(eve_branch_targets(jump), [4])
        # conditional compare-jump 315 (vars[a]==b -> c) carries target in operand 2
        branch = parse_eve_entry((315, 7, 3, 9, 71, 0, 0, 0, 0, 0))
        self.assertEqual(eve_branch_targets(branch), [9])

    def test_parse_eve_entry_choice_is_variable_length(self):
        from leaflegacy import parse_eve_entry
        # opcode 20: first operand count N then N string ids, total width 1+N
        instructions = parse_eve_entry((20, 3, 1451, 1452, 1453, 21, 0, 52, 71, 0))
        self.assertEqual(instructions[0].opcode, 20)
        self.assertEqual(instructions[0].operands, (3, 1451, 1452, 1453))
        self.assertEqual(instructions[1].start_word, 5)

    def test_parse_eve_entry_rejects_unknown_opcode(self):
        from leaflegacy import parse_eve_entry
        with self.assertRaisesRegex(LeafLegacyFormatError, 'unknown eve opcode'):
            parse_eve_entry((51, 1000, 12, 0))

    def test_eve_width_table_covers_binary_proven_opcode_set(self):
        from leaflegacy import EVE_OPCODE_WIDTHS, EVE_BRANCH_OPERAND
        # landmark opcodes from the decompilation must be present
        for opcode in (0, 20, 21, 30, 40, 51, 71, 100, 101, 111, 300, 315, 323, 500, 600, 700, 701):
            self.assertIn(opcode, EVE_OPCODE_WIDTHS)
        # variable-length choice marker
        self.assertEqual(EVE_OPCODE_WIDTHS[20], -1)
        # branch table only references opcodes that exist
        for opcode in EVE_BRANCH_OPERAND:
            self.assertIn(opcode, EVE_OPCODE_WIDTHS)


class ScnTests(unittest.TestCase):
    def test_scn_literal_container_semantic_round_trip(self):
        event_block = build_indexed_block([b'\x01\x02', b'\x03'])
        message_block = build_indexed_block([b'first', b'second'])
        packed = pack_scn_container([event_block, message_block])
        blocks = parse_scn_container(packed)
        self.assertEqual([block.plaintext for block in blocks], [event_block, message_block])
        self.assertEqual(split_indexed_block(blocks[1].plaintext), (b'first', b'second'))

    def test_indexed_block_rejects_bad_spans(self):
        with self.assertRaisesRegex(LeafLegacyFormatError, 'invalid indexed SCN entry span'):
            split_indexed_block(struct.pack('<HHH', 1, 0, 0) + b'x')

    def test_two_byte_system_placeholder_is_not_a_format_failure(self):
        self.assertEqual(parse_scn_container(b'\x01\x00'), ())


class SptTests(unittest.TestCase):
    def make_document(self, text=b'abc'):
        first_string = SptString(text, b'\0' * ((4 - len(text) % 4) % 4))
        first = SptRecord(0x1A, (10, 20, 30, 40), (first_string,), 1, 5)
        init = SptRecord(99999, (1,), (), 0, 1)
        choice_strings = (
            SptString(b'yes', b'\0'),
            SptString(b'no!', b'\0'),
        )
        choice = SptRecord(SPT_CHOICE_OP, (), choice_strings, 0, 0, 2)
        segment0 = SptSegment(0, (init, first), (0x8C, 0x8C))
        segment1 = SptSegment(0, (choice,), (0, 0))
        # Placeholder segment start is corrected below after an initial encode;
        # the writer keys segments by the original byte offsets supplied here.
        return init, first, choice, segment0, segment1

    def test_spt_round_trip_and_resize_rewrites_entry_offsets(self):
        init, first, choice, segment0, _ = self.make_document()
        # Manually lay out the first segment to determine the second segment's
        # original byte boundary, then construct the complete document.
        probe = SptDocument((0,), (segment0,))
        segment0_size = len(write_spt(probe)) - 8
        segment1 = SptSegment(segment0_size, (choice,), (0, 0))
        document = SptDocument((0, SPT_SENTINEL, segment0_size), (segment0, segment1))
        encoded = write_spt(document)
        parsed = parse_spt(encoded)
        self.assertEqual(write_spt(parsed), encoded)
        rows = spt_text_rows(parsed)
        self.assertEqual(rows[0]['text'], 'abc')
        self.assertEqual(rows[1]['choices'], ['yes', 'no!'])

        expanded_text = SptString(b'[EN]abc', b'\0' * ((4 - len(b'[EN]abc') % 4) % 4))
        expanded_first = replace(first, strings=(expanded_text,))
        expanded_segment0 = replace(segment0, records=(init, expanded_first))
        expanded = SptDocument(document.entries, (expanded_segment0, segment1))
        expanded_bytes = write_spt(expanded)
        expanded_parsed = parse_spt(expanded_bytes)
        self.assertEqual(spt_text_rows(expanded_parsed)[0]['text'], '[EN]abc')
        self.assertNotEqual(expanded_parsed.entries[2], document.entries[2])
        self.assertEqual(write_spt(expanded_parsed), expanded_bytes)
        self.assertEqual(validate_spt_branch_targets(expanded_parsed), [])

    def test_spt_branch_validator_flags_sentinel_targets(self):
        record = SptRecord(0x0C, (1,), (), 0, 2)
        segment = SptSegment(0, (record,), ())
        document = SptDocument((0, SPT_SENTINEL), (segment,))
        self.assertEqual(validate_spt_branch_targets(document), [(0x0C, 1)])


class SdtTests(unittest.TestCase):
    def make_message(self, text):
        raw = text.encode('cp932') if isinstance(text, str) else text
        return struct.pack('<HH', 184, len(raw)) + raw + b'\0' + struct.pack('<H', 1)

    def make_document_bytes(self, text=b'ab'):
        message = self.make_message(text)
        goto_offset = len(message)
        end_offset = goto_offset + 6
        goto = struct.pack('<Hi', 11, end_offset)
        end = struct.pack('<H', 1)
        code = message + goto + end
        header = bytearray(1032)
        header[0:2] = b'L\0'
        header[2:4] = b'F\0'
        return build_sdt(bytes(header), code), len(message), end_offset

    def test_sdt_parse_and_byte_exact_reassembly(self):
        data, _, _ = self.make_document_bytes()
        document = parse_sdt(data)
        self.assertEqual(len(document.instructions), 3)
        rows = sdt_text_rows(document)
        self.assertEqual(len(rows), 1)
        self.assertEqual(rows[0]['strings'], ['ab'])
        self.assertEqual(rows[0]['string_raw_hex'], ['6162'])
        self.assertEqual(build_sdt(document.header, document.code), data)

    def test_sdt_resize_remaps_goto_target(self):
        data, message_length, old_end_offset = self.make_document_bytes()
        replacement = self.make_message(b'[EN]ab')
        resized = resize_sdt_instruction(data, 0, replacement)
        document = parse_sdt(resized)
        self.assertEqual(document.instructions[0].length, len(replacement))
        goto = document.instructions[1]
        self.assertEqual(goto.opcode, 11)
        new_target = struct.unpack_from('<i', document.code, goto.offset + 2)[0]
        self.assertEqual(new_target, old_end_offset + len(replacement) - message_length)
        self.assertEqual(sdt_text_rows(document)[0]['strings'], ['[EN]ab'])
        self.assertEqual(len(resized), len(data) + len(replacement) - message_length)

    def test_sdt_resize_rejects_non_instruction_replacement_offset(self):
        data, _, _ = self.make_document_bytes()
        with self.assertRaisesRegex(LeafLegacyFormatError, 'not instruction boundaries'):
            resize_sdt_instruction(data, 1, self.make_message(b'x'))


class LeaflegacyCliTests(unittest.TestCase):
    def test_validate_archive_cli_passes_synthetic_leafpack(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'test.pak'
            path.write_bytes(write_leafpack([('0001.SCN', b'abc')]))
            self.assertEqual(leaflegacy_main(['validate-archive', 'leafpack', str(path)]), 0)


if __name__ == '__main__':
    unittest.main()
