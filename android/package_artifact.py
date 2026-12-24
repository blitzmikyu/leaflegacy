#!/usr/bin/env python3
"""Package the leaflegacy Godot export as the Kotohako Android library artifact.

Produces kotohako-leaflegacy.aar. Unlike the leafavg artifact this AAR is
small and self-contained:

- assets/leaflegacy/leaflegacy.pck — the combined Godot pack: --export-pack
  output plus the arm64/x86_64 mono publish payloads, consumed at runtime
  through the `--main-pack` command-line override (Godot 4.5.x Android).
- jni/<abi>/libleaflegacy_ffi.so — the Rust engine core cdylib, page-aligned
  for 16 KiB devices.
- jni/<abi>/libmonosgen-2.0.so, libmono-component-*.so, libSystem.*.so — the
  .NET/mono native runtime the C# shell needs. These rode inside the leafavg
  runtime AAR until the 2026-12-23 leafavg removal; with leaflegacy the sole
  remaining Godot consumer they belong to this artifact. They are the
  export's own intermediates (the gradle mono export produces them per ABI),
  byte-identical to what the leafavg lane shipped for the same template pin.
- classes.jar — empty placeholder; there is no Java plugin.

The Godot engine runtime itself (libgodot_android.so) still comes from the
shared godot-4.5.1-mono AAR the leafavg lane packages — the launcher APK
carries exactly one copy.
"""
import argparse
import hashlib
import io
import sys
import zipfile
from pathlib import Path
import shutil

sys.path.insert(0, str(Path(__file__).resolve().parent))
from pck import merge_export_pack, parse_pck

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


def empty_zip_bytes():
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, 'w', zipfile.ZIP_DEFLATED):
        pass
    return buffer.getvalue()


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
    parser.add_argument('--export-pack', type=Path, required=True,
                        help='godot --export-pack output for the Android preset')
    parser.add_argument('--phone-export', type=Path, required=True,
                        help='staged export tree after the arm64 gradle export')
    parser.add_argument('--x86-export', type=Path, required=True,
                        help='staged export tree after the x86_64 gradle export')
    parser.add_argument('--ffi-libs', type=Path, required=True,
                        help='cargo-ndk output directory with <abi>/libleaflegacy_ffi.so')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--mode', choices=('debug', 'release'), default='debug')
    args = parser.parse_args()
    leaf_name = artifact_names(args.mode)

    out = args.output.resolve()
    if out.exists():
        shutil.rmtree(out)
    staging = out / 'staging'
    staging.mkdir(parents=True)

    phone_publish = args.phone_export.resolve() / 'android/build/assets/.godot/mono/publish/arm64'
    x86_publish = args.x86_export.resolve() / 'android/build/assets/.godot/mono/publish/x86_64'
    for required in [phone_publish, x86_publish]:
        if not required.is_dir():
            raise SystemExit('missing mono publish tree: ' + str(required))
    for dll in ['leaflegacy_host.dll', 'GodotSharp.dll']:
        if not (phone_publish / dll).is_file():
            raise SystemExit(f'mono publish incomplete: {dll} missing for arm64')
        if not (x86_publish / dll).is_file():
            raise SystemExit(f'mono publish incomplete: {dll} missing for x86_64')

    combined = staging / 'leaflegacy.pck'
    total_bytes, entry_count = merge_export_pack(
        args.export_pack, [phone_publish, x86_publish], combined)
    # The writer round-trips through the same parser the lane tests exercise.
    if parse_pck(combined)[0][0] is None:
        raise SystemExit('combined pck failed to parse')
    print(f'combined pck: {total_bytes} bytes, {entry_count} entries')

    ffi_arm64 = args.ffi_libs / 'arm64-v8a/libleaflegacy_ffi.so'
    ffi_x86 = args.ffi_libs / 'x86_64/libleaflegacy_ffi.so'
    for ffi in [ffi_arm64, ffi_x86]:
        if not ffi.is_file():
            raise SystemExit('missing ffi library: ' + str(ffi))
        check_elf_16k(ffi)

    # The .NET/mono native runtime: the export's own per-arch intermediates.
    # Until the 2026-12-23 leafavg removal these rode inside the leafavg
    # runtime AAR; with leaflegacy the sole remaining Godot consumer they
    # belong to this artifact. Byte-identical to the leafavg-shipped copies
    # for the same Godot 4.5.1 mono template pin (verified in the removal
    # lane: all nine arm64 hashes match exactly).
    mono_native_names = [
        'libmonosgen-2.0.so',
        'libmono-component-debugger.so',
        'libmono-component-diagnostics_tracing.so',
        'libmono-component-hot_reload.so',
        'libmono-component-marshal-ilgen.so',
        'libSystem.Native.so',
        'libSystem.Globalization.Native.so',
        'libSystem.IO.Compression.Native.so',
        'libSystem.Security.Cryptography.Native.Android.so',
    ]
    configuration = 'ExportRelease' if args.mode == 'release' else 'ExportDebug'
    mono_natives = {}
    for export, arch, abi in [
            (args.phone_export, 'android-arm64', 'arm64-v8a'),
            (args.x86_export, 'android-x64', 'x86_64')]:
        temp_bin = export.resolve() / '.godot/mono/temp/bin' / configuration / arch
        for name in mono_native_names:
            candidate = temp_bin / name
            if not candidate.is_file():
                raise SystemExit(f'missing mono native runtime library: {candidate}')
            mono_natives[(abi, name)] = candidate

    leaf_aar = out / leaf_name
    with zipfile.ZipFile(leaf_aar, 'w', zipfile.ZIP_DEFLATED) as aar:
        write_zip_bytes(aar, 'R.txt', b'')
        write_zip_bytes(aar, 'AndroidManifest.xml', MANIFEST.encode('utf-8'))
        write_zip_bytes(aar, 'classes.jar', empty_zip_bytes())
        write_zip_bytes(aar, 'META-INF/com/android/build/gradle/aar-metadata.properties', AAR_METADATA.encode('utf-8'))
        write_zip_file(aar, combined, 'assets/leaflegacy/leaflegacy.pck')
        for abi, ffi in [('arm64-v8a', ffi_arm64), ('x86_64', ffi_x86)]:
            write_zip_file(aar, ffi, f'jni/{abi}/libleaflegacy_ffi.so')
        for (abi, name), candidate in sorted(mono_natives.items()):
            write_zip_file(aar, candidate, f'jni/{abi}/{name}')

    sums = []
    for file in sorted(p for p in out.rglob('*') if p.is_file() and 'staging' not in p.parts):
        digest = hashlib.sha256(file.read_bytes()).hexdigest()
        sums.append(digest + '  ' + file.relative_to(out).as_posix())
    (out / 'leaflegacy-producer-SHA256SUMS').write_text('\n'.join(sums) + '\n', encoding='utf-8')
    shutil.rmtree(staging)
    print(leaf_aar)


if __name__ == '__main__':
    main()
