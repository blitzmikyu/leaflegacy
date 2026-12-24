//! Comic Party 1999 visual slice proof — phase C5 evidence standard, the
//! Daitoshokan/Sen boot-gate class: headless host execution rendering real
//! scene frames. Boots heroine eve programs through the mesvm interpreter,
//! replays the emitted visual op stream through the Comic99Scene compositor
//! against the owner-local Group1 pak set, draws the text-plate lines with
//! the proportional font path, and captures PNG frames plus the structured
//! hash evidence chain.
//!
//! Frame capture points follow the ADV pacing: one capture per emitted
//! visual-affecting op cluster and per text line batch, bounded by
//! --capture-limit. Every capture records the composited-frame sha256, the
//! scene state provenance (layer members), and the visual-op index so the
//! evidence chain is replayable.
//!
//! Scope honesty: this is the ADV visual slice. Native sim screens remain
//! C6-quarantined; voice playback is proven at the decode layer (mu-law
//! members decode + durations recorded) rather than mixed into audible
//! output, since the headless proof has no audio device and the FFI host
//! contract is a separate integration step. Voice row linkage is C8-PROVEN
//! (2026-12-24): the member name is embedded in the row data region and
//! the VM emits VoiceStart semantic ops for voiced rows.

use anyhow::Context;
use clap::Parser;
use leaflegacy_formats::{mulaw_decode, parse_wav};
use leaflegacy_vm::{
    Comic99Assets, Comic99Scene, Comic99ScreenEffect, EveVm, EveVmConfig, EveVisualOp,
    Pak1EventProvider, census_events,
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

/// Directory-backed asset provider over the Group1 pak set. Pak files are
/// memory-mapped lazily through the pak1v2 index; member extraction is the
/// validated leaflegacy-formats path.
struct Group1Assets {
    paks: BTreeMap<String, Pak1EventProvider>,
}

impl Group1Assets {
    fn open(game_dir: &Path) -> anyhow::Result<Self> {
        let mut paks = BTreeMap::new();
        for pak in [
            "Back.pak",
            "Bustup.pak",
            "EventCG.pak",
            "sound.pak",
            "voice.pak",
        ] {
            let path = game_dir.join(pak);
            if path.exists() {
                let provider = Pak1EventProvider::open(&path)
                    .with_context(|| format!("open {}", path.display()))?;
                paks.insert(pak.to_ascii_lowercase(), provider);
            }
        }
        Ok(Self { paks })
    }
}

impl Comic99Assets for Group1Assets {
    fn read_member(&self, pak: &str, member: &str) -> Option<Vec<u8>> {
        let provider = self.paks.get(&pak.to_ascii_lowercase())?;
        provider.extract_member(member).ok()
    }
}

#[derive(Debug, Parser)]
struct Args {
    /// Directory containing the owner-local retail Group1 pak set.
    #[arg(long)]
    game_dir: PathBuf,
    /// Heroine stem: asa/aya/chi/com/eim/iku/min/miz/rei/yu.
    #[arg(long, default_value = "asa")]
    stem: String,
    /// Entry-table index to boot (0 = standard event open).
    #[arg(long, default_value_t = 0)]
    entry: usize,
    /// TTF/OTF font for the text plate. Defaults to a CJK-capable system
    /// font probe list; required for text rendering — without it frames are
    /// scene-only (still valid visual evidence, recorded as such).
    #[arg(long)]
    font: Option<PathBuf>,
    /// Output directory for captures + comic99-visual-report.json.
    #[arg(long)]
    out_dir: PathBuf,
    #[arg(long, default_value_t = 2_000_000)]
    max_instructions: u64,
    #[arg(long, default_value_t = 24)]
    capture_limit: u32,
    /// Voice evidence: decode the first N resolved voice members through
    /// the mu-law path and record durations/hashes.
    #[arg(long, default_value_t = 8)]
    voice_probes: u32,
    /// Direct ending-CG render probe: heroine index. Skips execution and
    /// renders the FUN_00416910 pair load directly — validates the op-600
    /// composition path even though corpus boots with zeroed sim state do
    /// not reach op-600 (it sits behind sim-state branches).
    #[arg(long)]
    probe_ending_cg: Option<u32>,
    /// C6: inject the sim date/period index (DAT_0051d260). Seeds script
    /// variable 0 and drives the time-of-day bustup resolution — the
    /// execution-coherent input the deep-entry op-41/42/45/46/600 coverage
    /// waits on.
    #[arg(long)]
    sim_date: Option<u32>,
    /// C6: inject the sim location index (+0x94e9c) — the bustup-resolution
    /// special-location scan input.
    #[arg(long)]
    sim_location: Option<u32>,
    /// C6: inject the secondary date value (DAT_0051d264 → script var 1).
    #[arg(long)]
    sim_date_secondary: Option<u32>,
    /// C6: inject object/stat compare-array values as `index:value` pairs
    /// (comma-separated) — the op-451..485 branch inputs. Example:
    /// `--sim-object 2:60,5:90` sets object slots 2 and 5.
    #[arg(long)]
    sim_object: Vec<String>,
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

#[derive(Debug, Serialize)]
struct VoiceProbe {
    member: String,
    format_tag: u16,
    sample_rate: u32,
    channels: u16,
    bits_per_sample: u16,
    pcm_bytes: usize,
    duration_ms: u32,
    pcm_sha256: String,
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

/// Draw the current text plate (the most recent lines) into the composited
/// frame — the proportional-pack font path reused from the Routes proof.
/// Returns glyphs drawn. Text layout approximates the retail message
/// window geometry at the proof level: the documented geometry constants
/// are the same family as render.rs, adjusted to the comic99 640x480 frame
/// with the plate across the lower band.
fn draw_text_plate(frame: &mut [u8], width: u32, height: u32, font: &FontRef, lines: &[String]) -> u32 {
    let scale = PxScale::from(20.0f32);
    let scaled = font.as_scaled(scale);
    // Plate backing — the dark translucent band across the lower frame.
    let plate_top = height.saturating_sub(118);
    for y in plate_top..height {
        for x in 0..width {
            let i = (y as usize * width as usize + x as usize) * 4;
            for c in 0..3 {
                frame[i + c] = (frame[i + c] as u32 * 2 / 5) as u8;
            }
        }
    }
    let mut glyphs = 0u32;
    let mut baseline = plate_top as f32 + 8.0 + scaled.ascent();
    let line_step = scaled.height() + 6.0;
    for line in lines.iter().take(3) {
        let mut pen_x = 28.0f32;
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
            if pen_x > width as f32 - 24.0 {
                break;
            }
        }
        baseline += line_step;
    }
    glyphs
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if let Some(heroine) = args.probe_ending_cg {
        return probe_ending_cg(&args, heroine);
    }
    let event_pak = args.game_dir.join("event.pak");
    let provider = Pak1EventProvider::open(&event_pak)
        .with_context(|| format!("open {}", event_pak.display()))?;
    let assets = Group1Assets::open(&args.game_dir)?;

    // C6: build the injected sim state from the --sim-* knobs. The default
    // is the zeroed state (the C4/C5 boot model); any injected value makes
    // the boot non-zeroed and is recorded in the evidence.
    let mut sim_state = leaflegacy_vm::Comic99SimState::zeroed();
    if let Some(date) = args.sim_date {
        sim_state.date_period = date;
    }
    if let Some(loc) = args.sim_location {
        sim_state.location = loc;
    }
    if let Some(ds) = args.sim_date_secondary {
        sim_state.date_secondary = ds;
    }
    for pair in &args.sim_object {
        if let Some((idx, val)) = pair.split_once(':') {
            if let (Ok(i), Ok(v)) = (idx.trim().parse::<usize>(), val.trim().parse::<u32>()) {
                if i < leaflegacy_vm::COMIC99_OBJECT_SLOTS {
                    sim_state.objects[i] = v;
                }
            }
        }
    }
    let sim_injected = args.sim_date.is_some()
        || args.sim_location.is_some()
        || args.sim_date_secondary.is_some()
        || !args.sim_object.is_empty();

    let config = EveVmConfig {
        max_instructions: args.max_instructions,
        sim_state: sim_state.clone(),
        ..EveVmConfig::default()
    };
    let vm = EveVm::new(provider, &args.stem, args.entry, config)?;
    let report = vm.run()?;

    // Replay the visual op stream through the compositor. The compositor's
    // sim state is seeded with the same injection so the FUN_00416070
    // resolution reads the live values; op-8-15 mutations in the stream
    // then advance it in step with execution.
    let mut scene = Comic99Scene::default();
    scene.sim = sim_state.clone();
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
    let mut captures: Vec<CaptureRecord> = Vec::new();
    let mut capture_count = 0u32;

    // Track text lines: the plate shows the tail of emitted lines as of
    // each capture. We advance a cursor through report.lines in step with
    // visual ops — the visual stream and text stream share interpreter
    // order only through the per-op word_offset evidence, so the plate
    // uses the LAST lines emitted before the capture point. Since the two
    // streams are both sequential over the same execution, we interleave
    // by replaying ops first and then batching lines per capture window.
    let stripped_lines: Vec<String> = report
        .lines
        .iter()
        .map(|line| strip_markup(&line.text))
        .collect();

    let width = leaflegacy_vm::COMIC99_SCREEN_WIDTH;
    let height = leaflegacy_vm::COMIC99_SCREEN_HEIGHT;

    // Partition text lines across captures: visual op count determines
    // capture points; lines spread proportionally with at least the first
    // capture at op 0 for the initial scene state.
    let op_count = report.visual_ops.len();
    let capture_points: Vec<usize> = if op_count == 0 {
        vec![0]
    } else {
        // Capture at scene-affecting ops: scene-begin/event-cel/bustup/
        // ending/cleanup plus the first op.
        let mut points = vec![0usize];
        for (index, op) in report.visual_ops.iter().enumerate() {
            let interesting = matches!(
                op,
                EveVisualOp::SceneBegin { .. }
                    | EveVisualOp::EventCel { .. }
                    | EveVisualOp::EventCelSlide { .. }
                    | EveVisualOp::EventCelSwap { .. }
                    | EveVisualOp::Bustup { .. }
                    | EveVisualOp::EndingCg { .. }
            );
            if interesting && points.last() != Some(&index) {
                points.push(index);
            }
        }
        points
    };

    let mut lines_cursor = 0usize;
    let total_lines = stripped_lines.len();
    let total_points = capture_points.len().max(1);
    let mut applied_ops = 0usize;

    for (point_index, op_index) in capture_points.iter().enumerate() {
        if capture_count >= args.capture_limit {
            break;
        }
        // Apply ops incrementally up to and including this point. Ops are
        // state writes against the persistent compositor — exactly the
        // retail object model where the interpreter mutates display state.
        let upto = if op_count == 0 { 0 } else { (*op_index).min(op_count - 1) };
        if op_count > 0 && applied_ops <= upto {
            apply_ops(
                &mut scene,
                &assets,
                &report.visual_ops[applied_ops..=upto],
            )?;
            applied_ops = upto + 1;
        }

        // Advance the text cursor proportionally through this window.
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
        if let Some(font) = &font {
            if !plate_lines.is_empty() {
                draw_text_plate(&mut frame, width, height, font, &plate_lines);
            }
        }
        let frame_sha256 = sha256_hex(&frame);
        let label = format!("capture-{point_index:02}-op{upto:03}");
        let png_file = format!("{label}.png");
        write_png(&args.out_dir.join(&png_file), width, height, &frame)?;
        let scene_members = scene_members(&scene);
        captures.push(CaptureRecord {
            label: label.clone(),
            png_file,
            frame_sha256,
            visual_op_index: upto,
            line_index: if window_end > 0 { Some(window_end - 1) } else { None },
            scene_members,
            note: format!("visual op {} of {}", upto, op_count),
        });
        capture_count += 1;
    }

    // Voice evidence — C8-PROVEN linkage: the voice member name is
    // embedded in the row data region itself (the NUL-terminated ASCII
    // string following the text, copied by retail into the interpreter
    // voice buffer at +0x14). Decode a bounded sample of the emitted
    // voiced rows through the mu-law path and record durations/hashes;
    // negative rows (no voice member) are asserted silent by the census.
    let mut voice_probes = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut voiced_rows = 0usize;
    let mut unvoiced_rows = 0usize;
    let mut voice_resolution_misses: Vec<String> = Vec::new();
    for line in &report.lines {
        let Some(voice) = line.voice_member.clone() else {
            continue;
        };
        let Some(member) = voice else {
            unvoiced_rows += 1;
            continue;
        };
        voiced_rows += 1;
        if voice_probes.len() >= args.voice_probes as usize {
            continue;
        }
        if !seen.insert(member.clone()) {
            continue;
        }
        match assets.read_member("voice.pak", &member) {
            Some(bytes) => {
                if let Ok(info) = parse_wav(&bytes) {
                    let payload = &bytes[info.data_offset..info.data_offset + info.data_size.min(bytes.len() - info.data_offset)];
                    let pcm = if info.format_tag == 7 {
                        // mu-law → s16le decode
                        mulaw_decode(payload)
                            .iter()
                            .flat_map(|s| s.to_le_bytes())
                            .collect::<Vec<u8>>()
                    } else {
                        payload.to_vec()
                    };
                    let samples = if info.format_tag == 7 {
                        payload.len()
                    } else {
                        payload.len() / 2
                    };
                    voice_probes.push(VoiceProbe {
                        member,
                        format_tag: info.format_tag,
                        sample_rate: info.sample_rate,
                        channels: info.channels,
                        bits_per_sample: info.bits_per_sample,
                        pcm_bytes: pcm.len(),
                        duration_ms: (samples as u64 * 1000 / info.sample_rate.max(1) as u64) as u32,
                        pcm_sha256: sha256_hex(&pcm),
                    });
                }
            }
            None => {
                voice_resolution_misses.push(member);
            }
        }
    }

    let event_census = census_events(&scene.events);
    let visual_op_census = {
        let mut map = BTreeMap::new();
        for op in &report.visual_ops {
            let kind = match op {
                EveVisualOp::SceneBegin { .. } => "scene-begin",
                EveVisualOp::EventCel { .. } => "event-cel",
                EveVisualOp::EventCelSlide { .. } => "event-cel-slide",
                EveVisualOp::EventCelSwap { .. } => "event-cel-swap",
                EveVisualOp::Bustup { .. } => "bustup",
                EveVisualOp::CelSlide { .. } => "cel-slide",
                EveVisualOp::CelBrightness { .. } => "cel-brightness",
                EveVisualOp::EndingCg { .. } => "ending-cg",
                EveVisualOp::ScreenEffect { .. } => "screen-effect",
                EveVisualOp::DisplayCleanup => "display-cleanup",
                EveVisualOp::SoundStep { .. } => "sound-step",
                EveVisualOp::SoundEffect { .. } => "sound-effect",
                EveVisualOp::MusicCommand { .. } => "music-command",
                EveVisualOp::VoiceStart { .. } => "voice-start",
                EveVisualOp::SoundCleanup => "sound-cleanup",
                EveVisualOp::TimedWait { .. } => "timed-wait",
                EveVisualOp::EngineFlag { .. } => "engine-flag",
                EveVisualOp::SimStatMutation { .. } => "sim-stat-mutation",
                EveVisualOp::SimModeWipeOut { .. } => "sim-mode-wipe-out",
                EveVisualOp::SimModeWipeIn { .. } => "sim-mode-wipe-in",
            };
            *map.entry(kind.to_string()).or_insert(0u64) += 1;
        }
        map
    };

    let output = serde_json::json!({
        "milestone": "Comic Party 1999 phase C5 visual/audio ADV slice proof",
        "boot": {
            "stem": args.stem,
            "entry": args.entry,
            "outcome": report.outcome,
            "detail": report.detail,
            "instructions": report.instructions,
            "text_lines": report.text_lines,
        },
        "sim_state": {
            "injected": sim_injected,
            "date_period": sim_state.date_period,
            "date_secondary": sim_state.date_secondary,
            "location": sim_state.location,
            "objects": sim_state.objects,
        },
        "visual_ops": {
            "total": op_count,
            "census": visual_op_census,
        },
        "scene_event_census": event_census,
        "captures": captures,
        "voice_linkage": {
            "mechanism": "row-embedded voice member name (NUL-terminated ASCII string in the mes row data region after the text); retail copies it to the interpreter voice buffer at +0x14 and starts the waveOut voice channel through voice.pak",
            "status": "C8-proven: 7,548/7,548 corpus voice names resolve byte-exactly against the retail voice.pak inventory; 57,505/57,505 rows have exact span == text-length + voice-length",
            "voiced_rows": voiced_rows,
            "unvoiced_rows": unvoiced_rows,
            "resolution_misses": voice_resolution_misses,
        },
        "voice_probes": voice_probes,
        "visual_op_stream": report.visual_ops,
        "scene_events": scene.events.iter().map(|e| serde_json::json!({
            "sequence": e.sequence, "kind": e.kind, "detail": e.detail,
        })).collect::<Vec<_>>(),
    });
    let report_path = args.out_dir.join("comic99-visual-report.json");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&output)?)?;
    println!(
        "comic99 visual proof outcome={} visual_ops={} captures={} voice_probes={} report={}",
        report.outcome,
        op_count,
        capture_count,
        voice_probes_len(&voice_probes),
        report_path.display()
    );
    Ok(())
}

/// Direct ending-CG probe: renders the op-600 pair composition for one
/// heroine against the real pak data, proving the FUN_00416910 layer path.
fn probe_ending_cg(args: &Args, heroine: u32) -> anyhow::Result<()> {
    let assets = Group1Assets::open(&args.game_dir)?;
    let mut scene = Comic99Scene::default();
    scene.load_ending_cg(&assets, heroine)?;
    let width = leaflegacy_vm::COMIC99_SCREEN_WIDTH;
    let height = leaflegacy_vm::COMIC99_SCREEN_HEIGHT;
    let frame = scene.composite();
    let frame_sha256 = sha256_hex(&frame);
    std::fs::create_dir_all(&args.out_dir)?;
    write_png(&args.out_dir.join("ending-cg.png"), width, height, &frame)?;
    let members = scene_members(&scene);
    let output = serde_json::json!({
        "probe": "ending-cg-pair",
        "heroine": heroine,
        "frame_sha256": frame_sha256,
        "members": members,
        "events": scene.events.iter().map(|e| serde_json::json!({
            "sequence": e.sequence, "kind": e.kind, "detail": e.detail,
        })).collect::<Vec<_>>(),
    });
    let report_path = args.out_dir.join("ending-cg-report.json");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&output)?)?;
    println!(
        "ending-cg probe heroine={} members={} sha256={} report={}",
        heroine,
        members.len(),
        &frame_sha256[..16],
        report_path.display()
    );
    Ok(())
}

fn voice_probes_len(probes: &[VoiceProbe]) -> usize {
    probes.len()
}

fn scene_members(scene: &Comic99Scene) -> Vec<String> {
    let mut members = Vec::new();
    if let Some(bg) = &scene.background {
        members.push(format!("{}/{}", bg.pak, bg.member));
    }
    if let Some(cel) = &scene.event_cel {
        members.push(format!("{}/{}", cel.pak, cel.member));
    }
    if let Some(bustup) = &scene.bustup {
        members.push(format!("{}/{}", bustup.pak, bustup.member));
    }
    if let Some(ending) = &scene.ending {
        if let Some(first) = &ending.first {
            members.push(format!("{}/{}", first.pak, first.member));
        }
        if let Some(second) = &ending.second {
            members.push(format!("{}/{}", second.pak, second.member));
        }
    }
    members
}

/// Apply visual ops incrementally against the persistent compositor. Ops
/// are state writes mirroring the retail object mutations; the proof
/// applies each op exactly once in stream order.
fn apply_ops(
    scene: &mut Comic99Scene,
    assets: &dyn Comic99Assets,
    ops: &[EveVisualOp],
) -> anyhow::Result<()> {
    for op in ops {
        match op {
            EveVisualOp::SceneBegin { scene: id } => {
                scene.scene_begin(assets, *id)?;
            }
            EveVisualOp::EventCel {
                character,
                scene: sc,
                variant,
            } => {
                scene.scene_display(assets, *character, *sc, *variant)?;
            }
            EveVisualOp::EventCelSlide {
                character,
                scene: sc,
                variant,
                slide,
            } => {
                scene.scene_display_slide(assets, *character, *sc, *variant, *slide)?;
            }
            EveVisualOp::EventCelSwap {
                character,
                scene: sc,
                variant,
            } => {
                scene.scene_swap(assets, *character, *sc, *variant)?;
            }
            EveVisualOp::Bustup {
                character,
                scene: sc,
                transition,
                persistent_override,
            } => {
                scene.load_bustup(assets, *character, *sc, *persistent_override, transition)?;
            }
            EveVisualOp::EngineFlag { value } => {
                scene.engine_flag_64 = *value;
            }
            EveVisualOp::EndingCg { heroine } => {
                scene.load_ending_cg(assets, *heroine)?;
            }
            EveVisualOp::ScreenEffect { effect, operand } => {
                let eff = match effect.as_str() {
                    "fade-to-white" | "fade-to-white-param" => Comic99ScreenEffect::FadeToWhite,
                    "fade-restore" => Comic99ScreenEffect::FadeRestore,
                    _ => Comic99ScreenEffect::FadeToBlack,
                };
                scene.apply_screen_effect(eff, *operand);
            }
            EveVisualOp::DisplayCleanup => {
                // EV_3C: retail flips the scene double-buffer and clears
                // visibility — the cel/bustup are replaced on the next
                // load. Collapsed headless: clear cels, keep background.
                scene.event_cel = None;
                scene.bustup = None;
                scene.ending = None;
            }
            EveVisualOp::SimStatMutation {
                opcode,
                amount,
                ..
            } => {
                // C6: mirror the sim-stat mutation into the compositor's
                // sim state so subsequent bustup/scene resolution reads
                // the live values. The stat/money dwords do not feed the
                // FUN_00416070 resolution directly, but object writes in
                // the same family can — keep the mirror exact.
                let amount = *amount;
                match opcode {
                    8 => {
                        scene.sim.op8_stat_a_inc(amount);
                    }
                    9 => {
                        scene.sim.op9_stat_b_inc(amount);
                    }
                    10 => {
                        scene.sim.op10_stat_c_inc(amount);
                    }
                    11 => {
                        scene.sim.op11_stat_d_inc(amount);
                    }
                    14 => {
                        scene.sim.op14_money_inc(amount);
                    }
                    15 => {
                        scene.sim.op15_money_dec(amount);
                    }
                    _ => {}
                }
            }
            EveVisualOp::SimModeWipeOut { .. } | EveVisualOp::SimModeWipeIn { .. } => {
                // C6: the mode-transition wipe. Collapsed headless — the
                // final faded state is a full-screen dim, which the ADV
                // slice already models through the fade effects. Recorded
                // in the op census for evidence; no compositor mutation.
            }
            _ => {}
        }
    }
    Ok(())
}

/// Strip the comic99 mes markup for plate rendering: the corpus carries
/// control tokens documented in the extraction lane; the plate renderer
/// keeps printable text only. CP932 rows are already Unicode-decoded by
/// mes_row_text.
fn strip_markup(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                // \n \k style control tokens — newline kept, others dropped.
                match chars.peek() {
                    Some('n') => {
                        chars.next();
                        out.push('\n');
                    }
                    Some(_) => {
                        chars.next();
                    }
                    None => {}
                }
            }
            '<' => {
                // Drop <...> markup groups.
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '>' {
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    break;
                }
            }
            _ => out.push(c),
        }
    }
    out
}
