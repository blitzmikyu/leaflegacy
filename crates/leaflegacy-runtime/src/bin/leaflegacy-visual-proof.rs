use anyhow::Context;
use clap::Parser;
use leaflegacy_runtime::{VisualBootConfig, run_visual_boot};
use leaflegacy_vm::{KcapScriptProvider, PackExpectation, TextOverlay, read_pack};
use std::path::PathBuf;

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing the owner-local retail BAK.PAK and GRP.PAK files.
    #[arg(long)]
    game_dir: PathBuf,
    /// Retail KCAPv2 script archive. Defaults to game-dir/SDT.PAK.
    #[arg(long)]
    sdt_pak: Option<PathBuf>,
    /// Validated kotohako leaf-legacy zip language pack.
    #[arg(long, conflicts_with = "overlay")]
    pack: Option<PathBuf>,
    /// Extracted overlay text JSONL control input.
    #[arg(long)]
    overlay: Option<PathBuf>,
    /// Explicit TTF/OTF font override. Otherwise a pack font is required.
    #[arg(long)]
    font: Option<PathBuf>,
    /// Directory for capture PNGs and visual-proof-report.json.
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value_t = 200_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 64)]
    input_advances: u32,
    #[arg(long, default_value_t = 32)]
    capture_limit: u32,
    #[arg(long, default_value_t = 2)]
    msg_wait: u32,
    #[arg(long, default_value_t = 500000)]
    max_frames: u64,
    #[arg(long, default_value_t = 25)]
    wait_frame: u32,
    /// Choice row to select at every presented choice (0-based, clamped).
    /// When omitted the proof stops at the first choice presented.
    #[arg(long)]
    choice_index: Option<u32>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let sdt_pak = args.sdt_pak.unwrap_or_else(|| args.game_dir.join("SDT.PAK"));
    let provider = KcapScriptProvider::open(&sdt_pak)
        .with_context(|| format!("open leaf-legacy script archive {}", sdt_pak.display()))?;
    let pack = match &args.pack {
        Some(path) => {
            let required_file_name = sdt_pak
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("SDT.PAK")
                .to_string();
            let expectation = PackExpectation {
                profile: "kcap-routes".to_string(),
                game: "routes-dvd-jp".to_string(),
                required_file_name,
                required_size: provider.archive_bytes().len() as u64,
                required_sha256: provider.archive_sha256(),
            };
            Some(
                read_pack(path, &expectation)
                    .with_context(|| format!("read leaf-legacy pack {}", path.display()))?,
            )
        }
        None => None,
    };
    let overlay = match (&pack, &args.overlay) {
        (Some(pack), _) => pack.overlay.clone(),
        (None, Some(path)) => TextOverlay::read_jsonl(path)
            .with_context(|| format!("read leaf-legacy overlay {}", path.display()))?,
        (None, None) => TextOverlay::empty(),
    };
    let (font_data, font_source) = match &args.font {
        Some(path) => (
            std::fs::read(path).with_context(|| format!("read font {}", path.display()))?,
            path.display().to_string(),
        ),
        None => {
            let font = pack
                .as_ref()
                .and_then(|pack| pack.software_font())
                .context("visual proof requires a TTF/OTF pack font or --font")?;
            (font.data.clone(), font.path.clone())
        }
    };

    let output = run_visual_boot(
        &args.game_dir,
        &sdt_pak,
        overlay,
        &font_data,
        VisualBootConfig {
            max_instructions: args.max_instructions,
            max_frames: args.max_frames,
            input_advances: args.input_advances,
            capture_limit: args.capture_limit,
            choice_index: args.choice_index,
            max_choices: 8,
            msg_wait: args.msg_wait,
            wait_frame: args.wait_frame,
            profile_override: None,
        },
    )?;
    std::fs::create_dir_all(&args.out_dir)?;
    let mut png_files = Vec::new();
    for capture in &output.captures {
        let file_name = format!("{}.png", capture.label);
        let path = args.out_dir.join(&file_name);
        capture
            .frame
            .write_png(&path)
            .with_context(|| format!("write visual capture {}", path.display()))?;
        png_files.push(file_name);
    }
    let report = serde_json::json!({
        "pack": pack.as_ref().map(|pack| pack.report()),
        "font_source": font_source,
        "png_files": png_files,
        "visual": output.report,
    });
    let report_path = args.out_dir.join("visual-proof-report.json");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&report)?)
        .with_context(|| format!("write visual report {}", report_path.display()))?;
    println!(
        "leaf-legacy visual proof outcome={} instructions={} captures={} report={}",
        output.report.outcome,
        output.report.headless.instructions_executed,
        output.captures.len(),
        report_path.display()
    );
    Ok(())
}
