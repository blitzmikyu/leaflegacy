#!/bin/bash
# desktop evidence validation: scripted oracle-comparison drives through
# the desktop interactive host. Two passes:
#   A. wall-clock mixer pacing (authentic interactive-lane behavior)
#   B. virtual-time mixer pacing (reproduces the headless oracle's
#      playback-consequence timeline exactly — the strongest posture)
# Both use the oracle auto-advance cadence (click one frame after each
# stop edge) with the full platform stack live underneath.
#
# WSLg note: the wayland backend is unusable on this host (the WSLg
# compositor resets client connections under real workloads — measured
# 2026-12-24); the X11 backend is the validated lane. LD_LIBRARY_PATH
# exposes the user sysroot's libxkbcommon-x11; ALSA_PLUGIN_DIR the
# PulseAudio plugin. See docs/desktop-shell.md §4.
#
# Usage: bash tools/desktop-evidence-run.sh [capture_limit] [advances]
set -e
LEAFLEGACY=/mnt/d/Devin/leaflegacy
GAME_DIR="/mnt/d/Devin/android-staging/Kotohako Staging/Routes"
FONT=/tmp/llfont/DejaVuSans.ttf
EVIDENCE=$LEAFLEGACY/evidence/desktop-shell-0001
LIMIT=${1:-64}
ADVANCES=${2:-200}

export PATH="$HOME/.cargo/bin:$PATH"
export PKG_CONFIG_PATH="$HOME/dev-sysroot/usr/lib/x86_64-linux-gnu/pkgconfig:$HOME/dev-sysroot/usr/share/pkgconfig"
export PKG_CONFIG_SYSROOT_DIR="$HOME/dev-sysroot"
export PKG_CONFIG_ALLOW_SYSTEM_LIBS=1
export RUSTFLAGS="-L $HOME/dev-sysroot/usr/lib/x86_64-linux-gnu"
export ALSA_PLUGIN_DIR="$HOME/dev-sysroot/usr/lib/x86_64-linux-gnu/alsa-lib"
export LD_LIBRARY_PATH="$HOME/dev-sysroot/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export DISPLAY="${DISPLAY:-:0}"
# Force the X11 backend: the wayland lane is broken on WSLg (see header).
unset WAYLAND_DISPLAY
unset WAYLAND_SOCKET

if [ ! -f "$FONT" ]; then
  mkdir -p /tmp/llfont
  (cd /tmp/llfont && unzip -o -j /mnt/d/Devin/kotohako/games/routes/dist/kotohako-routes-en-0.1.0-draft.zip fonts/DejaVuSans.ttf >/dev/null)
fi

mkdir -p "$EVIDENCE"
SAVE_DIR=/tmp/ll-desktop-saves
mkdir -p "$SAVE_DIR"

echo "== building leaflegacy-desktop (release) =="
cd "$LEAFLEGACY"
cargo build --release -p leaflegacy-present-desktop --bin leaflegacy-desktop 2>&1 | tail -2
cargo build --release -p leaflegacy-present --bin present-compare 2>&1 | tail -1

BIN=$LEAFLEGACY/target/release/leaflegacy-desktop
COMPARE=$LEAFLEGACY/target/release/present-compare

echo "== pass A: wall-clock mixer pacing, auto-advance $ADVANCES, audio live =="
timeout 2400 "$BIN" \
  --game-dir "$GAME_DIR" \
  --font "$FONT" \
  --save-dir "$SAVE_DIR/wall" \
  --auto-advances "$ADVANCES" \
  --capture-limit "$LIMIT" \
  --capture-dir "$EVIDENCE/captures-wall" \
  --evidence-out "$EVIDENCE/desktop-evidence-wall.json" \
  --window-w 800 --window-h 600

"$COMPARE" \
  "$LEAFLEGACY/evidence/presentation-module-0001/owned-evidence-run2.json" \
  "$EVIDENCE/desktop-evidence-wall.json" \
  --out "$EVIDENCE/comparison-wall.json" || true
grep '"verdict"' "$EVIDENCE/comparison-wall.json" 2>/dev/null || echo "wall comparison missing"

echo "== pass B: virtual-time mixer pacing, auto-advance $ADVANCES =="
timeout 2400 "$BIN" \
  --game-dir "$GAME_DIR" \
  --font "$FONT" \
  --save-dir "$SAVE_DIR/virtual" \
  --auto-advances "$ADVANCES" \
  --capture-limit "$LIMIT" \
  --capture-dir "$EVIDENCE/captures-virtual" \
  --evidence-out "$EVIDENCE/desktop-evidence-virtual.json" \
  --virtual-audio \
  --no-audio \
  --window-w 800 --window-h 600

"$COMPARE" \
  "$LEAFLEGACY/evidence/presentation-module-0001/owned-evidence-run2.json" \
  "$EVIDENCE/desktop-evidence-virtual.json" \
  --out "$EVIDENCE/comparison-virtual.json" || true
grep '"verdict"' "$EVIDENCE/comparison-virtual.json" 2>/dev/null || echo "virtual comparison missing"
echo "== done =="
