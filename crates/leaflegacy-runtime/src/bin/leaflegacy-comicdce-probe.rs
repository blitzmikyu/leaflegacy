//! Comic Party DCE headless boot probe. Boots an SPT scene script directly
//! by member name through the AR10 container layer and executes the retail
//! interpreter semantics documented in docs/leaflegacy-comicdce-support.md,
//! emitting the lane-standard evidence: instruction/pump counts, plate lines
//! JSON with voice/speaker linkage, choice presentations, stubbed native
//! screen calls, and opcode coverage.
//!
//! EVS discipline: the five EVS sim programs are phase D3. The probe boots
//! scene scripts directly; where scripts hand off to the EVS binding layer
//! (op-13..18 script loads keyed by numeric event-table indices) execution
//! terminates with an explicit `evs-handoff` outcome rather than guessing.

use clap::Parser;
use leaflegacy_vm::{Ar10ScriptProvider, SptVm, SptVmConfig};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing SCRIPT.AR1 (and optionally the media archives).
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    script_ar1: Option<PathBuf>,
    /// Boot member name, with or without the .SPT extension.
    #[arg(long, default_value = "EVaya001_1")]
    boot_script: String,
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 500_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 500_000)]
    max_pump_steps: u64,
    #[arg(long, default_value_t = 0)]
    choice_index: usize,
    /// CZ10 decode cross-validation mode: decode this member from the named
    /// archive and print geometry + rgba sha256 instead of booting.
    #[arg(long)]
    cz_check: Option<String>,
    #[arg(long)]
    cz_member: Option<String>,
    /// Bind EVENTF~1.TBL from the game dir: numeric (row,col) cross-script
    /// loads resolve through the retail binding arithmetic instead of
    /// terminating with the evs-handoff outcome.
    #[arg(long)]
    bind_event_table: bool,
    /// EVS scan validation mode: parse this EVS file, scan it against the
    /// zeroed sim state for the given month/day, and print the scan report
    /// instead of booting a script.
    #[arg(long)]
    evs_scan: Option<String>,
    #[arg(long, default_value_t = 1)]
    month: i32,
    #[arg(long, default_value_t = 1)]
    day: i32,
    /// Corpus validation mode: parse all five EVS files and report
    /// record/parse counts without scanning.
    #[arg(long)]
    evs_corpus_check: bool,
}

#[derive(Debug, Serialize)]
struct ProbeSummary {
    outcome: String,
    detail: String,
    boot_member: String,
    instructions: u64,
    pump_steps: u64,
    text_lines: usize,
    choices: usize,
    script_loads: u32,
    stubbed_calls: usize,
    members_visited: Vec<String>,
    unknown_opcodes: Vec<u32>,
    opcode_coverage: usize,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if let (Some(archive_name), Some(member)) = (&args.cz_check, &args.cz_member) {
        let provider = Ar10ScriptProvider::open(args.game_dir.join(archive_name))?;
        let raw = provider.extract_member(member)?;
        let frames = leaflegacy_formats::cz10_frame_count(&raw)?;
        let mut rows = Vec::new();
        for index in 0..frames.min(2) {
            let image = leaflegacy_formats::decode_cz10(&raw, Some(index as usize))?;
            let digest = <sha2::Sha256 as sha2::Digest>::digest(&image.rgba)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            rows.push(serde_json::json!({
                "w": image.width,
                "h": image.height,
                "ch": image.channels,
                "sha": digest,
            }));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "member": member,
                "frame_count": frames,
                "frames": rows,
            }))?
        );
        return Ok(());
    }
    if args.evs_corpus_check {
        let mut rows = Vec::new();
        for file in ["ALWAYS.EVS", "COMIPA.EVS", "C_MOVE.EVS", "H_MOVE.EVS", "H_TEL.EVS"] {
            let path = args.game_dir.join(file);
            let data = std::fs::read(&path)?;
            let consume3 = leaflegacy_formats::evs_file_consume3(file);
            let doc = leaflegacy_formats::parse_evs(&data, consume3)?;
            let events: usize = doc
                .records
                .iter()
                .map(|r| {
                    r.ops
                        .iter()
                        .filter(|op| matches!(op, leaflegacy_formats::EvsOp::Event { .. }))
                        .count()
                })
                .sum();
            rows.push(serde_json::json!({
                "file": file,
                "consume3": consume3,
                "records": doc.records.len(),
                "events": events,
                "words": doc.word_count,
                "sha256": <sha2::Sha256 as sha2::Digest>::digest(&data)
                    .iter().map(|b| format!("{b:02x}")).collect::<String>(),
            }));
        }
        // TBL corpus check: every event resolves to a script member.
        let tbl_data = std::fs::read(args.game_dir.join("EVENTF~1.TBL"))?;
        let table = leaflegacy_formats::parse_event_table(&tbl_data)?;
        let provider = Ar10ScriptProvider::open(
            args.script_ar1.clone().unwrap_or_else(|| args.game_dir.join("SCRIPT.AR1")),
        )?;
        let mut total = 0usize;
        let mut resolved = 0usize;
        for file in ["ALWAYS.EVS", "COMIPA.EVS", "C_MOVE.EVS", "H_MOVE.EVS", "H_TEL.EVS"] {
            let data = std::fs::read(args.game_dir.join(file))?;
            let consume3 = leaflegacy_formats::evs_file_consume3(file);
            let doc = leaflegacy_formats::parse_evs(&data, consume3)?;
            for record in &doc.records {
                for op in &record.ops {
                    if let leaflegacy_formats::EvsOp::Event { row, col, .. } = op {
                        total += 1;
                        if let Some(stem) = table.resolve(*row, *col) {
                            let member = leaflegacy_vm::normalize_spt_lookup(stem);
                            if provider.archive().find_entry(&member).is_some() {
                                resolved += 1;
                            }
                        }
                    }
                }
            }
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "files": rows,
                "tbl_events_total": total,
                "tbl_events_resolved": resolved,
                "tbl_names": table.names.len(),
            }))?
        );
        return Ok(());
    }
    if let Some(evs_file) = &args.evs_scan {
        let data = std::fs::read(args.game_dir.join(evs_file))?;
        let consume3 = leaflegacy_formats::evs_file_consume3(evs_file);
        let doc = leaflegacy_formats::parse_evs(&data, consume3)?;
        let tbl_data = std::fs::read(args.game_dir.join("EVENTF~1.TBL"))?;
        let table = leaflegacy_formats::parse_event_table(&tbl_data)?;
        let mut state = leaflegacy_vm::EvsSimState::default();
        state.month = args.month;
        state.day = args.day;
        let mut rng = leaflegacy_vm::XorShift32(0x5f3759df);
        let report = leaflegacy_vm::scan_evs(&doc, &state, Some(&table), &mut rng)?;
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    let script_ar1 = args.script_ar1.unwrap_or_else(|| args.game_dir.join("SCRIPT.AR1"));
    let provider = Ar10ScriptProvider::open(&script_ar1)?;
    let config = SptVmConfig {
        max_instructions: args.max_instructions,
        max_pump_steps: args.max_pump_steps,
        choice_index: args.choice_index,
        ..SptVmConfig::default()
    };
    let mut vm = SptVm::new(provider, &args.boot_script, config)?;
    if args.bind_event_table {
        let tbl_data = std::fs::read(args.game_dir.join("EVENTF~1.TBL"))?;
        let table = leaflegacy_formats::parse_event_table(&tbl_data)?;
        vm.bind_event_table(table);
    }
    let vm = vm;
    let report = vm.run()?;
    let summary = ProbeSummary {
        outcome: report.outcome.clone(),
        detail: report.detail.clone(),
        boot_member: report.boot_member.clone(),
        instructions: report.instructions,
        pump_steps: report.pump_steps,
        text_lines: report.text_lines,
        choices: report.choices,
        script_loads: report.script_loads,
        stubbed_calls: report.stubbed_calls,
        members_visited: report.members_visited.clone(),
        unknown_opcodes: report.unknown_opcodes.clone(),
        opcode_coverage: report.opcode_counts.len(),
    };
    if let Some(parent) = args.out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&args.out, serde_json::to_string_pretty(&report)?)?;
    println!("{}", serde_json::to_string_pretty(&summary)?);
    Ok(())
}
