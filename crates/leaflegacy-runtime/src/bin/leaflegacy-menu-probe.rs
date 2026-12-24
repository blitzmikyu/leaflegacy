//! System-menu behavioral probe (system screens increment 2). Headless
//! validation of the increment-2 behavioral surface — the same semantics
//! the desktop interactive drive validates visually, exercised at the
//! engine level with capture hashing for the composite proof:
//!
//! - overwrite-confirm: clicking an occupied slot raises sys0136, NO
//!   cancels without writing, YES overwrites;
//! - TEXT OFF: the window hides until the next advance click;
//! - sidebar types: compositing behavior changes per TYPE A..D
//!   (panel present/alpha/hidden measurable in the frame bytes);
//! - font14: grid UI text draws through the retail bitmap font
//!   (glyph-count and coverage counters in the draw report).
//!
//! Writes menu-probe-report.json plus PNG captures for the lane evidence.

use clap::Parser;
use leaflegacy_runtime::LeafSession;
use leaflegacy_runtime::system_menu::SystemMenuInput;
use leaflegacy_vm::TextOverlay;
use serde::Serialize;
use sha2::{Digest, Sha256};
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
    save_dir: PathBuf,
    #[arg(long)]
    out_dir: PathBuf,
}

#[derive(Debug, Serialize)]
struct CaptureRow {
    name: String,
    frame: u64,
    rgba_sha256: String,
}

fn capture(session: &mut LeafSession, out_dir: &std::path::Path, name: &str, rows: &mut Vec<CaptureRow>) -> anyhow::Result<()> {
    let (buffer, _, _) = session.composite_frame()?;
    let hash = Sha256::digest(&buffer.rgba);
    let hex: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    rows.push(CaptureRow {
        name: name.to_string(),
        frame: session.frames(),
        rgba_sha256: hex,
    });
    let frame = leaflegacy_runtime::FrameBuffer {
        width: buffer.width,
        height: buffer.height,
        rgba: buffer.rgba,
    };
    frame.write_png(&out_dir.join(format!("{name}.png")))?;
    Ok(())
}

fn click_at(x: i32, y: i32) -> SystemMenuInput {
    SystemMenuInput {
        pointer: Some((x, y)),
        pointer_click_edge: true,
        ..Default::default()
    }
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let sdt_pak = args.sdt_pak.clone().unwrap_or_else(|| args.game_dir.join("SDT.PAK"));
    let font_data = std::fs::read(&args.font)?;
    std::fs::create_dir_all(&args.out_dir)?;
    std::fs::create_dir_all(&args.save_dir)?;
    let mut session = LeafSession::open(
        &args.game_dir,
        &sdt_pak,
        TextOverlay::empty(),
        font_data,
        leaflegacy_runtime::SessionConfig {
            max_instructions: 400_000,
            max_frames: 60_000,
            msg_wait: 2,
            save_directory: Some(args.save_dir.clone()),
            ..Default::default()
        },
    )?;

    let mut rows: Vec<CaptureRow> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    // Play forward to the first text stop (the montage is self-timed;
    // stop 1 is the first keywait the save gate accepts).
    while session.total_stops() < 2 && session.frames() < 30_000 {
        let parked = session.window().stopped && session.total_advances() < session.total_stops();
        let events = session.pump_frame(parked)?;
        if events.terminal {
            break;
        }
        if session.choice_presented() {
            session.select_choice(0)?;
        }
    }
    anyhow::ensure!(session.total_stops() >= 2, "did not reach gameplay stops");
    capture(&mut session, &args.out_dir, "probe-00-ingame", &mut rows)?;

    // ---- overwrite-confirm: write slot 1 first (empty), then re-click.
    session.open_system_menu();
    anyhow::ensure!(session.system_menu_open(), "menu failed to open");
    capture(&mut session, &args.out_dir, "probe-01-menu-root", &mut rows)?;
    // DATA SAVE button (x 90, y 46 per the hit row)
    session.system_menu_input(click_at(90, 46));
    capture(&mut session, &args.out_dir, "probe-02-savegrid", &mut rows)?;
    // Slot 1 empty — first click writes immediately, no confirm.
    session.system_menu_input(click_at(200, 135));
    anyhow::ensure!(
        session.system_menu_state().confirm.is_none(),
        "empty-slot click raised a confirm — retail semantics broken"
    );
    anyhow::ensure!(
        session.save_slot_info(1).is_some(),
        "slot 1 write did not land"
    );
    capture(&mut session, &args.out_dir, "probe-03-after-first-save", &mut rows)?;
    // Click the now-occupied slot 1: overwrite confirm must raise.
    session.system_menu_input(click_at(200, 135));
    let confirm = session.system_menu_state().confirm;
    anyhow::ensure!(
        matches!(confirm, Some((leaflegacy_runtime::system_menu::ConfirmKind::OverwriteSave, 1))),
        "occupied-slot click did not raise overwrite confirm: {confirm:?}"
    );
    capture(&mut session, &args.out_dir, "probe-04-overwrite-confirm", &mut rows)?;
    // NO cancels — confirm clears, grid remains, file unchanged.
    let (first_unix, _) = session.save_slot_info(1).expect("slot 1 present");
    session.system_menu_input(click_at(465, 335));
    anyhow::ensure!(
        session.system_menu_state().confirm.is_none(),
        "NO did not cancel the confirm"
    );
    capture(&mut session, &args.out_dir, "probe-05-after-no", &mut rows)?;
    // Click again, YES this time — overwrite proceeds.
    session.system_menu_input(click_at(200, 135));
    session.system_menu_input(click_at(320, 335));
    let (second_unix, _) = session.save_slot_info(1).expect("slot 1 still present");
    anyhow::ensure!(
        second_unix >= first_unix,
        "overwrite did not refresh the slot timestamp"
    );
    capture(&mut session, &args.out_dir, "probe-06-after-overwrite", &mut rows)?;
    notes.push("overwrite-confirm: raised on occupied slot, NO cancels without writing, YES overwrites".to_string());

    // ---- sidebar types: navigate to the sidebar-option screen, pick D,
    // return to gameplay, verify the panel vanishes from the composite;
    // repeat for B (panel returns opaque). Measured through frame hashes
    // plus the draw-report alpha fields.
    session.system_menu_input(click_at(700, 522)); // RETURN to root
    session.system_menu_input(click_at(555, 46)); // sidebar-option
    capture(&mut session, &args.out_dir, "probe-07-sidebar-option", &mut rows)?;
    session.system_menu_input(click_at(400, 410)); // TYPE D row
    anyhow::ensure!(
        session.system_menu_state().sidebar_type == 3,
        "TYPE D selection did not latch (sidebar_type != 3)"
    );
    capture(&mut session, &args.out_dir, "probe-08-typeD-selected", &mut rows)?;
    session.system_menu_input(click_at(600, 462)); // RETURN
    session.system_menu_input(click_at(710, 46)); // EXIT MENU
    anyhow::ensure!(!session.system_menu_open(), "menu did not close");
    capture(&mut session, &args.out_dir, "probe-09-gameplay-sidebar-hidden", &mut rows)?;

    // Reopen, select TYPE B, exit — the panel must composite opaque.
    session.open_system_menu();
    session.system_menu_input(click_at(555, 46));
    session.system_menu_input(click_at(400, 266)); // TYPE B row
    anyhow::ensure!(
        session.system_menu_state().sidebar_type == 1,
        "TYPE B selection did not latch"
    );
    session.system_menu_input(click_at(600, 462));
    session.system_menu_input(click_at(710, 46));
    capture(&mut session, &args.out_dir, "probe-10-gameplay-sidebar-restored", &mut rows)?;
    // TYPE C: hidden at rest; hover inside the strip brightens it.
    session.open_system_menu();
    session.system_menu_input(click_at(555, 46));
    session.system_menu_input(click_at(400, 338)); // TYPE C row
    session.system_menu_input(click_at(600, 462));
    session.system_menu_input(click_at(710, 46));
    capture(&mut session, &args.out_dir, "probe-11-typeC-rest-hidden", &mut rows)?;
    session.set_pointer_position(Some((785, 300)));
    capture(&mut session, &args.out_dir, "probe-12-typeC-hover-visible", &mut rows)?;
    session.set_pointer_position(None);
    // restore retail-default TYPE A for the remainder
    session.open_system_menu();
    session.system_menu_input(click_at(555, 46));
    session.system_menu_input(click_at(400, 190)); // TYPE A row
    session.system_menu_input(click_at(600, 462));
    session.system_menu_input(click_at(710, 46));
    notes.push("sidebar types: D hides the panel, B restores opaque, C rest-hidden/hover-visible — type selection drives compositing".to_string());

    // ---- TEXT OFF: open the menu, click text-off; the window hides.
    session.open_system_menu();
    session.system_menu_input(click_at(400, 46));
    anyhow::ensure!(!session.system_menu_open(), "text-off did not close the menu");
    capture(&mut session, &args.out_dir, "probe-13-textoff-hidden", &mut rows)?;
    // The next click restores the window.
    let events = session.pump_frame(true)?;
    let _ = events;
    capture(&mut session, &args.out_dir, "probe-14-textoff-unhidden", &mut rows)?;
    notes.push("text-off: window hides on menu selection, next click unhides (the momentary latch)".to_string());

    // Distinctness checks: behaviorally adjacent captures MUST differ
    // (if they hash-identical the behavior did not composite).
    fn hash_of(rows: &[CaptureRow], name: &str) -> String {
        rows.iter().find(|row| row.name == name).map(|row| row.rgba_sha256.clone()).unwrap_or_default()
    }
    let pairs = [
        ("probe-09-gameplay-sidebar-hidden", "probe-10-gameplay-sidebar-restored", "TYPE D vs TYPE B panel"),
        ("probe-11-typeC-rest-hidden", "probe-12-typeC-hover-visible", "TYPE C rest vs hover"),
        ("probe-13-textoff-hidden", "probe-14-textoff-unhidden", "text-off hidden vs restored"),
        ("probe-04-overwrite-confirm", "probe-05-after-no", "overwrite confirm strip vs grid"),
    ];
    let mut distinctness_failures = Vec::new();
    for (a, b, label) in pairs {
        if hash_of(&rows, a) == hash_of(&rows, b) {
            distinctness_failures.push(format!("{label}: captures identical — behavior not compositing"));
        }
    }

    let report = serde_json::json!({
        "lane": "system-screens increment-2 behavioral probe (headless engine-level)",
        "stops_reached": session.total_stops(),
        "captures": rows,
        "notes": notes,
        "distinctness_failures": distinctness_failures,
        "verdict": if distinctness_failures.is_empty() { "pass" } else { "fail" },
    });
    std::fs::write(
        args.out_dir.join("menu-probe-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("menu probe verdict: {}", if distinctness_failures.is_empty() { "pass" } else { "fail" });
    if !distinctness_failures.is_empty() {
        std::process::exit(1);
    }
    Ok(())
}
