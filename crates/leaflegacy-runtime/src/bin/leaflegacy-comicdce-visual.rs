//! Comic Party DCE visual slice proof — phase D4 evidence standard: headless
//! host execution rendering real scene frames. Boots SPT scene scripts
//! through the sptvm interpreter, replays the emitted visual op stream
//! through the DceScene compositor against the owner-local AR1 archive set,
//! draws the text-plate lines with the proportional font path, and captures
//! PNG frames plus the structured hash evidence chain.
//!
//! Frame capture points follow the ADV pacing: captures at scene-affecting
//! visual ops (background/event-cel/pose loads) plus text-line progression,
//! bounded by --capture-limit. Every capture records the composited-frame
//! sha256, the scene state provenance (layer members), and the visual-op
//! index so the evidence chain is replayable.
//!
//! Scope honesty: this is the ADV visual slice. Native sim screens remain
//! D5-quarantined; voice/audio playback is linkage-resolved (member stems
//! recorded per line) rather than decoded — Ogg decode is host presentation
//! work outside the headless proof. Animation intermediates (window fades,
//! pans, shakes) collapse to final state — the documented approximation
//! boundary shared with the comic99 C5 lane.

use anyhow::Context;
use clap::Parser;
use leaflegacy_vm::{
    Ar10ScriptProvider, DceAssets, DceScene, DceWindowChrome, SptVm, SptVmConfig, SptVisualOp,
    census_dce_events,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Archive-set-backed asset provider over the AR1 media archives. Archives
/// are memory-resident for the proof run (the corpus volumes are 30-200 MB;
/// the probe reads members through the validated AR10 extraction path).
struct Ar1Assets {
    archives: BTreeMap<String, Ar10ScriptProvider>,
}

impl Ar1Assets {
    fn open(game_dir: &Path) -> anyhow::Result<Self> {
        let mut archives = BTreeMap::new();
        for archive in ["BG.AR1", "BUSTUP.AR1", "EVENT.AR1"] {
            let path = game_dir.join(archive);
            if path.exists() {
                let provider = Ar10ScriptProvider::open(&path)
                    .with_context(|| format!("open {}", path.display()))?;
                archives.insert(archive.to_ascii_uppercase(), provider);
            }
        }
        Ok(Self { archives })
    }
}

impl DceAssets for Ar1Assets {
    fn read_member(&self, archive: &str, member: &str) -> Option<Vec<u8>> {
        let provider = self.archives.get(&archive.to_ascii_uppercase())?;
        provider.extract_member(member).ok()
    }
}

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing SCRIPT.AR1 and the media archives.
    #[arg(long)]
    game_dir: PathBuf,
    /// Boot member name, with or without the .SPT extension.
    #[arg(long, default_value = "EVaya001_1")]
    boot_script: String,
    /// Bind EVENTF~1.TBL for cross-script load resolution.
    #[arg(long)]
    bind_event_table: bool,
    /// TTF/OTF font for the text plate.
    #[arg(long)]
    font: Option<PathBuf>,
    /// Output directory for captures + comicdce-visual-report.json.
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value_t = 500_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 24)]
    capture_limit: u32,
    #[arg(long, default_value_t = 0)]
    choice_index: usize,
    /// Seed the pose-variation table at the given calendar month
    /// (FUN_0043e990 semantics); 0 disables seeding (legacy zeroed boot).
    #[arg(long, default_value_t = 4)]
    seed_month: u32,
    /// Enable the native op-48 keywait interaction state (parks counted in
    /// evidence; the run loop auto-confirms after one parked pump).
    #[arg(long)]
    native_keywait: bool,
}

#[derive(Debug, Serialize)]
struct CaptureRecord {
    label: String,
    png_file: String,
    frame_sha256: String,
    visual_op_index: usize,
    line_index: Option<usize>,
    scene_members: Vec<String>,
    note: String,
}

fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image::save_buffer_with_format(
        path,
        rgba,
        width,
        height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .with_context(|| format!("write PNG {}", path.display()))?;
    Ok(())
}

/// Draw the text plate into the composited frame. The DCE print machine is
/// the 21-column × 3-row fixed grid (the print-machine recovery in the D2
/// lane: 63 glyphs per page). The proof plate models that geometry: a
/// backing band across the lower frame with up to 3 rows of text, glyphs
/// drawn proportionally — the documented proof-level approximation of the
/// retail message-window chrome.
fn draw_text_plate(frame: &mut [u8], width: u32, height: u32, font: &FontRef, lines: &[String], chrome: &DceWindowChrome, visible: bool) -> u32 {
    let scale = PxScale::from(20.0f32);
    let scaled = font.as_scaled(scale);
    // Phase-D5: the procedural retail window chrome (dark translucent band,
    // final-state of the +0x2a660 fade ramp) replaces the D4 flat 2/5
    // darkening — same geometry, retail-modeled backing color and the
    // border line.
    chrome.apply(frame, width, height, visible);
    let plate_top = height.saturating_sub(112);
    let mut glyphs = 0u32;
    let mut baseline = plate_top as f32 + 8.0 + scaled.ascent();
    let line_step = scaled.height() + 8.0;
    for line in lines.iter().take(3) {
        let mut pen_x = 32.0f32;
        for character in line.chars() {
            let id = scaled.glyph_id(character);
            let advance = scaled.h_advance(id);
            let glyph = id.with_scale_and_position(scale, point(pen_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, coverage| {
                    let ax = bounds.min.x as i64 + i64::from(gx);
                    let ay = bounds.min.y as i64 + i64::from(gy);
                    if ax < 0 || ay < 0 || ax >= i64::from(width) || ay >= i64::from(height) {
                        return;
                    }
                    if coverage <= 0.02 {
                        return;
                    }
                    let i = (ay as usize * width as usize + ax as usize) * 4;
                    let a = coverage.clamp(0.0, 1.0);
                    for c in 0..3 {
                        frame[i + c] = (240.0 * a + frame[i + c] as f32 * (1.0 - a)) as u8;
                    }
                });
                glyphs += 1;
            }
            pen_x += advance;
            if pen_x > width as f32 - 28.0 {
                break;
            }
        }
        baseline += line_step;
    }
    glyphs
}

/// Strip the DCE printable-ASCII markup dialect for plate rendering. The
/// dialect (print-machine recovery, D2 lane): `r` line break, `l/n/s` glyph
/// sizes, `k/q` kinsoku controls, `w` wait, `%` substitution family. The
/// control letters are markup when adjacent to non-ASCII text — the corpus
/// shape shows them embedded directly in the cp932 stream (e.g.
/// `……。rありがたいなあ。rあとで`). Lone ASCII letters inside ASCII runs
/// are kept verbatim.
fn strip_markup(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let c = chars[index];
        if c == '%' {
            // %f0..%f7 player-name substitution family + %b/%c numeric:
            // substitute a placeholder since the sim-layer name entry is
            // out of scope for the ADV slice.
            index += 1;
            if index < chars.len() {
                index += 1;
                if index < chars.len() && chars[index].is_ascii_digit() {
                    index += 1;
                }
            }
            out.push('○');
            continue;
        }
        if matches!(c, 'r' | 'l' | 'n' | 's' | 'k' | 'q' | 'w') {
            // Markup when adjacent to non-ASCII (cp932 text) on either side.
            let prev_text = index > 0 && !chars[index - 1].is_ascii();
            let next_text = index + 1 < chars.len() && !chars[index + 1].is_ascii();
            // Also markup at the very start before cp932 text.
            let start_markup = index == 0 && next_text;
            if prev_text || next_text || start_markup {
                if c == 'r' {
                    out.push(' ');
                }
                index += 1;
                continue;
            }
        }
        out.push(c);
        index += 1;
    }
    out
}

fn scene_members(scene: &DceScene) -> Vec<String> {
    let mut members = Vec::new();
    if let Some(bg) = &scene.background {
        members.push(format!("{}/{}", bg.archive, bg.member));
    }
    if let Some(cel) = &scene.event_cel {
        members.push(format!("{}/{}", cel.archive, cel.member));
    }
    if let Some(bustup) = &scene.bustup {
        members.push(format!("{}/{}", bustup.body.archive, bustup.body.member));
    }
    members
}

fn apply_ops(scene: &mut DceScene, assets: &dyn DceAssets, ops: &[SptVisualOp]) -> anyhow::Result<()> {
    for op in ops {
        match op {
            SptVisualOp::Background { bg, variant } => {
                scene.background_select(assets, *bg, *variant)?;
            }
            SptVisualOp::EventCel {
                character,
                scene: sc,
                slot,
                pan,
            } => {
                scene.event_cel_load(assets, *character, *sc, *slot, *pan)?;
            }
            SptVisualOp::CelPan { to, .. } => {
                // Final-state collapsed: the pan ends at the target.
                scene.cel_pan = *to;
                if let Some(cel) = &mut scene.event_cel {
                    // Re-position: retail redraws at the panned offset.
                    cel.y = -to;
                }
            }
            SptVisualOp::CelPanSpeed { .. } => {}
            SptVisualOp::Pose {
                character,
                pose,
                variation,
            } => {
                scene.pose_load(assets, *character, *pose, *variation)?;
            }
            SptVisualOp::PoseVariation { .. } => {}
            SptVisualOp::WindowTransition { show } => {
                scene.window_transition(*show);
            }
            SptVisualOp::WindowTransitionSpeed { show, .. } => {
                scene.window_transition(*show);
            }
            SptVisualOp::Shake { active } => {
                scene.shake = *active;
            }
            SptVisualOp::Brightness { value } => {
                scene.set_brightness(*value);
            }
            SptVisualOp::BustupReset => {
                scene.bustup = None;
            }
            SptVisualOp::MessageClear { .. }
            | SptVisualOp::Music { .. }
            | SptVisualOp::SoundEffect { .. }
            | SptVisualOp::SoundStop
            | SptVisualOp::VoiceStop => {}
        }
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let script_ar1 = args.game_dir.join("SCRIPT.AR1");
    let provider = Ar10ScriptProvider::open(&script_ar1)
        .with_context(|| format!("open {}", script_ar1.display()))?;
    let assets = Ar1Assets::open(&args.game_dir)?;

    let config = SptVmConfig {
        max_instructions: args.max_instructions,
        choice_index: args.choice_index,
        native_keywait: args.native_keywait,
        seed_month: if args.seed_month == 0 { None } else { Some(args.seed_month) },
        ..SptVmConfig::default()
    };
    let mut vm = SptVm::new(provider, &args.boot_script, config)?;
    if args.bind_event_table {
        let tbl_data = std::fs::read(args.game_dir.join("EVENTF~1.TBL"))?;
        let table = leaflegacy_formats::parse_event_table(&tbl_data)?;
        vm.bind_event_table(table);
    }
    let report = vm.run()?;

    let mut scene = DceScene::default();
    scene.window_visible = true;
    let font_data = match &args.font {
        Some(path) => Some(std::fs::read(path)?),
        None => None,
    };
    let font = match &font_data {
        Some(bytes) => Some(
            FontRef::try_from_slice(bytes).map_err(|e| anyhow::anyhow!("font parse: {e}"))?,
        ),
        None => None,
    };

    std::fs::create_dir_all(&args.out_dir)?;
    let stripped_lines: Vec<String> = report.lines.iter().map(|line| strip_markup(&line.text)).collect();

    let width = leaflegacy_vm::DCE_SCREEN_WIDTH;
    let height = leaflegacy_vm::DCE_SCREEN_HEIGHT;

    let op_count = report.visual_ops.len();
    let capture_points: Vec<usize> = if op_count == 0 {
        vec![0]
    } else {
        let mut points = vec![0usize];
        for (index, op) in report.visual_ops.iter().enumerate() {
            let interesting = matches!(
                op,
                SptVisualOp::Background { .. } | SptVisualOp::EventCel { .. } | SptVisualOp::Pose { .. }
            );
            if interesting && points.last() != Some(&index) {
                points.push(index);
            }
        }
        // always include the final state
        if points.last() != Some(&(op_count - 1)) {
            points.push(op_count - 1);
        }
        points
    };

    let mut captures: Vec<CaptureRecord> = Vec::new();
    let mut capture_count = 0u32;
    let mut lines_cursor = 0usize;
    let total_lines = stripped_lines.len();
    let total_points = capture_points.len().max(1);
    let mut applied_ops = 0usize;

    for (point_index, op_index) in capture_points.iter().enumerate() {
        if capture_count >= args.capture_limit {
            break;
        }
        let upto = if op_count == 0 { 0 } else { (*op_index).min(op_count - 1) };
        if op_count > 0 && applied_ops <= upto {
            apply_ops(&mut scene, &assets, &report.visual_ops[applied_ops..=upto])?;
            applied_ops = upto + 1;
        }

        let target_lines = if total_points > 1 {
            total_lines * (point_index + 1) / total_points
        } else {
            total_lines.min(3)
        };
        let window_end = target_lines.min(total_lines);
        let plate_lines: Vec<String> = stripped_lines[lines_cursor..window_end]
            .iter()
            .rev()
            .take(3)
            .rev()
            .cloned()
            .collect();
        lines_cursor = window_end;

        let mut frame = scene.composite();
        let chrome = DceWindowChrome::default();
        if let Some(font) = &font {
            if !plate_lines.is_empty() && scene.window_visible {
                draw_text_plate(&mut frame, width, height, font, &plate_lines, &chrome, scene.window_visible);
            }
        }
        let frame_sha256 = sha256_hex(&frame);
        let label = format!("capture-{point_index:02}-op{upto:03}");
        let png_file = format!("{label}.png");
        write_png(&args.out_dir.join(&png_file), width, height, &frame)?;
        captures.push(CaptureRecord {
            label: label.clone(),
            png_file,
            frame_sha256,
            visual_op_index: upto,
            line_index: if window_end > 0 { Some(window_end - 1) } else { None },
            scene_members: scene_members(&scene),
            note: format!("visual op {} of {}", upto, op_count),
        });
        capture_count += 1;
    }

    let event_census = census_dce_events(&scene.events);
    let visual_op_census = {
        let mut map = BTreeMap::new();
        for op in &report.visual_ops {
            let kind = match op {
                SptVisualOp::Background { .. } => "background",
                SptVisualOp::EventCel { .. } => "event-cel",
                SptVisualOp::CelPan { .. } => "cel-pan",
                SptVisualOp::CelPanSpeed { .. } => "cel-pan-speed",
                SptVisualOp::Pose { .. } => "pose",
                SptVisualOp::PoseVariation { .. } => "pose-variation",
                SptVisualOp::WindowTransition { .. } => "window-transition",
                SptVisualOp::WindowTransitionSpeed { .. } => "window-transition-speed",
                SptVisualOp::Shake { .. } => "shake",
                SptVisualOp::Brightness { .. } => "brightness",
                SptVisualOp::MessageClear { .. } => "message-clear",
                SptVisualOp::BustupReset => "bustup-reset",
                SptVisualOp::Music { .. } => "music",
                SptVisualOp::SoundEffect { .. } => "sound-effect",
                SptVisualOp::SoundStop => "sound-stop",
                SptVisualOp::VoiceStop => "voice-stop",
            };
            *map.entry(kind.to_string()).or_insert(0u64) += 1;
        }
        map
    };

    let output = serde_json::json!({
        "milestone": "Comic Party DCE phase D4 visual ADV slice proof",
        "boot": {
            "script": args.boot_script,
            "outcome": report.outcome,
            "detail": report.detail,
            "instructions": report.instructions,
            "text_lines": report.text_lines,
        },
        "interaction": {
            "native_keywait": args.native_keywait,
            "keywait_parks": report.keywait_parks,
            "pose_variation_seed": report.pose_variation_seed,
        },
        "visual_ops": {
            "total": op_count,
            "census": visual_op_census,
        },
        "scene_event_census": event_census,
        "captures": captures,
        "visual_op_stream": report.visual_ops,
        "scene_events": scene.events.iter().map(|e| serde_json::json!({
            "sequence": e.sequence, "kind": e.kind, "detail": e.detail,
        })).collect::<Vec<_>>(),
        "voice_linkage": report.lines.iter()
            .filter(|l| l.voice_stem.is_some())
            .take(8)
            .map(|l| serde_json::json!({
                "stem": l.voice_stem, "text": l.text.chars().take(24).collect::<String>(),
            }))
            .collect::<Vec<_>>(),
    });
    let report_path = args.out_dir.join("comicdce-visual-report.json");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&output)?)?;
    println!(
        "comicdce visual proof outcome={} visual_ops={} captures={} report={}",
        report.outcome,
        op_count,
        capture_count,
        report_path.display()
    );
    Ok(())
}
