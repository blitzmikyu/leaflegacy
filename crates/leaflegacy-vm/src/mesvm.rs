// Comic Party 1999 headless MES-generation execution core. Implements the
// retail eve.dat interpreter semantics reversed from Comic.exe FUN_00413e40
// in the 2026-12-22 lane (docs/leaflegacy-comic99-support.md) plus the
// follow-up decompile passes of 2026-12-23 (FUN_00413b00 frame model,
// FUN_00415eb0 text emission, FUN_00441960 object-compare three-way,
// FUN_004405e0 threshold counter, FUN_00416630 native-screen dispatch).
//
// Scope honesty: this is the ADV event-execution slice. Retail boots
// heroine event programs from the native sim loop (the calendar/schedule/
// shop/stat screens — FUN_00416630's 0..0x31 native dispatch family,
// phase C6); this lane boots eve programs directly by heroine prefix and
// entry index, records the sim-touching opcodes as stubbed-with-state per
// the pia-radish policy, and terminates with an explicit `sim-handoff`
// outcome at end-of-frame rather than guessing retail's continuation.
//
// The frame model (FUN_00413b00/FUN_00417370 evidence): the interpreter
// state is (evefile heroine index, entry index, word pc) in
// +0x9f220/+0x9f224/+0x9f22c with an explicit call stack object at
// +0x94f90. Opcode 31 = call entry within the current eve file; opcode 32
// = cross-file call (heroine index a, entry b); opcode 33 = push-return-
// then-call (stores the continuation word pc); opcode 34 = cross-file
// push-return variant; opcode 35 = pop frame (FUN_004173d0 restore);
// opcode 36 = store continuation then jump within the entry; opcode 323 =
// conditional cross-file event binding (vars[a]==b → call heroine c's
// entry by variable-selected index per the conditional pattern).

use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{
    EveDocument, EveInstruction, MesDocument, Pak1Archive, eve_opcode_width_static,
    extract_pak1v2_member, parse_eve, parse_eve_entry, parse_mes, parse_pak1v2,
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

/// The heroine-prefix table for the cross-file event binding (opcodes
/// 32/34/323 — `%seve.dat`/`%smes.mes` stem by file index). Recovered by
/// positional constraint-solving against the corpus: every op-32/34 pair
/// references its caller's own file almost exclusively (min→file2 ×87,
/// rei→file7 ×27, aya→file5 ×24, chi→file8 ×5, miz→file1 ×4, com→file0
/// ×2), and the entry-count lower bounds at each index admit exactly one
/// assignment — the reverse of the binary's string-block address order:
/// file5 needs ≥121 entries and only aya (123) fits, file2 needs ≥107
/// and only min (111) fits, file1 needs ≥105 and only miz (109) fits,
/// file7 needs ≥69 and only rei (70) fits, file8 needs ≥76 and only chi
/// (81) fits, file0 needs ≥35 with com the remaining constrained caller.
/// Indices 3/4/6/9/10/11 are never targeted in the corpus; their filling
/// (yu/eim/asa/iku/kuh/ban) follows the same reverse-order structural
/// evidence. Note the kuh/ban files do not exist in event.pak — indices
/// 10/11 are unreachable in practice.
pub const COMIC99_HEROINE_STEMS: [&str; 12] = [
    "com", "miz", "min", "yu", "eim", "aya", "asa", "rei", "chi", "iku", "kuh", "ban",
];

/// PAK1-v2-backed event.pak provider: eve/mes member lookup by heroine
/// stem with the retail `%seve.dat`/`%smes.mes` naming.
#[derive(Debug, Clone)]
pub struct Pak1EventProvider {
    pub path: PathBuf,
    data: Arc<Vec<u8>>,
    archive: Arc<Pak1Archive>,
}

impl Pak1EventProvider {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let data = fs::read(&path)?;
        let archive = parse_pak1v2(&data)?;
        Ok(Self {
            path,
            data: Arc::new(data),
            archive: Arc::new(archive),
        })
    }

    pub fn archive(&self) -> &Pak1Archive {
        &self.archive
    }

    pub fn archive_sha256(&self) -> String {
        sha256_hex(&self.data)
    }

    pub fn extract_member(&self, name: &str) -> Result<Vec<u8>> {
        let entry = self
            .archive
            .find_entry(name)
            .ok_or_else(|| EthornellError::Parse(format!("PAK1 member {name:?} not found")))?;
        extract_pak1v2_member(&self.data, entry)
    }

    pub fn load_eve(&self, stem: &str) -> Result<(String, EveDocument)> {
        let name = format!("{stem}eve.dat");
        let bytes = self.extract_member(&name)?;
        let document = parse_eve(&bytes)?;
        Ok((name, document))
    }

    pub fn load_mes(&self, stem: &str) -> Result<(String, MesDocument)> {
        let name = format!("{stem}mes.mes");
        let bytes = self.extract_member(&name)?;
        let document = parse_mes(&bytes)?;
        Ok((name, document))
    }
}

/// One emitted display-text line — the print-machine input for one
/// EV_MSG-family opcode, mirroring the Kusari/SPT plate-line evidence
/// shape. `text` is the cp932-decoded mes row with markup intact.
#[derive(Debug, Clone, Serialize)]
pub struct EveTextLine {
    pub eve_file: String,
    pub entry: usize,
    pub word_offset: usize,
    pub opcode: u32,
    /// mes row index consumed (operand for op 51, vars[a] for op 54).
    pub row_index: i64,
    pub text: String,
    /// Per-row (text_length, voice_length) copy-length pair — the C8-
    /// corrected reading of the second/third u32 tables.
    pub row_metadata: Option<(u32, u32)>,
    /// C8 voice linkage: the voice.pak member name embedded in the row
    /// data region (`asa05001.wav`), `Some(None)` for unvoiced rows,
    /// `None` when the row lookup itself failed. Retail copies this
    /// string into the interpreter voice buffer at +0x14 and starts the
    /// waveOut voice channel (FUN_00421e10 → voice.pak) alongside the
    /// text print when the voice-enable flag is set.
    pub voice_member: Option<Option<String>>,
    /// Text-mode state (+0x94d98) most recently written by op 100/701.
    pub text_mode: u32,
    /// Whether this was the wait-flag variant (op 55 / EV_MSG_VAR path).
    pub wait_variant: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EveChoicePresentation {
    pub eve_file: String,
    pub entry: usize,
    pub word_offset: usize,
    /// Resolved display strings for the menu rows (mes row ids resolved).
    pub rows: Vec<String>,
    pub row_ids: Vec<u32>,
    pub selected: usize,
}

/// Sim/native-screen invocations the ADV slice stubs with state.
#[derive(Debug, Clone, Serialize)]
pub struct EveStubbedCall {
    pub eve_file: String,
    pub entry: usize,
    pub word_offset: usize,
    pub opcode: u32,
    pub args: Vec<u32>,
    pub note: String,
}

/// One semantic visual/audio operation emitted by the interpreter — the
/// phase-C5 contract between execution and the compositor. Retail opcode
/// semantics are resolved at emission time (operand order normalized), so
/// the compositor consumes these verbatim. Evidence sequence ordering is
/// the emission order.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "op")]
pub enum EveVisualOp {
    /// op-40 EV_SCENE_BEGIN: load Back.pak background for scene id.
    SceneBegin { scene: u32 },
    /// op-41 EV_SCENE2: EventCG.pak cel char/scene/variant.
    EventCel { character: u32, scene: u32, variant: u32 },
    /// op-42 EV_SCENE3: same resolution with the slide-in animation param.
    EventCelSlide { character: u32, scene: u32, variant: u32, slide: u32 },
    /// op-45: crossfade swap of the event cel (FUN_0041c3f0).
    EventCelSwap { character: u32, scene: u32, variant: u32 },
    /// op-61/66 bustup load with slide-in transition; op-62 crossfade.
    /// `persistent_override` is the op-63 persistent-space value for the
    /// character at emission time — the FUN_00416070 resolution input
    /// (nonzero wins over the sim-state switch).
    Bustup { character: u32, scene: u32, transition: String, persistent_override: u32 },
    /// op-43/44: slide the event cel in/out — collapsed headless, recorded.
    CelSlide { direction: String },
    /// op-46: cel brightness slide (FUN_0041ca20) — animation, recorded.
    CelBrightness { from: u32, to: u32, step: u32 },
    /// op-600 ending-CG pair load.
    EndingCg { heroine: u32 },
    /// op-70/72/73/78/79 palette/screen effects.
    ScreenEffect { effect: String, operand: u32 },
    /// op-60 EV_3C cleanup + refresh — visual state reset.
    DisplayCleanup,
    /// op-1 sound stepper (FUN_00422570) — music/sequence advance count.
    SoundStep { count: u32 },
    /// op-112 PCM sound effect: sound.pak pcm_%02d.wav.
    SoundEffect { effect: u32 },
    /// op-110 MCI music command.
    MusicCommand { command: u32 },
    /// op-113 terminal sound cleanup.
    SoundCleanup,
    /// C8: row-embedded voice playback — the retail FUN_00415eb0/
    /// FUN_00421e10 chain. Emitted at the EV_MSG-family print of a row
    /// whose embedded voice string is nonempty: the member name is the
    /// exact byte content of the row's voice string, resolved by the
    /// host against voice.pak (22,050 Hz mono mu-law — decode proven in
    /// C5). Retail gates playback on the voice-enable flag DAT_00520874
    /// (user config); the headless stream records the linkage
    /// unconditionally — presence is the execution evidence, the enable
    /// gate is host presentation policy.
    VoiceStart { member: String, row: i64 },
    /// op-90/91 timed wait consumed in virtual frames.
    TimedWait { frames: u32 },
    /// op-64 engine flag write (DAT_0051ef34) — input to the op-41 variant
    /// remap, the bustup character-2 post-switch adjustment, and the
    /// op-600 heroine-2 pair selection.
    EngineFlag { value: u32 },
    /// C6: op-8/9/10/11/14/15 sim-stat mutation — the raising-sim state
    /// write with post-write values for evidence. Not a visual op in the
    /// compositor sense, but carried on the same stream because it is an
    /// execution-coherent state transition the proof harness records.
    SimStatMutation {
        opcode: u32,
        amount: u32,
        stat_a: u32,
        stat_b: u32,
        stat_c: u32,
        stat_d: u32,
        money: u32,
    },
    /// C6: op-76 EV_4C — the ADV→sim mode-transition wipe-out. NOT a sim
    /// gameplay screen: the reversed evidence is the directional wipe
    /// animation family (FUN_0044fbb0..004500b0) selected by the engine
    /// mode byte. The compositor models the final faded-to-mode state.
    SimModeWipeOut { mode: u32 },
    /// C6: op-77 EV_4D — the sim→ADV mode-transition reinit + wipe-in.
    /// Resets the bustup/cel layer state and re-randomizes the wipe
    /// selector, then plays the wipe-in animation.
    SimModeWipeIn { mode: u32 },
}

#[derive(Debug, Clone, Serialize)]
pub struct EveBootReport {
    pub outcome: String,
    pub detail: String,
    pub boot_file: String,
    pub archive_sha256: String,
    pub instructions: u64,
    pub pump_steps: u64,
    pub text_lines: usize,
    pub choices: usize,
    pub eve_file_loads: u32,
    pub stubbed_calls: usize,
    pub lines: Vec<EveTextLine>,
    pub choice_log: Vec<EveChoicePresentation>,
    pub stub_log: Vec<EveStubbedCall>,
    /// Phase-C5 visual/audio operation stream (the compositor contract).
    pub visual_ops: Vec<EveVisualOp>,
    pub opcode_counts: BTreeMap<u32, u64>,
    pub unknown_opcodes: Vec<u32>,
    pub files_visited: Vec<String>,
    /// Behavioral-validation counters: per-family clamp hits and compare
    /// outcomes observed. This is the evidence upgrading decompilation-
    /// mapped semantics to behaviorally validated.
    pub clamp_events: BTreeMap<String, u64>,
    pub parse_failures: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct EveVmConfig {
    pub max_instructions: u64,
    pub max_pump_steps: u64,
    /// Choice rows auto-select this index (clamped into range).
    pub choice_index: usize,
    /// Cap on recorded lines/stubs in the report (evidence size).
    pub evidence_line_cap: usize,
    /// Maximum call depth before declaring a runaway (corpus-safe high).
    pub max_call_depth: usize,
    /// C6: the sim state the boot seeds. Retail boots heroine programs
    /// from the native sim loop with date/schedule/flags live; the C4/C5
    /// headless lane booted with zeroed sim state. This knob injects the
    /// execution-coherent sim state — date_period seeds script variable 0
    /// and date_secondary seeds variable 1 at event entry (FUN_00413b60:
    /// +0x97518 = DAT_0051d260, +0x9751c = DAT_0051d264), and the object
    /// compare array feeds the op-451..485 branches.
    pub sim_state: crate::comic99sim::Comic99SimState,
}

impl Default for EveVmConfig {
    fn default() -> Self {
        Self {
            max_instructions: 2_000_000,
            max_pump_steps: 2_000_000,
            choice_index: 0,
            evidence_line_cap: 6_000,
            max_call_depth: 256,
            sim_state: crate::comic99sim::Comic99SimState::zeroed(),
        }
    }
}

/// Interpreter frame: the retail +0x9f220/+0x9f224/+0x9f22c triple plus
/// the pending-return word continuation the push/pop machinery stores.
#[derive(Debug, Clone)]
struct EveFrame {
    /// heroine/stem index into COMIC99_HEROINE_STEMS naming.
    file_index: usize,
    entry: usize,
    /// Return continuation: word offset in the CALLER's entry at which
    /// execution resumes, or none for the boot frame.
    return_pc: Option<usize>,
}

/// The headless eve.dat VM. Variable spaces per the decompilation:
/// - vars: +idx*4+0x97518 script variables (per-interpreter, u32)
/// - globals: DAT_0051ec28 shared global flags (u32 array)
/// - op63 space: +0x94cd4 persistent var space
/// - objects: DAT_0051ea38+0x1f0 object/stat dwords (the FUN_00441960
///   compare inputs; 16+ slots proven by FUN_00441580's scan bound)
/// - choice result: +0x94ea0
pub struct EveVm {
    provider: Pak1EventProvider,
    config: EveVmConfig,

    // Program state.
    eve_file: String,
    stem: String,
    document: EveDocument,
    mes: MesDocument,
    /// Parsed instructions of the CURRENT entry (re-parsed on entry switch).
    instructions: Vec<EveInstruction>,
    /// instruction index → start word lookup is implicit: we keep the pc as
    /// a word index and step through the parsed list by position.
    entry_index: usize,
    /// pc in WORDS inside the current entry's word stream.
    pc: usize,
    frames: Vec<EveFrame>,
    file_index: usize,

    // Variable spaces.
    vars: Vec<u32>,
    globals: Vec<u32>,
    /// +0x94cd4 persistent-ish dword space written by op 63, read by the
    /// scene-select machinery (FUN_00416070).
    persistent: Vec<u32>,
    /// The raising-sim state (C6) — object/stat compare array, money,
    /// date/period, location. Replaces the C4/C5 loose object/counter/
    /// compare-value fields with the reversed execution-coherent model.
    /// Object compares (op 451-485) read `sim.objects`; op 8-15 mutate
    /// the stat/money dwords. See comic99sim.rs.
    pub sim: crate::comic99sim::Comic99SimState,
    /// Choice result (+0x94ea0).
    choice_result: u32,

    // Display state (headless bookkeeping only).
    text_mode: u32,
    /// op-64/65 engine state dwords.
    engine_state_64: u32,
    engine_state_65: u32,
    /// +0x94cc8/+0x94ccc flags set by op 500/501.
    flag_500: bool,
    flag_501: bool,
    /// op-47 interpreter-local operand record — the op-46 brightness-slide
    /// step input (retail local_868, written by case 0x2f and consumed by
    /// case 0x2e in the same interpreter activation).
    scene_flag: u32,
    /// op-90/91 timed wait countdown in virtual frames.
    wait_frames: u32,
    /// C6: the wipe-mode selector byte (retail interpreter+8) — the
    /// op-76/77 mode-transition wipe dispatch input. Re-randomized by
    /// op-77 through the retail LCG.
    wipe_mode: u32,
    /// C6: the retail RNG state (DAT_004767a0) — the FUN_004511c0
    /// linear congruential generator state.
    rng_state: u32,

    // Execution accounting.
    instructions_executed: u64,
    pump_steps: u64,
    finished: bool,
    outcome: Option<String>,
    detail: String,
    lines: Vec<EveTextLine>,
    choice_log: Vec<EveChoicePresentation>,
    pending_choice: Option<EveChoicePresentation>,
    stub_log: Vec<EveStubbedCall>,
    visual_ops: Vec<EveVisualOp>,
    opcode_counts: BTreeMap<u32, u64>,
    unknown_opcodes: Vec<u32>,
    files_visited: Vec<String>,
    eve_file_loads: u32,
    clamp_events: BTreeMap<String, u64>,
    parse_failures: Vec<String>,
    jumped: bool,
}

impl EveVm {
    /// Boot one eve program directly. `stem` is the heroine prefix
    /// (asa/aya/chi/com/eim/iku/min/miz/rei/yu — the event.pak members),
    /// `entry` the entry-table index (0 = the standard event open).
    pub fn new(provider: Pak1EventProvider, stem: &str, entry: usize, config: EveVmConfig) -> Result<Self> {
        let (eve_file, document) = provider.load_eve(stem)?;
        let (_, mes) = provider.load_mes(stem)?;
        let file_index = COMIC99_HEROINE_STEMS
            .iter()
            .position(|s| *s == stem)
            .unwrap_or(0);
        let sim_state = config.sim_state.clone();
        let mut vm = Self {
            provider,
            config,
            eve_file: eve_file.clone(),
            stem: stem.to_string(),
            document,
            mes,
            instructions: Vec::new(),
            entry_index: 0,
            pc: 0,
            frames: Vec::new(),
            file_index,
            vars: vec![0u32; 4096],
            globals: vec![0u32; 4096],
            persistent: vec![0u32; 64],
            sim: sim_state,
            choice_result: 0,
            text_mode: 0,
            engine_state_64: 0,
            engine_state_65: 0,
            flag_500: false,
            flag_501: false,
            scene_flag: 0,
            wait_frames: 0,
            wipe_mode: 0,
            rng_state: 0,
            instructions_executed: 0,
            pump_steps: 0,
            finished: false,
            outcome: None,
            detail: String::new(),
            lines: Vec::new(),
            choice_log: Vec::new(),
            pending_choice: None,
            stub_log: Vec::new(),
            visual_ops: Vec::new(),
            opcode_counts: BTreeMap::new(),
            unknown_opcodes: Vec::new(),
            files_visited: vec![eve_file],
            eve_file_loads: 0,
            clamp_events: BTreeMap::new(),
            parse_failures: Vec::new(),
            jumped: false,
        };
        vm.enter_entry(entry)?;
        vm.frames.push(EveFrame {
            file_index,
            entry,
            return_pc: None,
        });
        // C6: FUN_00413b60 event-entry seeding — the native sim loop writes
        // script variable 0 = DAT_0051d260 (date/period) and variable 1 =
        // DAT_0051d264 before the interpreter runs. The zeroed-sim C4/C5
        // boot left both zero; injected sim state now seeds them, which is
        // the execution-coherent input the event scripts branch on.
        vm.vars[0] = vm.sim.date_period;
        vm.vars[1] = vm.sim.date_secondary;
        Ok(vm)
    }

    /// Switch execution to an entry of the current file, resetting pc.
    /// Mirrors FUN_00413b00's direct base/ip write.
    fn enter_entry(&mut self, entry: usize) -> Result<()> {
        let eve_entry = self
            .document
            .entries
            .get(entry)
            .ok_or_else(|| EthornellError::Parse(format!(
                "eve entry {entry} outside table of {}",
                self.document.count
            )))?;
        match parse_eve_entry(&eve_entry.words) {
            Ok(instructions) => {
                self.instructions = instructions;
            }
            Err(err) => {
                // The corpus has exactly one malformed entry (comeve.dat
                // entry 10, unreferenced). Retail would execute the raw
                // words blindly; the headless lane fails visibly if entry
                // execution is actually attempted, with the anomaly noted.
                self.parse_failures
                    .push(format!("{} entry {entry}: {err}", self.eve_file));
                return parse_error(format!("unparseable eve entry {entry}: {err}"));
            }
        }
        self.entry_index = entry;
        self.pc = 0;
        Ok(())
    }

    /// Load a different heroine eve+mes pair (the cross-file binding).
    fn load_file(&mut self, stem_index: usize) -> Result<()> {
        let stem = COMIC99_HEROINE_STEMS
            .get(stem_index)
            .copied()
            .ok_or_else(|| EthornellError::Parse(format!("heroine file index {stem_index} out of range")))?;
        let (eve_file, document) = self.provider.load_eve(stem)?;
        let (_, mes) = self.provider.load_mes(stem)?;
        self.eve_file = eve_file.clone();
        self.stem = stem.to_string();
        self.document = document;
        self.mes = mes;
        self.file_index = stem_index;
        self.eve_file_loads += 1;
        if !self.files_visited.contains(&eve_file) {
            self.files_visited.push(eve_file);
        }
        Ok(())
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn outcome(&self) -> Option<&str> {
        self.outcome.as_deref()
    }

    pub fn instructions_executed(&self) -> u64 {
        self.instructions_executed
    }

    pub fn lines(&self) -> &[EveTextLine] {
        &self.lines
    }

    pub fn pending_choice(&self) -> Option<&EveChoicePresentation> {
        self.pending_choice.as_ref()
    }

    /// Answer the pending choice, resuming execution. Retail writes the
    /// selected index to +0x94ea0 (the op-21 compare input).
    pub fn select_choice(&mut self, index: usize) {
        if let Some(mut choice) = self.pending_choice.take() {
            let selected = if choice.rows.is_empty() {
                0
            } else {
                index.min(choice.rows.len() - 1)
            };
            choice.selected = selected;
            self.choice_result = selected as u32;
            self.choice_log.push(choice);
        }
    }

    fn finish(&mut self, outcome: &str, detail: &str) {
        self.finished = true;
        self.outcome = Some(outcome.to_string());
        self.detail = detail.to_string();
    }

    fn record_stub(&mut self, opcode: u32, args: &[u32], note: &str) {
        if self.stub_log.len() < self.config.evidence_line_cap {
            self.stub_log.push(EveStubbedCall {
                eve_file: self.eve_file.clone(),
                entry: self.entry_index,
                word_offset: self.pc,
                opcode,
                args: args.to_vec(),
                note: note.to_string(),
            });
        }
    }

    fn clamp_event(&mut self, key: &str) {
        *self.clamp_events.entry(key.to_string()).or_insert(0) += 1;
    }

    /// Emit a semantic visual/audio operation for the compositor (C5).
    fn visual_op(&mut self, op: EveVisualOp) {
        if self.visual_ops.len() < self.config.evidence_line_cap {
            self.visual_ops.push(op);
        }
    }

    /// The retail RNG — FUN_004511c0. Linear congruential generator:
    /// state = state * 0x343fd + 0x269ec3, returns (state >> 16) & 0x7fff.
    /// Used by op-77 for the wipe-mode re-randomization.
    fn rng_next(&mut self) -> u32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(0x343fd)
            .wrapping_add(0x269ec3);
        (self.rng_state >> 16) & 0x7fff
    }

    /// Jump within the current entry: pc = word target (FUN_00413e40's
    /// `base + target*4` write).
    fn jump(&mut self, target: u32) {
        self.pc = target as usize;
        self.jumped = true;
    }

    /// FUN_00441960 three-way object compare — delegated to the sim-state
    /// model (C6). Returns 0 when equal, 1 when param < object, 2 when
    /// param > object (2 - (param < obj)).
    fn object_compare(&self, index: u32, value: u32) -> u32 {
        self.sim.object_compare(index, value)
    }

    /// FUN_00441580 all-slots monotone scan — delegated to the sim-state
    /// model (C6).
    fn object_scan_max(&self, index: u32) -> u32 {
        self.sim.object_scan_max(index)
    }

    /// Execute one opcode at the current pc. Returns Ok(true) while
    /// execution can continue, Ok(false) when stopped (finished or parked
    /// at a choice).
    pub fn step(&mut self) -> Result<bool> {
        if self.finished {
            return Ok(false);
        }
        if self.pending_choice.is_some() {
            return Ok(false);
        }
        if self.instructions_executed >= self.config.max_instructions {
            self.finish("instruction-limit", "instruction budget exhausted");
            return Ok(false);
        }
        if self.pump_steps >= self.config.max_pump_steps {
            self.finish("pump-limit", "pump budget exhausted");
            return Ok(false);
        }
        if self.wait_frames > 0 {
            self.wait_frames -= 1;
            self.pump_steps += 1;
            return Ok(true);
        }
        // Resolve the current pc to a parsed instruction. pc is a word
        // index inside the entry; the parsed list is dense over words, so
        // scan positions are aligned — use a binary search over start_word.
        let idx = match self
            .instructions
            .binary_search_by_key(&self.pc, |ins| ins.start_word)
        {
            Ok(i) => i,
            Err(_) => {
                self.finish(
                    "pc-misaligned",
                    "pc landed off an instruction boundary — branch target or table defect",
                );
                return Ok(false);
            }
        };
        let instruction = self.instructions[idx].clone();
        let opcode = instruction.opcode;
        let ops = instruction.operands.clone();
        self.instructions_executed += 1;
        self.pump_steps += 1;
        *self.opcode_counts.entry(opcode).or_insert(0) += 1;
        // Default next pc: end of this instruction.
        let next_pc = instruction.end_word();
        self.jumped = false;

        macro_rules! arg {
            ($n:expr) => {
                ops.get($n).copied().unwrap_or(0)
            };
        }
        macro_rules! var_read {
            ($i:expr) => {
                self.vars.get($i as usize).copied().unwrap_or(0)
            };
        }
        macro_rules! global_read {
            ($i:expr) => {
                self.globals.get($i as usize).copied().unwrap_or(0)
            };
        }

        match opcode {
            0 => {
                // EV_END: full display cleanup and interpreter return.
                // Headless: the program session is over.
                self.finish("ev-end", "opcode 0 interpreter return reached");
                return Ok(false);
            }
            71 | 111 => {
                // Entry terminator family: pop the call frame or finish at
                // the root frame. Retail's frame object restores heroine
                // file + entry + return word pc. The terminator trailing
                // zero padding word (corpus shape 71/111 followed by 0) is
                // never reached because execution leaves the frame here.
                if self.frames.len() > 1 {
                    // The current frame is top-of-stack; pop it and restore
                    // the caller's position.
                    self.frames.pop();
                    if let Some(caller) = self.frames.last().cloned() {
                        if caller.file_index != self.file_index {
                            self.load_file(caller.file_index)?;
                        }
                        let return_pc = caller.return_pc.unwrap_or(0);
                        self.enter_entry(caller.entry)?;
                        self.pc = return_pc;
                        return Ok(true);
                    }
                }
                self.finish(
                    "frame-end",
                    "entry terminator at the root frame (sim-handoff boundary)",
                );
                return Ok(false);
            }
            20 => {
                // EV_CHOICE: count N then N mes-row ids; menu display;
                // result to +0x94ea0. Headless parks for the driver.
                let count = arg!(0) as usize;
                let mut rows = Vec::new();
                let mut row_ids = Vec::new();
                for i in 0..count {
                    let row_id = arg!(1 + i);
                    row_ids.push(row_id);
                    rows.push(
                        self.mes
                            .row_text(row_id as usize)
                            .unwrap_or_else(|| format!("<row {row_id} out of range>")),
                    );
                }
                self.pending_choice = Some(EveChoicePresentation {
                    eve_file: self.eve_file.clone(),
                    entry: self.entry_index,
                    word_offset: instruction.start_word,
                    rows,
                    row_ids,
                    selected: 0,
                });
                // Advance past the choice before parking so resumption
                // continues at the next instruction.
                self.pc = next_pc;
                return Ok(false);
            }
            21 => {
                // EV_JZ_CHOICE: if choice-result == a jump word b.
                if self.choice_result == arg!(0) {
                    self.jump(arg!(1));
                }
            }
            30 => {
                // EV_JMP unconditional.
                self.jump(arg!(0));
            }
            31 => {
                // EV_CALL: call entry a in the current heroine file.
                if self.frames.len() >= self.config.max_call_depth {
                    self.finish("call-depth", "call depth budget exhausted");
                    return Ok(false);
                }
                let target = arg!(0) as usize;
                // Update the caller frame's continuation to the instruction
                // AFTER the call, then push the callee frame.
                if let Some(caller) = self.frames.last_mut() {
                    caller.return_pc = Some(next_pc);
                }
                self.enter_entry(target)?;
                self.frames.push(EveFrame {
                    file_index: self.file_index,
                    entry: target,
                    return_pc: None,
                });
                return Ok(true);
            }
            32 => {
                // EV_CALL2 (cross-file): heroine file a, entry b.
                if self.frames.len() >= self.config.max_call_depth {
                    self.finish("call-depth", "call depth budget exhausted");
                    return Ok(false);
                }
                let file = arg!(0) as usize;
                let entry = arg!(1) as usize;
                if let Some(caller) = self.frames.last_mut() {
                    caller.return_pc = Some(next_pc);
                }
                self.load_file(file)?;
                self.enter_entry(entry)?;
                self.frames.push(EveFrame {
                    file_index: file,
                    entry,
                    return_pc: None,
                });
                return Ok(true);
            }
            33 => {
                // EV_LOOPCALL: store continuation word pc then call entry a
                // in the current file (the frame object records the
                // continuation inside the callee for loop-control forms).
                if self.frames.len() >= self.config.max_call_depth {
                    self.finish("call-depth", "call depth budget exhausted");
                    return Ok(false);
                }
                let target = arg!(0) as usize;
                if let Some(caller) = self.frames.last_mut() {
                    caller.return_pc = Some(next_pc);
                }
                self.enter_entry(target)?;
                self.frames.push(EveFrame {
                    file_index: self.file_index,
                    entry: target,
                    return_pc: None,
                });
                return Ok(true);
            }
            34 => {
                // EV_CALL3: frame-pushing cross-file call with continuation
                // record (heroine file a, entry b).
                if self.frames.len() >= self.config.max_call_depth {
                    self.finish("call-depth", "call depth budget exhausted");
                    return Ok(false);
                }
                let file = arg!(0) as usize;
                let entry = arg!(1) as usize;
                if let Some(caller) = self.frames.last_mut() {
                    caller.return_pc = Some(next_pc);
                }
                self.load_file(file)?;
                self.enter_entry(entry)?;
                self.frames.push(EveFrame {
                    file_index: file,
                    entry,
                    return_pc: None,
                });
                return Ok(true);
            }
            35 => {
                // EV_RET: pop frame, return. Same terminator semantics as
                // op 71/111 in the simplified headless frame model.
                if self.frames.len() > 1 {
                    self.frames.pop();
                    if let Some(caller) = self.frames.last().cloned() {
                        if caller.file_index != self.file_index {
                            self.load_file(caller.file_index)?;
                        }
                        let return_pc = caller.return_pc.unwrap_or(0);
                        self.enter_entry(caller.entry)?;
                        self.pc = return_pc;
                        return Ok(true);
                    }
                }
                self.finish("frame-end", "return at the root frame");
                return Ok(false);
            }
            36 => {
                // EV_PUSHRET_JMP: record continuation then jump within the
                // current entry. Headless: the continuation bookkeeping is
                // internal; jump dominates.
                self.jump(arg!(0));
            }
            323 => {
                // EV_EVENTJMP: if vars[a] == b then load heroine eve file by
                // the CURRENT file context and call entry c — the
                // cross-file event binding. FUN_00413e40 evidence: the
                // file switch preserves the frame; entry c is called in the
                // NEW file.
                let var = arg!(0);
                let value = arg!(1);
                if var_read!(var) == value {
                    let entry = arg!(2) as usize;
                    if let Some(caller) = self.frames.last_mut() {
                        caller.return_pc = Some(next_pc);
                    }
                    // Retail reloads when the heroine index changes. In the
                    // event-driven corpus the target heroine is the current
                    // heroine-context index (+0x9f220 already switched); the
                    // conditional call executes within whatever file is
                    // loaded after the retail context update. Headless
                    // stays in-file (the corpus's dominant pattern), which
                    // is the documented approximation.
                    self.enter_entry(entry)?;
                    self.frames.push(EveFrame {
                        file_index: self.file_index,
                        entry,
                        return_pc: None,
                    });
                    return Ok(true);
                }
            }

            // ---- Variable/flag family ----
            16 => {
                // EV_SETGLOBAL: global[a] = b.
                let idx = arg!(0) as usize;
                if idx < self.globals.len() {
                    self.globals[idx] = arg!(1);
                }
            }
            4 => {
                // EV_FLAG_INC: global[a] += b clamp 100 (FUN_00432c60).
                let idx = arg!(0) as usize;
                if idx < self.globals.len() {
                    let cur = self.globals[idx];
                    let inc = arg!(1);
                    let next = if 100u32.wrapping_sub(inc) < cur {
                        self.clamp_event("flag-inc-100");
                        100
                    } else {
                        cur.wrapping_add(inc)
                    };
                    self.globals[idx] = next.min(100);
                    if cur + inc > 100 && inc <= 100 {
                        // Already counted via the saturating path above when
                        // the subtraction branch fired; count the simple
                        // overflow shape too.
                    }
                }
            }
            5 => {
                // EV_FLAG_DEC: global[a] -= b clamp 0 (FUN_00432c90).
                let idx = arg!(0) as usize;
                if idx < self.globals.len() {
                    let cur = self.globals[idx];
                    let dec = arg!(1);
                    let next = if dec < cur {
                        cur - dec
                    } else {
                        if cur != 0 {
                            self.clamp_event("flag-dec-0");
                        }
                        0
                    };
                    self.globals[idx] = next;
                }
            }
            6 => {
                let idx = arg!(0) as usize;
                if idx < self.globals.len() {
                    if self.globals[idx] >= 100 {
                        self.clamp_event("flag-inc1-100");
                    }
                    self.globals[idx] = (self.globals[idx] + 1).min(100);
                }
            }
            7 => {
                let idx = arg!(0) as usize;
                if idx < self.globals.len() {
                    if self.globals[idx] == 0 {
                        self.clamp_event("flag-dec1-0");
                    }
                    self.globals[idx] = self.globals[idx].saturating_sub(1);
                }
            }
            300 | 301 => {
                // EV_SETVAR/EV_SETVAR2: vars[a] = b. Case 300/301 share the
                // same store tail in retail.
                let idx = arg!(0) as usize;
                if idx < self.vars.len() {
                    self.vars[idx] = arg!(1);
                }
            }
            302 => {
                let idx = arg!(0) as usize;
                if idx < self.vars.len() {
                    self.vars[idx] = 0;
                }
            }
            303 => {
                let idx = arg!(0) as usize;
                if idx < self.vars.len() {
                    if self.vars[idx] >= 100 {
                        self.clamp_event("var-inc1-100");
                    }
                    self.vars[idx] = (self.vars[idx] + 1).min(100);
                }
            }
            304 => {
                let idx = arg!(0) as usize;
                if idx < self.vars.len() {
                    if self.vars[idx] == 0 {
                        self.clamp_event("var-dec1-0");
                    }
                    self.vars[idx] = self.vars[idx].saturating_sub(1);
                }
            }
            305 => {
                let idx = arg!(0) as usize;
                if idx < self.vars.len() {
                    let cur = self.vars[idx];
                    let inc = arg!(1);
                    if (cur as u64) + (inc as u64) > 100 {
                        self.clamp_event("var-inc-100");
                    }
                    self.vars[idx] = (cur + inc).min(100);
                }
            }
            306 => {
                let idx = arg!(0) as usize;
                if idx < self.vars.len() {
                    let cur = self.vars[idx];
                    let dec = arg!(1);
                    if dec >= cur && cur != 0 {
                        self.clamp_event("var-dec-0");
                    }
                    self.vars[idx] = cur.saturating_sub(dec);
                }
            }
            63 => {
                // EV_3F: persistent[a] = b (+0x94cd4 space — the scene-
                // select input store).
                let idx = arg!(0) as usize;
                if idx < self.persistent.len() {
                    self.persistent[idx] = arg!(1);
                }
            }
            64 => {
                // EV_40: engine state dword write — DAT_0051ef34 mirror
                // (the +0x94d90 copy in the interpreter state). Input to
                // the op-41 remap, bustup character-2 adjustment, op-600
                // pair selection — emitted for the compositor.
                self.engine_state_64 = arg!(0);
                self.visual_op(EveVisualOp::EngineFlag { value: arg!(0) });
            }
            65 => {
                self.engine_state_65 = arg!(0);
                self.record_stub(opcode, &ops, "engine state dword write (op 65) — +0x94d94 mirror");
            }

            // ---- Conditional branches: vars compare family ----
            315..=320 => {
                let var = var_read!(arg!(0));
                let value = arg!(1);
                let jump = match opcode {
                    315 => var == value,
                    316 => var != value,
                    317 => var <= value,
                    318 => var >= value,
                    319 => var > value,
                    320 => var < value,
                    _ => unreachable!(),
                };
                if jump {
                    self.jump(arg!(2));
                }
            }

            // ---- Object-compare family (FUN_00441960 three-way) ----
            // 451/457: jump if compare result != 0 (object != value)
            451 | 457 => {
                if self.object_compare(arg!(0), arg!(1)) != 0 {
                    self.jump(arg!(2));
                }
            }
            // 452/458: jump if compare result < 2 (object >= value)
            452 | 458 => {
                if self.object_compare(arg!(0), arg!(1)) < 2 {
                    self.jump(arg!(2));
                }
            }
            // 453/459: jump if compare result in {0, 2} (object <= value)
            453 | 459 => {
                let r = self.object_compare(arg!(0), arg!(1));
                if r == 0 || r == 2 {
                    self.jump(arg!(2));
                }
            }
            // 454/460: jump if compare result == 1 (object > value)
            454 | 460 => {
                if self.object_compare(arg!(0), arg!(1)) == 1 {
                    self.jump(arg!(2));
                }
            }
            // 455/461: jump if compare result == 2 (object < value)
            455 | 461 => {
                if self.object_compare(arg!(0), arg!(1)) == 2 {
                    self.jump(arg!(2));
                }
            }
            // 456: jump if object-scan-max(a) == 0 — width-3, third operand
            // is the target (FUN_00441580 scan over slots).
            456 => {
                if self.object_scan_max(arg!(0)) == 0 {
                    self.jump(arg!(2));
                }
            }
            // 462: jump if scan result == 0, negated edge per the
            // LAB_0041514c fall-through shape: scan==0 → no jump.
            462 => {
                if self.object_scan_max(arg!(0)) != 0 {
                    self.jump(arg!(2));
                }
            }
            // 463/467: compare against globals[b]; jump if equal (r==0).
            463 | 467 => {
                if self.object_compare(arg!(0), global_read!(arg!(1))) == 0 {
                    self.jump(arg!(2));
                }
            }
            // 464/468: compare against globals[b]; jump if r != 0.
            464 | 468 => {
                if self.object_compare(arg!(0), global_read!(arg!(1))) != 0 {
                    self.jump(arg!(2));
                }
            }
            // 465/469: compare against globals[b]; jump if r in {0,1}
            // (object >= value).
            465 | 469 => {
                let r = self.object_compare(arg!(0), global_read!(arg!(1)));
                if r == 0 || r == 1 {
                    self.jump(arg!(2));
                }
            }
            // 466: compare against globals[b]; jump if r == 1.
            466 => {
                if self.object_compare(arg!(0), global_read!(arg!(1))) == 1 {
                    self.jump(arg!(2));
                }
            }
            // 470-475: width-2 compares against DAT_0051eaa8 (engine state
            // compare input — the sim date/period value in retail).
            470 => {
                if self.sim.compare_value == arg!(0) {
                    self.jump(arg!(1));
                }
            }
            471 => {
                if self.sim.compare_value != arg!(0) {
                    self.jump(arg!(1));
                }
            }
            472 => {
                if arg!(0) <= self.sim.compare_value {
                    self.jump(arg!(1));
                }
            }
            473 => {
                if self.sim.compare_value <= arg!(0) {
                    self.jump(arg!(1));
                }
            }
            474 => {
                if arg!(0) < self.sim.compare_value {
                    self.jump(arg!(1));
                }
            }
            475 => {
                if self.sim.compare_value < arg!(0) {
                    self.jump(arg!(1));
                }
            }
            // 480-485: counter-compare family (FUN_004405e0 — index of the
            // first threshold table entry strictly below the object count;
            // headless exposes it as a stubbed zero input with state).
            480 => {
                if self.sim.counter_value() == arg!(0) {
                    self.jump(arg!(1));
                }
            }
            481 => {
                if self.sim.counter_value() != arg!(0) {
                    self.jump(arg!(1));
                }
            }
            482 => {
                if arg!(0) <= self.sim.counter_value() {
                    self.jump(arg!(1));
                }
            }
            483 => {
                if self.sim.counter_value() <= arg!(0) {
                    self.jump(arg!(1));
                }
            }
            484 => {
                if arg!(0) < self.sim.counter_value() {
                    self.jump(arg!(1));
                }
            }
            485 => {
                if self.sim.counter_value() < arg!(0) {
                    self.jump(arg!(1));
                }
            }

            // ---- Text/display family ----
            51 | 55 => {
                // EV_MSG / EV_MSG_WAIT: display mes row a. FUN_00415eb0
                // evidence: the row id is consumed through the already-read
                // tracking table; the print machine draws text and the
                // interpreter continues — the blocking is in the display
                // state, not the opcode stream.
                let row = arg!(0);
                self.emit_text(row as i64, opcode, false);
            }
            54 => {
                // EV_MSG_VAR: display mes row vars[a].
                let row = var_read!(arg!(0));
                self.emit_text(row as i64, opcode, false);
            }
            100 => {
                // EV_TEXTMODE: +0x94d98 = a; FUN_0041fc70/1fca0 display-side
                // reconfiguration — headless keeps the bookkeeping.
                self.text_mode = arg!(0);
            }
            101 => {
                // EV_TEXTCLEAR: text window state clear — no-op headless.
            }
            102 => {
                // EV_66: text system op, 2 corpus uses — pass-through.
            }
            40 => {
                // EV_SCENE_BEGIN: full display cleanup + scene load through
                // FUN_0041a8a0 (background/scene id a). C5: emits the
                // compositor op.
                self.scene_flag = arg!(0);
                self.visual_op(EveVisualOp::SceneBegin { scene: arg!(0) });
            }
            41 => {
                // EV_SCENE2: event-CG cel load through FUN_0041aa70
                // (character a, scene b, variant c — the "%s%02d_%d.grp"
                // EventCG.pak resolution). Interpreter evidence: FUN_00416db0
                // runs first (the CG-mode unlock record — sim-side, C6) and
                // the visual load follows.
                self.visual_op(EveVisualOp::EventCel {
                    character: arg!(0),
                    scene: arg!(1),
                    variant: arg!(2),
                });
            }
            42 => {
                // EV_SCENE3: event-CG cel with the slide-in animation param
                // d (FUN_0041bc00). Slide collapsed headless.
                self.visual_op(EveVisualOp::EventCelSlide {
                    character: arg!(0),
                    scene: arg!(1),
                    variant: arg!(2),
                    slide: arg!(3),
                });
            }
            43 => {
                // EV_2B: cel slide-in animation FUN_0041bcc0 (0→0x1e0).
                self.visual_op(EveVisualOp::CelSlide {
                    direction: "in".to_string(),
                });
            }
            44 => {
                // EV_2C: cel slide-out animation FUN_0041bd30 (0x1e0→0).
                self.visual_op(EveVisualOp::CelSlide {
                    direction: "out".to_string(),
                });
            }
            45 => {
                // EV_2D: event-cel crossfade swap FUN_0041c3f0 — 7-frame
                // blend to the new cel, collapsed headless.
                self.visual_op(EveVisualOp::EventCelSwap {
                    character: arg!(0),
                    scene: arg!(1),
                    variant: arg!(2),
                });
            }
            46 => {
                // EV_2E: cel brightness slide FUN_0041ca20 — animation
                // ramping object +0x34 from a toward b by step (op-47's
                // local_868 input). Collapsed headless.
                self.visual_op(EveVisualOp::CelBrightness {
                    from: arg!(0),
                    to: arg!(1),
                    step: self.scene_flag,
                });
            }
            47 => {
                // sets interpreter-local flag consumed by op-46 scene ops.
                self.scene_flag = arg!(0);
            }
            50 => {
                // EV_32: message-window system op FUN_0041ed00 — no window
                // state headless.
            }
            52 | 53 => {
                // text-window ops FUN_004201e0/004201c0 — no-op headless.
            }
            60 => {
                // EV_3C: cleanup + screen refresh — the display-list reset
                // plus scene-object visibility flip in retail. C5 emits the
                // compositor cleanup.
                self.visual_op(EveVisualOp::DisplayCleanup);
            }
            61 | 66 => {
                // EV_LOADSCENE / EV_42: bustup load + slide-in transition.
                // FUN_00416070 resolves (character a, scene b) into the
                // bustup variant through the op-63 persistent override or
                // the sim-state switch; nonzero return gates the transition
                // (FUN_00415be0 slide-in for op-61).
                self.visual_op(EveVisualOp::Bustup {
                    character: arg!(0),
                    scene: arg!(1),
                    transition: "slide-in".to_string(),
                    persistent_override: self
                        .persistent
                        .get(arg!(0) as usize)
                        .copied()
                        .unwrap_or(0),
                });
            }
            62 => {
                // EV_3E: bustup load variant + crossfade (FUN_00415d80).
                self.visual_op(EveVisualOp::Bustup {
                    character: arg!(0),
                    scene: arg!(1),
                    transition: "crossfade".to_string(),
                    persistent_override: self
                        .persistent
                        .get(arg!(0) as usize)
                        .copied()
                        .unwrap_or(0),
                });
            }
            70 => {
                // EV_46: FUN_00433f00 kind 5 — palette realize + fade toward
                // black (the menu/transition dimming family).
                self.visual_op(EveVisualOp::ScreenEffect {
                    effect: "fade-to-black".to_string(),
                    operand: 5,
                });
            }
            72 => {
                // EV_48: FUN_00433f40 kind 5 — fade toward white flash.
                self.visual_op(EveVisualOp::ScreenEffect {
                    effect: "fade-to-white".to_string(),
                    operand: 5,
                });
            }
            73 => {
                // EV_49: FUN_00434020 kind 5 — fade restore toward the
                // natural palette.
                self.visual_op(EveVisualOp::ScreenEffect {
                    effect: "fade-restore".to_string(),
                    operand: 5,
                });
            }
            76 => {
                // EV_4C (C6-corrected): the ADV→sim mode-transition
                // wipe-out, NOT a sim gameplay screen. The reversed
                // evidence is a directional wipe-out animation dispatched
                // on the engine mode byte (interpreter+8): modes 0-5,7 →
                // FUN_0044fd20/0044fc40/0044fda0/0044fee0/00450020/
                // 004500b0/0044fbb0 — 9-step directional wipes. The
                // compositor models the final faded-to-mode state. The
                // gameplay screens proper are the op-490 sub-dispatch.
                self.visual_op(EveVisualOp::SimModeWipeOut {
                    mode: self.wipe_mode,
                });
            }
            77 => {
                // EV_4D (C6-corrected): the sim→ADV mode-transition
                // reinit + wipe-in. Retail resets the bustup/cel layer
                // state (interpreter+0x11c/+0x120 zeroed, the +0x94cd0
                // double-buffer flip), then re-randomizes the wipe
                // selector (rng % 6 → interpreter+8) and plays the
                // wipe-in animation (FUN_0044fc80/0044fbf0/0044fd50/
                // 0044fde0/0044ffd0/00450060/0044fb60). Headless models
                // the re-randomization through the deterministic rng and
                // emits the wipe-in for the compositor.
                self.wipe_mode = self.rng_next() % 6;
                self.visual_op(EveVisualOp::SimModeWipeIn {
                    mode: self.wipe_mode,
                });
            }
            78 | 79 => {
                // EV_4E/EV_4F: parameterized palette effects — FUN_00433f00/
                // 00433f40 with the operand as the effect kind.
                self.visual_op(EveVisualOp::ScreenEffect {
                    effect: if opcode == 78 { "fade-to-black-param" } else { "fade-to-white-param" }
                        .to_string(),
                    operand: arg!(0),
                });
            }
            80 => {
                // EV_50: conditional timed wait — FUN_00433050(ms) unless the
                // scene-viewed flag for the current heroine/entry pair is
                // set. Timed-wait class; recorded as a visual op.
                self.visual_op(EveVisualOp::TimedWait { frames: arg!(0) });
            }
            81 => {
                // EV_51: FUN_00433170 — the skip/confirm keywait loop.
                // Interactive blocking input; headless passes through.
            }
            90 => {
                // EV_5A: timed wait frames (FUN_004460f0 — virtual frame
                // countdown; headless consumes pump steps).
                self.wait_frames = arg!(0);
                self.visual_op(EveVisualOp::TimedWait { frames: arg!(0) });
            }
            91 => {
                // EV_5B: timed wait on variable operand.
                self.wait_frames = var_read!(arg!(0));
                self.visual_op(EveVisualOp::TimedWait {
                    frames: var_read!(arg!(0)),
                });
            }
            110 => {
                // EV_6E: MCI music command FUN_00421300 — CD/audio playback
                // control with the command operand.
                self.visual_op(EveVisualOp::MusicCommand { command: arg!(0) });
            }
            112 => {
                // EV_70: PCM sound effect FUN_00421cb0 — loads/queues
                // sound.pak pcm_%02d.wav through the waveOut chain.
                self.visual_op(EveVisualOp::SoundEffect { effect: arg!(0) });
            }
            113 => {
                // EV_71: terminal sound cleanup FUN_00421d40.
                self.visual_op(EveVisualOp::SoundCleanup);
            }
            600 => {
                // EV_258: FUN_00416910 — ending-CG pair load for heroine a
                // through EventCG.pak with the heroine-special naming rules.
                self.visual_op(EveVisualOp::EndingCg { heroine: arg!(0) });
            }
            601 => {
                // EV_259: FUN_00442e40 system op on the text-window object —
                // display flush; headless no-op.
            }
            700 => {
                // EV_2BC (C6-corrected): money increment by the
                // schedule-pay table — FUN_00440610(money,
                // DAT_004727c0[(schedule_slot + daytype*8)]). The schedule
                // selection inputs (DAT_0051ebe8 slot, DAT_0051eacc
                // daytype) are native-screen state the bytecode does not
                // carry; the headless lane models the zeroed-selection
                // index (table[0] = 19500) and records the assumption.
                // The exact clamp semantics (money cap 9,000,000) are
                // applied through the sim-state model.
                let pay = crate::comic99sim::COMIC99_SCHEDULE_PAY_TABLE[0];
                let clamped = self.sim.op14_money_inc(pay);
                if clamped {
                    self.clamp_event("op700-money-cap");
                }
                self.visual_op(EveVisualOp::SimStatMutation {
                    opcode,
                    amount: pay,
                    stat_a: self.sim.stat_a,
                    stat_b: self.sim.stat_b,
                    stat_c: self.sim.stat_c,
                    stat_d: self.sim.stat_d,
                    money: self.sim.money,
                });
                self.record_stub(opcode, &ops, "money += schedule-pay table[zeroed-selection] (FUN_00440610 + DAT_004727c0) — schedule-slot input is native-screen state, zero-index modeled");
            }
            701 => {
                // EV_2BD: +0x94d98 = a (text-mode variant, no display call).
                self.text_mode = arg!(0);
            }
            490 => {
                // EV_1EA: FUN_00416630 — the master native-screen dispatch
                // (0..0x31 sub-cases: save/load/config/backlog/cgmode/
                // schedule-edit/stat-screens). Native screens are C6;
                // record and continue with the neutral outcome.
                self.record_stub(
                    opcode,
                    &ops,
                    "native screen dispatch (FUN_00416630 sub-dispatch) — sim/system screen, C6 stub",
                );
            }
            500 => {
                self.flag_500 = true;
            }
            501 => {
                self.flag_501 = true;
            }
            1 => {
                // FUN_00422570 sound stepper — advances the music/sequence
                // position state machine a times.
                self.visual_op(EveVisualOp::SoundStep { count: arg!(0) });
            }
            2 | 3 => {
                // counter inc/dec on DAT_0051eaa0 (schedule/event counter).
                self.record_stub(opcode, &ops, "engine counter inc/dec (DAT_0051eaa0 family) — sim-side state");
            }
            8 | 9 | 10 | 11 | 14 | 15 => {
                // object-system mutations on DAT_0051ea38 — C6 implemented.
                // These write the raising-sim stat/money dwords with the
                // exact retail clamp semantics (FUN_00432c60/00432c90):
                //   op 8  FUN_00440da0: stat_a += a clamp 99
                //   op 9  FUN_00440e20: stat_b += a clamp 99
                //   op 10 FUN_00440d00: stat_c += a clamp 99
                //   op 11 FUN_00440e90: stat_d += a clamp 99
                //   op 14 FUN_00440610: money  += a clamp 9,000,000
                //   op 15 FUN_00440630: money  -= a clamp 0
                // The schedule-history side effects (the +0x508 event
                // record ring) are native-screen bookkeeping, not
                // execution-coherent — recorded as a sim mutation event.
                let amount = arg!(0);
                let clamped = match opcode {
                    8 => self.sim.op8_stat_a_inc(amount),
                    9 => self.sim.op9_stat_b_inc(amount),
                    10 => self.sim.op10_stat_c_inc(amount),
                    11 => self.sim.op11_stat_d_inc(amount),
                    14 => self.sim.op14_money_inc(amount),
                    _ => self.sim.op15_money_dec(amount),
                };
                if clamped {
                    self.clamp_event(match opcode {
                        8 => "op8-stat-a-cap",
                        9 => "op9-stat-b-cap",
                        10 => "op10-stat-c-cap",
                        11 => "op11-stat-d-cap",
                        14 => "op14-money-cap",
                        _ => "op15-money-floor",
                    });
                }
                self.visual_op(EveVisualOp::SimStatMutation {
                    opcode,
                    amount,
                    stat_a: self.sim.stat_a,
                    stat_b: self.sim.stat_b,
                    stat_c: self.sim.stat_c,
                    stat_d: self.sim.stat_d,
                    money: self.sim.money,
                });
            }
            _ => {
                if !self.unknown_opcodes.contains(&opcode) {
                    self.unknown_opcodes.push(opcode);
                }
                // Unknown opcodes halt visibly rather than guessing widths —
                // but the width table is corpus-complete, so this is
                // unreachable for in-corpus execution.
                if eve_opcode_width_static(opcode).is_none() {
                    self.finish(
                        "unknown-opcode",
                        "opcode outside the recovered width table",
                    );
                    return Ok(false);
                }
            }
        }

        if self.jumped {
            // pc already set by the jump; validate alignment lazily on the
            // next step (misalignment is an execution error there).
            if self.pc as usize >= self.instructions.last().map(|i| i.end_word()).unwrap_or(0)
                && self.pc != 0
            {
                // Jumped past the end of the entry — retail would read
                // whatever follows in memory; headless fails visibly.
                self.finish("jump-out-of-range", "branch target past end of entry");
                return Ok(false);
            }
        } else {
            self.pc = next_pc;
        }
        Ok(true)
    }

    fn emit_text(&mut self, row: i64, opcode: u32, wait_variant: bool) {
        if self.lines.len() >= self.config.evidence_line_cap {
            return;
        }
        let (text, metadata, voice) = if row >= 0 {
            match self.mes.rows.get(row as usize) {
                Some(bytes) => (
                    leaflegacy_formats::mes_row_text(bytes),
                    self.mes.row_metadata(row as usize),
                    self.mes.row_voice(row as usize).flatten(),
                ),
                None => (format!("<row {row} out of range>"), None, None),
            }
        } else {
            (format!("<negative row {row}>"), None, None)
        };
        // C8: the retail voice linkage. A voiced row starts the waveOut
        // voice channel alongside the print — emit the semantic op before
        // the line so stream order matches the retail choreography.
        if let Some(member) = &voice {
            self.visual_op(EveVisualOp::VoiceStart {
                member: member.clone(),
                row,
            });
        }
        self.lines.push(EveTextLine {
            eve_file: self.eve_file.clone(),
            entry: self.entry_index,
            word_offset: self.pc,
            opcode,
            row_index: row,
            text,
            row_metadata: metadata,
            voice_member: if metadata.is_some() { Some(voice) } else { None },
            text_mode: self.text_mode,
            wait_variant,
        });
    }

    /// Run the VM to a stop condition with automatic choice answering.
    pub fn run(mut self) -> Result<EveBootReport> {
        loop {
            if !self.step()? {
                if self.pending_choice.is_some() {
                    let choice_index = self.config.choice_index;
                    self.select_choice(choice_index);
                    continue;
                }
                break;
            }
        }
        Ok(EveBootReport {
            outcome: self.outcome.clone().unwrap_or_else(|| "exhausted".to_string()),
            detail: self.detail.clone(),
            boot_file: self.files_visited.first().cloned().unwrap_or_default(),
            archive_sha256: self.provider.archive_sha256(),
            instructions: self.instructions_executed,
            pump_steps: self.pump_steps,
            text_lines: self.lines.len(),
            choices: self.choice_log.len(),
            eve_file_loads: self.eve_file_loads,
            stubbed_calls: self.stub_log.len(),
            lines: self.lines,
            choice_log: self.choice_log,
            stub_log: self.stub_log,
            visual_ops: self.visual_ops,
            opcode_counts: self.opcode_counts,
            unknown_opcodes: self.unknown_opcodes,
            files_visited: self.files_visited,
            clamp_events: self.clamp_events,
            parse_failures: self.parse_failures,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a synthetic PAK1-v2 archive in memory carrying one heroine
    /// pair: asaeve.dat + asames.mes, with scripts exercising the core
    /// execution families.
    fn build_test_archive(script: &[u32], rows: &[&str]) -> Vec<u8> {
        // eve: 1 entry = the script words.
        let entry_count = 1u32;
        let mut eve = entry_count.to_le_bytes().to_vec();
        eve.extend_from_slice(&0u32.to_le_bytes()); // entry 0 at word 0
        for w in script {
            eve.extend_from_slice(&w.to_le_bytes());
        }
        // mes: count rows — the C8-corrected layout: text-length table,
        // voice-length table, and the voice bytes embedded after each
        // row's text. Test rows are unvoiced: voice string is the lone
        // NUL byte (length 1), matching the corpus's unvoiced shape.
        let mut mes = (rows.len() as u32).to_le_bytes().to_vec();
        let mut offsets = Vec::new();
        let mut text_lengths = Vec::new();
        let mut voice_lengths = Vec::new();
        let mut region: Vec<u8> = Vec::new();
        for row in rows {
            offsets.push(region.len() as u32);
            let text_len = row.len() as u32 + 1;
            text_lengths.push(text_len);
            voice_lengths.push(1u32);
            region.extend_from_slice(row.as_bytes());
            region.push(0);
            region.push(0); // empty voice string (lone NUL)
        }
        for offset in &offsets {
            mes.extend_from_slice(&offset.to_le_bytes());
        }
        for len in &text_lengths {
            mes.extend_from_slice(&len.to_le_bytes());
        }
        for len in &voice_lengths {
            mes.extend_from_slice(&len.to_le_bytes());
        }
        mes.extend_from_slice(&region);

        fn literal_compressed(payload: &[u8]) -> Vec<u8> {
            let mut stream = Vec::new();
            for chunk in payload.chunks(8) {
                let control = if chunk.len() >= 8 {
                    0xffu8
                } else {
                    ((1u16 << chunk.len()) - 1) as u8
                };
                stream.push(control);
                stream.extend_from_slice(chunk);
            }
            let compressed_size = (stream.len() + 8) as u32;
            let mut stored = compressed_size.to_le_bytes().to_vec();
            stored.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            stored.extend_from_slice(&stream);
            stored
        }

        let members: Vec<(&str, Vec<u8>)> = vec![
            ("asaeve.dat", literal_compressed(&eve)),
            ("asames.mes", literal_compressed(&mes)),
        ];
        let count = members.len() as u32;
        let mut archive = count.to_le_bytes().to_vec();
        let mut position = 4 + members.len() * 28;
        let mut payload = Vec::new();
        let mut table = Vec::new();
        for (name, bytes) in &members {
            let mut name_field = [0u8; 16];
            for (i, b) in name.as_bytes().iter().enumerate() {
                name_field[i] = *b;
            }
            table.extend_from_slice(&name_field);
            table.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            table.extend_from_slice(&1u32.to_le_bytes()); // compression 1
            table.extend_from_slice(&(position as u32).to_le_bytes());
            position += bytes.len();
            payload.extend_from_slice(bytes);
        }
        archive.extend_from_slice(&table);
        archive.extend_from_slice(&payload);
        archive
    }

    fn provider_for(script: &[u32], rows: &[&str]) -> Pak1EventProvider {
        let archive_bytes = build_test_archive(script, rows);
        let parsed = parse_pak1v2(&archive_bytes).unwrap();
        Pak1EventProvider {
            path: PathBuf::from("<memory>"),
            data: Arc::new(archive_bytes),
            archive: Arc::new(parsed),
        }
    }

    fn run_script(script: &[u32], rows: &[&str]) -> EveBootReport {
        let provider = provider_for(script, rows);
        let vm = EveVm::new(provider, "asa", 0, EveVmConfig::default()).unwrap();
        vm.run().unwrap()
    }

    #[test]
    fn boot_text_terminator() {
        // 40,8 / 70 / 101 / 51,0 / 51,1 / 71 / 0 — open scene, print two
        // rows, terminate.
        let script: Vec<u32> = vec![40, 8, 70, 101, 51, 0, 51, 1, 71, 0];
        let report = run_script(&script, &["first row", "second row"]);
        assert_eq!(report.outcome, "frame-end");
        assert_eq!(report.lines.len(), 2);
        assert_eq!(report.lines[0].text, "first row");
        assert_eq!(report.lines[1].text, "second row");
        assert_eq!(report.lines[0].row_index, 0);
        assert_eq!(report.lines[1].row_index, 1);
    }

    #[test]
    fn variable_arithmetic_clamps() {
        // 300,0,99 / 303,0 (→100) / 303,0 (clamped at 100) / 305,0,50
        // (clamped) / 71.
        let script: Vec<u32> = vec![300, 0, 99, 303, 0, 303, 0, 305, 0, 50, 71, 0];
        let provider = provider_for(&script, &[]);
        let mut vm = EveVm::new(provider, "asa", 0, EveVmConfig::default()).unwrap();
        while vm.step().unwrap() {}
        assert_eq!(vm.vars[0], 100);
        assert!(*vm.clamp_events.get("var-inc-100").unwrap_or(&0) >= 1);
    }

    #[test]
    fn global_flag_dec_clamps_zero() {
        // 16,0,3 / 7,0 / 7,0 / 7,0 / 7,0 (fourth dec clamps) / 71
        let script: Vec<u32> = vec![16, 0, 3, 7, 0, 7, 0, 7, 0, 7, 0, 71, 0];
        let provider = provider_for(&script, &[]);
        let mut vm = EveVm::new(provider, "asa", 0, EveVmConfig::default()).unwrap();
        while vm.step().unwrap() {}
        assert_eq!(vm.globals[0], 0);
        assert!(*vm.clamp_events.get("flag-dec1-0").unwrap_or(&0) >= 1);
    }

    #[test]
    fn conditional_branch_eq() {
        // 300,0,5 / 315,0,5,target / 51,0 / target: 51,1 / 71
        // target word: instruction layout —
        // w0:300 w3:315 w7:51 w9:51 w11:71 w12:0
        // 315 jumps to w9 (second msg) when vars[0]==5.
        let script: Vec<u32> = vec![300, 0, 5, 315, 0, 5, 9, 51, 0, 51, 1, 71, 0];
        let report = run_script(&script, &["skipped", "taken"]);
        assert_eq!(report.lines.len(), 1);
        assert_eq!(report.lines[0].text, "taken");
    }

    #[test]
    fn unconditional_jump() {
        // 30,target / 51,0 / target(w5): 51,1 / 71
        let script: Vec<u32> = vec![30, 5, 51, 0, 0, 51, 1, 71, 0];
        let report = run_script(&script, &["skipped", "taken"]);
        assert_eq!(report.lines.len(), 1);
        assert_eq!(report.lines[0].text, "taken");
    }

    #[test]
    fn object_compare_three_way() {
        // objects are zero by default. 451,obj,val,target jumps when
        // compare != 0. objects[0]==0, val 1 → param 1 > obj 0 → r=2 →
        // jump taken. Layout: w0:451(4 words) w4:51 w6:51 w8:71
        let script: Vec<u32> = vec![451, 0, 1, 6, 51, 0, 51, 1, 71, 0];
        let report = run_script(&script, &["not-taken", "taken"]);
        assert_eq!(report.lines[0].text, "taken");
        // 452 with the same ordering: r=2, 452 requires r<2 → NOT taken.
        let script2: Vec<u32> = vec![452, 0, 1, 6, 51, 0, 51, 1, 71, 0];
        let report2 = run_script(&script2, &["not-taken", "taken"]);
        assert_eq!(report2.lines[0].text, "not-taken");
    }

    #[test]
    fn choice_parks_and_branches() {
        // 20,2,rowA,rowB / 21,0,t0 / 21,1,t1 / t0: 51,2 / 71 / t1: 51,3 / 71
        // layout: w0:20(w1..4) w5:21 w8:21 w11:51 w13:71 w14:51 w16:71
        // choice 0 → t0 = w11; choice auto-selects index 0.
        // layout: w0:20+3ops(w0-3) w4:21+2(w4-6) w7:21+2(w7-9) w10:51+1
        // w12:71 w13:0 w14:51+1 w16:71 w17:0 — t0=w10, t1=w14.
        let script: Vec<u32> = vec![
            20, 2, 0, 1, 21, 0, 10, 21, 1, 14, 51, 2, 71, 0, 51, 3, 71, 0,
        ];
        let report = run_script(&script, &["choose-a", "choose-b", "path-a", "path-b"]);
        assert_eq!(report.choices, 1);
        assert_eq!(report.choice_log[0].rows, vec!["choose-a", "choose-b"]);
        assert_eq!(report.lines.len(), 1);
        assert_eq!(report.lines[0].text, "path-a");
    }

    #[test]
    fn choice_one_index_selects_second_path() {
        let script: Vec<u32> = vec![
            20, 2, 0, 1, 21, 0, 10, 21, 1, 14, 51, 2, 71, 0, 51, 3, 71, 0,
        ];
        let provider = provider_for(&script, &["choose-a", "choose-b", "path-a", "path-b"]);
        let config = EveVmConfig {
            choice_index: 1,
            ..EveVmConfig::default()
        };
        let vm = EveVm::new(provider, "asa", 0, config).unwrap();
        let report = vm.run().unwrap();
        assert_eq!(report.lines.len(), 1);
        assert_eq!(report.lines[0].text, "path-b");
    }

    #[test]
    fn msg_var_reads_variable() {
        // 300,0,1 / 54,0 / 71 — vars[0]=1 then display row vars[0]=row 1.
        let script: Vec<u32> = vec![300, 0, 1, 54, 0, 71, 0];
        let report = run_script(&script, &["row-zero", "row-one"]);
        assert_eq!(report.lines.len(), 1);
        assert_eq!(report.lines[0].text, "row-one");
    }

    #[test]
    fn call_and_return_nested() {
        // entry layout requires two entries; build a two-entry archive.
        // entry0: 31,1 / 51,0 / 71 / 0 — call entry 1, print row 0 after.
        // entry1: 51,1 / 35 — print row 1, return.
        let entry0: Vec<u32> = vec![31, 1, 51, 0, 71, 0];
        let entry1: Vec<u32> = vec![51, 1, 35];
        let mut eve = 2u32.to_le_bytes().to_vec();
        eve.extend_from_slice(&0u32.to_le_bytes());
        eve.extend_from_slice(&(entry0.len() as u32).to_le_bytes());
        for w in entry0.iter().chain(entry1.iter()) {
            eve.extend_from_slice(&w.to_le_bytes());
        }
        let rows: [&str; 2] = ["after-return", "inside-callee"];
        let mut mes = (rows.len() as u32).to_le_bytes().to_vec();
        let mut region: Vec<u8> = Vec::new();
        let mut offsets = Vec::new();
        for row in rows {
            offsets.push(region.len() as u32);
            region.extend_from_slice(row.as_bytes());
            region.push(0);
            region.push(0); // empty voice string (lone NUL) — C8 layout
        }
        for offset in &offsets {
            mes.extend_from_slice(&offset.to_le_bytes());
        }
        for row in rows {
            mes.extend_from_slice(&(row.len() as u32 + 1).to_le_bytes());
        }
        for _ in rows {
            mes.extend_from_slice(&1u32.to_le_bytes());
        }
        mes.extend_from_slice(&region);

        fn literal_compressed(payload: &[u8]) -> Vec<u8> {
            let mut stream = Vec::new();
            for chunk in payload.chunks(8) {
                let control = if chunk.len() >= 8 {
                    0xffu8
                } else {
                    ((1u16 << chunk.len()) - 1) as u8
                };
                stream.push(control);
                stream.extend_from_slice(chunk);
            }
            let compressed_size = (stream.len() + 8) as u32;
            let mut stored = compressed_size.to_le_bytes().to_vec();
            stored.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            stored.extend_from_slice(&stream);
            stored
        }
        let members: Vec<(&str, Vec<u8>)> = vec![
            ("asaeve.dat", literal_compressed(&eve)),
            ("asames.mes", literal_compressed(&mes)),
        ];
        let count = members.len() as u32;
        let mut archive = count.to_le_bytes().to_vec();
        let mut position = 4 + members.len() * 28;
        let mut payload = Vec::new();
        let mut table = Vec::new();
        for (name, bytes) in &members {
            let mut name_field = [0u8; 16];
            for (i, b) in name.as_bytes().iter().enumerate() {
                name_field[i] = *b;
            }
            table.extend_from_slice(&name_field);
            table.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            table.extend_from_slice(&1u32.to_le_bytes());
            table.extend_from_slice(&(position as u32).to_le_bytes());
            position += bytes.len();
            payload.extend_from_slice(bytes);
        }
        archive.extend_from_slice(&table);
        archive.extend_from_slice(&payload);
        let parsed = parse_pak1v2(&archive).unwrap();
        let provider = Pak1EventProvider {
            path: PathBuf::from("<memory>"),
            data: Arc::new(archive),
            archive: Arc::new(parsed),
        };
        let vm = EveVm::new(provider, "asa", 0, EveVmConfig::default()).unwrap();
        let report = vm.run().unwrap();
        assert_eq!(report.lines.len(), 2);
        assert_eq!(report.lines[0].text, "inside-callee");
        assert_eq!(report.lines[1].text, "after-return");
        assert_eq!(report.outcome, "frame-end");
    }
}
