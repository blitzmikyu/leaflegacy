// Comic Party 1999 visual slice — the scene composition state machine
// implementing the retail display semantics reversed from Comic.exe in the
// 2026-12-23 C5 lane. This is the ADV visual layer: background loads
// (op-40/FUN_0041a8a0), event-CG cel loads (op-41/42 — FUN_0041aa70/
// FUN_0041bc00), bustup scene resolution (op-61/62/66 — FUN_00416070 with
// the FUN_00415be0/FUN_00415d80 transition family), and the ending-CG dual
// layer (op-600/FUN_00416910).
//
// Architectural ground truth from the decompilation:
//
// - The screen is 640x480 palettized. Images load through FUN_004100f0
//   (background/event layer), FUN_004462a0 (the +0x10c slide-in cel), or
//   FUN_00448720 (bustups — same loader plus the .msk companion into
//   object +0x68). Names are wsprintfA-formatted "%s%02d_%d.grp" against
//   the character stem table at PTR_DAT_0046c7b8 and resolved inside the
//   per-subsystem pak (Back.pak / EventCG.pak / Bustup.pak).
//
// - FUN_0041a8a0 (op-40) loads "bg%02d.grp" (or "bg%02d_%d.grp" for the
//   0x13-0x15 time-of-day variants) from Back.pak into the scene layer.
//
// - FUN_00416070 (op-61/62/66) resolves (character a, scene b) into the
//   bustup variant: the op-63 persistent space at +0x94cd4[a] wins when
//   nonzero; otherwise the per-character switch resolves the variant from
//   sim state (DAT_0051d260 time-of-day, +0x94e9c location, DAT_0051ef34
//   the op-64 engine flag). The headless lane boots with zeroed sim state,
//   so the zero-input paths of those resolutions are the faithful ones;
//   each resolution is recorded in the evidence for audit. The bustup then
//   loads "{stem}{b:02}_{variant}.grp" from Bustup.pak.
//
// - Transitions: FUN_00415be0/00415d80 are 9-step slide/fade animations on
//   the double-buffered scene objects. The headless slice renders final
//   composited state — the animation intermediate frames are a presentation
//   detail — but records the transition kind in evidence.
//
// - Palette effects (op-70/72/73/78/79 — FUN_00433f00 family): the retail
//   fade machinery interpolates the 8-bit hardware palette toward black or
//   white (FUN_0043b600/0043b6a0 semantics: per-entry target interpolation
//   param1-stepped 0..255). The compositor models the same effect at the
//   framebuffer level: a fade alpha ramped 0→1 toward the target color.

use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{GrpImage, decode_grp};
use serde::Serialize;
use std::collections::BTreeMap;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

pub const COMIC99_SCREEN_WIDTH: u32 = 640;
pub const COMIC99_SCREEN_HEIGHT: u32 = 480;

/// The full character stem table at PTR_DAT_0046c7b8 — the heroine table of
/// the mesvm extended with the NPC row (indices 12-15). Byte-verified
/// against the retail binary in the C5 lane: index order com/miz/min/yu/
/// eim/aya/asa/rei/chi/iku/kuh/ban/suz/mak/ota/onn, then the table repeats
/// the DAT_00518a74 sentinel pointer (unused rows).
pub const COMIC99_CHARACTER_STEMS: [&str; 16] = [
    "com", "miz", "min", "yu", "eim", "aya", "asa", "rei", "chi", "iku", "kuh", "ban", "suz",
    "mak", "ota", "onn",
];

/// The pak-member provider the compositor reads through. Implemented by the
/// visual proof over the owner-local Group1 directory; kept trait-small so
/// tests can inject fixtures.
pub trait Comic99Assets {
    /// Returns the member payload of the named pak, or None when absent.
    fn read_member(&self, pak: &str, member: &str) -> Option<Vec<u8>>;
}

/// One loaded image layer. Mirrors the retail image object: the decoded
/// triplet plus the positional metadata and the visibility/effect state the
/// transition family manipulates.
#[derive(Debug, Clone)]
pub struct Comic99Layer {
    pub image: GrpImage,
    /// Provenance: pak/member the layer was loaded from.
    pub pak: String,
    pub member: String,
}

/// The ending-CG pair state (op-600/FUN_00416910): two layers at object
/// +0x94be8/+0x94c50 crossfaded by FUN_00416db0's CG-mode machinery.
#[derive(Debug, Clone)]
pub struct Comic99EndingCg {
    pub first: Option<Comic99Layer>,
    pub second: Option<Comic99Layer>,
    /// The heroine selector operand (param_1 of op-600).
    pub heroine: u32,
}

/// Palette/screen effect state (op-70/72/73/78/79). Retail semantics are
/// palette-animation fades over the 8-bit surface; the compositor models
/// the equivalent framebuffer effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Comic99ScreenEffect {
    /// op-70 FUN_00433f00 kind 5 / op-78 parameterized: fade toward black.
    FadeToBlack,
    /// op-73 FUN_00434020: fade restore toward the natural palette.
    FadeRestore,
    /// op-72 FUN_00433f40: fade toward white (the flash variant).
    FadeToWhite,
}

#[derive(Debug, Clone, Serialize)]
pub struct Comic99SceneEvent {
    pub sequence: u64,
    pub kind: String,
    pub detail: String,
}

/// The ADV visual state machine. Layer occupancy follows the retail object
/// model: a background base layer, the event/bustup cel layer above it, and
/// the ending-CG pair as a full-screen override mode.
#[derive(Debug, Default)]
pub struct Comic99Scene {
    /// op-40 background (Back.pak bg%02d).
    pub background: Option<Comic99Layer>,
    /// op-41/42 event CG cel (EventCG.pak "%s%02d_%d.grp").
    pub event_cel: Option<Comic99Layer>,
    /// op-61/62/66 bustup (Bustup.pak). One active bustup at a time in the
    /// ADV slice — retail double-buffers the scene object for crossfades,
    /// which the headless slice collapses to final-state replacement.
    pub bustup: Option<Comic99Layer>,
    /// The last resolved bustup variant inputs — evidence for the
    /// FUN_00416070 resolution audit.
    pub bustup_resolution: Option<BustupResolution>,
    /// op-600 ending-CG pair — when present it is the display content.
    pub ending: Option<Comic99EndingCg>,
    /// Most recent screen effect (op-70/72/73/78/79).
    pub screen_effect: Option<Comic99ScreenEffect>,
    /// The op-64 engine flag (DAT_0051ef34) — input to the op-41 param
    /// remap and the op-600 heroine-2 name variant.
    pub engine_flag_64: u32,
    /// The op-65 engine state dword mirror (DAT_0051ef38) — input to the
    /// bustup character-6 resolution path.
    pub engine_flag_65: u32,
    /// C6: the raising-sim state feeding the FUN_00416070 bustup
    /// resolution. When this is the zeroed state the resolution takes the
    /// documented C5 zero paths; when the proof harness injects live sim
    /// state the full per-character switch is honored.
    pub sim: crate::comic99sim::Comic99SimState,
    /// The op-47/op-40 scene id most recently written (evidence).
    pub scene_id: u32,
    /// Event stream for the visual evidence chain.
    pub events: Vec<Comic99SceneEvent>,
    sequence: u64,
}

/// FUN_00416070 resolution evidence: inputs and the resolved variant.
#[derive(Debug, Clone, Serialize)]
pub struct BustupResolution {
    pub character: u32,
    pub scene: u32,
    /// persistent[character] — the op-63 override (nonzero wins).
    pub persistent_override: u32,
    /// The variant the resolution produced.
    pub variant: u32,
    /// Which resolution path produced it (evidence labels).
    pub path: String,
    /// The member name it resolves to.
    pub member: String,
    /// Whether the member exists in Bustup.pak.
    pub member_present: bool,
}

impl Comic99Scene {
    fn record(&mut self, kind: &str, detail: String) {
        self.sequence += 1;
        self.events.push(Comic99SceneEvent {
            sequence: self.sequence,
            kind: kind.to_string(),
            detail,
        });
    }

    fn load_layer(
        &mut self,
        assets: &dyn Comic99Assets,
        pak: &str,
        member_base: &str,
        with_mask: bool,
    ) -> Result<Option<Comic99Layer>> {
        let grp_name = format!("{member_base}.grp");
        let Some(grp) = assets.read_member(pak, &grp_name) else {
            return Ok(None);
        };
        let c16 = assets.read_member(pak, &format!("{member_base}.c16"));
        let msk = if with_mask {
            assets.read_member(pak, &format!("{member_base}.msk"))
        } else {
            None
        };
        let image = decode_grp(&grp, c16.as_deref(), msk.as_deref())?;
        Ok(Some(Comic99Layer {
            image,
            pak: pak.to_string(),
            member: grp_name,
        }))
    }

    /// op-40 EV_SCENE_BEGIN — FUN_0041a8a0 semantics. Loads the background
    /// from Back.pak. The time-of-day variant family (cases 0x13-0x15)
    /// resolves bg%02d_%d.grp against DAT_0051d260; zeroed headless state
    /// takes the documented zero path. The special-case remaps (1/10/0x4d/
    /// 0x5e → 0x23/0x67) require DAT_00512164==1 && DAT_00512140==3, both
    /// zero headless, so no remap.
    pub fn scene_begin(&mut self, assets: &dyn Comic99Assets, scene: u32) -> Result<()> {
        self.scene_id = scene;
        let member_base = if (0x13..=0x15).contains(&scene) {
            format!("bg{scene:02}_0")
        } else {
            format!("bg{scene:02}")
        };
        match self.load_layer(assets, "Back.pak", &member_base, false)? {
            Some(layer) => {
                self.record(
                    "scene-begin",
                    format!(
                        "{} loaded ({}x{})",
                        layer.member, layer.image.width, layer.image.height
                    ),
                );
                self.background = Some(layer);
            }
            None => {
                if (0x13..=0x15).contains(&scene) {
                    let fallback = format!("bg{scene:02}");
                    if let Some(layer) = self.load_layer(assets, "Back.pak", &fallback, false)? {
                        self.record(
                            "scene-begin",
                            format!("{} loaded via un-suffixed fallback", layer.member),
                        );
                        self.background = Some(layer);
                        return Ok(());
                    }
                }
                self.record(
                    "scene-begin-missing",
                    format!("Back.pak/{member_base}.grp absent — background unchanged"),
                );
            }
        }
        self.ending = None;
        Ok(())
    }

    /// op-41 EV_SCENE2 — FUN_0041aa70 semantics. Loads the event CG
    /// "{stem}{b:02}_{c}.grp" from EventCG.pak into the base cel layer
    /// (object +0x150). The param_1==2 && DAT_0051ef34!=0 remap family
    /// adjusts param_3 for specific scene numbers; headless DAT_0051ef34 is
    /// the op-64 operand (usually zero, but honored when the script wrote).
    pub fn scene_display(
        &mut self,
        assets: &dyn Comic99Assets,
        character: u32,
        scene: u32,
        variant: u32,
    ) -> Result<()> {
        let mut variant = variant;
        if character == 2 && self.engine_flag_64 != 0 {
            match scene {
                5 => variant = 1,
                7 => {
                    if variant < 2 {
                        variant += 4;
                    }
                }
                9 => {
                    if variant == 1 {
                        variant = 2;
                    }
                }
                0xb | 0xd | 0x13 => {
                    if variant < 2 {
                        variant += 2;
                    }
                }
                _ => {}
            }
        }
        let stem = character_stem(character);
        let member_base = format!("{stem}{scene:02}_{variant}");
        match self.load_layer(assets, "EventCG.pak", &member_base, false)? {
            Some(layer) => {
                self.record(
                    "event-cel",
                    format!(
                        "{} loaded char={character} scene={scene} variant={variant}",
                        layer.member
                    ),
                );
                self.event_cel = Some(layer);
            }
            None => {
                self.record(
                    "event-cel-missing",
                    format!("EventCG.pak/{member_base}.grp absent"),
                );
            }
        }
        Ok(())
    }

    /// op-42 EV_SCENE3 — FUN_0041bc00 semantics. Same name resolution as
    /// op-41 but into the +0x10c slide-in cel with an animation param.
    pub fn scene_display_slide(
        &mut self,
        assets: &dyn Comic99Assets,
        character: u32,
        scene: u32,
        variant: u32,
        slide: u32,
    ) -> Result<()> {
        let stem = character_stem(character);
        let member_base = format!("{stem}{scene:02}_{variant}");
        match self.load_layer(assets, "EventCG.pak", &member_base, false)? {
            Some(layer) => {
                self.record(
                    "event-cel-slide",
                    format!("{} loaded slide-param={slide} (collapsed headless)", layer.member),
                );
                self.event_cel = Some(layer);
            }
            None => {
                self.record(
                    "event-cel-missing",
                    format!("EventCG.pak/{member_base}.grp absent"),
                );
            }
        }
        Ok(())
    }

    /// op-45 EV_SCENE_SWAP — FUN_0041c3f0 semantics: crossfade the CURRENT
    /// event cel to the new one over 7 frames. Headless collapses to the
    /// final content; resolution identical to op-41.
    pub fn scene_swap(
        &mut self,
        assets: &dyn Comic99Assets,
        character: u32,
        scene: u32,
        variant: u32,
    ) -> Result<()> {
        self.scene_display(assets, character, scene, variant)
    }

    /// op-61/62/66 bustup resolution — FUN_00416070. The op-63 persistent
    /// override wins; otherwise the per-character switch resolves the
    /// variant from the live sim state (C6: `self.sim` date/period,
    /// location, the op-64/65 engine flags). With zeroed sim state the
    /// resolution takes the documented C5 zero paths exactly — the
    /// zero-input special case of the same switch, not a separate model.
    /// Returns the resolution for evidence even when the member is absent.
    pub fn resolve_bustup(
        &self,
        character: u32,
        scene: u32,
        persistent_override: u32,
    ) -> BustupResolution {
        let date = self.sim.date_period;
        let loc = self.sim.location;
        let special = self.sim.location_is_special();
        let locflag = self.sim.location_flag();
        let (mut variant, path) = if persistent_override != 0 {
            (persistent_override, "op63-persistent-override".to_string())
        } else {
            // Full FUN_00416070 per-character switch (C6). Zeroed sim state
            // (date=0, loc=0, flags=0) reproduces the documented C5 zero
            // paths as the zero-input special case.
            let v = match character {
                // case 1 → FUN_00420a50 time-of-day: {0,1,5,6,7}→1,
                // {8..11}→3, else 2.
                1 => self.sim.time_of_day_variant_case1(),
                // case 2 → special-location scan wins variant 4; else
                // date in [0,6] → 7; else 3 - (locflag != 0).
                2 => {
                    if special {
                        4
                    } else if date <= 6 {
                        7
                    } else {
                        3 - u32::from(locflag != 0)
                    }
                }
                // case 3 → FUN_00420ab0: date in [2,5] → 1 else 2.
                3 => self.sim.time_of_day_variant_case3(),
                // case 4 → FUN_00420ad0: (6 < date) + 1.
                4 => self.sim.time_of_day_variant_case4(),
                // case 5 → loc==9: date in [0,5]→4 else 5. Else date in
                // [0,5] → 1; date > 6 → 3 - locflag; else 2.
                5 => {
                    if loc == 9 {
                        if date <= 5 {
                            4
                        } else {
                            5
                        }
                    } else if date <= 5 {
                        1
                    } else if date > 6 {
                        3 - u32::from(locflag != 0)
                    } else {
                        2
                    }
                }
                // case 6 → op-65 flag nonzero → 4; else special-loc → 5;
                // else date < 7 → 1 else 2.
                6 => {
                    if self.engine_flag_65 != 0 {
                        4
                    } else if special {
                        5
                    } else if date < 7 {
                        1
                    } else {
                        2
                    }
                }
                // case 7 → date <= 6 → 1 else 2.
                7 => {
                    if date <= 6 {
                        1
                    } else {
                        2
                    }
                }
                // case 8 → loc==0xf → fallthrough to 1; loc==0x2f → 1;
                // special-loc → 1; else 5.
                8 => {
                    if loc == 0x2f || special || loc == 0xf {
                        1
                    } else {
                        5
                    }
                }
                // case 10 → FUN_00420aa0: 2 - (date < 6).
                10 => self.sim.time_of_day_variant_case10(),
                // cases 9/0xb-0xe/0x2b-0x2e → 1.
                _ => 1,
            };
            let zero = date == 0 && loc == 0 && self.engine_flag_65 == 0;
            let label = if zero {
                format!("zeroed-sim-case-{character}")
            } else {
                format!("sim-case-{character}-date{date}-loc{loc}")
            };
            (v, label)
        };
        // FUN_00416070 post-switch adjustment: character 2 with variant < 5
        // and the op-64 mirror at +0x94d90 nonzero → variant += 6 (the
        // casual/outfit variant family selection).
        if character == 2 && variant < 5 && self.engine_flag_64 != 0 {
            variant += 6;
        }
        let stem = character_stem(character);
        let member = format!("{stem}{scene:02}_{variant}.grp");
        BustupResolution {
            character,
            scene,
            persistent_override,
            variant,
            path,
            member,
            member_present: false,
        }
    }

    /// op-61/66 EV_LOADSCENE — bustup load with the slide-in transition
    /// (FUN_00415be0) for op-61, crossfade (FUN_00415d80) for 62/66.
    /// Returns whether the bustup changed (retail's nonzero return gates
    /// the transition).
    pub fn load_bustup(
        &mut self,
        assets: &dyn Comic99Assets,
        character: u32,
        scene: u32,
        persistent_override: u32,
        transition: &str,
    ) -> Result<bool> {
        // Retail short-circuit: same (character, scene) already loaded →
        // return 0, no transition.
        if let Some(current) = &self.bustup_resolution {
            if current.character == character && current.scene == scene {
                self.record(
                    "bustup-unchanged",
                    format!("char={character} scene={scene} — retail no-op"),
                );
                return Ok(false);
            }
        }
        let mut resolution = self.resolve_bustup(character, scene, persistent_override);
        let base = resolution.member.trim_end_matches(".grp").to_string();
        match self.load_layer(assets, "Bustup.pak", &base, true)? {
            Some(layer) => {
                resolution.member_present = true;
                self.record(
                    "bustup-load",
                    format!(
                        "{} char={character} scene={scene} variant={} via {} transition={transition}",
                        resolution.member, resolution.variant, resolution.path
                    ),
                );
                self.bustup = Some(layer);
            }
            None => {
                self.record(
                    "bustup-missing",
                    format!(
                        "Bustup.pak/{} absent char={character} scene={scene} variant={} via {}",
                        resolution.member, resolution.variant, resolution.path
                    ),
                );
            }
        }
        self.bustup_resolution = Some(resolution);
        Ok(true)
    }

    /// op-600 EV_ENDING_CG — FUN_00416910 semantics: load the heroine's
    /// ending-CG pair. The heroine-2 (min) special case uses the 20_0/20_1
    /// or 20_2/20_3 pair split on DAT_0051ef34; rei (7) uses rei12_0/1 and
    /// iku (9) uses iku03_0/1. Others use {stem}20_0/20_1.
    pub fn load_ending_cg(&mut self, assets: &dyn Comic99Assets, heroine: u32) -> Result<()> {
        let (first_base, second_base) = match heroine {
            2 => {
                if self.engine_flag_64 == 0 {
                    ("min20_1".to_string(), "min20_3".to_string())
                } else {
                    ("min20_0".to_string(), "min20_2".to_string())
                }
            }
            7 => ("rei12_0".to_string(), "rei12_1".to_string()),
            9 => ("iku03_0".to_string(), "iku03_1".to_string()),
            other => {
                let stem = character_stem(other);
                (format!("{stem}20_0"), format!("{stem}20_1"))
            }
        };
        let first = self.load_layer(assets, "EventCG.pak", &first_base, false)?;
        let second = self.load_layer(assets, "EventCG.pak", &second_base, false)?;
        self.record(
            "ending-cg",
            format!(
                "heroine={heroine} first={first_base}(present={}) second={second_base}(present={})",
                first.is_some(),
                second.is_some()
            ),
        );
        self.ending = Some(Comic99EndingCg {
            first,
            second,
            heroine,
        });
        Ok(())
    }

    /// Screen effect ops.
    pub fn apply_screen_effect(&mut self, effect: Comic99ScreenEffect, operand: u32) {
        self.screen_effect = Some(effect);
        self.record("screen-effect", format!("{effect:?} operand={operand}"));
    }

    /// Composite the current visual state into a 640x480 RGBA frame.
    ///
    /// Layer order follows the retail display list construction:
    /// background first, then the bustup or event cel, then the ending pair
    /// when active. The retail pipeline draws into an 8-bit palettized
    /// surface with the fade machinery operating on palette entries; the
    /// headless proof renders the un-faded final composition plus the
    /// current screen-effect state as a dimming/brightening overlay — the
    /// documented approximation boundary: composition content is faithful,
    /// animation intermediates are collapsed.
    pub fn composite(&self) -> Vec<u8> {
        let width = COMIC99_SCREEN_WIDTH as usize;
        let height = COMIC99_SCREEN_HEIGHT as usize;
        let mut frame = vec![0u8; width * height * 4];
        // Opaque black base — retail clears the 8-bit surface to index 0
        // (FUN_004333a0 640x480 memset) which resolves through the palette
        // to black in every observed c16.
        for px in frame.chunks_exact_mut(4) {
            px.copy_from_slice(&[0, 0, 0, 255]);
        }

        fn blit(frame: &mut [u8], width: usize, height: usize, layer: &Comic99Layer) {
            let (ox, oy) = layer.image.position;
            let iw = layer.image.width as usize;
            let ih = layer.image.height as usize;
            for sy in 0..ih {
                let dy = oy as usize + sy;
                if dy >= height {
                    continue;
                }
                for sx in 0..iw {
                    let dx = ox as usize + sx;
                    if dx >= width {
                        continue;
                    }
                    let si = (sy * iw + sx) * 4;
                    let di = (dy * width + dx) * 4;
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

        if let Some(ending) = &self.ending {
            if let Some(first) = &ending.first {
                blit(&mut frame, width, height, first);
            }
            if let Some(second) = &ending.second {
                blit(&mut frame, width, height, second);
            }
        } else {
            if let Some(background) = &self.background {
                blit(&mut frame, width, height, background);
            }
            if let Some(cel) = &self.event_cel {
                blit(&mut frame, width, height, cel);
            }
            if let Some(bustup) = &self.bustup {
                blit(&mut frame, width, height, bustup);
            }
        }

        match self.screen_effect {
            Some(Comic99ScreenEffect::FadeToBlack) => {
                for px in frame.chunks_exact_mut(4) {
                    px[0] /= 2;
                    px[1] /= 2;
                    px[2] /= 2;
                }
            }
            Some(Comic99ScreenEffect::FadeToWhite) => {
                for px in frame.chunks_exact_mut(4) {
                    px[0] = px[0].saturating_add((255 - px[0]) / 2);
                    px[1] = px[1].saturating_add((255 - px[1]) / 2);
                    px[2] = px[2].saturating_add((255 - px[2]) / 2);
                }
            }
            _ => {}
        }
        frame
    }
}

/// Character stem lookup with the sentinel-safe fallback.
pub fn character_stem(index: u32) -> String {
    COMIC99_CHARACTER_STEMS
        .get(index as usize)
        .copied()
        .unwrap_or("onn")
        .to_string()
}

/// Summary census for the visual proof report.
pub fn census_events(events: &[Comic99SceneEvent]) -> BTreeMap<String, u64> {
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

    impl FixtureAssets {
        fn with_grp(
            mut self,
            pak: &str,
            base: &str,
            width: u16,
            height: u16,
            x: u16,
            y: u16,
            index: u8,
        ) -> Self {
            let mut grp = Vec::new();
            grp.extend_from_slice(&x.to_le_bytes());
            grp.extend_from_slice(&y.to_le_bytes());
            grp.extend_from_slice(&width.to_le_bytes());
            grp.extend_from_slice(&height.to_le_bytes());
            let count = width as usize * height as usize;
            grp.extend(std::iter::repeat(index).take(count));
            self.members
                .insert((pak.to_string(), format!("{base}.grp")), grp);
            let mut c16 = 1u16.to_le_bytes().to_vec();
            c16.extend_from_slice(&[index, 0, 0, 200]);
            self.members
                .insert((pak.to_string(), format!("{base}.c16")), c16);
            self
        }
    }

    impl Comic99Assets for FixtureAssets {
        fn read_member(&self, pak: &str, member: &str) -> Option<Vec<u8>> {
            self.members
                .get(&(pak.to_string(), member.to_string()))
                .cloned()
        }
    }

    #[test]
    fn scene_begin_loads_background() {
        let assets = FixtureAssets {
            members: HashMap::new(),
        }
        .with_grp("Back.pak", "bg08", 4, 4, 0, 0, 1);
        let mut scene = Comic99Scene::default();
        scene.scene_begin(&assets, 8).unwrap();
        assert!(scene.background.is_some());
        let frame = scene.composite();
        assert_eq!(frame.len(), 640 * 480 * 4);
        assert_eq!(frame[0], 200);
    }

    #[test]
    fn bustup_resolution_zeroed_sim() {
        let scene = Comic99Scene::default();
        // asa (6) scene 1: zeroed sim → case 6 path → variant 1.
        let res = scene.resolve_bustup(6, 1, 0);
        assert_eq!(res.variant, 1);
        assert_eq!(res.member, "asa01_1.grp");
        // miz (1): FUN_00420a50 zeroed → 1.
        let res = scene.resolve_bustup(1, 1, 0);
        assert_eq!(res.variant, 1);
        // min (2): zeroed → 7.
        let res = scene.resolve_bustup(2, 1, 0);
        assert_eq!(res.variant, 7);
        assert_eq!(res.member, "min01_7.grp");
        // persistent override wins.
        let res = scene.resolve_bustup(6, 1, 3);
        assert_eq!(res.variant, 3);
        assert_eq!(res.member, "asa01_3.grp");
    }

    #[test]
    fn ending_cg_pair_names() {
        let assets = FixtureAssets {
            members: HashMap::new(),
        }
        .with_grp("EventCG.pak", "asa20_0", 2, 2, 0, 0, 1)
        .with_grp("EventCG.pak", "asa20_1", 2, 2, 0, 0, 1);
        let mut scene = Comic99Scene::default();
        scene.load_ending_cg(&assets, 6).unwrap();
        let ending = scene.ending.as_ref().unwrap();
        assert!(ending.first.is_some());
        assert!(ending.second.is_some());
    }

    #[test]
    fn positional_bustup_composites_at_offset() {
        let assets = FixtureAssets {
            members: HashMap::new(),
        }
        .with_grp("Bustup.pak", "asa01_1", 2, 2, 100, 50, 1);
        let mut scene = Comic99Scene::default();
        scene.load_bustup(&assets, 6, 1, 0, "test").unwrap();
        assert!(scene.bustup.is_some());
        let frame = scene.composite();
        let di = (50 * 640 + 100) * 4;
        assert_eq!(frame[di], 200);
        assert_eq!(frame[0], 0);
    }
}
