//! Audio validation probe: boots the retail game exactly like the visual
//! proof harness (same click-through drive) and records the audio command
//! stream the engine emits, plus music/SE state transitions and the
//! MW/SEW pacing interactions. Evidence for the patch 0109 audio lane:
//! proves ESC_M/MS/MW/SE-family semantics against the real retail scripts.

use anyhow::Context;
use clap::Parser;
use leaflegacy_runtime::{LeafSession, SessionConfig, SessionPhase};
use leaflegacy_vm::TextOverlay;
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing the owner-local retail archives.
    #[arg(long)]
    game_dir: PathBuf,
    /// Retail KCAPv2 script archive. Defaults to game-dir/SDT.PAK.
    #[arg(long)]
    sdt_pak: Option<PathBuf>,
    /// Unicode TTF/OTF fallback font file.
    #[arg(long)]
    font: PathBuf,
    /// Stop-advancing clicks before the drive ends.
    #[arg(long, default_value_t = 64)]
    input_advances: u32,
    #[arg(long, default_value_t = 2)]
    msg_wait: u32,
    #[arg(long, default_value_t = 500000)]
    max_frames: u64,
    /// Output JSON report path.
    #[arg(long)]
    out: PathBuf,
}

#[derive(Serialize)]
struct AudioEvent {
    frame: u64,
    member: String,
    offset: u32,
    command: String,
}

#[derive(Serialize)]
struct Report {
    outcome: String,
    frames_pumped: u64,
    total_stops: u32,
    events: Vec<AudioEvent>,
    music_starts: u32,
    music_fades: u32,
    se_starts: u32,
    final_music: String,
    final_position: String,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let sdt_pak = args.sdt_pak.unwrap_or_else(|| args.game_dir.join("SDT.PAK"));
    let font_data = std::fs::read(&args.font).with_context(|| "read font")?;
    let config = SessionConfig {
        save_directory: None,
        max_instructions: 200_000,
        max_frames: args.max_frames,
        msg_wait: args.msg_wait,
        ..SessionConfig::default()
    };
    let mut session = LeafSession::open(
        &args.game_dir,
        &sdt_pak,
        TextOverlay::empty(),
        font_data,
        config,
    )
    .with_context(|| "open session")?;

    let mut events = Vec::new();
    let mut advances = 0u32;
    let mut music_starts = 0u32;
    let mut music_fades = 0u32;
    let mut se_starts = 0u32;

    let mut outcome_override: Option<String> = None;
    loop {
        if session.phase() == SessionPhase::Finished {
            break;
        }
        // Click when stopped at a text stop, within the advance budget —
        // same drive as the visual proof. Exhausting the budget ends the
        // drive at the current stop, matching the proof's advance-limit.
        let click = session.phase() == SessionPhase::Stopped && advances < args.input_advances;
        if session.phase() == SessionPhase::Stopped && advances >= args.input_advances {
            outcome_override = Some("advance-limit".to_string());
            break;
        }
        if click {
            advances += 1;
        }
        // Auto-select choice row 0 so the drive continues deep into the
        // game, matching the ffi-driver evidence drive.
        if session.phase() == SessionPhase::Choice {
            let _ = session.select_choice(0);
        }
        let pump = session.pump_frame(click)?;
        for command in session.drain_audio_commands() {
            let text = format!("{:?}", command);
            if text.starts_with("MusicStart") {
                music_starts += 1;
            }
            if text.starts_with("MusicFadeOut") {
                music_fades += 1;
            }
            if text.starts_with("SeStart") {
                se_starts += 1;
            }
            events.push(AudioEvent {
                frame: session.frames(),
                member: session.current_member().to_string(),
                offset: session.pending_instruction_offset(),
                command: text,
            });
        }
        if pump.terminal {
            break;
        }
    }

    let final_music = match &session.audio().music.playing {
        Some(track) => format!(
            "{} pos={:.0}ms fade={:?}",
            track.member,
            track.position_ms(session.frames() as f64 * 1000.0 / 60.0),
            track.fadeout_until_ms.is_some()
        ),
        None => "none".to_string(),
    };
    let report = Report {
        outcome: outcome_override
            .or_else(|| session.outcome().map(str::to_string))
            .unwrap_or_else(|| "max-frames".to_string()),
        frames_pumped: session.frames(),
        total_stops: session.total_stops(),
        events,
        music_starts,
        music_fades,
        se_starts,
        final_music,
        final_position: format!(
            "{}@{}",
            session.current_member(),
            session.pending_instruction_offset()
        ),
    };
    std::fs::write(&args.out, serde_json::to_string_pretty(&report)?)?;
    println!(
        "audio probe outcome={} frames={} stops={} music_starts={} music_fades={} se_starts={} events={}",
        report.outcome,
        report.frames_pumped,
        report.total_stops,
        report.music_starts,
        report.music_fades,
        report.se_starts,
        report.events.len(),
    );
    Ok(())
}
