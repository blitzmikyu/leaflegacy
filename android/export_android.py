#!/usr/bin/env python3
"""Prepare the pinned Godot 4.5.1 mono Gradle template in a leaflegacy export
project and export an Android APK. Derived from the pinned WA2 upstream's
tools/build_android.py, reduced to the leaflegacy host: no Java plugin, no
media native libraries, no game assets, and ELF/payload verification aimed at
the libleaflegacy_ffi + mono payload."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import zipfile

VERSION = '4.5.1.stable.mono'
ANDROID_ARCHITECTURES = {
    'x86_64': ('x86_64', 2, 62),
    'arm64-v8a': ('arm64', 2, 183),
    'armeabi-v7a': ('arm32', 1, 40),
}
PHONE_ABIS = ('arm64-v8a',)


def prepare(source, state, project):
    if source.with_name('version.txt').read_text(encoding='ascii').strip() != VERSION:
        raise RuntimeError(f'Use the Godot {VERSION} export templates.')
    android = project / 'android'
    gradle = android / 'build'
    marker = android / '.build_version'
    if gradle.exists() and (not marker.is_file() or marker.read_text().strip() != VERSION):
        raise RuntimeError('Move the existing android/build directory aside before installing the pinned Gradle template.')
    if not gradle.is_dir():
        gradle.mkdir(parents=True)
        with zipfile.ZipFile(source) as template:
            template.extractall(gradle)
        marker.write_text(VERSION + '\n', encoding='ascii')
        if os.name != 'nt':
            (gradle / 'gradlew').chmod(0o755)
    (android / '.gdignore').touch()
    templates = state / ('Godot' if os.name == 'nt' else 'godot') / 'export_templates' / VERSION
    templates.mkdir(parents=True, exist_ok=True)
    for name in ('android_source.zip', 'android_debug.apk', 'android_release.apk', 'version.txt'):
        original = source.with_name(name)
        destination = templates / name
        if original.is_file() and (not destination.is_file() or original.stat().st_size != destination.stat().st_size):
            shutil.copy2(original, destination)


def check_elf_alignment(name, data, elf_class, machine):
    if data[:6] != b'\x7fELF' + bytes((elf_class, 1)) or struct.unpack_from('<H', data, 18)[0] != machine:
        raise RuntimeError(f'Unexpected ELF class or machine in {name}.')
    if elf_class == 2:
        offset, _, _, _, size, count = struct.unpack_from('<QQIHHH', data, 32)
        program_header, minimum = '<IIQQQQQQ', 16384
    else:
        offset = struct.unpack_from('<I', data, 28)[0]
        size, count = struct.unpack_from('<HH', data, 42)
        program_header, minimum = '<IIIIIIII', 4096
    for index in range(count):
        kind, *_, alignment = struct.unpack_from(program_header, data, offset + index * size)
        if kind == 1 and alignment < minimum:
            raise RuntimeError(f'ELF segment is smaller than {minimum // 1024} KB aligned: {name}')


def verify_apk(apk, abis, sdk, *, release=False):
    with zipfile.ZipFile(apk) as archive:
        names = set(archive.namelist())
        libraries = [name for name in sorted(names) if name.startswith('lib/') and name.endswith('.so')]
        if {name.split('/')[1] for name in libraries} != set(abis):
            raise RuntimeError(f'Expected native libraries for {", ".join(abis)}.')
        for name in libraries:
            _, elf_class, machine = ANDROID_ARCHITECTURES[name.split('/')[1]]
            check_elf_alignment(name, archive.read(name), elf_class, machine)
    for abi in abis:
        arch, _, _ = ANDROID_ARCHITECTURES[abi]
        prefix = f'lib/{abi}/'
        required = {f'{prefix}libgodot_android.so', f'{prefix}libmonosgen-2.0.so'}
        if missing := required - names:
            raise RuntimeError('The APK is missing native libraries:\n' + '\n'.join(sorted(missing)))
        managed = f'assets/.godot/mono/publish/{arch}/leaflegacy_host.dll'
        if managed not in names and not any(name.startswith(prefix + 'lib_assemblies') for name in names):
            raise RuntimeError(f'The APK is missing the managed payload for {abi}.')
    if any(Path(name).suffix.lower() in {'.pak', '.sav', '.keystore'} for name in names):
        raise RuntimeError('The APK includes a game archive, save or signing asset.')
    suffix = '.exe' if os.name == 'nt' else ''
    tools = sdk / 'build-tools/35.0.0'
    subprocess.run([str(tools / f'zipalign{suffix}'), '-c', '-P', '16', '4', str(apk)], check=True)
    return True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--project', type=Path, required=True, help='Staged leaflegacy export project tree')
    parser.add_argument('--godot', type=Path, required=True)
    parser.add_argument('--java', type=Path, required=True)
    parser.add_argument('--sdk', type=Path, required=True)
    parser.add_argument('--templates', type=Path, required=True)
    parser.add_argument('--state', type=Path, required=True)
    parser.add_argument('--dotnet', type=Path, required=True)
    parser.add_argument('--emulator', action='store_true')
    parser.add_argument('--release', action='store_true')
    parser.add_argument('--debug', action='store_true')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--pack-output', type=Path,
                        help='also export the project pack skeleton here via --export-pack')
    parser.add_argument('--prepare-only', action='store_true')
    args = parser.parse_args()
    project = args.project.resolve()
    source = args.templates.resolve() / 'android_source.zip'
    sdk = args.sdk.resolve()
    java = args.java.resolve()
    state = args.state.resolve()
    dotnet = args.dotnet.resolve()
    prepare(source, state, project)
    if args.prepare_only:
        return
    if args.release:
        for name in ('PATH', 'USER', 'PASSWORD'):
            if not os.environ.get(f'GODOT_ANDROID_KEYSTORE_RELEASE_{name}'):
                parser.error('Release builds require the signing identity in the GODOT_ANDROID_KEYSTORE_RELEASE_* environment variables.')
    abis = ('x86_64',) if args.emulator else PHONE_ABIS
    mode = 'release' if args.release else 'debug'
    env = os.environ.copy()
    settings = state / 'Godot'
    if os.name == 'nt':
        env['APPDATA'] = str(state)
    else:
        env['XDG_CONFIG_HOME'] = str(state)
        env['XDG_DATA_HOME'] = str(state)
        settings = state / 'godot'
    env.update(JAVA_HOME=str(java), ANDROID_HOME=str(sdk), ANDROID_SDK_ROOT=str(sdk), DOTNET_ROOT=str(dotnet),
               PATH=str(dotnet) + os.pathsep + env.get('PATH', ''), DOTNET_CLI_TELEMETRY_OPTOUT='1')
    (settings / 'editor_settings-4.5.tres').write_text(
        '[gd_resource type="EditorSettings" format=3]\n\n[resource]\n'
        f'export/android/android_sdk_path = {json.dumps(sdk.as_posix())}\n'
        f'export/android/java_sdk_path = {json.dumps(java.as_posix())}\n', encoding='utf-8')
    godot = args.godot.resolve()
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run([str(godot), '--headless', '--editor', '--import'], cwd=project, env=env, check=True)
    preset = 'Android Emulator' if args.emulator else 'Android'
    pending = output.with_name(output.stem + '.pending.apk')
    pending.unlink(missing_ok=True)
    try:
        subprocess.run([str(godot), '--headless', f'--export-{mode}', preset, str(pending)], cwd=project, env=env, check=True)
        verify_apk(pending, abis, sdk, release=args.release)
        pending.replace(output)
    finally:
        pending.unlink(missing_ok=True)
    if args.pack_output:
        pack_output = args.pack_output.resolve()
        pack_output.parent.mkdir(parents=True, exist_ok=True)
        pack_pending = pack_output.with_suffix('.pending.pck')
        pack_pending.unlink(missing_ok=True)
        try:
            subprocess.run([str(godot), '--headless', '--export-pack', preset, str(pack_pending)],
                           cwd=project, env=env, check=True)
            pack_pending.replace(pack_output)
        finally:
            pack_pending.unlink(missing_ok=True)
        print(pack_output)
    print(output)


if __name__ == '__main__':
    main()
