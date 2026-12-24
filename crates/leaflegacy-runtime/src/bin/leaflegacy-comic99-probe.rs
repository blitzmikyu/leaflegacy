//! Comic Party 1999 headless boot probe. Boots an eve.dat heroine event
//! program directly by stem + entry index through the PAK1-v2 container
//! layer and executes the retail interpreter semantics documented in
//! docs/leaflegacy-comic99-support.md, emitting the lane-standard evidence:
//! instruction/pump counts, plate lines JSON with mes row linkage, choice
//! presentations, stubbed native-screen calls, opcode coverage, and the
//! clamp-event behavioral counters.
//!
//! Sim-mode discipline: the native sim systems (calendar/schedule/shop/
//! stats — the FUN_00416630 native dispatch family and the op-76/77 mode
//! machinery) are phase C6. The probe boots heroine event programs
//! directly; sim-touching opcodes are recorded as stubbed-with-state in
//! the report's stub log and execution continues with the documented
//! neutral outcome.

use clap::Parser;
use leaflegacy_vm::{EveVm, EveVmConfig, Pak1EventProvider};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing event.pak, or the pak file itself.
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    event_pak: Option<PathBuf>,
    /// Heroine stem: asa/aya/chi/com/eim/iku/min/miz/rei/yu.
    #[arg(long, default_value = "asa")]
    stem: String,
    /// Entry-table index to boot (0 = standard event open).
    #[arg(long, default_value_t = 0)]
    entry: usize,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 2_000_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 2_000_000)]
    max_pump_steps: u64,
    #[arg(long, default_value_t = 0)]
    choice_index: usize,
    #[arg(long, default_value_t = 6_000)]
    evidence_line_cap: usize,
}

#[derive(Debug, Serialize)]
struct ProbeSummary {
    outcome: String,
    detail: String,
    boot_file: String,
    instructions: u64,
    pump_steps: u64,
    text_lines: usize,
    choices: usize,
    eve_file_loads: u32,
    stubbed_calls: usize,
    files_visited: Vec<String>,
    unknown_opcodes: Vec<u32>,
    opcode_coverage: usize,
    clamp_events: std::collections::BTreeMap<String, u64>,
    parse_failures: Vec<String>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let event_pak = args.event_pak.unwrap_or_else(|| {
        if args.game_dir.is_file() {
            args.game_dir.clone()
        } else {
            args.game_dir.join("event.pak")
        }
    });
    let provider = Pak1EventProvider::open(&event_pak)?;
    let config = EveVmConfig {
        max_instructions: args.max_instructions,
        max_pump_steps: args.max_pump_steps,
        choice_index: args.choice_index,
        evidence_line_cap: args.evidence_line_cap,
        ..EveVmConfig::default()
    };
    let vm = EveVm::new(provider, &args.stem, args.entry, config)?;
    let report = vm.run()?;
    let summary = ProbeSummary {
        outcome: report.outcome.clone(),
        detail: report.detail.clone(),
        boot_file: report.boot_file.clone(),
        instructions: report.instructions,
        pump_steps: report.pump_steps,
        text_lines: report.text_lines,
        choices: report.choices,
        eve_file_loads: report.eve_file_loads,
        stubbed_calls: report.stubbed_calls,
        files_visited: report.files_visited.clone(),
        unknown_opcodes: report.unknown_opcodes.clone(),
        opcode_coverage: report.opcode_counts.len(),
        clamp_events: report.clamp_events.clone(),
        parse_failures: report.parse_failures.clone(),
    };
    if let Some(parent) = args.out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&args.out, serde_json::to_string_pretty(&report)?)?;
    println!("{}", serde_json::to_string_pretty(&summary)?);
    Ok(())
}
