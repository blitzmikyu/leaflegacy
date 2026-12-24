#!/bin/bash
# Full visual proof rerun with the corrected semantics.
export PATH="/home/umauma/.cargo/bin:$PATH"
cd /mnt/d/Devin/leaflegacy || exit 1
cargo build --release --bin leaflegacy-comicdce-visual 2>&1 | tail -2
GD=/mnt/d/Devin/kotohako/games/comic-party-dce/game-data
EV=/mnt/d/Devin/leaflegacy/evidence/comicdce-visual-0001
FONT=/mnt/c/Windows/Fonts/msgothic.ttc
for script in EVaya001_1 mz_c0101 EVmin018 as_d0301 mz_c0601 mi_z0001 as_d1002 su_c0001; do
  OUT="$EV/boot-$script"
  mkdir -p "$OUT"
  rm -f "$OUT"/*.png
  ./target/release/leaflegacy-comicdce-visual --game-dir "$GD" --boot-script "$script" \
    --bind-event-table --out-dir "$OUT" --font "$FONT" > "$OUT/run-log.txt" 2>&1
  echo "== $script: $(tail -1 $OUT/run-log.txt)"
done
