#!/bin/bash
# Regression gates for the D4 lane:
# 1. Full rust test suite
# 2. comicdce-probe boots reproduce (execution-level — visual_ops additive)
# 3. Routes visual proof byte-exactness is the heavier gate — check if harness exists
export PATH="/home/umauma/.cargo/bin:$PATH"
cd /mnt/d/Devin/leaflegacy || exit 1
echo "=== cargo test workspace ==="
cargo test --workspace 2>&1 | grep -E 'test result|error' | head -20
echo "=== comicdce probe reproduction ==="
GD=/mnt/d/Devin/kotohako/games/comic-party-dce/game-data
for script in EVaya001_1 mz_c0101; do
  ./target/release/leaflegacy-comicdce-probe --game-dir "$GD" --boot-script "$script" \
    --bind-event-table --out /tmp/regress-$script.json 2>/dev/null | head -4
done
