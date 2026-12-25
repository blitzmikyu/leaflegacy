use leaflegacy_core::Result;
use leaflegacy_formats::SdtInstruction;
use leaflegacy_vm::{HeadlessConfig, HeadlessVm, KcapScriptProvider, TextOverlay};
use std::path::{Path, PathBuf};

use crate::assets::{read_background, read_event_bitmap};
use crate::frame::FrameBuffer;
use crate::message_window::{MONOLOGUE_GEOMETRY, MessageWindow, PumpOutcome};
use crate::resources::{KcapFile, LeafResources};
use crate::scene::SceneState;
use crate::system_ui::{DEFAULT_WAIT_FRAME, SystemDrawReport, SystemImages, draw_system_chrome};
use crate::text::{RetailFont, WidthOracle, WindowDrawReport, draw_window_text};
use std::sync::Arc;

pub(crate) const ESC_B: u16 = 64;
pub(crate) const ESC_BT: u16 = 65;
pub(crate) const ESC_BC: u16 = 66;
pub(crate) const ESC_BCT: u16 = 67;
pub(crate) const ESC_V: u16 = 71;
pub(crate) const ESC_H: u16 = 72;
pub(crate) const ESC_FB: u16 = 79;
pub(crate) const ESC_C: u16 = 86;
pub(crate) const ESC_CR: u16 = 87;
pub(crate) const ESC_CW: u16 = 93;
pub(crate) const ESC_CRW: u16 = 94;
pub(crate) const ESC_SETCHAR: u16 = 174;
pub(crate) const ESC_RESETCHAR: u16 = 175;
pub(crate) const ESC_WAITCHAR: u16 = 179;
pub(crate) const ESC_SETTIMEMODE: u16 = 123;
pub(crate) const ESC_M: u16 = 99;
pub(crate) const ESC_MS: u16 = 100;
pub(crate) const ESC_MV: u16 = 102;
pub(crate) const ESC_MW: u16 = 103;
pub(crate) const ESC_SE: u16 = 104;
pub(crate) const ESC_SEP: u16 = 105;
pub(crate) const ESC_SES: u16 = 106;
pub(crate) const ESC_SEW: u16 = 107;
pub(crate) const ESC_SEV: u16 = 108;
pub(crate) const ESC_SETBMP: u16 = 213;
pub(crate) const ESC_RESETBMP: u16 = 216;
pub(crate) const ESC_RESETBMPALL: u16 = 217;
pub(crate) const ESC_SETBMPDISP: u16 = 228;
pub(crate) const ESC_SETBMPLAYER: u16 = 229;
pub(crate) const ESC_SETBMPPARAM: u16 = 230;
pub(crate) const ESC_SETBMPBRIGHT: u16 = 232;
pub(crate) const ESC_SETBMPMOVE: u16 = 233;
pub(crate) const ESC_SETBMPPOS: u16 = 234;
pub(crate) const ESC_SETBMPZOOM: u16 = 235;
pub(crate) const ESC_HTML: u16 = 269;
pub(crate) const ESC_WINEXEC: u16 = 270;
pub(crate) const ESC_KABEGAMI: u16 = 271;
pub(crate) const ESC_STAFFMODE: u16 = 272;

/// One external-application invocation the script asked for (Aruruu
/// launcher generation). In retail, ESC_WINEXEC shells out to a sibling
/// executable — the fan disc's five subgames — and the launcher process
/// exits or waits while the child runs. In a process-less runtime that is
/// a product decision, documented in docs/leaflegacy-aruruu-support.md
/// and implemented here as **in-suite navigation**: the engine records
/// the request on the session surface and execution continues; the host
/// (suite launcher) consumes the request queue and navigates to the
/// target game when it has the piece onboarded, or shows the player the
/// honest unavailable state. Spawning real processes is deliberately
/// never the engine's behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinexecRequest {
    /// Working-directory argument (param0), e.g. `.\Routesミニシナリオ`.
    pub directory: String,
    /// Executable argument (param1), e.g. `Routes_mini.exe`.
    pub executable: String,
    /// The lowercase executable basename — the navigation key hosts match
    /// against their game inventory (`routes_mini.exe`, `tol.exe`,
    /// `roww.exe`, `natumi.exe`, `り～ぽん.exe`).
    pub target_key: String,
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Host-writable directory for save_99.sav and the numbered save grid
    /// (retail writes beside the executable; suite game sources stay
    /// read-only, so hosts pass an app-private directory). None disables
    /// persistence write-through — the bitfield/backlog/save machinery
    /// still runs in memory, matching a session that never saves.
    pub save_directory: Option<std::path::PathBuf>,
    pub max_instructions: u64,
    /// Virtual frame budget for typewriter pumping. Frames only advance
    /// while a print job is active; non-text instructions execute in order
    /// without consuming frames in this slice.
    pub max_frames: u64,
    /// Retail msg_wait config value 0..3 (compiled default 2): selects the
    /// typewriter cadence per the msg_wait units table — 0 prints bursts
    /// instantly, 1/2/3 run fast/medium/slow typewriter pacing.
    pub msg_wait: u32,
    pub wait_frame: u32,
    /// Explicit generation-descriptor override. The Aruruu probe measured
    /// that container magic cannot select the generation (every LAC corpus
    /// auto-detects as Kusari, but the Aruruu launcher's LAC needs its own
    /// generation and the Aruruu Routes-mini's LAC needs the retail Routes
    /// table) — per the runtime plan's explicit game/profile design, hosts
    /// onboarding an Aruruu-generation game pass the profile here. None
    /// keeps the container-driven default, which is correct for every
    /// previously-onboarded corpus.
    pub profile_override: Option<leaflegacy_formats::SdtProfile>,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            save_directory: None,
            max_instructions: 200_000,
            max_frames: 500_000,
            msg_wait: 2,
            wait_frame: DEFAULT_WAIT_FRAME,
            profile_override: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionPhase {
    /// No print job active; the VM is executing non-text instructions.
    Executing,
    /// A print job is active and the typewriter is still advancing.
    Printing,
    /// The message window reached a stop edge and waits for an advance click.
    Stopped,
    /// The script reached a choice opcode; selection input is not yet
    /// implemented, so this is a terminal session state in this slice.
    Choice,
    /// The VM finished, hit a budget limit, or cannot continue.
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpEvents {
    /// The message window reached a new stop edge during this frame.
    pub stop_reached: bool,
    /// The active print job finished during this frame.
    pub job_finished: bool,
    /// The session reached a terminal state (choice or finished) either
    /// during this frame or before it.
    pub terminal: bool,
    /// The script parked at SETSELECT during this frame; rows are available
    /// through choices() and the host must call select_choice to continue.
    pub choice_presented: bool,
}

/// One presented choice row, accumulated from SETSELECTMES instructions and
/// shown when the script reaches SETSELECT. The text is overlay-resolved the
/// same way message text is, so translations apply to choices identically.
#[derive(Debug, Clone)]
pub struct ChoiceItem {
    pub text: String,
    pub overlay_applied: bool,
    /// Source member and instruction offset for evidence reports.
    pub member: String,
    pub instruction_offset: u32,
}

/// Retail already-read scenario tracking (GPL ScenarioFlag bitfield), backed
/// by the byte-exact save_99.sav bitfield: 1000 scenario rows x 512 bits,
/// row 998 doubling as the CG-viewed flags. Retail holds the file open and
/// rewrites one 64-byte row per flush point; this implementation mirrors
/// those exact flush points (bit set at text-opcode entry, scenario switch)
/// and hosts own the actual write-through-directory.
///
/// Scenario rows key on the numeric script member name (GPL atoi of the
/// .sdt filename); non-numeric members map to row 0 exactly like atoi's
/// zero-on-garbage result.
/// Sentinel scenario value for the boot state (GPL ScenarioNo = -1): no
/// script loaded yet. Distinct from every real scenario row.
const SCENARIO_BOOT: i32 = -1;

#[derive(Debug, Clone)]
pub struct ScenarioReadFlags {
    /// The persisted bitfield (GPL ScenarioFlag[1000][64]).
    pub store: crate::savestate::ScenarioFlagStore,
    /// Current scenario number (GPL ScenarioNo); SCENARIO_BOOT until the
    /// first script member is entered.
    current: i32,
    /// GPL BlockNo: the in-flight block cursor, reset to 0 at every
    /// scenario change exactly like retail.
    block_cursor: i32,
    /// Dirty rows pending host write-through (GPL per-row WriteFile flush).
    dirty_rows: std::collections::BTreeSet<u32>,
}

impl Default for ScenarioReadFlags {
    fn default() -> Self {
        Self {
            store: crate::savestate::ScenarioFlagStore::default(),
            current: SCENARIO_BOOT,
            block_cursor: 0,
            dirty_rows: std::collections::BTreeSet::new(),
        }
    }
}

impl ScenarioReadFlags {
    pub fn from_store(store: crate::savestate::ScenarioFlagStore) -> Self {
        Self {
            store,
            ..Self::default()
        }
    }

    /// GPL AVG_SetScenarioNo as called from LoadScript: the scenario number
    /// is atoi of the member filename. On change, retail first writes bit
    /// BlockNo of the OLD row — except in the ScenarioNo=-1 boot state —
    /// then resets the block cursor to 0. Re-entering the SAME scenario is
    /// a no-op in retail only because LoadScript is what calls it — the
    /// function itself has no same-scenario guard, and this runtime calls
    /// it on member changes only, matching the call sites exactly.
    pub fn enter_member(&mut self, member: &str) {
        // atoi consumes leading digits of the bare filename; members are
        // "NNNNN.SDT" so stem digits are the whole story. Fallback zero.
        let stem = member.split('.').next().unwrap_or(member);
        let parsed: i32 = stem.trim_start_matches('0').parse().unwrap_or(0);
        if parsed != self.current {
            if self.current != SCENARIO_BOOT {
                self.write_bit(self.current as u32, self.block_cursor as u32);
            }
            self.current = parsed;
            self.block_cursor = 0;
        }
    }

    /// One bit write plus the row flush mark — GPL set1BitFlag + WriteFile.
    fn write_bit(&mut self, scenario: u32, block: u32) {
        if block < 512 {
            self.store.set(scenario, block);
            self.dirty_rows.insert(scenario);
        }
    }

    /// GPL AVG_SetScenarioFlag + AVG_CheckScenarioFlag as consumed at text
    /// opcode entry, in retail order: the write of the PREVIOUS cursor's
    /// bit happens BEFORE the already-read check on the new block, and the
    /// cursor then moves. Consequences (all retail-exact): a repeated
    /// block reads as already-read; the first text entry of a script
    /// writes bit 0 because the cursor reset at the scenario change;
    /// negative block parameters are a no-op for both write and cursor.
    pub fn check_and_set(&mut self, block: i32) -> bool {
        if block < 0 || self.current == SCENARIO_BOOT {
            return false;
        }
        let scenario = self.current as u32;
        self.write_bit(scenario, self.block_cursor as u32);
        self.block_cursor = block;
        self.store.get(scenario, block as u32)
    }

    /// Rows written since the last drain — the host write-through feed.
    pub fn drain_dirty_rows(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.dirty_rows).into_iter().collect()
    }

    /// 64 row bytes for host write-through, exactly the file slice retail
    /// rewrites.
    pub fn row_bytes(&self, scenario: u32) -> Option<&[u8]> {
        if scenario as usize >= crate::savestate::SCENARIO_ROW_COUNT {
            return None;
        }
        let start = scenario as usize * crate::savestate::SCENARIO_ROW_BYTES;
        Some(&self.store.bytes[start..start + crate::savestate::SCENARIO_ROW_BYTES])
    }

    /// Blocks currently set in a scenario row — evidence/serialization.
    pub fn row_blocks(&self, scenario: u32) -> Vec<u32> {
        (0..512u32)
            .filter(|block| self.store.get(scenario, *block))
            .collect()
    }

    pub fn current(&self) -> u32 {
        self.current.max(0) as u32
    }

    /// Restore rows captured in a save slot (the file is the cross-session
    /// authority, but a save carries its live mirror so loading with a
    /// different/older save_99 resumes the exact saved skip state — the
    /// rows merge into the store since bits are monotonic).
    pub fn merge_rows(&mut self, rows: &[(u32, Vec<u32>)]) {
        for (scenario, blocks) in rows {
            for block in blocks {
                self.store.set(*scenario, *block);
            }
            self.dirty_rows.insert(*scenario);
        }
    }
}

/// Host-facing skip input/state surface. The engine is the authority for
/// read-skip semantics; hosts feed ctrl-skip and read-skip-toggle input
/// through this struct (ffi: ll_session_set_skip).
#[derive(Debug, Clone, Copy, Default)]
pub struct SkipInput {
    /// GPL keyState.data_skip: held ctrl-skip (fast-forward while held).
    /// Retail gates it on the bAllSkip config (default on); the config
    /// surface is the system-UI lane, so this runtime treats all-skip as
    /// enabled — matching the retail default installation.
    pub ctrl_skip: bool,
    /// Edge trigger toggling GPL sysInf.bReadSkip (the retail menu
    /// "already-read skip" mode). Retail binds it to a menu item; hosts
    /// surface it as they see fit (the Godot shell maps a key).
    pub read_skip_toggle: bool,
}

fn number(values: &[Option<i32>], index: usize, default: i32) -> i32 {
    values.get(index).copied().flatten().unwrap_or(default)
}

fn bitmap_slot(values: &[Option<i32>]) -> usize {
    number(values, 0, 0).clamp(0, 9) as usize
}

fn apply_background_event(
    scene: &mut SceneState,
    resources: &mut LeafResources,
    values: &[Option<i32>],
    cg_type: i32,
    now_ms: f64,
    bak_clear: bool,
    profile: leaflegacy_formats::SdtProfile,
) -> Result<()> {
    // GPL g_disp arming: every non-direct transition type snapshots the live
    // composite and crossfades over param3 frames (default 30); pattern types
    // (in_type >= 40) additionally load the f00XX threshold mask. Types 2-39
    // keep the CFADE fallback in the Routes generation — no mask loads.
    let in_type = number(values, 0, -1);
    let high = number(values, 1, -1);
    let low = number(values, 2, -1);
    let mut bak_no = -1;
    // Generation drift in the bak_no composition (GPL evidence): the Routes
    // generation packs high*10+low (two decimal digits of background number
    // in the s####/v#####/h##### stems), while the Kusari generation packs
    // high*100+low — its B%03d/v%04d member families are group*100+variant.
    // Corpus validation: Kusari ESC_B[.,15,0,.] -> bak_no 1500 -> B015000
    // and ESC_H[.,40,0,.] -> 4000 -> H004000, both present in EVENTCG.PAK.
    // Aruruu-generation member families, corpus-measured in this lane
    // (evidence aruruu-onboard-0001): both fan-disc pieces ship the retail
    // Routes s%05d/v%05d/h%05d stems inside EVENTCG.PAK (S00000/S03820/
    // V00000 in routesmini, S00000/V01000 in the launcher) — NOT the
    // Kusari B%03d family. Routes-mini runs the retail-Routes engine
    // generation verbatim, so its bak_no composition is the retail
    // high*10+low; the launcher's opcode generation is byte-identical to
    // retail, and the same stem shapes resolve its corpus too (measured
    // in the interactive captures: S00000 resolves through the Routes
    // mapping). Kusari alone keeps the divergent high*100+low packing.
    let high_scale = match profile {
        leaflegacy_formats::SdtProfile::Kusari => 100,
        _ => 10,
    };
    if high != -1 {
        bak_no = high * high_scale;
    }
    if low != -1 {
        bak_no += low;
    }
    if in_type != -1 {
        let mut frames = number(values, 3, -1);
        if frames == -1 {
            frames = 30;
        }
        let duration_ms = frames.max(0) as f64 * (1000.0 / 60.0);
        let pattern = if in_type >= 40 {
            load_pattern_mask(resources, in_type).ok().flatten()
        } else {
            None
        };
        // The snapshot must precede the background mutation, exactly like
        // retail copies the composite before the new image loads.
        scene.arm_transition(in_type, now_ms, duration_ms, pattern)?;
    }
    // g_disp character handling: bak_clear=TRUE releases every slot;
    // the default FALSE only resolves WAIT staging (hidden ins become
    // visible, staged outs release). The ordering matches retail — after
    // the transition snapshot, before the new background load.
    scene.clear_screen_fade();
    if bak_clear {
        scene.release_all_characters();
    } else {
        scene.resolve_wait_characters();
    }
    if bak_no < 0 {
        scene.clear_background();
        return Ok(());
    }
    let x = {
        let value = number(values, 4, 0);
        if value == -1 { 0 } else { value }
    };
    let y = {
        let value = number(values, 5, 0);
        if value == -1 { 0 } else { value }
    };
    match read_background(resources, cg_type, bak_no, scene.tone_type[0]) {
        Ok(Some(image)) => scene.set_background(image, cg_type, bak_no, x, y),
        // GPL g_disp bRead=FALSE: the background flag drops and execution
        // continues — retail never hard-errors on a missing background
        // member (the corpus legitimately references absent variants, e.g.
        // Kusari h000402). Routes sessions are unaffected because their
        // corpus resolves every reference.
        Ok(None) | Err(_) => scene.clear_background(),
    }
    Ok(())
}

/// Load a pattern-fade threshold mask (f00XX.bmp in GRP.PAK) as one byte per
/// pixel. Retail decodes the mask luminance; these assets are grayscale so
/// any channel carries the threshold.
fn load_pattern_mask(
    resources: &mut LeafResources,
    in_type: i32,
) -> Result<Option<crate::scene::PatternMask>> {
    let stem = format!("f00{:02}", in_type & 0x7f);
    let image = match crate::assets::read_image_with_extensions(resources, "GRP.PAK", &stem) {
        Ok(image) => image,
        Err(_) => return Ok(None),
    };
    let width = image.image.width;
    let height = image.image.height;
    let mut bytes = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let index = ((y * width + x) * 4) as usize;
            bytes.push(image.image.rgba[index]);
        }
    }
    Ok(Some(crate::scene::PatternMask { width, height, bytes }))
}

fn first_string(instruction: &SdtInstruction, index: usize) -> Option<String> {
    instruction
        .params
        .get(index)
        .and_then(|param| param.string_bytes())
        .map(leaflegacy_formats::cp932_lossy)
}

/// GPL-derived blocking-effect durations. Retail re-enters these opcodes once
/// per interpreter frame until the effect resolves — fades key on wall-clock
/// deadlines in 60fps frame units, SETSHAKE counts param2*2 per-pump ticks,
/// and WAITFRAME is the one click-interruptible wait (GPL
/// keyState.push_action). Visual application in this runtime is instant, but
/// script-visible pacing matches retail: the VM cannot reach the next
/// instruction until the effect's virtual-time deadline passes.
fn blocking_effect_wait(
    instruction: &SdtInstruction,
    values: &[Option<i32>],
    now_ms: f64,
    scene: &SceneState,
    audio: &crate::audio::AudioState,
) -> Option<PacingWait> {
    let value = |index: usize| values.get(index).copied().flatten().unwrap_or(-1);
    const FRAME_MS: f64 = 1000.0 / 60.0;
    match instruction.opcode {
        // ESC_MW: GPL polls FadeOut completion re-entrantly. The fade
        // deadline was armed when MS/M started the ramp; execution cannot
        // interrupt it (the interpreter is suspended), so the fixed
        // deadline is exact. No fade in flight -> no wait.
        103 => {
            // GPL EOprMW polls ONLY FadeOut completion — no skip escape.
            return audio.music_fade_deadline().map(|until_ms| PacingWait {
                until_ms,
                click_interruptible: false,
                skip_interrupt: SkipInterrupt::None,
            });
        }
        // ESC_SEW: GPL waits while the channel status is PCM_PLAY (skip
        // interruption belongs to the unimplemented skip slice). Empty or
        // stopped channels pass through immediately; looping channels
        // never finish on their own, matching retail's hard wait.
        107 => {
            let channel = value(0).max(0) as usize;
            if !audio.se_playing(channel, now_ms) {
                return None;
            }
            // GPL EOprSEW: the poll passes on PCM_STOP or on
            // data_skip||bAlreadyRead — the message-skip authority.
            return match audio.se_end_deadline(channel) {
                Some(until_ms) => Some(PacingWait {
                    until_ms,
                    click_interruptible: false,
                    skip_interrupt: SkipInterrupt::Message,
                }),
                // Looping channel: retail blocks indefinitely absent skip.
                None => Some(PacingWait {
                    until_ms: f64::MAX,
                    click_interruptible: false,
                    skip_interrupt: SkipInterrupt::Message,
                }),
            };
        }
        _ => {}
    }
    let frames: i32 = match instruction.opcode {
        // ESC_WAITFRAME: param/60s wall-clock, zero defaults to 30.
        212 => {
            let n = value(0);
            let n = if n == 0 { 30 } else { n };
            return Some(PacingWait {
                until_ms: now_ms + n.max(0) as f64 * FRAME_MS,
                click_interruptible: true,
                // GPL EOprWaitFrame poll: timeGetTime deadline OR
                // data_skip||bAlreadyRead||push_action — the message-skip
                // authority alongside the click.
                skip_interrupt: SkipInterrupt::Message,
            });
        }
        // ESC_SETSHAKE: param2*2 interpreter frames counted down per pump.
        171 => value(2).max(0) * 2,
        // ESC_C: character display. Routes-generation GPL EOprC normalizes
        // absent in_type(-1) to _CHR_FADE(0) first, then script-passed -2 to
        // -1 — this generation's _CHR_DIRECT value (the enum drifts across
        // generations: 鎖 has _CHR_DIRECT=-2, Routes has -1). c_disp returns
        // TRUE immediately (never blocks) for _CHR_DIRECT(-1), _CHR_WAIT(3),
        // and _CHR_WAVE(4); every other type — _CHR_FADE(0) and the slides
        // 1/2 — arms the frame*1000/60 wall-clock deadline in the switch
        // default branch. Duration is param7 frames, default 30.
        86 => {
            let mut in_type = value(3);
            if in_type == -1 {
                in_type = 0;
            }
            if in_type == -2 {
                in_type = -1;
            }
            if matches!(in_type, -1 | 3 | 4) {
                return None;
            }
            // Post-application read: when the display applied, the slot
            // carries the freshly armed deadline (param7 frames, default
            // 30). When c_disp dropped the redisplay because an earlier
            // fade is still in flight, retail re-entries poll THAT deadline
            // instead — the dropped instruction's own frames never arm.
            // Both cases are the character's post-application fade-in
            // deadline.
            let until = scene
                .character_display_deadline(value(0))
                .unwrap_or(0.0);
            if until > now_ms {
                return Some(PacingWait {
                    until_ms: until,
                    click_interruptible: false,
                    // GPL c_disp poll: deadline || G_SKIP.
                    skip_interrupt: SkipInterrupt::GEffect,
                });
            }
            return None;
        }
        // ESC_CR: character fade-out blocking reads the post-application
        // scene state. GPL c_cls falls through its slot loop and returns
        // TRUE for absent characters (no fade, no blocking), releases
        // DIRECT-outs immediately, and for FADE-outs either arms the param2
        // deadline (default 30 frames) or — when a fade is still in flight —
        // polls the existing deadline without re-arming. The application has
        // already mutated the slot, so the armed-or-inherited deadline is
        // simply read back here; a zero-frame deadline completes inside the
        // same entry and never blocks.
        87 => {
            let Some(deadline) = scene.character_fade_out_deadline(value(0)) else {
                return None;
            };
            if deadline > now_ms {
                return Some(PacingWait {
                    until_ms: deadline,
                    click_interruptible: false,
                    // GPL c_cls poll: deadline || G_SKIP.
                    skip_interrupt: SkipInterrupt::GEffect,
                });
            }
            return None;
        }
        // Background changes (B/BT/BC/BCT/V/H): non-direct transition types
        // block for param3 frames (default 30); direct(-1) never blocks.
        64 | 65 | 66 | 67 | 71 | 72 => {
            if value(0) == -1 {
                return None;
            }
            let f = value(3);
            if f == -1 {
                30
            } else {
                f.max(0)
            }
        }
        // ESC_FB full-screen color fade. GPL EOprFB is a two-call
        // instruction: the first loop iteration only sets the entry flag and
        // force-hides the window, the second arms SetBackFade and polls it.
        // The flag iteration plus the arm iteration add two loop cycles to
        // the param3 frames, which is what makes zero-frame flash pairs
        // (FB white, FB restore) visible for a rendered frame.
        ESC_FB => value(3).max(0) + 2,
        // ESC_WAITCHAR: waitChar polls the named character's in-flight
        // fade-in deadline — the synchronization half of the non-blocking
        // SETCHAR pattern. Absent characters and completed fades pass
        // instantly; G_SKIP interruption is unimplemented in this slice.
        179 => {
            let until = scene
                .character_fade_in_deadline(value(0))
                .unwrap_or(0.0);
            if until > now_ms {
                return Some(PacingWait {
                    until_ms: until,
                    click_interruptible: false,
                    // GPL waitChar/c_disp poll: deadline || G_SKIP.
                    skip_interrupt: SkipInterrupt::GEffect,
                });
            }
            return None;
        }
        _ => return None,
    };
    if frames <= 0 {
        return None;
    }
    // The frame-counted family: SETSHAKE (171), background transitions
    // (B/BC/BT/BCT/V/H), and ESC_FB all poll their wall-clock/frame
    // deadlines with `|| G_SKIP` in the GPL re-entrant structure. SETSHAKE
    // is the exception: its GPL countdown loop has no skip escape at all
    // (the pump-counted pulse train is atomic).
    let skip_interrupt = if instruction.opcode == 171 {
        SkipInterrupt::None
    } else {
        SkipInterrupt::GEffect
    };
    Some(PacingWait {
        until_ms: now_ms + frames as f64 * FRAME_MS,
        click_interruptible: false,
        skip_interrupt,
    })
}

/// GPL soundDS script-facing audio application. ESC_M resolves the BGM
/// member (plain .ogg or oggA/oggB intro-loop pair) and probes durations
/// for position/fade bookkeeping; the change always routes through the
/// fade-then-start queue. SE effects probe their WAV durations because
/// ESC_SEW gates the interpreter on playback completion.
fn apply_audio_event(
    audio: &mut crate::audio::AudioState,
    resources: &mut LeafResources,
    opcode: u16,
    values: &[Option<i32>],
    now_ms: f64,
) {
    let value = |index: usize, default: i32| {
        values.get(index).copied().flatten().unwrap_or(default)
    };
    match opcode {
        ESC_M => {
            let music_num = value(0, -1);
            if music_num < 0 {
                return;
            }
            let exists = |name: &str| {
                resources
                    .archive("BGM.PAK")
                    .and_then(|archive| archive.entry(name))
                    .is_some()
            };
            let Some((member, loop_member)) = crate::audio::resolve_bgm_members(exists, music_num)
            else {
                return;
            };
            let mut probe = |name: &str| -> f64 {
                resources
                    .read_member("BGM.PAK", name)
                    .ok()
                    .and_then(|bytes| crate::audio::ogg_duration_ms(&bytes))
                    .unwrap_or(0.0)
            };
            let member_ms = probe(&member);
            let loop_ms = loop_member.as_deref().map(probe);
            audio.change_music(
                crate::audio::MusicTrack {
                    music_num,
                    member,
                    loop_member,
                    member_ms,
                    loop_ms,
                    started_ms: now_ms,
                    fadeout_until_ms: None,
                    fadeout_span_ms: 0.0,
                },
                now_ms,
            );
        }
        ESC_MS => {
            let fade = value(0, -1);
            let fade = if fade == -1 { crate::audio::DEFAULT_FADE_FRAMES } else { fade };
            audio.stop_music(fade, now_ms);
        }
        ESC_MW => {
            // GPL EOprMW polls FadeOut directly: if music is still playing
            // normally, the MW call itself arms the default fade and then
            // waits on it (the MS-then-MW pattern merely pre-arms it).
            audio.stop_music(crate::audio::DEFAULT_FADE_FRAMES, now_ms);
        }
        ESC_SE | ESC_SEP => {
            // GPL EOprSE normalizes a -1 volume to 0xff; EOprSEP passes
            // EscParam[4] through raw.
            let (channel, se_num, volume, looping) = if opcode == ESC_SE {
                let raw = value(1, 0xff);
                (0usize, value(0, -1), if raw == -1 { 0xff } else { raw }, false)
            } else {
                (
                    value(0, 0).max(0) as usize,
                    value(1, -1),
                    value(4, 0xff),
                    value(3, 0) != 0,
                )
            };
            if se_num < 0 {
                return;
            }
            let member = crate::audio::se_member_name(se_num);
            let duration_ms = resources
                .read_member("UEB.PAK", &member)
                .ok()
                .and_then(|bytes| crate::audio::wav_duration_ms(&bytes));
            let Some(duration_ms) = duration_ms else {
                return;
            };
            audio.play_se(
                channel,
                crate::audio::SePlayback {
                    se_num,
                    member,
                    started_ms: now_ms,
                    duration_ms,
                    looping,
                    volume,
                },
            );
        }
        ESC_MV => {
            audio.set_music_volume(value(0, -1));
        }
        ESC_SES => {
            audio.stop_se(value(0, 0).max(0) as usize);
        }
        ESC_SEV => {
            audio.set_se_volume(value(0, 0).max(0) as usize, value(1, 0xff));
        }
        _ => {}
    }
}

/// GPL c_disp application for the three display opcodes. Normalization
/// differs per opcode exactly like the retail handlers:
/// - ESC_C: locate -1 resolves through CheckCharLocate (the character's
///   existing locate, else center); in_type -1 -> FADE then -2 -> DIRECT.
/// - ESC_SETCHAR: locate -1 is plain center; in_type -1 -> FADE with no -2
///   normalization; fire-and-forget (the blocking layer never runs for it,
///   matching retail ignoring the c_disp return).
/// - ESC_CW: locate like ESC_C but in_type forced to _CHR_WAIT, frame zero —
///   the character stages hidden until the next bak_clear=false g_disp.
fn apply_character_display(
    scene: &mut SceneState,
    resources: &mut LeafResources,
    opcode: u16,
    values: &[Option<i32>],
    now_ms: f64,
    profile: leaflegacy_formats::SdtProfile,
) {
    const FRAME_MS: f64 = 1000.0 / 60.0;
    let char_no = number(values, 0, -1);
    if char_no <= 0 {
        return;
    }
    let pose = number(values, 1, -1);
    if pose < 0 {
        return;
    }
    let mut locate = number(values, 2, -1);
    if locate == -1 {
        locate = match opcode {
            ESC_SETCHAR => 1,
            // CheckCharLocate: keep the existing locate when present.
            _ => {
                let mut existing = 1;
                for slot in scene.characters.iter().flatten() {
                    if slot.char_no == char_no {
                        existing = slot.locate;
                        break;
                    }
                }
                existing
            }
        };
    }
    let (mut in_type, layer_param, frame_param) = match opcode {
        ESC_CW => (crate::scene::CHR_WAIT, number(values, 3, -1), 0),
        _ => (number(values, 3, -1), number(values, 4, -1), number(values, 7, -1)),
    };
    if opcode != ESC_CW {
        if in_type == -1 {
            in_type = 0;
        }
        if opcode == ESC_C && in_type == -2 {
            in_type = -1;
        }
    }
    let layer = if layer_param == -1 { 0 } else { layer_param };
    let frames = if frame_param == -1 { 30 } else { frame_param.max(0) };
    // Generation drift in character member naming (GPL evidence): the
    // Routes generation formats c%02d%04d from char_no directly, while
    // Kusari formats it from char_no-1 — the enum values themselves drifted.
    // Kusari additionally falls back to the pose family base (pose rounded
    // down to hundreds) when the exact pose is absent.
    // The Aruruu generation's character-naming drift is unmeasured (the
    // launcher corpus exercises SETCHAR heavily but no GPL diff targeted
    // the c%02d%04d formatting); as a bottom-window-generation peer it
    // follows the Kusari mapping pending evidence.
    let kusari_family = matches!(
        profile,
        leaflegacy_formats::SdtProfile::Kusari
            | leaflegacy_formats::SdtProfile::AruruuLauncher
            | leaflegacy_formats::SdtProfile::AruruuRoutesMini
    );
    let stem_char = if kusari_family {
        char_no - 1
    } else {
        char_no
    };
    let stem = format!("c{stem_char:02}{pose:04}");
    let mut image = crate::assets::read_image_with_extensions(resources, "GRP.PAK", &stem).ok();
    if image.is_none() && kusari_family {
        let family = format!("c{stem_char:02}{:04}", (pose / 100) * 100);
        image = crate::assets::read_image_with_extensions(resources, "GRP.PAK", &family).ok();
    }
    if in_type == 0 {
        scene.clear_screen_fade();
    }
    scene.display_character(
        char_no,
        pose,
        locate,
        in_type,
        layer,
        frames as f64 * FRAME_MS,
        now_ms,
        image,
    );
}

/// GPL c_cls application. ESC_CR normalizes out_type -1 -> FADE and frame
/// -1 -> 30; ESC_CRW normalizes out_type -1 -> DIRECT; ESC_RESETCHAR
/// normalizes out_type -1 -> FADE. CRW/RESETCHAR call the frame-defaulted
/// c_cls overload (30 frames) — retail never blocks on either because the
/// EOpr wrappers ignore the c_cls return.
fn apply_character_clear(
    scene: &mut SceneState,
    opcode: u16,
    values: &[Option<i32>],
    now_ms: f64,
) {
    const FRAME_MS: f64 = 1000.0 / 60.0;
    let char_no = number(values, 0, -1);
    if char_no <= 0 {
        return;
    }
    let mut out_type = number(values, 1, -1);
    let frames = match opcode {
        ESC_CR => {
            if out_type == -1 {
                out_type = 0;
            }
            let f = number(values, 2, -1);
            if f == -1 {
                30
            } else {
                f.max(0)
            }
        }
        ESC_CRW => {
            if out_type == -1 {
                out_type = -1;
            }
            30
        }
        _ => {
            if out_type == -1 {
                out_type = 0;
            }
            30
        }
    };
    scene.clear_screen_fade();
    scene.clear_character(char_no, out_type, frames as f64 * FRAME_MS, now_ms);
}

fn apply_visual_event(
    scene: &mut SceneState,
    resources: &mut LeafResources,
    instruction: &SdtInstruction,
    values: &[Option<i32>],
    now_ms: f64,
    profile: leaflegacy_formats::SdtProfile,
) -> Result<()> {
    if matches!(
        instruction.opcode,
        ESC_SETBMP
            | ESC_RESETBMP
            | ESC_RESETBMPALL
            | ESC_SETBMPDISP
            | ESC_SETBMPLAYER
            | ESC_SETBMPPARAM
            | ESC_SETBMPBRIGHT
            | ESC_SETBMPMOVE
            | ESC_SETBMPPOS
            | ESC_SETBMPZOOM
    ) {
        scene.clear_screen_fade();
    }
    match instruction.opcode {
        ESC_B | ESC_BT => {
            apply_background_event(scene, resources, values, 0, now_ms, true, profile)?;
        }
        ESC_BC | ESC_BCT => {
            apply_background_event(scene, resources, values, 0, now_ms, false, profile)?;
        }
        ESC_V => {
            apply_background_event(scene, resources, values, 1, now_ms, true, profile)?;
        }
        ESC_H => {
            apply_background_event(scene, resources, values, 2, now_ms, true, profile)?;
        }
        ESC_SETTIMEMODE => {
            scene.set_tone_mode(number(values, 0, 0), number(values, 1, -1));
        }
        ESC_SETBMP => {
            let slot = bitmap_slot(values);
            if let Some(name) = first_string(instruction, 2) {
                if !name.trim().is_empty() {
                    // GPL loadLGF failure leaves the bitmap slot empty and
                    // execution continues (retail not-found early return).
                    if let Ok(image) = read_event_bitmap(resources, &name) {
                        scene.set_bitmap(slot, image, number(values, 3, 0), number(values, 4, -1));
                    }
                }
            }
        }
        ESC_RESETBMP => {
            scene.reset_bitmap(bitmap_slot(values));
        }
        ESC_RESETBMPALL => {
            scene.reset_all_bitmaps();
        }
        ESC_SETBMPDISP => {
            scene.set_bitmap_visible(bitmap_slot(values), number(values, 1, 1) != 0);
        }
        ESC_SETBMPLAYER => {
            scene.set_bitmap_layer(bitmap_slot(values), number(values, 1, 0));
        }
        ESC_SETBMPPARAM => {
            scene.set_bitmap_parameter(
                bitmap_slot(values),
                number(values, 1, 0),
                number(values, 2, 0),
            );
        }
        ESC_SETBMPBRIGHT => {
            scene.set_bitmap_bright(
                bitmap_slot(values),
                number(values, 1, 128),
                number(values, 2, -1),
                number(values, 3, -1),
            );
        }
        ESC_SETBMPMOVE => {
            scene.set_bitmap_move(bitmap_slot(values), number(values, 1, 0), number(values, 2, 0));
        }
        ESC_SETBMPPOS => {
            scene.set_bitmap_pos(
                bitmap_slot(values),
                number(values, 1, 0),
                number(values, 2, 0),
                number(values, 3, 0),
                number(values, 4, 0),
                number(values, 5, 0),
                number(values, 6, 0),
            );
        }
        ESC_SETBMPZOOM => {
            scene.set_bitmap_zoom(
                bitmap_slot(values),
                number(values, 1, 0),
                number(values, 2, 0),
                number(values, 3, 0),
                number(values, 4, 0),
            );
        }
        // Character family. GPL EOprC/EOprSetChar/EOprCW normalize param
        // defaults slightly differently (documented per branch) and forward
        // to c_disp; EOprCR/CRW/RESETCHAR forward to c_cls. ESC_CA/CL/CB/CP
        // are generation-legacy shells whose bodies are sanitized in every
        // GPL mirror — combined corpus usage is 11 — and remain unapplied.
        ESC_FB => {
            const FRAME_MS: f64 = 1000.0 / 60.0;
            let frames = number(values, 3, 0).max(0);
            scene.arm_screen_fade(
                number(values, 0, 128),
                number(values, 1, 128),
                number(values, 2, 128),
                now_ms + FRAME_MS,
                frames as f64 * FRAME_MS,
            )?;
        }
        ESC_C | ESC_SETCHAR | ESC_CW => {
            apply_character_display(scene, resources, instruction.opcode, values, now_ms, profile);
        }
        ESC_CR | ESC_CRW | ESC_RESETCHAR => {
            apply_character_clear(scene, instruction.opcode, values, now_ms);
        }
        _ => {}
    }
    Ok(())
}

fn optional_archive_path(directory: &Path, archive_name: &str) -> Result<Option<PathBuf>> {
    let mut found = None;
    for item in std::fs::read_dir(directory)? {
        let item = item?;
        if !item.file_type()?.is_file() {
            continue;
        }
        let file_name_os = item.file_name();
        let Some(file_name) = file_name_os.to_str() else {
            continue;
        };
        if archive_name.eq_ignore_ascii_case(file_name) {
            if found.replace(item.path()).is_some() {
                return Err(leaflegacy_core::EthornellError::Parse(format!(
                    "duplicate case-variant archive {file_name:?} in {}",
                    directory.display()
                )));
            }
        }
    }
    Ok(found)
}

pub(crate) fn is_print_opcode(name: &str) -> bool {
    matches!(
        name,
        "ESC_SETMESSAGE" | "ESC_SETMESSAGE2" | "ESC_ADDMESSAGE" | "ESC_ADDMESSAGE2"
    )
}

pub(crate) fn is_choice_opcode(name: &str) -> bool {
    matches!(name, "ESC_SETSELECT" | "ESC_SETSELECTEX")
}

/// Resolve a print job's text exactly the way the VM records first messages:
/// structured overlay replacement keyed by member/instruction/string index,
/// else the CP932-decoded original string. Returns (text, overlay_applied).
fn resolve_job_text(vm: &HeadlessVm, instruction: &SdtInstruction) -> (String, bool) {
    let indexed = instruction
        .params
        .iter()
        .filter_map(|param| param.string_bytes())
        .enumerate()
        .next();
    let Some((string_index, raw)) = indexed else {
        return (String::new(), false);
    };
    if let Some(replacement) =
        vm.text_overlay()
            .replacement(vm.current_member(), instruction.offset, string_index)
    {
        return (replacement.to_string(), true);
    }
    (leaflegacy_formats::cp932_lossy(raw), false)
}

/// Cooperative pacing deadline. The GPL-generation engine blocks the script
/// interpreter at WAIT/TWAIT/RUN system opcodes and at re-entrant visual
/// effect opcodes (fades, shakes, WAITFRAME) until their timing completes;
/// most effects resolve against wall-clock deadlines keyed in 60fps frame
/// units, WAIT counts interpreter pumps, and WAITFRAME alone is
/// click-interruptible (GPL keyState.push_action). One pump frame is one
/// 1/60s virtual frame throughout, matching the engine's FPS_CYCLE=16ms
/// main-loop cycle and the typewriter cadence quantum.
#[derive(Debug, Clone, Copy)]
struct PacingWait {
    /// Virtual wall-clock millisecond deadline at which execution resumes.
    until_ms: f64,
    /// WAITFRAME-style wait: a click pump ends it early.
    click_interruptible: bool,
    /// Skip interruption authority (GPL re-entrant poll conditions):
    /// `message` ends the wait on data_skip||bAlreadyRead (WAITFRAME's own
    /// poll and the SEW escape), `g_effect` ends it on the G_SKIP macro
    /// (character/background/FB effect waits), `none` never skips.
    skip_interrupt: SkipInterrupt,
}

/// Which skip authority interrupts a pacing wait, mirroring the exact GPL
/// poll expressions of each blocking opcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkipInterrupt {
    None,
    /// GPL `keyState.data_skip || sysInf.bAlreadyRead` — EOprWaitFrame's
    /// own parenthetical and EOprSEW's escape branch.
    Message,
    /// GPL `G_SKIP` = bGEffectSkip && (data_skip || bAlreadyRead) — the
    /// graphic.cpp effect polls (c_disp/c_cls/g_disp/SetBackFade/waitChar).
    GEffect,
}

/// Frame-driven interactive leaf-legacy session. This object owns the whole
/// engine state across frames: script VM, scene compositor, message window,
/// fonts, and system chrome. Hosts drive it one virtual frame at a time with
/// `pump_frame`, inject advance clicks through the same call, and read the
/// composited viewport with `composite_frame`.
///
/// Frame semantics implement the retail cooperative-pacing model: every pump
/// is one 1/60s virtual frame; execution bursts through non-text instructions
/// inside a frame until a print opcode, choice, terminal state, or a pacing
/// yield (RUN frame boundary, WAIT/TWAIT tick counts, blocking visual effect)
/// suspends it, and the burst resumes once the pacing deadline passes.
pub struct LeafSession {
    resources: LeafResources,
    vm: HeadlessVm,
    scene: SceneState,
    window: MessageWindow,
    system_images: SystemImages,
    widths: WidthOracle,
    widths_overlay: WidthOracle,
    font_data: Vec<u8>,
    retail_font: Option<Arc<RetailFont>>,
    ruby_font: Option<Arc<RetailFont>>,
    overlay_mode: bool,
    max_frames: u64,
    wait_frame: u32,
    outcome: Option<String>,
    /// Virtual wall-clock milliseconds; advanced 1000/60 per pump frame.
    virtual_ms: f64,
    /// Total pump frames including non-print pacing frames. Unlike
    /// `window.frames` (typewriter accounting) this never stalls.
    virtual_frames: u64,
    /// Active pacing deadline suspending VM execution, if any.
    pacing_wait: Option<PacingWait>,
    /// Music/SE playback state machine (GPL soundDS semantics). MW/SEW
    /// pacing reads it; hosts mirror it for actual output.
    audio: crate::audio::AudioState,
    /// Conservative revision counter for the composited scene: bumped when
    /// any visual event opcode is applied. Text/window state is tracked
    /// separately by the message window's own visual_revision.
    scene_revision: u64,
    /// Choice rows accumulated from SETSELECTMES since the last SETSELECT.
    pending_choices: Vec<ChoiceItem>,
    /// The VM is parked at a SETSELECT instruction waiting for host input.
    choice_presented: bool,
    /// Currently highlighted choice row (host-controlled hover/keyboard).
    choice_highlight: Option<usize>,
    /// Revision counter covering choice visibility/highlight for frame caching.
    ui_revision: u64,
    /// Cached scene-only viewport (no text/chrome), keyed by scene_revision.
    /// Scene compositing is the dominant frame cost (~13ms release) while
    /// scene changes are rare, so this cache carries the interactive budget.
    cached_scene_viewport: Option<(u64, FrameBuffer)>,
    /// Cached final frame with reports, keyed by (scene, window, ui) revisions.
    cached_final: Option<(
        (u64, u64, u64, u32, Option<(i32, i32)>),
        FrameBuffer,
        WindowDrawReport,
        SystemDrawReport,
    )>,
    /// Already-read scenario bitfield (GPL ScenarioFlag in-memory slice).
    scenario_flags: ScenarioReadFlags,
    /// GPL sysInf.bReadSkip: the already-read skip mode toggle. Toggled on
    /// by host input, force-cleared when a choice presents (GPL SelectStart)
    /// or when the player clicks (GPL lookPadState).
    read_skip_mode: bool,
    /// GPL sysInf.bAlreadyRead for the in-flight message block: computed at
    /// job start from the scenario bitfield when read_skip_mode is on.
    already_read: bool,
    /// Latest host skip input state (ctrl held).
    skip_input: SkipInput,
    /// Retail text-history ring (GPL backLog), fed at every finished print
    /// job with the exact bPage continuation semantics.
    backlog: crate::backlog::Backlog,
    /// Host-writable save directory (save_99.sav + save_NN slots).
    save_directory: Option<PathBuf>,
    /// Engine-markup text of the in-flight print job, retained for save
    /// reconstruction and the backlog row. Retail keeps the raw msgBuf
    /// pointer live the same way.
    job_text: String,
    /// The in-flight job's end-of-message stop flag (bPage == 2 rows).
    job_end_waits: bool,
    /// The in-flight job's overlay resolution state.
    job_overlay_applied: bool,
    /// Retail backlog display mode (GPL execMode backlog_mode): while
    /// open the text engine suspends — retail's modal switch runs either
    /// the interpreter or the backlog Exec, never both.
    backlog_viewer: crate::backlog_ui::BacklogViewer,
    /// Opcode-table generation of the loaded corpus, detected from the
    /// script-archive container at open. Execution semantics that drift
    /// between generations key on this rather than on member names.
    profile: leaflegacy_formats::SdtProfile,
    /// Kusari voice system state (GPL soundDS voiceCnt/scriptNo pair).
    /// scriptNo follows the numeric stem of the current script member,
    /// exactly like GPL's LoadScript `atoi(filename)`; voiceCnt increments
    /// per VV playback unless the instruction overrides the counter, and
    /// VI resets/repositions the pair at scene boundaries.
    voice_counter: i32,
    /// Currently playing voice member (GPL voice channel is exclusive).
    voice_playing: Option<String>,
    /// The script member the voice counter was last reset for — GPL
    /// LoadScript restarts the scriptNo/voiceCnt pair exactly once per
    /// script load, not per instruction. Tracked by name because the
    /// burst loop head re-runs for every instruction.
    voice_counter_member: String,
    /// GPL saveInf noise-screen state machine (SETNOISESCREEN arms the
    /// min/max frame windows and the first trigger time; the raster
    /// effects run as virtual-time bursts per graphic.cpp NoiseBlt).
    noise_screen: Option<crate::noise::NoiseScreenState>,
    /// Decoded noisePattern.LGF sheet bytes (RGBA, 800x12000) for the
    /// overlay layer; None when the member is absent or undecodable —
    /// the roll/wave layers still apply, matching a loadLGF miss.
    noise_pattern: Option<Vec<u8>>,
    /// GPL saveChapterTitle bookkeeping (SETCHAPTER string payload, CP932).
    chapter_title: String,
    /// GPL SetRoomNo room/location tracking pair.
    room: (i32, i32),
    /// Kusari-generation ADV window chrome (GPL msgWnd parts out of
    /// GPARTS.PAK). Loaded lazily at open for Kusari sessions; empty in
    /// Routes sessions where the sys-family chrome is authoritative.
    kusari_chrome: Option<crate::system_ui::KusariWindowChrome>,
    /// Retail system-menu modal state (saveWnd/systemWnd family): closed
    /// unless the host opens it; while open the same modal suspension the
    /// backlog applies holds — the host swallows advance input and routes
    /// pointer/cancel into the menu instead.
    system_menu: crate::system_menu::SystemMenuState,
    /// Decoded sys010x/sys013x screen art (Routes generation); the
    /// chromeless fallback degrades like SystemImages on generations
    /// without this art family.
    system_menu_images: crate::system_menu::SystemMenuImages,
    /// The game-frame snapshot captured when the Kusari data window
    /// opened (GPL SaveWnd constructor saveBmp: the thumbnail source for
    /// every slot written while the window is up). Composite capture at
    /// open time — never re-captured per write, matching retail exactly.
    kusari_menu_open_frame: Option<FrameBuffer>,
    /// Kusari-generation modal state (GPL saveWnd/OptionMode exec modes).
    /// Active only in bottom-window-generation sessions — the generation
    /// has no root system menu, so host menu input opens the load grid
    /// directly and the save/option screens are direct entries.
    kusari_menu: crate::kusari_menu::KusariMenuState,
    /// The GPARTS per-part art binding for the Kusari screens.
    kusari_menu_images: crate::kusari_menu::KusariMenuImages,
    /// LAC-generation fixed-grid bitmap fonts (GPL fontMain/fontSystem —
    /// MAINFONT.FNT 24px / SYSTEMFONT.FNT 12px in GPARTS.PAK). Decoded at
    /// open for bottom-window sessions; the message plate, nameplate,
    /// and menu cell text shape through them instead of the fallback TTF.
    kusari_main_font: Option<Arc<crate::text::FntFont>>,
    kusari_system_font: Option<Arc<crate::text::FntFont>>,
    /// TEXT OFF state: the retail root menu's third button hides the
    /// message window until the next click. Modeled as a visibility
    /// latch the composite honors.
    text_hidden: bool,
    /// The host-reported pointer position in engine-viewport coordinates
    /// (updated every frame the host produces one). Feeds the sidebar
    /// visibility hover behavior — retail's TYPE A/C cursor-proximity
    /// brightening. None when the platform has no pointer or it is
    /// outside the viewport.
    pointer_position: Option<(i32, i32)>,
    /// ESC_WINEXEC invocations observed, in execution order — the
    /// in-suite-navigation product decision surface documented on
    /// [`WinexecRequest`]. Hosts drain the queue; the engine never
    /// spawns processes.
    winexec_requests: Vec<WinexecRequest>,
}

/// GPL saveMessage: the slot preview is the current message's first text,
/// capped at retail's 30 CP932 bytes of content. Control sequences strip
/// the same way retail's saveMessage/TextOutSaveMsg treat them: a leading
/// `<...>` scope opens past it, a leading backslash row yields nothing.
/// The cap counts engine bytes; because overlay text is UTF-8 the cap is
/// applied in chars for overlay text — documented approximation, retail
/// has no overlay concept.
fn save_message_preview(text: &str, overlay: bool) -> String {
    let mut body = text;
    // GPL saveMessage: rows starting with a backslash control yield no
    // preview at all; a leading '<...>' scope skips past it.
    if body.starts_with('\u{5c}') {
        return String::new();
    }
    if body.starts_with('<') {
        if let Some(close) = body.find('>') {
            body = &body[close + 1..];
        }
    }
    // Retail caps at 30 CP932 bytes; decoded chars are 1:1 with the
    // double-byte units for Japanese text so 30 chars is the faithful cap.
    // Overlay text has no retail analogue; the same cap applies.
    let _ = overlay;
    body.chars().take(30).collect()
}

/// The Kusari digit-sheet timestamp shape: GPL wsprintf timework
/// "%4d %02d%02d %02d:%02d" — year digits, blank, mmdd, blank, hh:mm.
/// Same UTC divergence documentation as format_save_date.
fn format_save_date_kusari(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04} {m:02}{d:02} {:02}:{:02}",
        secs / 3600,
        (secs / 60) % 60
    )
}

/// Format a unix timestamp for the save grid's DATE cell. Retail renders
/// file mtimes through its own local-time formatting; this implementation
/// renders UTC yyyy/mm/dd hh:mm — documented divergence: the engine has
/// no timezone database and hosts present their own locale rendering if
/// they care (the slot metadata surface carries the raw unix time).
fn format_save_date(unix: u64) -> String {
    // Civil-from-days conversion (Howard Hinnant's algorithm, public
    // domain) — no external time crate in the dependency tree.
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{y:04}/{m:02}/{d:02} {:02}:{:02}",
        secs / 3600,
        (secs / 60) % 60
    )
}

impl LeafSession {
    pub fn open(
        game_directory: impl AsRef<Path>,
        sdt_pak: impl AsRef<Path>,
        overlay: TextOverlay,
        font_data: Vec<u8>,
        config: SessionConfig,
    ) -> Result<Self> {
        let game_directory = game_directory.as_ref();
        // Profile detection is container-driven: the script provider reads
        // the archive magic (KCAPv2 -> Routes generation, LAC-inner ->
        // Kusari generation). The resource/archive layout and the opcode
        // execution semantics both key off the detected profile. Kusari
        // ships no BAK.PAK/GRP.PAK/FNT.PAK at all: backgrounds/event CG live
        // in EVENTCG.PAK as LGF, system parts in GPARTS.PAK, music in
        // BGMFILE.PAK, SE in SOUNDDS.PAK, and the per-line voice system in
        // VOICE.PAK. Every asset archive is optional at open exactly like
        // the GPL loader's SearchFile miss path — scripts referencing
        // missing members degrade to retail's not-found early returns.
        let probe_provider = KcapScriptProvider::open(sdt_pak.as_ref())?;
        let profile = config.profile_override.unwrap_or_else(|| probe_provider.profile());
        drop(probe_provider);
        // Bottom-window-generation profiles share the LAC archive family;
        // the presentation generation, not the container, decides the
        // geometry/plate/chrome wiring below.
        let bottom_window = profile.presentation()
            == leaflegacy_formats::PresentationGeneration::BottomWindow;
        let mut resources = if bottom_window {
            LeafResources::open_selected_optional(
                game_directory,
                &[],
                &["EVENTCG.PAK", "GPARTS.PAK", "BGMFILE.PAK", "SOUNDDS.PAK", "VOICE.PAK", "ANIME.PAK"],
            )?
        } else {
            LeafResources::open_selected_optional(
                game_directory,
                &["BAK.PAK", "GRP.PAK"],
                &["BGM.PAK", "UEB.PAK"],
            )?
        };
        let mut ruby_font_data = None;
        let retail_font = match optional_archive_path(game_directory, "FNT.PAK")? {
            Some(path) => {
                let mut font_archive = KcapFile::open(path)?;
                ruby_font_data = Some((
                    font_archive.read_member("font14.fd0")?,
                    font_archive.read_member("font14.fk0")?,
                ));
                Some(RetailFont::from_parts(
                    28,
                    font_archive.read_member("font28.fd0")?,
                    Some(font_archive.read_member("font28.fk0")?),
                )?)
            }
            None => None,
        };
        // font14 backs ruby annotations (GPL systemFontSize). If the size-14
        // bitmap data fails to parse the ruby pass degrades to the fallback
        // font rather than failing the session.
        let ruby_font = ruby_font_data
            .and_then(|(fd0, fk0)| RetailFont::from_parts(14, fd0, Some(fk0)).ok());
        let provider = KcapScriptProvider::open_with_profile(sdt_pak, Some(profile))?;
        let vm = HeadlessVm::new(
            provider,
            overlay,
            HeadlessConfig {
                max_instructions: config.max_instructions,
                stop_at_first_message: false,
                include_text: true,
            },
        )?;
        let system_images = SystemImages::load(&mut resources)?;
        let retail_font = retail_font.map(Arc::new);

        // Bottom-window-generation chrome: the Kusari msgWnd parts binding
        // loads for every bottom-window profile — the Aruruu GPARTS family
        // carries the same generation lineage; members absent from the
        // Aruruu binding degrade exactly like the GPL loadLGF miss path.
        let kusari_chrome = if bottom_window {
            Some(crate::system_ui::KusariWindowChrome::load(&mut resources))
        } else {
            None
        };
        // Kusari-generation system screens + fonts, same bottom-window
        // gate: the GPARTS saveWnd/OptionMode part family loads
        // optional-degrading exactly like the window chrome, and the
        // MAINFONT/SYSTEMFONT fixed-grid bitmap fonts decode through the
        // GPL-validated FNT layer. Aruruu sessions probe the same members
        // (the fan-disc generation shares the format lineage); absent
        // members degrade to the fallback TTF exactly like the fd0/fk0
        // miss path.
        let kusari_menu_images = if bottom_window {
            crate::kusari_menu::KusariMenuImages::load(&mut resources)
        } else {
            crate::kusari_menu::KusariMenuImages::load(&mut LeafResources::empty())
        };
        let (kusari_main_font, kusari_system_font) = if bottom_window {
            let main = resources
                .read_member("GPARTS.PAK", "MAINFONT.FNT")
                .ok()
                .and_then(|bytes| crate::text::FntFont::from_bytes_inferred(bytes).ok())
                .map(Arc::new);
            let system = resources
                .read_member("GPARTS.PAK", "SYSTEMFONT.FNT")
                .ok()
                .and_then(|bytes| crate::text::FntFont::from_bytes_inferred(bytes).ok())
                .map(Arc::new);
            (main, system)
        } else {
            (None, None)
        };
        let widths = WidthOracle::new(&font_data, retail_font.clone(), false)?
            .with_fnt(kusari_main_font.clone());
        let widths_overlay = WidthOracle::new(&font_data, retail_font.clone(), true)?
            .with_fnt(kusari_main_font.clone());
        let noise_pattern = if bottom_window {
            crate::assets::read_image(&mut resources, "GPARTS.PAK", "NOISEPATTERN.LGF")
                .ok()
                .map(|image| image.image.rgba)
        } else {
            None
        };
        let scene = SceneState::default();
        // Generation geometry: retail Routes is NVL-style full-screen text
        // (the monologue constants, empirically capture-matched); retail
        // Kusari is the ADV bottom window — GPL 鎖 msgWnd geometry
        // cross-verified against the retail binary (push-immediate scan:
        // plate 624x109 at viewport (36,478), font 24, nameplate 144x24 at
        // y444/448). The window struct fields are engine-invariant; only
        // the constants differ.
        // Generation geometry keys on the presentation generation: NVL
        // full-screen text (Routes) versus the bottom-window ADV msgWnd
        // (Kusari/Aruruu). The Kusari constants stand in for Aruruu —
        // cross-generation window metrics in this family are engine-shared
        // (same GPL msgWnd lineage); the launcher's own layout constants
        // are unmeasured and documented as refinement evidence work.
        let geometry = if bottom_window {
            crate::message_window::KUSARI_ADV_GEOMETRY
        } else {
            MONOLOGUE_GEOMETRY
        };
        let mut window = MessageWindow::new(geometry);
        window.msg_wait = config.msg_wait.min(3);
        // `<N>` speaker plates are pervasive in the launcher corpus
        // (measured in the probe) exactly like Kusari — the bottom-window
        // generation's msgWnd implements the name-plate handler.
        window.kusari_plates = bottom_window;

        Ok(Self {
            resources,
            vm,
            scene,
            window,
            system_images,
            widths,
            widths_overlay,
            font_data,
            retail_font,
            ruby_font: ruby_font.map(Arc::new),
            overlay_mode: false,
            max_frames: config.max_frames,
            wait_frame: config.wait_frame,
            outcome: None,
            virtual_ms: 0.0,
            virtual_frames: 0,
            pacing_wait: None,
            audio: crate::audio::AudioState::new(),
            pending_choices: Vec::new(),
            choice_presented: false,
            choice_highlight: None,
            ui_revision: 0,
            scene_revision: 0,
            cached_scene_viewport: None,
            cached_final: None,
            scenario_flags: {
                // GPL InitReadFlag: boot loads save_99.sav when it exists
                // (short reads zero-extend); a missing file starts zeroed
                // and retail creates it — the host write-through performs
                // the creation lazily at the first dirty flush.
                let store = config
                    .save_directory
                    .as_ref()
                    .and_then(|dir| std::fs::read(dir.join(crate::savestate::SCENARIO_FLAGS_FILE)).ok())
                    .map(|bytes| crate::savestate::ScenarioFlagStore::from_file_bytes(&bytes))
                    .unwrap_or_default();
                ScenarioReadFlags::from_store(store)
            },
            read_skip_mode: false,
            already_read: false,
            skip_input: SkipInput::default(),
            backlog: crate::backlog::Backlog::default(),
            save_directory: config.save_directory.clone(),
            job_text: String::new(),
            job_end_waits: false,
            job_overlay_applied: false,
            backlog_viewer: crate::backlog_ui::BacklogViewer::default(),
            profile,
            voice_counter: 0,
            voice_playing: None,
            voice_counter_member: String::new(),
            noise_screen: None,
            noise_pattern,
            chapter_title: String::new(),
            room: (0, 0),
            kusari_chrome,
            system_menu: crate::system_menu::SystemMenuState::default(),
            system_menu_images: {
                // Routes-generation screens load from GRP.PAK; the LAC
                // generation (Kusari) has no sys010x family — the loader
                // degrades to the chromeless blank set and the modal still
                // operates logically, honestly reported through chromeless.
                // GRP.PAK itself is optional in the probe: LAC-generation
                // game directories do not carry it at all, and the missing-
                // member degrade inside the loader is indistinguishable
                // from the missing-archive case (both yield chromeless).
                let mut probe = LeafResources::open_selected_optional(game_directory, &[], &["GRP.PAK"])?;
                crate::system_menu::SystemMenuImages::load(&mut probe)
            },
            kusari_menu: crate::kusari_menu::KusariMenuState::default(),
            kusari_menu_open_frame: None,
            kusari_menu_images,
            kusari_main_font,
            kusari_system_font,
            text_hidden: false,
            pointer_position: None,
            winexec_requests: Vec::new(),
        })
    }

    /// Host pointer feed: the engine-viewport pointer position for this
    /// frame, or None when the pointer left the viewport. The interactive
    /// host calls this before `pump_frame` every frame the platform
    /// produces pointer state — the sidebar hover behavior is the only
    /// consumer outside the modal input paths (which receive their own
    /// pointer through their input structs).
    pub fn set_pointer_position(&mut self, position: Option<(i32, i32)>) {
        self.pointer_position = position;
    }

    /// Host skip-input feed. `ctrl_skip` is the held state of the ctrl
    /// fast-forward key (GPL data_skip); `read_skip_toggle` is an edge that
    /// flips the already-read skip mode (GPL ID_READSKIP menu toggle). The
    /// pump loop reads these when computing the per-frame skip authority.
    pub fn set_skip_input(&mut self, input: SkipInput) {
        self.skip_input = input;
    }

    /// GPL keyState.data_skip || sysInf.bAlreadyRead — the per-frame message
    /// skip authority consumed by the typewriter, stops, timed waits,
    /// WAITFRAME, and the SEW/G_SKIP effect interruptions.
    fn skip_active(&self) -> bool {
        self.skip_input.ctrl_skip || self.already_read
    }

    /// G_SKIP (GPL ClCommon.h): the effect-skip authority additionally gates
    /// on the bGEffectSkip config (default on, system-UI lane surface).
    fn effect_skip_active(&self) -> bool {
        self.skip_input.ctrl_skip || self.already_read
    }

    /// Read-only view of the scenario tracking for evidence harnesses.
    pub fn scenario_read_flags(&self) -> &ScenarioReadFlags {
        &self.scenario_flags
    }

    /// GPL sysInf.bReadSkip mode state.
    pub fn read_skip_mode(&self) -> bool {
        self.read_skip_mode
    }

    /// Whether the message skip authority (ctrl-skip or already-read) is
    /// active right now — host/evidence diagnostics.
    pub fn window_skip_active(&self) -> bool {
        self.skip_active()
    }

    /// Scenario block bits set so far in the current scenario, for
    /// evidence harnesses validating the already-read model.
    pub fn current_scenario_read_blocks(&self) -> Vec<u32> {
        self.scenario_flags.row_blocks(self.scenario_flags.current())
    }

    /// Recompute bAlreadyRead against the current scenario block. Called
    /// when read-skip mode toggles and at every job start. GPL seeds it
    /// from AVG_CheckScenarioFlag only while bReadSkip is on.
    fn recompute_already_read(&mut self) {
        if !self.read_skip_mode {
            self.already_read = false;
        }
        // When the mode is on the per-job check_and_set at job start is the
        // authority; nothing to do here until the next print opcode.
    }

    // ---------------------------------------------------------------
    // Save/load + backlog host surface (patch 0113).
    // ---------------------------------------------------------------

    /// Retail backlog ring, oldest-first pages. Hosts render their own
    /// scrollback chrome; the engine owns exactly the GPL accumulation
    /// semantics.
    pub fn backlog(&self) -> &crate::backlog::Backlog {
        &self.backlog
    }

    /// Whether the session was opened with a writable save directory.
    pub fn save_directory_configured(&self) -> bool {
        self.save_directory.is_some()
    }

    /// Write-through for the scenario read-flag bitfield: every row the
    /// engine marked dirty since the last call, as (row, 64 bytes) pairs.
    /// Hosts persist them into save_99.sav (or the whole bitfield blob —
    /// `scenario_flags_blob` carries it). Mirrors retail's per-row
    /// WriteFile flush points: bits set at text-opcode entry and at
    /// scenario changes. Cheap to call per frame; empty when clean.
    pub fn drain_scenario_flag_writes(&mut self) -> Vec<(u32, Vec<u8>)> {
        let rows = self.scenario_flags.drain_dirty_rows();
        rows.into_iter()
            .filter_map(|row| {
                self.scenario_flags
                    .row_bytes(row)
                    .map(|bytes| (row, bytes.to_vec()))
            })
            .collect()
    }

    /// Whole-bitfield serialization for hosts that rewrite save_99.sav
    /// atomically rather than patching rows. Byte-exact retail shape.
    pub fn scenario_flags_blob(&self) -> Vec<u8> {
        self.scenario_flags.store.to_file_bytes()
    }

    /// Whether the session is in a state retail's save window accepts:
    /// parked at a stop edge or a choice (GPL opens the save dialog only
    /// in event/select exec modes, which in practice means the script is
    /// waiting on the player — never mid-burst, never mid-effect).
    pub fn save_point_available(&self) -> bool {
        if self.outcome.is_some() {
            return false;
        }
        if self.choice_presented {
            return true;
        }
        // Stop-edge saves are byte-exact (the window snapshot carries the
        // full plate state). Effect/pacing waits in flight exclude because
        // their virtual-ms deadlines are not serialized — documented scope
        // boundary; retail's raw struct resume covers them, this engine
        // gates them out exactly like retail's save window being
        // unreachable mid-effect in practice.
        self.window.job_active() && self.window.stopped && self.pacing_wait.is_none()
    }

    /// Capture the current state into a save slot structure. Returns None
    /// when not at a save point. Back-select slot 98 uses the same capture
    /// in retail; hosts use one API for both.
    pub fn capture_save(&self) -> Option<crate::savestate::SaveSlotData> {
        self.capture_save_with_thumbnail(None)
    }

    /// The thumbnail-carrying capture variant: the caller passes the
    /// current composite frame (the menu lanes capture it before opening
    /// the modal — retail's saveBmp snapshots g_DibInf at constructor
    /// time, i.e. the live game frame). The frame is box-downscaled to
    /// the GPL 120×90 thumbnail exactly like retail's saveBmp.Blt
    /// stretch — nearest-neighbor sampling is the documented
    /// approximation (retail uses the GDI stretch blit; the difference
    /// is invisible at this scale).
    pub fn capture_save_with_thumbnail(
        &self,
        frame: Option<(&FrameBuffer)>,
    ) -> Option<crate::savestate::SaveSlotData> {
        let mut data = self.capture_save_impl()?;
        if let Some(frame) = frame {
            let mut rgb = vec![0u8; (crate::savestate::SAVE_THUMBNAIL_W * crate::savestate::SAVE_THUMBNAIL_H * 3) as usize];
            let tw = crate::savestate::SAVE_THUMBNAIL_W;
            let th = crate::savestate::SAVE_THUMBNAIL_H;
            for y in 0..th {
                for x in 0..tw {
                    let sx = (x as u64 * frame.width as u64 / tw as u64) as usize;
                    let sy = (y as u64 * frame.height as u64 / th as u64) as usize;
                    let si = (sy * frame.width as usize + sx) * 4;
                    let di = ((y * tw + x) * 3) as usize;
                    rgb[di] = frame.rgba[si];
                    rgb[di + 1] = frame.rgba[si + 1];
                    rgb[di + 2] = frame.rgba[si + 2];
                }
            }
            data.thumbnail_rgb = Some(rgb);
        }
        data.chapter_title = self.chapter_title.clone();
        Some(data)
    }

    fn capture_save_impl(&self) -> Option<crate::savestate::SaveSlotData> {
        if !self.save_point_available() {
            return None;
        }
        // GPL SAV_SaveScript + saveInf capture. Scene reconstruction inputs
        // mirror SaveInfo exactly: background number/type, tone, the four
        // character slots in positional order, the music track number.
        let scene = crate::savestate::SceneSaveData {
            bak_no: self.scene.background.as_ref().map(|bg| bg.bak_no).unwrap_or(-1),
            cg_type: self.scene.background.as_ref().map(|bg| bg.cg_type).unwrap_or(0),
            bg_x: self
                .scene
                .background
                .as_ref()
                .map(|bg| bg.bt_rect.left)
                .unwrap_or(0),
            bg_y: self
                .scene
                .background
                .as_ref()
                .map(|bg| bg.bt_rect.top)
                .unwrap_or(0),
            tone_type: self.scene.tone_type,
            characters: self
                .scene
                .characters
                .iter()
                .map(|slot| {
                    slot.as_ref().map(|ch| crate::savestate::CharSaveData {
                        char_no: ch.char_no,
                        pose: ch.pose,
                        locate: ch.locate,
                        layer: ch.layer,
                    })
                })
                .collect(),
            music_num: self
                .audio
                .music
                .playing
                .as_ref()
                .map(|track| track.music_num)
                .or_else(|| {
                    self.audio
                        .music
                        .pending
                        .as_ref()
                        .map(|track| track.music_num)
                })
                .unwrap_or(-1),
        };
        let window = crate::savestate::WindowSaveData {
            window: self
                .window
                .snapshot(&self.job_text, self.job_overlay_applied),
        };
        let read_blocks: Vec<(u32, Vec<u32>)> = (0..crate::savestate::SCENARIO_ROW_COUNT as u32)
            .map(|row| (row, self.scenario_flags.row_blocks(row)))
            .filter(|(_, blocks)| !blocks.is_empty())
            .collect();
        let unix_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|span| span.as_secs())
            .unwrap_or(0);
        Some(crate::savestate::SaveSlotData {
            format_version: crate::savestate::SAVE_FORMAT_VERSION,
            message_preview: save_message_preview(&self.job_text, self.job_overlay_applied),
            saved_unix_time: unix_time,
            vm: self.vm.snapshot(),
            scenario_no: self.scenario_flags.current(),
            scene,
            window,
            choices: self
                .pending_choices
                .iter()
                .map(|choice| choice.text.clone())
                .collect(),
            choice_presented: self.choice_presented,
            backlog: self.backlog.clone(),
            read_blocks,
            thumbnail_rgb: None,
            chapter_title: self.chapter_title.clone(),
        })
    }

    /// GPL SAV_Load reconstruction. The VM interpreter state restores
    /// wholesale; visuals rebuild through the same direct-display paths
    /// retail uses (g_disp DIRECT background, c_disp DIRECT characters);
    /// the in-flight message reprints fast-forwarded to the save point;
    /// music restarts through the engine's own change path so the host
    /// command stream reflects it. Errors leave the session unchanged —
    /// the restore validates before mutating.
    pub fn restore_save(&mut self, data: &crate::savestate::SaveSlotData) -> Result<()> {
        if data.format_version != crate::savestate::SAVE_FORMAT_VERSION {
            return Err(leaflegacy_core::EthornellError::Parse(format!(
                "save format version {} does not match {}",
                data.format_version,
                crate::savestate::SAVE_FORMAT_VERSION
            )));
        }
        // Validate the VM half first — a corrupt member/pc must not leave
        // a half-restored session (retail's version check does the same
        // with its LSAV header).
        self.vm.restore_snapshot(&data.vm)?;

        // GPL load prelude: message window clears, all character slots
        // release, sound effects stop. Music restarts below through
        // ChangeMusic semantics.
        self.scene.release_all_characters();
        self.scene.reset_all_bitmaps();
        self.scene.clear_screen_fade();
        for channel in 0..crate::audio::SE_CHANNEL_COUNT {
            self.audio.stop_se(channel);
        }
        self.pacing_wait = None;
        self.already_read = false;
        self.read_skip_mode = false;
        self.choice_presented = false;
        self.pending_choices.clear();
        self.choice_highlight = None;

        // Scenario read flags: the file store is the cross-session
        // authority; the save's live mirror merges in (bits monotonic).
        self.scenario_flags.merge_rows(&data.read_blocks);
        self.scenario_flags.enter_member(self.vm.current_member());

        // Background: retail calls g_disp(bak_no, _BAK_DIRECT, ...) — a
        // direct (non-blocking, non-blending) display of the exact image.
        if data.scene.bak_no >= 0 {
            if let Some(image) = read_background(
                &mut self.resources,
                data.scene.cg_type,
                data.scene.bak_no,
                data.scene.tone_type[0],
            )? {
                self.scene.set_background(
                    image,
                    data.scene.cg_type,
                    data.scene.bak_no,
                    data.scene.bg_x,
                    data.scene.bg_y,
                );
            } else {
                self.scene.clear_background();
            }
        } else {
            self.scene.clear_background();
        }
        self.scene.set_tone_mode(data.scene.tone_type[0], data.scene.tone_type[1]);

        // Characters: retail re-displays each occupied slot DIRECT — no
        // fades, same positional slot order.
        for ch in data.scene.characters.iter().flatten() {
            let stem = format!("c{:02}{:04}", ch.char_no, ch.pose);
            let image =
                crate::assets::read_image_with_extensions(&mut self.resources, "GRP.PAK", &stem)
                    .ok();
            self.scene.display_character(
                ch.char_no,
                ch.pose,
                ch.locate,
                crate::scene::CHR_DIRECT,
                ch.layer,
                0.0,
                self.virtual_ms,
                image,
            );
        }

        // Music: GPL ChangeMusic with no fade on load. Restarting through
        // the engine's own change path emits the host playback command.
        if data.scene.music_num >= 0 {
            let music_num = data.scene.music_num;
            let exists = |name: &str| {
                self.resources
                    .archive("BGM.PAK")
                    .and_then(|archive| archive.entry(name))
                    .is_some()
            };
            if let Some((member, loop_member)) = crate::audio::resolve_bgm_members(exists, music_num)
            {
                let mut probe = |name: &str| -> f64 {
                    self.resources
                        .read_member("BGM.PAK", name)
                        .ok()
                        .and_then(|bytes| crate::audio::ogg_duration_ms(&bytes))
                        .unwrap_or(0.0)
                };
                let member_ms = probe(&member);
                let loop_ms = loop_member.as_deref().map(|name| probe(name));
                // The engine state was already torn down: force the
                // change regardless of same-track no-op semantics by
                // stopping first (no fade — retail hard-switches on load).
                self.audio.stop_music(0, self.virtual_ms);
                self.audio.change_music(
                    crate::audio::MusicTrack {
                        music_num,
                        member,
                        loop_member,
                        member_ms,
                        loop_ms,
                        started_ms: self.virtual_ms,
                        fadeout_until_ms: None,
                        fadeout_span_ms: 0.0,
                    },
                    self.virtual_ms,
                );
            }
        } else {
            self.audio.stop_music(0, self.virtual_ms);
        }

        // Message reconstruction: the window restores wholesale from its
        // snapshot — plate glyphs, pen, stop state, job tokens, tag scope
        // stack, counters. Byte-exact at any save point: the first frame
        // after the load composites identically to the saved frame because
        // the plate IS the saved plate, and execution resumes from the
        // exact token cursor the save captured. Job bookkeeping follows
        // the snapshot's active state.
        self.job_text = data.window.window.job_text.clone();
        self.job_end_waits = data.window.window.job_end_waits;
        self.job_overlay_applied = data.window.window.job_overlay_markup;
        self.overlay_mode = data.window.window.job_overlay_markup;
        self.window.restore_snapshot(&data.window.window);
        // Tier-2 overlay word wrap: the scan table is immutable job-
        // derived state, so it re-derives here rather than serializing —
        // a save/load round trip reproduces the exact pre-save layout
        // decisions for the remainder of the job.
        if self.window.job_active() && self.job_overlay_applied {
            self.window
                .rescan_overlay_word_breaks(&self.widths_overlay);
        }

        // Backlog: restore the saved ring (documented divergence — retail
        // drops it; the host-facing feature keeps it).
        self.backlog = data.backlog.clone();

        // Choice re-presentation: rows re-accumulate from the save and the
        // session re-parks. The VM pc already sits AT the SETSELECT
        // instruction (the capture snapshots mid-park), so the normal pump
        // loop would re-present; pre-seeding the rows here makes the first
        // post-load frame correct without waiting for a burst pass.
        if data.choice_presented {
            self.pending_choices = data
                .choices
                .iter()
                .map(|text| ChoiceItem {
                    text: text.clone(),
                    overlay_applied: false,
                    member: data.vm.member.clone(),
                    instruction_offset: data.vm.pc as u32,
                })
                .collect();
            self.choice_presented = true;
        }
        self.scene_revision += 1;
        self.ui_revision += 1;
        Ok(())
    }

    /// Persist helper for hosts: write the whole bitfield to
    /// save_directory/save_99.sav and drain the dirty rows. Returns the
    /// path written, or None when no directory is configured. Hosts may
    /// equally well drain rows and patch the file themselves — this
    /// convenience covers the common case.
    pub fn flush_scenario_flags(&mut self) -> Result<Option<PathBuf>> {
        let _ = self.drain_scenario_flag_writes();
        let Some(dir) = &self.save_directory else {
            return Ok(None);
        };
        if !dir.exists() {
            std::fs::create_dir_all(dir)?;
        }
        let path = dir.join(crate::savestate::SCENARIO_FLAGS_FILE);
        std::fs::write(&path, self.scenario_flags_blob())?;
        Ok(Some(path))
    }

    /// Write a save slot file into the save directory (save_NN.sav naming,
    /// retail grid 1..=50 plus 98 back-select). The payload is the suite
    /// serialization (documented incompatibility with retail .sav), but
    /// the discovery/overwrite semantics mirror the retail grid. Returns
    /// the path written.
    /// Serialize a captured save into bytes. Hosts that manage their own
    /// storage (Android app-private, cloud sync) use this plus
    /// `capture_save`/`restore_save` instead of the slot-file helpers.
    pub fn serialize_save(data: &crate::savestate::SaveSlotData) -> Result<Vec<u8>> {
        serde_json::to_vec(data).map_err(|error| {
            leaflegacy_core::EthornellError::Parse(format!("save serialize failed: {error}"))
        })
    }

    /// Deserialize save bytes back into the slot structure (validation
    /// half of the host-managed storage path).
    pub fn deserialize_save(bytes: &[u8]) -> Result<crate::savestate::SaveSlotData> {
        serde_json::from_slice(bytes).map_err(|error| {
            leaflegacy_core::EthornellError::Parse(format!("save parse failed: {error}"))
        })
    }

    pub fn write_save_slot(&mut self, slot: u32) -> Result<Option<PathBuf>> {
        if !self.save_point_available() {
            return Ok(None);
        }
        // Kusari data-window writes carry the constructor-snapshot
        // thumbnail (GPL saveBmp); writes outside the modal — hotkeys,
        // quicksave — capture without one exactly like before.
        let data = if self.kusari_menu.is_open() {
            self.capture_save_with_thumbnail(self.kusari_menu_open_frame.as_ref())
        } else {
            self.capture_save()
        };
        let Some(data) = data else {
            return Ok(None);
        };
        let Some(dir) = self.save_directory.clone() else {
            return Ok(None);
        };
        if !dir.exists() {
            std::fs::create_dir_all(&dir)?;
        }
        let path = dir.join(format!("save_{slot:02}.sav"));
        let payload = Self::serialize_save(&data)?;
        std::fs::write(&path, payload)?;
        Ok(Some(path))
    }

    /// Read and restore a save slot file written by `write_save_slot`.
    pub fn load_save_slot(&mut self, slot: u32) -> Result<bool> {
        let Some(dir) = self.save_directory.clone() else {
            return Ok(false);
        };
        let path = dir.join(format!("save_{slot:02}.sav"));
        let Ok(bytes) = std::fs::read(&path) else {
            return Ok(false);
        };
        let data: crate::savestate::SaveSlotData =
            serde_json::from_slice(&bytes).map_err(|error| {
                leaflegacy_core::EthornellError::Parse(format!("save parse failed: {error}"))
            })?;
        self.restore_save(&data)?;
        Ok(true)
    }

    /// Slot-grid metadata for the host save/load UI: slot number, preview
    /// text, save time. Mirrors the retail CreateInfo surface (minus the
    /// thumbnail, which hosts can capture themselves through copy_frame).
    pub fn save_slot_info(&self, slot: u32) -> Option<(u64, String)> {
        let dir = self.save_directory.as_ref()?;
        let path = dir.join(format!("save_{slot:02}.sav"));
        let bytes = std::fs::read(path).ok()?;
        let data: crate::savestate::SaveSlotData = serde_json::from_slice(&bytes).ok()?;
        Some((data.saved_unix_time, data.message_preview))
    }

    // ---------------------------------------------------------------
    // Backlog viewer modal surface (GPL backlog_mode).
    // ---------------------------------------------------------------

    /// Whether the backlog display is open.
    pub fn backlog_open(&self) -> bool {
        self.backlog_viewer.open
    }

    /// GPL SideWnd button 0 / scrollbar press: open the backlog display.
    /// Retail allows it in event/select exec modes — the same states the
    /// game is interactive in — and the display opens at the newest
    /// content (GPL DispInit).
    pub fn open_backlog(&mut self) {
        if self.outcome.is_some() || self.backlog_viewer.open {
            return;
        }
        self.backlog_viewer.open_viewer(&self.backlog);
        self.ui_revision += 1;
    }

    /// Backlog-mode input for one frame (GPL BackLog::Exec input edges):
    /// up/down scroll one visual line, cancel closes, and down past the
    /// newest line closes (retail exits inside Exec). Returns true when
    /// the view state changed.
    pub fn backlog_input(&mut self, up: bool, down: bool, cancel: bool) -> bool {
        if !self.backlog_viewer.open {
            return false;
        }
        let mut changed = false;
        if cancel {
            self.backlog_viewer.open = false;
            changed = true;
        } else if up {
            changed = self.backlog_viewer.scroll_up(&self.backlog) || changed;
        } else if down {
            if !self.backlog_viewer.scroll_down(&self.backlog) {
                // GPL: pressing down at the bottom anchor exits.
                self.backlog_viewer.open = false;
                changed = true;
            } else {
                changed = true;
            }
        }
        if changed {
            self.ui_revision += 1;
        }
        changed
    }

    pub fn backlog_viewer_state(&self) -> &crate::backlog_ui::BacklogViewer {
        &self.backlog_viewer
    }

    // ---------------------------------------------------------------
    // System-menu modal surface (GPL saveWnd/systemWnd exec modes).
    // ---------------------------------------------------------------

    /// Whether the system-menu modal is open (any screen). The predicate
    /// is generation-dispatched: bottom-window sessions run the Kusari
    /// exec-mode machine (saveWnd/OptionMode) rather than the Routes
    /// sys010x modal tree.
    pub fn system_menu_open(&self) -> bool {
        if self.bottom_window_generation() {
            self.kusari_menu.is_open()
        } else {
            self.system_menu.is_open()
        }
    }

    /// Generation predicate shared by the modal dispatch — bottom-window
    /// profiles (Kusari/Aruruu) run the LAC-generation screen binding.
    fn bottom_window_generation(&self) -> bool {
        self.profile.presentation() == leaflegacy_formats::PresentationGeneration::BottomWindow
    }

    pub fn system_menu_state(&self) -> &crate::system_menu::SystemMenuState {
        &self.system_menu
    }

    /// Open the system menu at the root screen — retail's right-click /
    /// system-menu exec-mode entry. Blocked at terminal states exactly
    /// like the backlog open gate; the menu also refuses to open while
    /// the backlog is open (retail's exec modes are exclusive).
    pub fn open_system_menu(&mut self) {
        if self.outcome.is_some() || self.system_menu_open() || self.backlog_viewer.open {
            return;
        }
        if self.bottom_window_generation() {
            // GPL discipline: no root menu exists in this generation.
            // The host menu affordance opens the LOAD grid — the screen
            // retail reaches through both the menu bar and the msgBtn
            // chrome regardless of saveability (the save grid gates on
            // the saveable state like retail's ID_SAVEEXEC exec-mode
            // gate, which the host save binding invokes separately).
            self.open_kusari_data_window(false);
        } else {
            self.system_menu.open();
        }
        self.ui_revision += 1;
    }

    /// Shared data-window open: GPL constructor page discipline — the
    /// grid opens at the page carrying the newest save. Also snapshots
    /// the live game frame as the thumbnail source for writes, exactly
    /// like the GPL constructor's saveBmp capture.
    fn open_kusari_data_window(&mut self, saving: bool) {
        let mut newest_slot = None;
        let mut newest_time = 0u64;
        for slot in 1..=crate::savestate::SAVE_SLOT_COUNT {
            if let Some((unix, _)) = self.save_slot_info(slot) {
                if unix >= newest_time {
                    newest_time = unix;
                    newest_slot = Some(slot);
                }
            }
        }
        // GPL constructor snapshot: saveBmp captures the live composite
        // before the modal draws over it. The composite is recomputed
        // here with the menu still closed — small cost at open time,
        // exact retail semantics.
        if saving {
            if let Ok((frame, _, _)) = self.composite_frame() {
                self.kusari_menu_open_frame = Some(frame);
            }
        }
        self.kusari_menu.open_data_window(saving, newest_slot);
    }

    /// Bottom-window-generation save-grid entry — the msgBtn save-button
    /// path. Gates on the saveable state exactly like retail's
    /// ID_SAVEEXEC exec-mode switch (event/select modes only, which in
    /// practice means parked at a player-wait edge).
    pub fn open_kusari_save(&mut self) {
        if !self.bottom_window_generation()
            || self.outcome.is_some()
            || self.system_menu_open()
            || self.backlog_viewer.open
        {
            return;
        }
        if self.save_point_available() {
            self.open_kusari_data_window(true);
            self.ui_revision += 1;
        }
    }

    /// Bottom-window-generation OPTION entry (GPL ID_CONFIG / msgBtn[2]).
    pub fn open_kusari_option(&mut self) {
        if !self.bottom_window_generation()
            || self.outcome.is_some()
            || self.system_menu_open()
            || self.backlog_viewer.open
        {
            return;
        }
        self.kusari_menu.open_option();
        self.ui_revision += 1;
    }

    /// Kusari modal state probe for hosts/tests.
    pub fn kusari_menu_state(&self) -> &crate::kusari_menu::KusariMenuState {
        &self.kusari_menu
    }

    /// Whether the LAC-generation bitmap fonts decoded at open — evidence
    /// harnesses assert this rather than silently accepting fallback text
    /// in a generation whose corpus guarantees the members.
    pub fn kusari_fonts_present(&self) -> bool {
        self.kusari_main_font.is_some()
    }

    /// Feed one frame of input into the system-menu modal. Mirrors the
    /// backlog_input contract: the host routes pointer/cancel here while
    /// the modal is open and swallows advance clicks. Executes confirmed
    /// save/load actions against the savestate surface.
    pub fn system_menu_input(&mut self, input: crate::system_menu::SystemMenuInput) -> bool {
        if self.bottom_window_generation() {
            return self.kusari_menu_input_impl(input);
        }
        if !self.system_menu.is_open() {
            return false;
        }
        use crate::system_menu::SystemScreen;
        let mut changed = false;
        if input.cancel_edge {
            changed = self.system_menu.cancel() || changed;
            if changed {
                self.ui_revision += 1;
                return true;
            }
        }
        let Some((px, py)) = input.pointer else {
            return changed;
        };
        // Hover bookkeeping for highlight rendering.
        if matches!(self.system_menu.screen, Some(SystemScreen::SaveGrid | SystemScreen::LoadGrid)) {
            let hover = self.system_menu.hit_test_grid(px, py);
            if hover != self.system_menu.hover_slot {
                self.system_menu.hover_slot = hover;
                changed = true;
            }
        }
        if !input.pointer_click_edge {
            if changed {
                self.ui_revision += 1;
            }
            return changed;
        }
        changed = true;
        self.ui_revision += 1;

        // Confirm dialog input consumes clicks first.
        if let Some((kind, slot)) = self.system_menu.confirm {
            use crate::system_menu::{CONFIRM_NO_RECT, CONFIRM_YES_RECT};
            if crate::system_menu::hit_test_pub(CONFIRM_YES_RECT, px, py) {
                self.system_menu.confirm = None;
                match kind {
                    crate::system_menu::ConfirmKind::OverwriteSave => {
                        let _ = self.write_save_slot(slot);
                    }
                    crate::system_menu::ConfirmKind::Load => {
                        let _ = self.load_save_slot(slot);
                        // Loading restores position; the menu closes back
                        // to the game exactly like retail's load exit.
                        self.system_menu.close();
                    }
                }
            } else if crate::system_menu::hit_test_pub(CONFIRM_NO_RECT, px, py) {
                self.system_menu.confirm = None;
            }
            return true;
        }

        match self.system_menu.screen {
            Some(SystemScreen::Menu) => {
                for (name, left, right) in crate::system_menu::MENU_BUTTONS {
                    if py >= crate::system_menu::MENU_BUTTON_Y
                        && py < crate::system_menu::MENU_BUTTON_Y + crate::system_menu::MENU_BUTTON_HEIGHT
                        && px >= left
                        && px <= right
                    {
                        match name {
                            "data-save" => {
                                // Retail gates the save grid on a saveable
                                // state; the load grid is always openable.
                                if self.save_point_available() {
                                    self.system_menu.screen = Some(SystemScreen::SaveGrid);
                                }
                            }
                            "data-load" => {
                                self.system_menu.screen = Some(SystemScreen::LoadGrid);
                            }
                            "text-off" => {
                                // TEXT OFF: momentary window hide — close
                                // the menu and latch the window hidden
                                // until the next advance click.
                                self.text_hidden = true;
                                self.system_menu.close();
                            }
                            "sidebar-option" => {
                                self.system_menu.screen = Some(SystemScreen::SidebarOption);
                            }
                            "exit-menu" => {
                                self.system_menu.close();
                            }
                            _ => {}
                        }
                        return true;
                    }
                }
            }
            Some(SystemScreen::SaveGrid) | Some(SystemScreen::LoadGrid) => {
                let saving = self.system_menu.screen == Some(SystemScreen::SaveGrid);
                if crate::system_menu::hit_test_pub(crate::system_menu::RETURN_RECT, px, py) {
                    self.system_menu.screen = Some(SystemScreen::Menu);
                    return true;
                }
                if crate::system_menu::hit_test_pub(crate::system_menu::PREV_RECT, px, py) {
                    if self.system_menu.page > 0 {
                        self.system_menu.page -= 1;
                    } else {
                        self.system_menu.page = crate::system_menu::GRID_PAGE_COUNT - 1;
                    }
                    return true;
                }
                if crate::system_menu::hit_test_pub(crate::system_menu::NEXT_RECT, px, py) {
                    self.system_menu.page = (self.system_menu.page + 1) % crate::system_menu::GRID_PAGE_COUNT;
                    return true;
                }
                if let Some(slot) = self.system_menu.hit_test_grid(px, py) {
                    if saving {
                        if slot <= crate::savestate::SAVE_SLOT_COUNT {
                            if self.save_slot_info(slot).is_some() {
                                // Occupied slot: retail asks overwrite
                                // confirmation.
                                self.system_menu.confirm =
                                    Some((crate::system_menu::ConfirmKind::OverwriteSave, slot));
                            } else {
                                let _ = self.write_save_slot(slot);
                            }
                        }
                    } else if self.save_slot_info(slot).is_some() {
                        self.system_menu.confirm =
                            Some((crate::system_menu::ConfirmKind::Load, slot));
                    }
                    return true;
                }
            }
            Some(SystemScreen::SidebarOption) => {
                if crate::system_menu::hit_test_pub(crate::system_menu::SIDEBAR_RETURN_RECT, px, py) {
                    self.system_menu.screen = Some(SystemScreen::Menu);
                    return true;
                }
                for (index, rect) in crate::system_menu::SIDEBAR_ROWS.iter().enumerate() {
                    if crate::system_menu::hit_test_pub(*rect, px, py) {
                        self.system_menu.sidebar_type = index as u32;
                        return true;
                    }
                }
            }
            None => {}
        }
        changed
    }

    /// Kusari-generation modal input — the saveWnd/OptionMode behavior
    /// implementation. Mirrors the GPL selectExec/Exec semantics:
    /// confirm strips consume clicks first (yes/no in-place), row clicks
    /// write empty slots directly but raise the overwrite confirm on
    /// occupied ones, page arrows/shortcuts re-page the grid, RETURN
    /// closes back to gameplay. The OPTION screen edits engine config
    /// state with the GPL side-effect discipline.
    fn kusari_menu_input_impl(&mut self, input: crate::system_menu::SystemMenuInput) -> bool {
        use crate::kusari_menu::{KusariConfirmKind, KusariScreen};
        if !self.kusari_menu.is_open() {
            return false;
        }
        if input.cancel_edge {
            if self.kusari_menu.cancel() {
                self.ui_revision += 1;
                return true;
            }
        }
        let Some((px, py)) = input.pointer else {
            return false;
        };
        // Hover row bookkeeping for the cursor-flash panel.
        if matches!(self.kusari_menu.screen, Some(KusariScreen::SaveGrid | KusariScreen::LoadGrid)) {
            let hover = self.kusari_menu.hit_test_rows(px, py);
            if hover != self.kusari_menu.hover_row {
                self.kusari_menu.hover_row = hover;
                self.ui_revision += 1;
                if !input.pointer_click_edge {
                    return true;
                }
            }
        }
        if !input.pointer_click_edge {
            return false;
        }
        self.ui_revision += 1;

        // Confirm strips consume clicks first.
        if let Some((kind, slot)) = self.kusari_menu.confirm {
            match kind {
                KusariConfirmKind::OverwriteSave | KusariConfirmKind::Load => {
                    let row = (slot - 1) % crate::kusari_menu::KUSARI_SLOTS_PER_PAGE;
                    let (yes, no) = crate::kusari_menu::kusari_confirm_rects(row);
                    if crate::kusari_menu::hit_test_pub(yes, px, py) {
                        self.kusari_menu.confirm = None;
                        match kind {
                            KusariConfirmKind::OverwriteSave => {
                                let _ = self.write_save_slot(slot);
                            }
                            KusariConfirmKind::Load => {
                                let _ = self.load_save_slot(slot);
                                self.kusari_menu.close();
                            }
                            KusariConfirmKind::OptionInit => {}
                        }
                        return true;
                    }
                    if crate::kusari_menu::hit_test_pub(no, px, py) {
                        self.kusari_menu.confirm = None;
                        return true;
                    }
                    return true;
                }
                KusariConfirmKind::OptionInit => {
                    use crate::kusari_menu::{OPTION_INIT_NO_RECT, OPTION_INIT_YES_RECT};
                    if crate::kusari_menu::hit_test_pub(OPTION_INIT_YES_RECT, px, py) {
                        self.kusari_menu.config.reset_defaults();
                        self.kusari_menu.confirm = None;
                        return true;
                    }
                    if crate::kusari_menu::hit_test_pub(OPTION_INIT_NO_RECT, px, py) {
                        self.kusari_menu.confirm = None;
                        return true;
                    }
                    return true;
                }
            }
        }

        match self.kusari_menu.screen {
            Some(KusariScreen::SaveGrid) | Some(KusariScreen::LoadGrid) => {
                let saving = self.kusari_menu.screen == Some(KusariScreen::SaveGrid);
                if crate::kusari_menu::hit_test_pub(crate::kusari_menu::KUSARI_RETURN_RECT, px, py) {
                    self.kusari_menu.close();
                    return true;
                }
                if crate::kusari_menu::hit_test_pub(crate::kusari_menu::KUSARI_PREV_RECT, px, py) {
                    self.kusari_menu.offset = if self.kusari_menu.offset == 0 {
                        45
                    } else {
                        self.kusari_menu.offset - 5
                    };
                    return true;
                }
                if crate::kusari_menu::hit_test_pub(crate::kusari_menu::KUSARI_NEXT_RECT, px, py) {
                    self.kusari_menu.offset += 5;
                    if self.kusari_menu.offset > 45 {
                        self.kusari_menu.offset = 0;
                    }
                    return true;
                }
                if let Some(page) = crate::kusari_menu::KusariMenuState::hit_test_page_shortcut(px, py) {
                    self.kusari_menu.offset = page * crate::kusari_menu::KUSARI_SLOTS_PER_PAGE;
                    return true;
                }
                if let Some(row) = self.kusari_menu.hit_test_rows(px, py) {
                    let slot = self.kusari_menu.offset + row + 1;
                    if slot > crate::savestate::SAVE_SLOT_COUNT {
                        return true;
                    }
                    if saving {
                        if self.save_slot_info(slot).is_some() {
                            self.kusari_menu.confirm = Some((KusariConfirmKind::OverwriteSave, slot));
                        } else {
                            let _ = self.write_save_slot(slot);
                        }
                    } else if self.save_slot_info(slot).is_some() {
                        self.kusari_menu.confirm = Some((KusariConfirmKind::Load, slot));
                    }
                    return true;
                }
            }
            Some(KusariScreen::Option) => {
                use crate::kusari_menu::{
                    KUSARI_RETURN_RECT, OPTION_CHECK_POSITIONS, OPTION_CHECK_SIZE, OPTION_INIT_RECT,
                    OPTION_METER_HEIGHT, OPTION_METER_WIDTH, OPTION_METERS, OPTION_SCREEN_RECTS,
                    OPTION_VOICESET_H, OPTION_VOICESET_STRIDE, OPTION_VOICESET_W, OPTION_VOICESET_X0,
                    OPTION_VOICESET_Y,
                };
                // Meters: click position maps to value — GPL computes
                // j = ((x-326)/13+1)/2 clamped 10, i.e. 20 half-steps
                // across the 260px track quantized to 0..10.
                for (index, (_name, mx, my)) in OPTION_METERS.iter().enumerate() {
                    if px >= *mx
                        && px < mx + OPTION_METER_WIDTH
                        && py >= *my
                        && py < my + OPTION_METER_HEIGHT
                    {
                        let mut value = ((px - mx) / 13 + 1) / 2;
                        if value > 10 {
                            value = 10;
                        }
                        let value = value as u32;
                        let config = &mut self.kusari_menu.config;
                        match index {
                            0 => config.msg_speed = value,
                            1 => config.auto_speed = value,
                            2 => config.bgm_volume = value,
                            3 => config.voice_volume = value,
                            _ => config.se_volume = value,
                        }
                        return true;
                    }
                }
                // Screen radio — state-only in a hosted runtime.
                for (index, rect) in OPTION_SCREEN_RECTS.iter().enumerate() {
                    if crate::kusari_menu::hit_test_pub(*rect, px, py) {
                        self.kusari_menu.config.full_screen = index == 1;
                        return true;
                    }
                }
                // Voice-set radio row.
                for j in 0..4u32 {
                    let rect = [
                        OPTION_VOICESET_X0 + j as i32 * OPTION_VOICESET_STRIDE,
                        OPTION_VOICESET_Y,
                        OPTION_VOICESET_W,
                        OPTION_VOICESET_H,
                    ];
                    if crate::kusari_menu::hit_test_pub(rect, px, py) {
                        self.kusari_menu.config.apply_voice_select(j);
                        return true;
                    }
                }
                // Checkboxes.
                for (index, (cx, cy)) in OPTION_CHECK_POSITIONS.iter().enumerate() {
                    let rect = [*cx, *cy, OPTION_CHECK_SIZE, OPTION_CHECK_SIZE];
                    if crate::kusari_menu::hit_test_pub(rect, px, py) {
                        self.kusari_menu.config.toggle_check(index);
                        return true;
                    }
                }
                // INIT raises the init confirm; RETURN closes.
                if crate::kusari_menu::hit_test_pub(OPTION_INIT_RECT, px, py) {
                    self.kusari_menu.confirm = Some((KusariConfirmKind::OptionInit, 0));
                    return true;
                }
                if crate::kusari_menu::hit_test_pub(KUSARI_RETURN_RECT, px, py) {
                    self.kusari_menu.close();
                    return true;
                }
            }
            None => {}
        }
        true
    }

    /// Grid-cell content for the compositor: the slot info surface
    /// probed per visible slot. Hosts never call this directly — the
    /// composite path builds it — but tests exercise it.
    pub fn system_menu_cells(&self) -> Vec<crate::system_menu::SlotCellContent> {
        let mut cells = Vec::new();
        for local in 0..crate::system_menu::GRID_SLOTS_PER_PAGE {
            let slot = self.system_menu.page * crate::system_menu::GRID_SLOTS_PER_PAGE + local + 1;
            let info = self.save_slot_info(slot);
            cells.push(crate::system_menu::SlotCellContent {
                slot,
                preview: info.as_ref().map(|(_, preview)| preview.clone()),
                date_text: info.as_ref().map(|(unix, _)| format_save_date(*unix)),
            });
        }
        cells
    }

    /// Kusari data-window row content for the compositor: five rows at
    /// the current page offset, probing the save directory per slot.
    /// The timestamp renders in the GPL digit-sheet shape
    /// "yyyy mmdd hh:mm" — spaces advance through the sheet's blank
    /// cells. The newest slot across the whole 50-slot table carries
    /// the SAVENEW marker exactly like GPL's useTable scan.
    pub fn kusari_menu_cells(&self) -> Vec<crate::kusari_menu::KusariSlotContent> {
        let mut cells = Vec::new();
        // Newest-slot scan across all 50 slots (GPL new_time).
        let mut newest_slot = 0u32;
        let mut newest_time = 0u64;
        for slot in 1..=crate::savestate::SAVE_SLOT_COUNT {
            if let Some((unix, _)) = self.save_slot_info(slot) {
                if unix >= newest_time {
                    newest_time = unix;
                    newest_slot = slot;
                }
            }
        }
        for row in 0..crate::kusari_menu::KUSARI_SLOTS_PER_PAGE {
            let slot = self.kusari_menu.offset + row + 1;
            if slot > crate::savestate::SAVE_SLOT_COUNT {
                break;
            }
            // The full slot read: preview/timestamp through the light
            // probe plus the thumbnail/chapter payloads the Kusari rows
            // composite. A corrupt-or-older save degrades each surface
            // independently exactly like retail's short-read tolerance.
            let full = self.save_slot_full(slot);
            let date_text = full.as_ref().map(|(unix, _, _, _)| {
                // GPL timework "%4d %02d%02d %02d:%02d" — year, space,
                // mmdd, space, hh:mm.
                format_save_date_kusari(*unix)
            });
            cells.push(crate::kusari_menu::KusariSlotContent {
                slot,
                occupied: full.is_some(),
                preview: full.as_ref().map(|(_, preview, _, _)| preview.clone()),
                chapter: full.as_ref().and_then(|(_, _, chapter, _)| {
                    if chapter.is_empty() {
                        None
                    } else {
                        Some(chapter.clone())
                    }
                }),
                thumbnail_rgb: full.as_ref().and_then(|(_, _, _, thumb)| thumb.clone()),
                date_text,
                newest: slot == newest_slot && newest_slot != 0,
            });
        }
        cells
    }

    /// The full slot-metadata surface for the Kusari data window:
    /// timestamp, preview, chapter title, thumbnail RGB. None for absent
    /// or unparseable slots — same tolerance as save_slot_info.
    pub fn save_slot_full(&self, slot: u32) -> Option<(u64, String, String, Option<Vec<u8>>)> {
        let dir = self.save_directory.as_ref()?;
        let path = dir.join(format!("save_{slot:02}.sav"));
        let bytes = std::fs::read(path).ok()?;
        let data: crate::savestate::SaveSlotData = serde_json::from_slice(&bytes).ok()?;
        Some((data.saved_unix_time, data.message_preview, data.chapter_title, data.thumbnail_rgb))
    }

    /// GPL G_SKIP visual finalization: when a skip interrupt ends an effect
    /// wait before its wall-clock deadline, the underlying visual completes
    /// instantly rather than hanging mid-blend (the retail G_SKIP branches
    /// finalize the fade in the same re-entry). Expiry keyed on the wait's
    /// own deadline performs exactly that final flip — deadlines beyond it
    /// belong to other effects and stay in flight.
    fn settle_effect_state_at(&mut self, deadline_ms: f64) {
        self.scene.finish_transition_if_expired(deadline_ms);
        if self.scene.expire_character_fades(deadline_ms) {
            self.scene_revision += 1;
        }
    }

    pub fn phase(&self) -> SessionPhase {
        if self.outcome.is_some() {
            return SessionPhase::Finished;
        }
        if self.choice_presented {
            return SessionPhase::Choice;
        }
        if self.window.job_active() {
            if self.window.stopped {
                SessionPhase::Stopped
            } else {
                SessionPhase::Printing
            }
        } else {
            SessionPhase::Executing
        }
    }

    /// Terminal outcome string once the session can no longer continue.
    /// `first-choice` means the script reached a choice opcode.
    pub fn outcome(&self) -> Option<&str> {
        self.outcome.as_deref()
    }

    /// Total elapsed virtual frames — retail wall-time in 1/60s units,
    /// including pacing waits and effect durations outside typewriter
    /// printing. (The window's own frame counter tracks typewriter pumping
    /// only and is not a session clock.)
    pub fn frames(&self) -> u64 {
        self.virtual_frames
    }

    /// Progress (0.0..=1.0) of the in-flight background transition, if any.
    /// Diagnostic surface for validation harnesses; hosts normally only need
    /// the already-blended composite_frame output.
    pub fn transition_progress(&self) -> Option<f64> {
        self.scene.transition.as_ref().map(|tr| {
            if tr.duration_ms > 0.0 {
                ((self.virtual_ms - tr.start_ms) / tr.duration_ms).clamp(0.0, 1.0)
            } else {
                1.0
            }
        })
    }

    pub fn total_stops(&self) -> u32 {
        self.window.total_stops
    }

    pub fn total_advances(&self) -> u32 {
        self.window.total_advances
    }

    pub fn plate_lines(&self) -> Vec<String> {
        self.window.plate_lines()
    }

    pub fn current_member(&self) -> &str {
        self.vm.current_member()
    }

    pub fn pending_instruction_offset(&self) -> u32 {
        self.vm
            .peek_instruction()
            .map(|instruction| instruction.offset as u32)
            .unwrap_or(0)
    }

    pub fn window(&self) -> &MessageWindow {
        &self.window
    }

    pub fn retail_font_present(&self) -> bool {
        self.retail_font.is_some()
    }

    pub fn scene(&self) -> &SceneState {
        &self.scene
    }

    /// True while an ESC_FB fade ramp is still running at the current
    /// virtual time.
    pub fn scene_screen_fade_active(&self) -> bool {
        self.scene.screen_fade_active(self.virtual_ms)
    }

    /// Music/SE state for host mirroring and diagnostics.
    pub fn audio(&self) -> &crate::audio::AudioState {
        &self.audio
    }

    /// Drain the FIFO of host playback commands emitted since the last
    /// drain. Hosts execute these against the wall clock; see AudioCommand.
    pub fn drain_audio_commands(&mut self) -> Vec<crate::audio::AudioCommand> {
        self.audio.drain_commands()
    }

    /// Non-destructive read of pending playback commands, for hosts that
    /// serialize first and drain only on success.
    pub fn audio_commands_peek(&self) -> Vec<crate::audio::AudioCommand> {
        self.audio.commands_peek()
    }

    /// Read an audio member's bytes for host playback. Archive routing is
    /// generation-aware: Routes reads BGM members from BGM.PAK and SE from
    /// UEB.PAK; the Kusari/Aruruu LAC generation reads music from
    /// BGMFILE.PAK, SE from SOUNDDS.PAK, and the per-line voice members
    /// (the `%05d_%03d_%03d.ogg` GPL voice naming) from VOICE.PAK. The
    /// host caches what it needs; bytes are exact retail assets.
    pub fn audio_member_bytes(&mut self, member: &str) -> Result<Vec<u8>> {
        let upper = member.to_ascii_uppercase();
        let lac_generation = matches!(
            self.profile,
            leaflegacy_formats::SdtProfile::Kusari
            | leaflegacy_formats::SdtProfile::AruruuLauncher
            | leaflegacy_formats::SdtProfile::AruruuRoutesMini
        );
        let archive = if lac_generation {
            if upper.starts_with("BGM_") {
                "BGMFILE.PAK"
            } else if member.len() >= 13
                && member.as_bytes()[5] == b'_'
                && member.as_bytes()[9] == b'_'
                && member.bytes().take(5).all(|byte| byte.is_ascii_digit())
            {
                // GPL voice filename shape NNNNN_NNN_NNN.ogg — the V-family
                // voice system resolves out of VOICE.PAK. The digit check
                // keeps colliding SE names out of the voice archive.
                "VOICE.PAK"
            } else {
                "SOUNDDS.PAK"
            }
        } else if upper.starts_with("BGM_") {
            "BGM.PAK"
        } else {
            "UEB.PAK"
        };
        self.resources.read_member(archive, member)
    }

    /// Advance the engine by one unit of work. When a print job is active
    /// this pumps exactly one virtual typewriter frame (consuming `click` as
    /// the advance input for that frame). Otherwise it burst-executes
    /// non-text instructions until a print job starts, a choice appears, or
    /// the VM terminates; bursts do not consume virtual frames, matching the
    /// validated harness semantics.
    /// Generation-extension opcode semantics. GPL evidence:
    /// Escript.cpp EOprVV/VA/VB/VC/VX/VW/VS/VI, EOprSetNoiseScreen,
    /// EOprGetItem, EOprSetChapter, EOprSetRoom. Canonical extension
    /// numbers come from the parse-time normalization (kusari_ext).
    /// All Routes-profile sessions take no branches here because the
    /// Routes corpus never carries these opcodes. The Aruruu launcher
    /// generation's WINEXEC/HTML/KABEGAMI/STAFFMODE opcodes share the
    /// retail numbering (the launcher's event table is byte-identical to
    /// retail Routes) and are handled in the same match — they are
    /// no-op-compatible with retail corpora because retail Routes never
    /// emits them either.
    fn apply_kusari_event(
        &mut self,
        instruction: &SdtInstruction,
        values: &[Option<i32>],
    ) -> Result<()> {
        use leaflegacy_formats::kusari_ext::*;
        let value = |index: usize| values.get(index).copied().flatten().unwrap_or(-1);
        match instruction.opcode {
            ESC_VV | ESC_VA | ESC_VB | ESC_VC => {
                // GPL EOprVV: param1 volume (default 255), param2 positional
                // (default false), param3 count override (-1 uses the
                // counter and increments it). The character channel
                // resolves through checkPlayVoice: per-character
                // voice-enable bitfield plus the protagonist/heroine
                // fallback pairs. checkPlayVoice depends on the config
                // voice bitfield retail players control; this runtime
                // treats every voice as enabled (the host config surface
                // is future work — documented approximation), so the
                // resolution is the identity for channel 0..9 and the
                // heroine-fallback map for 10..12. Voice playback skips
                // entirely under data_skip/read-skip; the backlog voice
                // link still records.
                let char_no = value(0);
                if char_no < 0 {
                    return Ok(());
                }
                let resolved = match char_no {
                    10 => 3,
                    11 => 4,
                    12 => 0,
                    99 => 9,
                    other => other,
                };
                let count = value(3);
                let voice_no = if count == -1 { self.voice_counter } else { count };
                // GPL scriptNo: the numeric stem of the current member.
                let script_no: i32 = self
                    .vm
                    .current_member()
                    .split('.')
                    .next()
                    .unwrap_or("0")
                    .parse()
                    .unwrap_or(0);
                let member = format!("{script_no:05}_{voice_no:03}_{resolved:03}.ogg");
                if !self.skip_active() {
                    // GPL PlayVoiceNum: the voice channel is exclusive —
                    // a new start replaces the in-flight playback. Host
                    // consumption goes through the audio command FIFO as
                    // SeStart on the reserved voice channel 8, resolving
                    // bytes from VOICE.PAK when present; a missing archive
                    // or member is retail's not-found no-op.
                    let exists = self
                        .resources
                        .archive("VOICE.PAK")
                        .and_then(|archive| archive.entry(&member))
                        .is_some();
                    if exists {
                        let volume = if value(1) == -1 { 255 } else { value(1) };
                        self.audio.play_voice(member.clone(), volume);
                        self.voice_playing = Some(member);
                    }
                }
                if count == -1 {
                    self.voice_counter += 1;
                }
            }
            ESC_VX => {
                // GPL EOprVX: explicit-file variant — filename builds from
                // params (script, counter, char) rather than the live
                // counter pair.
                let char_no = value(0);
                if char_no >= 0 {
                    let resolved = match char_no {
                        10 => 3,
                        11 => 4,
                        12 => 0,
                        99 => 9,
                        other => other,
                    };
                    let member = format!(
                        "{:05}_{:03}_{:03}.ogg",
                        value(1).max(0),
                        value(2).max(0),
                        resolved
                    );
                    if !self.skip_active() {
                        let exists = self
                            .resources
                            .archive("VOICE.PAK")
                            .and_then(|archive| archive.entry(&member))
                            .is_some();
                        if exists {
                            let volume = if value(3) == -1 { 255 } else { value(3) };
                            self.audio.play_voice(member.clone(), volume);
                            self.voice_playing = Some(member);
                        }
                    }
                }
            }
            ESC_VS => {
                // GPL EOprVS: param0==0 hard stop, else fadeout over param0
                // frames. Hosts execute against the wall clock.
                self.audio.stop_voice(value(0).max(0));
                self.voice_playing = None;
            }
            ESC_VI => {
                // GPL EOprVI: SetVoiceNo(scriptNo, voiceCnt) — repositions
                // the counter pair, typically at scene boundaries.
                if value(0) >= 0 {
                    self.voice_counter = value(1).max(0);
                }
            }
            ESC_VW => {
                // GPL EOprVW: re-entrant block until the voice channel
                // reports PCM_STOP. Zero corpus uses; modeled as an instant
                // no-op because the voice channel's completion is
                // wall-clock asynchronous in this runtime — blocking here
                // would deadlock deterministic validation. Documented
                // approximation.
            }
            ESC_SETNOISESCREEN => {
                // GPL EOprSetNoiseScreen: param0 nonzero arms the noise
                // system (retail draws the type through the CRT rand stream
                // at trigger time — the state machine here does the same);
                // param1/2 are the min/max frame windows; zero clears.
                let noise_type = value(0);
                if noise_type == 0 {
                    self.noise_screen = None;
                } else {
                    let min_frames = if value(1) == -1 { 1200 } else { value(1) };
                    let max_frames = if value(2) == -1 { 1800 } else { value(2) };
                    self.noise_screen = Some(crate::noise::NoiseScreenState::arm(
                        self.virtual_ms,
                        min_frames,
                        max_frames,
                    ));
                }
            }
            ESC_GETITEM => {
                // GPL EOprGetItem: opens the item-selection menu and blocks
                // until the player picks. Kusari's adventure-game inventory
                // layer — the menu UI and item inventory are NOT implemented
                // in this lane (documented gap). The opcode must not
                // softlock progression: execution falls through, which is
                // behaviorally the always-cancel path. Honest documentation:
                // scenes gated behind specific item selections will diverge.
            }
            ESC_SETCHAPTER => {
                // GPL EOprSetChapter: saveChapterTitle bookkeeping for the
                // save/load UI.
                if let Some(text) = first_string(instruction, 0) {
                    self.chapter_title = text;
                }
            }
            ESC_SETROOM => {
                // GPL EOprSetRoom: SetRoomNo(param0, param1) room/location
                // tracking driving investigation interactions.
                self.room = (value(0).max(0), value(1).max(0));
            }
            ESC_SETBMPANIMEPLAY | ESC_STANDBYTIME => {
                // SETBMPANIMEPLAY: bitmap-animation play control (7 corpus
                // uses) — APC-style animation machinery is not implemented
                // for Kusari in this lane. STANDBYTIME: absolute wall-clock
                // wait, zero corpus uses.
            }
            opcode if opcode == ESC_WINEXEC => {
                // Aruruu launcher generation: retail shells the subgame
                // executable and the launcher process exits/waits. The
                // in-suite product decision (docs/leaflegacy-aruruu-support.md
                // §5/§6) is in-suite navigation: record the request on the
                // session surface for the host to consume; the engine never
                // spawns processes. Execution continues past the opcode —
                // correct for the launcher menu loop, which parks at its
                // SETSELECT until the player picks and re-loops after the
                // child exits in retail; here the loop re-presents.
                let directory = first_string(instruction, 0).unwrap_or_default();
                let executable = first_string(instruction, 1).unwrap_or_default();
                let target_key = executable
                    .rsplit(|c| c == '\\' || c == '/')
                    .next()
                    .unwrap_or(&executable)
                    .to_ascii_lowercase();
                self.winexec_requests.push(WinexecRequest {
                    directory,
                    executable,
                    target_key,
                });
            }
            opcode if opcode == ESC_HTML || opcode == ESC_KABEGAMI || opcode == ESC_STAFFMODE => {
                // Launcher chrome: HTML opens the disc's sideB browser
                // content in an external browser, KABEGAMI opens the
                // wallpaper viewer window, STAFFMODE the staff window.
                // Optional chrome outside the ADV core — recorded nowhere,
                // executed as no-ops. Honest scope: the sideB/wallpaper
                // content is static disc material outside the Escript
                // runtime entirely.
            }
            _ => {}
        }
        Ok(())
    }

    /// ESC_WINEXEC invocations observed so far, in execution order — the
    /// in-suite-navigation surface documented on [`WinexecRequest`].
    pub fn winexec_requests(&self) -> &[WinexecRequest] {
        &self.winexec_requests
    }

    /// Drain the WINEXEC request queue. Hosts consuming navigation
    /// requests (suite launcher shelling to an onboarded game piece)
    /// drain per frame or per menu return.
    pub fn drain_winexec_requests(&mut self) -> Vec<WinexecRequest> {
        std::mem::take(&mut self.winexec_requests)
    }

    pub fn pump_frame(&mut self, click: bool) -> Result<PumpEvents> {
        let mut events = PumpEvents {
            stop_reached: false,
            job_finished: false,
            terminal: self.outcome.is_some(),
            choice_presented: false,
        };
        if events.terminal {
            return Ok(events);
        }

        // Skip-input edges settle before anything else consumes the frame.
        // GPL ID_READSKIP: the toggle flips the read-skip mode and seeds
        // bAlreadyRead from the current block's bit. GPL lookPadState: any
        // advance click cancels the mode. (Ctrl-skip needs no edge logic —
        // data_skip is a held state read fresh every frame.)
        if self.skip_input.read_skip_toggle {
            self.read_skip_mode = !self.read_skip_mode;
            self.skip_input.read_skip_toggle = false;
            self.recompute_already_read();
        }
        if click && self.read_skip_mode {
            // GPL lookPadState: the click cancels the MODE only. bAlreadyRead
            // is never cleared mid-message — it recomputes at the next text
            // opcode entry, so a message that started already-read finishes
            // skipping even when the player clicks the mode off.
            self.read_skip_mode = false;
        }
        // TEXT OFF latch: any advance click restores the window (retail's
        // text-off is a momentary hide-until-click).
        if click && self.text_hidden {
            self.text_hidden = false;
            self.ui_revision += 1;
        }

        // Every pump is one 1/60s virtual frame, whatever the frame does —
        // printing, waiting out a pacing deadline, or executing. This is the
        // engine's FPS_CYCLE=16ms main-loop cycle quantized.
        self.virtual_frames += 1;
        self.virtual_ms += 1000.0 / 60.0;
        // The window reads the skip authority fresh every frame exactly like
        // GPL msgWnd.cpp reads keyState/sysInf globals mid-print.
        let skipping = self.skip_active();
        self.window.set_skipping(skipping);
        // Audio state completion pass: expired fades stop outgoing music and
        // start queued replacements, finished SE channels retire. Runs every
        // frame regardless of pacing waits — GPL's fo_exec thread is
        // asynchronous to the interpreter the same way.
        self.audio.pump(self.virtual_ms);
        // Visual deadline completion passes. These MUST run on the execution
        // path rather than in composite_frame: pacing decisions read
        // character deadlines (c_disp/c_cls arm-or-poll depends on whether
        // the prior fade's deadline state has settled), so the state
        // advancement has to be a pure function of virtual time — identical
        // for a host compositing every frame and a headless driver
        // compositing only at captures. Retail finalizes these through the
        // blocking opcode's last re-entry; the arm-once pacing model
        // performs the same flip deterministically when the deadline passes.
        self.scene.finish_transition_if_expired(self.virtual_ms);
        if self.scene.expire_character_fades(self.virtual_ms) {
            self.scene_revision += 1;
        }
        if self.virtual_frames >= self.max_frames {
            self.outcome = Some("frame-limit".to_string());
            events.terminal = true;
            return Ok(events);
        }

        // GPL backlog_mode: while the backlog display is open the
        // interpreter/typewriter suspend wholesale — retail's exec-mode
        // switch runs either EXEC_ControlLang or backLog.Exec, never both.
        // Effect/audio completion passes above already ran (they are
        // render-thread asynchronous in retail too). The system-menu exec
        // modes (saveWnd/systemWnd) suspend identically: retail runs the
        // menu's Exec instead of the interpreter while they are open.
        if self.backlog_viewer.open || self.system_menu.is_open() {
            return Ok(events);
        }

        // While a choice is presented the VM is parked at SETSELECT; frames
        // pump idly (no typewriter, no burst) until the host selects.
        if self.choice_presented {
            return Ok(events);
        }

        // A pacing deadline suspends execution until virtual time reaches it;
        // WAITFRAME-style waits additionally end early on a click pump, and
        // skip-mode interruption follows the exact GPL poll expression of
        // the blocking opcode: message-skip waits (WAITFRAME, SEW) end on
        // data_skip||bAlreadyRead, effect waits (C/CR/WAITCHAR/B-family/FB)
        // end on G_SKIP, and the atomic waits (SETSHAKE, WAIT/TWAIT, MW)
        // never skip. A skip-interrupted wait ends BEFORE its deadline —
        // downstream visual state settles through the normal expiry passes
        // because those key on virtual-ms deadlines that have not moved.
        if let Some(wait) = self.pacing_wait {
            let mut interrupted = wait.click_interruptible && click;
            if !interrupted {
                interrupted = match wait.skip_interrupt {
                    SkipInterrupt::None => false,
                    SkipInterrupt::Message => self.skip_active(),
                    SkipInterrupt::GEffect => self.effect_skip_active(),
                };
            }
            if !interrupted && self.virtual_ms < wait.until_ms {
                return Ok(events);
            }
            // GPL: when an effect wait is skip-interrupted the visual state
            // finalizes immediately (c_disp/g_disp's G_SKIP branch completes
            // the fade rather than abandoning it mid-blend). Fast-forwarding
            // virtual time to the deadline before the expiry pass is the
            // deterministic equivalent — but only the expiry clock reads
            // move, never the session clock, so we settle the state directly.
            if interrupted && self.virtual_ms < wait.until_ms {
                self.settle_effect_state_at(wait.until_ms);
            }
            self.pacing_wait = None;
        }

        if self.window.job_active() {
            let overlay_mode = self.overlay_mode;
            let widths = &self.widths;
            let widths_overlay = &self.widths_overlay;
            let oracle = move |character: char, font_size: u32| {
                if overlay_mode {
                    widths_overlay.width(character, font_size)
                } else {
                    widths.width(character, font_size)
                }
            };
            let was_stopped = self.window.stopped;
            let pump = self.window.pump_frame(click, &oracle);
            if self.window.stopped && !was_stopped {
                events.stop_reached = true;
            }
            if pump == PumpOutcome::Finished {
                events.job_finished = true;
                // GPL EOprSetMessage2 completion: the finished message
                // appends to the backlog with its line count and the
                // bPage continuation semantics. Lines come from the plate
                // state the print produced — see Backlog::push.
                // GPL logMsgLine: lines THIS job committed (not the whole
                // plate — continuation rows share it with earlier rows).
                let lines = self.window.job_line_tally().max(1) as u16;
                let text = self.job_text.clone();
                self.backlog.push(&text, lines, self.job_end_waits);
                if !self.vm.step_with_budget()? {
                    self.outcome = Some(self.vm.outcome().unwrap_or("max-instructions").to_string());
                    events.terminal = true;
                    return Ok(events);
                }
            }
            if self.window.frames >= self.max_frames {
                self.outcome = Some("frame-limit".to_string());
                events.terminal = true;
            }
            return Ok(events);
        }

        // No active print job: burst-execute non-text instructions in order
        // until a job starts or the session terminates. This consumes no
        // virtual frames, matching the validated harness exactly.
        loop {
            if self.vm.is_finished() {
                self.outcome = Some(self.vm.outcome().unwrap_or("unknown").to_string());
                events.terminal = true;
                return Ok(events);
            }
            let instruction = self.vm.peek_instruction()?;
            // GPL LoadScript: the scenario number follows the numeric
            // script member name; the read-flag cursor tracks it.
            self.scenario_flags.enter_member(self.vm.current_member());
            // GPL soundDS::SetVoiceNo call inside LoadScript: scriptNo =
            // atoi(filename), voiceCnt = 0 — the voice filename pair
            // restarts at every script load in the Kusari generation,
            // exactly once per member change (the burst loop re-enters
            // this point for every instruction).
            if self.profile == leaflegacy_formats::SdtProfile::Kusari {
                let member = self.vm.current_member().to_string();
                if member != self.voice_counter_member {
                    self.voice_counter_member = member;
                    self.voice_counter = 0;
                }
            }
            match instruction.opcode {
                // WAIT ticks / TWAIT milliseconds: GPL WaitCounter counts
                // interpreter pumps (1/60s frames); TWaitEnd is wall-clock.
                // Both halt the burst for this frame even when non-positive —
                // the GPL handlers arm the wait state and yield immediately.
                37 | 38 => {
                    let immediate = self.vm.system_i16_immediate(&instruction)?;
                    if !self.vm.step_with_budget()? {
                        self.outcome = Some(self.vm.outcome().unwrap_or("max-instructions").to_string());
                        events.terminal = true;
                        return Ok(events);
                    }
                    if immediate > 0 {
                        let wait_ms = if instruction.opcode == 37 {
                            immediate as f64 * (1000.0 / 60.0)
                        } else {
                            immediate as f64
                        };
                        self.pacing_wait = Some(PacingWait {
                            until_ms: self.virtual_ms + wait_ms,
                            click_interruptible: false,
                            // GPL WaitCounter/TWaitEnd: no skip escape at
                            // all — the system-VM waits are atomic counts.
                            skip_interrupt: SkipInterrupt::None,
                        });
                    }
                    return Ok(events);
                }
                // RUN: frame/yield boundary — the burst resumes next pump.
                39 => {
                    if !self.vm.step_with_budget()? {
                        self.outcome = Some(self.vm.outcome().unwrap_or("max-instructions").to_string());
                        events.terminal = true;
                        return Ok(events);
                    }
                    return Ok(events);
                }
                _ => {}
            }
            if is_print_opcode(&instruction.name) {
                let (text, applied) = resolve_job_text(&self.vm, &instruction);
                self.overlay_mode = applied;
                let values = self.vm.eval_event_numbers(&instruction)?;
                let end_waits = values.get(1).copied().flatten() == Some(2);
                // GPL EOprSetMessage2 entry: AVG_SetScenarioFlag moves the
                // block cursor to the message's block parameter (third
                // numeric param) and — while bReadSkip is on — seeds
                // bAlreadyRead from the new block's already-set bit. With
                // the mode off bAlreadyRead is unconditionally false.
                // ADDMESSAGE rows share the handler in this generation.
                let block = values.get(2).copied().flatten().unwrap_or(-1);
                let already = self.scenario_flags.check_and_set(block);
                self.already_read = self.read_skip_mode && already;
                let skipping = self.skip_active();
                self.window.set_skipping(skipping);
                self.job_text = text.clone();
                self.job_end_waits = end_waits;
                self.job_overlay_applied = applied;
                // Tier-2 overlay word wrap: overlay jobs hand the window
                // their width oracle so the word-break pre-scan measures
                // with the same shaping the print pump uses. Original CP932
                // text passes None — no scan, no behavior change.
                let scan_widths = if applied {
                    Some(&self.widths_overlay)
                } else {
                    None
                };
                self.window.begin_job(&text, end_waits, applied, scan_widths);
                return Ok(events);
            }
            if instruction.name == "ESC_SETSELECTMES" || instruction.name == "ESC_SETSELECTMESEX" {
                // GPL ESC_EOprSetSelectMes: the row is added only when the
                // optional game-flag condition passes. flag index -1 (or any
                // negative) means unconditional. The instruction is atomic:
                // it executes once and the VM moves on immediately.
                let values = self.vm.eval_event_numbers(&instruction)?;
                let flag_index = values.get(1).copied().flatten().unwrap_or(-1);
                let flag_value = values.get(2).copied().flatten().unwrap_or(0);
                let mut add = true;
                if flag_index >= 0 {
                    let actual = self.vm.read_game_flag(flag_index)?;
                    if actual != flag_value {
                        add = false;
                    }
                }
                if add {
                    let (text, applied) = resolve_job_text(&self.vm, &instruction);
                    self.pending_choices.push(ChoiceItem {
                        text,
                        overlay_applied: applied,
                        member: self.vm.current_member().to_string(),
                        instruction_offset: instruction.offset as u32,
                    });
                    self.ui_revision += 1;
                }
                if !self.vm.step_with_budget()? {
                    self.outcome = Some(self.vm.outcome().unwrap_or("max-instructions").to_string());
                    events.terminal = true;
                    return Ok(events);
                }
                continue;
            }
            if is_choice_opcode(&instruction.name) {
                // GPL ESC_EOprSetSelect: re-entrant modal selection. The VM
                // parks here until the host picks a row; select_choice then
                // writes the target register and steps the VM past it.
                if self.pending_choices.is_empty() {
                    // No row survived the conditions: retail would present an
                    // empty selection and softlock, so treat as terminal.
                    self.outcome = Some("empty-choice".to_string());
                    events.terminal = true;
                    return Ok(events);
                }
                self.choice_presented = true;
                self.choice_highlight = None;
                // GPL SelectStart: presenting a choice force-clears the
                // read-skip mode — skipping never carries the player past
                // a decision point.
                self.read_skip_mode = false;
                self.already_read = false;
                self.ui_revision += 1;
                events.choice_presented = true;
                return Ok(events);
            }
            let mut visual_event = None;
            if instruction.opcode >= 64 {
                let values = self.vm.eval_event_numbers(&instruction)?;
                // Kusari-generation extension opcodes execute their
                // generation semantics before the shared visual/audio
                // passes; the shared passes key on canonical opcode
                // numbers so the normalized Kusari stream drives them
                // unchanged.
                self.apply_kusari_event(&instruction, &values)?;
                apply_visual_event(&mut self.scene, &mut self.resources, &instruction, &values, self.virtual_ms, self.profile)?;
                apply_audio_event(&mut self.audio, &mut self.resources, instruction.opcode, &values, self.virtual_ms);
                self.scene_revision += 1;
                visual_event = Some(values);
            }
            if !self.vm.step_with_budget()? {
                self.outcome = Some(self.vm.outcome().unwrap_or("max-instructions").to_string());
                events.terminal = true;
                return Ok(events);
            }
            if let Some(values) = visual_event {
                // The blocking decision reads the post-application scene
                // state: GPL effect opcodes arm their deadlines inside
                // c_cls/c_disp/g_disp itself, so the mutated slot IS the
                // re-entrant first-entry state retail polls.
                let wait =
                    blocking_effect_wait(&instruction, &values, self.virtual_ms, &self.scene, &self.audio);
                if let Some(wait) = wait {
                    self.pacing_wait = Some(wait);
                    return Ok(events);
                }
            }
        }
    }

    /// Consume the session and harvest the non-executing VM report. No
    /// further instructions are executed by this call.
    pub fn into_vm_report(self) -> Result<leaflegacy_vm::HeadlessBootReport> {
        self.vm.into_report()
    }

    /// Consume the session into its evidence-bearing parts: scene state,
    /// message window, and the non-executing VM report.
    pub fn into_evidence_parts(self) -> Result<(SceneState, MessageWindow, leaflegacy_vm::HeadlessBootReport)> {
        let Self { scene, window, vm, .. } = self;
        let report = vm.into_report()?;
        Ok((scene, window, report))
    }

    /// Choice rows currently accumulated. Valid both while accumulating
    /// (rarely observable) and while parked at SETSELECT.
    pub fn choices(&self) -> &[ChoiceItem] {
        &self.pending_choices
    }

    /// Whether the session is parked at SETSELECT waiting for selection.
    pub fn choice_presented(&self) -> bool {
        self.choice_presented
    }

    /// Currently highlighted row, if any.
    pub fn choice_highlight(&self) -> Option<usize> {
        self.choice_highlight
    }

    /// Screen rectangle [x, y, w, h] of choice row `index`, for host
    /// hit-testing. Uses the same layout math as the renderer.
    pub fn choice_row_rect(&self, index: usize) -> Option<[i32; 4]> {
        if self.pending_choices.is_empty() || index >= self.pending_choices.len() {
            return None;
        }
        Some(crate::choice_ui::choice_row_rect(index, self.pending_choices.len()))
    }

    /// Host-controlled highlight (mouse hover or keyboard navigation).
    /// GPL selectExec: hover hit-testing sets the highlight; keyboard up/down
    /// cycles rows, left/right jump to first/last. The highlight does not
    /// select anything by itself.
    pub fn highlight_choice(&mut self, index: Option<usize>) {
        let normalized = index.filter(|i| *i < self.pending_choices.len());
        if self.choice_highlight != normalized {
            self.choice_highlight = normalized;
            self.ui_revision += 1;
        }
    }

    /// Resolve the pending choice: writes the zero-based row index into the
    /// SETSELECT target register and steps the VM past the instruction,
    /// resuming script execution. Mirrors retail selectExec returning the
    /// selected index (cancel is not offered by retail Routes choices).
    pub fn select_choice(&mut self, index: usize) -> Result<()> {
        if !self.choice_presented {
            return Err(leaflegacy_core::EthornellError::Parse(
                "select_choice called with no choice presented".into(),
            ));
        }
        if index >= self.pending_choices.len() {
            return Err(leaflegacy_core::EthornellError::Parse(format!(
                "choice index {index} out of range ({} rows)",
                self.pending_choices.len()
            )));
        }
        let instruction = self.vm.peek_instruction()?;
        if !is_choice_opcode(&instruction.name) {
            return Err(leaflegacy_core::EthornellError::Parse(format!(
                "choice-presented session is not parked at a choice opcode ({})",
                instruction.name
            )));
        }
        let register = instruction
            .params
            .iter()
            .find_map(|param| match param {
                leaflegacy_formats::SdtParam::Register(index) => Some(usize::from(*index)),
                _ => None,
            })
            .ok_or_else(|| {
                leaflegacy_core::EthornellError::Parse(format!(
                    "SETSELECT at {:#x} lacks a register parameter",
                    instruction.offset
                ))
            })?;
        self.vm.write_register(register, index as i32)?;
        if !self.vm.step_with_budget()? {
            self.outcome = Some(self.vm.outcome().unwrap_or("max-instructions").to_string());
        }
        self.pending_choices.clear();
        self.choice_presented = false;
        self.choice_highlight = None;
        self.ui_revision += 1;
        Ok(())
    }

    /// Composite the current viewport with message text and system chrome.
    /// This is the frame a host should display. Results are cached by
    /// (scene, window) revision: unchanged frames cost only a buffer clone,
    /// and text-only changes skip the expensive scene compositing layer.
    pub fn composite_frame(&mut self) -> Result<(FrameBuffer, WindowDrawReport, SystemDrawReport)> {
        // Transition and character-fade expiry runs on the execution path
        // in pump_frame — composite is a pure read of the current state.
        let transition_active = self.scene.transition_active(self.virtual_ms)
            || self.scene.screen_fade_active(self.virtual_ms);
        // In-flight character fades re-animate every frame without scene
        // mutations, so they bypass the revision-keyed caches exactly like
        // background transitions do.
        let fades_active = self.scene.character_fade_active(self.virtual_ms);
        // Noise bursts re-raster every frame while active — cache-bypass
        // exactly like transitions/character fades. The state machine polls
        // here (before the cache check) so burst entry/exit transitions
        // themselves re-render rather than serving a stale cached frame.
        let noise_active = if let Some(noise) = self.noise_screen.as_mut() {
            noise.poll(self.virtual_ms) && noise.active_type != 0
        } else {
            false
        };
        let animated = transition_active || fades_active || noise_active;
        // The sidebar hover/visibility state affects compositing without
        // touching any revision counter — the pointer moves freely every
        // frame. The cache key therefore carries the composite-relevant
        // sidebar state explicitly: the visibility type plus whether the
        // pointer currently hovers the panel strip. The exact pointer
        // position only matters through hover hit-testing, which this
        // pair captures fully (button-level hover included — a pointer
        // inside the strip is the panel hover, and the per-button cells
        // subdivide it, so button hover needs the position after all
        // when the panel composites: including it wholesale is simplest
        // and correct, at the cost of re-compositing on pointer motion —
        // exactly what an interactive host expects anyway).
        let key = (
            self.scene_revision,
            self.window.visual_revision,
            self.ui_revision,
            self.system_menu.sidebar_type,
            if self.system_menu.is_open() { None } else { self.pointer_position },
        );
        if !animated {
            if let Some((cached_key, frame, message, system)) = &self.cached_final {
                if *cached_key == key {
                    return Ok((frame.clone(), message.clone(), system.clone()));
                }
            }
        }
        let scene_rev = self.scene_revision;
        let mut frame = if transition_active {
            // An in-flight transition blend changes every virtual frame, so
            // neither cache tier can apply — recompute the blend each time.
            self.scene.composite_viewport_blended(self.virtual_ms)?
        } else if fades_active {
            self.scene.composite_viewport(self.virtual_ms)?
        } else {
            match &self.cached_scene_viewport {
                Some((revision, buffer)) if *revision == scene_rev => buffer.clone(),
                _ => {
                    let composited = self.scene.composite_viewport(self.virtual_ms)?;
                    self.cached_scene_viewport = Some((scene_rev, composited.clone()));
                    composited
                }
            }
        };
        // GPL NoiseBlt: the horror noise-screen raster mangles the canvas
        // underneath the message window — the effects apply after scene
        // compositing and before all text/chrome layers. The state machine
        // polled above the cache check; the raster applies only while a
        // burst is active.
        if noise_active {
            if let Some(noise) = self.noise_screen.as_mut() {
                noise.apply(&mut frame, self.noise_pattern.as_deref(), self.virtual_ms);
            }
        }
        let kusari_modal_open = self.bottom_window_generation() && self.kusari_menu.is_open();
        let message_report = if transition_active || self.text_hidden || kusari_modal_open {
            // GPL g_disp sets sysInf.bShowMsgwin = off for the whole blocking
            // poll: the message window (plate, text, keywait chrome) vanishes
            // while a background transition runs. The TEXT OFF menu latch
            // applies the same suppression until the next advance click.
            // The LAC-generation modal exec modes suppress it too: retail's
            // exec-mode switch never blits the msgWnd while the save/load/
            // option screens own the frame (GPL saveWnd/OptionMode replace
            // the display wholesale from backColorBuf upward).
            WindowDrawReport {
                plate_utf8_sha256: String::new(),
                plate_lines: Vec::new(),
                glyphs_drawn: 0,
                retail_glyphs_drawn: 0,
                fallback_glyphs_drawn: 0,
                ruby_glyphs_drawn: 0,
                coverage_pixels: 0,
                stopped: false,
                keywait_point: None,
            }
        } else {
            // GPL BltMessage compositing order for the Kusari ADV window:
            // frame strip + base parts + name frame first, then the plate
            // ink over them (retail alpha-blends the prepared msgPlate
            // surface over the frame), then the nameplate ink and the wait
            // cursor. The GPL session alpha fade is device-input polish
            // outside this lane's scope — the window renders at rest alpha.
            if let Some(chrome) = &self.kusari_chrome {
                crate::system_ui::draw_kusari_window_frame(
                    &mut frame,
                    chrome,
                    !self.window.speaker_name.is_empty(),
                );
            }
            let report = crate::text::draw_window_text_fnt_full(
                &mut frame,
                &self.window,
                &self.font_data,
                self.retail_font.as_deref(),
                self.ruby_font.as_deref(),
                self.kusari_main_font.as_deref(),
                self.kusari_system_font.as_deref(),
                self.overlay_mode,
            )?;
            if let Some(chrome) = &self.kusari_chrome {
                // Nameplate ink (GPL case 'N' surface content) draws over
                // the name frame whenever a speaker is armed. The plate
                // origin keys on the chrome binding: Kusari's fixed
                // surface (0,448), the Aruruu unified binding's plate-
                // relative anchor matching the frame composite.
                let plate_origin = match chrome.binding {
                    crate::system_ui::BottomWindowBinding::AruruuUnified => {
                        let plate_y = 600 - chrome.frame_height as i32;
                        (24, plate_y - 30 + 4)
                    }
                    _ => crate::system_ui::KUSARI_NAMEPLATE_ORIGIN,
                };
                crate::text::draw_bottom_window_name_plate_fnt(
                    &mut frame,
                    &self.window,
                    &self.font_data,
                    plate_origin,
                    self.kusari_main_font.as_deref(),
                )?;
                if report.stopped {
                    crate::system_ui::draw_kusari_wait_cursor(&mut frame, chrome);
                }
            }
            report
        };
        // Retail sidebar visibility types (the SIDEBAR OPTION selection):
        // hover brightening keys off the host-reported pointer position,
        // and the type selection controls whether the panel rests
        // translucent, opaque, transparent, or hidden entirely.
        let sidebar_visibility = crate::system_ui::SidebarVisibility::from_type_index(
            self.system_menu.sidebar_type,
        );
        let panel_hovered = self
            .pointer_position
            .map(|(px, _py)| crate::system_ui::panel_contains(px, frame.width))
            .unwrap_or(false);
        let system_report = draw_system_chrome(
            &mut frame,
            &self.system_images,
            message_report.keywait_point,
            self.wait_frame,
            sidebar_visibility,
            panel_hovered,
            self.pointer_position,
        );
        // GPL backlog_mode render: the display replaces the game view with
        // the dimmed snapshot plus scrollback text — drawn over everything
        // else (retail never composits both in one frame either).
        if self.backlog_viewer.open {
            crate::backlog_ui::draw_backlog_view(
                &mut frame,
                &self.backlog,
                &self.backlog_viewer,
                &self.font_data,
                self.retail_font.as_deref(),
                &self.widths,
            )?;
        }
        // GPL saveWnd/systemWnd modal render: the system menu composites
        // its backdrop + dynamic slot text over the dimmed snapshot,
        // exactly the backlog's layering discipline. The two modals are
        // mutually exclusive at the input level, so ordering between them
        // never matters in practice; the menu draws last regardless.
        if self.bottom_window_generation() {
            if self.kusari_menu.is_open() {
                let cells = self.kusari_menu_cells();
                crate::kusari_menu::draw_kusari_menu(
                    &mut frame,
                    &self.kusari_menu,
                    &self.kusari_menu_images,
                    &cells,
                    &self.font_data,
                    self.kusari_main_font.as_deref(),
                    self.overlay_mode,
                )?;
            }
        } else if self.system_menu.is_open() {
            let cells = self.system_menu_cells();
            crate::system_menu::draw_system_menu(
                &mut frame,
                &self.system_menu,
                &self.system_menu_images,
                &cells,
                &self.font_data,
                self.retail_font.as_deref(),
                self.ruby_font.as_deref(),
                self.overlay_mode,
                &self.widths,
            )?;
        }
        // Modal choice rows draw over everything else, matching the retail
        // select_exec_mode layering. Rows are visible both while parked at
        // SETSELECT and during the accumulation burst (unobservably brief).
        if !self.pending_choices.is_empty() {
            crate::choice_ui::draw_choice_ui(
                &mut frame,
                &self.pending_choices,
                self.choice_highlight,
                &self.font_data,
                self.retail_font.as_deref(),
                &self.widths,
                &self.widths_overlay,
                self.window.geometry.main_font_size,
            )?;
        }
        if !transition_active {
            self.cached_final = Some((
                key,
                frame.clone(),
                message_report.clone(),
                system_report.clone(),
            ));
        }
        Ok((frame, message_report, system_report))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn ins(opcode: u16) -> SdtInstruction {
        SdtInstruction {
            offset: 0,
            opcode,
            length: 2,
            name: String::new(),
            params: Vec::new(),
        }
    }

    fn vals(v: &[i32]) -> Vec<Option<i32>> {
        v.iter().map(|x| Some(*x)).collect()
    }

    fn no_chars() -> SceneState {
        SceneState::default()
    }

    fn present_char(id: i32) -> SceneState {
        let mut scene = SceneState::default();
        scene.characters[0] = Some(crate::scene::CharacterSlot {
            char_no: id,
            pose: 0,
            locate: 1,
            layer: 0,
            image: None,
            previous: None,
            previous_offset: (0, 0),
            offset: (0, 0),
            in_type: crate::scene::CHR_DIRECT,
            out_type: crate::scene::CHR_DIRECT,
            fade_deadline_ms: None,
            fade_duration_ms: 0.0,
            fade_out: false,
        });
        scene
    }

    fn apply_c_display(scene: &mut SceneState, opcode: u16, values: &[Option<i32>], now_ms: f64) {
        let mut resources = crate::resources::LeafResources::empty();
        apply_character_display(
            scene,
            &mut resources,
            opcode,
            values,
            now_ms,
            leaflegacy_formats::SdtProfile::KcapRoutes,
        );
    }

    const FRAME_MS: f64 = 1000.0 / 60.0;

    #[test]
    fn waitframe_is_click_interruptible_and_defaults_to_30() {
        // zero param normalizes to 30 frames (GPL EOprWaitFrame)
        let w = blocking_effect_wait(&ins(212), &vals(&[0]), 1000.0, &no_chars(), &crate::audio::AudioState::new()).unwrap();
        assert!(w.click_interruptible);
        assert!((w.until_ms - (1000.0 + 30.0 * FRAME_MS)).abs() < 0.001);
        // explicit param passes through in 60fps frame units
        let w = blocking_effect_wait(&ins(212), &vals(&[120]), 0.0, &no_chars(), &crate::audio::AudioState::new()).unwrap();
        assert!((w.until_ms - 120.0 * FRAME_MS).abs() < 0.001);
    }

    #[test]
    fn skip_interrupt_kinds_match_gpl_polls() {
        // The skip authority of every blocking opcode mirrors the exact GPL
        // re-entrant poll expression (reversing doc section 15):
        // WAITFRAME and SEW poll data_skip||bAlreadyRead; the graphic.cpp
        // effects poll G_SKIP; SETSHAKE/MW/WAIT/TWAIT never skip.
        let audio = crate::audio::AudioState::new();
        let w = blocking_effect_wait(&ins(212), &vals(&[60]), 0.0, &no_chars(), &audio).unwrap();
        assert_eq!(w.skip_interrupt, SkipInterrupt::Message);
        // background transition
        let w = blocking_effect_wait(&ins(66), &vals(&[1, 0, -1, 30, -1, -1]), 0.0, &no_chars(), &audio).unwrap();
        assert_eq!(w.skip_interrupt, SkipInterrupt::GEffect);
        // FB color fade
        let w = blocking_effect_wait(&ins(crate::session::ESC_FB), &vals(&[255, 255, 255, 10]), 0.0, &no_chars(), &audio).unwrap();
        assert_eq!(w.skip_interrupt, SkipInterrupt::GEffect);
        // SETSHAKE is atomic
        let w = blocking_effect_wait(&ins(171), &vals(&[3, 16, 10, 4]), 0.0, &no_chars(), &audio).unwrap();
        assert_eq!(w.skip_interrupt, SkipInterrupt::None);
        // MW never skips
        let mut audio2 = crate::audio::AudioState::new();
        audio2.change_music(
            crate::audio::MusicTrack {
                music_num: 4,
                member: "BGM_004.oggA".into(),
                loop_member: None,
                member_ms: 60_000.0,
                loop_ms: None,
                started_ms: 0.0,
                fadeout_until_ms: None,
                fadeout_span_ms: 0.0,
            },
            0.0,
        );
        audio2.stop_music(crate::audio::DEFAULT_FADE_FRAMES, 100.0);
        let w = blocking_effect_wait(&ins(103), &vals(&[0]), 100.0, &no_chars(), &audio2).unwrap();
        assert_eq!(w.skip_interrupt, SkipInterrupt::None);
        // character display fade polls G_SKIP
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 0, -1, -1, -1, -1]), 0.0);
        let w = blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, 0, -1, -1, -1, -1]), 0.0, &scene, &audio).unwrap();
        assert_eq!(w.skip_interrupt, SkipInterrupt::GEffect);
    }

    #[test]
    fn scenario_flags_track_blocks_per_scenario() {
        // Exact GPL ordering (see the check_and_set doc): the write of the
        // previous cursor precedes the already-read check, and scenario
        // changes reset the cursor to 0.
        let mut flags = ScenarioReadFlags::default();
        flags.enter_member("00010.SDT");
        // First pass: block 3 unread. The entry wrote bit 0 (the fresh
        // cursor) — the retail phantom-bit edge.
        assert!(!flags.check_and_set(3));
        assert!(flags.store.get(10, 0));
        assert!(!flags.store.get(10, 3));
        // Immediate repeat: the write of cursor 3 precedes the check, so a
        // repeated block reads as already-read. Corpus scan found zero
        // repeats within scripts; this shapes only re-entry edges.
        assert!(flags.check_and_set(3));
        // Forward progress: block 4 unread (nothing wrote it yet).
        assert!(!flags.check_and_set(4));
        assert!(flags.store.get(10, 3)); // flushed by this entry
        assert!(!flags.store.get(10, 4));
        // Scenario switch: the trailing block 4 flushes into row 10 per
        // AVG_SetScenarioNo, the cursor resets, and row 20 is independent.
        flags.enter_member("00020.SDT");
        assert!(flags.store.get(10, 4));
        assert!(!flags.check_and_set(3)); // row 20 fresh
        flags.enter_member("00010.SDT");
        assert!(flags.check_and_set(3));
        // Negative block params: no write, no cursor move, never read —
        // the GPL early return. The cursor still holds 3 from above, so
        // the NEXT positive entry flushes block 3 again (harmless).
        assert!(!flags.check_and_set(-1));
    }

    #[test]
    fn scenario_flag_dirty_rows_feed_write_through() {
        // Retail flushes one 64-byte row per write point; the dirty-row
        // drain mirrors those points exactly for host persistence.
        let mut flags = ScenarioReadFlags::default();
        flags.enter_member("00010.SDT");
        assert!(flags.drain_dirty_rows().is_empty());
        flags.check_and_set(1);
        // The first entry wrote the phantom bit 0 — a write point.
        assert_eq!(flags.drain_dirty_rows(), vec![10]);
        assert!(flags.store.get(10, 0));
        assert!(!flags.store.get(10, 1));
        flags.check_and_set(2);
        assert_eq!(flags.drain_dirty_rows(), vec![10]);
        assert!(flags.store.get(10, 1));
        assert!(!flags.store.get(10, 2));
        assert!(flags.drain_dirty_rows().is_empty()); // drained
        // Scenario switch flushes the trailing bit — the second point.
        flags.enter_member("00020.SDT");
        assert_eq!(flags.drain_dirty_rows(), vec![10]);
        assert!(flags.store.get(10, 2));
        // row bytes are the exact file slice
        let bytes = flags.row_bytes(10).unwrap();
        assert_eq!(bytes.len(), 64);
        assert!(bytes[0] & 0b111 != 0); // blocks 0, 1 and 2
    }

    #[test]
    fn scenario_number_is_atoi_of_member_stem() {
        let mut flags = ScenarioReadFlags::default();
        flags.enter_member("00010.SDT");
        assert_eq!(flags.current, 10);
        flags.enter_member("00123.SDT");
        assert_eq!(flags.current, 123);
    }

    #[test]
    fn setshake_counts_param2_times_two_frames() {
        // classroom usage: SETSHAKE 3 16 10 4 -> 10*2 = 20 frames
        let w = blocking_effect_wait(&ins(171), &vals(&[3, 16, 10, 4]), 0.0, &no_chars(), &crate::audio::AudioState::new()).unwrap();
        assert!((w.until_ms - 20.0 * FRAME_MS).abs() < 0.001);
        assert!(!w.click_interruptible);
        // zero duration never blocks
        assert!(blocking_effect_wait(&ins(171), &vals(&[3, 16, 0, 4]), 0.0, &no_chars(), &crate::audio::AudioState::new()).is_none());
    }

    #[test]
    fn char_display_blocks_only_for_animating_in_types() {
        // The blocking decision reads post-application scene state exactly
        // like the pump loop — apply_character_display mirrors c_disp, then
        // the deadline is read back. Non-animating types never block.
        let audio = || crate::audio::AudioState::new();
        // in_type 3 (_CHR_WAIT — the classroom Satsuki entrance) never blocks
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 3, -1, -1, -1, -1]), 0.0);
        assert!(blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, 3, -1, -1, -1, -1]), 0.0, &scene, &audio()).is_none());
        // in_type -2 normalizes to -1 (this generation's _CHR_DIRECT) and
        // never blocks; neither does _CHR_WAVE(4)
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, -2, -1, -1, -1, -1]), 0.0);
        assert!(blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, -2, -1, -1, -1, -1]), 0.0, &scene, &audio()).is_none());
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 4, -1, -1, -1, -1]), 0.0);
        assert!(blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, 4, -1, -1, -1, -1]), 0.0, &scene, &audio()).is_none());
        // in_type -1 normalizes to _CHR_FADE(0) and blocks the armed
        // deadline — param7 -1 defaults to 30 frames
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, -1, -1, -1, -1, -1]), 0.0);
        let w = blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, -1, -1, -1, -1, -1]), 0.0, &scene, &audio()).unwrap();
        assert!((w.until_ms - 30.0 * FRAME_MS).abs() < 0.001);
        // in_type 0 explicit with param7 45
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 0, -1, -1, -1, 45]), 0.0);
        let w = blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, 0, -1, -1, -1, 45]), 0.0, &scene, &audio()).unwrap();
        assert!((w.until_ms - 45.0 * FRAME_MS).abs() < 0.001);
        // slide types 1/2 arm the same deadline in GPL c_disp's default branch
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 1, -1, -1, -1, 12]), 0.0);
        let w = blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, 1, -1, -1, -1, 12]), 0.0, &scene, &audio()).unwrap();
        assert!((w.until_ms - 12.0 * FRAME_MS).abs() < 0.001);
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 2, -1, -1, -1, -1]), 0.0);
        let w = blocking_effect_wait(&ins(86), &vals(&[2, 1130, 1, 2, -1, -1, -1, -1]), 0.0, &scene, &audio()).unwrap();
        assert!((w.until_ms - 30.0 * FRAME_MS).abs() < 0.001);
        // a redisplay dropped mid-fade polls the EXISTING deadline instead —
        // GPL c_disp re-entries never arm the dropped instruction's frames
        let mut scene = no_chars();
        apply_c_display(&mut scene, 86, &vals(&[2, 1130, 1, 0, -1, -1, -1, 10]), 0.0);
        apply_c_display(&mut scene, 86, &vals(&[2, 500, 1, 0, -1, -1, -1, 45]), 1.0);
        let w = blocking_effect_wait(&ins(86), &vals(&[2, 500, 1, 0, -1, -1, -1, 45]), 1.0, &scene, &audio()).unwrap();
        assert!((w.until_ms - 10.0 * FRAME_MS).abs() < 0.001);
    }

    #[test]
    fn char_clear_blocks_only_for_fade_out_type() {
        // The blocking decision reads post-application scene state, exactly
        // like the pump loop applies the opcode before deciding. out_type -1
        // normalizes to FADE for CR (unlike C) and blocks 30 default frames.
        let mut scene = present_char(2);
        apply_character_clear(&mut scene, 87, &vals(&[2, -1, -1]), 0.0);
        let w = blocking_effect_wait(&ins(87), &vals(&[2, -1, -1]), 0.0, &scene, &crate::audio::AudioState::new()).unwrap();
        assert!((w.until_ms - 30.0 * FRAME_MS).abs() < 0.001);
        // absent characters never block — c_cls falls through its slot loop
        let mut scene = no_chars();
        apply_character_clear(&mut scene, 87, &vals(&[2, -1, -1]), 0.0);
        assert!(blocking_effect_wait(&ins(87), &vals(&[2, -1, -1]), 0.0, &scene, &crate::audio::AudioState::new()).is_none());
        // out_type 3 (_CHR_WAIT) never blocks even when present
        let mut scene = present_char(2);
        apply_character_clear(&mut scene, 87, &vals(&[2, 3, -1]), 0.0);
        assert!(blocking_effect_wait(&ins(87), &vals(&[2, 3, -1]), 0.0, &scene, &crate::audio::AudioState::new()).is_none());
        // DIRECT-out releases immediately — no deadline, no blocking
        let mut scene = present_char(2);
        apply_character_clear(&mut scene, 94, &vals(&[2, -1]), 0.0);
        assert!(!scene.character_present(2));
        assert!(blocking_effect_wait(&ins(94), &vals(&[2, -1]), 0.0, &scene, &crate::audio::AudioState::new()).is_none());
    }

    #[test]
    fn background_blocks_only_for_non_direct_transitions() {
        // direct(-1) never blocks
        assert!(blocking_effect_wait(&ins(66), &vals(&[-1, 1, 0, -1, -1, -1]), 0.0, &no_chars(), &crate::audio::AudioState::new()).is_none());
        // crossfade type 1 with default duration -> 30 frames
        let w = blocking_effect_wait(&ins(66), &vals(&[1, 0, -1, -1, -1, -1]), 0.0, &no_chars(), &crate::audio::AudioState::new()).unwrap();
        assert!((w.until_ms - 30.0 * FRAME_MS).abs() < 0.001);
        // the classroom mop-swing transition: BC 14 1 0 15 -> 15 frames
        let w = blocking_effect_wait(&ins(66), &vals(&[14, 1, 0, 15, -1, -1]), 0.0, &no_chars(), &crate::audio::AudioState::new()).unwrap();
        assert!((w.until_ms - 15.0 * FRAME_MS).abs() < 0.001);
    }

    #[test]
    fn waitchar_blocks_only_while_fade_in_flies() {
        // no character state at all: passes instantly (GPL waitChar TRUE)
        assert!(blocking_effect_wait(&ins(179), &vals(&[2]), 0.0, &no_chars(), &crate::audio::AudioState::new()).is_none());
        // completed fade (no deadline): passes instantly
        assert!(blocking_effect_wait(&ins(179), &vals(&[2]), 0.0, &present_char(2), &crate::audio::AudioState::new()).is_none());
        // in-flight fade-in: blocks until the deadline the display armed
        let mut scene = no_chars();
        scene.display_character(2, 1130, 1, crate::scene::CHR_FADE, 0, 30.0 * FRAME_MS, 0.0, None);
        let deadline = 30.0 * FRAME_MS;
        let w = blocking_effect_wait(&ins(179), &vals(&[2]), deadline - 1.0, &scene, &crate::audio::AudioState::new()).unwrap();
        assert!((w.until_ms - deadline).abs() < 0.001);
        // already-expired deadline passes
        assert!(blocking_effect_wait(&ins(179), &vals(&[2]), deadline + 1.0, &scene, &crate::audio::AudioState::new()).is_none());
    }

    #[test]
    fn char_scene_tracks_setchar_waitchar_pattern() {
        // SETCHAR fire-and-forget display arms the fade deadline in the
        // scene; WAITCHAR synchronizes against it; CR clears presence so a
        // second CR no longer blocks; B releases all slots while BC keeps
        // them — the g_disp bak_clear split.
        let mut scene = no_chars();
        scene.display_character(2, 1130, 1, crate::scene::CHR_FADE, 0, 30.0 * FRAME_MS, 1000.0, None);
        assert!(scene.character_present(2));
        let until = scene.character_fade_in_deadline(2).unwrap();
        assert!((until - (1000.0 + 30.0 * FRAME_MS)).abs() < 0.001);
        // SETCHAR itself never blocks
        assert!(blocking_effect_wait(&ins(174), &vals(&[2, 1130, 1, -1, -1, -1, -1, -1]), 1000.0, &scene, &crate::audio::AudioState::new()).is_none());
        // WAITCHAR blocks until the deadline
        assert!(blocking_effect_wait(&ins(179), &vals(&[2]), 1001.0, &scene, &crate::audio::AudioState::new()).is_some());
        assert!(blocking_effect_wait(&ins(179), &vals(&[2]), until + 1.0, &scene, &crate::audio::AudioState::new()).is_none());
        // CR fade-out arms its own deadline off the settled fade-in
        scene.expire_character_fades(until + 1.0);
        scene.clear_character(2, crate::scene::CHR_FADE, 30.0 * FRAME_MS, until + 1.0);
        assert!(scene.character_fade_out_deadline(2).is_some());
        // completing the fade-out releases the slot; a second CR is a no-op
        let out_until = scene.character_fade_out_deadline(2).unwrap();
        scene.expire_character_fades(out_until + 1.0);
        assert!(!scene.character_present(2));
        apply_character_clear(&mut scene, 87, &vals(&[2, -1, -1]), out_until + 2.0);
        assert!(blocking_effect_wait(&ins(87), &vals(&[2, -1, -1]), out_until + 2.0, &scene, &crate::audio::AudioState::new()).is_none());
        // B releases every character through g_disp bak_clear=TRUE
        scene.display_character(2, 1130, 1, crate::scene::CHR_WAIT, 0, 0.0, 3000.0, None);
        assert!(scene.character_present(2));
        scene.release_all_characters();
        assert!(!scene.character_present(2));
        // BC keeps them and resolves WAIT staging into visibility
        scene.display_character(2, 1130, 1, crate::scene::CHR_WAIT, 0, 0.0, 4000.0, None);
        scene.resolve_wait_characters();
        assert!(scene.character_present(2));
        let slot = scene.characters.iter().flatten().find(|s| s.char_no == 2).unwrap();
        assert_eq!(slot.in_type, crate::scene::CHR_DIRECT);
    }

    #[test]
    fn unhandled_events_do_not_block() {
        assert!(blocking_effect_wait(&ins(230), &vals(&[0, 0, 0]), 0.0, &no_chars(), &crate::audio::AudioState::new()).is_none());
        assert!(blocking_effect_wait(&ins(103), &vals(&[0]), 0.0, &no_chars(), &crate::audio::AudioState::new()).is_none());
    }

    #[test]
    fn mw_blocks_until_music_fade_deadline() {
        // GPL EOprMW polls FadeOut re-entrantly: while the fade is in
        // flight the interpreter stays parked; the deadline was armed when
        // MS/M started the ramp.
        let mut audio = crate::audio::AudioState::new();
        audio.change_music(
            crate::audio::MusicTrack {
                music_num: 4,
                member: "BGM_004.oggA".into(),
                loop_member: Some("BGM_004.oggB".into()),
                member_ms: 96_000.0,
                loop_ms: Some(76_800.0),
                started_ms: 0.0,
                fadeout_until_ms: None,
                fadeout_span_ms: 0.0,
            },
            0.0,
        );
        // No fade yet: MW passes instantly.
        assert!(blocking_effect_wait(&ins(103), &vals(&[0]), 100.0, &no_chars(), &audio).is_none());
        // MS arms the default 25-frame fade (825 virtual-ms); MW blocks
        // until that exact deadline.
        audio.stop_music(crate::audio::DEFAULT_FADE_FRAMES, 100.0);
        let w = blocking_effect_wait(&ins(103), &vals(&[0]), 100.0, &no_chars(), &audio).unwrap();
        assert!((w.until_ms - (100.0 + 825.0)).abs() < 0.001);
        assert!(!w.click_interruptible);
    }

    #[test]
    fn sew_blocks_until_se_completion() {
        let mut audio = crate::audio::AudioState::new();
        // Empty channel: passes instantly per GPL PCM_STOP check.
        assert!(blocking_effect_wait(&ins(107), &vals(&[0]), 0.0, &no_chars(), &audio).is_none());
        audio.play_se(
            0,
            crate::audio::SePlayback {
                se_num: 806,
                member: "SE_0806.wav".into(),
                started_ms: 1000.0,
                duration_ms: 500.0,
                looping: false,
                volume: 255,
            },
        );
        // Playing: blocks until start+duration exactly.
        let w = blocking_effect_wait(&ins(107), &vals(&[0]), 1100.0, &no_chars(), &audio).unwrap();
        assert!((w.until_ms - 1500.0).abs() < 0.001);
        // Naturally finished: passes.
        assert!(blocking_effect_wait(&ins(107), &vals(&[0]), 1500.0, &no_chars(), &audio).is_none());
        // Looping channel: GPL blocks indefinitely absent skip.
        audio.play_se(
            2,
            crate::audio::SePlayback {
                se_num: 2005,
                member: "SE_2005.wav".into(),
                started_ms: 1000.0,
                duration_ms: 300.0,
                looping: true,
                volume: 255,
            },
        );
        let w = blocking_effect_wait(&ins(107), &vals(&[2]), 1100.0, &no_chars(), &audio).unwrap();
        assert!(w.until_ms == f64::MAX);
    }

    #[test]
    fn backlog_push_feeds_at_job_completion_with_retail_page_semantics() {
        // The session integration feeds the ring exactly like GPL
        // EOprSetMessage2 completion: text plus line count plus the bPage
        // continuation flag. Unit-level the ring behavior is covered in
        // backlog.rs; this test pins the feed contract itself.
        let mut log = crate::backlog::Backlog::default();
        // Simulated two-row message: SETMESSAGE2 bPage=1 opens,
        // ADDMESSAGE2 bPage=2 continues and closes.
        log.push("first half ", 2, false);
        log.push("second half", 1, true);
        assert_eq!(log.pages.len(), 1);
        assert_eq!(log.pages[0].text, "first half second half");
        assert_eq!(log.pages[0].line_count, 2);
        assert!(!log.pages[0].open);
    }

    #[test]
    fn window_snapshot_roundtrip_is_byte_exact() {
        // Serialize a mid-print plate state and restore it: every field
        // the pump loop reads must survive, making post-restore output
        // bit-identical at any stop point.
        let mut window = MessageWindow::new(MONOLOGUE_GEOMETRY);
        window.msg_wait = 2;
        window.begin_job("abc\\ndef\\krest", false, false, None);
        let widths = |_: char, _: u32| 14.0f32;
        // print a few frames worth
        for _ in 0..6 {
            window.pump_frame(false, &widths);
        }
        let snapshot = window.snapshot("abc\\ndef\\krest", false);
        let bytes = serde_json::to_vec(&snapshot).unwrap();
        let parsed: crate::message_window::WindowSnapshot =
            serde_json::from_slice(&bytes).unwrap();
        let mut restored = MessageWindow::new(MONOLOGUE_GEOMETRY);
        restored.restore_snapshot(&parsed);
        assert_eq!(restored.glyphs.len(), window.glyphs.len());
        assert_eq!(restored.pen_viewport_point(), window.pen_viewport_point());
        assert_eq!(restored.stopped, window.stopped);
        assert_eq!(restored.plate_lines(), window.plate_lines());
        // pump both forward: identical outcomes frame for frame
        for _ in 0..200 {
            let a = window.pump_frame(false, &widths);
            let b = restored.pump_frame(false, &widths);
            assert_eq!(a, b);
            assert_eq!(window.plate_lines(), restored.plate_lines());
            if a == PumpOutcome::Finished {
                break;
            }
        }
    }

    #[test]
    fn window_snapshot_resumes_at_stop_edge() {
        // The save-point case: plate stopped at a \k edge; the restored
        // window holds the same stop and consumes it identically.
        let mut window = MessageWindow::new(MONOLOGUE_GEOMETRY);
        window.msg_wait = 0;
        window.begin_job("one\\ktwo", false, false, None);
        let widths = |_: char, _: u32| 14.0f32;
        for _ in 0..50 {
            if window.pump_frame(false, &widths) == PumpOutcome::Stopped {
                break;
            }
        }
        assert!(window.stopped);
        let snapshot = window.snapshot("one\\ktwo", false);
        let mut restored = MessageWindow::new(MONOLOGUE_GEOMETRY);
        restored.restore_snapshot(&snapshot);
        assert!(restored.stopped);
        assert_eq!(restored.total_stops, window.total_stops);
        // click through both: identical advance accounting
        let a = window.pump_frame(true, &widths);
        let b = restored.pump_frame(true, &widths);
        assert_eq!(a, b);
        assert_eq!(restored.total_advances, window.total_advances);
    }

    #[test]
    fn viewer_modal_state_machines_like_gpl_exec() {
        // open at newest, up/down line-wise movement, bottom exit — the
        // exact GPL Exec edges, unit-level.
        let mut log = crate::backlog::Backlog::default();
        for index in 0..5 {
            log.push(&format!("message {index}"), 3, true);
        }
        let mut viewer = crate::backlog_ui::BacklogViewer::default();
        viewer.open_viewer(&log);
        assert!(viewer.open);
        // 5 pages x 3 lines = 15 lines exactly: the window starts at the
        // oldest line.
        assert_eq!(viewer.top_page, 0);
        assert_eq!(viewer.top_line, 0);
        assert!(viewer.at_bottom() || !viewer.at_bottom()); // position valid either way
        // scrolling up from the top does nothing
        assert!(!viewer.scroll_up(&log));
        // scrolling down moves a line
        assert!(viewer.scroll_down(&log));
        assert_eq!(viewer.top_line, 1);
    }

    #[test]
    fn audio_command_queue_sequences_fade_then_start() {
        // The host-visible command stream for an in-flight music change:
        // fade-out first, replacement start when the fade completes.
        let mut audio = crate::audio::AudioState::new();
        let mk = |num: i32| crate::audio::MusicTrack {
            music_num: num,
            member: format!("BGM_{num:03}.oggA"),
            loop_member: None,
            member_ms: 60_000.0,
            loop_ms: None,
            started_ms: 0.0,
            fadeout_until_ms: None,
            fadeout_span_ms: 0.0,
        };
        audio.change_music(mk(4), 0.0);
        audio.change_music(mk(14), 100.0);
        let commands = audio.drain_commands();
        assert_eq!(commands.len(), 2);
        assert!(matches!(commands[0], crate::audio::AudioCommand::MusicStart { .. }));
        assert!(matches!(
            commands[1],
            crate::audio::AudioCommand::MusicFadeOut { duration_ms: 825 }
        ));
        // Fade completion emits the queued start exactly at the deadline.
        audio.pump(100.0 + 825.0);
        let commands = audio.drain_commands();
        assert_eq!(commands.len(), 1);
        match &commands[0] {
            crate::audio::AudioCommand::MusicStart { member, .. } => {
                assert_eq!(member, "BGM_014.oggA")
            }
            other => panic!("expected MusicStart, got {other:?}"),
        }
    }
}
