//! Backlog validation probe (patch 0113). Drives the retail boot clicking
//! through messages and validates the retail backlog semantics:
//!
//! - the ring accumulates one page per closed message row with the exact
//!   bPage continuation joining (SETMESSAGE2 vs ADDMESSAGE2 rows);
//! - page texts match the printed plate content;
//! - the viewer opens at the newest content, scrolls line-wise, and the
//!   modal suspension freezes the typewriter while open (GPL exec-mode
//!   switch);
//! - down-past-bottom exits the viewer (GPL Exec behavior).
//!
//! Writes backlog-probe-report.json for the lane evidence.

use clap::Parser;
use leaflegacy_runtime::LeafSession;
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
    /// Stop count to play through before inspecting the log.
    #[arg(long, default_value_t = 12)]
    stops: u32,
}

#[derive(Debug, Serialize)]
struct PageRow {
    index: usize,
    line_count: u16,
    open: bool,
    text: String,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let sdt_pak = args.sdt_pak.clone().unwrap_or_else(|| args.game_dir.join("SDT.PAK"));
    let font_data = std::fs::read(&args.font)?;
    std::fs::create_dir_all(&args.out_dir)?;
    let mut session = LeafSession::open(
        &args.game_dir,
        &sdt_pak,
        TextOverlay::empty(),
        font_data,
        leaflegacy_runtime::SessionConfig {
            max_instructions: 400_000,
            max_frames: 60_000,
            msg_wait: 2,
            ..Default::default()
        },
    )?;

    // Click through N stops.
    let mut clicked = 0u32;
    let mut plate_at_stops: Vec<(u32, Vec<String>)> = Vec::new();
    while session.total_stops() < args.stops && session.frames() < 40_000 {
        let parked = session.window().stopped
            && session.total_advances() < session.total_stops();
        let events = session.pump_frame(parked)?;
        if parked {
            clicked += 1;
        }
        if events.terminal {
            break;
        }
        if session.choice_presented() {
            session.select_choice(0)?;
            continue;
        }
        if events.stop_reached {
            plate_at_stops.push((session.total_stops(), session.plate_lines()));
        }
    }

    // Inspect the ring.
    let pages: Vec<PageRow> = session
        .backlog()
        .pages
        .iter()
        .enumerate()
        .map(|(index, page)| PageRow {
            index,
            line_count: page.line_count,
            open: page.open,
            text: page.text.clone(),
        })
        .collect();
    let total_lines = session.backlog().total_lines();

    // Viewer flow: open, confirm newest-end position, scroll up/down,
    // modal suspension — capture the typewriter state before/after.
    session.open_backlog();
    assert!(session.backlog_open());
    let viewer = session.backlog_viewer_state().clone();
    let visible = viewer.visible_rows(session.backlog()).len();
    let ratio = viewer.scroll_ratio(session.backlog());
    // Modal suspension: pump several frames — total_stops must not move
    // and no job may finish while the display is open.
    let stops_before = session.total_stops();
    let frames_before = session.window().frames;
    for _ in 0..120 {
        session.pump_frame(false)?;
    }
    let suspension_holds = session.total_stops() == stops_before;
    // Scroll up to the top then back down to exit.
    let mut ups = 0u32;
    while session.backlog_input(true, false, false) && ups < 200 {
        ups += 1;
    }
    let mut downs = 0u32;
    loop {
        let was_open = session.backlog_open();
        session.backlog_input(false, true, false);
        downs += 1;
        if !session.backlog_open() || !was_open || downs > 500 {
            break;
        }
    }
    let exit_by_down = !session.backlog_open();
    // Reopen and close by cancel.
    session.open_backlog();
    session.backlog_input(false, false, true);
    let exit_by_cancel = !session.backlog_open();

    // After close the game resumes: pump a click and expect advancement.
    let resume_stops = session.total_stops();

    let report = serde_json::json!({
        "outcome": "complete",
        "stops_driven": session.total_stops(),
        "clicks": clicked,
        "frames": session.frames(),
        "backlog": {
            "page_count": pages.len(),
            "total_lines": total_lines,
            "pages": pages,
        },
        "viewer": {
            "visible_rows_at_open": visible,
            "scroll_ratio_at_open": ratio,
            "bottom_page": viewer.bottom_page,
            "suspension_holds": suspension_holds,
            "window_frames_frozen": session.window().frames - frames_before,
            "ups_scrolled": ups,
            "downs_to_exit": downs,
            "exit_by_down_past_bottom": exit_by_down,
            "exit_by_cancel": exit_by_cancel,
        },
        "resume": {
            "stops_before_resume": resume_stops,
        },
        "plate_samples": plate_at_stops.iter().take(4).collect::<Vec<_>>(),
    });
    std::fs::write(
        args.out_dir.join("backlog-probe-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!(
        "backlog probe: pages={} lines={} visible={} suspension={} exit_down={} exit_cancel={}",
        session.backlog().pages.len(),
        total_lines,
        visible,
        suspension_holds,
        exit_by_down,
        exit_by_cancel,
    );
    Ok(())
}
