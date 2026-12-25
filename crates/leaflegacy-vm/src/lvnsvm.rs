// To Heart LVNS3 headless execution core. Implements the retail scene-VM
// semantics reversed from LVNS3.EX (1997 v1.00, sha256
// 8342e05a8457363345f36ef4c5256d4aef80bbd1eeaa7ca8e107fbe55ac8f48e) in the
// 2026-12-24 lane — the interpreter loop FUN_0040ca90 (event block) and
// FUN_004121a0 (message block), whose opcode vocabularies are one unified
// byte family shared across both streams.
//
// Architecture evidence (all retail-binary reversing):
// - SCN members hold exactly two indexed blocks. Block 0 is the event layer,
//   block 1 the message layer. Both are indexed tables (u16 count + u16
//   offsets). The interpreter executes block-0 bytecode linearly from an
//   entry offset; the 'j'/'i' opcodes invoke the message interpreter on a
//   block-1 entry by index, and message streams embed the same control
//   opcode family inline with their glyph data.
// - Boot (FUN_00406490): load script 0, start executing at block-0 entry 1
//   (entry 0 is the single-byte 0x20 init stub in 1969/2985 entries).
// - Script linkage: '(' jumps to script u16(arg0<<8|arg1) at entry arg2;
//   ')' jumps to entry arg0 in the current script; '*' jumps to the
//   calendar-date script (0x30 + DAT_00434e0b + 1) entry 1; '-'/'/'
//   push script-return states and '.'/'0' return-jump through them.
//   Script numbers are hex-formatted in member names (%04x.SCN).
// - Variables: byte array DAT_00434d60 (0x60+ slots used; the corpus reads
//   up to slot 0x5f). 'a'/'b' write/add, '4'/'5' saturating add/sub,
//   'c' bit set/clear, 'V'-'['/'^'/'_' conditional relative skips.
// - Choices: '$' prompts with a message then runs a count-prefixed menu of
//   (message-index, skip-offset) rows; selection skips the event stream
//   forward by the row's offset. '+' is the timed/multi-page variant using
//   the DAT_00434e11 enable slots.
// - Text: the message interpreter prints glyph pairs (bytes < 0x20 are the
//   high byte of a u16 glyph code) through the retail font, emits control
//   flow at b0 (line break), b2 (keywait), b3 (page end). Already-read
//   tracking: op 0x90 marks scene bits; FUN_0040e620 records
//   (script, message-index) pairs in a 2000-entry ring.
//
// Scope honesty: this is the execution-correctness slice. Visual and audio
// opcodes are recorded as semantic compositor operations (LvnsVisualOp)
// with their exact operand values at emission time; the compositor lane
// consumes them. CD-audio (0x80/0x88 family — MCI in retail), the KNJ
// bitmap glyph rendering, save/load native UI (0x94), and the system
// screens are documented but not pixel/behaviorally implemented. Text
// emission matches the extraction rows through the same font-table decode
// the Python extractor validates corpus-wide.

use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{
    LeafpackArchive, extract_leafpack_member, indexed_entry_offset, parse_leafpack,
    parse_scn_container, split_indexed_block,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// LEAFPACK-backed SCN script provider for the LVNS3 family. Member lookup
/// is case-insensitive per the Leaf reference loaders.
#[derive(Debug, Clone)]
pub struct LvnsScriptProvider {
    pub path: PathBuf,
    data: Arc<Vec<u8>>,
    archive: Arc<LeafpackArchive>,
}

impl LvnsScriptProvider {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let data = fs::read(&path)?;
        let archive = parse_leafpack(&data)?;
        Ok(Self {
            path,
            data: Arc::new(data),
            archive: Arc::new(archive),
        })
    }

    pub fn archive(&self) -> &LeafpackArchive {
        &self.archive
    }

    pub fn archive_sha256(&self) -> String {
        sha256_hex(&self.data)
    }

    pub fn extract_member(&self, name: &str) -> Result<Vec<u8>> {
        let entry = self
            .archive
            .find_entry(name)
            .ok_or_else(|| EthornellError::Parse(format!("LEAFPACK member {name:?} not found")))?;
        extract_leafpack_member(&self.data, entry)
    }

    /// Load one script member into its decoded two-block shape. Script
    /// numbers format as `%04x` in member names — uppercase hex per the
    /// retail FUN_00402c70 loader (`%04x.SCN` against the cp932 byte value).
    pub fn load_script(&self, script: u16) -> Result<(String, LvnsScript)> {
        let name = format!("{script:04x}.SCN");
        let payload = self.extract_member(&name)?;
        Self::parse_script_payload(&name, &payload)
    }

    pub fn parse_script_payload(name: &str, payload: &[u8]) -> Result<(String, LvnsScript)> {
        let blocks = parse_scn_container(payload)?;
        if blocks.len() < 2 {
            return Ok((
                name.to_string(),
                LvnsScript {
                    events: Vec::new(),
                    event_block: Vec::new(),
                    messages: Vec::new(),
                    message_block: Vec::new(),
                    placeholder: true,
                },
            ));
        }
        let event_block = blocks[0].plaintext.clone();
        let message_block = blocks[1].plaintext.clone();
        let events = split_indexed_block(&event_block)?;
        let messages = split_indexed_block(&message_block)?;
        Ok((
            name.to_string(),
            LvnsScript {
                events,
                event_block,
                messages,
                message_block,
                placeholder: false,
            },
        ))
    }
}

#[derive(Debug, Clone)]
pub struct LvnsScript {
    /// Event-block entries (block 0). Execution indexes into the raw block
    /// by the u16 offset table, so `event_block` is the execution image.
    pub events: Vec<Vec<u8>>,
    pub event_block: Vec<u8>,
    /// Message-block entries (block 1).
    pub messages: Vec<Vec<u8>>,
    pub message_block: Vec<u8>,
    pub placeholder: bool,
}

/// One emitted display-text piece — the print-machine evidence for one
/// text-printing run of the message interpreter. `text` is decoded through
/// the renewal glyph table identically to the extraction pipeline, with
/// markup tokens ({br}/{keywait}/{page}/name tokens) normalized the same
/// way so rows can be diffed byte-exact against extract_toheart output.
#[derive(Debug, Clone, Serialize)]
pub struct LvnsTextLine {
    pub script: u16,
    /// Event-stream byte offset of the opcode that invoked the message.
    pub event_offset: usize,
    /// Message index in the block-1 table.
    pub message_index: usize,
    /// Decoded visible text (glyphs + name tokens substituted).
    pub text: String,
    /// Extraction-shape source text with control tokens.
    pub source: String,
    /// sha256 of the raw message bytes — the extraction-row join key.
    pub raw_sha256: String,
    /// Whether the message decode ended clean at 0xAF.
    pub end_clean: bool,
    /// Keywait/page breaks encountered during the print.
    pub keywaits: u32,
    pub pages: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct LvnsChoicePresentation {
    pub script: u16,
    pub event_offset: usize,
    /// The prompt message index.
    pub prompt_message: usize,
    /// Resolved row texts.
    pub rows: Vec<String>,
    pub row_message_indices: Vec<usize>,
    pub selected: usize,
    /// Timed variant ('+'): rows are the DAT_00434e11-enabled slots.
    pub timed: bool,
}

/// One semantic visual/audio operation emitted by the interpreter — the
/// contract between execution and the compositor lane. Operand values are
// resolved at emission time exactly as retail passes them to its native
// layer.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op")]
pub enum LvnsVisualOp {
    /// '<' (0x3c) scene load — the FUN_00405930 machine. arg is the scene/
    /// event-CG selector (0/0xfe/0xfd/0xfc/0xfb specials, else scene id).
    SceneLoad { scene: u8 },
    /// '=' (0x3d) scene display mode — FUN_00405c40.
    SceneDisplayMode { mode: u8 },
    /// '>' (0x3e) — FUN_00405db0, scene layer commit.
    SceneCommit,
    /// '?' (0x3f) screen clear/wipe to color param — FUN_00405dd0.
    ScreenWipe { param: u8 },
    /// '@' (0x40) transition/effect dispatch — FUN_00408ee0. 21+ sub-cases
    /// (wipes, fades, shakes) selected by effect id.
    Transition { effect: u8 },
    /// 'A' (0x41) background load H%02x.LF2 — FUN_0040ff70.
    BackgroundLoad { background: u8 },
    /// 'B' (0x42) visual load V%02x.LF2 — FUN_00410090.
    VisualLoad { visual: u8 },
    /// 'C' (0x43) portrait/sprite write — FUN_00421560(slot, portrait id).
    Portrait { slot: u8, portrait: u16 },
    /// 'D' (0x44) sprite position/move dispatch (sub-op, param).
    SpritePosition { subop: u8, param: u8 },
    /// 'E' (0x45) — FUN_0041a180, sprite-layer effect.
    SpriteEffect { param: u8 },
    /// 'F'/'H' (0x46/0x48) — FUN_00406160 music control (param, flag).
    MusicControl { param: u8, flag: bool },
    /// 'J' (0x4a) — FUN_00415f70 voice/se param.
    SoundControl { param: u8 },
    /// 'K' (0x4b) — DAT_00434e29 write (voice/se pending selector).
    SoundSelector { param: u8 },
    /// '2'/'3' (0x32/0x33) — FUN_00404650/FUN_004042f0 audio-family ops.
    AudioOp { opcode: u8, param: u8 },
    /// 'p'..'|' (0x70-0x7c) — music/se/voice playback control family.
    PlaybackControl { opcode: u8, param: u8 },
    /// '}' (0x7d) — FUN_004218c0(param) — animation layer control.
    AnimationControl { param: u8 },
    /// 0x80/0x88 CD-audio track play — MCI in retail. `variant` selects the
    /// with/without-lead-in form.
    CdAudioPlay { track: u8, variant: u8 },
    /// 0x81/0x82/0x85/0x86 CD-audio control (stop/pause/resume family).
    CdAudioControl { opcode: u8 },
    /// 0x87 CD track pending write (DAT_00434dec).
    CdAudioPending { track: u8 },
    /// 'G' (0x47) — DAT_00434dee write.
    GStateWrite { param: u8 },
    /// 'I' (0x49) — FUN_0041c180(a,b) two-param visual op.
    VisualPair { a: u8, b: u8 },
    /// 'k' (0x6b) — FUN_00418bb0 visual-layer clear/reset.
    VisualReset,
    /// 0x92 — FUN_00408280(param) effect.
    EffectParam { param: u8 },
    /// 0x97/0x98/0x99/0x9a — overlay/eventCG family.
    EventCgOp { opcode: u8, param: u8 },
    /// 0xa0-0xa8 — the FUN_00401xxx text-window/system family.
    WindowOp { opcode: u8, a: u8, b: u8 },
    /// 'y'/'z'/'{' (0x79/0x7a/0x7b) — fade family.
    FadeOp { opcode: u8, param: u8 },
    /// 0x95 — DAT_00436f86=0 movie/video (param 0 = FUN_0041e4f0 else
    /// FUN_0041f160).
    MovieOp { param: u8 },
    /// The 0x94 save/load native-screen invocation. Recorded, not executed.
    SaveLoadScreen,
    /// '#' (0x23) timed wait consumed in virtual frames — FUN_00403fa0.
    TimedWait { frames: u8 },
    /// Message-embedded wait b7.
    MessageWait { frames: u8 },
    /// '%'/'&'/0x91 — system ops recorded as stubs.
    SystemOp { opcode: u8, note: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct LvnsBootReport {
    pub outcome: String,
    pub detail: String,
    pub archive_sha256: String,
    pub boot_script: u16,
    pub event_steps: u64,
    pub message_steps: u64,
    pub text_lines: usize,
    pub choices: usize,
    pub script_loads: u32,
    pub lines: Vec<LvnsTextLine>,
    pub choice_log: Vec<LvnsChoicePresentation>,
    pub visual_ops: Vec<LvnsVisualOp>,
    pub opcode_counts: BTreeMap<String, u64>,
    pub unknown_opcodes: Vec<u8>,
    pub scripts_visited: Vec<u16>,
    pub parse_failures: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LvnsVmConfig {
    pub max_event_steps: u64,
    pub max_message_steps: u64,
    /// Choice rows auto-select this index (clamped into range).
    pub choice_index: usize,
    /// Cap on recorded evidence rows.
    pub evidence_line_cap: usize,
    /// Maximum event-call recursion depth (the 0x22 form is recursive in
    /// retail; we mirror it with an explicit depth guard).
    pub max_call_depth: usize,
    /// Script to boot (retail cold boot = 0).
    pub boot_script: u16,
    /// Entry to boot at (retail cold boot = 1).
    pub boot_entry: usize,
}

impl Default for LvnsVmConfig {
    fn default() -> Self {
        Self {
            max_event_steps: 2_000_000,
            max_message_steps: 20_000_000,
            choice_index: 0,
            evidence_line_cap: 8_000,
            max_call_depth: 256,
            boot_script: 0,
            boot_entry: 1,
        }
    }
}

/// The font-table decoder: the renewal toheart-thfont.tbl glyph table —
/// 1997 and renewal scripts share the glyph-table semantics per the probe
/// (7,970 rows end-clean on both editions). Rows are concatenated big-endian
/// EUC-JP two-byte codes.
pub struct LvnsFontTable {
    pub glyphs: Vec<String>,
}

impl LvnsFontTable {
    /// Parse the tbl format: concatenated EUC-JP two-byte glyph codes.
    /// Mirrors tools/leaflegacy_text.load_toheart_font_table.
    pub fn from_bytes(raw: &[u8]) -> Self {
        let mut raw = raw;
        while let Some((&last, rest)) = raw.split_last() {
            if last == b'\r' || last == b'\n' {
                raw = rest;
            } else {
                break;
            }
        }
        let usable = if raw.len() % 2 == 1 {
            &raw[..raw.len() - 1]
        } else {
            raw
        };
        let mut glyphs = Vec::with_capacity(usable.len() / 2);
        for pair in usable.chunks_exact(2) {
            glyphs.push(eucjp_decode_pair(pair[0], pair[1]));
        }
        Self { glyphs }
    }

    pub fn glyph(&self, code: u16) -> Option<&str> {
        if code == 0x1fff {
            return Some("");
        }
        self.glyphs.get(code as usize).map(|s| s.as_str())
    }
}

/// Decode one EUC-JP two-byte row. encoding_rs does not ship EUC-JP, so
/// convert through JIS X 0208 kuten to shift-jis and decode with the
/// encoding_rs SHIFT_JIS table. EUC-JP rows in the font table are plane-1
/// two-byte codes (0xa1-0xfe x 0xa1-0xfe).
fn eucjp_decode_pair(first: u8, second: u8) -> String {
    if !(0xa1..=0xfe).contains(&first) || !(0xa1..=0xfe).contains(&second) {
        // ASCII-range single or invalid row: keep ASCII, replacement else.
        if first < 0x80 {
            return (first as char).to_string();
        }
        return "\u{fffd}".to_string();
    }
    // EUC-JP plane-1 rows are JIS X 0208 bytes + 0x80: jis = euc - 0x80
    // (0x21..0x7e). The conversion formulas operate on those JIS byte
    // values directly.
    let row = first - 0x80;
    let cell = second - 0x80;
    let (s1, s2) = jis_to_shiftjis(row, cell);
    let pair = [s1, s2];
    let (decoded, _, _) = encoding_rs::SHIFT_JIS.decode(&pair);
    let text = decoded.into_owned();
    // Vendor-mapping corrections: the Python euc_jp codec decodes strict
    // JIS X 0208, while the WHATWG shift-jis table (encoding_rs) uses the
    // Microsoft vendor variants at a handful of positions. The extraction
    // pipeline is the byte-exact oracle, so mirror its strict mappings:
    //   a1c1 row01cell33: U+301C WAVE DASH (vendor U+FF5E)
    //   a1dd row01cell61: U+2212 MINUS SIGN (vendor U+FF0D)
    //   a1e1 row01cell65: U+2016 DOUBLE VERTICAL LINE (vendor U+2225)
    //   a1e2 row01cell66: U+2015 HORIZONTAL BAR — sjis gives U+2014/2015
    //     identically at this position in practice; left unmapped.
    if first == 0xa1 && second == 0xc1 && text == "\u{ff5e}" {
        return "\u{301c}".to_string();
    }
    if first == 0xa1 && second == 0xdd && text == "\u{ff0d}" {
        return "\u{2212}".to_string();
    }
    if first == 0xa1 && second == 0xe1 && text == "\u{2225}" {
        return "\u{2016}".to_string();
    }
    text
}

/// JIS X 0208 byte pair (0x21-0x7e each) to shift-jis — the standard
/// conversion: lead = (row+1)/2 + 0x70 for rows through 0x5e, + 0xb0
/// above; odd rows trail = cell+0x1f (plus one past the 0x60 gap), even
/// rows trail = cell+0x7e. Verified: 「 (euc a1d6) -> sjis 8175.
fn jis_to_shiftjis(row: u8, cell: u8) -> (u8, u8) {
    let mut c1 = (row + 1) / 2;
    if row <= 0x5e {
        c1 += 0x70;
    } else {
        c1 += 0xb0;
    }
    let c2 = if row % 2 == 1 {
        cell + 0x1f + if cell >= 0x60 { 1 } else { 0 }
    } else {
        cell + 0x7e
    };
    (c1, c2)
}

/// The headless LVNS3 scene VM.
pub struct LvnsVm {
    provider: LvnsScriptProvider,
    config: LvnsVmConfig,
    font: LvnsFontTable,

    // Current script state.
    script: u16,
    document: LvnsScript,
    /// Byte offset into the event block — DAT_00434d3e mirror.
    pc: usize,

    // Variable space: DAT_00434d60 byte array.
    vars: [u8; 256],
    /// DAT_00434e0b calendar-date selector (the '*' script-jump input).
    calendar_date: u8,
    /// DAT_00434e10 timed-choice result slot.
    timed_choice_result: u8,
    /// DAT_00434e11 enable slots for the '+' timed multi-choice (12 slots).
    choice_enable: [u8; 12],
    /// DAT_00434e1d per-slot row-multiplier bytes for '+'.
    choice_rowmul: [u8; 12],

    // Script-return state pushes.
    push1: (u8, u8, u8),
    push2: (u8, u8, u8),

    // Input/system state mirrors.
    flag_bdfc: u8,
    end_flag: u8,
    sound_selector: u8,
    g_state: u8,
    cd_pending: u8,
    cd_track: u8,
    layer_state: [u8; 4],
    /// The (script, message-index) already-read ring — FUN_0040e620.
    read_log: Vec<(u16, u16)>,
    /// 0x90 read-scene bitfield — 0x200 bytes per retail bounds check.
    scene_bits: [u8; 0x200],
    /// 0x96 already-read counting bitfield (DAT_00434de2, 80 bits).
    count_bits: [u8; 16],
    count_result: u8,

    // Message-interpreter persistent state (DAT_00434e32-3a family).
    text_x: u16,
    text_y: u16,
    text_color_a: u16,
    text_color_b: u16,
    resume_state: Option<(usize, u16, u16, u16, u16)>,
    message_speed: u8,
    skip_mode: bool,
    positioned_message: Option<(u8, u8, u8)>,
    positioned_message2: Option<(u8, u8, u8)>,

    // Execution accounting.
    event_steps: u64,
    message_steps: u64,
    finished: bool,
    outcome: Option<String>,
    detail: String,
    lines: Vec<LvnsTextLine>,
    choice_log: Vec<LvnsChoicePresentation>,
    pending_choice: Option<(LvnsChoicePresentation, ChoiceContinuation)>,
    visual_ops: Vec<LvnsVisualOp>,
    opcode_counts: BTreeMap<String, u64>,
    unknown_opcodes: Vec<u8>,
    scripts_visited: Vec<u16>,
    script_loads: u32,
    parse_failures: Vec<String>,
    wait_frames: u32,
    rng_state: u32,
}

/// Where execution resumes after a choice selection.
#[derive(Debug, Clone)]
struct ChoiceContinuation {
    row_offsets: Vec<usize>,
}

impl LvnsVm {
    /// Boot the scene VM on a script at an entry index, mirroring
    /// FUN_00406490's cold-boot path: load script, set pc = entry offset.
    pub fn new(
        provider: LvnsScriptProvider,
        font: LvnsFontTable,
        config: LvnsVmConfig,
    ) -> Result<Self> {
        let (name, document) = provider.load_script(config.boot_script)?;
        let _ = name;
        let mut vm = Self {
            provider,
            config: config.clone(),
            font,
            script: config.boot_script,
            document,
            pc: 0,
            vars: [0; 256],
            calendar_date: 0,
            timed_choice_result: 0,
            choice_enable: [0; 12],
            choice_rowmul: [0; 12],
            push1: (0, 0, 0),
            push2: (0, 0, 0),
            flag_bdfc: 0,
            end_flag: 0,
            sound_selector: 0,
            g_state: 0,
            cd_pending: 0,
            cd_track: 0xff,
            layer_state: [0xff; 4],
            read_log: Vec::new(),
            scene_bits: [0; 0x200],
            count_bits: [0; 16],
            count_result: 0,
            text_x: 0x10,
            text_y: 10,
            text_color_a: 0xe5,
            text_color_b: 0xe4,
            resume_state: None,
            message_speed: 0,
            skip_mode: false,
            positioned_message: None,
            positioned_message2: None,
            event_steps: 0,
            message_steps: 0,
            finished: false,
            outcome: None,
            detail: String::new(),
            lines: Vec::new(),
            choice_log: Vec::new(),
            pending_choice: None,
            visual_ops: Vec::new(),
            opcode_counts: BTreeMap::new(),
            unknown_opcodes: Vec::new(),
            scripts_visited: vec![config.boot_script],
            script_loads: 1,
            parse_failures: Vec::new(),
            wait_frames: 0,
            rng_state: 0,
        };
        if vm.document.placeholder {
            vm.finish(
                "placeholder-script",
                "boot script is a two-byte system placeholder",
            );
            return Ok(vm);
        }
        vm.jump_to_entry(config.boot_entry)?;
        Ok(vm)
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn outcome(&self) -> Option<&str> {
        self.outcome.as_deref()
    }

    pub fn has_pending_choice(&self) -> bool {
        self.pending_choice.is_some()
    }

    pub fn lines(&self) -> &[LvnsTextLine] {
        &self.lines
    }

    fn finish(&mut self, outcome: &str, detail: &str) {
        self.finished = true;
        self.outcome = Some(outcome.to_string());
        self.detail = detail.to_string();
    }

    fn count_opcode(&mut self, key: &str) {
        *self.opcode_counts.entry(key.to_string()).or_insert(0) += 1;
    }

    fn visual_op(&mut self, op: LvnsVisualOp) {
        if self.visual_ops.len() < self.config.evidence_line_cap {
            self.visual_ops.push(op);
        }
    }

    /// Set the execution pointer to the start of event entry `entry`.
    fn jump_to_entry(&mut self, entry: usize) -> Result<()> {
        match indexed_entry_offset(&self.document.event_block, entry) {
            Some(offset) => {
                self.pc = offset;
                Ok(())
            }
            None => parse_error(format!(
                "event entry {entry} outside table of script {:04x}",
                self.script
            )),
        }
    }

    /// Load a different script and set the pc to an entry — the '(' / '*' /
    /// '.' / '0' script-jump machinery: FUN_00402c70 reloads blocks only
    /// when the script number changes.
    fn jump_to_script(&mut self, script: u16, entry: usize) -> Result<()> {
        if script != self.script {
            let (_, document) = self.provider.load_script(script)?;
            if document.placeholder {
                self.finish(
                    "placeholder-script",
                    &format!("jumped into placeholder script {script:04x}"),
                );
                return Ok(());
            }
            self.document = document;
            self.script = script;
            self.script_loads += 1;
            if !self.scripts_visited.contains(&script) {
                self.scripts_visited.push(script);
            }
        }
        self.jump_to_entry(entry)
    }

    /// The retail RNG — FUN_00403860 shape (MSVC-runtime LCG).
    fn rng_next(&mut self) -> u32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(214013)
            .wrapping_add(2531011);
        (self.rng_state >> 16) & 0x7fff
    }

    /// Record one (script, message) pair in the already-read ring —
    /// FUN_0040e620. Duplicate consecutive pairs suppressed, capacity 2000
    /// with the retail wraparound compaction.
    fn mark_read(&mut self, message_index: u16) {
        if let Some(&(s, m)) = self.read_log.last() {
            if s == self.script && m == message_index {
                return;
            }
        }
        if self.read_log.len() >= 2000 {
            let tail = self.read_log.split_off(1000);
            self.read_log = tail;
        }
        self.read_log.push((self.script, message_index));
    }

    /// Answer the pending choice, resuming execution at the row's skip
    /// target — the retail FUN_00410330/010490 return path.
    pub fn select_choice(&mut self, index: usize) {
        if let Some((mut choice, continuation)) = self.pending_choice.take() {
            let selected = if choice.rows.is_empty() {
                0
            } else {
                index.min(choice.rows.len() - 1)
            };
            choice.selected = selected;
            let target = continuation
                .row_offsets
                .get(selected)
                .copied()
                .unwrap_or(self.pc);
            self.pc = target;
            self.choice_log.push(choice);
        }
    }

    /// Execute one event-interpreter step. Returns Ok(true) while execution
    /// can continue, Ok(false) when stopped (finished, parked at a choice).
    pub fn step(&mut self) -> Result<bool> {
        if self.finished {
            return Ok(false);
        }
        if self.pending_choice.is_some() {
            return Ok(false);
        }
        if self.event_steps >= self.config.max_event_steps {
            self.finish("instruction-limit", "event-step budget exhausted");
            return Ok(false);
        }
        if self.wait_frames > 0 {
            self.wait_frames -= 1;
            return Ok(true);
        }
        if self.pc >= self.document.event_block.len() {
            self.finish(
                "stream-end",
                "event pc ran off the end of the block (missing ff terminator)",
            );
            return Ok(false);
        }
        let base = self.pc;
        let opcode = self.document.event_block[self.pc];
        self.event_steps += 1;
        self.count_opcode(&format!("ev:{opcode:02x}"));
        self.pc += 1;

        macro_rules! arg8 {
            () => {{
                let v = *self.document.event_block.get(self.pc).unwrap_or(&0);
                self.pc += 1;
                v
            }};
        }
        macro_rules! skip {
            ($n:expr) => {
                self.pc = (self.pc + $n).min(self.document.event_block.len())
            };
        }

        match opcode {
            0x20 => {
                // ' ' — end of the current execution pass.
                self.finish(
                    "event-end",
                    "0x20 end-of-pass at the root execution level",
                );
                return Ok(false);
            }
            0xff => {
                self.finish("terminator", "0xff terminator entry reached");
                return Ok(false);
            }
            0x21 => {
                // '!' — system sub-op family (FUN_00401d30).
                let sub = arg8!();
                match sub {
                    0 => {
                        self.end_flag = 1;
                        self.finish("system-end", "'!' sub-op 0 end-flag write");
                        return Ok(false);
                    }
                    1 | 2 => {
                        let msg = arg8!();
                        let x = arg8!();
                        let y = arg8!();
                        self.run_message_positioned(msg as usize, Some((x, y)), base)?;
                    }
                    3 => {
                        self.visual_op(LvnsVisualOp::SystemOp {
                            opcode: 0x21,
                            note: "sub-op 3 FUN_00402ba0".to_string(),
                        });
                    }
                    8 => {
                        self.visual_op(LvnsVisualOp::SystemOp {
                            opcode: 0x21,
                            note: "sub-op 8 nested".to_string(),
                        });
                    }
                    other => {
                        self.visual_op(LvnsVisualOp::SystemOp {
                            opcode: 0x21,
                            note: format!("unknown sub-op {other}"),
                        });
                    }
                }
            }
            0x22 => {
                // '"' — call event entry arg within the current script.
                let entry = arg8!() as usize;
                let return_pc = self.pc;
                self.run_event_entry(entry, return_pc, 0)?;
                if self.pending_choice.is_some() || self.finished {
                    return Ok(false);
                }
            }
            0x23 => {
                // '#' — sleep arg frames.
                let frames = arg8!();
                self.visual_op(LvnsVisualOp::TimedWait { frames });
                self.wait_frames = frames as u32;
            }
            0x24 => {
                self.parse_choice_dollar(base)?;
                if self.pending_choice.is_some() {
                    return Ok(false);
                }
            }
            0x25 => {
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode: 0x25,
                    note: "FUN_00404040".to_string(),
                });
            }
            0x26 => {
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode: 0x26,
                    note: "FUN_0040fce0".to_string(),
                });
            }
            0x27 => {
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode: 0x27,
                    note: "save-state restore FUN_0040fd10(1)".to_string(),
                });
            }
            0x28 => {
                // '(' — jump to script u16(arg0<<8 | arg1) at entry arg2.
                let hi = arg8!();
                let lo = arg8!();
                let entry = arg8!() as usize;
                let script = ((hi as u16) << 8) | lo as u16;
                self.jump_to_script(script, entry)?;
            }
            0x29 => {
                let entry = arg8!() as usize;
                self.jump_to_entry(entry)?;
            }
            0x2a => {
                // '*' — calendar-date jump: script 0x30 + date + 1, entry 1.
                let script = 0x30u16 + self.calendar_date as u16 + 1;
                self.jump_to_script(script, 1)?;
            }
            0x2b => {
                self.parse_choice_plus(base)?;
                if self.pending_choice.is_some() {
                    return Ok(false);
                }
            }
            0x2c => {
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode: 0x2c,
                    note: "FUN_00410610".to_string(),
                });
            }
            0x2d => {
                // '-' — push return state 1: script hi/lo + entry.
                self.push1 = (arg8!(), arg8!(), arg8!());
                // retail consumes 4 bytes total (opcode + 3 operands), the
                // state machine re-points puVar16 one further — mirror: no
                // additional byte.
            }
            0x2e => {
                // '.' — return-jump through push state 1.
                let (hi, lo, entry) = self.push1;
                let script = ((hi as u16) << 8) | lo as u16;
                self.jump_to_script(script, entry as usize)?;
            }
            0x2f => {
                self.push2 = (arg8!(), arg8!(), arg8!());
            }
            0x30 => {
                let (hi, lo, entry) = self.push2;
                let script = ((hi as u16) << 8) | lo as u16;
                self.jump_to_script(script, entry as usize)?;
            }
            0x31 => {
                self.flag_bdfc = 1;
            }
            0x32 | 0x33 => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::AudioOp { opcode, param });
            }
            0x34 => {
                let a = arg8!() as usize;
                let b = arg8!();
                self.vars[a] = self.vars[a].saturating_add(b);
            }
            0x35 => {
                let a = arg8!() as usize;
                let b = arg8!();
                self.vars[a] = self.vars[a].saturating_sub(b);
            }
            0x3c => {
                let scene = arg8!();
                self.visual_op(LvnsVisualOp::SceneLoad { scene });
            }
            0x3d => {
                let mode = arg8!();
                self.visual_op(LvnsVisualOp::SceneDisplayMode { mode });
            }
            0x3e => {
                self.visual_op(LvnsVisualOp::SceneCommit);
            }
            0x3f => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::ScreenWipe { param });
            }
            0x40 => {
                let effect = arg8!();
                self.visual_op(LvnsVisualOp::Transition { effect });
            }
            0x41 => {
                let background = arg8!();
                self.visual_op(LvnsVisualOp::BackgroundLoad { background });
            }
            0x42 => {
                let visual = arg8!();
                self.visual_op(LvnsVisualOp::VisualLoad { visual });
            }
            0x43 => {
                // 'C' — slot then u16 hi/lo portrait id (3 operands).
                let slot = arg8!();
                let hi = arg8!();
                let lo = arg8!();
                let portrait = ((hi as u16) << 8) | lo as u16;
                self.visual_op(LvnsVisualOp::Portrait { slot, portrait });
            }
            0x44 => {
                let subop = arg8!();
                let param = arg8!();
                self.visual_op(LvnsVisualOp::SpritePosition { subop, param });
            }
            0x45 => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::SpriteEffect { param });
            }
            0x46 => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::MusicControl { param, flag: true });
            }
            0x47 => {
                let param = arg8!();
                self.g_state = param;
                self.visual_op(LvnsVisualOp::GStateWrite { param });
            }
            0x48 => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::MusicControl {
                    param,
                    flag: false,
                });
            }
            0x49 => {
                let a = arg8!();
                let b = arg8!();
                self.visual_op(LvnsVisualOp::VisualPair { a, b });
            }
            0x4a => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::SoundControl { param });
            }
            0x4b => {
                let param = arg8!();
                self.sound_selector = param;
                self.visual_op(LvnsVisualOp::SoundSelector { param });
            }
            0x55 => {
                // 'U' — unconditional relative skip: target = pc + jump
                // where pc is past the jump byte (retail arithmetic:
                // (op+1) + jump + 1 = op+2+jump).
                let jump = arg8!() as i8;
                let target = self.pc as isize + jump as isize;
                self.pc = target.clamp(0, self.document.event_block.len() as isize) as usize;
            }
            0x56..=0x5b => {
                // 'V'-'[' — conditional compares + relative skip.
                let var = arg8!() as usize;
                let value = arg8!();
                let jump = arg8!() as i8;
                let current = self.vars[var];
                let jump_taken = match opcode {
                    0x56 => current == value, // 'V'
                    0x57 => current != value, // 'W'
                    0x58 => value < current,  // 'X' — jump if var > value
                    0x59 => current < value,  // 'Y'
                    0x5a => value <= current, // 'Z' — jump if var >= value
                    0x5b => current <= value, // '['
                    _ => unreachable!(),
                };
                if jump_taken {
                    let target = self.pc as isize + jump as isize;
                    self.pc =
                        target.clamp(0, self.document.event_block.len() as isize) as usize;
                }
            }
            0x5c | 0x5d => {
                // '\' / ']' — skip if FUN_00410240 true/false. That helper's
                // input state is not yet reversed; the documented neutral
                // outcome is condition-false.
                let jump = arg8!() as i8;
                let cond_result = false;
                let jump_taken = if opcode == 0x5c {
                    cond_result
                } else {
                    !cond_result
                };
                if jump_taken {
                    let target = self.pc as isize + jump as isize;
                    self.pc =
                        target.clamp(0, self.document.event_block.len() as isize) as usize;
                }
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode,
                    note: "FUN_00410240 test — neutral-false assumption".to_string(),
                });
            }
            0x5e | 0x5f => {
                // '^'/'_' — bit test in vars: jump if bit set/clear.
                let var = arg8!() as usize;
                let bit = arg8!();
                let jump = arg8!() as i8;
                let set = (self.vars[var] & (1u8 << (bit & 7))) != 0;
                let jump_taken = if opcode == 0x5e { set } else { !set };
                if jump_taken {
                    let target = self.pc as isize + jump as isize;
                    self.pc =
                        target.clamp(0, self.document.event_block.len() as isize) as usize;
                }
            }
            0x60 => {
                // '`' — skip if input bit 0x20 set. No live input headless.
                let jump = arg8!() as i8;
                let _ = jump;
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode: 0x60,
                    note: "input-bit test — no live input headless".to_string(),
                });
            }
            0x61 => {
                let a = arg8!() as usize;
                let b = arg8!();
                self.vars[a] = b;
            }
            0x62 => {
                let a = arg8!() as usize;
                let b = arg8!();
                self.vars[a] = self.vars[a].wrapping_add(b);
            }
            0x63 => {
                // 'c' — bit set/clear: var[a] bit b, set if c != 0.
                let a = arg8!() as usize;
                let bit = arg8!();
                let value = arg8!();
                if value == 0 {
                    self.vars[a] &= !(1u8 << (bit & 7));
                } else {
                    self.vars[a] |= 1u8 << (bit & 7);
                }
            }
            0x69 | 0x6a => {
                // 'i'/'j' — display message arg.
                let message = arg8!() as usize;
                if opcode == 0x6a {
                    self.visual_op(LvnsVisualOp::VisualReset);
                }
                self.run_message(message, base)?;
            }
            0x6b => {
                self.visual_op(LvnsVisualOp::VisualReset);
            }
            0x6c => {
                skip!(1);
            }
            0x70..=0x7c => {
                let has_arg = matches!(opcode, 0x72 | 0x73 | 0x77 | 0x78 | 0x7b | 0x7c);
                let param = if has_arg { arg8!() } else { 0 };
                self.visual_op(LvnsVisualOp::PlaybackControl { opcode, param });
            }
            0x7d => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::AnimationControl { param });
            }
            0x80 | 0x88 => {
                let track = arg8!();
                self.cd_track = track;
                self.visual_op(LvnsVisualOp::CdAudioPlay {
                    track,
                    variant: if opcode == 0x80 { 1 } else { 0 },
                });
            }
            0x81 | 0x82 | 0x85 | 0x86 => {
                self.visual_op(LvnsVisualOp::CdAudioControl { opcode });
            }
            0x83 | 0x84 => {
                skip!(1);
            }
            0x87 => {
                let track = arg8!();
                self.cd_pending = track;
                self.visual_op(LvnsVisualOp::CdAudioPending { track });
            }
            0x90 => {
                // Read-scene bitfield mark: u16 bit index (hi,lo).
                let hi = arg8!();
                let lo = arg8!();
                let bit_index = (((hi as u16) << 8) | lo as u16) as usize;
                let byte_index = bit_index / 8;
                if byte_index < 0x200 {
                    self.scene_bits[byte_index] |= 1u8 << (bit_index % 8);
                }
            }
            0x91 => {
                self.visual_op(LvnsVisualOp::SystemOp {
                    opcode: 0x91,
                    note: "FUN_00408270".to_string(),
                });
            }
            0x92 => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::EffectParam { param });
            }
            0x93 => {
                // Random: var[a] = (rand16 * b) >> 8.
                let a = arg8!() as usize;
                let b = arg8!();
                let rand = self.rng_next() & 0xffff;
                self.vars[a] = ((rand * b as u32) >> 8) as u8;
            }
            0x94 => {
                self.visual_op(LvnsVisualOp::SaveLoadScreen);
            }
            0x95 => {
                let param = arg8!();
                self.visual_op(LvnsVisualOp::MovieOp { param });
            }
            0x96 => {
                // Already-read bit counting.
                let bit = arg8!() as usize;
                let before = self.count_set_bits();
                if bit < 0x50 {
                    self.count_bits[bit >> 3] |= 1u8 << (bit & 7);
                }
                let after = self.count_set_bits();
                self.count_result = if after == 0x11 && before == 0x10 {
                    1
                } else {
                    0
                };
            }
            0x97..=0x9a => {
                let param = if opcode == 0x9a { arg8!() } else { 0 };
                self.visual_op(LvnsVisualOp::EventCgOp { opcode, param });
            }
            0xa0 => {
                let a = arg8!();
                self.visual_op(LvnsVisualOp::WindowOp { opcode, a, b: 0 });
            }
            0xa1 | 0xa3 | 0xa6 | 0xa8 => {
                self.visual_op(LvnsVisualOp::WindowOp {
                    opcode,
                    a: 0,
                    b: 0,
                });
            }
            0xa2 | 0xa7 => {
                let a = arg8!();
                let b = arg8!();
                self.visual_op(LvnsVisualOp::WindowOp { opcode, a, b });
            }
            0xa4 | 0xa5 => {
                skip!(1);
                self.visual_op(LvnsVisualOp::WindowOp {
                    opcode,
                    a: 0,
                    b: 0,
                });
            }
            other => {
                if !self.unknown_opcodes.contains(&other) {
                    self.unknown_opcodes.push(other);
                }
                self.finish(
                    "unknown-opcode",
                    &format!(
                        "event opcode {other:02x} at script {:04x} offset {}",
                        self.script, base
                    ),
                );
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn count_set_bits(&self) -> usize {
        let mut count = 0;
        for bit in 0..0x50usize {
            if (self.count_bits[bit >> 3] & (1u8 << (bit & 7))) != 0 {
                count += 1;
            }
        }
        count
    }

    /// Execute one event entry inline (the 0x22 recursive-call form).
    /// Retail recursion re-enters FUN_0040ca90 pointed at the callee; the
    /// callee's 0x20 ends the inner activation and the outer resumes after
    /// the 0x22 operand. Depth-guarded mirror.
    fn run_event_entry(&mut self, entry: usize, return_pc: usize, depth: usize) -> Result<()> {
        if depth >= self.config.max_call_depth {
            self.finish("call-depth", "event-call depth budget exhausted");
            return Ok(());
        }
        let entry_offset = match indexed_entry_offset(&self.document.event_block, entry) {
            Some(offset) => offset,
            None => {
                return parse_error(format!(
                    "event call to missing entry {entry} in script {:04x}",
                    self.script
                ))
            }
        };
        self.pc = entry_offset;
        let mut steps = 0u32;
        loop {
            if self.pc >= self.document.event_block.len() || steps > 100_000 {
                break;
            }
            if self.document.event_block[self.pc] == 0x20 {
                // Callee end-of-pass: consume nothing, end the activation.
                break;
            }
            let was_finished = self.finished;
            self.step_inline_callee()?;
            if self.finished && !was_finished {
                return Ok(());
            }
            if self.pending_choice.is_some() {
                return Ok(());
            }
            steps += 1;
        }
        self.pc = return_pc;
        Ok(())
    }

    /// One step inside a callee activation: identical to step() except the
    /// 0x20 end-of-pass does not finish the boot.
    fn step_inline_callee(&mut self) -> Result<()> {
        if self.document.event_block[self.pc] == 0x20 {
            return Ok(());
        }
        let steps_before = self.event_steps;
        self.step()?;
        if self.outcome.as_deref() == Some("event-end") && self.event_steps > steps_before {
            self.finished = false;
            self.outcome = None;
            self.detail.clear();
        }
        Ok(())
    }

    /// Parse the '$' choice form.
    fn parse_choice_dollar(&mut self, base: usize) -> Result<()> {
        let prompt = *self.document.event_block.get(self.pc).unwrap_or(&0) as usize;
        let count = (*self.document.event_block.get(self.pc + 1).unwrap_or(&0)).min(0xc) as usize;
        self.pc += 2;
        let mut row_messages = Vec::new();
        let mut row_skips = Vec::new();
        for _ in 0..count {
            let msg = *self.document.event_block.get(self.pc).unwrap_or(&0) as usize;
            let skip = *self.document.event_block.get(self.pc + 1).unwrap_or(&0) as i8;
            row_messages.push(msg);
            row_skips.push(skip);
            self.pc += 2;
        }
        let stream_end = self.pc;
        let row_offsets: Vec<usize> = row_skips
            .iter()
            .map(|skip| {
                (stream_end as isize + *skip as isize)
                    .clamp(0, self.document.event_block.len() as isize)
                    as usize
            })
            .collect();
        self.run_message(prompt, base)?;
        let rows: Vec<String> = row_messages
            .iter()
            .map(|idx| self.message_text(*idx))
            .collect();
        let presentation = LvnsChoicePresentation {
            script: self.script,
            event_offset: base,
            prompt_message: prompt,
            rows,
            row_message_indices: row_messages,
            selected: 0,
            timed: false,
        };
        self.pending_choice = Some((presentation, ChoiceContinuation { row_offsets }));
        Ok(())
    }

    /// Parse the '+' timed multi-choice.
    fn parse_choice_plus(&mut self, base: usize) -> Result<()> {
        let multiplier = *self.document.event_block.get(self.pc).unwrap_or(&0);
        let prompt = *self.document.event_block.get(self.pc + 1).unwrap_or(&0) as usize;
        self.pc += 2;
        let mut row_messages = Vec::new();
        let mut row_offsets = Vec::new();
        for slot in 0..12usize {
            if self.choice_enable[slot] != 0 {
                row_messages.push(self.choice_enable[slot] as usize);
                let offset = self.choice_rowmul[slot] as usize * multiplier as usize;
                row_offsets.push(
                    (self.pc as isize + offset as isize)
                        .clamp(0, self.document.event_block.len() as isize)
                        as usize,
                );
            }
        }
        self.run_message(prompt, base)?;
        let rows: Vec<String> = row_messages
            .iter()
            .map(|idx| self.message_text(*idx))
            .collect();
        let presentation = LvnsChoicePresentation {
            script: self.script,
            event_offset: base,
            prompt_message: prompt,
            rows,
            row_message_indices: row_messages,
            selected: 0,
            timed: true,
        };
        self.pending_choice = Some((presentation, ChoiceContinuation { row_offsets }));
        Ok(())
    }

    fn message_text(&self, index: usize) -> String {
        match self.document.messages.get(index) {
            Some(message) => self.decode_message_visible(message),
            None => format!("<message {index} out of range>"),
        }
    }

    fn run_message(&mut self, index: usize, event_offset: usize) -> Result<()> {
        self.run_message_positioned_inner(index, None, event_offset)
    }

    fn run_message_positioned(
        &mut self,
        index: usize,
        position: Option<(u8, u8)>,
        event_offset: usize,
    ) -> Result<()> {
        self.run_message_positioned_inner(index, position, event_offset)
    }

    /// The message-interpreter activation — FUN_004121a0. Executes the
    /// message entry byte stream: glyph pairs print, control opcodes act.
    /// Returns at 0xAF. Keywait (b2) and page (b3) are interactive stops in
    /// retail; headless auto-advances and counts them.
    fn run_message_positioned_inner(
        &mut self,
        index: usize,
        position: Option<(u8, u8)>,
        event_offset: usize,
    ) -> Result<()> {
        let message = match self.document.messages.get(index) {
            Some(message) => message.clone(),
            None => {
                self.parse_failures.push(format!(
                    "message index {index} out of range in script {:04x}",
                    self.script
                ));
                return Ok(());
            }
        };
        self.mark_read(index as u16);
        if let Some((x, y)) = position {
            self.text_x = x as u16;
            self.text_y = y as u16;
        }
        let mut pos = 0usize;
        let mut keywaits = 0u32;
        let mut pages = 0u32;
        let mut glyphs_printed = 0u32;
        let decode = self.decode_message_full(&message);
        while pos < message.len() {
            if self.message_steps >= self.config.max_message_steps {
                self.finish("message-limit", "message-step budget exhausted");
                return Ok(());
            }
            let value = message[pos];
            let op_pos = pos;
            pos += 1;
            self.message_steps += 1;
            if value == 0xaf {
                break;
            }
            if value < 0x20 {
                pos += 1;
                glyphs_printed += 1;
                self.text_x = self.text_x.wrapping_add(0x18);
                continue;
            }
            self.count_opcode(&format!("msg:{value:02x}"));
            match value {
                0xb0 => {
                    self.text_y = self.text_y.wrapping_add(0x1e);
                }
                0xb1 => {
                    self.text_x = 0;
                    self.text_y = self.text_y.wrapping_add(0x1e);
                }
                0xb2 => {
                    keywaits += 1;
                }
                0xb3 => {
                    pages += 1;
                    self.text_x = 0x10;
                    self.text_y = 10;
                }
                0xb4 => {
                    let param = *message.get(pos).unwrap_or(&0);
                    self.text_color_a = if param < 8 { param as u16 + 0xe4 } else { 0xe5 };
                    pos += 1;
                }
                0xb5 => {
                    let param = *message.get(pos).unwrap_or(&0);
                    self.text_color_b = if param < 8 { param as u16 + 0xe4 } else { 0xe5 };
                    pos += 1;
                }
                0xb6 => {
                    self.message_speed = *message.get(pos).unwrap_or(&0);
                    pos += 1;
                }
                0xb7 => {
                    let frames = *message.get(pos).unwrap_or(&0);
                    pos += 1;
                    self.visual_op(LvnsVisualOp::MessageWait { frames });
                }
                0xb8 => {
                    self.skip_mode = true;
                }
                0xb9 => {
                    let param = *message.get(pos).unwrap_or(&0);
                    self.text_x = (param as u16) << 3;
                    pos += 1;
                }
                0xba => {
                    if pos + 1 < message.len() {
                        self.text_y = u16::from_le_bytes([message[pos], message[pos + 1]]);
                    }
                    pos += 2;
                }
                0xc7 => {
                    self.skip_mode = false;
                }
                0xc8 => {
                    let a = *message.get(pos).unwrap_or(&0);
                    let b = *message.get(pos + 1).unwrap_or(&0);
                    pos += 2;
                    self.positioned_message = Some((1, a, b));
                }
                0xcc => {
                    let a = *message.get(pos).unwrap_or(&0);
                    let b = *message.get(pos + 1).unwrap_or(&0);
                    pos += 2;
                    self.positioned_message2 = Some((1, a, b));
                }
                0xc9 => {
                    // Resume-position reprint — instant headless, no-op.
                }
                0xd1..=0xd6 | 0xd8..=0xdd | 0xdf..=0xe4 | 0xe6..=0xeb | 0xed..=0xf2 => {
                    glyphs_printed += 1;
                    self.text_x = self.text_x.wrapping_add(0x18);
                }
                0x3c | 0x3d | 0x3f | 0x40 | 0x41 | 0x42 | 0x45 | 0x46 | 0x47 | 0x48 | 0x72
                | 0x73 | 0x77 | 0x78 | 0x7b | 0x7c | 0x80 | 0x87 | 0xa0 | 0xf3 | 0xf5 | 0xf6
                | 0xf7 | 0xf8 | 0xbc | 0xcf => {
                    let param = *message.get(pos).unwrap_or(&0);
                    pos += 1;
                    self.message_visual_op(value, param, 0, op_pos);
                }
                0x61 | 0x62 | 0xa2 | 0xa7 | 0xce => {
                    let a = *message.get(pos).unwrap_or(&0);
                    let b = *message.get(pos + 1).unwrap_or(&0);
                    pos += 2;
                    self.message_visual_op(value, a, b, op_pos);
                }
                0x43 => {
                    let slot = *message.get(pos).unwrap_or(&0);
                    let hi = *message.get(pos + 1).unwrap_or(&0);
                    let lo = *message.get(pos + 2).unwrap_or(&0);
                    pos += 3;
                    self.visual_op(LvnsVisualOp::Portrait {
                        slot,
                        portrait: ((hi as u16) << 8) | lo as u16,
                    });
                }
                0x44 => {
                    let a = *message.get(pos).unwrap_or(&0);
                    let b = *message.get(pos + 1).unwrap_or(&0);
                    pos += 2;
                    self.message_visual_op(value, a, b, op_pos);
                }
                0xc1 | 0xc2 | 0xc3 => {
                    let a = *message.get(pos).unwrap_or(&0);
                    let b = *message.get(pos + 1).unwrap_or(&0);
                    let c = *message.get(pos + 2).unwrap_or(&0);
                    pos += 3;
                    self.visual_op(LvnsVisualOp::Portrait {
                        slot: a & 0xf,
                        portrait: ((b as u16) << 8) | c as u16,
                    });
                }
                0x83 | 0x84 | 0xa4 | 0xa5 => {
                    pos += 1;
                }
                0xbd | 0xbe | 0xbf | 0xc0 => {
                    let a = *message.get(pos).unwrap_or(&0);
                    let b = *message.get(pos + 1).unwrap_or(&0);
                    let c = *message.get(pos + 2).unwrap_or(&0);
                    pos += 3;
                    self.visual_op(LvnsVisualOp::Portrait {
                        slot: a,
                        portrait: ((b as u16) << 8) | c as u16,
                    });
                }
                0xc4 => {
                    pos += 6;
                    self.visual_op(LvnsVisualOp::SystemOp {
                        opcode: 0xc4,
                        note: "composite portrait op".to_string(),
                    });
                }
                0xc5 | 0xc6 => {
                    pos += 9;
                    self.visual_op(LvnsVisualOp::SystemOp {
                        opcode: value,
                        note: "triple portrait rows".to_string(),
                    });
                }
                0x25 | 0x3e | 0x70 | 0x71 | 0x74 | 0x75 | 0x76 | 0x79 | 0x7a | 0x81 | 0x82
                | 0x85 | 0x86 | 0xa1 | 0xa3 | 0xa6 | 0xa8 | 0xbb | 0xca | 0xcb | 0xcd | 0xf4 =>
                {
                    self.message_visual_op(value, 0, 0, op_pos);
                }
                _ => {
                    if !self.unknown_opcodes.contains(&value) {
                        self.unknown_opcodes.push(value);
                    }
                }
            }
        }
        if glyphs_printed > 0 || !decode.visible.trim().is_empty() {
            if self.lines.len() < self.config.evidence_line_cap {
                self.lines.push(LvnsTextLine {
                    script: self.script,
                    event_offset,
                    message_index: index,
                    text: decode.visible.clone(),
                    source: decode.source.clone(),
                    raw_sha256: sha256_hex(&message),
                    end_clean: decode.end_clean,
                    keywaits,
                    pages,
                });
            }
        }
        Ok(())
    }

    fn message_visual_op(&mut self, opcode: u8, a: u8, b: u8, _pos: usize) {
        match opcode {
            0x3c => self.visual_op(LvnsVisualOp::SceneLoad { scene: a }),
            0x3d => self.visual_op(LvnsVisualOp::SceneDisplayMode { mode: a }),
            0x3e => self.visual_op(LvnsVisualOp::SceneCommit),
            0x3f => self.visual_op(LvnsVisualOp::ScreenWipe { param: a }),
            0x40 => self.visual_op(LvnsVisualOp::Transition { effect: a }),
            0x41 => self.visual_op(LvnsVisualOp::BackgroundLoad { background: a }),
            0x42 => self.visual_op(LvnsVisualOp::VisualLoad { visual: a }),
            0x45 => self.visual_op(LvnsVisualOp::SpriteEffect { param: a }),
            0x46 => self.visual_op(LvnsVisualOp::MusicControl { param: a, flag: true }),
            0x48 => self.visual_op(LvnsVisualOp::MusicControl {
                param: a,
                flag: false,
            }),
            0x47 => self.visual_op(LvnsVisualOp::GStateWrite { param: a }),
            0x61 => {
                self.vars[a as usize] = b;
            }
            0x62 => {
                self.vars[a as usize] = self.vars[a as usize].wrapping_add(b);
            }
            0x80 | 0x88 => self.visual_op(LvnsVisualOp::CdAudioPlay {
                track: a,
                variant: 1,
            }),
            0x87 => self.visual_op(LvnsVisualOp::CdAudioPending { track: a }),
            0x72 | 0x73 | 0x77 | 0x78 | 0x7b | 0x7c | 0x70 | 0x71 | 0x74 | 0x75 | 0x76 | 0x79
            | 0x7a => self.visual_op(LvnsVisualOp::PlaybackControl { opcode, param: a }),
            0xbc | 0xcf | 0xf3 | 0xf5 | 0xf6 | 0xf7 | 0xf8 => {
                self.visual_op(LvnsVisualOp::EventCgOp { opcode, param: a })
            }
            0xa0..=0xa8 => self.visual_op(LvnsVisualOp::WindowOp { opcode, a, b }),
            0x81 | 0x82 | 0x85 | 0x86 => self.visual_op(LvnsVisualOp::CdAudioControl { opcode }),
            0xbb => self.visual_op(LvnsVisualOp::FadeOp { opcode, param: 0 }),
            0xca | 0xcb | 0xcd | 0xce => {
                self.visual_op(LvnsVisualOp::EventCgOp { opcode, param: a })
            }
            0xf4 => {
                self.flag_bdfc = 1;
            }
            0x44 => self.visual_op(LvnsVisualOp::SpritePosition { subop: a, param: b }),
            _ => self.visual_op(LvnsVisualOp::SystemOp {
                opcode,
                note: "in-message op".to_string(),
            }),
        }
    }

    /// Decode one message entry into extraction-shape text — mirrors
    /// tools/leaflegacy_text.decode_toheart_message so validation can diff
    /// VM output against extract_toheart rows byte-exact.
    fn decode_message_visible(&self, message: &[u8]) -> String {
        self.decode_message_full(message).visible
    }

    fn decode_message_full(&self, message: &[u8]) -> MessageDecode {
        let mut position = 0usize;
        let mut output = String::new();
        let mut visible = String::new();
        let mut end_clean = false;
        while position < message.len() {
            let value = message[position];
            position += 1;
            if value == 0xaf {
                end_clean = true;
                break;
            }
            if value < 0x20 {
                if position >= message.len() {
                    break;
                }
                let code = ((value as u16) << 8) | message[position] as u16;
                position += 1;
                if let Some(glyph) = self.font.glyph(code) {
                    output.push_str(glyph);
                    visible.push_str(glyph);
                } else {
                    let missing = format!("{{glyph:missing-{code:04x}}}");
                    output.push_str(&missing);
                    visible.push_str(&missing);
                }
                continue;
            }
            if is_name_token(value) {
                // Collapse consecutive same-slot runs exactly like the
                // extractor's _toheart_name_tokens: positions 0-5 complete
                // emit {name:form}, contiguous partial runs emit
                // {namepart:form:start-end} (or :start for one), and
                // non-contiguous positions emit separate single tokens.
                let mut run = vec![value];
                while position < message.len() && is_name_token(message[position]) {
                    run.push(message[position]);
                    position += 1;
                }
                let tokens = collapse_name_run(&run);
                output.push_str(&tokens);
                visible.push_str(&tokens);
                continue;
            }
            let width = msg_opcode_width(value);
            let args_start = position;
            let args_end = (position + width).min(message.len());
            position = args_end;
            match value {
                0xb0 => output.push_str("{br}"),
                0xb2 => output.push_str("{keywait}"),
                0xb3 => output.push_str("{page}"),
                0xb7 => {
                    output.push_str("{wait:");
                    output.push_str(&message[args_start].to_string());
                    output.push('}');
                }
                0xb6 => {
                    output.push_str("{speed:");
                    output.push_str(&message[args_start].to_string());
                    output.push('}');
                }
                0xb9 => {
                    output.push_str("{xoffset:");
                    output.push_str(&message[args_start].to_string());
                    output.push('}');
                }
                _ => {}
            }
        }
        MessageDecode {
            source: output,
            visible,
            end_clean,
        }
    }

    pub fn report(&self) -> LvnsBootReport {
        LvnsBootReport {
            outcome: self.outcome.clone().unwrap_or_else(|| "running".to_string()),
            detail: self.detail.clone(),
            archive_sha256: self.provider.archive_sha256(),
            boot_script: self.config.boot_script,
            event_steps: self.event_steps,
            message_steps: self.message_steps,
            text_lines: self.lines.len(),
            choices: self.choice_log.len(),
            script_loads: self.script_loads,
            lines: self.lines.clone(),
            choice_log: self.choice_log.clone(),
            visual_ops: self.visual_ops.clone(),
            opcode_counts: self.opcode_counts.clone(),
            unknown_opcodes: self.unknown_opcodes.clone(),
            scripts_visited: self.scripts_visited.clone(),
            parse_failures: self.parse_failures.clone(),
        }
    }
}

struct MessageDecode {
    source: String,
    visible: String,
    end_clean: bool,
}

/// Name-token opcode test: the d1-f2 substitution families minus the holes
// (d7, de, e5, ec are position-7 slots unused in the corpus).
fn is_name_token(value: u8) -> bool {
    matches!(
        value,
        0xd1..=0xd6 | 0xd8..=0xdd | 0xdf..=0xe4 | 0xe6..=0xeb | 0xed..=0xf2
    )
}

fn name_slot_position(value: u8) -> (usize, usize) {
    // Slot model per the extractor: 5 forms x 7 positions starting at d1:
    // slot0 = d1-d7, slot1 = d8-de, slot2 = df-e5, slot3 = e6-ec, slot4 =
    // ed-f3. Positions 0-5 are the ones present in the corpus.
    match value {
        0xd1..=0xd7 => (0usize, (value - 0xd1) as usize),
        0xd8..=0xde => (1, (value - 0xd8) as usize),
        0xdf..=0xe5 => (2, (value - 0xdf) as usize),
        0xe6..=0xec => (3, (value - 0xe6) as usize),
        0xed..=0xf3 => (4, (value - 0xed) as usize),
        _ => (0, 0),
    }
}

/// Collapse one consecutive name-token run into the extractor's normalized
/// string — the exact port of tools/leaflegacy_text._toheart_name_tokens:
/// group by slot in order; positions 0-5 complete emit {name:form};
/// contiguous partial runs emit {namepart:form:start-end} or :start for a
/// single position; non-contiguous positions emit one token each.
fn collapse_name_run(run: &[u8]) -> String {
    const FORMS: [&str; 5] = ["family", "given", "nickname", "given-hira", "given-kana"];
    let mut pieces = String::new();
    let mut index = 0usize;
    while index < run.len() {
        let (slot, first_position) = name_slot_position(run[index]);
        let mut end = index + 1;
        let mut positions = vec![first_position];
        while end < run.len() && name_slot_position(run[end]).0 == slot {
            positions.push(name_slot_position(run[end]).1);
            end += 1;
        }
        let form = FORMS[slot];
        let is_full = positions.len() == 6 && positions.iter().copied().eq(0..6);
        let is_contiguous = positions.len() > 1
            && positions
                .windows(2)
                .all(|w| w[1] == w[0] + 1);
        if is_full {
            pieces.push_str(&format!("{{name:{form}}}"));
        } else if is_contiguous && positions.len() > 1 {
            pieces.push_str(&format!(
                "{{namepart:{form}:{}-{}}}",
                positions[0],
                positions[positions.len() - 1]
            ));
        } else if positions.len() == 1 {
            pieces.push_str(&format!("{{namepart:{form}:{}}}", positions[0]));
        } else {
            for single in &positions {
                pieces.push_str(&format!("{{namepart:{form}:{single}}}"));
            }
        }
        index = end;
    }
    pieces
}

/// In-message opcode operand widths — mirrors the extraction TOHEART_ARGS
/// table exactly (validated corpus-wide end-clean).
fn msg_opcode_width(value: u8) -> usize {
    match value {
        0x3c | 0x3d | 0x3f | 0x40 | 0x41 | 0x42 | 0x45 | 0x46 | 0x47 | 0x48 | 0x72 | 0x73
        | 0x77 | 0x78 | 0x7b | 0x7c | 0x80 | 0x83 | 0x84 | 0x87 | 0xa0 | 0xa4 | 0xa5 | 0xb4
        | 0xb5 | 0xb6 | 0xb7 | 0xb9 | 0xbc | 0xcf | 0xf3 | 0xf5 | 0xf6 | 0xf7 | 0xf8 => 1,
        0x44 | 0x61 | 0x62 | 0xa2 | 0xa7 | 0xba | 0xc8 | 0xcc | 0xce => 2,
        0x43 | 0xbd | 0xbe | 0xbf | 0xc0 | 0xc1 | 0xc2 | 0xc3 => 3,
        0xc4 => 6,
        0xc5 | 0xc6 => 9,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use leaflegacy_formats::TOHEART_LEAFPACK_KEY;

    /// Build a synthetic keyed LEAFPACK in memory (the exact mirror of
    /// tools/leaflegacy.py write_leafpack): payload members encrypted by
    /// position-dependent addition, table at the tail likewise.
    fn build_leafpack(rows: &[(&str, Vec<u8>)]) -> Vec<u8> {
        fn xor_add(data: &[u8], key: &[u8]) -> Vec<u8> {
            data.iter()
                .enumerate()
                .map(|(i, v)| v.wrapping_add(key[i % key.len()]))
                .collect()
        }
        fn encode_name(name: &str) -> Vec<u8> {
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), e.to_string()),
                None => (name.to_string(), String::new()),
            };
            let mut out = Vec::new();
            let stem_bytes = stem.as_bytes();
            let ext_bytes = ext.as_bytes();
            out.extend_from_slice(stem_bytes);
            for _ in stem_bytes.len()..8 {
                out.push(b' ');
            }
            out.extend_from_slice(ext_bytes);
            for _ in ext_bytes.len()..3 {
                out.push(b' ');
            }
            out.push(0);
            assert_eq!(out.len(), 12);
            out
        }
        let key = &TOHEART_LEAFPACK_KEY;
        let mut out = b"LEAFPACK".to_vec();
        out.extend_from_slice(&(rows.len() as u16).to_le_bytes());
        let mut records = Vec::new();
        let mut parts = Vec::new();
        let mut position = out.len();
        for (name, plaintext) in rows {
            let encrypted = xor_add(plaintext, key);
            records.push((name.to_string(), position, plaintext.len(), position + plaintext.len()));
            parts.push(encrypted);
            position += plaintext.len();
        }
        for part in &parts {
            out.extend_from_slice(part);
        }
        let mut table = Vec::new();
        for (name, offset, size, next) in &records {
            table.extend_from_slice(&encode_name(name));
            table.extend_from_slice(&(*offset as u32).to_le_bytes());
            table.extend_from_slice(&(*size as u32).to_le_bytes());
            table.extend_from_slice(&(*next as u32).to_le_bytes());
        }
        out.extend_from_slice(&xor_add(&table, key));
        out
    }

    /// Pack a plaintext SCN two-block container with literal-only
    /// compression — the mirror of tools/leaflegacy.py pack_scn_container.
    /// The flag bit for a literal is 0 and bits are consumed MSB-first, so
    /// a zero flag byte covers 8 literals.
    fn pack_scn(block0: &[u8], block1: &[u8]) -> Vec<u8> {
        fn literal_compress(xored: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            for group in xored.chunks(8) {
                out.push(0u8);
                out.extend_from_slice(group);
            }
            out
        }
        let mut header = vec![0u8; 16];
        header[0] = 1;
        let mut body = Vec::new();
        for (index, block) in [block0, block1].iter().enumerate() {
            let start = 16 + body.len();
            if index == 1 {
                assert_eq!(start % 16, 0);
                let sector = (start / 16) as u16;
                header[2] = (sector & 0xff) as u8;
                header[3] = (sector >> 8) as u8;
            }
            // plaintext is the LZSS output XORed 0xff at parse time; the
            // container stores the pre-xor form. literals are stored raw
            // (the decompressor copies them un-xored), so we feed the
            // xored plaintext as literals directly.
            let xored: Vec<u8> = block.iter().map(|v| v ^ 0xff).collect();
            let compressed = literal_compress(&xored);
            body.extend_from_slice(&(block.len() as u32).to_le_bytes());
            body.extend_from_slice(&compressed);
            while (16 + body.len()) % 16 != 0 {
                body.push(0);
            }
        }
        let mut out = header;
        out.extend_from_slice(&body);
        out
    }

    fn build_indexed(entries: &[&[u8]]) -> Vec<u8> {
        let count = entries.len() as u16;
        let mut offsets = Vec::new();
        let mut position = 2 + entries.len() * 2;
        for entry in entries {
            offsets.push(position as u16);
            position += entry.len();
        }
        let mut out = count.to_le_bytes().to_vec();
        for offset in &offsets {
            out.extend_from_slice(&offset.to_le_bytes());
        }
        for entry in entries {
            out.extend_from_slice(entry);
        }
        out
    }

    fn test_font() -> LvnsFontTable {
        let glyphs = (0..0x2000)
            .map(|i| char::from_u32(0x3040 + (i % 0x50)).unwrap().to_string())
            .collect();
        LvnsFontTable { glyphs }
    }

    fn write_archive(rows: &[(&str, Vec<u8>)], tag: &str) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static UNIQUE: AtomicU64 = AtomicU64::new(0);
        let unique = UNIQUE.fetch_add(1, Ordering::Relaxed);
        let archive = build_leafpack(rows);
        let dir = std::env::temp_dir().join(format!(
            "lvnsvm-test-{tag}-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("LVNS3SCN.PAK");
        std::fs::write(&path, archive).unwrap();
        path
    }

    fn open_vm(event_entries: &[&[u8]], message_entries: &[&[u8]]) -> LvnsVm {
        let events = build_indexed(event_entries);
        let messages = build_indexed(message_entries);
        let scn = pack_scn(&events, &messages);
        let path = write_archive(&[("0000.SCN", scn)], "basic");
        let provider = LvnsScriptProvider::open(&path).unwrap();
        LvnsVm::new(provider, test_font(), LvnsVmConfig::default()).unwrap()
    }

    fn drive(vm: &mut LvnsVm, steps: usize) {
        for _ in 0..steps {
            if vm.is_finished() {
                return;
            }
            if vm.has_pending_choice() {
                vm.select_choice(0);
                continue;
            }
            match vm.step() {
                Ok(true) => {}
                Ok(false) => return,
                Err(err) => panic!("step failed: {err}"),
            }
        }
    }

    #[test]
    fn boot_executes_entry1_and_emits_text() {
        let ev0: &[u8] = &[0x20];
        let ev1: &[u8] = &[0x6a, 0x00, 0x20];
        let msg0: &[u8] = &[0x00, 0x01, 0x00, 0x02, 0xaf];
        let mut vm = open_vm(&[ev0, ev1], &[msg0]);
        drive(&mut vm, 50);
        assert_eq!(vm.outcome(), Some("event-end"));
        assert_eq!(vm.lines().len(), 1);
        assert_eq!(vm.lines()[0].message_index, 0);
        assert_eq!(vm.lines()[0].text.chars().count(), 2);
    }

    #[test]
    fn variables_and_conditional_skip() {
        let ev1: &[u8] = &[
            0x61, 0x00, 0x05, // var0 = 5
            0x56, 0x00, 0x05, 0x03, // if var0 == 5 skip +3
            0x61, 0x00, 0x09, // var0 = 9 (skipped when branch taken)
            0x6a, 0x00, 0x20,
        ];
        let msg0: &[u8] = &[0x00, 0x01, 0xaf];
        let mut vm = open_vm(&[&[0x20], ev1], &[msg0]);
        drive(&mut vm, 60);
        assert_eq!(vm.vars[0], 5);
    }

    #[test]
    fn unconditional_skip_skips_bytes() {
        let ev1: &[u8] = &[
            0x55, 0x03, // skip forward 3 bytes
            0x61, 0x00, 0x09, // skipped write
            0x6a, 0x00, 0x20,
        ];
        let msg0: &[u8] = &[0xaf];
        let mut vm = open_vm(&[&[0x20], ev1], &[msg0]);
        drive(&mut vm, 60);
        assert_eq!(vm.vars[0], 0);
        assert_eq!(vm.outcome(), Some("event-end"));
    }

    #[test]
    fn choice_selection_resumes_at_row_offset() {
        let ev1: &[u8] = &[
            0x24, 0x00, 0x02, // '$' prompt msg0, 2 rows
            0x01, 0x00, // row0: msg1 skip +0
            0x02, 0x06, // row1: msg2 skip +6
            0x6a, 0x01, 0x20, // row0 path: 'j' msg1, end
            0x20, 0x20, 0x20, // padding
            0x6a, 0x02, 0x20, // row1 target (+6): 'j' msg2, end
        ];
        let msg0: &[u8] = &[0x00, 0x01, 0xaf];
        let msg1: &[u8] = &[0x00, 0x02, 0xaf];
        let msg2: &[u8] = &[0x00, 0x03, 0xaf];
        let mut vm = open_vm(&[&[0x20], ev1], &[msg0, msg1, msg2]);
        for _ in 0..30 {
            if vm.has_pending_choice() || vm.is_finished() {
                break;
            }
            vm.step().unwrap();
        }
        assert!(vm.has_pending_choice());
        vm.select_choice(1);
        drive(&mut vm, 30);
        let indices: Vec<usize> = vm.lines().iter().map(|l| l.message_index).collect();
        assert!(indices.contains(&0));
        assert!(indices.contains(&2));
        assert!(!indices.contains(&1));
    }

    #[test]
    fn script_jump_loads_member() {
        let ev1: &[u8] = &[0x28, 0x00, 0x05, 0x01, 0x20];
        let msg0: &[u8] = &[0xaf];
        let events = build_indexed(&[&[0x20], ev1]);
        let messages = build_indexed(&[msg0]);
        let scn0 = pack_scn(&events, &messages);
        let ev1b: &[u8] = &[0x6a, 0x00, 0x20];
        let events_b = build_indexed(&[&[0x20], ev1b]);
        let scn5 = pack_scn(&events_b, &messages);
        let path = write_archive(&[("0000.SCN", scn0), ("0005.SCN", scn5)], "jump");
        let provider = LvnsScriptProvider::open(&path).unwrap();
        let mut vm = LvnsVm::new(provider, test_font(), LvnsVmConfig::default()).unwrap();
        drive(&mut vm, 60);
        assert!(vm.scripts_visited.contains(&5));
    }

    #[test]
    fn message_decode_matches_extraction_shape() {
        let message: &[u8] = &[0x00, 0x01, 0xb2, 0xb0, 0x00, 0x02, 0xb3, 0xaf];
        let mut vm = open_vm(&[&[0x20], &[0x6a, 0x00, 0x20]], &[message]);
        drive(&mut vm, 40);
        assert_eq!(vm.lines().len(), 1);
        let line = &vm.lines()[0];
        assert_eq!(line.keywaits, 1);
        assert_eq!(line.pages, 1);
        assert!(line.source.contains("{keywait}"));
        assert!(line.source.contains("{br}"));
        assert!(line.source.contains("{page}"));
    }

    #[test]
    fn name_token_run_collapse() {
        assert_eq!(
            collapse_name_run(&[0xd8, 0xd9, 0xda, 0xdb, 0xdc, 0xdd]),
            "{name:given}"
        );
        assert_eq!(
            collapse_name_run(&[0xd8, 0xd9, 0xda]),
            "{namepart:given:0-2}"
        );
        assert_eq!(collapse_name_run(&[0xdb]), "{namepart:given:3}");
        assert_eq!(
            collapse_name_run(&[0xd8, 0xda]),
            "{namepart:given:0}{namepart:given:2}"
        );
    }

    #[test]
    fn eucjp_decode_matches_python_oracle() {
        assert_eq!(eucjp_decode_pair(0xa1, 0xd6), "「");
        assert_eq!(eucjp_decode_pair(0xa1, 0xc1), "\u{301c}");
        assert_eq!(eucjp_decode_pair(0xa1, 0xdd), "\u{2212}");
        assert_eq!(eucjp_decode_pair(0xa4, 0xa2), "あ");
    }

    #[test]
    fn saturating_var_arithmetic() {
        let ev1: &[u8] = &[
            0x61, 0x00, 0xfe, // var0 = 0xfe
            0x34, 0x00, 0x05, // var0 += 5 -> clamped 0xff
            0x35, 0x00, 0xff, // var0 -= 0xff -> clamped 0
            0x20,
        ];
        let msg0: &[u8] = &[0xaf];
        let mut vm = open_vm(&[&[0x20], ev1], &[msg0]);
        drive(&mut vm, 40);
        assert_eq!(vm.vars[0], 0);
    }

    #[test]
    fn bit_test_branches() {
        let ev1: &[u8] = &[
            0x63, 0x00, 0x02, 0x01, // var0 bit2 = 1
            0x5e, 0x00, 0x02, 0x03, // if bit2 set skip +3
            0x61, 0x01, 0x09, // skipped write
            0x20,
        ];
        let msg0: &[u8] = &[0xaf];
        let mut vm = open_vm(&[&[0x20], ev1], &[msg0]);
        drive(&mut vm, 40);
        assert_eq!(vm.vars[0], 4);
        assert_eq!(vm.vars[1], 0);
    }
}
