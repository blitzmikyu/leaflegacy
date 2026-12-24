#!/usr/bin/env bash
# Build the Kotohako leaf-legacy Android artifacts (AAR lane).
#
# Produces kotohako-leaflegacy.aar: the NATIVE presentation host —
# libleaflegacy_present_android.so plus the activity classes — replacing
# the retired Godot 4.5.1 mono shell. The Godot eviction: no
# libgodot_android.so, no mono runtime, no leaflegacy.pck. The launcher
# contract is unchanged (same LeaflegacyActivity class name, same
# command_line_params argument surface), so the series-side launcher
# integration patches carry only the class-body replacement.
#
# Required tools/environment:
#   ANDROID_HOME     Android SDK with platform 35+ and build-tools
#   ANDROID_NDK_HOME Android NDK (r28+)
#   JAVA_HOME        JDK 17
#   LEAFLEGACY_TREE  leaflegacy engine repository checkout (default: this repo)
#
# Optional:
#   WORK_ROOT        writable build directory (default: $HOME/leaflegacy-build/repro)
#   OUTPUT           artifact output directory (default: $WORK_ROOT/dist)
#   LEAFLEGACY_MODE  debug or release (default: debug)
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

: "${ANDROID_HOME:?set ANDROID_HOME}"
: "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
: "${JAVA_HOME:?set JAVA_HOME}"

[[ -f $PATCHED/crates/leaflegacy-present-android/src/lib.rs ]] || { echo "missing leaflegacy tree: $PATCHED" >&2; exit 1; }

mkdir -p "$WORK_ROOT" "$OUTPUT"

# --- Step 1: cross-build the Rust native host cdylib for both ABIs ----------
LINK_FLAGS='-C link-arg=-Wl,-z,max-page-size=16384 -C link-arg=-Wl,-z,common-page-size=16384 -C link-arg=-Wl,-z,relro -C link-arg=-Wl,-z,now -C link-arg=-Wl,--no-undefined'
export CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS="$LINK_FLAGS"
export CARGO_TARGET_X86_64_LINUX_ANDROID_RUSTFLAGS="$LINK_FLAGS"
export CARGO_TARGET_DIR="$WORK_ROOT/cargo-target"

rm -rf "$WORK_ROOT/jniLibs"
(cd "$PATCHED" && cargo ndk -t arm64-v8a -t x86_64 -P 26 -o "$WORK_ROOT/jniLibs" \
  build -p leaflegacy-present-android --release --locked)
for abi in arm64-v8a x86_64; do
  test -f "$WORK_ROOT/jniLibs/$abi/libleaflegacy_present_android.so"
done
# Strip unneeded symbols: the artifact ships in the AAR as-is (nothing
# downstream strips AAR jni payloads), so the strip is the lane's own duty.
LLVM_STRIP="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip"
[[ -x $LLVM_STRIP ]] || { echo "llvm-strip missing: $LLVM_STRIP" >&2; exit 1; }
for abi in arm64-v8a x86_64; do
  "$LLVM_STRIP" --strip-unneeded "$WORK_ROOT/jniLibs/$abi/libleaflegacy_present_android.so"
done

# --- Step 2: compile the activity classes -----------------------------------
# The two Java sources are the launcher-package classes (package
# com.xmoezzz.ethornell): LeaflegacyActivity (lifecycle/surface/input)
# and LeaflegacyNative (the JNI surface). They compile against android.jar
# with no other dependencies — zero androidx, zero Godot.
CLASSES=$WORK_ROOT/classes
rm -rf "$CLASSES"
mkdir -p "$CLASSES"
ANDROID_JAR=$(ls "$ANDROID_HOME"/platforms/android-*/android.jar | sort -V | tail -1)
[[ -f $ANDROID_JAR ]] || { echo "android.jar not found under $ANDROID_HOME/platforms" >&2; exit 1; }
"$JAVA_HOME/bin/javac" -source 17 -target 17 -nowarn \
  -cp "$ANDROID_JAR" \
  -d "$CLASSES" \
  "$SCRIPT_DIR/native/LeaflegacyNative.java" \
  "$SCRIPT_DIR/native/LeaflegacyActivity.java"

# --- Step 3: dex the classes into the AAR classes.jar payload ---------------
# AARs carry classes.jar with .class entries; AGP desugars/dexes during the
# consuming build. Plain jar packaging is correct here — no d8 step needed
# for a library artifact.
CLASSES_JAR=$WORK_ROOT/classes.jar
rm -f "$CLASSES_JAR"
(cd "$CLASSES" && "$JAVA_HOME/bin/jar" --create --file "$CLASSES_JAR" \
  com/xmoezzz/ethornell/LeaflegacyNative.class \
  com/xmoezzz/ethornell/LeaflegacyActivity.class \
  com/xmoezzz/ethornell/LeaflegacyActivity\$1.class \
  com/xmoezzz/ethornell/LeaflegacyActivity\$2.class 2>/dev/null || \
  (cd "$CLASSES" && "$JAVA_HOME/bin/jar" --create --file "$CLASSES_JAR" com))

# --- Step 4: assemble the AAR plus license payload ----------------------------
python3 "$SCRIPT_DIR/package_artifact.py" \
  --native-libs "$WORK_ROOT/jniLibs" \
  --classes-jar "$CLASSES_JAR" \
  --repo-root "$REPO_ROOT" \
  --mode "$MODE" \
  --output "$OUTPUT"

(cd "$OUTPUT" && sha256sum --check leaflegacy-producer-SHA256SUMS)
printf 'leaf-legacy Android artifacts ready: %s\n' "$OUTPUT"
