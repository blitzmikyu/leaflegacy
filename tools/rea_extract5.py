#!/usr/bin/env python3
"""Extract pseudocode for the DCE display functions into files."""
import json
import os

path = "/mnt/d/Devin/kotohako/runtime/leaflegacy/evidence/comicdce-spt-0001/rea-evidence-bundle.zip"
data = json.load(open(path))
outdir = "/mnt/d/tmp/dce-rea"
os.makedirs(outdir, exist_ok=True)

written = {}
for rec in data["records"]:
    if rec.get("operation") not in ("batch_decompile", "decompile"):
        continue
    norm = rec.get("normalized_result") or {}
    items = norm.get("items") if isinstance(norm, dict) else None
    if not items:
        continue
    for it in items:
        proc = it.get("procedure") or {}
        name = proc.get("name") or "?"
        pseudo = it.get("pseudocode") or ""
        if name.startswith("FUN_004") and len(pseudo) > len(written.get(name, "")):
            written[name] = pseudo

for name, pseudo in sorted(written.items()):
    fname = os.path.join(outdir, name + ".c")
    with open(fname, "w") as fh:
        fh.write(pseudo)
    print(f"{name}: {len(pseudo)} chars -> {fname}")
