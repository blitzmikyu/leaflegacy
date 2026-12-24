//! present-compare: evidence oracle comparison between a reference
//! document (Godot-host or previous owned-presenter run) and a candidate
//! owned-presenter report. Exit 0 on frames-exact verdicts, 1 on
//! divergence — wireable as a regression gate.

use clap::Parser;
use leaflegacy_present::evidence::compare_reports;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "present-compare")]
#[command(about = "Compare owned-presenter evidence against a reference evidence document")]
struct Args {
    /// Reference evidence JSON (godot-evidence or ffi-driver report).
    reference: PathBuf,
    /// Candidate owned-presenter evidence JSON.
    candidate: PathBuf,
    /// Write the comparison report JSON here (stdout otherwise).
    #[arg(long)]
    out: Option<PathBuf>,
    /// Also require audio counters and event sequence to match for
    /// exit 0 (the strict gate).
    #[arg(long)]
    strict_audio: bool,
}

fn main() {
    let args = Args::parse();
    let reference: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&args.reference).expect("read reference"),
    )
    .expect("parse reference json");
    let candidate: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&args.candidate).expect("read candidate"),
    )
    .expect("parse candidate json");
    let report = compare_reports(
        &reference,
        &candidate,
        &args.reference.display().to_string(),
        &args.candidate.display().to_string(),
    );
    let json = serde_json::to_string_pretty(&report).expect("serialize comparison");
    match &args.out {
        Some(path) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create output directory");
            }
            std::fs::write(path, &json).expect("write comparison");
        }
        None => println!("{json}"),
    }
    println!("verdict: {}", report.verdict);
    let pass = match report.verdict.as_str() {
        "exact-match" => true,
        "frames-exact-audio-divergent" | "frames-exact-audio-counters-divergent" => !args.strict_audio,
        _ => false,
    };
    std::process::exit(if pass { 0 } else { 1 });
}
