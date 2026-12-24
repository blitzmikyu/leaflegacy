#!/usr/bin/env python3
# desktop evidence analysis: compare the desktop drives against the
# headless oracle and emit the lane validation summary.
import json, os, sys

EV = "/mnt/d/Devin/leaflegacy/evidence/desktop-shell-0001"
ORACLE = "/mnt/d/Devin/leaflegacy/evidence/presentation-module-0001/owned-evidence-run2.json"

def load(path):
    with open(path) as f:
        return json.load(f)

def tuples(doc):
    return [
        (c["stop_index"], c["frame_number"], c["rgba_sha256"], c["position"])
        for c in doc.get("captures", [])
    ]

def main():
    oracle = load(ORACLE)
    ocaps = tuples(oracle)
    summary = {
        "lane": "desktop interactive host shell — Linux validation",
        "date": "2026-12-24",
        "oracle_reference": "presentation-module-0001/owned-evidence-run2.json (exact-match-validated against the Godot chain)",
        "passes": {},
    }
    overall_exact = True
    for lane in ["wall", "virtual"]:
        path = os.path.join(EV, f"desktop-evidence-{lane}.json")
        comp_path = os.path.join(EV, f"comparison-{lane}.json")
        if not os.path.exists(path):
            summary["passes"][lane] = {"status": "missing"}
            overall_exact = False
            continue
        cand = load(path)
        ccaps = tuples(cand)
        compared = min(len(ocaps), len(ccaps))
        matched = sum(1 for i in range(compared) if ocaps[i] == ccaps[i])
        first_mismatch = None
        for i in range(compared):
            if ocaps[i] != ccaps[i]:
                first_mismatch = {"index": i, "oracle": list(ocaps[i])[:2], "candidate": list(ccaps[i])[:2]}
                break
        comp = load(comp_path) if os.path.exists(comp_path) else {}
        audio_cmp = {}
        for key in ["music_starts", "music_fades", "music_stops", "se_starts", "se_stops", "se_volume_writes", "decode_failures"]:
            audio_cmp[key] = {"oracle": oracle["audio"].get(key, 0), "desktop": cand["audio"].get(key, 0)}
        summary["passes"][lane] = {
            "outcome": cand["outcome"],
            "frames_pumped": cand["frames_pumped"],
            "total_stops": cand["total_stops"],
            "captures_compared": compared,
            "captures_ordinal_exact": matched,
            "capture_count_oracle": len(ocaps),
            "capture_count_desktop": len(ccaps),
            "first_capture_mismatch": first_mismatch,
            "oracle_verdict": comp.get("verdict", "comparison-missing"),
            "audio_command_counters": audio_cmp,
            "audio_consequence_informational": {
                "loop_chains": {"oracle": oracle["audio"].get("loop_chains"), "desktop": cand["audio"].get("loop_chains")},
                "fade_completions": {"oracle": oracle["audio"].get("fade_completions"), "desktop": cand["audio"].get("fade_completions")},
            },
            "audio_output": cand.get("audio_output"),
            "members_loaded": {"oracle": len(oracle["audio"].get("members_loaded", [])), "desktop": len(cand["audio"].get("members_loaded", []))},
        }
        verdict = comp.get("verdict", "")
        if verdict not in ("exact-match", "exact-match-within-capture-coverage"):
            overall_exact = False
    summary["overall"] = "exact-match" if overall_exact else "see passes"
    out = os.path.join(EV, "validation-summary.json")
    with open(out, "w") as f:
        json.dump(summary, f, indent=2)
    print("wrote", out)
    for lane, p in summary["passes"].items():
        print(lane, "->", p.get("oracle_verdict"), p.get("captures_ordinal_exact"), "/", p.get("captures_compared"))

if __name__ == "__main__":
    main()
