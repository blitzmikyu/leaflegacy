import base64
import json
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'tools'))

import leaflegacy_pack as lp

PNG_1X1 = base64.b64decode(
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='
)


def write_jsonl(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('w', encoding='utf-8', newline='\n') as fp:
        for row in rows:
            row = {key: value for key, value in row.items() if value != ''}
            fp.write(json.dumps(row, ensure_ascii=False) + '\n')


class LeafLegacyPackTests(unittest.TestCase):
    def make_workspace(self, root, *, machine='The school bell rings.{keywait}{br}It rings again.'):
        work = root / 'games' / 'routes' / 'translation' / 'work'
        work.mkdir(parents=True, exist_ok=True)
        data = root / 'games' / 'routes' / 'game-data'
        data.mkdir(parents=True, exist_ok=True)
        (data / 'SDT.PAK').write_bytes(b'dummy-archive')
        merged = [
            {
                'id': 'routes:00010:instruction-46:abc123',
                'game': 'routes', 'script': '00010', 'locator': 'instruction:46',
                'source': '　キーンコーンカーンコーン{keywait}{br}　もう一度',
                'machine': machine,
                'status': 'machine-draft' if machine else 'untranslated',
                'notes': 'kind:message', 'line_start': 1, 'line_end': 1, 'byte_offset': 46,
            },
            {
                'id': 'routes:00010:instruction-90:def456',
                'game': 'routes', 'script': '00010', 'locator': 'instruction:90',
                'source': '　未翻訳{keywait}',
                'status': 'untranslated',
                'notes': 'kind:message', 'line_start': 2, 'line_end': 2, 'byte_offset': 90,
            },
        ]
        engine = [
            {
                'id': merged[0]['id'], 'game': 'routes', 'script': '00010', 'kind': 'message',
                'locator': 'instruction:46', 'raw_text': 'secret raw text', 'source': merged[0]['source'],
                'raw_hex': '00',
                'engine': {
                    'archive': 'SDT.PAK', 'member': '00010.SDT', 'container': 'sdt',
                    'instruction_offset': 46, 'opcode': 184, 'opcode_name': 'ESC_SETMESSAGE2',
                    'string_index': 0, 'params': [{'type': 'ESC_STR2', 'value': 'secret'}],
                },
            },
            {
                'id': merged[1]['id'], 'game': 'routes', 'script': '00010', 'kind': 'message',
                'locator': 'instruction:90', 'raw_text': 'secret raw text', 'source': merged[1]['source'],
                'raw_hex': '00',
                'engine': {
                    'archive': 'SDT.PAK', 'member': '00010.SDT', 'container': 'sdt',
                    'instruction_offset': 90, 'opcode': 184, 'opcode_name': 'ESC_SETMESSAGE2',
                    'string_index': 0, 'params': [],
                },
            },
        ]
        source_rows = []
        for row in merged:
            source_row = dict(row)
            source_row.pop('machine', None)
            source_row.pop('status', None)
            source_rows.append(source_row)
        if machine:
            merged[0]['target'] = machine
        draft_rows = [{'id': merged[0]['id'], 'machine': machine}] if machine else []
        write_jsonl(work / 'source-ja.jsonl', source_rows)
        write_jsonl(work / 'draft-en.jsonl', draft_rows)
        write_jsonl(work / 'professional-en.jsonl', [])
        write_jsonl(work / 'merged-en.jsonl', merged)
        write_jsonl(work / 'engine-rows.jsonl', engine)
        (work / 'extraction-report.json').write_text(json.dumps({
            'source_archive_sha256': lp.sha256_file(data / 'SDT.PAK'),
            'rows': 2,
        }), encoding='utf-8')
        return work

    def refresh_merged(self, work):
        source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
        draft_rows = lp.read_jsonl(work / 'draft-en.jsonl')
        professional_rows = lp.read_jsonl(work / 'professional-en.jsonl')
        merged = [
            {key: value for key, value in row.items() if value != ''}
            for row in lp.merge_rows(source_rows, draft_rows, professional_rows)
        ]
        write_jsonl(work / 'merged-en.jsonl', merged)

    def make_images(self, root):
        images = root / 'images-input'
        images.mkdir()
        (images / 'edit.png').write_bytes(PNG_1X1)
        write_jsonl(images / 'index.jsonl', [{
            'key': {'archive': 'GRP.PAK', 'member': 'SYS/test.bmp', 'frame': 0},
            'file': 'edit.png',
        }])
        return images

    def build_fixture(self, root, **kwargs):
        images = self.make_images(root) if kwargs.pop('with_images', True) else None
        fonts = root / 'fonts-input'
        fonts.mkdir(exist_ok=True)
        (fonts / 'overlay.ttf').write_bytes(b'ttcf')
        reports = root / 'reports-input'
        reports.mkdir(exist_ok=True)
        (reports / 'qa.json').write_text('{"ok":true}\n', encoding='utf-8')
        return lp.build_pack(
            'routes', root, root / 'out.zip', version='0.2.0', date='2026-12-20',
            images=images, fonts=fonts, reports=reports, **kwargs,
        )

    def test_build_and_validate_overlay_pack_roundtrip(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            result = self.build_fixture(root)
            self.assertTrue(result['validation_ok'], result)
            self.assertEqual(result['rows'], 1)
            self.assertEqual(result['omitted_untranslated_rows'], 1)
            with zipfile.ZipFile(root / 'out.zip') as archive:
                manifest = json.loads(archive.read('pack.json').decode('utf-8'))
                text_lines = [json.loads(line) for line in archive.read('text/en.jsonl').decode('utf-8').splitlines()]
                image_lines = [json.loads(line) for line in archive.read('images/index.jsonl').decode('utf-8').splitlines()]
                names = set(archive.namelist())
            self.assertEqual(manifest['format'], 'kotohako-language-pack')
            self.assertEqual(manifest['engine'], 'leaf-legacy')
            self.assertEqual(manifest['profile'], 'kcap-routes')
            self.assertEqual(manifest['license'], 'CC BY-SA 4.0')
            self.assertEqual(manifest['payload']['text'], 'text/en.jsonl')
            self.assertIn('fonts/overlay.ttf', names)
            self.assertIn('reports/qa.json', names)
            self.assertEqual(text_lines[0]['format'], lp.TEXT_FORMAT)
            row = text_lines[1]
            self.assertEqual(row['id'], 'routes:00010:instruction-46:abc123')
            self.assertEqual(row['target'], 'The school bell rings.{keywait}{br}It rings again.')
            self.assertNotIn('source', row)
            self.assertNotIn('raw_text', row)
            self.assertNotIn('raw_hex', row)
            self.assertEqual(row['key']['archive'], 'SDT.PAK')
            self.assertEqual(row['key']['member'], '00010.SDT')
            self.assertEqual(row['key']['instruction_offset'], 46)
            self.assertNotIn('params', row['key'])
            self.assertEqual(image_lines[0]['format'], lp.IMAGE_INDEX_FORMAT)
            self.assertEqual(image_lines[1]['file'], 'images/edit.png')
            self.assertEqual((image_lines[1]['width'], image_lines[1]['height']), (1, 1))
            validation = lp.validate_pack(root / 'out.zip')
            self.assertTrue(validation['ok'], validation)
            self.assertEqual(validation['rows'], 1)

    def test_builder_rejects_stale_merged_workspace(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            work = root / 'games/routes/translation/work'
            row_id = lp.read_jsonl(work / 'merged-en.jsonl')[0]['id']
            write_jsonl(work / 'professional-en.jsonl', [{'id': row_id, 'professional': 'Human override.'}])
            with self.assertRaisesRegex(ValueError, 'merged-en.jsonl is stale'):
                self.build_fixture(root, with_images=False)

    def test_builder_rejects_source_identical_target(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            source = '　同じ{keywait}'
            self.make_workspace(root, machine=source)
            # The fixture source and target differ by default; make them identical.
            work = root / 'games/routes/translation/work'
            source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
            draft_rows = lp.read_jsonl(work / 'draft-en.jsonl')
            source_rows[0]['source'] = source
            draft_rows[0]['machine'] = source
            write_jsonl(work / 'source-ja.jsonl', source_rows)
            write_jsonl(work / 'draft-en.jsonl', draft_rows)
            self.refresh_merged(work)
            with self.assertRaisesRegex(ValueError, 'byte-identical'):
                self.build_fixture(root, with_images=False)

    def test_builder_omits_ascii_identical_noop_rows(self):
        # ASCII-only byte-identical rows (pure control tokens, ASCII-already
        # system/debug text) are correct-as-identical overlay no-ops: the
        # builder omits them from the payload and counts them in the stats.
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            work = root / 'games/routes/translation/work'
            source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
            draft_rows = lp.read_jsonl(work / 'draft-en.jsonl')
            engine_rows = lp.read_jsonl(work / 'engine-rows.jsonl')
            # Turn the untranslated second row into a pure control-token row
            # whose machine translation is correct-as-identical.
            control_source = '{keywait}{br}'
            source_rows[1]['source'] = control_source
            engine_rows[1]['source'] = control_source
            draft_rows.append({'id': source_rows[1]['id'], 'machine': control_source})
            write_jsonl(work / 'source-ja.jsonl', source_rows)
            write_jsonl(work / 'engine-rows.jsonl', engine_rows)
            write_jsonl(work / 'draft-en.jsonl', draft_rows)
            self.refresh_merged(work)
            result = self.build_fixture(root, with_images=False)
            self.assertTrue(result['validation_ok'], result)
            self.assertEqual(result['rows'], 1)
            self.assertEqual(result['omitted_identical_noop_rows'], 1)
            self.assertEqual(result['omitted_untranslated_rows'], 0)
            with zipfile.ZipFile(root / 'out.zip') as archive:
                manifest = json.loads(archive.read('pack.json').decode('utf-8'))
                text_lines = [json.loads(line) for line in archive.read('text/en.jsonl').decode('utf-8').splitlines()]
            self.assertEqual(manifest['leaf_legacy']['omitted_identical_noop_rows'], 1)
            row_ids = [row['id'] for row in text_lines[1:]]
            self.assertNotIn(source_rows[1]['id'], row_ids)

    def test_builder_omits_ascii_system_debug_identical_rows(self):
        # ASCII-already system text: the correct translation of e.g. english
        # debug console output is the text itself.
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            work = root / 'games/routes/translation/work'
            source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
            draft_rows = lp.read_jsonl(work / 'draft-en.jsonl')
            engine_rows = lp.read_jsonl(work / 'engine-rows.jsonl')
            debug_source = '{tag:S10}>analyse abort{/tag}'
            source_rows[1]['source'] = debug_source
            engine_rows[1]['source'] = debug_source
            draft_rows.append({'id': source_rows[1]['id'], 'machine': debug_source})
            write_jsonl(work / 'source-ja.jsonl', source_rows)
            write_jsonl(work / 'engine-rows.jsonl', engine_rows)
            write_jsonl(work / 'draft-en.jsonl', draft_rows)
            self.refresh_merged(work)
            result = self.build_fixture(root, with_images=False)
            self.assertTrue(result['validation_ok'], result)
            self.assertEqual(result['omitted_identical_noop_rows'], 1)
            self.assertEqual(result['rows'], 1)

    def test_builder_still_rejects_nonascii_identical_echo(self):
        # A byte-identical row whose source carries any non-ASCII content is a
        # translation echo failure, even if the translatable payload is small.
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            work = root / 'games/routes/translation/work'
            source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
            draft_rows = lp.read_jsonl(work / 'draft-en.jsonl')
            engine_rows = lp.read_jsonl(work / 'engine-rows.jsonl')
            jp_source = '{keywait}は'
            source_rows[1]['source'] = jp_source
            engine_rows[1]['source'] = jp_source
            draft_rows.append({'id': source_rows[1]['id'], 'machine': jp_source})
            write_jsonl(work / 'source-ja.jsonl', source_rows)
            write_jsonl(work / 'engine-rows.jsonl', engine_rows)
            write_jsonl(work / 'draft-en.jsonl', draft_rows)
            self.refresh_merged(work)
            with self.assertRaisesRegex(ValueError, 'echoes untranslated content'):
                self.build_fixture(root, with_images=False)

    def test_builder_rejects_unknown_markup_token(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root, machine='Bad token.{unknown}')
            with self.assertRaisesRegex(ValueError, 'unsupported markup token'):
                self.build_fixture(root, with_images=False)

    def test_empty_pack_requires_explicit_opt_in_and_validates(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root, machine='')
            with self.assertRaisesRegex(ValueError, 'no translated rows'):
                self.build_fixture(root, with_images=False)
            result = lp.build_pack(
                'routes', root, root / 'empty.zip', version='0.1.0', date='2026-12-20',
                allow_empty=True,
            )
            self.assertTrue(result['validation_ok'], result)
            validation = lp.validate_pack(root / 'empty.zip')
            self.assertTrue(validation['ok'], validation)
            self.assertEqual(validation['rows'], 0)

    def test_license_field_defaults_and_overrides(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            self.build_fixture(root)
            with zipfile.ZipFile(root / 'out.zip') as archive:
                manifest = json.loads(archive.read('pack.json').decode('utf-8'))
            self.assertEqual(manifest['license'], 'CC BY-SA 4.0')
            validation = lp.validate_pack(root / 'out.zip')
            self.assertTrue(validation['ok'], validation)

        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            self.build_fixture(root, license_expression='CC BY 4.0')
            with zipfile.ZipFile(root / 'out.zip') as archive:
                manifest = json.loads(archive.read('pack.json').decode('utf-8'))
            self.assertEqual(manifest['license'], 'CC BY 4.0')

        # advisory field: validation accepts absent/unknown expressions but
        # rejects malformed shapes (non-string or oversized).
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            lp.build_pack(
                'routes', root, root / 'out.zip', version='0.2.0', date='2026-12-20',
            )
            extracted = root / 'extracted'
            extracted.mkdir()
            with zipfile.ZipFile(root / 'out.zip') as archive:
                archive.extractall(extracted)
            manifest_path = extracted / 'pack.json'
            manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
            manifest['license'] = 42
            lp.json_dump(manifest_path, manifest)
            validation = lp.validate_pack(extracted)
            self.assertFalse(validation['ok'], validation)
            self.assertTrue(any('license' in error for error in validation['errors']),
                            validation['errors'])
            manifest['license'] = 'x' * 121
            lp.json_dump(manifest_path, manifest)
            validation = lp.validate_pack(extracted)
            self.assertFalse(validation['ok'], validation)
            del manifest['license']
            lp.json_dump(manifest_path, manifest)
            validation = lp.validate_pack(extracted)
            self.assertTrue(validation['ok'], validation)

    def make_title_images(self, root, member='op0001.bmp'):
        images = root / 'title-images-input'
        images.mkdir(exist_ok=True)
        (images / 'title-edit.png').write_bytes(PNG_1X1)
        write_jsonl(images / 'index.jsonl', [{
            'key': {'archive': 'GRP.PAK', 'member': member, 'frame': 0},
            'file': 'title-edit.png',
        }])
        return images

    def test_builder_rejects_title_identity_image_overlays_by_default(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            images = self.make_title_images(root)
            with self.assertRaisesRegex(ValueError, 'title/boot/logo'):
                lp.build_pack(
                    'routes', root, root / 'out.zip', version='0.2.0', date='2026-12-20',
                    images=images,
                )

    def test_builder_accepts_title_images_with_explicit_opt_in(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            images = self.make_title_images(root)
            result = lp.build_pack(
                'routes', root, root / 'out.zip', version='0.2.0', date='2026-12-20',
                images=images, allow_title_images=True,
            )
            self.assertTrue(result['validation_ok'], result)
            with zipfile.ZipFile(root / 'out.zip') as archive:
                manifest = json.loads(archive.read('pack.json').decode('utf-8'))
            self.assertTrue(manifest['allow-title-images'])
            validation = lp.validate_pack(root / 'out.zip')
            self.assertTrue(validation['ok'], validation)

    def test_validator_rejects_smuggled_title_overlay_without_manifest_opt_in(self):
        # A hand-modified pack that drops the opt-in flag while keeping the
        # title overlay must fail validation even though the builder made it.
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            images = self.make_title_images(root)
            lp.build_pack(
                'routes', root, root / 'out.zip', version='0.2.0', date='2026-12-20',
                images=images, allow_title_images=True,
            )
            extracted = root / 'extracted'
            extracted.mkdir()
            with zipfile.ZipFile(root / 'out.zip') as archive:
                archive.extractall(extracted)
            manifest_path = extracted / 'pack.json'
            manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
            manifest['allow-title-images'] = False
            lp.json_dump(manifest_path, manifest)
            validation = lp.validate_pack(extracted)
            self.assertFalse(validation['ok'], validation)
            self.assertTrue(any('title/boot/logo' in error for error in validation['errors']),
                            validation['errors'])

    def test_title_identity_member_matching_covers_inventory_categories(self):
        # routes: op* opening strips are identity art; sys* chrome is not.
        self.assertTrue(lp.is_title_identity_member('routes', 'GRP.PAK', 'op0001.bmp'))
        self.assertTrue(lp.is_title_identity_member('routes', 'grp.pak', 'OP0303.BMP'))
        self.assertFalse(lp.is_title_identity_member('routes', 'GRP.PAK', 'sys0102.bmp'))
        self.assertFalse(lp.is_title_identity_member('routes', 'GRP.PAK', 'bak0101.bmp'))
        # toheart: title*, op_name, leaf.
        self.assertTrue(lp.is_title_identity_member('toheart-renewal', 'GRP.PAK', 'title00.lf2'))
        self.assertTrue(lp.is_title_identity_member('toheart-renewal', 'GRP.PAK', 'op_name.lf2'))
        self.assertTrue(lp.is_title_identity_member('toheart-renewal', 'GRP.PAK', 'leaf.lfg'))
        self.assertFalse(lp.is_title_identity_member('toheart-renewal', 'GRP.PAK', 'cmon01.lf2'))
        # comic party 1999: leaf member + whole leaflogo.pak archive.
        self.assertTrue(lp.is_title_identity_member('comic-party-1999', 'opening.pak', 'leaf.grp'))
        self.assertTrue(lp.is_title_identity_member('comic-party-1999', 'leaflogo.pak', 'logo01.grp'))
        self.assertFalse(lp.is_title_identity_member('comic-party-1999', 'frame.pak', 'message01.grp'))
        # comic party DCE: title + ti_*.
        self.assertTrue(lp.is_title_identity_member('comic-party-dce', 'frame.ar1', 'title.cz10'))
        self.assertTrue(lp.is_title_identity_member('comic-party-dce', 'frame.ar1', 'ti_logo.cz10'))
        self.assertFalse(lp.is_title_identity_member('comic-party-dce', 'frame.ar1', 'typemoji.cz10'))
        # unknown games have no coverage.
        self.assertFalse(lp.is_title_identity_member('unknown-game', 'x', 'title.bmp'))

    def mutate_extracted_text(self, root, mutator):
        extracted = root / 'extracted'
        extracted.mkdir()
        with zipfile.ZipFile(root / 'out.zip') as archive:
            archive.extractall(extracted)
        text_path = extracted / 'text/en.jsonl'
        rows = lp.read_jsonl(text_path)
        mutator(rows)
        write_jsonl(text_path, rows)
        manifest_path = extracted / 'pack.json'
        manifest = json.loads(manifest_path.read_text(encoding='utf-8'))
        for item in manifest['files']:
            if item['path'] == 'text/en.jsonl':
                item['size'] = text_path.stat().st_size
                item['sha256'] = lp.sha256_file(text_path)
        lp.json_dump(manifest_path, manifest)
        return extracted

    def test_validator_rejects_forbidden_original_text_field(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            self.build_fixture(root)
            extracted = self.mutate_extracted_text(root, lambda rows: rows[1].__setitem__('source', '原日文'))
            validation = lp.validate_pack(extracted)
            self.assertFalse(validation['ok'])
            self.assertTrue(any('forbidden original-text field' in error for error in validation['errors']), validation)

    def test_validator_requires_profile_engine_key_fields(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            self.build_fixture(root)
            extracted = self.mutate_extracted_text(root, lambda rows: rows[1]['key'].pop('instruction_offset'))
            validation = lp.validate_pack(extracted)
            self.assertFalse(validation['ok'])
            self.assertTrue(any('key.instruction_offset' in error for error in validation['errors']), validation)

    def test_vp8l_lossless_dimensions_are_read(self):
        width, height = 300, 200
        bits = (width - 1) | ((height - 1) << 14)
        payload = b'\x2f' + bits.to_bytes(4, 'little')
        chunk = b'VP8L' + len(payload).to_bytes(4, 'little') + payload
        riff_size = 4 + len(chunk)
        data = b'RIFF' + riff_size.to_bytes(4, 'little') + b'WEBP' + chunk
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / 'lossless.webp'
            path.write_bytes(data)
            self.assertEqual(lp.image_dimensions(path), (width, height))

    def test_builder_rejects_merged_engine_metadata_mismatch(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            work = root / 'games/routes/translation/work'
            source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
            source_rows[0]['locator'] = 'instruction:47'
            write_jsonl(work / 'source-ja.jsonl', source_rows)
            self.refresh_merged(work)
            with self.assertRaisesRegex(ValueError, 'merged/engine locator mismatch'):
                self.build_fixture(root, with_images=False)

    def test_builder_rejects_duplicate_engine_overlay_keys(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            work = root / 'games/routes/translation/work'
            engine_path = work / 'engine-rows.jsonl'
            source_rows = lp.read_jsonl(work / 'source-ja.jsonl')
            draft_rows = lp.read_jsonl(work / 'draft-en.jsonl')
            engine = lp.read_jsonl(engine_path)
            source_rows[1]['locator'] = source_rows[0]['locator']
            draft_rows.append({'id': source_rows[1]['id'], 'machine': 'Second translated row.'})
            engine[1]['locator'] = engine[0]['locator']
            engine[1]['engine']['instruction_offset'] = engine[0]['engine']['instruction_offset']
            write_jsonl(work / 'source-ja.jsonl', source_rows)
            write_jsonl(work / 'draft-en.jsonl', draft_rows)
            write_jsonl(engine_path, engine)
            self.refresh_merged(work)
            with self.assertRaisesRegex(ValueError, 'duplicate engine overlay key'):
                self.build_fixture(root, with_images=False)

    def test_builder_rejects_missing_or_stale_source_archive_copy(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            archive = root / 'games/routes/game-data/SDT.PAK'
            correct = archive.read_bytes()
            archive.write_bytes(correct + b'x')
            with self.assertRaisesRegex(ValueError, 'copied source archive hash differs'):
                self.build_fixture(root, with_images=False)
            archive.unlink()
            with self.assertRaisesRegex(ValueError, 'copied source archive is missing'):
                self.build_fixture(root, with_images=False)

    def test_validator_rejects_duplicate_engine_overlay_keys(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self.make_workspace(root)
            self.build_fixture(root)
            def duplicate_key(rows):
                rows.append(dict(rows[1]))
                rows[-1]['id'] = rows[1]['id'] + '-copy'
            extracted = self.mutate_extracted_text(root, duplicate_key)
            validation = lp.validate_pack(extracted)
            self.assertFalse(validation['ok'])
            self.assertTrue(any('duplicates engine overlay key' in error for error in validation['errors']), validation)

    def test_validator_rejects_zip_slip_and_duplicate_paths(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            slip = root / 'slip.zip'
            with zipfile.ZipFile(slip, 'w') as archive:
                archive.writestr('../evil.txt', 'x')
            validation = lp.validate_pack(slip)
            self.assertFalse(validation['ok'])
            self.assertTrue(any('unsafe component' in error for error in validation['errors']), validation)

            duplicate = root / 'duplicate.zip'
            with zipfile.ZipFile(duplicate, 'w') as archive:
                archive.writestr('text/en.jsonl', 'x')
                archive.writestr('text/en.jsonl', 'x')
            validation = lp.validate_pack(duplicate)
            self.assertFalse(validation['ok'])
            self.assertTrue(any('duplicate member path' in error for error in validation['errors']), validation)

    @staticmethod
    def comic99_engine_row(tail, row_index=3, row_offset=118):
        return {
            'id': 'comic99-row', 'game': 'comic-party-1999', 'script': 'asa',
            'kind': 'message', 'locator': 'row:3', 'raw_text': 'secret',
            'source': 'source text',
            'engine': {
                'archive': 'event.pak', 'member': 'ASA.MES', 'container': 'mes',
                'row_index': row_index, 'row_offset': row_offset,
                'voice_file': 'asa05001.wav' if len(tail) > 1 else '',
                'tail_hex': tail.hex(),
            },
        }

    def test_comic99_key_preserves_voice_tail_byte_exact(self):
        # C8 voice-tail preservation (production-wave runbook post-production
        # note): substitution rebuilds must reconstruct rows as translated-text
        # + original-voice-bytes, so the translation-invariant tail rides the
        # overlay key byte-exact.
        voice = b'asa05001.wav\x00'
        key = lp.compact_engine_key(
            'comic-party-1999', {'id': 'comic99-row'},
            self.comic99_engine_row(voice))
        self.assertEqual(key.get('voice_tail_hex'), voice.hex())
        self.assertEqual(bytes.fromhex(key['voice_tail_hex']), voice)
        unvoiced = lp.compact_engine_key(
            'comic-party-1999', {'id': 'comic99-row'},
            self.comic99_engine_row(b'\x00'))
        self.assertEqual(unvoiced.get('voice_tail_hex'), '00')

    def test_comic99_key_rejects_missing_or_malformed_voice_tail(self):
        row = self.comic99_engine_row(b'asa05001.wav\x00')
        del row['engine']['tail_hex']
        with self.assertRaises(ValueError):
            lp.compact_engine_key('comic-party-1999', {'id': 'comic99-row'}, row)
        row = self.comic99_engine_row(b'asa05001.wav')  # no NUL terminator
        with self.assertRaises(ValueError):
            lp.compact_engine_key('comic-party-1999', {'id': 'comic99-row'}, row)

    def test_comic99_overlay_rows_carry_voice_tail_into_payload(self):
        merged = [{
            'id': 'comic99-row', 'script': 'asa', 'locator': 'row:3',
            'source': 'source text', 'machine': 'Translated text',
        }]
        engine = {'comic99-row': self.comic99_engine_row(b'asa05001.wav\x00')}
        rows, stats = lp.build_overlay_rows('comic-party-1999', merged, engine)
        self.assertEqual(len(rows), 1, stats)
        self.assertEqual(rows[0]['key'].get('voice_tail_hex'), b'asa05001.wav\x00'.hex())


if __name__ == '__main__':
    unittest.main()
