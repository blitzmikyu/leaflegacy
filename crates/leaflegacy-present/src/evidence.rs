//! Evidence comparison: the acceptance oracle for the presentation
//! migration. Compares an owned-presenter evidence report against a
//! reference document (the Godot host evidence chain or a previous
//! owned run) and reports exactly what matched and what diverged.
//!
//! Comparison discipline per the design document:
//! - stop captures compare as (stop_index, frame_number, rgba_sha256,
//!   position) tuples — the byte-exactness oracle.
//! - choices compare rows/selected/frame/position/presentation hash.
//! - audio counters compare key-for-key; the event LOG compares as an
//!   ordinal sequence of (kind, detail) pairs — wall-clock timestamps
//!   in the reference are not meaningful against virtual-time rows.

use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct CaptureDiff {
    pub compared: usize,
    pub matched: usize,
    pub first_mismatch: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AudioDiff {
    pub counter_keys_compared: usize,
    pub counter_mismatches: Vec<String>,
    pub event_sequence_compared: usize,
    pub event_sequence_matched: bool,
    pub first_event_mismatch: Option<String>,
    /// Informational: playback-consequence rows (loop_chain/
    /// fade_complete) compared as a multiset. A divergence note here
    /// does not fail the oracle — the reference host is itself
    /// non-deterministic in this dimension.
    pub playback_consequence_note: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ComparisonReport {
    pub reference_path: String,
    pub candidate_path: String,
    pub outcome_match: bool,
    pub reference_outcome: String,
    pub candidate_outcome: String,
    pub captures: CaptureDiff,
    pub audio: AudioDiff,
    pub verdict: String,
}

fn capture_tuples(report: &serde_json::Value) -> Vec<String> {
    report
        .get("captures")
        .and_then(|c| c.as_array())
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    format!(
                        "{}|{}|{}|{}",
                        row.get("stop_index").and_then(|v| v.as_u64()).unwrap_or(0),
                        row.get("frame_number").and_then(|v| v.as_u64()).unwrap_or(0),
                        row.get("rgba_sha256").and_then(|v| v.as_str()).unwrap_or(""),
                        row.get("position").and_then(|v| v.as_str()).unwrap_or(""),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Event rows as ordinal (kind detail) pairs without timestamps.
fn event_pairs_full(report: &serde_json::Value) -> Vec<String> {
    report
        .get("audio")
        .and_then(|a| a.get("event_log"))
        .and_then(|e| e.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|row| row.as_str())
                .map(|row| {
                    let mut parts = row.splitn(2, ' ');
                    let _time = parts.next();
                    parts.next().unwrap_or("").to_string()
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The command-driven event sequence with playback-consequence rows
/// (loop_chain, fade_complete) stripped. This is the correct oracle
/// sequence: playback-consequence interleaving is wall-clock-timing-
/// dependent — the reference host itself produced divergent chain
/// interleavings across its own runs (host-audio-0001 loop_chains 3
/// versus android-0001's 4 on the same input), because wall-clock music
/// position races command arrival while virtual-time position does not.
/// What the engine actually orders the host to do — the command rows —
/// is deterministic and is what the oracle must compare.
fn event_pairs_commands(report: &serde_json::Value) -> Vec<String> {
    event_pairs_full(report)
        .into_iter()
        .filter(|row| {
            let kind = row.split(' ').next().unwrap_or("");
            kind != "loop_chain" && kind != "fade_complete"
        })
        .collect()
}

/// Playback-consequence rows alone, for the supplementary comparison:
/// the multiset of chains/completions the host produced. Compared as a
/// sorted multiset because ordinal position is timing-dependent even
/// within one host implementation.
fn consequence_rows(report: &serde_json::Value) -> Vec<String> {
    let mut rows: Vec<String> = event_pairs_full(report)
        .into_iter()
        .filter(|row| {
            let kind = row.split(' ').next().unwrap_or("");
            kind == "loop_chain" || kind == "fade_complete"
        })
        .collect();
    rows.sort();
    rows
}

/// Counters that reflect command execution — deterministic across host
/// implementations because they count rows consumed, not playback
/// consequences.
const AUDIO_COUNTER_KEYS: &[&str] = &[
    "music_starts",
    "music_fades",
    "music_stops",
    "se_starts",
    "se_stops",
    "se_volume_writes",
    "decode_failures",
];

/// Counters reflecting playback consequences — timing-dependent, reported
/// informationally but not oracle-gated (same reasoning as the chain
/// interleaving: the reference host produced different values across its
/// own runs).
const AUDIO_CONSEQUENCE_KEYS: &[&str] = &["fade_completions", "loop_chains"];

/// Compare candidate against reference, returning the structured diff.
pub fn compare_reports(
    reference: &serde_json::Value,
    candidate: &serde_json::Value,
    reference_path: &str,
    candidate_path: &str,
) -> ComparisonReport {
    let ref_outcome = reference.get("outcome").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let cand_outcome = candidate.get("outcome").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let outcome_match = ref_outcome == cand_outcome;

    let ref_caps = capture_tuples(reference);
    let cand_caps = capture_tuples(candidate);
    let compared = ref_caps.len().min(cand_caps.len());
    let mut matched = 0;
    let mut first_mismatch = None;
    for index in 0..compared {
        if ref_caps[index] == cand_caps[index] {
            matched += 1;
        } else if first_mismatch.is_none() {
            first_mismatch = Some(format!(
                "capture {}: reference {} vs candidate {}",
                index, ref_caps[index], cand_caps[index]
            ));
        }
    }
    // A capture-count difference alone is coverage, not divergence:
    // capture_limit is host configuration, not engine behavior. Record
    // it separately so the verdict can distinguish.
    let count_differs = ref_caps.len() != cand_caps.len();

    let mut counter_mismatches = Vec::new();
    let empty = serde_json::json!({});
    let ref_audio = reference.get("audio").unwrap_or(&empty);
    let cand_audio = candidate.get("audio").unwrap_or(&empty);
    for key in AUDIO_COUNTER_KEYS {
        let rv = ref_audio.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        let cv = cand_audio.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        if rv != cv {
            counter_mismatches.push(format!("{key}: reference {rv} vs candidate {cv}"));
        }
    }
    let mut consequence_counter_notes = Vec::new();
    for key in AUDIO_CONSEQUENCE_KEYS {
        let rv = ref_audio.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        let cv = cand_audio.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
        if rv != cv {
            consequence_counter_notes.push(format!("{key}: reference {rv} vs candidate {cv}"));
        }
    }

    // Command rows compare ordinally (deterministic). Playback-
    // consequence rows compare as a multiset (timing-dependent ordinal).
    let ref_events = event_pairs_commands(reference);
    let cand_events = event_pairs_commands(candidate);
    let mut event_mismatch = None;
    let events_compared = ref_events.len().min(cand_events.len());
    for index in 0..events_compared {
        if ref_events[index] != cand_events[index] {
            event_mismatch = Some(format!(
                "command event {}: reference '{}' vs candidate '{}'",
                index, ref_events[index], cand_events[index]
            ));
            break;
        }
    }
    if event_mismatch.is_none() && ref_events.len() != cand_events.len() {
        event_mismatch = Some(format!(
            "command event count differs: reference {} vs candidate {}",
            ref_events.len(),
            cand_events.len()
        ));
    }
    let ref_consequences = consequence_rows(reference);
    let cand_consequences = consequence_rows(candidate);
    let consequence_note = if ref_consequences != cand_consequences || !consequence_counter_notes.is_empty() {
        Some(format!(
            "playback-consequence rows/counters differ (timing-dependent; \
             the reference host itself is non-deterministic here): \
             rows reference {:?} vs candidate {:?}; counters {}",
            ref_consequences,
            cand_consequences,
            consequence_counter_notes.join("; ")
        ))
    } else {
        None
    };

    let captures_exact = matched == compared && !count_differs && !ref_caps.is_empty();
    let captures_exact_within_coverage =
        matched == compared && compared > 0 && first_mismatch.is_none() && count_differs;
    let events_exact = event_mismatch.is_none() && !ref_events.is_empty();
    let verdict = if outcome_match && captures_exact && counter_mismatches.is_empty() && events_exact {
        "exact-match".to_string()
    } else if outcome_match && captures_exact && counter_mismatches.is_empty() && event_mismatch.is_none() {
        "exact-match-no-events".to_string()
    } else if outcome_match && (captures_exact || captures_exact_within_coverage) && counter_mismatches.is_empty() && events_exact {
        // Full oracle pass except the reference captured further than
        // the candidate's configured capture limit.
        "exact-match-within-capture-coverage".to_string()
    } else if outcome_match && captures_exact && counter_mismatches.is_empty() {
        "frames-exact-audio-divergent".to_string()
    } else if outcome_match && captures_exact {
        "frames-exact-audio-counters-divergent".to_string()
    } else {
        "divergent".to_string()
    };

    ComparisonReport {
        reference_path: reference_path.to_string(),
        candidate_path: candidate_path.to_string(),
        outcome_match,
        reference_outcome: ref_outcome,
        candidate_outcome: cand_outcome,
        captures: CaptureDiff { compared, matched, first_mismatch },
        audio: AudioDiff {
            counter_keys_compared: AUDIO_COUNTER_KEYS.len(),
            counter_mismatches,
            event_sequence_compared: events_compared,
            event_sequence_matched: event_mismatch.is_none(),
            first_event_mismatch: event_mismatch,
            playback_consequence_note: consequence_note,
        },
        verdict,
    }
}
