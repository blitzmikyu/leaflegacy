//! ESC_FB screen-fade validation probe. Drives a session with click
//! advances and records every frame on which a screen fade is armed,
//! animating, or held, with mean viewport luminance, plus PNGs at each
//! state change. Pair with an --sdt-pak whose 00000.SDT member carries the
//! script under test to reach FB sequences directly. Ships as the patch's
//! screen-fade validation harness.

use clap::Parser;
use leaflegacy_runtime::{LeafSession, SessionConfig};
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
    #[arg(long, default_value_t = 400_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 20_000)]
    max_frames: u64,
    #[arg(long, default_value_t = 200)]
    input_advances: u32,
    #[arg(long, default_value_t = 40)]
    capture_limit: u32,
}

#[derive(Debug, Serialize)]
struct FadeFrame {
    frame: u64,
    member: String,
    instruction_offset: u32,
    state: &'static str,
    mean_luma: f64,
}

fn mean_luma(rgba: &[u8]) -> f64 {
    let sum: u64 = rgba
        .chunks_exact(4)
        .map(|p| (u64::from(p[0]) * 299 + u64::from(p[1]) * 587 + u64::from(p[2]) * 114) / 1000)
        .sum();
    sum as f64 / (rgba.len() / 4).max(1) as f64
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
    let mut rows: Vec<FadeFrame> = Vec::new();
    let mut captures = 0u32;
    let mut clicks_left = args.input_advances;
    let mut pending_click = false;
    let mut last_state = "none";
    let mut outcome = "frame-limit";
    while session.frames() < args.max_frames {
        let click = pending_click;
        pending_click = false;
        let pump = session.pump_frame(click)?;
        if pump.terminal {
            outcome = "terminal";
            break;
        }
        if session.choice_presented() {
            session.select_choice(0)?;
        } else if pump.stop_reached {
            if clicks_left == 0 {
                outcome = "advance-limit";
                break;
            }
            pending_click = true;
            clicks_left -= 1;
        }
        let state = match session.scene().screen_fade.as_ref() {
            None => "none",
            Some(_) if session.scene_screen_fade_active() => "animating",
            Some(_) => "held",
        };
        if state == "none" && last_state == "none" {
            continue;
        }
        let (frame, _msg, _sys) = session.composite_frame()?;
        rows.push(FadeFrame {
            frame: session.frames(),
            member: session.current_member().to_string(),
            instruction_offset: session.pending_instruction_offset(),
            state,
            mean_luma: mean_luma(&frame.rgba),
        });
        if state != last_state && captures < args.capture_limit {
            frame.write_png(&args.out_dir.join(format!("fb-f{:05}-{state}.png", session.frames())))?;
            captures += 1;
        }
        last_state = state;
    }
    std::fs::write(
        args.out_dir.join("fb-probe-report.json"),
        serde_json::to_string_pretty(&serde_json::json!({
            "outcome": outcome,
            "frames": session.frames(),
            "rows": rows,
        }))?,
    )?;
    println!("fb probe outcome={outcome} frames={} rows={} captures={captures}", session.frames(), rows.len());
    Ok(())
}
