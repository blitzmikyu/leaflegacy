#!/bin/bash
# Corpus-wide visual coverage scan: boot a representative spread of scripts,
# collect resolution statistics. This is the corpus-level evidence for the
# composition semantics — what fraction of emitted visual ops resolve to
# real members.
export PATH="/home/umauma/.cargo/bin:$PATH"
cd /mnt/d/Devin/leaflegacy || exit 1
GD=/mnt/d/Devin/kotohako/games/comic-party-dce/game-data
EV=/mnt/d/Devin/leaflegacy/evidence/comicdce-visual-0001/corpus
mkdir -p "$EV"
FONT=/mnt/c/Windows/Fonts/msgothic.ttc

# Representative spread: heroine scene scripts across the corpus families.
SCRIPTS="EVaya001_1 EVmin001 EVmin009 EVmin018 EVmin021 mz_c0101 mz_c0201 mz_c0601 mz_d0101 as_d0301 as_d1002 as_z0001 mi_z0001 su_c0001 ch_p0002 ex_f0001 mz_t0901 re_z0001 yu_z0001 ei_z0001 ik_z0001"
for script in $SCRIPTS; do
  OUT="$EV/$script"
  mkdir -p "$OUT"
  timeout 120 ./target/release/leaflegacy-comicdce-visual --game-dir "$GD" --boot-script "$script" \
    --bind-event-table --out-dir "$OUT" --font "$FONT" --capture-limit 6 > "$OUT/run-log.txt" 2>&1
  echo "$script: $(tail -1 $OUT/run-log.txt | head -c 150)"
done
