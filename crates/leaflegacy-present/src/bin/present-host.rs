//! present-host: the owned host-headless presenter driver.
//!
//! Runs the scripted evidence drive against owner-local retail game
//! files and writes the JSON evidence report — the exact regression-
//! oracle shape the Godot host's evidence mode produces, now produced
//! by the owned presentation module with zero Godot involvement.

use clap::Parser;
use leaflegacy_present::session_host::{HostConfig, run_host};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "present-host")]
#[command(about = "Drive a leaflegacy session through the owned presentation module and write evidence")]
struct Args {
    /// Directory containing the owner-local retail BAK.PAK/GRP.PAK files.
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
    /// Retail msg_wait config 0..3.
    #[arg(long, default_value_t = 2)]
    msg_wait: u32,
    /// Choice row to select whenever a choice is presented.
    #[arg(long, default_value_t = 0)]
    choice_index: u32,
    #[arg(long, default_value_t = 8)]
    max_choices: u32,
    /// Output path for the JSON evidence report (stdout otherwise).
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long, default_value_t = 64)]
    capture_limit: u32,
    /// Host-writable save directory passed to the session.
    #[arg(long)]
    save_dir: Option<PathBuf>,
    /// Disable the owned audio mixer consumption of the drain rows.
    #[arg(long)]
    no_audio: bool,
    /// Dump PNG captures of stop frames into this directory.
    #[arg(long)]
    capture_dir: Option<PathBuf>,
    /// Explicit generation descriptor: kcap-routes | kusari |
    /// aruruu-launcher | aruruu-routes-mini. Required for
    /// Aruruu-generation corpora (LAC auto-detection misfires).
    #[arg(long)]
    profile: Option<String>,
}

fn main() {
    let args = Args::parse();
    let font = std::fs::read(&args.font).expect("read font file");
    let config = HostConfig {
        game_dir: args.game_dir.clone(),
        sdt_pak: args.sdt_pak.clone(),
        font,
        save_dir: args.save_dir.clone(),
        msg_wait: args.msg_wait,
        input_advances: args.input_advances,
        choice_index: args.choice_index,
        max_choices: args.max_choices,
        capture_limit: args.capture_limit,
        audio_enabled: !args.no_audio,
        capture_dir: args.capture_dir.clone(),
        profile_override: args
            .profile
            .as_deref()
            .map(|selector| match leaflegacy_formats::SdtProfile::from_selector(selector) {
                Some(profile) => profile,
                None => {
                    eprintln!("unknown profile {selector}");
                    std::process::exit(2);
                }
            }),
        ..HostConfig::default()
    };
    let report = match run_host(&config) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("host drive failed: {error}");
            std::process::exit(1);
        }
    };
    let json = serde_json::to_string_pretty(&report).expect("serialize report");
    match args.out {
        Some(path) => {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create output directory");
            }
            std::fs::write(&path, json).expect("write report");
            println!(
                "present-host outcome={} stops={} frames={} captures={} report={}",
                report.outcome,
                report.total_stops,
                report.frames_pumped,
                report.captures.len(),
                path.display()
            );
        }
        None => println!("{json}"),
    }
}
