//! leaflegacy-boot: headless boot validation harness for the leaflegacy engine.
//!
//! Extracted byte-for-byte from the ethornell-cli `leaf-legacy-boot` subcommand
//! (patches 0088/0089 of the ethornell-rs patch series, frozen at series 0134).
//! The standalone binary is the command itself — the clap subcommand
//! indirection of the host cli is flattened, but the argument surface (long
//! names, defaults, conflicts/requires relations) is preserved exactly.
//!
//! Validates script-archive booting, overlay/pack substitution, and software
//! message rendering for the legacy Leaf family (Routes, Kusari, Comic Party)
//! against owner-local retail game data.

use anyhow::Context;
use clap::Parser;
use leaflegacy_vm::{
    HeadlessConfig, KcapScriptProvider, PackExpectation, TextOverlay, read_pack,
    render_message_software, run_headless_boot, write_rendered_png,
};
use std::path::{Path, PathBuf};

#[derive(Debug, Parser)]
#[command(name = "leaflegacy-boot")]
#[command(about = "Boot a legacy-Leaf script archive headlessly and report validation evidence")]
struct Args {
        /// Retail KCAPv2 script archive, normally SDT.PAK.
        sdt_pak: PathBuf,
        /// Extracted overlay-pack text JSONL such as text/en.jsonl.
        #[arg(long, conflicts_with = "pack")]
        overlay: Option<PathBuf>,
        /// Validated kotohako leaf-legacy zip language pack.
        #[arg(long)]
        pack: Option<PathBuf>,
        /// Optional TTF/OTF override; otherwise a pack font is used.
        #[arg(long)]
        font: Option<PathBuf>,
        /// Render the substituted first message to a deterministic PNG proof.
        #[arg(long)]
        render_png: Option<PathBuf>,
        /// Write the software render/loaded-pack report JSON.
        #[arg(long, requires = "render_png")]
        render_report: Option<PathBuf>,
        #[arg(long, default_value_t = 200_000)]
        max_instructions: u64,
        /// Include the decoded/substituted first message text in the JSON report.
        #[arg(long)]
        include_text: bool,
        /// Write the JSON report to a file instead of stdout.
        #[arg(long)]
        out: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    run_leaf_legacy_boot(
        &args.sdt_pak,
        args.overlay.as_deref(),
        args.pack.as_deref(),
        args.font.as_deref(),
        args.render_png.as_deref(),
        args.render_report.as_deref(),
        args.max_instructions,
        args.include_text,
        args.out.as_deref(),
    )
}

fn run_leaf_legacy_boot(
    sdt_pak: &Path,
    overlay_path: Option<&Path>,
    pack_path: Option<&Path>,
    font_path: Option<&Path>,
    render_png_path: Option<&Path>,
    render_report_path: Option<&Path>,
    max_instructions: u64,
    include_text: bool,
    out: Option<&Path>,
) -> anyhow::Result<()> {
    let provider = KcapScriptProvider::open(sdt_pak)
        .with_context(|| format!("open leaf-legacy script archive {}", sdt_pak.display()))?;
    let pack =
        match pack_path {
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
                Some(read_pack(path, &expectation).with_context(|| {
                    format!("read leaf-legacy language pack {}", path.display())
                })?)
            }
            None => None,
        };
    let overlay = match (&pack, overlay_path) {
        (Some(pack), _) => pack.overlay.clone(),
        (None, Some(path)) => TextOverlay::read_jsonl(path)
            .with_context(|| format!("read leaf-legacy overlay {}", path.display()))?,
        (None, None) => TextOverlay::empty(),
    };
    let needs_message_text =
        include_text || render_png_path.is_some() || render_report_path.is_some();
    let report = run_headless_boot(
        provider,
        overlay,
        HeadlessConfig {
            max_instructions,
            stop_at_first_message: true,
            include_text: needs_message_text,
        },
    )?;

    if let Some(png_path) = render_png_path {
        let message = report
            .first_message
            .as_ref()
            .context("leaf-legacy boot did not produce a first message to render")?;
        let markup_text = message
            .text
            .as_ref()
            .context("leaf-legacy first message text was not captured for rendering")?;
        let (font_data, font_source) = match font_path {
            Some(path) => (
                std::fs::read(path)
                    .with_context(|| format!("read leaf-legacy font {}", path.display()))?,
                path.display().to_string(),
            ),
            None => {
                let font = pack
                    .as_ref()
                    .and_then(|pack| pack.software_font())
                    .context(
                        "software rendering requires a TTF/OTF pack font or an explicit --font",
                    )?;
                (font.data.clone(), font.path.clone())
            }
        };
        let rendered = render_message_software(markup_text, &font_data)
            .context("render leaf-legacy first message")?;
        write_rendered_png(&rendered, png_path)
            .with_context(|| format!("write leaf-legacy render {}", png_path.display()))?;
        if let Some(report_path) = render_report_path {
            if let Some(parent) = report_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let render_output = serde_json::json!({
                "pack": pack.as_ref().map(|pack| pack.report()),
                "font_source": font_source,
                "render": &rendered.report,
            });
            std::fs::write(report_path, serde_json::to_vec_pretty(&render_output)?).with_context(
                || format!("write leaf-legacy render report {}", report_path.display()),
            )?;
        }
        println!(
            "leaf-legacy render png={} glyphs={} coverage={} lines={}/{}",
            png_path.display(),
            rendered.report.glyphs_drawn,
            rendered.report.coverage_pixels,
            rendered.report.rendered_lines,
            rendered.report.logical_lines
        );
    }

    let json = serde_json::to_string_pretty(&report)?;
    if let Some(path) = out {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, json.as_bytes())
            .with_context(|| format!("write leaf-legacy report {}", path.display()))?;
        println!(
            "leaf-legacy boot outcome={} final_member={} instructions={} first_message={} report={}",
            report.outcome,
            report.final_member,
            report.instructions_executed,
            report.first_message.is_some(),
            path.display()
        );
    } else {
        println!("{json}");
    }
    Ok(())
}

