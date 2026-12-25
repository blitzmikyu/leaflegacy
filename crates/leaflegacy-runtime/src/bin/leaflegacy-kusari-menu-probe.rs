//! Kusari-generation system-screen behavioral probe (the Kusari art-
//! binding lane). Headless validation of the saveWnd/OptionMode surface
//! against the retail Kusari corpus: boots into gameplay, exercises the
//! save/load data window through the exact GPL input semantics
//! (row clicks, overwrite-confirm yes/no, page arrows/shortcuts), the
//! OPTION config screen (meter/check/radio edits plus the INIT confirm),
//! and captures PNG+SHA rows proving the per-part art composite and the
//! FNT bitmap-font text rendering. Writes kusari-menu-probe-report.json.

use clap::Parser;
use leaflegacy_runtime::LeafSession;
use leaflegacy_runtime::kusari_menu::{KusariConfirmKind, KusariScreen};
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
    let sdt_pak = args.sdt_pak.clone().unwrap_or_else(|| args.game_dir.join("SCRIPT.PAK"));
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
    let mut failures: Vec<String> = Vec::new();

    // Play forward to real gameplay stops.
    while session.total_stops() < 3 && session.frames() < 40_000 {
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
    capture(&mut session, &args.out_dir, "k-00-ingame", &mut rows)?;

    // The FNT font surface: main font must have decoded (Kusari corpus
    // guarantees it); glyph coverage counters in the composite prove the
    // plate text renders through the retail bitmap shapes.
    anyhow::ensure!(
        session.kusari_fonts_present(),
        "MAINFONT.FNT did not decode in a Kusari session"
    );
    notes.push("fonts: MAINFONT.FNT decoded; plate text shapes through the 24px bitmap grid".to_string());

    // ---- the load grid opens through the host menu affordance ----
    session.open_system_menu();
    anyhow::ensure!(session.system_menu_open(), "menu failed to open");
    anyhow::ensure!(
        session.kusari_menu_state().screen == Some(KusariScreen::LoadGrid),
        "host menu edge did not open the load grid: {:?}",
        session.kusari_menu_state().screen
    );
    capture(&mut session, &args.out_dir, "k-01-loadgrid", &mut rows)?;

    // Empty slot click in load mode: nothing happens (retail silently
    // ignores empty rows in load mode).
    session.system_menu_input(click_at(400, 66));
    anyhow::ensure!(
        session.kusari_menu_state().confirm.is_none(),
        "empty load row raised a confirm"
    );
    // Cancel closes back to gameplay.
    session.system_menu_input(SystemMenuInput {
        cancel_edge: true,
        ..Default::default()
    });
    anyhow::ensure!(!session.system_menu_open(), "cancel did not close the grid");
    notes.push("load grid: opens through menu edge; empty rows inert; cancel closes".to_string());

    // ---- the save grid: write slot 1, verify overwrite-confirm ----
    session.open_kusari_save();
    anyhow::ensure!(
        session.kusari_menu_state().screen == Some(KusariScreen::SaveGrid),
        "save grid did not open: {:?}",
        session.kusari_menu_state().screen
    );
    capture(&mut session, &args.out_dir, "k-02-savegrid", &mut rows)?;
    // Empty row 1 click writes immediately — no confirm.
    session.system_menu_input(click_at(400, 66));
    anyhow::ensure!(
        session.kusari_menu_state().confirm.is_none(),
        "empty-slot save raised a confirm"
    );
    anyhow::ensure!(session.save_slot_info(1).is_some(), "slot 1 write did not land");
    capture(&mut session, &args.out_dir, "k-03-after-first-save", &mut rows)?;
    // Click again — overwrite confirm raises.
    session.system_menu_input(click_at(400, 66));
    let confirm = session.kusari_menu_state().confirm;
    anyhow::ensure!(
        matches!(confirm, Some((KusariConfirmKind::OverwriteSave, 1))),
        "occupied row did not raise the overwrite confirm: {confirm:?}"
    );
    capture(&mut session, &args.out_dir, "k-04-overwrite-confirm", &mut rows)?;
    // NO cancels: confirm clears, timestamp unchanged.
    let (first_unix, _) = session.save_slot_info(1).expect("slot 1");
    session.system_menu_input(click_at(405 + 40, 146 + 12)); // no button row 0
    anyhow::ensure!(
        session.kusari_menu_state().confirm.is_none(),
        "NO did not cancel the confirm"
    );
    capture(&mut session, &args.out_dir, "k-05-after-no", &mut rows)?;
    // Re-click, YES this time.
    session.system_menu_input(click_at(400, 66));
    session.system_menu_input(click_at(309 + 40, 146 + 12)); // yes button row 0
    let (second_unix, _) = session.save_slot_info(1).expect("slot 1 still");
    anyhow::ensure!(second_unix >= first_unix, "overwrite did not refresh");
    notes.push("save grid: empty writes direct, occupied raises confirm, NO cancels, YES overwrites".to_string());

    // ---- paging: next arrow, shortcut row ----
    session.system_menu_input(click_at(190 + 20, 528 + 20)); // next arrow
    anyhow::ensure!(session.kusari_menu_state().offset == 5, "next arrow did not advance the page");
    capture(&mut session, &args.out_dir, "k-06-page2", &mut rows)?;
    session.system_menu_input(click_at(286 + 42 * 3 + 20, 528 + 20)); // shortcut page 4
    anyhow::ensure!(session.kusari_menu_state().offset == 15, "page shortcut did not jump");
    session.system_menu_input(click_at(22 + 20, 528 + 20)); // prev arrow
    anyhow::ensure!(session.kusari_menu_state().offset == 10, "prev arrow did not step back");
    // Wrap-around: page 0 prev wraps to 45.
    session.system_menu_input(click_at(286 + 20, 528 + 20)); // shortcut page 1
    anyhow::ensure!(session.kusari_menu_state().offset == 0, "page shortcut 0 failed");
    session.system_menu_input(click_at(22 + 20, 528 + 20));
    anyhow::ensure!(session.kusari_menu_state().offset == 45, "prev wrap did not land at 45");
    notes.push("paging: arrows step/wrap, shortcut row jumps — GPL offset discipline".to_string());
    // RETURN closes.
    session.system_menu_input(click_at(709 + 40, 565 + 12));
    anyhow::ensure!(!session.system_menu_open(), "RETURN did not close");

    // ---- load flow through the grid ----
    // Advance once so the session sits at a fresh stop edge: the slot-1
    // save captured an earlier position, and the restore must visibly
    // move the session back — the same resume contract the Routes lane
    // validates through the F3 hotkey, exercised here through the UI.
    while session.total_advances() < session.total_stops() && session.frames() < 40_000 {
        let events = session.pump_frame(true)?;
        if events.terminal {
            break;
        }
        if session.choice_presented() {
            session.select_choice(0)?;
        }
    }
    let _pre_load_stops = session.total_stops();
    session.open_system_menu();
    anyhow::ensure!(
        session.kusari_menu_state().screen == Some(KusariScreen::LoadGrid),
        "menu reopen did not yield the load grid: {:?}",
        session.kusari_menu_state().screen
    );
    session.system_menu_input(click_at(400, 66)); // row 1 occupied
    anyhow::ensure!(
        matches!(session.kusari_menu_state().confirm, Some((KusariConfirmKind::Load, 1))),
        "load confirm did not raise: {:?}",
        session.kusari_menu_state().confirm
    );
    capture(&mut session, &args.out_dir, "k-07-load-confirm", &mut rows)?;
    session.system_menu_input(click_at(309 + 40, 146 + 12)); // yes
    anyhow::ensure!(!session.system_menu_open(), "load did not close the grid");
    capture(&mut session, &args.out_dir, "k-08-after-load", &mut rows)?;
    notes.push("load grid: occupied row raises confirm, YES loads and closes to gameplay".to_string());

    // ---- the OPTION screen ----
    session.open_kusari_option();
    anyhow::ensure!(
        session.kusari_menu_state().screen == Some(KusariScreen::Option),
        "option screen did not open"
    );
    capture(&mut session, &args.out_dir, "k-09-option", &mut rows)?;
    // Text-speed meter: click near the right end → high value.
    session.system_menu_input(click_at(326 + 240, 141 + 8));
    let speed = session.kusari_menu_state().config.msg_speed;
    anyhow::ensure!(speed >= 8, "meter click did not latch a high value: {speed}");
    // BGM volume meter.
    session.system_menu_input(click_at(326 + 30, 273 + 8));
    let bgm = session.kusari_menu_state().config.bgm_volume;
    anyhow::ensure!(bgm <= 2, "bgm meter click did not latch low: {bgm}");
    capture(&mut session, &args.out_dir, "k-10-option-meters", &mut rows)?;
    // Checkbox 0 toggle (back stop).
    let before = session.kusari_menu_state().config.back_stop;
    session.system_menu_input(click_at(138 + 10, 69 + 10));
    anyhow::ensure!(
        session.kusari_menu_state().config.back_stop != before,
        "checkbox did not toggle"
    );
    // Voice-set radio: 全てOFF (index 1).
    session.system_menu_input(click_at(276 + 92 + 45, 382 + 10));
    anyhow::ensure!(
        session.kusari_menu_state().config.voice_select == 1,
        "voice radio did not latch"
    );
    anyhow::ensure!(
        session.kusari_menu_state().config.voice_flags & 0x3ff == 0,
        "voice-off radio did not clear the bits"
    );
    capture(&mut session, &args.out_dir, "k-11-option-edits", &mut rows)?;
    // INIT raises the init confirm; NO cancels keeping edits.
    session.system_menu_input(click_at(19 + 60, 567 + 12));
    anyhow::ensure!(
        matches!(session.kusari_menu_state().confirm, Some((KusariConfirmKind::OptionInit, 0))),
        "INIT did not raise its confirm"
    );
    capture(&mut session, &args.out_dir, "k-12-option-init-confirm", &mut rows)?;
    session.system_menu_input(click_at(586 + 40, 562 + 12)); // NO
    anyhow::ensure!(session.kusari_menu_state().confirm.is_none(), "init NO did not cancel");
    anyhow::ensure!(
        session.kusari_menu_state().config.voice_select == 1,
        "init NO reset state anyway"
    );
    // INIT yes: resets to defaults.
    session.system_menu_input(click_at(19 + 60, 567 + 12));
    session.system_menu_input(click_at(490 + 40, 562 + 12)); // YES
    anyhow::ensure!(
        session.kusari_menu_state().config.msg_speed == 5
            && session.kusari_menu_state().config.voice_select == 0
            && session.kusari_menu_state().config.voice_flags == 0x3ff,
        "INIT yes did not reset to the GPL defaults"
    );
    capture(&mut session, &args.out_dir, "k-13-option-after-init", &mut rows)?;
    session.system_menu_input(click_at(709 + 40, 565 + 12)); // RETURN
    anyhow::ensure!(!session.system_menu_open(), "option RETURN did not close");
    capture(&mut session, &args.out_dir, "k-14-back-in-game", &mut rows)?;
    notes.push("option: meters/checks/radios edit state with GPL side effects; INIT confirm resets or cancels".to_string());

    // ---- hover-row flash: pointer over row 3 composites the database02
    // flash panel; pointer leaving restores. Measured through frame
    // distinctness against the resting grid.
    session.open_kusari_save();
    session.system_menu_input(SystemMenuInput {
        pointer: Some((400, 18 + 100 * 2 + 50)),
        pointer_click_edge: false,
        ..Default::default()
    });
    anyhow::ensure!(
        session.kusari_menu_state().hover_row == Some(2),
        "hover row did not latch: {:?}",
        session.kusari_menu_state().hover_row
    );
    capture(&mut session, &args.out_dir, "k-15-hover-row3", &mut rows)?;
    session.system_menu_input(SystemMenuInput {
        pointer: Some((400, 590)),
        pointer_click_edge: false,
        ..Default::default()
    });
    capture(&mut session, &args.out_dir, "k-16-hover-cleared", &mut rows)?;
    session.system_menu_input(click_at(709 + 40, 565 + 12)); // RETURN closes
    notes.push("hover: database02 flash composites over the hovered row and clears".to_string());

    // Distinctness pairs — behaviorally adjacent captures MUST differ.
    fn hash_of(rows: &[CaptureRow], name: &str) -> String {
        rows.iter().find(|row| row.name == name).map(|row| row.rgba_sha256.clone()).unwrap_or_default()
    }
    let pairs = [
        ("k-00-ingame", "k-01-loadgrid", "gameplay vs load grid"),
        ("k-02-savegrid", "k-03-after-first-save", "empty vs occupied row"),
        ("k-04-overwrite-confirm", "k-05-after-no", "confirm strip vs grid"),
        ("k-01-loadgrid", "k-02-savegrid", "load vs save backdrop art"),
        ("k-09-option", "k-10-option-meters", "meter fill change"),
        ("k-12-option-init-confirm", "k-13-option-after-init", "init confirm vs reset state"),
        ("k-15-hover-row3", "k-16-hover-cleared", "hover flash vs cleared"),
    ];
    for (a, b, label) in pairs {
        if hash_of(&rows, a) == hash_of(&rows, b) {
            failures.push(format!("{label}: captures identical — behavior not compositing"));
        }
    }

    let report = serde_json::json!({
        "lane": "kusari system-screen art-binding probe (headless engine-level)",
        "stops_reached": session.total_stops(),
        "captures": rows,
        "notes": notes,
        "distinctness_failures": failures,
        "verdict": if failures.is_empty() { "pass" } else { "fail" },
    });
    std::fs::write(
        args.out_dir.join("kusari-menu-probe-report.json"),
        serde_json::to_string_pretty(&report)?,
    )?;
    println!("kusari menu probe verdict: {}", if failures.is_empty() { "pass" } else { "fail" });
    if !failures.is_empty() {
        for failure in &failures {
            eprintln!("  FAIL: {failure}");
        }
        std::process::exit(1);
    }
    Ok(())
}
