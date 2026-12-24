#!/usr/bin/env python3
import json
import sys

path = sys.argv[1]
r = json.load(open(path))
print("census:", r["visual_ops"]["census"])
print("scene census:", r["scene_event_census"])
print("events:")
for e in r["scene_events"][:30]:
    print(" ", e["sequence"], e["kind"], e["detail"][:110])
print()
for c in r["captures"]:
    print(c["label"], c["frame_sha256"][:16], c["scene_members"])
