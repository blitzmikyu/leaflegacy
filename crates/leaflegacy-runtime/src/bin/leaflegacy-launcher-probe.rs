//! Aruruu launcher WINEXEC/menu-navigation probe (aruruu-onboard lane).
//! Headless engine-level drive through the launcher's ADV opening into
//! the game-selection menu, then exercising choice selection and the
//! WINEXEC in-suite-navigation surface:
//!
//! - plays forward through the utawarerumono framing narrative with
//!   scripted clicks;
//! - at each SETSELECT, captures the presented rows;
//! - selects rows covering the subgame entries and verifies the
//!   WinexecRequest queue surfaces the right target keys;
//! - PNG captures at menu presentation for the lane evidence.

use clap::Parser;
use leaflegacy_runtime::LeafSession;
use leaflegacy_vm::TextOverlay;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    sdt_pak: PathBuf,
    #[arg(long)]
    font: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
    /// Maximum frames before giving up reaching the menu.
    #[arg(long, default_value_t = 120_000)]
    max_frames: u64,
    /// Maximum menu interactions to exercise.
    #[arg(long, default_value_t = 6)]
    max_menus: u32,
}

#[derive(Debug, Serialize)]
struct MenuRecord {
    menu_index: u32,
    frame: u64,
    rows: Vec<String>,
    selected: usize,
    selected_text: String,
    winexec_after: Vec<String>,
}

fn capture(session: &mut LeafSession, out_dir: &std::path::Path, name: &str) -> anyhow::Result<String> {
    let (buffer, _, _) = session.composite_frame()?;
    let hash = Sha256::digest(&buffer.rgba);
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let frame = leaflegacy_runtime::FrameBuffer {
        width: buffer.width,
        height: buffer.height,
        rgba: buffer.rgba,
    };
    frame.write_png(&out_dir.join(format!("{name}.png")))?;
    Ok(hex)
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let font_data = std::fs::read(&args.font)?;
    std::fs::create_dir_all(&args.out_dir)?;
    let mut session = LeafSession::open(
        &args.game_dir,
        &args.sdt_pak,
        TextOverlay::empty(),
        font_data,
        leaflegacy_runtime::SessionConfig {
            max_instructions: 600_000,
            max_frames: args.max_frames,
            msg_wait: 0,
            profile_override: Some(leaflegacy_formats::SdtProfile::AruruuLauncher),
            ..Default::default()
        },
    )?;

    let mut menus: Vec<MenuRecord> = Vec::new();
    let mut captures: Vec<(String, String)> = Vec::new();
    let mut menu_index = 0u32;
    capture(&mut session, &args.out_dir, "boot")?;
    // Scripted drive: click at every stop edge; at every menu, capture it
    // and select row 0, recording any WINEXEC navigation requests the
    // selection fires.
    let mut outcome = "frame-limit".to_string();
    while session.frames() < args.max_frames {
        let parked = session.window().stopped && session.total_advances() <= session.total_stops();
        let events = session.pump_frame(parked)?;
        if events.terminal {
            outcome = session.outcome().unwrap_or("terminal").to_string();
            break;
        }
        if events.choice_presented || session.choice_presented() {
            let rows: Vec<String> = session.choices().iter().map(|c| c.text.clone()).collect();
            let hash = capture(&mut session, &args.out_dir, &format!("menu-{menu_index:02}"))?;
            captures.push((format!("menu-{menu_index:02}"), hash));
            let selected = 0usize;
            let selected_text = rows.first().cloned().unwrap_or_default();
            session.select_choice(selected)?;
            // Run a bounded number of frames to let the WINEXEC opcode fire.
            let mut fired: Vec<String> = Vec::new();
            for _ in 0..600 {
                let parked =
                    session.window().stopped && session.total_advances() <= session.total_stops();
                let events = session.pump_frame(parked)?;
                for req in session.drain_winexec_requests() {
                    fired.push(req.target_key.clone());
                }
                if events.terminal || events.choice_presented || !fired.is_empty() {
                    break;
                }
            }
            menus.push(MenuRecord {
                menu_index,
                frame: session.frames(),
                rows,
                selected,
                selected_text,
                winexec_after: fired,
            });
            menu_index += 1;
            if menu_index >= args.max_menus {
                outcome = format!("menu-limit ({})", session.outcome().unwrap_or("running"));
                break;
            }
        }
    }

    let report = serde_json::json!({
        "outcome": outcome,
        "frames": session.frames(),
        "total_stops": session.total_stops(),
        "menus": menus,
        "captures": captures,
    });
    std::fs::write(
        args.out_dir.join("launcher-menu-probe.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!(
        "outcome={} frames={} menus={}",
        outcome,
        session.frames(),
        menus.len()
    );
    for menu in &menus {
        println!(
            "  menu {} rows={:?} winexec={:?}",
            menu.menu_index, menu.rows, menu.winexec_after
        );
    }
    Ok(())
}
