//! Character-composition validation probe. Drives the retail boot with
//! click advances, records the character slot timeline (displays, pose
//! changes, clears, WAIT resolutions) against script positions, and dumps
//! viewport PNGs when occupied-slot signatures change so multi-character
//! composition can be eyeballed against retail footage. Ships as the
//! patch's character-lane validation harness.

use anyhow::Context;
use clap::Parser;
use leaflegacy_runtime::{LeafSession, SessionConfig};
use leaflegacy_vm::{KcapScriptProvider, TextOverlay};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    sdt_pak: Option<PathBuf>,
    #[arg(long)]
    overlay: Option<PathBuf>,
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
    #[arg(long, default_value_t = 24)]
    capture_limit: u32,
}

#[derive(Debug, Serialize, Clone)]
struct SlotSnapshot {
    char_no: i32,
    pose: i32,
    locate: i32,
    layer: i32,
    offset: (i32, i32),
    in_type: i32,
    out_type: i32,
    fade_out: bool,
    member: Option<String>,
}

#[derive(Debug, Serialize)]
struct CharEvent {
    frame: u64,
    member: String,
    instruction_offset: u32,
    slots: Vec<SlotSnapshot>,
}

fn snapshot(session: &LeafSession) -> Vec<SlotSnapshot> {
    let mut rows = Vec::new();
    for slot in session.scene().characters.iter().flatten() {
        rows.push(SlotSnapshot {
            char_no: slot.char_no,
            pose: slot.pose,
            locate: slot.locate,
            layer: slot.layer,
            offset: slot.offset,
            in_type: slot.in_type,
            out_type: slot.out_type,
            fade_out: slot.fade_out,
            member: slot.image.as_ref().map(|image| image.member_name.clone()),
        });
    }
    rows
}

fn signature(slots: &[SlotSnapshot]) -> String {
    slots
        .iter()
        .map(|s| format!("{}:{}:{}:{}", s.char_no, s.pose, s.in_type, s.out_type))
        .collect::<Vec<_>>()
        .join(",")
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let sdt_pak = args.sdt_pak.unwrap_or_else(|| args.game_dir.join("SDT.PAK"));
    let provider = KcapScriptProvider::open(&sdt_pak)
        .with_context(|| format!("open script archive {}", sdt_pak.display()))?;
    let _ = provider;
    let overlay = match &args.overlay {
        Some(path) => TextOverlay::read_jsonl(path)?,
        None => TextOverlay::empty(),
    };
    let font_data = std::fs::read(&args.font)?;
    let mut session = LeafSession::open(
        &args.game_dir,
        &sdt_pak,
        overlay,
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
    let mut events: Vec<CharEvent> = Vec::new();
    let mut captures = 0u32;
    let mut clicks_left = args.input_advances;
    let mut pending_click = false;
    let mut last_sig = String::new();
    let mut outcome = "frame-limit";

    while session.frames() < args.max_frames {
        let click = pending_click;
        pending_click = false;
        let events_pump = session.pump_frame(click)?;
        if events_pump.terminal {
            outcome = "terminal";
            break;
        }
        if session.choice_presented() {
            session.select_choice(0)?;
        } else if events_pump.stop_reached {
            if clicks_left == 0 {
                outcome = "advance-limit";
                break;
            }
            pending_click = true;
            clicks_left -= 1;
        }
        let slots = snapshot(&session);
        let sig = signature(&slots);
        if sig != last_sig {
            events.push(CharEvent {
                frame: session.frames(),
                member: session.current_member().to_string(),
                instruction_offset: session.pending_instruction_offset(),
                slots: slots.clone(),
            });
            if captures < args.capture_limit && !slots.is_empty() {
                let (frame, _msg, _sys) = session.composite_frame()?;
                let path = args.out_dir.join(format!("char-f{:05}.png", session.frames()));
                frame.write_png(&path)?;
                captures += 1;
            }
            last_sig = sig;
        }
    }

    let report = serde_json::json!({
        "outcome": outcome,
        "frames": session.frames(),
        "character_events": events.len(),
        "events": events,
    });
    std::fs::write(
        args.out_dir.join("char-probe-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!(
        "char probe outcome={} frames={} events={} captures={}",
        outcome,
        session.frames(),
        events.len(),
        captures
    );
    Ok(())
}
