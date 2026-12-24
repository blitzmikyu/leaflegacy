#!/usr/bin/env python3
"""Aggregate the corpus-wide visual coverage statistics: resolution success
rates per op family across all corpus boots."""
import json
import os
import collections

base = "/mnt/d/Devin/leaflegacy/evidence/comicdce-visual-0001/corpus"
boots = sorted(os.listdir(base))
print(f"{len(boots)} corpus boots")
total_events = collections.Counter()
outcomes = collections.Counter()
captures_total = 0
missing = collections.Counter()
loaded = collections.Counter()
per_boot = []
for boot in boots:
    report_path = os.path.join(base, boot, "comicdce-visual-report.json")
    if not os.path.exists(report_path):
        continue
    r = json.load(open(report_path))
    outcomes[r["boot"]["outcome"]] += 1
    captures_total += len(r["captures"])
    for e in r["scene_events"]:
        kind = e["kind"]
        total_events[kind] += 1
        if kind.endswith("missing"):
            missing[kind] += 1
        if kind in ("background", "event-cel", "pose-load", "background-fill"):
            loaded[kind] += 1
    per_boot.append((boot, r["boot"]["outcome"], r["visual_ops"]["total"], len(r["captures"])))

print("outcomes:", dict(outcomes))
print("total captures:", captures_total)
print()
print("scene event census:")
for k, v in total_events.most_common():
    print(f"  {k}: {v}")
print()
print("resolution success (loaded) vs missing:")
for k in sorted(set(list(loaded) + [m for m in missing])):
    pass
for kind in ("background", "event-cel", "pose-load", "background-fill"):
    miss_kind = {"background": "background-missing", "event-cel": "event-cel-missing", "pose-load": "pose-missing"}.get(kind)
    ok = loaded.get(kind, 0)
    miss = missing.get(miss_kind, 0) if miss_kind else 0
    print(f"  {kind}: {ok} loaded / {miss} missing")
print()
print("per-boot summary:")
for boot, outcome, ops, caps in per_boot:
    print(f"  {boot}: {outcome} ops={ops} captures={caps}")
