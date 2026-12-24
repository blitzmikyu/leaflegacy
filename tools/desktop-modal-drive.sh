#!/bin/bash
# modal-drive validation: exercises the interactive modalities through
# the scripted line protocol — backlog, quicksave/load roundtrip,
# read-skip toggle, named captures. Evidence for the modality surface
# beyond plain advance.
set -e
LEAFLEGACY=/mnt/d/Devin/leaflegacy
GAME_DIR="/mnt/d/Devin/android-staging/Kotohako Staging/Routes"
EVIDENCE=$LEAFLEGACY/evidence/desktop-shell-0001

export ALSA_PLUGIN_DIR="$HOME/dev-sysroot/usr/lib/x86_64-linux-gnu/alsa-lib"
export LD_LIBRARY_PATH="$HOME/dev-sysroot/usr/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export DISPLAY="${DISPLAY:-:0}"
unset WAYLAND_DISPLAY
unset WAYLAND_SOCKET

mkdir -p "$EVIDENCE" /tmp/ll-desktop-saves/modal
cd "$LEAFLEGACY"
echo "== modal drive =="
timeout 1200 ./target/release/leaflegacy-desktop \
  --game-dir "$GAME_DIR" \
  --font /tmp/llfont/DejaVuSans.ttf \
  --save-dir /tmp/ll-desktop-saves/modal \
  --script "$EVIDENCE/modal-drive.script" \
  --capture-limit 64 \
  --capture-dir "$EVIDENCE/captures-modal" \
  --evidence-out "$EVIDENCE/desktop-evidence-modal.json" \
  --window-w 800 --window-h 600

echo "== outcome =="
ls -la "$EVIDENCE/desktop-evidence-modal.json" "$EVIDENCE/captures-modal" 2>&1 | head -8
echo "== save files written (quicksave roundtrip evidence) =="
ls -la /tmp/ll-desktop-saves/modal/ 2>&1 | head -8
