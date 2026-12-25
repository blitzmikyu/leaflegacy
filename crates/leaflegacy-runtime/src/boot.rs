use leaflegacy_core::Result;
use leaflegacy_vm::TextOverlay;
use serde::Serialize;
use std::path::Path;

use crate::frame::FrameMetrics;
use crate::message_window::MessageWindow;
use crate::scene::SceneState;
use crate::session::{LeafSession, SessionConfig, SessionPhase};
use crate::system_ui::SystemDrawReport;
use crate::text::WindowDrawReport;

#[derive(Debug, Clone)]
pub struct VisualBootConfig {
    pub max_instructions: u64,
    /// Virtual frame budget for typewriter pumping. Frames only advance
    /// while a print job is active; non-text instructions execute in order
    /// without consuming frames in this slice.
    pub max_frames: u64,
    /// Number of stop-advancing clicks the scripted input performs before
    /// the proof ends at the next stop.
    pub input_advances: u32,
    /// Maximum number of stop-edge frame captures.
    pub capture_limit: u32,
    /// Scripted choice policy: `None` stops the proof when the first choice
    /// is presented (outcome `first-choice`, matching the 0095 evidence
    /// semantics); `Some(row)` selects that row of every presented choice
    /// (clamped to the last row) and play continues.
    pub choice_index: Option<u32>,
    /// Maximum choices to resolve before the proof ends (choice-limit).
    pub max_choices: u32,
    /// Retail msg_wait config 0..3 (compiled default 2); 0 prints bursts
    /// instantly, 1/2/3 run fast/medium/slow typewriter pacing.
    pub msg_wait: u32,
    pub wait_frame: u32,
    /// Explicit generation descriptor, forwarded to the session — see
    /// `SessionConfig::profile_override`.
    pub profile_override: Option<leaflegacy_formats::SdtProfile>,
}

impl Default for VisualBootConfig {
    fn default() -> Self {
        let session = SessionConfig::default();
        Self {
            max_instructions: session.max_instructions,
            max_frames: session.max_frames,
            input_advances: 64,
            capture_limit: 32,
            choice_index: None,
            max_choices: 8,
            msg_wait: session.msg_wait,
            wait_frame: session.wait_frame,
            profile_override: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct VisualCaptureReport {
    pub label: String,
    pub frame_number: u64,
    pub member: String,
    pub instruction_offset: u32,
    pub stop_index: Option<u32>,
    pub frame: FrameMetrics,
    pub message: WindowDrawReport,
    pub system: SystemDrawReport,
}

#[derive(Debug, Clone, Serialize)]
pub struct StopReport {
    pub stop_index: u32,
    pub frame_number: u64,
    pub member: String,
    pub instruction_offset: u32,
    pub plate_lines: Vec<String>,
    pub clicked: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VisualBootReport {
    pub execution_model: String,
    pub outcome: String,
    pub frames_pumped: u64,
    pub total_stops: u32,
    pub total_advances: u32,
    pub stops: Vec<StopReport>,
    pub headless: leaflegacy_vm::HeadlessBootReport,
    pub scene: crate::scene::SceneSummary,
    pub captures: Vec<VisualCaptureReport>,
    pub warnings: Vec<String>,
}

pub struct VisualCapture {
    pub label: String,
    pub frame: crate::frame::FrameBuffer,
    pub report: VisualCaptureReport,
}

pub struct VisualBootOutput {
    pub scene: SceneState,
    pub window: MessageWindow,
    pub captures: Vec<VisualCapture>,
    pub report: VisualBootReport,
}

/// Scripted-input validation harness driving the interactive session. This
/// is a thin driver over `LeafSession`: the engine semantics live in the
/// session; this harness only injects a deterministic click script and
/// captures frames at stop edges. Output is byte-identical to the validated
/// interactive proof when driven with the same configuration.
pub fn run_visual_boot(
    game_directory: impl AsRef<Path>,
    sdt_pak: impl AsRef<Path>,
    overlay: TextOverlay,
    font_data: &[u8],
    config: VisualBootConfig,
) -> Result<VisualBootOutput> {
    let session_config = SessionConfig {
        save_directory: None,
        max_instructions: config.max_instructions,
        max_frames: config.max_frames,
        msg_wait: config.msg_wait,
        wait_frame: config.wait_frame,
        profile_override: config.profile_override,
    };
    let mut session = LeafSession::open(
        game_directory,
        sdt_pak,
        overlay,
        font_data.to_vec(),
        session_config,
    )?;

    let mut captures: Vec<VisualCapture> = Vec::new();
    let mut capture_reports: Vec<VisualCaptureReport> = Vec::new();
    let mut stops: Vec<StopReport> = Vec::new();
    let mut pending_click = false;
    let mut advances_used = 0u32;
    let mut choices_resolved = 0u32;
    let mut outcome: Option<String> = None;

    macro_rules! capture {
        ($label:expr, $stop_index:expr) => {{
            let (frame, message_report, system_report) = session.composite_frame()?;
            let label: String = $label;
            let report = VisualCaptureReport {
                label: label.clone(),
                frame_number: session.frames(),
                member: session.current_member().to_string(),
                instruction_offset: session.pending_instruction_offset(),
                stop_index: $stop_index,
                frame: frame.metrics(),
                message: message_report,
                system: system_report,
            };
            capture_reports.push(report.clone());
            captures.push(VisualCapture { label, frame, report });
        }};
    }

    loop {
        if session.phase() == SessionPhase::Stopped
            || session.phase() == SessionPhase::Printing
        {
            let click = pending_click;
            pending_click = false;
            let events = session.pump_frame(click)?;
            if events.stop_reached {
                let stop_index = session.total_stops();
                let clicked = advances_used < config.input_advances;
                stops.push(StopReport {
                    stop_index,
                    frame_number: session.frames(),
                    member: session.current_member().to_string(),
                    instruction_offset: session.pending_instruction_offset(),
                    plate_lines: session.plate_lines(),
                    clicked,
                });
                if captures.len() < config.capture_limit as usize {
                    capture!(format!("stop-{stop_index:02}"), Some(stop_index));
                }
                if clicked {
                    advances_used += 1;
                    pending_click = true;
                } else {
                    outcome = Some("advance-limit".to_string());
                    break;
                }
            }
            if let Some(terminal) = session.outcome() {
                outcome = Some(terminal.to_string());
                break;
            }
            continue;
        }

        if let Some(terminal) = session.outcome() {
            outcome = Some(terminal.to_string());
            break;
        }
        // Executing phase: burst-run non-text instructions. No click is
        // injected mid-burst; clicks only matter while a job is active.
        let events = session.pump_frame(false)?;
        if events.choice_presented || session.phase() == SessionPhase::Choice {
            match config.choice_index {
                None => {
                    outcome = Some("first-choice".to_string());
                    break;
                }
                Some(row) => {
                    let count = session.choices().len() as u32;
                    if count == 0 {
                        outcome = Some("empty-choice".to_string());
                        break;
                    }
                    if choices_resolved >= config.max_choices {
                        outcome = Some("choice-limit".to_string());
                        break;
                    }
                    let selected = row.min(count - 1);
                    session.select_choice(selected as usize)?;
                    choices_resolved += 1;
                }
            }
        }
    }

    let outcome = outcome.unwrap_or_else(|| "unknown".to_string());
    let final_label = format!("final-{outcome}");
    let already_captured = capture_reports
        .last()
        .map(|report| {
            report.frame_number == session.frames() && session.phase() == SessionPhase::Stopped
        })
        .unwrap_or(false);
    if !already_captured || capture_reports.is_empty() {
        capture!(final_label, None);
    }

    let font_warning = if session.retail_font_present() {
        "CP932-covered original text uses the retail fd0/fk0 bitmap font with a black outline layer; overlay Latin and unmapped Unicode text falls back to the supplied TTF/OTF"
    } else {
        "FNT.PAK was not found, so all text uses the supplied Unicode TTF/OTF fallback"
    };
    let mut warnings = vec![
        "interactive slice: text opcodes print through the re-entrant message-window engine (typewriter, \\k stops, end-of-message waits, 3-line paging, clear-on-advance); visual effect opcodes apply instantly but their retail frame pacing is cooperative (WAIT/TWAIT/RUN frame boundaries, blocking fades/shakes/WAITFRAME deadlines, SETCHAR+WAITCHAR synchronization), while the transitions' visual interpolation itself plus audio/video remain unimplemented".to_string(),
        "monologue top-of-screen layout uses empirically matched retail constants (origin x20 y50, 36px line step, 716px wrap budget); bottom-window dialogue layout, name plates, and ruby-text rendering remain unimplemented".to_string(),
        font_warning.to_string(),
        "sys0000/sys0001 system panel and the sys0010 keywait frame are retail assets composited at the empirically matched resting panel alpha (63/255); cursor hover brightening and interactive button states remain unimplemented in this slice".to_string(),
    ];
    let unsupported = &session.scene().unsupported_parameters;
    if !unsupported.is_empty() {
        let mut counts: Vec<(String, u64)> = Vec::new();
        for parameter in unsupported {
            if let Some(entry) = counts.iter_mut().find(|(name, _)| name == parameter) {
                entry.1 += 1;
            } else {
                counts.push((parameter.clone(), 1));
            }
        }
        let summary = counts
            .iter()
            .map(|(name, count)| format!("{name} x{count}"))
            .collect::<Vec<_>>()
            .join(", ");
        warnings.push(format!(
            "unimplemented bitmap parameter kinds observed: {summary}"
        ));
    }
    let frames_pumped = session.frames();
    let total_stops = session.total_stops();
    let total_advances = session.total_advances();
    let scene_summary = session.scene().summary();
    // Destructure the session for the output object before consuming the VM.
    let (scene, window, headless) = session.into_evidence_parts()?;
    let report = VisualBootReport {
        execution_model: "interactive-frame-driven".to_string(),
        outcome,
        frames_pumped,
        total_stops,
        total_advances,
        stops,
        headless,
        scene: scene_summary,
        captures: capture_reports,
        warnings,
    };
    Ok(VisualBootOutput {
        scene,
        window,
        captures,
        report,
    })
}
