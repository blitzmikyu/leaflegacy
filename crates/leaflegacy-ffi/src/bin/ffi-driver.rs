//! Validation driver for the FFI surface: drives the engine exactly the way
//! a host application would — create, pump one frame per iteration with a
//! scripted click stream, read frames through the copy-out API — and prints
//! a JSON evidence report. Used to prove that the C ABI boundary preserves
//! the validated engine semantics byte-exactly.

use clap::Parser;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing the owner-local retail BAK.PAK and GRP.PAK files.
    #[arg(long)]
    game_dir: PathBuf,
    /// Retail KCAPv2 script archive. Defaults to game-dir/SDT.PAK.
    #[arg(long)]
    sdt_pak: Option<PathBuf>,
    /// Unicode TTF/OTF fallback font file.
    #[arg(long)]
    font: PathBuf,
    /// Stop-advancing clicks before the driver ends at the next stop.
    #[arg(long, default_value_t = 200)]
    input_advances: u32,
    /// Retail msg_wait config 0..3 (0 instant, 2 medium default).
    #[arg(long, default_value_t = 2)]
    msg_wait: u32,
    /// Choice row to select whenever a choice is presented (0-based).
    /// Rows beyond the presented count clamp to the last row.
    #[arg(long, default_value_t = 0)]
    choice_index: u32,
    /// Maximum choices to resolve before ending the drive.
    #[arg(long, default_value_t = 8)]
    max_choices: u32,
    /// Optional output path for the JSON report (stdout otherwise).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Maximum captured stop frames to record.
    #[arg(long, default_value_t = 64)]
    capture_limit: u32,
    /// Host-writable save directory passed to the session (save slot and
    /// scenario-flag persistence). Empty disables write-through.
    #[arg(long)]
    save_dir: Option<PathBuf>,
}

#[derive(Serialize)]
struct StopCapture {
    stop_index: u32,
    frame_number: u64,
    rgba_sha256: String,
    position: String,
}

#[derive(Serialize)]
struct ChoiceRecord {
    member: String,
    rows: Vec<String>,
    selected_index: u32,
    selected_text: String,
    frame_number: u64,
}

#[derive(Serialize)]
struct DriverReport {
    execution_model: String,
    outcome: String,
    frames_pumped: u64,
    total_stops: u32,
    advances: u32,
    pump_iterations: u64,
    captures: Vec<StopCapture>,
    choices: Vec<ChoiceRecord>,
    members_visited: Vec<String>,
    errors: Vec<String>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

unsafe fn read_string(handle: *mut leaflegacy_ffi::LLSessionHandle, f: unsafe extern "C" fn(*mut leaflegacy_ffi::LLSessionHandle, *mut u8, usize) -> i32) -> String {
    let mut buf = vec![0u8; 4096];
    let written = f(handle, buf.as_mut_ptr(), buf.len());
    if written < 0 {
        return String::new();
    }
    String::from_utf8_lossy(&buf[..written as usize]).to_string()
}

fn main() {
    let args = Args::parse();
    let font_data = std::fs::read(&args.font).expect("read font file");
    let game_dir = args.game_dir.to_string_lossy().to_string();
    let sdt_pak = args
        .sdt_pak
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let save_dir = args
        .save_dir
        .as_ref()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    let handle = unsafe {
        leaflegacy_ffi::ll_session_create(
            game_dir.as_ptr(),
            game_dir.len(),
            sdt_pak.as_ptr(),
            sdt_pak.len(),
            font_data.as_ptr(),
            font_data.len(),
            args.msg_wait,
            200_000,
            500_000,
            save_dir.as_ptr(),
            save_dir.len(),
        )
    };
    if handle.is_null() {
        let mut buf = vec![0u8; 2048];
        let written = unsafe { leaflegacy_ffi::ll_last_error(buf.as_mut_ptr(), buf.len()) };
        let message = String::from_utf8_lossy(&buf[..written.max(0) as usize]).to_string();
        eprintln!("session creation failed: {message}");
        std::process::exit(1);
    }

    let mut errors: Vec<String> = Vec::new();
    let mut captures: Vec<StopCapture> = Vec::new();
    let mut choices: Vec<ChoiceRecord> = Vec::new();
    let mut members_visited: Vec<String> = Vec::new();
    let mut frame_buf = vec![0u8; 800 * 600 * 4];
    let mut pending_click = false;
    let mut advances = 0u32;
    let mut outcome = String::new();
    let mut pump_iterations = 0u64;

    loop {
        pump_iterations += 1;
        if pump_iterations > 2_000_000 {
            outcome = "driver-iteration-limit".to_string();
            break;
        }
        let click = pending_click;
        pending_click = false;
        let events = unsafe { leaflegacy_ffi::ll_pump_frame(handle, click) };
        if events & 0xFFFF0000 != 0 {
            let mut buf = vec![0u8; 2048];
            let written = unsafe { leaflegacy_ffi::ll_last_error(buf.as_mut_ptr(), buf.len()) };
            errors.push(format!(
                "pump error: {}",
                String::from_utf8_lossy(&buf[..written.max(0) as usize])
            ));
            outcome = "pump-error".to_string();
            break;
        }
        if events & 1 != 0 {
            let stop_index = unsafe { leaflegacy_ffi::ll_total_stops(handle) };
            let frame_number = unsafe { leaflegacy_ffi::ll_frame_counter(handle) };
            if captures.len() < args.capture_limit as usize {
                let copied = unsafe {
                    leaflegacy_ffi::ll_copy_frame(handle, frame_buf.as_mut_ptr(), frame_buf.len())
                };
                if copied != 0 {
                    errors.push(format!("copy_frame failed at stop {stop_index}"));
                } else {
                    let position = unsafe { read_string(handle, leaflegacy_ffi::ll_position) };
                    captures.push(StopCapture {
                        stop_index,
                        frame_number,
                        rgba_sha256: sha256_hex(&frame_buf),
                        position,
                    });
                }
            }
            if advances < args.input_advances {
                advances += 1;
                pending_click = true;
            } else {
                outcome = "advance-limit".to_string();
                break;
            }
        }
        if events & 8 != 0 {
            let count = unsafe { leaflegacy_ffi::ll_choice_count(handle) };
            let frame_number = unsafe { leaflegacy_ffi::ll_frame_counter(handle) };
            let position = unsafe { read_string(handle, leaflegacy_ffi::ll_position) };
            let member = position.split('@').next().unwrap_or("").to_string();
            let mut rows = Vec::new();
            for row in 0..count.max(0) as u32 {
                let mut buf = vec![0u8; 512];
                let written = unsafe {
                    leaflegacy_ffi::ll_choice_text(handle, row, buf.as_mut_ptr(), buf.len())
                };
                if written >= 0 {
                    rows.push(String::from_utf8_lossy(&buf[..written as usize]).to_string());
                }
            }
            {
                let copied = unsafe {
                    leaflegacy_ffi::ll_copy_frame(handle, frame_buf.as_mut_ptr(), frame_buf.len())
                };
                if copied == 0 {
                    let dump = format!("/tmp/choice-present-{}.rgba", choices.len());
                    if std::fs::write(&dump, &frame_buf).is_ok() {
                        eprintln!("choice frame dumped to {dump}");
                    }
                }
            }
            if choices.len() >= args.max_choices as usize {
                outcome = "choice-limit".to_string();
                break;
            }
            let selected = args.choice_index.min((count - 1).max(0) as u32);
            let selected_text = rows.get(selected as usize).cloned().unwrap_or_default();
            let rc = unsafe { leaflegacy_ffi::ll_choice_select(handle, selected) };
            if rc != 0 {
                let mut buf = vec![0u8; 2048];
                let written = unsafe { leaflegacy_ffi::ll_last_error(buf.as_mut_ptr(), buf.len()) };
                errors.push(format!(
                    "choice select failed: {}",
                    String::from_utf8_lossy(&buf[..written.max(0) as usize])
                ));
                outcome = "choice-error".to_string();
                break;
            }
            choices.push(ChoiceRecord {
                member,
                rows,
                selected_index: selected,
                selected_text,
                frame_number,
            });
        }
        if events & 4 != 0 {
            outcome = unsafe { read_string(handle, leaflegacy_ffi::ll_outcome) };
            if outcome.is_empty() {
                outcome = "terminal".to_string();
            }
            break;
        }
        // Track member transitions for progression evidence.
        {
            let position = unsafe { read_string(handle, leaflegacy_ffi::ll_position) };
            let member = position.split('@').next().unwrap_or("").to_string();
            if !member.is_empty() && members_visited.last().map(String::as_str) != Some(member.as_str()) {
                if members_visited.len() < 64 {
                    members_visited.push(member);
                }
            }
        }
    }

    let frames_pumped = unsafe { leaflegacy_ffi::ll_frame_counter(handle) };
    let total_stops = unsafe { leaflegacy_ffi::ll_total_stops(handle) };
    unsafe { leaflegacy_ffi::ll_session_destroy(handle) };

    let report = DriverReport {
        execution_model: "ffi-frame-driven".to_string(),
        outcome,
        choices,
        members_visited,
        frames_pumped,
        total_stops,
        advances,
        pump_iterations,
        captures,
        errors,
    };
    let json = serde_json::to_string_pretty(&report).expect("serialize report");
    match args.out {
        Some(path) => std::fs::write(&path, json).expect("write report"),
        None => println!("{json}"),
    }
}
