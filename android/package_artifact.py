#!/usr/bin/env python3
"""Package the leaflegacy native presentation host as the Kotohako Android
library artifact.

Produces kotohako-leaflegacy.aar — the post-Godot-eviction shape:

- jni/<abi>/libleaflegacy_present_android.so — the native host cdylib:
  the engine core + owned presentation module + ANativeWindow presenter +
  AAudio output + input translation, all in one Rust artifact. Page-aligned
  for 16 KiB devices.
- classes.jar — the two launcher-package activity classes
  (LeaflegacyActivity + LeaflegacyNative), compiled against android.jar
  with zero androidx/Godot dependencies.
- assets/leaflegacy/NotoSansCJK-LICENSE.txt — license notice for the
  system-font fallback the host consumes at runtime (the font itself is
  NOT bundled: Android ships it in /system/fonts; the notice documents
  the runtime dependency honestly).

What is deliberately absent versus the pre-eviction artifact:
  leaflegacy.pck (56.6 MB), libmonosgen + libSystem.* mono natives (~9.5
  MB per ABI), and libgodot_android.so (157.6 MB, which the leafavg lane
  produced) — the entire Godot/mono shell is gone.
"""
import argparse
import hashlib
import io
import sys
import zipfile
from pathlib import Path
import shutil

AAR_METADATA = """aarFormatVersion=1.0
aarMetadataVersion=1.0
minCompileSdk=1
minCompileSdkExtension=0
minAndroidGradlePluginVersion=1.0.0
coreLibraryDesugaringEnabled=false
"""
MANIFEST = """<?xml version=\"1.0\" encoding=\"utf-8\"?>
<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\" package=\"io.github.blitzmikyu.kotohako.leaflegacy\" />
"""

ZIP_TIMESTAMP = (1980, 1, 1, 0, 0, 0)


def artifact_names(mode):
    if mode == 'debug':
        return 'kotohako-leaflegacy.aar'
    if mode == 'release':
        return 'kotohako-leaflegacy-release.aar'
    raise ValueError('unsupported leaflegacy artifact mode: ' + mode)


def deterministic_zip_info(name):
    info = zipfile.ZipInfo(name, ZIP_TIMESTAMP)
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3
    info.external_attr = 0o100644 << 16
    return info


def write_zip_bytes(zf, name, data):
    zf.writestr(deterministic_zip_info(name), data)


def write_zip_file(zf, path, name):
    with Path(path).open('rb') as source, zf.open(deterministic_zip_info(name), 'w') as target:
        shutil.copyfileobj(source, target, 1024 * 1024)


def check_elf_16k(path):
    import struct
    data = Path(path).read_bytes()
    if data[:5] != b'\x7fELF\x02':
        raise SystemExit(f'not an ELF64: {path}')
    phoff, = struct.unpack_from('<Q', data, 32)
    phentsize, phnum = struct.unpack_from('<HH', data, 54)
    worst = None
    for i in range(phnum):
        p_type, p_flags, p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_align = \
            struct.unpack_from('<IIQQQQQQ', data, phoff + i * phentsize)
        if p_type == 1:
            worst = p_align if worst is None else min(worst, p_align)
    if worst is None or worst < 16384:
        raise SystemExit(f'ELF is not 16 KiB page aligned: {path}')


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--native-libs', type=Path, required=True,
                        help='cargo-ndk output directory with <abi>/libleaflegacy_present_android.so')
    parser.add_argument('--classes-jar', type=Path, required=True,
                        help='jar with the compiled activity classes')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--repo-root', type=Path, default=None,
                        help='leaflegacy repository root for the license payload')
    parser.add_argument('--mode', choices=('debug', 'release'), default='debug')
    args = parser.parse_args()
    leaf_name = artifact_names(args.mode)

    out = args.output.resolve()
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)

    host_arm64 = args.native_libs / 'arm64-v8a/libleaflegacy_present_android.so'
    host_x86 = args.native_libs / 'x86_64/libleaflegacy_present_android.so'
    for lib in [host_arm64, host_x86]:
        if not lib.is_file():
            raise SystemExit('missing native host library: ' + str(lib))
        check_elf_16k(lib)
    if not args.classes_jar.is_file():
        raise SystemExit('missing classes jar: ' + str(args.classes_jar))

    leaf_aar = out / leaf_name
    with zipfile.ZipFile(leaf_aar, 'w', zipfile.ZIP_DEFLATED) as aar:
        write_zip_bytes(aar, 'R.txt', b'')
        write_zip_bytes(aar, 'AndroidManifest.xml', MANIFEST.encode('utf-8'))
        write_zip_file(aar, args.classes_jar, 'classes.jar')
        write_zip_bytes(aar, 'META-INF/com/android/build/gradle/aar-metadata.properties', AAR_METADATA.encode('utf-8'))
        for abi, lib in [('arm64-v8a', host_arm64), ('x86_64', host_x86)]:
            write_zip_file(aar, lib, f'jni/{abi}/libleaflegacy_present_android.so')

    # License payload: MPL-2.0 §3.2 executable-form notice. The leaflegacy
    # repository is its own upstream, so its LICENSE is authoritative.
    if args.repo_root is not None:
        license_root = out / 'licenses/leaflegacy'
        license_root.mkdir(parents=True, exist_ok=True)
        repo_license = args.repo_root / 'LICENSE'
        if 'Mozilla Public License' not in repo_license.read_text(encoding='utf-8', errors='replace')[:400]:
            raise SystemExit('repo LICENSE is not the expected MPL-2.0 text')
        shutil.copy2(repo_license, license_root / 'MPL-2.0.txt')
        (license_root / 'upstream-source.txt').write_text(
            'leaflegacy (MPL-2.0): https://github.com/blitzmikyu/leaflegacy\n'
            'Complete corresponding source: the pinned repository revision recorded in\n'
            'artifact.json, distributed with this binary\'s source artifact.\n',
            encoding='ascii',
        )
        (license_root / 'THIRD-PARTY-NOTICES.txt').write_text(
            'The native presentation host statically links Rust crate dependencies.\n'
            'The significant attribution obligations:\n'
            '\n'
            '- lewton (MIT/Apache-2.0): pure-Rust Ogg Vorbis decoder used for game audio.\n'
            '- image (MIT/Apache-2.0): PNG decode for the headless evidence lane.\n'
            '- jni/ndk/ndk-sys/android_logger (MIT/Apache-2.0): Android platform bindings.\n'
            '- encoding_rs (Apache-2.0/MIT): CP932 text decoding.\n'
            '- flate2 (MIT/Apache-2.0): zlib/deflate for archive containers.\n'
            '- ab_glyph (Apache-2.0): fallback font rasterization.\n'
            '\n'
            'Full crate provenance is mechanical: Cargo.lock in the pinned source\n'
            'revision names every dependency exactly.\n',
            encoding='ascii',
        )

    sums = []
    for file in sorted(p for p in out.rglob('*') if p.is_file() and 'staging' not in p.parts):
        digest = hashlib.sha256(file.read_bytes()).hexdigest()
        sums.append(digest + '  ' + file.relative_to(out).as_posix())
    (out / 'leaflegacy-producer-SHA256SUMS').write_text('\n'.join(sums) + '\n', encoding='utf-8')
    print(leaf_aar)


if __name__ == '__main__':
    main()
