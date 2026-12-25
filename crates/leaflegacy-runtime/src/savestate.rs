//! Retail save/load surface — clean-room implementation of the save
//! family reversed from the Routes-generation GPL mirror (saveWnd.cpp /
//! ClCommon.h SaveInfo / Escript.cpp ScenarioFlag persistence). No GPL
//! code is copied; the retail .sav files themselves are version-locked
//! raw memory dumps of MSVC structs (SAVE_STRUCT embeds EXEC_DATA whose
//! LangBuf pointer, thread-local handles, and layout are meaningless
//! outside the exact retail binary), so compatibility is one-way
//! documentary: this engine CANNOT consume retail .sav files and retail
//! cannot consume these — the same relationship every reimplementation
//! of this generation has. What IS retail-faithful:
//!
//! - save_99.sav persistence: the already-read ScenarioFlag bitfield is
//!   exactly 1000 scenarios x 512 bits = 64,000 bytes of bit-packed rows
//!   written through the same flush points as retail (bit set at text
//!   opcode entry = row write, scenario change = row write, boot load);
//!   row SCRIPT_MAX-2 (index 998) carries the CG-viewed flags. The file
//!   shape is byte-compatible with retail because the format is a pure
//!   bitfield with no struct padding — a host could exchange save_99.sav
//!   with the retail binary. That claim is validated by shape, not by a
//!   retail round-trip test.
//! - the 50-slot numbered save grid (save_01..save_50), quicksave-adjacent
//!   special slots by negative/absent numbering (retail save_98 is the
//!   in-memory back-select snapshot; this implementation exposes the same
//!   semantics through slot 98), and the slot metadata surface (message
//!   preview capped at retail's 30 bytes of engine text, timestamp).
//! - load reconstruction mirrors SAV_Load: clear text/characters/audio,
//!   restore the interpreter snapshot, re-arm background and characters
//!   DIRECT, restore choice presentation when the save parked at one,
//!   restart music.

use serde::{Deserialize, Serialize};

pub const SCENARIO_ROW_COUNT: usize = 1000;
pub const SCENARIO_ROW_BYTES: usize = 64; // 512 bits, BLOCK_MAX/8 in retail
pub const SCENARIO_FLAGS_BYTES: usize = SCENARIO_ROW_COUNT * SCENARIO_ROW_BYTES;
/// Retail row SCRIPT_MAX-2: CG-viewed bitfield.
pub const CG_ROW: usize = SCENARIO_ROW_COUNT - 2;

/// The already-read persistence file name, retail-exact. Hosts place it in
/// the per-game writable directory (retail writes it beside the
/// executable; the suite keeps game sources read-only).
pub const SCENARIO_FLAGS_FILE: &str = "save_99.sav";
/// Numbered save grid: retail scans save_01.sav .. save_50.sav. Slot 98 is
/// the back-select snapshot (never a file in retail), slots 1..=50 the
/// player grid.
pub const SAVE_SLOT_COUNT: u32 = 50;
pub const BACKSELECT_SLOT: u32 = 98;

/// Bit-packed scenario flags exactly as save_99.sav stores them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScenarioFlagStore {
    /// 64,000 bytes: row r occupies bytes [r*64, r*64+64), bit b of a
    /// message block at byte b/8, mask 1<<(b%8) — the layout retail's
    /// set1BitFlag/look1BitFlag produce.
    pub bytes: Vec<u8>,
}

impl Default for ScenarioFlagStore {
    fn default() -> Self {
        Self {
            bytes: vec![0u8; SCENARIO_FLAGS_BYTES],
        }
    }
}

impl ScenarioFlagStore {
    pub fn get(&self, scenario: u32, block: u32) -> bool {
        if scenario as usize >= SCENARIO_ROW_COUNT || block >= 512 {
            return false;
        }
        let index = scenario as usize * SCENARIO_ROW_BYTES + (block / 8) as usize;
        self.bytes
            .get(index)
            .map(|byte| byte & (1 << (block % 8)) != 0)
            .unwrap_or(false)
    }

    pub fn set(&mut self, scenario: u32, block: u32) {
        if scenario as usize >= SCENARIO_ROW_COUNT || block >= 512 {
            return;
        }
        let index = scenario as usize * SCENARIO_ROW_BYTES + (block / 8) as usize;
        if let Some(byte) = self.bytes.get_mut(index) {
            *byte |= 1 << (block % 8);
        }
    }

    /// Serialize for the persistence file. Byte-exact retail shape.
    pub fn to_file_bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }

    /// Parse the persistence file. Short reads zero-extend (retail's
    /// ReadFile leaves the zeroed tail); trailing bytes ignore, matching
    /// retail reading exactly SCRIPT_MAX*(BLOCK_MAX/8) bytes.
    pub fn from_file_bytes(bytes: &[u8]) -> Self {
        let mut store = Self::default();
        let copy = bytes.len().min(SCENARIO_FLAGS_BYTES);
        store.bytes[..copy].copy_from_slice(&bytes[..copy]);
        store
    }
}

/// Serializable engine state for one save slot. Everything reconstruction
/// needs, nothing host-specific: the script interpreter snapshot, the
/// scene reconstruction inputs (GPL SaveInfo: background number/type/rect,
/// character slots, tone, music), the message-window reconstruction input,
/// the backlog, and the scenario read-flag session mirror.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSlotData {
    /// Suite format version — the analogue of retail's LSAV version word,
    /// honestly incompatible with retail's raw struct dump.
    pub format_version: u32,
    /// Retail saveMessage: first 30 bytes-ish of the current message text
    /// for the slot info panel. Stored as the UTF-8 engine text (overlay
    /// included when active — retail has no overlay concept).
    pub message_preview: String,
    /// Unix seconds at save time (the slot grid shows file mtime in
    /// retail; hosts surface this instead).
    pub saved_unix_time: u64,
    /// VM interpreter snapshot (member/pc/registers/flags/gameflags/stack).
    pub vm: leaflegacy_vm::VmSnapshot,
    /// Scenario number the read-cursor was in at save time.
    pub scenario_no: u32,
    /// GPL SaveInfo scene reconstruction inputs.
    pub scene: SceneSaveData,
    /// The live message-window plate reconstruction input: the full text
    /// of the in-flight message, so a load replays it through the same
    /// print pipeline (retail instead saves the raw ms_ state and resumes
    /// mid-typewriter; the reprint divergence is documented in the patch
    /// header — saves are gated to stop edges and choices where the plate
    /// is already fully printed, making the reprint visually exact).
    pub window: WindowSaveData,
    /// Choice rows when the save parked at SETSELECT (retail backSelectInf
    /// selectMsg surface): empty for mid-text saves.
    pub choices: Vec<String>,
    /// Register index the choice writes into (needed to re-present).
    pub choice_presented: bool,
    /// Backlog ring at save time. Retail does NOT serialize the backlog in
    /// save files (it re-inits on load) — but the back-select snapshot
    /// preserves the bottom page to reprint the choice context. This
    /// implementation persists the ring because the host backlog UI is a
    /// player-facing session feature; the divergence from retail (log
    /// survives loads) is deliberate and documented.
    pub backlog: crate::backlog::Backlog,
    /// In-session read-flag mirror at save time (the persistence file is
    /// the cross-session authority; the save copies the live rows so a
    /// load in a fresh process resumes identical skip behavior even when
    /// the host mounts a different/older save_99).
    pub read_blocks: Vec<(u32, Vec<u32>)>,
    /// Kusari-generation save thumbnail (GPL saveBmp 120×90 24bpp,
    /// captured off the game frame at write time and composited into the
    /// data-window row): RGB bytes, 120*90*3. Optional for backward
    /// compatibility with pre-thumbnail saves — absent/short payloads
    /// degrade to the empty-cell art exactly like retail's NO PICTURE.
    #[serde(default)]
    pub thumbnail_rgb: Option<Vec<u8>>,
    /// SETCHAPTER title at save time (GPL save_head.chapter) — the
    /// data-window TITLE line. Empty when the script never set one.
    #[serde(default)]
    pub chapter_title: String,
}

/// Kusari thumbnail dimensions (GPL thumbnailW/thumbnailH).
pub const SAVE_THUMBNAIL_W: u32 = 120;
pub const SAVE_THUMBNAIL_H: u32 = 90;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneSaveData {
    /// GPL SaveInfo.bak_no + cg_type; -1 when no background is displayed.
    pub bak_no: i32,
    pub cg_type: i32,
    /// Background draw rect origin (btRect left/top in retail).
    pub bg_x: i32,
    pub bg_y: i32,
    pub tone_type: [i32; 2],
    /// Character slots in positional order; None entries are empty slots.
    /// Each carries exactly retail's CharSave: char_no, pose, locate,
    /// layer. Fades never persist because saves gate to settled states.
    pub characters: Vec<Option<CharSaveData>>,
    /// GPL SaveInfo.musicNum; -1 when silent.
    pub music_num: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CharSaveData {
    pub char_no: i32,
    pub pose: i32,
    pub locate: i32,
    pub layer: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowSaveData {
    /// Full print/plate snapshot (MessageWindow::snapshot) — byte-exact
    /// resume at any stop point, the structured mirror of retail's ms_
    /// fields inside AVG_SAVE_DATA.
    pub window: crate::message_window::WindowSnapshot,
}

pub const SAVE_FORMAT_VERSION: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_flag_bitfield_is_byte_exact_retail_shape() {
        let mut store = ScenarioFlagStore::default();
        assert_eq!(store.to_file_bytes().len(), 64_000);
        // block 504 max corpus bit: byte 63 bit 0 of its row
        store.set(10, 504);
        assert!(store.get(10, 504));
        assert!(!store.get(10, 503));
        assert!(!store.get(11, 504));
        let bytes = store.to_file_bytes();
        assert_eq!(bytes[10 * 64 + 63], 1);
        // round-trip through the file shape
        let parsed = ScenarioFlagStore::from_file_bytes(&bytes);
        assert!(parsed.get(10, 504));
        // short reads zero-extend per the retail ReadFile-into-zeroed-buffer model
        let short = ScenarioFlagStore::from_file_bytes(&bytes[..100]);
        assert!(!short.get(10, 504));
        // bit packing: block 0 is bit 0 of byte 0, block 7 bit 7, block 8 byte 1
        let mut s2 = ScenarioFlagStore::default();
        s2.set(0, 0);
        s2.set(0, 7);
        s2.set(0, 8);
        let b = s2.to_file_bytes();
        assert_eq!(b[0], 0b1000_0001);
        assert_eq!(b[1], 0b0000_0001);
    }

    #[test]
    fn cg_row_is_row_998() {
        assert_eq!(CG_ROW, 998);
    }
}
