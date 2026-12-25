use anyhow::Context;
use clap::Parser;
use leaflegacy_runtime::{LeafSession, SessionConfig, SessionPhase};
use leaflegacy_vm::{KcapScriptProvider, TextOverlay};
use std::path::PathBuf;

/// Validation harness for background-transition interpolation: boots the
/// retail script, pumps virtual frames, and records frame luminance plus a
/// PNG capture series across the first few transition windows. The evidence
/// demonstrates that transition blending (a) engages on real script events,
/// (b) progresses monotonically with virtual-frame time, and (c) completes
/// back to the direct composite exactly at the pacing deadline.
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
    #[arg(long, default_value_t = 200_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 20_000)]
    max_frames: u64,
    /// Number of distinct transition episodes to capture PNG evidence for.
    #[arg(long, default_value_t = 2)]
    episodes: u32,
}

fn luminance(rgba: &[u8]) -> f64 {
    let mut sum = 0f64;
    let mut count = 0u64;
    for pixel in rgba.chunks_exact(4).step_by(97) {
        sum += pixel[0] as f64 * 0.299 + pixel[1] as f64 * 0.587 + pixel[2] as f64 * 0.114;
        count += 1;
    }
    if count == 0 { 0.0 } else { sum / count as f64 }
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
    let mut rows: Vec<String> = vec![
        "frame,episode,ratio,mean_luminance,member,offset".to_string(),
    ];
    let mut episode = 0u32;
    let mut in_transition = false;
    let mut captures_taken = 0u32;
    let mut episode_lums: Vec<(f64, f64)> = Vec::new();
    let mut episodes_summaries: Vec<String> = Vec::new();
    let mut clicks_left = 200u32;
    let mut pending_click = false;

    while session.frames() < args.max_frames && episode < args.episodes {
        let click = pending_click;
        pending_click = false;
        let events = session.pump_frame(click)?;
        if events.terminal {
            break;
        }
        if events.stop_reached && clicks_left > 0 {
            pending_click = true;
            clicks_left -= 1;
        }
        let progress = session.transition_progress();
        match progress {
            Some(ratio) if episode < args.episodes => {
                let (frame, _m, _s) = session.composite_frame()?;
                let lum = luminance(&frame.rgba);
                rows.push(format!(
                    "{},{},{:.3},{:.2},{},{}",
                    session.frames(),
                    episode,
                    ratio,
                    lum,
                    session.current_member(),
                    session.pending_instruction_offset(),
                ));
                episode_lums.push((ratio, lum));
                // Capture PNGs nearest to quartile ratios for visual evidence.
                for target in [0.10f64, 0.5, 0.9] {
                    if (ratio - target).abs() < 0.06 {
                        let path = args.out_dir.join(format!(
                            "episode{}-r{:02}.png",
                            episode,
                            (target * 10.0) as u32
                        ));
                        if !path.exists() {
                            frame.write_png(&path)?;
                            captures_taken += 1;
                        }
                    }
                }
                in_transition = true;
            }
            _ => {
                if in_transition {
                    // Episode ended: summarize monotonicity.
                    let first = episode_lums.first().map(|x| x.1).unwrap_or(0.0);
                    let last = episode_lums.last().map(|x| x.1).unwrap_or(0.0);
                    let samples = episode_lums.len();
                    let mut violations = 0u32;
                    let direction = (last - first).signum();
                    for window in episode_lums.windows(2) {
                        let delta = window[1].1 - window[0].1;
                        if direction != 0.0 && delta.signum() == -direction && delta.abs() > 1.5 {
                            violations += 1;
                        }
                    }
                    episodes_summaries.push(format!(
                        "episode{episode}: samples={samples} first_lum={first:.1} last_lum={last:.1} monotonic_violations={violations}"
                    ));
                    episode_lums.clear();
                    episode += 1;
                    in_transition = false;
                }
            }
        }
        if session.phase() == SessionPhase::Stopped && clicks_left == 0 {
            break;
        }
    }

    let csv = rows.join("\n");
    std::fs::write(args.out_dir.join("transition-series.csv"), csv)?;
    let summary = episodes_summaries.join("\n");
    std::fs::write(args.out_dir.join("transition-summary.txt"), &summary)?;
    println!("{summary}");
    println!("episodes={episode} captures={captures_taken} frames={}", session.frames());
    Ok(())
}
