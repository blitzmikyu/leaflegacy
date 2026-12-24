import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))

import leaflegacy_text as lt


class ComicMarkupTests(unittest.TestCase):
    def test_dce_markup_is_normalized(self):
        text, stats = lt.normalize_comic_markup('l「大志ぃっ！」n%F2w200\ue000\ue001')
        self.assertEqual(
            text,
            '{size:large}「大志ぃっ！」{size:normal}{var:f2}{wait:200}'
            '{glyph:longdash}{glyph:note}',
        )
        self.assertEqual(stats['{size:large}'], 1)
        self.assertEqual(stats['{var:f2}'], 1)
        self.assertEqual(stats['{glyph:note}'], 1)

    def test_comic_lowercase_wait_and_kinsoku_controls(self):
        text, _ = lt.normalize_comic_markup('w100…kん？')
        self.assertEqual(text, '{wait:100}…{ctrl:k}ん？')

    def test_comic_ascii_double_quote_is_conservative_control(self):
        text, stats = lt.normalize_comic_markup('	末尾"')
        self.assertEqual(text, '	末尾{ctrl:22}')
        self.assertEqual(stats['{ctrl:22}'], 1)
        self.assertEqual(stats['literal-ascii'], 0)


class RoutesMarkupTests(unittest.TestCase):
    def test_ruby_wait_caret_and_line_controls(self):
        text, stats = lt.normalize_routes_markup('<R漢字|かんじ><W30>I^love^you\\k\\n')
        self.assertEqual(text, '{ruby:漢字|かんじ}{wait:30}I love you{keywait}{br}')
        self.assertEqual(stats['{ruby}'], 1)
        self.assertEqual(stats['{wait}'], 1)
        self.assertEqual(stats['{keywait}'], 1)
        self.assertEqual(stats['{br}'], 1)

    def test_display_tag_wraps_inner_markup(self):
        text, _ = lt.normalize_routes_markup('<S3とん、\\k\\nとん>')
        self.assertEqual(text, '{tag:S3}とん、{keywait}{br}とん{/tag}')

    def test_display_tag_wraps_nested_waits(self):
        text, stats = lt.normalize_routes_markup('<S0　Ｅ<W30>Ｎ<W30>Ｄ>')
        self.assertEqual(text, '{tag:S0}　Ｅ{wait:30}Ｎ{wait:30}Ｄ{/tag}')
        self.assertEqual(stats['{wait}'], 2)
        self.assertEqual(stats['{tag:S0}'], 1)

    def test_nested_display_tags_close_in_stack_order(self):
        text, stats = lt.normalize_routes_markup('<c5<s1....><s10:20%%>>')
        self.assertEqual(
            text,
            '{tag:C5}{tag:S1}....{/tag}{tag:S10}:20%%{/tag}{/tag}',
        )
        self.assertEqual(stats['{/tag}'], 3)

    def test_tilde_is_engine_comma_substitution(self):
        text, _ = lt.normalize_routes_markup('Ja~^Meister')
        self.assertEqual(text, 'Ja, Meister')

    def test_escaped_angle_is_literal_not_tag_close(self):
        text, _ = lt.normalize_routes_markup('<s10\\>analyse abort>')
        self.assertEqual(text, '{tag:S10}>analyse abort{/tag}')

    def test_escaped_backslash_suppresses_control_interpretation(self):
        text, _ = lt.normalize_routes_markup('<s10home\\\\note\\><w36>>v')
        self.assertEqual(text, '{tag:S10}home\\note>{wait:36}{/tag}v')

    def test_raw_control_counter_uses_escape_lexing(self):
        bs = chr(92)
        counts = lt.routes_raw_control_counts(bs + 'n' + bs + 'k' + bs + bs + 'n' + bs + '>')
        self.assertEqual(counts['{br}'], 1)
        self.assertEqual(counts['{keywait}'], 1)


class BatchPlanningTests(unittest.TestCase):
    def test_batching_respects_character_cap_and_preserves_global_rows(self):
        rows = [
            {'id': f'id{index}', 'script': 's', 'locator': str(index), 'source': 'x' * 4}
            for index in range(1, 6)
        ]
        with tempfile.TemporaryDirectory() as td:
            plan = lt.write_batch_inputs(Path(td), rows, max_rows=10, max_source_characters=10)
            self.assertEqual(plan['batch_count'], 3)
            self.assertEqual([(entry['row_start'], entry['row_end'], entry['source_characters']) for entry in plan['batches']],
                             [(1, 2, 8), (3, 4, 8), (5, 5, 4)])
            first = json.loads((Path(td) / 'batch-input/batch-001.input.json').read_text(encoding='utf-8'))
            self.assertEqual([row['row'] for row in first], [1, 2])

    def make_routes_rows(self):
        rows = []
        engine_rows = []
        kinds = ['message', 'message', 'message-continuation', 'message']
        for index, kind in enumerate(kinds, 1):
            row = lt.make_standard_row(
                'routes', '00010', f'instruction:{index}', f'文{index}',
                f'文{index}'.encode('cp932'), line=index, byte_offset=index,
                notes='kind:' + kind,
            )
            rows.append(row)
            engine_rows.append({
                'id': row['id'], 'game': 'routes', 'script': '00010', 'kind': kind,
                'locator': row['locator'], 'raw_text': f'文{index}', 'source': row['source'],
                'raw_hex': f'文{index}'.encode('cp932').hex(), 'engine': {},
            })
        return rows, engine_rows

    def test_routes_logical_rows_coalesce_append_chains(self):
        rows, engine_rows = self.make_routes_rows()
        logical = lt.build_logical_rows('routes', rows, engine_rows)
        self.assertEqual(len(logical), 3)
        self.assertEqual(logical[0]['row_ids'], [rows[0]['id']])
        self.assertEqual(logical[1]['row_ids'], [rows[1]['id'], rows[2]['id']])
        self.assertEqual(logical[2]['row_ids'], [rows[3]['id']])
        # A physical SETMESSAGE starts a new logical row; only ADDMESSAGE rows
        # continue the preceding compiler append chain.
        self.assertEqual(logical[1]['row_count'], 2)
        self.assertEqual([segment['logical_role'] for segment in logical[1]['segments']],
                         ['anchor', 'continuation'])
        self.assertEqual(logical[1]['source'], rows[1]['source'] + chr(10) + rows[2]['source'])
        summary = lt.logical_summary(logical, 'routes')
        self.assertEqual(summary['logical_rows'], 3)
        self.assertEqual(summary['physical_rows'], 4)
        self.assertEqual(summary['multi_row_logical_rows'], 1)
        serialized = lt.serialize_logical_rows('routes', logical)
        self.assertEqual(serialized[0]['format'], 'leaflegacy-logical-rows-v1')
        self.assertEqual(serialized[0]['logical_rows'], 3)
        self.assertEqual(serialized[0]['entries'], 1)
        self.assertEqual(serialized[1:], [logical[1]])

    def test_routes_continuation_chain_is_one_logical_row(self):
        rows = []
        engine_rows = []
        kinds = ['message', 'message-continuation', 'message-continuation', 'choice']
        for index, kind in enumerate(kinds, 1):
            row = lt.make_standard_row(
                'routes', '00010', f'instruction:{index}', f'文{index}',
                f'文{index}'.encode('cp932'), line=index, byte_offset=index,
                notes='kind:' + kind,
            )
            rows.append(row)
            engine_rows.append({'id': row['id'], 'game': 'routes', 'script': '00010', 'kind': kind,
                                'locator': row['locator'], 'source': row['source'], 'engine': {}})
        logical = lt.build_logical_rows('routes', rows, engine_rows)
        self.assertEqual(len(logical), 2)
        self.assertEqual(logical[0]['row_count'], 3)
        self.assertEqual(logical[0]['row_ids'], [row['id'] for row in rows[:3]])
        self.assertEqual([segment['logical_role'] for segment in logical[0]['segments']],
                         ['anchor', 'continuation', 'continuation'])
        self.assertEqual(logical[1]['row_count'], 1)
        self.assertEqual(logical[1]['kind'], 'choice')

    def test_batching_never_splits_logical_rows_at_row_cap(self):
        rows = []
        engine_rows = []
        kinds = ['system-text', 'message', 'message-continuation', 'system-text']
        for index, kind in enumerate(kinds, 1):
            row = lt.make_standard_row(
                'routes', '00010', f'instruction:{index}', f'文{index}',
                f'文{index}'.encode('cp932'), line=index, byte_offset=index,
                notes='kind:' + kind,
            )
            rows.append(row)
            engine_rows.append({'id': row['id'], 'game': 'routes', 'script': '00010', 'kind': kind,
                                'locator': row['locator'], 'source': row['source'], 'engine': {}})
        logical = lt.build_logical_rows('routes', rows, engine_rows)
        with tempfile.TemporaryDirectory() as td:
            plan = lt.write_batch_inputs(Path(td), rows, max_rows=2, max_source_characters=100,
                                         logical_rows=logical)
            self.assertEqual(plan['split_logical_rows'], 0)
            self.assertEqual(plan['logical_row_count'], 3)
            self.assertEqual([(entry['row_start'], entry['row_end']) for entry in plan['batches']],
                             [(1, 1), (2, 3), (4, 4)])
            first = json.loads((Path(td) / 'batch-input/batch-001.input.json').read_text(encoding='utf-8'))
            self.assertNotIn('logical_id', first[0])
            second = json.loads((Path(td) / 'batch-input/batch-002.input.json').read_text(encoding='utf-8'))
            self.assertEqual([row['row'] for row in second], [2, 3])
            self.assertEqual([row['logical_role'] for row in second], ['anchor', 'continuation'])
            self.assertEqual(second[0]['logical_size'], 2)
            self.assertIn('logical_source', second[0])
            self.assertNotIn('logical_source', second[1])


class ToHeartDecodeTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.font = lt.load_toheart_font_table()

    def test_font_table_decodes_known_glyphs(self):
        self.assertEqual(lt.toheart_glyph(0x0040, self.font), 'あ')
        self.assertEqual(lt.toheart_glyph(0x00EF, self.font), '。')

    def test_message_decodes_glyph_name_and_text_controls(self):
        message = bytes([
            0x00, 0x40,             # あ
            0xB0,                   # line break
            0xD8, 0xD9, 0xDA, 0xDB, 0xDC, 0xDD,  # complete given-name form
            0xB7, 0x64,             # timed wait, engine units
            0xB2,                   # key wait
            0xAF,                   # message end
        ])
        decoded = lt.decode_toheart_message(message, self.font)
        self.assertEqual(decoded['source'], 'あ{br}{name:given}{wait:100}{keywait}')
        self.assertTrue(decoded['end_clean'])
        self.assertFalse(decoded['truncated'])
        self.assertEqual(decoded['names'][0]['form'], 'given')

    def test_partial_name_sequence_is_explicit(self):
        message = bytes([0xE6, 0xE7, 0xAF])
        decoded = lt.decode_toheart_message(message, self.font)
        self.assertEqual(decoded['source'], '{namepart:given-hira:0-1}')

    def test_scene_controls_are_metadata_not_translation_text(self):
        message = bytes([
            0xA0, 0x23,             # load PCM, not language content
            0x00, 0x40,
            0xA1,                   # stop PCM, not language content
            0xAF,
        ])
        decoded = lt.decode_toheart_message(message, self.font)
        self.assertEqual(decoded['source'], 'あ')
        self.assertEqual([control['opcode'] for control in decoded['controls']], ['a0', 'a1'])

    def test_name_defaults_match_xlvns_reference(self):
        self.assertEqual(lt.TOHEART_NAME_DEFAULTS['family'], '藤田')
        self.assertEqual(lt.TOHEART_NAME_DEFAULTS['given'], '浩之')
        self.assertEqual(lt.TOHEART_NAME_DEFAULTS['nickname'], 'ヒロ')
        self.assertEqual(lt.TOHEART_NAME_DEFAULTS['given-hira'], 'ひろゆき')
        self.assertEqual(lt.TOHEART_NAME_DEFAULTS['given-kana'], 'ヒロユキ')


class IngestBatchTests(unittest.TestCase):
    def make_workspace(self, root: Path) -> tuple[Path, dict]:
        work = root / 'games' / 'routes' / 'translation' / 'work'
        work.mkdir(parents=True)
        row = lt.make_standard_row(
            'routes', '00010', 'instruction:46', 'テスト{br}です',
            'テスト'.encode('cp932'), line=1, byte_offset=46, notes='kind:message',
        )
        lt.write_jsonl(work / 'source-ja.jsonl', [row])
        lt.write_jsonl(work / 'draft-en.jsonl', [])
        lt.write_jsonl(work / 'professional-en.jsonl', [])
        return work, row

    def write_batch(self, root: Path, rows: list[dict]) -> Path:
        path = root / 'batch-001.en.json'
        path.write_text(json.dumps(rows, ensure_ascii=False), encoding='utf-8')
        return path

    def test_ingest_valid_batch_updates_draft_merged_csv_and_summary(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            work, row = self.make_workspace(root)
            batch = self.write_batch(root, [{'row': 1, 'id': row['id'], 'en': 'Test{br}it is'}])
            result = lt.ingest_batch('routes', root, batch)
            self.assertEqual(result['ingested'], 1)
            self.assertEqual(result['machine_rows'], 1)
            self.assertEqual(result['markup_warnings'], [])
            draft = lt.read_jsonl(work / 'draft-en.jsonl')
            self.assertEqual(draft[0]['machine'], 'Test{br}it is')
            merged = lt.read_jsonl(work / 'merged-en.jsonl')
            self.assertEqual(merged[0]['target'], 'Test{br}it is')
            self.assertTrue((work / 'batch-output' / 'batch-001.en.json').exists())
            summary = json.loads((work / 'production-summary.json').read_text(encoding='utf-8'))
            self.assertEqual(summary['translation_status'], 'machine-draft-complete')

    def test_ingest_rejects_id_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            self.make_workspace(root)
            batch = self.write_batch(root, [{'row': 1, 'id': 'wrong', 'en': 'Test'}])
            with self.assertRaises(ValueError):
                lt.ingest_batch('routes', root, batch)

    def test_ingest_conflict_requires_overwrite(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            work, row = self.make_workspace(root)
            first = self.write_batch(root, [{'row': 1, 'id': row['id'], 'en': 'First{br}line'}])
            lt.ingest_batch('routes', root, first)
            second = self.write_batch(root, [{'row': 1, 'id': row['id'], 'en': 'Second{br}line'}])
            with self.assertRaises(ValueError):
                lt.ingest_batch('routes', root, second)
            lt.ingest_batch('routes', root, second, overwrite=True)
            draft = lt.read_jsonl(work / 'draft-en.jsonl')
            self.assertEqual(draft[0]['machine'], 'Second{br}line')

    def test_strict_markup_rejects_missing_control_token(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _, row = self.make_workspace(root)
            batch = self.write_batch(root, [{'row': 1, 'id': row['id'], 'en': 'Test it is'}])
            with self.assertRaises(ValueError):
                lt.ingest_batch('routes', root, batch, strict_markup=True)

    def test_exact_source_duplicate_is_autofilled_from_first_explicit_donor(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            work = root / 'games' / 'routes' / 'translation' / 'work'
            work.mkdir(parents=True)
            rows = [
                lt.make_standard_row('routes', '00010', 'instruction:46', '同じ{br}文', '同じ'.encode('cp932'), line=1),
                lt.make_standard_row('routes', '00010', 'instruction:99', '同じ{br}文', '同じ'.encode('cp932'), line=2),
            ]
            lt.write_jsonl(work / 'source-ja.jsonl', rows)
            lt.write_jsonl(work / 'draft-en.jsonl', [])
            lt.write_jsonl(work / 'professional-en.jsonl', [])
            batch = self.write_batch(root, [{'row': 1, 'id': rows[0]['id'], 'en': 'Same{br}line'}])
            result = lt.ingest_batch('routes', root, batch)
            self.assertEqual(result['explicit_machine_rows'], 1)
            self.assertEqual(result['autofill_rows'], 1)
            draft = lt.read_jsonl(work / 'draft-en.jsonl')
            self.assertEqual(len(draft), 2)
            self.assertFalse(draft[0].get('autofill', False))
            self.assertTrue(draft[1]['autofill'])
            self.assertEqual(draft[1]['machine'], 'Same{br}line')
            self.assertEqual(draft[1]['autofill_donor_row'], 1)

            second = self.write_batch(root, [{'row': 2, 'id': rows[1]['id'], 'en': 'Contextual{br}line'}])
            lt.ingest_batch('routes', root, second)
            draft = lt.read_jsonl(work / 'draft-en.jsonl')
            self.assertEqual(draft[1]['machine'], 'Contextual{br}line')
            self.assertFalse(draft[1].get('autofill', False))

    def test_ruby_markup_compare_counts_site_not_literal_text(self):
        missing, extra = lt.markup_differences('{ruby:漢字|かんじ}test', '{ruby:kanji|reading}test')
        self.assertEqual(missing, {})
        self.assertEqual(extra, {})


class WorkspaceInitializationTests(unittest.TestCase):
    def test_reextraction_preserves_translation_output_and_production_docs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            row = lt.make_standard_row(
                'routes', '00010', 'instruction:46', 'テスト',
                'テスト'.encode('cp932'), line=1, byte_offset=46,
            )
            engine_row = {'id': row['id'], 'game': 'routes', 'script': '00010'}
            report = {
                'rows': 1, 'characters': 3, 'source_archive_sha256': 'x',
                'script_inventory': {},
            }
            lt.initialize_workspace('routes', [row], [engine_row], report, root, batch_size=250)
            work = root / 'games' / 'routes' / 'translation' / 'work'
            lt.write_jsonl(work / 'professional-en.jsonl', [{'id': row['id'], 'professional': 'Test'}])
            lt.write_jsonl(work / 'draft-en.jsonl', [{'id': row['id'], 'machine': 'Draft'}])
            summary = json.loads((work / 'production-summary.json').read_text(encoding='utf-8'))
            summary['machine_rows'] = 1
            summary['translation_status'] = 'machine-draft-in-progress'
            (work / 'production-summary.json').write_text(json.dumps(summary), encoding='utf-8')
            (work / 'PROJECT-STATE.md').write_text('custom production state', encoding='utf-8')
            (work / 'STYLE-GUIDE.md').write_text('custom style guide', encoding='utf-8')

            lt.initialize_workspace('routes', [row], [engine_row], report, root, batch_size=250)
            self.assertEqual(lt.read_jsonl(work / 'professional-en.jsonl')[0]['professional'], 'Test')
            self.assertEqual(lt.read_jsonl(work / 'draft-en.jsonl')[0]['machine'], 'Draft')
            self.assertEqual((work / 'PROJECT-STATE.md').read_text(encoding='utf-8'), 'custom production state')
            self.assertEqual((work / 'STYLE-GUIDE.md').read_text(encoding='utf-8'), 'custom style guide')
            summary = json.loads((work / 'production-summary.json').read_text(encoding='utf-8'))
            self.assertEqual(summary['machine_rows'], 1)
            self.assertEqual(summary['translation_status'], 'machine-draft-in-progress')


class StableIdTests(unittest.TestCase):
    def test_stable_ids_are_repeatable_and_locator_sensitive(self):
        first = lt.stable_row_id('routes', '00010', 'instruction:46', 'テスト'.encode('cp932'))
        second = lt.stable_row_id('routes', '00010', 'instruction:46', 'テスト'.encode('cp932'))
        other = lt.stable_row_id('routes', '00010', 'instruction:47', 'テスト'.encode('cp932'))
        self.assertEqual(first, second)
        self.assertNotEqual(first, other)
        self.assertTrue(first.startswith('routes:00010:instruction-46:'))


if __name__ == '__main__':
    unittest.main()
