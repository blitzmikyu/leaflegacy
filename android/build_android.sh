#!/usr/bin/env bash
# Build the Kotohako leaf-legacy Android artifacts (AAR lane).
#
# Produces kotohako-leaflegacy.aar: the Godot 4.5.1 mono export of
# host/godot repackaged as an Android library. The
# architecture is the `--main-pack` coexistence model documented in
# README.md: one combined leaflegacy.pck carries project data plus the
# arm64/x86_64 mono publish payloads; the launcher activity stages it
# app-privately and boots it through the Godot command-line override,
# leaving the APK-default leafavg project.binary untouched.
#
# Required tools/environment:
#   GODOT            Godot 4.5.1 mono Linux editor binary
#   DOTNET_ROOT      directory containing the .NET 9 dotnet executable
#   GODOT_TEMPLATES  directory containing android_source.zip and version.txt
#   ANDROID_HOME     Android SDK with platform 35 and build-tools 35.0.0
#   ANDROID_NDK_HOME Android NDK 28.1.13356709
#   JAVA_HOME        JDK 17
#   LEAFLEGACY_TREE  leaflegacy engine repository checkout (default: this repo)
#
# Optional:
#   WORK_ROOT        writable build directory (default: $HOME/leaflegacy-build/repro)
#   OUTPUT           artifact output directory (default: $WORK_ROOT/dist)
#   LEAFLEGACY_MODE  debug or release (default: debug); --release also selects release
set -euo pipefail

SCRIPT_DIR=$(cd "$(dirname "$0")" && pwd)
REPO_ROOT=$(cd "$SCRIPT_DIR/.." && pwd)
PATCHED=${LEAFLEGACY_TREE:-$REPO_ROOT}
WORK_ROOT=${WORK_ROOT:-$HOME/leaflegacy-build/repro}
OUTPUT=${OUTPUT:-$WORK_ROOT/dist}
MODE=${LEAFLEGACY_MODE:-debug}
while [[ $# -gt 0 ]]; do
  case $1 in
    --debug) MODE=debug ;;
    --release) MODE=release ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
[[ $MODE == debug || $MODE == release ]] || { echo "LEAFLEGACY_MODE must be debug or release" >&2; exit 2; }

: "${GODOT:?set GODOT to the Godot 4.5.1 mono editor binary}"
: "${DOTNET_ROOT:?set DOTNET_ROOT to the .NET SDK installation directory}"
: "${GODOT_TEMPLATES:?set GODOT_TEMPLATES to the export-template directory}"
: "${ANDROID_HOME:?set ANDROID_HOME}"
: "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
: "${JAVA_HOME:?set JAVA_HOME}"

[[ -f $PATCHED/crates/leaflegacy-ffi/src/lib.rs ]] || { echo "missing leaflegacy tree: $PATCHED" >&2; exit 1; }
[[ -f $GODOT_TEMPLATES/android_source.zip ]] || { echo "missing android_source.zip" >&2; exit 1; }

mkdir -p "$WORK_ROOT" "$OUTPUT"

# --- Step 1: cross-build the Rust cdylib for both ABIs -----------------------
LINK_FLAGS='-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384 -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,--no-undefined'
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="$LINK_FLAGS"
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="$LINK_FLAGS"
export CARGO_TARGET_DIR="$WORK_ROOT/cargo-target"

rm -rf "$WORK_ROOT/jniLibs"
(cd "$PATCHED" && cargo ndk -t arm64-v8a -t x86_64 -P 26 -o "$WORK_ROOT/jniLibs" \
  build -p leaflegacy-ffi --release --locked)
for abi in arm64-v8a x86_64; do
  test -f "$WORK_ROOT/jniLibs/$abi/libleaflegacy_ffi.so"
done

# --- Step 2: stage the export project ----------------------------------------
HOST_PROJECT=$REPO_ROOT/host/godot
PROJECT_SRC=$SCRIPT_DIR/project
stage_project() {
  local destination=$1
  rm -rf "$destination"
  mkdir -p "$destination"
  cp "$HOST_PROJECT"/*.cs "$destination/"
  cp "$HOST_PROJECT"/*.cs.uid "$destination/" 2>/dev/null || true
  cp "$HOST_PROJECT/main.tscn" "$HOST_PROJECT/leaflegacy_host.csproj" \
     "$HOST_PROJECT/leaflegacy_host.sln" "$destination/"
  cp "$PROJECT_SRC/project.godot" "$PROJECT_SRC/export_presets.cfg" "$destination/"
}

EXPORT_TREE=$WORK_ROOT/export-phone
stage_project "$EXPORT_TREE"

# --- Step 3: gradle exports (mono publish) + the pack export -----------------
# The gradle export both validates the APK shape and produces the mono
# publish trees; --export-pack produces the project pack skeleton the mono
# payload merges into.
python3 "$SCRIPT_DIR/export_android.py" \
  --project "$EXPORT_TREE" \
  --godot "$GODOT" --java "$JAVA_HOME" --sdk "$ANDROID_HOME" \
  --templates "$GODOT_TEMPLATES" --state "$WORK_ROOT/state-phone" \
  --dotnet "$DOTNET_ROOT" \
  ${MODE:+--$MODE} \
  --pack-output "$WORK_ROOT/out/leaflegacy-export.pck" \
  --output "$WORK_ROOT/out/leaflegacy-phone.apk"

EXPORT_TREE_X86=$WORK_ROOT/export-x86
stage_project "$EXPORT_TREE_X86"
python3 "$SCRIPT_DIR/export_android.py" \
  --project "$EXPORT_TREE_X86" \
  --godot "$GODOT" --java "$JAVA_HOME" --sdk "$ANDROID_HOME" \
  --templates "$GODOT_TEMPLATES" --state "$WORK_ROOT/state-x86" \
  --dotnet "$DOTNET_ROOT" --emulator \
  ${MODE:+--$MODE} \
  --output "$WORK_ROOT/out/leaflegacy-x86.apk"

# --- Step 4: combine the pack and repackage into the engine AAR --------------
python3 "$SCRIPT_DIR/package_artifact.py" \
  --export-pack "$WORK_ROOT/out/leaflegacy-export.pck" \
  --phone-export "$EXPORT_TREE" \
  --x86-export "$EXPORT_TREE_X86" \
  --ffi-libs "$WORK_ROOT/jniLibs" \
  --mode "$MODE" \
  --output "$OUTPUT"

(cd "$OUTPUT" && sha256sum --check leaflegacy-producer-SHA256SUMS)
printf 'leaf-legacy Android artifacts ready: %s\n' "$OUTPUT"
