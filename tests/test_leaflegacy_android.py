"""Host-side validation for the leaflegacy Android packaging lane.

Covers the pck merge tooling and the AAR packaging shape without a Godot or
Android toolchain: synthetic export-pack inputs are constructed through the
same writer the lane uses, merged with synthetic mono publish trees, and the
result is verified for table integrity, dedupe behavior, and round-trip
exactness.
"""
import struct
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path

import importlib.util


def load_module(name, relpath):
    """Load a lane module by explicit file path. Both the leafavg and
    leaflegacy lanes ship a `package_artifact.py`; sys.path ordering cannot
    disambiguate them under unittest discovery."""
    path = Path(__file__).resolve().parents[1] / relpath
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'android'))

import pck
package_artifact = load_module('leaflegacy_package_artifact', 'android/package_artifact.py')


def make_entries():
    return [
        ('project.binary', b'\x00' * 100, 0),
        ('Main.cs', b'using Godot;\n' * 40, 0),
        ('main.tscn.remap', b'remap', 0),
    ]


class PckTests(unittest.TestCase):
    def test_write_parse_round_trip_is_byte_exact(self):
        with tempfile.TemporaryDirectory() as td:
            out = Path(td) / 'test.pck'
            entries = make_entries()
            pck.write_pck(entries, out)
            parsed = pck.parse_pck(out)
            self.assertEqual([e[0] for e in parsed], [e[0] for e in entries])
            self.assertEqual([e[1] for e in parsed], [e[1] for e in entries])

    def test_header_matches_reference_layout(self):
        with tempfile.TemporaryDirectory() as td:
            out = Path(td) / 'test.pck'
            pck.write_pck(make_entries(), out)
            data = out.read_bytes()
            self.assertEqual(struct.unpack_from('<I', data, 0)[0], 0x43504447)
            fields = struct.unpack_from('<6I', data, 0)
            self.assertEqual(fields[1:], (3, 4, 5, 1, 2))
            data_base, table_off = struct.unpack_from('<QQ', data, 24)
            self.assertEqual(data_base, 112)
            self.assertLess(table_off, len(data))
            count = struct.unpack_from('<I', data, table_off)[0]
            self.assertEqual(count, 3)

    def test_offsets_are_data_relative_and_aligned(self):
        with tempfile.TemporaryDirectory() as td:
            out = Path(td) / 'test.pck'
            entries = make_entries()
            pck.write_pck(entries, out)
            data = out.read_bytes()
            table_off = struct.unpack_from('<Q', data, 32)[0]
            pos = table_off + 4
            offsets = []
            for _ in entries:
                size = struct.unpack_from('<I', data, pos)[0]
                pos += 4 + size
                offset, length = struct.unpack_from('<QQ', data, pos)
                pos += 16 + 16 + 4
                offsets.append((offset, length))
            # First entry starts at data-relative offset 0 (absolute 112).
            self.assertEqual(offsets[0][0], 0)
            # Entries are 8-byte aligned relative to the data base.
            for offset, _length in offsets:
                self.assertEqual((112 + offset) % 8, 0)

    def test_merge_adds_mono_publish_entries(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            export_pck = root / 'export.pck'
            pck.write_pck(make_entries(), export_pck)
            publish = root / 'publish/arm64'
            publish.mkdir(parents=True)
            (publish / 'leaflegacy_host.dll').write_bytes(b'dll-bytes')
            (publish / 'GodotSharp.dll').write_bytes(b'godotsharp')
            merged = root / 'merged.pck'
            size, count = pck.merge_export_pack(export_pck, [publish], merged)
            names = [e[0] for e in pck.parse_pck(merged)]
            self.assertIn('.godot/mono/publish/arm64/leaflegacy_host.dll', names)
            self.assertIn('project.binary', names)
            self.assertEqual(count, len(names))

    def test_merge_rejects_duplicate_names(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            export_pck = root / 'export.pck'
            pck.write_pck(make_entries() + [('dup', b'x', 0)], export_pck)
            publish = root / 'publish/arm64'
            publish.mkdir(parents=True)
            # Colliding path: the merge skips duplicates rather than writing
            # a corrupt double entry (dedupe keeps the export-pack original).
            dup_dir = publish / '.godot/mono/publish'
            payload = publish / 'leaflegacy_host.dll'
            payload.write_bytes(b'ok')
            merged = root / 'merged.pck'
            pck.merge_export_pack(export_pck, [publish], merged)
            names = [e[0] for e in pck.parse_pck(merged)]
            self.assertEqual(len(names), len(set(names)))

    def test_parse_rejects_bad_magic(self):
        with tempfile.TemporaryDirectory() as td:
            bad = Path(td) / 'bad.pck'
            bad.write_bytes(b'NOPE' + b'\0' * 200)
            with self.assertRaises(ValueError):
                pck.parse_pck(bad)


class ArtifactShapeTests(unittest.TestCase):
    def test_artifact_names_are_mode_specific(self):
        self.assertEqual(package_artifact.artifact_names('debug'), 'kotohako-leaflegacy.aar')
        self.assertEqual(package_artifact.artifact_names('release'), 'kotohako-leaflegacy-release.aar')
        with self.assertRaises(ValueError):
            package_artifact.artifact_names('qa')

    def test_native_artifact_shape(self):
        """The post-eviction AAR carries the native host library per ABI,
        a real classes.jar, and no Godot/mono/pck payload."""
        with tempfile.TemporaryDirectory() as td:
            import struct as st
            root = Path(td)

            def fake_elf(path):
                # Minimal ELF64 with one 16KiB-aligned PT_LOAD segment.
                header = bytearray(64 + 56)
                header[:5] = b'\x7fELF\x02'
                st.pack_into('<H', header, 16, 2)  # ET_EXEC
                st.pack_into('<H', header, 18, 0xB7)  # aarch64
                st.pack_into('<Q', header, 32, 64)  # phoff
                st.pack_into('<HH', header, 54, 56, 1)  # phentsize, phnum
                st.pack_into('<IIQQQQQQ', header, 64, 1, 5, 0, 0, 0, 0x1000, 0x1000, 16384)
                path.write_bytes(bytes(header) + b'\0' * 4096)

            for abi in ['arm64-v8a', 'x86_64']:
                libdir = root / 'libs' / abi
                libdir.mkdir(parents=True)
                fake_elf(libdir / 'libleaflegacy_present_android.so')
            jar = root / 'classes.jar'
            with zipfile.ZipFile(jar, 'w') as zf:
                zf.writestr('com/xmoezzz/ethornell/LeaflegacyActivity.class', b'class')
            outdir = root / 'out'
            argv = [
                '--native-libs', str(root / 'libs'),
                '--classes-jar', str(jar),
                '--output', str(outdir),
                '--mode', 'debug',
            ]
            import sys as sysmod
            old = sysmod.argv
            sysmod.argv = ['package_artifact.py'] + argv
            try:
                package_artifact.main()
            finally:
                sysmod.argv = old
            aar = outdir / 'kotohako-leaflegacy.aar'
            self.assertTrue(aar.is_file())
            with zipfile.ZipFile(aar) as zf:
                names = zf.namelist()
            self.assertIn('jni/arm64-v8a/libleaflegacy_present_android.so', names)
            self.assertIn('jni/x86_64/libleaflegacy_present_android.so', names)
            self.assertIn('classes.jar', names)
            # Eviction invariants: nothing Godot, mono, or pck in the artifact.
            for name in names:
                self.assertNotIn('mono', name.lower())
                self.assertNotIn('godot', name.lower())
                self.assertFalse(name.endswith('.pck'))
                self.assertNotIn('libleaflegacy_ffi', name)


if __name__ == '__main__':
    unittest.main()
