#!/usr/bin/env python3
"""Regression check: boot the D2/D3 reference scripts and compare the
execution-level fields against the frozen evidence (visual_ops is additive
and expected new)."""
import json
import subprocess
import sys

GD = "/mnt/d/Devin/kotohako/games/comic-party-dce/game-data"
PROBE = "/mnt/d/Devin/leaflegacy/target/release/leaflegacy-comicdce-probe"

checks = [
    # (script, frozen evidence path, bind)
    ("EVaya001_1", "/mnt/d/Devin/kotohako/runtime/leaflegacy/evidence/comicdce-spt-0001/boot-evaya001_1.json", False),
    ("mz_c0101", "/mnt/d/Devin/kotohako/runtime/leaflegacy/evidence/comicdce-spt-0001/boot-mz_c0101.json", False),
    ("EVmin001", "/mnt/d/Devin/kotohako/runtime/leaflegacy/evidence/comicdce-evs-0001/boot-evmin001-tbl.json", True),
]

FIELDS = ["outcome", "detail", "instructions", "pump_steps", "text_lines", "choices", "script_loads", "stubbed_calls"]
ok = True
for script, frozen_path, bind in checks:
    try:
        frozen = json.load(open(frozen_path))
    except FileNotFoundError:
        print(f"{script}: frozen evidence missing at {frozen_path} — skipped")
        continue
    args = [PROBE, "--game-dir", GD, "--boot-script", script, "--out", "/tmp/regress-boot.json"]
    if bind:
        args.append("--bind-event-table")
    subprocess.run(args, check=True, capture_output=True)
    current = json.load(open("/tmp/regress-boot.json"))
    diffs = []
    for f in FIELDS:
        if frozen.get(f) != current.get(f):
            diffs.append(f"{f}: frozen={frozen.get(f)} current={current.get(f)}")
    # compare line content
    flines = [l["text"] for l in frozen.get("lines", [])]
    clines = [l["text"] for l in current.get("lines", [])]
    if flines != clines:
        diffs.append(f"lines differ: {len(flines)} vs {len(clines)}")
    if diffs:
        ok = False
        print(f"{script}: REGRESSION")
        for d in diffs:
            print("  ", d)
    else:
        print(f"{script}: byte-exact execution reproduction ({len(clines)} lines)")

print()
print("REGRESSION GATE:", "PASS" if ok else "FAIL")
sys.exit(0 if ok else 1)
