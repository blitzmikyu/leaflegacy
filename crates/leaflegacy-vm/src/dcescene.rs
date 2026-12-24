// Comic Party DCE visual slice — the scene composition state machine
// implementing the retail display semantics reversed from COMIPART.EX_ in
// the 2026-12-24 D4 lane. This is the ADV visual layer: background loads
// (op-19/FUN_004030a0), event-CG cel loads (op-20/21/22 — FUN_00403390),
// the pose bustup stack (op-31/32/33 — FUN_00403990 with the multi-frame
// body+eye+mouth cz10 layout), window transitions, and brightness effects.
//
// Architectural ground truth from the decompilation (see
// docs/leaflegacy-comicdce-support.md §8 for the full recovery narrative):
//
// - The screen is 640x480 RGBA. Composition is painter-ordered: the scene
//   double-buffer takes the background first (FUN_004348f0 opaque blit),
//   then the event cel / pose bustup through FUN_00434ac0 — the MMX
//   alpha-blended blit (source-over with per-pixel source alpha).
//
// - cz10 images carry a per-frame position table: the frame-header u32 at
//   offset +4 of each 16-byte entry packs the screen-space position as two
//   u16s (low = x, high = y). BG frames are full-screen 640x480 at (0,0).
//   Bustup cz1 members carry exactly five frames: f0 the body cel at its
//   screen position, f1/f2 the eye-animation cels, f3/f4 the mouth cels —
//   all at absolute screen positions baked into the member (empirically
//   verified across BUSTUP.AR1: body positions center-bottom, eye cels at
//   face coordinates).
//
// - FUN_004030a0 (op-19) resolves `bg%03d.cz1` in BG.AR1; ids 0x13..=0x15
//   use the time-of-day variant `bg%03d_%d.cz1` with the variant selected
//   by the calendar month byte (0xa/0xb -> 1, 0xc or <4 -> 2, else plain).
//   Ids 0x34/0x35 are solid-fill specials (black/white). The corpus proof
//   shows op19 operands up to 89 distinct ids; member presence governs the
//   fallback chain documented in scene_begin.
//
// - FUN_00403390 (op-20/21/22) resolves `{stem}ev{scene:02}{suffix}.cz1`
//   in EVENT.AR1: the stem table is indexed by operand0 (1-based into the
//   event-cel stem table — [miz,min,yu,eim,aya,asa,rei,chi,iku,kuh,ban,
//   suz,AAA,ota,sub,onn,onb,onc,ona] recovered from the stack-copy layout
//   in the disassembly), and the suffix is the identity `_N` string for
//   operand2 >= 2, empty for 0 (the byte-copy analysis in the lane docs).
//   The cel draws panned vertically by the op-21 param / op-23 pan state —
//   collapsed headless to the final position.
//
// - FUN_00403990 (op-31/32/33) resolves `{stem}{pose:02}_{variation}.cz1`
//   in BUSTUP.AR1 using the pose stem table [XXX,miz,min,yu,eim,aya,asa,
//   rei,chi,iku,kuh,ban,suz,mak,ota,sub,onn,onb,onc,ona,ter] indexed by
//   the remapped pose id (0x2b..0x39 -> -0x1b, >= 0x3a -> 0x14). The
//   five-frame member composites body + eye + mouth at their baked
//   positions; pose operand 0 (or negative) hides the bustup.
//
// - Window/message machinery: op-37/38/43/44 drive the text-window
//   show/hide fades; the headless slice tracks visibility for the text
//   plate. op-45/46 screen shake and op-49/50 brightness are final-state
//   modeled — animation intermediates are the documented approximation
//   boundary, same standard as the comic99 C5 lane.

use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{Cz10Image, cz10_frame_count, decode_cz10};
use serde::Serialize;
use std::collections::BTreeMap;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

pub const DCE_SCREEN_WIDTH: u32 = 640;
pub const DCE_SCREEN_HEIGHT: u32 = 480;

/// The pose-loader stem table (FUN_00403990), indexed by the remapped pose
/// id. Recovered from the retail binary's stack-copy instruction layout in
/// the D4 lane — the file-order string region at 0x4cc1b8..0x4cc203 is
/// reversed by the copy, and the effective index order is disassembly-
/// proven. Index 0 is the 'XXX' sentinel (unused/absent pose), index 3 is
/// the 2-char 'yu' stem.
pub const DCE_POSE_STEMS: [&str; 21] = [
    "XXX", "miz", "min", "yu", "eim", "aya", "asa", "rei", "chi", "iku", "kuh", "ban", "suz",
    "mak", "ota", "sub", "onn", "onb", "onc", "ona", "ter",
];

/// The event-cel loader stem table (FUN_00403390), indexed by operand0 - 1
/// (the call passes param_1 - 1). Recovered from the same copy analysis;
/// note this table is NOT identical to the pose table — rei/chi/iku sit at
/// 6/7/8 here, and 'AAA' occupies index 12.
pub const DCE_EVENT_STEMS: [&str; 19] = [
    "miz", "min", "yu", "eim", "aya", "asa", "rei", "chi", "iku", "kuh", "ban", "suz", "AAA",
    "ota", "sub", "onn", "onb", "onc", "ona",
];

/// The pak-member provider the compositor reads through. Implemented by the
/// visual proof over the owner-local AR1 set; kept trait-small so tests can
/// inject fixtures.
pub trait DceAssets {
    /// Returns the member payload of the named archive, or None when absent.
    fn read_member(&self, archive: &str, member: &str) -> Option<Vec<u8>>;
}

// ---------------------------------------------------------------------------
// Phase-D5: FRAME.AR1 / CHIP.AR1 inventory recovery
//
// The D4 lane left both archives unwired. The D5 inventory decode establishes
// their content map exactly (evidence: the chrome census in
// evidence/comicdce-visual-0002/):
//
// - FRAME.AR1 is the UI-art archive for the NATIVE SCREENS, not the ADV
//   message window: `title`/`ti_*` sheets (title screen), `book01..15` (the
//   doujin book-status screen page art), `cg_*` (CG-mode thumbnails),
//   `map0..5` (the map-movement screens — Chip-generation content mirrored
//   into CHIP.AR1), `draw`/`typemoji` (drawing/typing minigames),
//   `comipa`/`comipa2` (convention screens), `action`/`appli`/`param`
//   (status/schedule screens), `binding`/`guest*` (bookbinding/guest),
//   `bg` (the system-menu red logo wallpaper), `common` (the shared system
//   sprite sheet: heroine face icons, digits, yes/no prompts, config labels
//   — visually verified).
// - CHIP.AR1 is the map-movement screen archive (cbg* backgrounds and chip
//   sprites) plus the CPChip.exe authoring artifact.
//
// The ADV text window does NOT come from either archive: retail draws it
// procedurally — a dark translucent band across the lower frame gated by the
// window-visibility fade state machine (sim+0x2a65c/2a660/2a664: the alpha
// ramps 0..=0xff at (10-arg)*2 frame speed through FUN_0043d9f0, the window
// show/hide ops writing the state through FUN_0043db80/3dbc0). The D5
// chrome layer models exactly that: the band alpha-composited over the
// composited scene at the reversed opacity, the retail geometry (the print
// machine's 21x3 grid in the lower quarter of the 640x480 frame).
//
// Scope honesty: the native-screen consumption of the FRAME/CHIP sheets
// (which region of `common.cz1` backs which button) is native-screen work —
// this lane wires the ADV-visible chrome only, and records the inventory.

/// The procedural ADV message-window model (D5 recovery): retail geometry
/// and alpha semantics for the text band the print machine renders into.
/// The window occupies the lower frame band; the fade state machine ramps
/// the backing alpha to 0xff opaque-dark while visible.
#[derive(Debug, Clone)]
pub struct DceWindowChrome {
    /// Top edge of the window band in screen pixels.
    pub top: u32,
    /// Backing fill color (retail: dark navy-black translucent).
    pub rgb: (u8, u8, u8),
    /// Backing opacity numerator over 5 (the composited darkening ratio).
    pub alpha_num: u8,
    /// Whether the thin bright border line is drawn (retail-correct).
    pub border: bool,
}

impl Default for DceWindowChrome {
    fn default() -> Self {
        Self {
            // The print machine's 3-row grid at the retail glyph pitch puts
            // the text baseline block in the lower ~112 px; the band covers
            // it with a small margin — matches the D4 plate geometry, now
            // documented as the procedural retail model.
            top: 368,
            rgb: (8, 8, 24),
            alpha_num: 3,
            border: true,
        }
    }
}

impl DceWindowChrome {
    /// Composite the window band into the frame (call after scene layers,
    /// before text glyphs). `visible` is the op-37/38 window state; the
    /// fade ramp is final-state collapsed like every DCE animation.
    pub fn apply(&self, frame: &mut [u8], width: u32, height: u32, visible: bool) {
        if !visible {
            return;
        }
        let width_us = width as usize;
        let top = self.top.min(height);
        for y in top..height {
            for x in 0..width {
                let i = (y as usize * width_us + x as usize) * 4;
                for c in 0..3 {
                    let backing = self.rgb.0 as u32; // per-channel below
                    let _ = backing;
                    let channel = match c {
                        0 => self.rgb.0,
                        1 => self.rgb.1,
                        _ => self.rgb.2,
                    } as u32;
                    frame[i + c] = ((channel * self.alpha_num as u32
                        + frame[i + c] as u32 * (5 - self.alpha_num as u32))
                        / 5) as u8;
                }
            }
        }
        if self.border && top > 0 && top < height {
            // One-pixel lighter separator line at the band top edge.
            for x in 0..width {
                let i = (top as usize * width_us + x as usize) * 4;
                for c in 0..3 {
                    frame[i + c] = frame[i + c].saturating_add(48);
                }
            }
        }
    }
}

/// One composited image layer: the decoded frame plus its screen position.
#[derive(Debug, Clone)]
pub struct DceLayer {
    pub image: Cz10Image,
    /// Screen-space position from the cz10 frame table (or the pan state
    /// for the event cel's vertical slide).
    pub x: i32,
    pub y: i32,
    /// Provenance: archive/member the layer was loaded from.
    pub archive: String,
    pub member: String,
}

/// The pose bustup stack: body + eye + mouth cels from one multi-frame
/// cz10 member. Retail animates eyes/mouth by frame selection; the headless
/// slice composites the base frame of each channel (f0 body, f1 eye-open,
/// f3 mouth-closed) — the final resting composition.
#[derive(Debug, Clone)]
pub struct DceBustup {
    pub body: DceLayer,
    pub eye: Option<DceLayer>,
    pub mouth: Option<DceLayer>,
    pub pose: u32,
    pub variation: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct DceSceneEvent {
    pub sequence: u64,
    pub kind: String,
    pub detail: String,
}

/// The ADV visual state machine. Layer occupancy follows the retail object
/// model: background base, the event cel above it, the pose bustup stack
/// above that, and the text window/plate on top.
#[derive(Debug, Default)]
pub struct DceScene {
    /// op-19 background (BG.AR1 bg%03d).
    pub background: Option<DceLayer>,
    /// Solid-fill background color for the op19 0x34/0x35 specials.
    pub background_fill: Option<(u8, u8, u8)>,
    /// op-20/21/22 event CG cel (EVENT.AR1).
    pub event_cel: Option<DceLayer>,
    /// op-31/32/33 pose bustup stack (BUSTUP.AR1).
    pub bustup: Option<DceBustup>,
    /// Text-window visibility (op-37/38/43/44): visible by default.
    pub window_visible: bool,
    /// Brightness/fade parameter state (op-49/50). Retail semantics are
    /// the frame-brightness ramp; the compositor models levels: 0 normal,
    /// nonzero dims toward black proportionally (final-state collapsed).
    pub brightness: u32,
    /// Screen shake active (op-45/46) — animation state, recorded only.
    pub shake: bool,
    /// The event-cel vertical pan position (op-21 operand / op-23 target).
    pub cel_pan: i32,
    /// Event stream for the visual evidence chain.
    pub events: Vec<DceSceneEvent>,
    sequence: u64,
}

/// Parse the positional u32 of a cz10 frame table entry: two u16s,
/// low = x, high = y — empirically validated against the BUSTUP.AR1 corpus
/// in the D4 lane (body cels center-bottom, face cels within the body
/// bounding box in every sampled member).
pub fn cz10_frame_position(data: &[u8], frame_index: usize) -> Result<(i32, i32)> {
    if data.len() < 8 || &data[..4] != leaflegacy_formats::CZ10_MAGIC {
        return parse_error("not a CZ10 image");
    }
    let frame_count = u32::from_le_bytes(data[4..8].try_into().expect("count")) as usize;
    if frame_index >= frame_count {
        return parse_error(format!(
            "CZ10 frame {frame_index} outside {frame_count} frames"
        ));
    }
    let table_position = 8 + frame_index * 16;
    if table_position + 8 > data.len() {
        return parse_error("truncated CZ10 frame table");
    }
    let packed = u32::from_le_bytes(
        data[table_position + 4..table_position + 8]
            .try_into()
            .expect("pos"),
    );
    let x = (packed & 0xffff) as i32;
    let y = ((packed >> 16) & 0xffff) as i32;
    Ok((x, y))
}

impl DceScene {
    fn record(&mut self, kind: &str, detail: String) {
        self.sequence += 1;
        self.events.push(DceSceneEvent {
            sequence: self.sequence,
            kind: kind.to_string(),
            detail,
        });
    }

    fn load_cz10_layer(
        &self,
        assets: &dyn DceAssets,
        archive: &str,
        member: &str,
        frame: usize,
    ) -> Result<Option<DceLayer>> {
        let Some(raw) = assets.read_member(archive, member) else {
            return Ok(None);
        };
        let image = decode_cz10(&raw, Some(frame))?;
        let (x, y) = cz10_frame_position(&raw, frame)?;
        Ok(Some(DceLayer {
            image,
            x,
            y,
            archive: archive.to_string(),
            member: member.to_string(),
        }))
    }

    /// op-19 SPT_BG — FUN_004030a0 semantics. Loads the background from
    /// BG.AR1. The time-of-day variant family (ids 0x13..=0x15) resolves
    /// `bg%03d_%d.cz1` against the calendar month byte; the headless slice
    /// receives the variant selected at emission (zeroed sim -> variant 2)
    /// with fallback to the plain name when the variant member is absent.
    /// Ids 0x34/0x35 are the solid-fill specials (black / white respectively,
    /// per the retail FUN_00432f80 fill argument — 0x35 fills 0xffffff).
    pub fn background_select(&mut self, assets: &dyn DceAssets, bg: u32, variant: i32) -> Result<()> {
        if bg == 0x34 || bg == 0x35 {
            let fill = if bg == 0x35 { (255, 255, 255) } else { (0, 0, 0) };
            self.background_fill = Some(fill);
            self.background = None;
            self.record(
                "background-fill",
                format!("bg{bg:03} solid fill rgb{fill:?}"),
            );
            return Ok(());
        }
        self.background_fill = None;
        let plain = format!("bg{bg:03}.cz1");
        let variant_name = if variant >= 0 {
            Some(format!("bg{bg:03}_{variant}.cz1"))
        } else {
            None
        };
        // Resolution order: the variant name when selected, then plain.
        let mut loaded = None;
        let mut note = String::new();
        if let Some(vname) = &variant_name {
            match self.load_cz10_layer(assets, "BG.AR1", vname, 0)? {
                Some(layer) => {
                    note = format!("{vname} time-of-day variant {variant}");
                    loaded = Some(layer);
                }
                None => {
                    note = format!("{vname} absent — falling back");
                }
            }
        }
        if loaded.is_none() {
            match self.load_cz10_layer(assets, "BG.AR1", &plain, 0)? {
                Some(layer) => {
                    note = if note.is_empty() {
                        format!("{plain} loaded")
                    } else {
                        format!("{note}; {plain} loaded")
                    };
                    loaded = Some(layer);
                }
                None => {
                    self.record(
                        "background-missing",
                        format!("BG.AR1/{plain} absent — background unchanged"),
                    );
                    return Ok(());
                }
            }
        }
        if let Some(layer) = loaded {
            self.record(
                "background",
                format!(
                    "{} ({}x{} at {},{}) — {}",
                    layer.member, layer.image.width, layer.image.height, layer.x, layer.y, note
                ),
            );
            self.background = Some(layer);
            // Retail object model: the background and the event cel share
            // the base frame buffer (both load through the +0x208 object
            // into the same composite position — FUN_004030a0/00403390
            // tail blits). A new background load replaces the cel.
            self.event_cel = None;
        }
        Ok(())
    }

    /// op-20/21/22 event-CG load — FUN_00403390 semantics. Resolves
    /// `{stem}ev{scene:02}{suffix}.cz1` in EVENT.AR1 where suffix is empty
    /// for slot 0 and `_{slot}` otherwise (the identity-table resolution
    /// recovered in the D4 lane). The vertical pan (op-21 operand or the
    /// op-23 end state) shifts the cel's draw position — retail pans the
    /// 640-wide event cel vertically across the screen (the negative-y
    /// draw in FUN_00403390's final blit: `0, -param_4`).
    pub fn event_cel_load(
        &mut self,
        assets: &dyn DceAssets,
        character: u32,
        scene: u32,
        slot: u32,
        pan: i32,
    ) -> Result<()> {
        // operand0 is 1-based into the event stem table (the retail call
        // passes param_1 - 1). Corpus shows operand0 up to 15.
        let idx = character.saturating_sub(1) as usize;
        let stem = DCE_EVENT_STEMS.get(idx).copied().unwrap_or("ona");
        let suffix = if slot == 0 {
            String::new()
        } else {
            format!("_{slot}")
        };
        let member = format!("{stem}ev{scene:02}{suffix}.cz1");
        self.cel_pan = pan;
        fn place_cel(scene_obj: &mut DceScene, mut layer: DceLayer, note: &str, character: u32, scene_id: u32, slot: u32, pan: i32) {
            layer.y -= pan;
            scene_obj.record(
                "event-cel",
                format!(
                    "{} char={} scene={} slot={} pan={} ({}x{}){}",
                    layer.member,
                    character,
                    scene_id,
                    slot,
                    pan,
                    layer.image.width,
                    layer.image.height,
                    if note.is_empty() {
                        String::new()
                    } else {
                        format!(" — {note}")
                    },
                ),
            );
            // The event cel replaces the base layer: retail shares the
            // frame buffer between background and event cel, so the
            // background no longer composits while a cel is active.
            scene_obj.background = None;
            scene_obj.background_fill = None;
            scene_obj.event_cel = Some(layer);
        }
        match self.load_cz10_layer(assets, "EVENT.AR1", &member, 0)? {
            Some(layer) => {
                place_cel(self, layer, "", character, scene, slot, pan);
            }
            None => {
                // Retry with the bare suffix-less variant — the suffix
                // indirection has corpus-proven holes (slot values beyond
                // the member inventory in early-play states).
                if slot != 0 {
                    let bare = format!("{stem}ev{scene:02}.cz1");
                    if let Some(layer) = self.load_cz10_layer(assets, "EVENT.AR1", &bare, 0)? {
                        let note = format!("suffix-fallback (requested {member} absent)");
                        place_cel(self, layer, &note, character, scene, slot, pan);
                        return Ok(());
                    }
                }
                self.record(
                    "event-cel-missing",
                    format!("EVENT.AR1/{member} absent — cel unchanged"),
                );
            }
        }
        Ok(())
    }

    /// op-31/32/33 pose load — FUN_00403990 semantics. Resolves
    /// `{stem}{pose:02}_{variation}.cz1` in BUSTUP.AR1 and composites the
    /// multi-frame stack. Character 0 hides the bustup (retail: param_1 < 1
    /// clears the visibility byte without loading). The variation is the
    /// op-34-written table state; when the exact member is absent the
    /// resolution falls back to variation 1 (the resting expression, the
    /// corpus-dominant fallback shape) and records the substitution —
    /// zeroed-table boots otherwise miss every first pose since members
    /// are 1-indexed and the table boots to 0.
    pub fn pose_load(
        &mut self,
        assets: &dyn DceAssets,
        character: u32,
        pose: u32,
        variation: u32,
    ) -> Result<()> {
        if character == 0 {
            self.bustup = None;
            self.record("pose-hide", "character 0 — bustup hidden".to_string());
            return Ok(());
        }
        let stem = DCE_POSE_STEMS.get(character as usize).copied().unwrap_or("XXX");
        let member = format!("{stem}{pose:02}_{variation}.cz1");
        let raw = assets.read_member("BUSTUP.AR1", &member);
        // Retail semantics (FUN_00403990 error paths, D5 recovery): when the
        // member load fails the function returns early — the visibility byte
        // is never written and the composite tail never runs, so the PREVIOUS
        // bustup state persists unchanged. There is no variation fallback in
        // retail; the D4 variation-1 fallback was the zeroed-table boot
        // artifact, retired by the native seeding. Writes beyond the member
        // inventory (op34 corpus writes like min-variation-8+) miss in retail
        // exactly the same way — the engine tolerates them silently.
        let Some(raw) = raw else {
            self.record(
                "pose-missing",
                format!("BUSTUP.AR1/{member} absent — bustup unchanged (retail silent-miss semantics)"),
            );
            return Ok(());
        };
        let frames = cz10_frame_count(&raw)?;
        let decode_frame = |frame: usize| -> Result<Option<DceLayer>> {
            if frame >= frames as usize {
                return Ok(None);
            }
            let image = decode_cz10(&raw, Some(frame))?;
            let (x, y) = cz10_frame_position(&raw, frame)?;
            Ok(Some(DceLayer {
                image,
                x,
                y,
                archive: "BUSTUP.AR1".to_string(),
                member: member.clone(),
            }))
        };
        let Some(body) = decode_frame(0)? else {
            return parse_error(format!("{member} has no body frame"));
        };
        // Multi-frame layout (corpus-validated: every BUSTUP.AR1 member has
        // exactly 5 frames): f1/f2 eye cels, f3/f4 mouth cels. The resting
        // composition uses f1 (eye-open) and f3 (mouth-closed); the f2/f4
        // alternates are the blink/talk animation frames — documented
        // approximation boundary.
        let eye = if frames > 1 { decode_frame(1)? } else { None };
        let mouth = if frames > 3 { decode_frame(3)? } else { None };
        self.record(
            "pose-load",
            format!(
                "{member} character={character} pose={pose} variation={variation} body={}x{} at ({},{}) eye={} mouth={}{}",
                body.image.width,
                body.image.height,
                body.x,
                body.y,
                eye.is_some(),
                mouth.is_some(),
                "",
            ),
        );
        self.bustup = Some(DceBustup {
            body,
            eye,
            mouth,
            pose,
            variation,
        });
        Ok(())
    }

    /// Window transition (op-37/38/43/44 collapsed): show/hide the text
    /// window. Final-state only — the fade is animation.
    pub fn window_transition(&mut self, show: bool) {
        self.window_visible = show;
        self.record(
            "window-transition",
            format!("show={show} (fade collapsed headless)"),
        );
    }

    /// Brightness effect state (op-49/50).
    pub fn set_brightness(&mut self, value: u32) {
        self.brightness = value;
        self.record("brightness", format!("value={value}"));
    }

    /// Composite the current visual state into a 640x480 RGBA frame.
    ///
    /// Layer order follows the retail display construction: background
    /// first (opaque blit, FUN_004348f0), then the event cel, then the pose
    /// bustup stack (body + eye + mouth), all through the alpha-blended
    /// blit (FUN_00434ac0 semantics: source-over per-pixel alpha).
    pub fn composite(&self) -> Vec<u8> {
        let width = DCE_SCREEN_WIDTH as usize;
        let height = DCE_SCREEN_HEIGHT as usize;
        let mut frame = vec![0u8; width * height * 4];
        let fill = self.background_fill.unwrap_or((0, 0, 0));
        for px in frame.chunks_exact_mut(4) {
            px.copy_from_slice(&[fill.0, fill.1, fill.2, 255]);
        }

        fn blit(frame: &mut [u8], width: usize, height: usize, layer: &DceLayer) {
            let iw = layer.image.width as usize;
            let ih = layer.image.height as usize;
            for sy in 0..ih {
                let dy = layer.y + sy as i32;
                if dy < 0 || dy as usize >= height {
                    continue;
                }
                for sx in 0..iw {
                    let dx = layer.x + sx as i32;
                    if dx < 0 || dx as usize >= width {
                        continue;
                    }
                    let si = (sy * iw + sx) * 4;
                    let di = (dy as usize * width + dx as usize) * 4;
                    let alpha = layer.image.rgba[si + 3];
                    if alpha == 0 {
                        continue;
                    }
                    if alpha == 255 {
                        frame[di] = layer.image.rgba[si];
                        frame[di + 1] = layer.image.rgba[si + 1];
                        frame[di + 2] = layer.image.rgba[si + 2];
                        frame[di + 3] = 255;
                    } else {
                        // FUN_00434ac0 semantics: source-over alpha blend.
                        let a = alpha as u32;
                        let inv = 255 - a;
                        for c in 0..3 {
                            frame[di + c] = ((layer.image.rgba[si + c] as u32 * a
                                + frame[di + c] as u32 * inv)
                                / 255) as u8;
                        }
                        frame[di + 3] = 255;
                    }
                }
            }
        }

        if let Some(background) = &self.background {
            blit(&mut frame, width, height, background);
        }
        if let Some(cel) = &self.event_cel {
            blit(&mut frame, width, height, cel);
        }
        if let Some(bustup) = &self.bustup {
            blit(&mut frame, width, height, &bustup.body);
            if let Some(eye) = &bustup.eye {
                blit(&mut frame, width, height, eye);
            }
            if let Some(mouth) = &bustup.mouth {
                blit(&mut frame, width, height, mouth);
            }
        }

        // Brightness final-state model: nonzero values dim proportionally.
        // Retail's exact ramp is FUN_004042c0 family — the approximation
        // boundary documented in the lane doc.
        if self.brightness != 0 {
            let level = self.brightness.min(8) as u32;
            let scale_num = 8 - level; // 8/8 = fullbright .. 0/8 = black
            for px in frame.chunks_exact_mut(4) {
                px[0] = (px[0] as u32 * scale_num / 8) as u8;
                px[1] = (px[1] as u32 * scale_num / 8) as u8;
                px[2] = (px[2] as u32 * scale_num / 8) as u8;
            }
        }
        frame
    }
}

/// Summary census for the visual proof report.
pub fn census_dce_events(events: &[DceSceneEvent]) -> BTreeMap<String, u64> {
    let mut map = BTreeMap::new();
    for event in events {
        *map.entry(event.kind.clone()).or_insert(0) += 1;
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct FixtureAssets {
        members: HashMap<(String, String), Vec<u8>>,
    }

    impl DceAssets for FixtureAssets {
        fn read_member(&self, archive: &str, member: &str) -> Option<Vec<u8>> {
            self.members
                .get(&(archive.to_string(), member.to_string()))
                .cloned()
        }
    }

    /// Build a minimal single-frame cz10 member: control-0 raw rows.
    fn cz10_fixture(width: u16, height: u16, x: u16, y: u16, channels: u32, seed: u8) -> Vec<u8> {
        let stride = width as usize * channels as usize;
        let payload_len = height as usize * (1 + stride);
        let mut out = Vec::new();
        out.extend_from_slice(b"cz10");
        out.extend_from_slice(&1u32.to_le_bytes()); // frame count
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        let packed = (x as u32) | ((y as u32) << 16);
        out.extend_from_slice(&packed.to_le_bytes());
        out.extend_from_slice(&(payload_len as u32).to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        for row in 0..height {
            out.push(0u8); // raw control
            for i in 0..stride {
                out.push(seed.wrapping_add(row as u8).wrapping_add(i as u8));
            }
        }
        out
    }

    #[test]
    fn frame_position_decodes_u16_pair() {
        let data = cz10_fixture(4, 4, 100, 50, 4, 0);
        let (x, y) = cz10_frame_position(&data, 0).unwrap();
        assert_eq!((x, y), (100, 50));
    }

    #[test]
    fn background_loads_and_composites() {
        let mut members = HashMap::new();
        members.insert(
            ("BG.AR1".to_string(), "bg001.cz1".to_string()),
            cz10_fixture(4, 4, 0, 0, 4, 10),
        );
        let assets = FixtureAssets { members };
        let mut scene = DceScene::default();
        scene.background_select(&assets, 1, -1).unwrap();
        assert!(scene.background.is_some());
        let frame = scene.composite();
        assert_eq!(frame.len(), 640 * 480 * 4);
    }

    #[test]
    fn pose_zero_hides_bustup() {
        let assets = FixtureAssets {
            members: HashMap::new(),
        };
        let mut scene = DceScene::default();
        scene.pose_load(&assets, 0, 1, 1).unwrap();
        assert!(scene.bustup.is_none());
    }

    #[test]
    fn event_cel_name_resolution() {
        // op20(2, 7, 4) — corpus-dominant tuple: stem index 1 = min,
        // member minev07_4.cz1.
        let mut members = HashMap::new();
        members.insert(
            ("EVENT.AR1".to_string(), "minev07_4.cz1".to_string()),
            cz10_fixture(4, 4, 0, 0, 4, 10),
        );
        let assets = FixtureAssets { members };
        let mut scene = DceScene::default();
        scene.event_cel_load(&assets, 2, 7, 4, 0).unwrap();
        let cel = scene.event_cel.as_ref().expect("cel loaded");
        assert_eq!(cel.member, "minev07_4.cz1");
    }

    #[test]
    fn pose_name_resolution_asa() {
        // pose 6 variation 1 -> asa06_1.cz1.
        let mut members = HashMap::new();
        // five-frame member: body + 4 small cels
        let mut five = Vec::new();
        five.extend_from_slice(b"cz10");
        five.extend_from_slice(&5u32.to_le_bytes());
        let mut payloads = Vec::new();
        for (w, h, x, y) in [(4u16, 4u16, 100u16, 50u16), (2, 2, 110, 60), (2, 2, 110, 60), (2, 2, 112, 70), (2, 2, 112, 70)] {
            let stride = w as usize * 4;
            let plen = h as usize * (1 + stride);
            payloads.push((w, h, x, y, plen));
        }
        for (w, h, x, y, plen) in &payloads {
            five.extend_from_slice(&w.to_le_bytes());
            five.extend_from_slice(&h.to_le_bytes());
            let packed = (*x as u32) | ((*y as u32) << 16);
            five.extend_from_slice(&packed.to_le_bytes());
            five.extend_from_slice(&(*plen as u32).to_le_bytes());
            five.extend_from_slice(&4u32.to_le_bytes());
        }
        for (w, h, _, _, _) in &payloads {
            let stride = *w as usize * 4;
            for row in 0..*h {
                five.push(0u8);
                for i in 0..stride {
                    five.push((row as u8).wrapping_add(i as u8).wrapping_add(30));
                }
            }
        }
        members.insert(("BUSTUP.AR1".to_string(), "asa06_1.cz1".to_string()), five);
        let assets = FixtureAssets { members };
        let mut scene = DceScene::default();
        scene.pose_load(&assets, 6, 6, 1).unwrap();
        let bustup = scene.bustup.as_ref().expect("bustup loaded");
        assert_eq!(bustup.body.member, "asa06_1.cz1");
        assert!(bustup.eye.is_some());
        assert!(bustup.mouth.is_some());
        assert_eq!((bustup.body.x, bustup.body.y), (100, 50));
    }
}
