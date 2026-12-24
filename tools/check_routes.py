#!/usr/bin/env python3
import json
import os

p = "/mnt/d/Devin/kotohako/runtime/leaflegacy/evidence/comicdce-evs-0001/routes-visual-proof-regression.json"
if os.path.exists(p):
    d = json.load(open(p))
    print(json.dumps(d, indent=1)[:1200])
else:
    print("missing")
