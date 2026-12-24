#!/usr/bin/env python3
"""Trim the D4 evidence tree per the retention policy: keep the representative
captures (2 per boot) + all JSON evidence; record the full hash chain in a
manifest; delete redundant PNGs."""
import json
import os
import hashlib

base = "/mnt/d/Devin/leaflegacy/evidence/comicdce-visual-0001"
manifest = {}

for boot_dir in sorted(os.listdir(base)):
    path = os.path.join(base, boot_dir)
    if not os.path.isdir(path):
        continue
    if boot_dir == "corpus":
        # corpus: keep 1 capture per boot max
        for script in sorted(os.listdir(path)):
            spath = os.path.join(path, script)
            if not os.path.isdir(spath):
                continue
            pngs = sorted(f for f in os.listdir(spath) if f.endswith(".png"))
            keep = set(pngs[:1]) if pngs else set()
            hashes = {}
            for png in pngs:
                data = open(os.path.join(spath, png), "rb").read()
                hashes[png] = hashlib.sha256(data).hexdigest()
                if png not in keep:
                    os.remove(os.path.join(spath, png))
            manifest[f"corpus/{script}"] = hashes
        continue
    pngs = sorted(f for f in os.listdir(path) if f.endswith(".png"))
    keep = set(pngs[:2]) if pngs else set()
    hashes = {}
    for png in pngs:
        data = open(os.path.join(path, png), "rb").read()
        hashes[png] = hashlib.sha256(data).hexdigest()
        if png not in keep:
            os.remove(os.path.join(path, png))
    manifest[boot_dir] = hashes

out = os.path.join(base, "capture-hash-manifest.json")
json.dump(manifest, open(out, "w"), indent=2)
print("manifest written:", out)
# report new size
total = 0
for root, dirs, files in os.walk(base):
    for f in files:
        total += os.path.getsize(os.path.join(root, f))
print(f"evidence tree size now: {total/1024/1024:.1f} MB")
