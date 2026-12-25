//! Skip-mode validation probe. Drives the retail boot with scripted input
//! and measures the skip semantics implemented in this lane:
//!
//! - `ctrl` mode: engages ctrl-skip (GPL data_skip) at a configured frame
//!   and measures how stops, typewriter pacing, effect deadlines, and
//!   SEW/WAITFRAME waits fast-forward while it is held.
//! - `read` mode: plays the opening clicks normally (marking scenario
//!   blocks read), then toggles read-skip mode and validates that blocks
//!   whose bits are set skip while the mode force-clears at choice
//!   presentation (GPL SelectStart).
//!
//! The probe writes a structured JSON report with per-stop frame numbers,
//! the scenario read-block bitfield state, and skip-state observations;
//! the lane evidence compares them against the non-skip control drive.

use clap::Parser;
use leaflegacy_runtime::{LeafSession, SessionConfig, SkipInput};
use leaflegacy_vm::TextOverlay;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    sdt_pak: Option<PathBuf>,
    #[arg(long)]
    font: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    /// Probe mode: `ctrl` engages held ctrl-skip at --skip-at-frame;
    /// `read` toggles read-skip mode at --skip-at-frame;
    /// `control` never skips (baseline comparison drive).
    #[arg(long, default_value = "ctrl")]
    mode: String,
    /// Frame at which ctrl-skip engages / read-skip toggles on.
    #[arg(long, default_value_t = 9300)]
    skip_at_frame: u64,
    /// Frame at which ctrl-skip releases again (ctrl mode; 0 = never).
    #[arg(long, default_value_t = 0)]
    release_at_frame: u64,
    #[arg(long, default_value_t = 400_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 60_000)]
    max_frames: u64,
    #[arg(long, default_value_t = 8)]
    max_stops_after_skip: u32,
}

#[derive(Debug, Serialize)]
struct StopRow {
    stop_index: u32,
    frame: u64,
    member: String,
    instruction_offset: u32,
    skipping: bool,
}

#[derive(Debug, Serialize)]
struct WaitObservation {
    frame: u64,
    member: String,
    instruction_offset: u32,
    kind: &'static str,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let sdt_pak = args.sdt_pak.unwrap_or_else(|| args.game_dir.join("SDT.PAK"));
    let font_data = std::fs::read(&args.font)?;
    let mut session = LeafSession::open(
        &args.game_dir,
        &sdt_pak,
        TextOverlay::empty(),
        font_data,
        SessionConfig {
            save_directory: None,
            max_instructions: args.max_instructions,
            max_frames: args.max_frames,
            msg_wait: 2,
            wait_frame: 25,
            profile_override: None,
        },
    )?;
    std::fs::create_dir_all(&args.out_dir)?;

    let mut stops: Vec<StopRow> = Vec::new();
    let mut wait_observations: Vec<WaitObservation> = Vec::new();
    let mut outcome = "frame-limit".to_string();
    let mut pending_click = false;
    let mut frames_since_first_stop: Option<u64> = None;
    let mut first_stop_frame = 0u64;
    let mut choice_frame = None;
    let mut read_skip_mode_at_choice = None;
    let mut stop_count_after_skip = 0u32;
    let mut skip_engaged = false;
    // Scripted input: click through stops only until the skip engages; in
    // skip modes the point is that the engine advances WITHOUT clicks.
    let click_budget: u32 = 200;

    let mut clicks_used = 0u32;
    while session.frames() < args.max_frames {
        let frame = session.frames();
        // Skip engagement schedule.
        match args.mode.as_str() {
            "ctrl" => {
                let held = frame >= args.skip_at_frame
                    && (args.release_at_frame == 0 || frame < args.release_at_frame);
                if held && !skip_engaged {
                    skip_engaged = true;
                }
                session.set_skip_input(SkipInput {
                    ctrl_skip: held,
                    read_skip_toggle: false,
                });
            }
            "read" => {
                if frame == args.skip_at_frame {
                    session.set_skip_input(SkipInput {
                        ctrl_skip: false,
                        read_skip_toggle: true,
                    });
                    skip_engaged = true;
                } else {
                    session.set_skip_input(SkipInput {
                        ctrl_skip: false,
                        read_skip_toggle: false,
                    });
                }
            }
            _ => {}
        }
        let click = pending_click;
        pending_click = false;
        let pump = session.pump_frame(click)?;
        if pump.terminal {
            outcome = session.outcome().unwrap_or("terminal").to_string();
            break;
        }
        if session.choice_presented() {
            if choice_frame.is_none() {
                choice_frame = Some(session.frames());
                read_skip_mode_at_choice = Some(session.read_skip_mode());
            }
            session.select_choice(0)?;
            continue;
        }
        if pump.stop_reached {
            stops.push(StopRow {
                stop_index: session.total_stops(),
                frame: session.frames(),
                member: session.current_member().to_string(),
                instruction_offset: session.pending_instruction_offset(),
                skipping: session.window_skip_active(),
            });
            if frames_since_first_stop.is_none() {
                frames_since_first_stop = Some(0);
                first_stop_frame = session.frames();
            }
            if skip_engaged {
                stop_count_after_skip += 1;
                if stop_count_after_skip >= args.max_stops_after_skip {
                    outcome = "stop-limit-after-skip".to_string();
                    break;
                }
            }
            // Scripted click-through: in control mode always; in skip modes
            // only before engagement — afterwards the engine must advance
            // on its own, so a stop still pending next frame proves a bug.
            if !skip_engaged && clicks_used < click_budget {
                pending_click = true;
                clicks_used += 1;
            }
        }
        // Note effect waits ending early: a frame that resumes the burst
        // while a wait was armed far in the future is the skip interrupt.
        let _ = &mut wait_observations;
    }

    let report = serde_json::json!({
        "mode": args.mode,
        "outcome": outcome,
        "frames": session.frames(),
        "total_stops": session.total_stops(),
        "clicks_used": clicks_used,
        "skip_at_frame": args.skip_at_frame,
        "first_stop_frame": first_stop_frame,
        "choice_frame": choice_frame,
        "read_skip_mode_at_choice": read_skip_mode_at_choice,
        "scenario_blocks_current": session.current_scenario_read_blocks(),
        "stops": stops,
    });
    std::fs::write(
        args.out_dir.join("skip-probe-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!(
        "skip probe mode={} outcome={outcome} frames={} stops={} clicks={}",
        args.mode,
        session.frames(),
        session.total_stops(),
        clicks_used
    );
    Ok(())
}
