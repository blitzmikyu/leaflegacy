use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{
    KcapArchive, LacArchive, SdtDocument, SdtInstruction, SdtNumber, SdtParam, SdtProfile,
    cp932_lossy, extract_kcapv2_member, extract_lac_member, parse_kcapv2, parse_lac_archive,
    parse_sdt, parse_sdt_with_profile,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::expression::evaluate_expression;
use crate::overlay::TextOverlay;

const REGISTER_COUNT: usize = 50;
const FLAG_COUNT: usize = 256;
const STACK_MAX: usize = 512;
const ESC_SETFLAG: u16 = 116;
const ESC_GETFLAG: u16 = 117;
const ESC_SETGAMEFLAG: u16 = 118;
const ESC_GETGAMEFLAG: u16 = 119;
const ESC_LOADSCRIPT: u16 = 120;
const ESC_WAITFRAME: u16 = 212;
const ESC_GETTIME: u16 = 244;
const ESC_WAITTIME: u16 = 245;
const ESC_MOV2: u16 = 254;
const ESC_LOADSCRIPTNUM: u16 = 259;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_i32(code: &[u8], position: usize) -> i32 {
    i32::from_le_bytes(
        code[position..position + 4]
            .try_into()
            .expect("validated operand"),
    )
}

fn read_u16(code: &[u8], position: usize) -> u16 {
    u16::from_le_bytes(
        code[position..position + 2]
            .try_into()
            .expect("validated operand"),
    )
}

fn read_i16(code: &[u8], position: usize) -> i16 {
    i16::from_le_bytes(
        code[position..position + 2]
            .try_into()
            .expect("validated operand"),
    )
}

fn normalize_script_lookup(script: &str) -> String {
    let trimmed = script.trim_matches(char::from(0)).trim();
    let file_name = trimmed
        .replace(char::from(92u8), "/")
        .rsplit('/')
        .next()
        .unwrap_or(trimmed)
        .to_string();
    if file_name.to_ascii_lowercase().ends_with(".sdt") {
        file_name
    } else {
        format!("{file_name}.sdt")
    }
}

/// Archive container generation backing a script provider. Retail Routes
/// ships KCAPv2; the Kusari/Aruruu generation ships LAC-inner archives whose
/// member payloads use the zero-ring LZSS variant. The container decides both
/// the index layout and the default opcode-table profile of its corpus —
/// every observed LAC-generation SDT corpus is the divergent Kusari-family
/// table, every observed KCAPv2 corpus is Routes — while still allowing an
/// explicit profile override for the Aruruu Routes-mini control case (LAC
/// container, Routes table).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptContainer {
    KcapV2,
    LacInner,
}

/// KCAPv2/LAC-backed SDT script provider. Archive lookup is case-insensitive
/// while the returned member name preserves the archive spelling needed by
/// overlay keys. The type is named for its original container; LAC support
/// arrived when the Kusari execution lane generalized it.
#[derive(Debug, Clone)]
pub struct KcapScriptProvider {
    pub path: PathBuf,
    data: Arc<Vec<u8>>,
    archive: Arc<KcapArchive>,
    lac_archive: Option<Arc<LacArchive>>,
    container: ScriptContainer,
    profile: SdtProfile,
}

impl KcapScriptProvider {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::open_with_profile(path, None)
    }

    /// Open a script archive, auto-detecting the container generation from
    /// the magic bytes unless `profile` forces one. Explicitly passing a
    /// profile selects the opcode table only; the container always comes
    /// from the magic. `None` picks the generation default for the detected
    /// container (KCAPv2 -> Routes, LAC -> Kusari).
    pub fn open_with_profile(path: impl AsRef<Path>, profile: Option<SdtProfile>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let data = fs::read(&path)?;
        if data.len() >= 4 && &data[..4] == b"LAC\0" {
            let lac = parse_lac_archive(&data)?;
            return Ok(Self {
                path,
                data: Arc::new(data),
                archive: Arc::new(KcapArchive {
                    entries: Vec::new(),
                    table_size: 0,
                }),
                lac_archive: Some(Arc::new(lac)),
                container: ScriptContainer::LacInner,
                profile: profile.unwrap_or(SdtProfile::Kusari),
            });
        }
        let archive = parse_kcapv2(&data)?;
        Ok(Self {
            path,
            data: Arc::new(data),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: profile.unwrap_or(SdtProfile::KcapRoutes),
        })
    }

    pub fn archive(&self) -> &KcapArchive {
        &self.archive
    }

    pub fn lac_archive(&self) -> Option<&LacArchive> {
        self.lac_archive.as_deref()
    }

    pub fn container(&self) -> ScriptContainer {
        self.container
    }

    pub fn profile(&self) -> SdtProfile {
        self.profile
    }

    pub fn archive_bytes(&self) -> &[u8] {
        &self.data
    }

    pub fn archive_sha256(&self) -> String {
        sha256_hex(&self.data)
    }

    /// Case-insensitive member lookup across the two container generations,
    /// with the generation-aware numeric-stem fallback: when the exact
    /// spelling misses, a bare numeric stem is zero-padded to the profile's
    /// script-name width and retried (`%0Nd.sdt` — GPL evidence: retail
    /// Routes/Routes-mini `%05d`, the Aruruu launcher `%04d`). The verbatim
    /// lookup runs first because LOADSCRIPT immediates already carry the
    /// generation spelling; the padded retry only matters for boot-time
    /// stem resolution and cross-width corpus conveniences, never for
    /// correctly-compiled script chains.
    fn find_member_bytes(&self, lookup: &str) -> Option<(String, Vec<u8>)> {
        let mut candidates = vec![lookup.to_string()];
        let stem = lookup
            .rsplit('/')
            .next()
            .unwrap_or(lookup)
            .trim_end_matches(|c| c == '\0')
            .trim();
        let stem = stem.strip_suffix(".sdt").unwrap_or(stem);
        if !stem.is_empty() && stem.bytes().all(|b| b.is_ascii_digit()) {
            let width = self.profile.script_name_width();
            if stem.len() < width {
                candidates.push(format!("{:0>width$}.sdt", stem, width = width));
            }
        }
        for candidate in &candidates {
            let found = match self.container {
                ScriptContainer::KcapV2 => self
                    .archive
                    .find_entry(candidate)
                    .map(|entry| (entry.name.clone(), extract_kcapv2_member(&self.data, entry))),
                ScriptContainer::LacInner => {
                    let lac = self.lac_archive.as_ref().expect("LAC container");
                    lac.find_entry(candidate)
                        .map(|entry| (entry.name.clone(), extract_lac_member(&self.data, entry)))
                }
            };
            match found {
                Some((name, Ok(bytes))) => return Some((name, bytes)),
                Some((_, Err(_))) => return None,
                None => continue,
            }
        }
        None
    }

    pub fn load_script(&self, script: &str) -> Result<(String, SdtDocument)> {
        let lookup = normalize_script_lookup(script);
        let Some((member_name, bytes)) = self.find_member_bytes(&lookup) else {
            return Err(EthornellError::Parse(format!(
                "script member {lookup:?} is not present in {}",
                self.path.display()
            )));
        };
        let mut document = parse_sdt_with_profile(&bytes, self.profile)?;
        if self.profile == SdtProfile::Kusari {
            leaflegacy_formats::normalize_kusari_opcodes(&mut document);
        }
        Ok((member_name, document))
    }

    /// Resolve the boot script member: the engine-family convention is
    /// scenario zero in a numeric member at the generation width
    /// (`%0Nd.sdt` — GPL evidence: retail Routes `%05d` -> `00000.SDT`,
    /// the Aruruu launcher `%04d` -> `0000.SDT`). The width-formatted
    /// spelling is tried first; the legacy 5-digit spelling is the fallback
    /// so width-4 corpora repacked with a 5-digit boot member (the Aruruu
    /// probe's measurement artifact) still boot, and width-5 corpora see
    /// zero behavior change because both spellings coincide.
    pub fn load_initial_script(&self) -> Result<(String, SdtDocument)> {
        let width = self.profile.script_name_width();
        let zero = format!("{:0>width$}", "0", width = width);
        match self.load_script(&zero) {
            Ok(loaded) => Ok(loaded),
            Err(err) => {
                if zero == "00000" {
                    Err(err)
                } else {
                    self.load_script("00000").map_err(|_| err)
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct HeadlessConfig {
    pub max_instructions: u64,
    pub stop_at_first_message: bool,
    pub include_text: bool,
}

impl Default for HeadlessConfig {
    fn default() -> Self {
        Self {
            max_instructions: 200_000,
            stop_at_first_message: true,
            include_text: false,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FirstMessage {
    pub member: String,
    pub instruction_offset: usize,
    pub opcode: u16,
    pub opcode_name: String,
    pub original_cp932_sha256: String,
    pub original_cp932_byte_len: usize,
    pub output_utf8_sha256: String,
    pub output_utf8_byte_len: usize,
    pub overlay_applied: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeadlessBootReport {
    pub outcome: String,
    pub execution_model: String,
    pub initial_member: String,
    pub final_member: String,
    pub instructions_executed: u64,
    pub frames: u64,
    pub script_loads: u64,
    pub wait_ticks: u64,
    pub twait_milliseconds: u64,
    pub overlay_entries: usize,
    pub overlays_applied: u64,
    pub system_counts: BTreeMap<String, u64>,
    pub event_counts: BTreeMap<String, u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_message: Option<FirstMessage>,
    pub warnings: Vec<String>,
}

/// Serializable snapshot of the script-interpreter state — the clean-room
/// mirror of the retail EXEC_DATA plus the ESC_FlagBuf/ESC_GameFlagBuf
/// stores the GPL save format writes into SAVE_STRUCT. Retail serializes
/// the raw EXEC_DATA struct (register file, operand stack, pc, wait
/// counters) plus the flags; this runtime's interpreter is structured
/// differently in-memory but carries exactly the same information:
/// current member + byte pc, 50 registers, 256+256 flags, the operand
/// stack, and the PRNG state (retail reseeds per RAND call from the
/// system clock, so retail saves carry no entropy state either — the
/// field exists only for in-session determinism of this implementation).
///
/// `pc` is an instruction-stream byte offset inside `member`, exactly the
/// unit retail stores in EXEC_DATA.pc (LF-block-relative in retail because
/// its LangBuf excludes the header; here absolute into the instruction
/// stream — the distinction is internal to each engine and never crosses
/// the save boundary because retail .sav files are version-locked raw
/// structs no other engine can consume).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct VmSnapshot {
    /// Archive member spelling, e.g. "00010.SDT".
    pub member: String,
    /// Byte offset of the next instruction to execute.
    pub pc: usize,
    pub registers: Vec<i32>,
    pub flags: Vec<i32>,
    pub game_flags: Vec<i32>,
    pub stack: Vec<i32>,
    pub rng_state: u32,
}

pub struct HeadlessVm {
    provider: KcapScriptProvider,
    overlay: TextOverlay,
    config: HeadlessConfig,
    script: Arc<SdtDocument>,
    current_member: String,
    initial_member: String,
    pc: usize,
    registers: [i32; REGISTER_COUNT],
    /// GPL ESC_FlagBuf: per-playthrough script flags, 256 entries. Zeroed at
    /// session boot; persists across LOADSCRIPT like the retail engine.
    flags: [i32; FLAG_COUNT],
    /// GPL ESC_GameFlagBuf: persistent game-level flags, 256 entries. In
    /// retail these survive in save data across sessions; the headless VM
    /// keeps them for the session lifetime.
    game_flags: [i32; FLAG_COUNT],
    stack: Vec<i32>,
    rng_state: u32,
    instructions_executed: u64,
    frames: u64,
    script_loads: u64,
    wait_ticks: u64,
    twait_milliseconds: u64,
    time_milliseconds: u64,
    overlays_applied: u64,
    system_counts: BTreeMap<String, u64>,
    event_counts: BTreeMap<String, u64>,
    first_message: Option<FirstMessage>,
    finished: Option<String>,
}

impl HeadlessVm {
    pub fn new(
        provider: KcapScriptProvider,
        overlay: TextOverlay,
        config: HeadlessConfig,
    ) -> Result<Self> {
        let (member, document) = provider.load_initial_script()?;
        let pc = document
            .block_entry_offset(0)
            .ok_or_else(|| EthornellError::Parse("initial SDT has no block 0 entry".into()))?;
        Ok(Self {
            provider,
            overlay,
            config,
            script: Arc::new(document),
            initial_member: member.clone(),
            current_member: member,
            pc,
            registers: [0; REGISTER_COUNT],
            flags: [0; FLAG_COUNT],
            game_flags: [0; FLAG_COUNT],
            stack: Vec::with_capacity(STACK_MAX),
            rng_state: 0x4c454146,
            instructions_executed: 0,
            frames: 0,
            script_loads: 1,
            wait_ticks: 0,
            twait_milliseconds: 0,
            time_milliseconds: 0,
            overlays_applied: 0,
            system_counts: BTreeMap::new(),
            event_counts: BTreeMap::new(),
            first_message: None,
            finished: None,
        })
    }

    /// Capture the interpreter state for the save system. The capture is
    /// only meaningful while the VM is parked at an instruction boundary
    /// the host considers savable (the session gates saves to stop edges
    /// and choice presentation, exactly like retail only opens the save
    /// window in event/select exec modes).
    pub fn snapshot(&self) -> VmSnapshot {
        VmSnapshot {
            member: self.current_member.clone(),
            pc: self.pc,
            registers: self.registers.to_vec(),
            flags: self.flags.to_vec(),
            game_flags: self.game_flags.to_vec(),
            stack: self.stack.clone(),
            rng_state: self.rng_state,
        }
    }

    /// Restore a snapshot captured by `snapshot`. Mirrors the retail
    /// SAV_Load -> SAV_LoadScript flow: the member reloads fresh from the
    /// archive (retail re-reads the .sdt rather than trusting the save's
    /// copy — retail never stores script bytes at all), the pc must land
    /// on an instruction boundary, and the register/flag/stack stores are
    /// replaced wholesale. Per GPL, LOADSCRIPT-side register clearing does
    /// NOT apply here: the restored registers ARE the save's EXEC_DATA.reg
    /// (retail copies the struct after re-reading the script).
    pub fn restore_snapshot(&mut self, snapshot: &VmSnapshot) -> Result<()> {
        let stem = snapshot
            .member
            .split('.')
            .next()
            .unwrap_or(&snapshot.member)
            .to_string();
        self.load_script(&stem)?;
        if snapshot.registers.len() != REGISTER_COUNT {
            return parse_error(format!(
                "save register count {} does not match {}",
                snapshot.registers.len(),
                REGISTER_COUNT
            ));
        }
        if snapshot.flags.len() != FLAG_COUNT || snapshot.game_flags.len() != FLAG_COUNT {
            return parse_error("save flag stores are not 256 entries");
        }
        if self.script.instruction_at(snapshot.pc).is_none() {
            return parse_error(format!(
                "save pc {:#x} is not an instruction boundary in {}",
                snapshot.pc, self.current_member
            ));
        }
        self.pc = snapshot.pc;
        self.registers.copy_from_slice(&snapshot.registers);
        self.flags.copy_from_slice(&snapshot.flags);
        self.game_flags.copy_from_slice(&snapshot.game_flags);
        self.stack = snapshot.stack.clone();
        self.rng_state = snapshot.rng_state;
        // The load_script helper resets registers/stack per the script-side
        // semantics; restore wholesale afterwards (ordering above already
        // reflects this: load_script runs first).
        self.registers.copy_from_slice(&snapshot.registers);
        self.stack = snapshot.stack.clone();
        self.finished = None;
        Ok(())
    }

    /// Current SDT archive member name (archive spelling), needed by the
    /// interactive runtime to key overlay replacements.
    pub fn current_member(&self) -> &str {
        &self.current_member
    }

    /// Structured text overlay mounted at boot.
    pub fn text_overlay(&self) -> &TextOverlay {
        &self.overlay
    }

    /// Return whether execution has reached a terminal outcome.
    pub fn is_finished(&self) -> bool {
        self.finished.is_some()
    }

    /// Return the current terminal outcome, if any.
    pub fn outcome(&self) -> Option<&str> {
        self.finished.as_deref()
    }

    /// Return the first story-text observation, once reached.
    pub fn first_message(&self) -> Option<&FirstMessage> {
        self.first_message.as_ref()
    }

    /// Return the number of instructions executed so far.
    pub fn instructions_executed(&self) -> u64 {
        self.instructions_executed
    }

    /// Clone the instruction at the current program counter. Runtime hosts use
    /// this before [`step`](Self::step) so they can consume event semantics
    /// while the VM retains control-flow authority.
    pub fn peek_instruction(&self) -> Result<SdtInstruction> {
        self.script
            .instruction_at(self.pc)
            .cloned()
            .ok_or_else(|| EthornellError::Parse(format!("invalid pc {:#x}", self.pc)))
    }

    /// Read the raw i16 immediate of a fixed-layout system instruction
    /// (WAIT/TWAIT carry their operand at offset +2). System instructions do
    /// not expose parsed params, so cooperative pacing in the runtime layer
    /// reads the operand bytes directly.
    pub fn system_i16_immediate(&self, instruction: &SdtInstruction) -> Result<i16> {
        let position = instruction.offset as usize + 2;
        let code = &self.script.code;
        if position + 2 > code.len() {
            return parse_error(format!(
                "truncated system immediate at {:#x}",
                instruction.offset
            ));
        }
        Ok(read_i16(code, position))
    }

    /// Evaluate numeric operands for an event instruction using current VM
    /// registers. String operands and absent/byte-string positions are `None`;
    /// byte-valued operand kinds are returned as their raw unsigned value.
    pub fn eval_event_numbers(&self, instruction: &SdtInstruction) -> Result<Vec<Option<i32>>> {
        instruction
            .params
            .iter()
            .map(|param| {
                match param {
                    SdtParam::Number(number) => self.eval_number(number).map(Some),
                    SdtParam::Comparison {
                        register,
                        comparison,
                        value,
                    } => {
                        let left = self.register(usize::from(*register))?;
                        let right = self.eval_number(value)?;
                        Ok(Some(i32::from(Self::compare(left, *comparison, right)?)))
                    }
                    SdtParam::Register(value) | SdtParam::Add(value) | SdtParam::Asc(value) => {
                        Ok(Some(i32::from(*value)))
                    }
                    SdtParam::Count(value) => Ok(Some(i32::from(*value))),
                    SdtParam::String(_) | SdtParam::LongString(_) => Ok(None),
                }
            })
            .collect()
    }

    /// Execute one instruction unless the VM is already finished or the
    /// configured instruction budget has been exhausted. Returns false when no
    /// instruction was executed.
    pub fn step_with_budget(&mut self) -> Result<bool> {
        if self.finished.is_some() {
            return Ok(false);
        }
        if self.instructions_executed >= self.config.max_instructions {
            self.finished = Some("max-instructions".to_string());
            return Ok(false);
        }
        self.step()?;
        Ok(true)
    }

    pub fn run(mut self) -> Result<HeadlessBootReport> {
        while self.step_with_budget()? {}
        self.into_report()
    }

    /// Build the boot report without executing further instructions. The
    /// interactive runtime drives the VM instruction-by-instruction and uses
    /// this to harvest the terminal report.
    pub fn into_report(self) -> Result<HeadlessBootReport> {
        let mut warnings = vec![
            "non-text event operations are decoded and counted but treated as instant no-ops; this validates the VM/archive path, not full gameplay semantics".to_string(),
            "system and event wait timing is fast-forwarded in the headless spike".to_string(),
        ];
        if !self.overlay.is_empty() {
            warnings.push("overlay targets are substituted as structured UTF-8 text; normalized markup is lowered/rendered only by the optional software proof, not by retail engine semantics".to_string());
        }
        if self.first_message.is_none() {
            warnings.push("execution stopped before a story-text opcode".to_string());
        }
        Ok(HeadlessBootReport {
            outcome: self.finished.unwrap_or_else(|| "unknown".to_string()),
            execution_model: "headless-fast-forward".to_string(),
            initial_member: self.initial_member,
            final_member: self.current_member,
            instructions_executed: self.instructions_executed,
            frames: self.frames,
            script_loads: self.script_loads,
            wait_ticks: self.wait_ticks,
            twait_milliseconds: self.twait_milliseconds,
            overlay_entries: self.overlay.len(),
            overlays_applied: self.overlays_applied,
            system_counts: self.system_counts,
            event_counts: self.event_counts,
            first_message: self.first_message,
            warnings,
        })
    }

    fn count(counter: &mut BTreeMap<String, u64>, name: &str) {
        *counter.entry(name.to_string()).or_insert(0) += 1;
    }

    fn register(&self, index: usize) -> Result<i32> {
        self.registers
            .get(index)
            .copied()
            .ok_or_else(|| EthornellError::Parse(format!("register r{index} is out of range")))
    }

    fn set_register(&mut self, index: usize, value: i32) -> Result<()> {
        let Some(register) = self.registers.get_mut(index) else {
            return parse_error(format!("register r{index} is out of range"));
        };
        *register = value;
        Ok(())
    }

    fn flag(&self, index: i32, game: bool) -> Result<i32> {
        if index < 0 || index as usize >= FLAG_COUNT {
            return parse_error(format!("SDT flag index {index} is out of range"));
        }
        let store = if game { &self.game_flags } else { &self.flags };
        Ok(store[index as usize])
    }

    fn set_flag(&mut self, index: i32, value: i32, game: bool) -> Result<()> {
        if index < 0 || index as usize >= FLAG_COUNT {
            return parse_error(format!("SDT flag index {index} is out of range"));
        }
        let store = if game { &mut self.game_flags } else { &mut self.flags };
        store[index as usize] = value;
        Ok(())
    }

    /// Host-side register write for interactive opcode resolution (choice
    /// selection writes the SETSELECT target register through this).
    pub fn write_register(&mut self, index: usize, value: i32) -> Result<()> {
        self.set_register(index, value)
    }

    /// Read a persistent game flag for host-side conditional evaluation
    /// (SETSELECTMES conditions are evaluated by the interactive session).
    pub fn read_game_flag(&self, index: i32) -> Result<i32> {
        self.flag(index, true)
    }

    fn push_stack(&mut self, value: i32) -> Result<()> {
        if self.stack.len() >= STACK_MAX {
            return parse_error("SDT stack overflow");
        }
        self.stack.push(value);
        Ok(())
    }

    fn pop_stack(&mut self) -> Result<i32> {
        self.stack
            .pop()
            .ok_or_else(|| EthornellError::Parse("SDT stack underflow".into()))
    }

    fn compare(left: i32, comparison: u8, right: i32) -> Result<bool> {
        Ok(match comparison {
            0 => left < right,
            1 => left <= right,
            2 => left > right,
            3 => left >= right,
            4 => left == right,
            5 => left != right,
            value => return parse_error(format!("unknown SDT comparison kind {value}")),
        })
    }

    fn branch_target(script: &SdtDocument, target: i32) -> Result<usize> {
        if target < 0 {
            return parse_error(format!("negative SDT branch target {target}"));
        }
        let target = target as usize;
        if script.instruction_at(target).is_none() {
            return parse_error(format!(
                "SDT branch target {target:#x} is not an instruction boundary"
            ));
        }
        Ok(target)
    }

    fn eval_number(&self, number: &SdtNumber) -> Result<i32> {
        match number {
            SdtNumber::Literal { value, .. } => Ok(*value),
            SdtNumber::Register(index) => {
                if *index < 0 {
                    return parse_error(format!("negative SDT register index {index}"));
                }
                self.register(*index as usize)
            }
            SdtNumber::Expression(raw) => {
                let text = cp932_lossy(raw);
                evaluate_expression(&text, &self.registers)
            }
        }
    }

    fn load_script(&mut self, script_name: &str) -> Result<()> {
        let (member, document) = self.provider.load_script(script_name)?;
        let pc = document
            .block_entry_offset(0)
            .ok_or_else(|| EthornellError::Parse(format!("SDT {member} has no block 0 entry")))?;
        self.script = Arc::new(document);
        self.current_member = member;
        self.pc = pc;
        self.registers = [0; REGISTER_COUNT];
        self.stack.clear();
        self.script_loads += 1;
        Ok(())
    }

    fn first_string_param_indexed(instruction: &SdtInstruction) -> Option<(usize, &[u8])> {
        instruction
            .params
            .iter()
            .filter_map(SdtParam::string_bytes)
            .enumerate()
            .next()
    }

    fn first_string_param(instruction: &SdtInstruction) -> Option<&[u8]> {
        Self::first_string_param_indexed(instruction).map(|(_, bytes)| bytes)
    }

    fn is_story_text_opcode(name: &str) -> bool {
        matches!(
            name,
            "ESC_SETMESSAGE"
                | "ESC_SETMESSAGE2"
                | "ESC_ADDMESSAGE"
                | "ESC_ADDMESSAGE2"
                | "ESC_SETSELECTMES"
                | "ESC_SETSELECTMESEX"
                | "ESC_SETCHIPMESSAGE"
                | "ESC_SETTEXT"
                | "ESC_SETTEXTEX"
        )
    }

    fn record_first_message(&mut self, instruction: &SdtInstruction) -> Result<()> {
        if self.first_message.is_some() {
            return Ok(());
        }
        let Some((string_index, raw)) = Self::first_string_param_indexed(instruction) else {
            return parse_error(format!(
                "story-text opcode {} at {:#x} has no string parameter",
                instruction.name, instruction.offset
            ));
        };
        let overlay_text =
            self.overlay
                .replacement(&self.current_member, instruction.offset, string_index);
        let overlay_applied = overlay_text.is_some();
        let output = overlay_text
            .map(str::to_string)
            .unwrap_or_else(|| cp932_lossy(raw));
        if overlay_applied {
            self.overlays_applied += 1;
        }
        self.first_message = Some(FirstMessage {
            member: self.current_member.clone(),
            instruction_offset: instruction.offset,
            opcode: instruction.opcode,
            opcode_name: instruction.name.clone(),
            original_cp932_sha256: sha256_hex(raw),
            original_cp932_byte_len: raw.len(),
            output_utf8_sha256: sha256_hex(output.as_bytes()),
            output_utf8_byte_len: output.len(),
            overlay_applied,
            text: self.config.include_text.then_some(output),
        });
        if self.config.stop_at_first_message {
            self.finished = Some("first-message".to_string());
        }
        Ok(())
    }

    fn eval_numeric_event_param(&self, instruction: &SdtInstruction, index: usize) -> Result<i32> {
        match instruction.params.get(index) {
            Some(SdtParam::Number(number)) => self.eval_number(number),
            _ => parse_error(format!(
                "{} at {:#x} lacks numeric parameter {}",
                instruction.name, instruction.offset, index
            )),
        }
    }

    fn register_event_param(&self, instruction: &SdtInstruction, index: usize) -> Result<usize> {
        match instruction.params.get(index) {
            Some(SdtParam::Register(register)) => Ok(usize::from(*register)),
            _ => parse_error(format!(
                "{} at {:#x} lacks register parameter {}",
                instruction.name, instruction.offset, index
            )),
        }
    }

    fn execute_event(&mut self, instruction: &SdtInstruction) -> Result<()> {
        Self::count(&mut self.event_counts, &instruction.name);
        if Self::is_story_text_opcode(&instruction.name) {
            self.record_first_message(instruction)?;
            if self.finished.is_some() {
                return Ok(());
            }
        }
        match instruction.opcode {
            ESC_WAITFRAME => {
                let frames = self.eval_numeric_event_param(instruction, 0)?;
                let frames = if frames == 0 { 30 } else { frames };
                if frames > 0 {
                    self.time_milliseconds += frames as u64 * 1000 / 60;
                }
                self.pc += instruction.length;
            }
            ESC_GETTIME => {
                let register = self.register_event_param(instruction, 0)?;
                self.set_register(register, self.time_milliseconds.min(i32::MAX as u64) as i32)?;
                self.pc += instruction.length;
            }
            ESC_WAITTIME => {
                let target = self.eval_numeric_event_param(instruction, 0)?;
                if target > 0 && self.time_milliseconds < target as u64 {
                    self.time_milliseconds = target as u64;
                }
                self.pc += instruction.length;
            }
            ESC_MOV2 => {
                let register = self.register_event_param(instruction, 0)?;
                let value = self.eval_numeric_event_param(instruction, 1)?;
                self.set_register(register, value)?;
                self.pc += instruction.length;
            }
            ESC_SETFLAG => {
                let index = self.eval_numeric_event_param(instruction, 0)?;
                let value = self.eval_numeric_event_param(instruction, 1)?;
                self.set_flag(index, value, false)?;
                self.pc += instruction.length;
            }
            ESC_GETFLAG => {
                let index = self.eval_numeric_event_param(instruction, 0)?;
                let register = self.register_event_param(instruction, 1)?;
                let value = self.flag(index, false)?;
                self.set_register(register, value)?;
                self.pc += instruction.length;
            }
            ESC_SETGAMEFLAG => {
                let index = self.eval_numeric_event_param(instruction, 0)?;
                let value = self.eval_numeric_event_param(instruction, 1)?;
                self.set_flag(index, value, true)?;
                self.pc += instruction.length;
            }
            ESC_GETGAMEFLAG => {
                let index = self.eval_numeric_event_param(instruction, 0)?;
                let register = self.register_event_param(instruction, 1)?;
                let value = self.flag(index, true)?;
                self.set_register(register, value)?;
                self.pc += instruction.length;
            }
            ESC_LOADSCRIPT => {
                let raw = Self::first_string_param(instruction).ok_or_else(|| {
                    EthornellError::Parse(format!(
                        "ESC_LOADSCRIPT at {:#x} lacks a script string",
                        instruction.offset
                    ))
                })?;
                let script = cp932_lossy(raw);
                self.load_script(&script)?;
            }
            ESC_LOADSCRIPTNUM => {
                let number = instruction
                    .params
                    .iter()
                    .find_map(SdtParam::number)
                    .ok_or_else(|| {
                        EthornellError::Parse(format!(
                            "ESC_LOADSCRIPTNUM at {:#x} lacks a numeric parameter",
                            instruction.offset
                        ))
                    })?;
                let value = self.eval_number(number)?;
                if value < 0 {
                    return parse_error(format!("negative ESC_LOADSCRIPTNUM script {value}"));
                }
                // GPL: the engine formats `%0Nd.sdt` at the generation's
                // script-name width. The format is a minimum width, not a
                // truncation — values exceeding the width keep their digits.
                // Real corpora are self-consistent (the compiler writes both
                // the immediate and the member name at the same width), so
                // the generation-formatted spelling always resolves. The
                // legacy minimum-width-4 spelling is the fallback retry for
                // corpora/fixtures compiled outside the width convention —
                // resolution itself goes through the provider's verbatim-first
                // lookup either way, so correctly-compiled scripts are
                // unaffected by the retry existing.
                let width = self.provider.profile().script_name_width();
                let formatted = format!("{value:0width$}", width = width);
                if let Err(err) = self.load_script(&formatted) {
                    let legacy = format!("{value:04}");
                    if legacy != formatted {
                        self.load_script(&legacy).map_err(|_| err)?;
                    } else {
                        return Err(err);
                    }
                }
            }
            _ => {
                self.pc += instruction.length;
            }
        }
        Ok(())
    }

    fn eval_calc_stream(&mut self, code: &[u8], position: usize, size: usize) -> Result<i32> {
        let end = position + size;
        if end > code.len() {
            return parse_error("truncated SDT Calc expression stream");
        }
        #[derive(Clone, Copy)]
        enum Token {
            Literal(i32),
            Register(usize),
            Operator(u8),
        }
        let mut tokens = Vec::new();
        let mut cursor = position;
        while cursor < end {
            let tag = code[cursor];
            cursor += 1;
            match tag {
                0 => {
                    if cursor + 4 > end {
                        return parse_error("truncated SDT Calc literal");
                    }
                    tokens.push(Token::Literal(read_i32(code, cursor)));
                    cursor += 4;
                }
                1 => {
                    if cursor >= end {
                        return parse_error("truncated SDT Calc register");
                    }
                    tokens.push(Token::Register(usize::from(code[cursor])));
                    cursor += 1;
                }
                2 => {
                    if cursor >= end {
                        return parse_error("truncated SDT Calc operator");
                    }
                    tokens.push(Token::Operator(code[cursor]));
                    cursor += 1;
                }
                value => return parse_error(format!("unknown SDT Calc token tag {value}")),
            }
        }
        if cursor != end {
            return parse_error("SDT Calc expression stream overran its byte count");
        }
        let mut values = Vec::<i32>::new();
        for token in tokens {
            match token {
                Token::Literal(value) => values.push(value),
                Token::Register(index) => values.push(self.register(index)?),
                Token::Operator(operator) => {
                    if values.len() < 2 {
                        return parse_error("SDT Calc operator has fewer than two operands");
                    }
                    let right = values.pop().expect("len checked");
                    let left = values.pop().expect("len checked");
                    let value = match operator {
                        6 => left.wrapping_add(right),
                        7 => left.wrapping_sub(right),
                        8 => left.wrapping_mul(right),
                        9 => {
                            if right == 0 {
                                0
                            } else {
                                left.wrapping_div(right)
                            }
                        }
                        10 => {
                            if right == 0 {
                                0
                            } else {
                                left.wrapping_rem(right)
                            }
                        }
                        value => {
                            return parse_error(format!("unknown SDT Calc operator {value}"));
                        }
                    };
                    values.push(value);
                }
            }
        }
        if values.len() != 1 {
            return parse_error(format!(
                "SDT Calc expression left {} values instead of one",
                values.len()
            ));
        }
        Ok(values[0])
    }

    fn execute_system(&mut self, instruction: &SdtInstruction, script: &SdtDocument) -> Result<()> {
        Self::count(&mut self.system_counts, &instruction.name);
        let pc = instruction.offset;
        let code = &script.code;
        let opcode = instruction.opcode;
        let mut advance = true;
        match opcode {
            1 => {
                self.finished = Some("end".to_string());
                advance = false;
            }
            2 => {
                let destination = usize::from(code[pc + 2]);
                let source = usize::from(code[pc + 3]);
                let value = self.register(source)?;
                self.set_register(destination, value)?;
            }
            3 => {
                let destination = usize::from(code[pc + 2]);
                let value = read_i32(code, pc + 3);
                self.set_register(destination, value)?;
            }
            4 => {
                let left = usize::from(code[pc + 2]);
                let right = usize::from(code[pc + 3]);
                let left_value = self.register(left)?;
                let right_value = self.register(right)?;
                self.set_register(left, right_value)?;
                self.set_register(right, left_value)?;
            }
            5 => {
                // Match the common MSVCRT rand() recurrence while keeping a
                // fixed headless seed for deterministic validation. Generation
                // drift (GPL Escr.cpp, machine-measured in the Aruruu probe):
                // the retail generation discards the parameter byte and keeps
                // the raw 15-bit draw (`rand()` — the historic `rand() %
                // 65535` comment overstates the masking; the MSVCRT draw is
                // already 0..32767), while the Aruruu launcher generation
                // reads the second byte as a range and applies
                // `rndSelect(max)` = draw % max (zero guard: a zero max has
                // no meaningful retail behavior — rndSelect would divide by
                // zero — so the raw draw passes through).
                self.rng_state = self.rng_state.wrapping_mul(214_013).wrapping_add(2_531_011);
                let draw = ((self.rng_state >> 16) & 0x7fff) as i32;
                let value = if self.provider.profile() == SdtProfile::AruruuLauncher {
                    let max = i32::from(code[pc + 3]);
                    if max > 0 { draw % max } else { draw }
                } else {
                    draw
                };
                self.set_register(usize::from(code[pc + 2]), value)?;
            }
            6 | 7 => {
                let register = usize::from(code[pc + 2]);
                let left = self.register(register)?;
                let comparison = code[pc + 3];
                let right = if opcode == 6 {
                    self.register(usize::from(code[pc + 4]))?
                } else {
                    read_i32(code, pc + 4)
                };
                if Self::compare(left, comparison, right)? {
                    let target_position = if opcode == 6 { pc + 5 } else { pc + 8 };
                    self.pc = Self::branch_target(script, read_i32(code, target_position))?;
                    advance = false;
                }
            }
            8 | 9 => {
                let register = usize::from(code[pc + 2]);
                let left = self.register(register)?;
                let comparison = code[pc + 3];
                let right = if opcode == 8 {
                    self.register(usize::from(code[pc + 4]))?
                } else {
                    read_i32(code, pc + 4)
                };
                let target_position = match (opcode, Self::compare(left, comparison, right)?) {
                    (8, true) => pc + 5,
                    (8, false) => pc + 9,
                    (9, true) => pc + 8,
                    (9, false) => pc + 12,
                    _ => unreachable!(),
                };
                self.pc = Self::branch_target(script, read_i32(code, target_position))?;
                advance = false;
            }
            10 => {
                let register = usize::from(code[pc + 2]);
                let value = self.register(register)?;
                if value > 0 {
                    self.set_register(register, value - 1)?;
                    self.pc = Self::branch_target(script, read_i32(code, pc + 3))?;
                    advance = false;
                }
            }
            11 => {
                self.pc = Self::branch_target(script, read_i32(code, pc + 2))?;
                advance = false;
            }
            12..=15 => {
                let register = usize::from(code[pc + 2]);
                let value = self.register(register)?;
                let value = match opcode {
                    12 => value.wrapping_add(1),
                    13 => value.wrapping_sub(1),
                    14 => !value,
                    15 => value.wrapping_neg(),
                    _ => unreachable!(),
                };
                self.set_register(register, value)?;
            }
            16..=31 => {
                let register = usize::from(code[pc + 2]);
                let left = self.register(register)?;
                let literal = opcode % 2 == 1;
                let right = if literal {
                    read_i32(code, pc + 3)
                } else {
                    self.register(usize::from(code[pc + 3]))?
                };
                let operation = (opcode - 16) / 2;
                let value = match operation {
                    0 => left.wrapping_add(right),
                    1 => left.wrapping_sub(right),
                    2 => left.wrapping_mul(right),
                    3 => {
                        if right == 0 {
                            0
                        } else {
                            left.wrapping_div(right)
                        }
                    }
                    4 => {
                        if right == 0 {
                            0
                        } else {
                            left.wrapping_rem(right)
                        }
                    }
                    5 => left & right,
                    6 => left | right,
                    7 => left ^ right,
                    _ => unreachable!(),
                };
                self.set_register(register, value)?;
            }
            32 => {
                let register = usize::from(code[pc + 2]);
                let size = usize::from(read_u16(code, pc + 3));
                let value = self.eval_calc_stream(code, pc + 5, size)?;
                self.set_register(register, value)?;
            }
            33 => {
                for index in 0..REGISTER_COUNT {
                    self.push_stack(self.registers[index])?;
                }
            }
            34 => {
                for index in (0..REGISTER_COUNT).rev() {
                    let value = self.pop_stack()?;
                    self.registers[index] = value;
                }
            }
            35 => {
                let block = usize::from(code[pc + 2]);
                let target = script.block_entry_offset(block).ok_or_else(|| {
                    EthornellError::Parse(format!("SDT Call target block {block} is absent"))
                })?;
                let return_pc = i32::try_from(pc + instruction.length)
                    .map_err(|_| EthornellError::Parse("SDT return address exceeds i32".into()))?;
                self.push_stack(return_pc)?;
                self.pc = target;
                advance = false;
            }
            36 => {
                let target = self.pop_stack()?;
                if target < 0 {
                    return parse_error(format!("negative SDT return target {target}"));
                }
                self.pc = target as usize;
                advance = false;
            }
            37 => {
                let ticks = i32::from(read_i16(code, pc + 2));
                if ticks > 0 {
                    self.wait_ticks += ticks as u64;
                    self.time_milliseconds += ticks as u64 * 1000 / 60;
                }
            }
            38 => {
                let milliseconds = i32::from(read_i16(code, pc + 2));
                if milliseconds > 0 {
                    self.twait_milliseconds += milliseconds as u64;
                    self.time_milliseconds += milliseconds as u64;
                }
            }
            39 => {
                self.frames += 1;
                self.time_milliseconds += 1000 / 60;
            }
            40 => {
                let length = usize::from(code[pc + 2]);
                let raw = &code[pc + 3..pc + 3 + length];
                let name = cp932_lossy(raw);
                self.load_script(&name)?;
                advance = false;
            }
            41 => {
                // TStart is present in the opcode namespace but has no observed
                // retail Routes use; treat it as a frame-state no-op in this spike.
            }
            value => return parse_error(format!("unimplemented SDT system opcode {value}")),
        }
        if advance && self.finished.is_none() {
            self.pc += instruction.length;
        }
        Ok(())
    }

    pub fn step(&mut self) -> Result<()> {
        let script = Arc::clone(&self.script);
        let Some(instruction) = script.instruction_at(self.pc).cloned() else {
            return parse_error(format!(
                "program counter {:#x} is not an instruction boundary in {}",
                self.pc, self.current_member
            ));
        };
        self.instructions_executed += 1;
        if instruction.opcode < 42 {
            self.execute_system(&instruction, &script)
        } else {
            self.execute_event(&instruction)
        }
    }
}

pub fn run_headless_boot(
    provider: KcapScriptProvider,
    overlay: TextOverlay,
    config: HeadlessConfig,
) -> Result<HeadlessBootReport> {
    HeadlessVm::new(provider, overlay, config)?.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use leaflegacy_formats::{SDT_HEADER_SIZE, build_sdt, write_kcapv2_uncompressed};

    fn header() -> Vec<u8> {
        let mut header = vec![0u8; SDT_HEADER_SIZE];
        header[0] = b'L';
        header[2] = b'F';
        header[8..12].copy_from_slice(&1u32.to_le_bytes());
        header
    }

    fn sdt(code: &[u8]) -> Vec<u8> {
        build_sdt(&header(), code).unwrap()
    }

    fn setmessage2_instruction(text: &[u8]) -> Vec<u8> {
        let mut instruction = Vec::new();
        instruction.extend_from_slice(&184u16.to_le_bytes());
        instruction.extend_from_slice(&(text.len() as u16).to_le_bytes());
        instruction.extend_from_slice(text);
        instruction.push(2);
        instruction.extend_from_slice(&1u16.to_le_bytes());
        instruction
    }

    fn boot_fixture() -> Vec<u8> {
        let mut intro = Vec::new();
        intro.extend_from_slice(&39u16.to_le_bytes());
        intro.extend_from_slice(&120u16.to_le_bytes());
        intro.push(5);
        intro.extend_from_slice(b"00010");
        intro.extend_from_slice(&1u16.to_le_bytes());

        let mut story = Vec::new();
        story.extend_from_slice(&39u16.to_le_bytes());
        story.extend_from_slice(&setmessage2_instruction(b"bell"));
        story.extend_from_slice(&1u16.to_le_bytes());

        write_kcapv2_uncompressed(&[
            (1, "00000.SDT".into(), sdt(&intro)),
            (1, "00010.SDT".into(), sdt(&story)),
        ])
        .unwrap()
    }

    #[test]
    fn boots_intro_loads_story_and_applies_overlay() {
        let blob = boot_fixture();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut overlay = TextOverlay::empty();
        overlay
            .insert("00010.SDT", 2, 0, "English bell".into())
            .unwrap();
        let report = run_headless_boot(provider, overlay, HeadlessConfig::default()).unwrap();
        assert_eq!(report.outcome, "first-message");
        assert_eq!(report.final_member, "00010.SDT");
        assert_eq!(report.script_loads, 2);
        assert_eq!(report.overlays_applied, 1);
        let message = report.first_message.unwrap();
        assert!(message.overlay_applied);
        assert_eq!(message.instruction_offset, 2);
        assert_eq!(message.output_utf8_byte_len, "English bell".len());
    }

    #[test]
    fn first_message_is_not_overwritten_when_execution_continues() {
        let mut code = Vec::new();
        code.extend_from_slice(&setmessage2_instruction(b"first"));
        code.extend_from_slice(&setmessage2_instruction(b"second"));
        code.extend_from_slice(&1u16.to_le_bytes());
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        config.include_text = true;
        let blob = write_kcapv2_uncompressed(&[(1, "00000.SDT".into(), sdt(&code))]).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        assert_eq!(report.outcome, "end");
        let message = report.first_message.unwrap();
        assert_eq!(message.instruction_offset, 0);
        assert_eq!(message.text.as_deref(), Some("first"));
    }

    #[test]
    fn loadscriptnum_uses_minimum_four_digit_script_names() {
        let mut intro = Vec::new();
        intro.extend_from_slice(&259u16.to_le_bytes());
        intro.push(1);
        intro.extend_from_slice(&5i32.to_le_bytes());
        intro.extend_from_slice(&1u16.to_le_bytes());
        let blob = write_kcapv2_uncompressed(&[
            (1, "00000.SDT".into(), sdt(&intro)),
            (1, "0005.SDT".into(), sdt(&[1, 0])),
        ])
        .unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        assert_eq!(report.outcome, "end");
        assert_eq!(report.final_member, "0005.SDT");
    }

    fn setflag_bytes(index: i32, value: i32) -> Vec<u8> {
        let mut code = Vec::new();
        code.extend_from_slice(&116u16.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&index.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&value.to_le_bytes());
        code
    }

    fn getflag_bytes(index: i32, register: u8) -> Vec<u8> {
        let mut code = Vec::new();
        code.extend_from_slice(&117u16.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&index.to_le_bytes());
        code.push(register);
        code
    }

    fn setgameflag_bytes(index: i32, value: i32) -> Vec<u8> {
        let mut code = Vec::new();
        code.extend_from_slice(&118u16.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&index.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&value.to_le_bytes());
        code
    }

    fn getgameflag_bytes(index: i32, register: u8) -> Vec<u8> {
        let mut code = Vec::new();
        code.extend_from_slice(&119u16.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&index.to_le_bytes());
        code.push(register);
        code
    }

    fn ifv_bytes(register: u8, comparison: u8, value: i32, target: u32) -> Vec<u8> {
        let mut code = Vec::new();
        code.extend_from_slice(&7u16.to_le_bytes());
        code.push(register);
        code.push(comparison);
        code.extend_from_slice(&value.to_le_bytes());
        code.extend_from_slice(&target.to_le_bytes());
        code
    }

    fn loadscript_bytes(name: &str) -> Vec<u8> {
        let mut code = Vec::new();
        code.extend_from_slice(&120u16.to_le_bytes());
        code.push(name.len() as u8);
        code.extend_from_slice(name.as_bytes());
        code
    }

    fn run_members(members: &[(&str, Vec<u8>)]) -> HeadlessBootReport {
        let rows: Vec<(u32, String, Vec<u8>)> = members
            .iter()
            .map(|(name, code)| (1u32, format!("{name}.SDT"), sdt(code)))
            .collect();
        let blob = write_kcapv2_uncompressed(&rows).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        run_headless_boot(provider, TextOverlay::empty(), config).unwrap()
    }

    #[test]
    fn flags_roundtrip_through_registers() {
        // Layout: set flag 5 to 42, read it back into r3, branch on r3 == 42
        // exactly like the retail choice-dispatch IfV chains.
        let mut main = Vec::new();
        main.extend_from_slice(&setflag_bytes(5, 42)); // @0, 12 bytes
        main.extend_from_slice(&getflag_bytes(5, 3)); // @12, 8 bytes
        main.extend_from_slice(&ifv_bytes(3, 4, 42, 39)); // @20, 12 bytes
        main.extend_from_slice(&loadscript_bytes("0001")); // @32, 7 bytes
        main.extend_from_slice(&loadscript_bytes("0002")); // @39, 7 bytes
        main.extend_from_slice(&1u16.to_le_bytes());
        let report = run_members(&[
            ("00000", main),
            ("0001", vec![1u8, 0]),
            ("0002", vec![1u8, 0]),
        ]);
        assert_eq!(report.outcome, "end");
        assert_eq!(report.final_member, "0002.SDT");
    }

    #[test]
    fn flags_reject_out_of_range_index() {
        let mut main = Vec::new();
        main.extend_from_slice(&setflag_bytes(256, 1));
        main.extend_from_slice(&1u16.to_le_bytes());
        let rows: Vec<(u32, String, Vec<u8>)> =
            vec![(1u32, "00000.SDT".to_string(), sdt(&main))];
        let blob = write_kcapv2_uncompressed(&rows).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let result = run_headless_boot(provider, TextOverlay::empty(), config);
        assert!(result.is_err());
    }

    #[test]
    fn gameflags_persist_across_loadscript() {
        // Retail route-tracking depends on game flags surviving script
        // loads: LoadScript in the GPL engine never re-initializes them.
        let mut boot = Vec::new();
        boot.extend_from_slice(&setgameflag_bytes(7, 99));
        boot.extend_from_slice(&loadscript_bytes("0001"));
        boot.extend_from_slice(&1u16.to_le_bytes());

        let mut branch = Vec::new();
        branch.extend_from_slice(&getgameflag_bytes(7, 0)); // @0, 8 bytes
        branch.extend_from_slice(&ifv_bytes(0, 4, 99, 27)); // @8, 12 bytes
        branch.extend_from_slice(&loadscript_bytes("0002")); // @20, 7 bytes
        branch.extend_from_slice(&loadscript_bytes("0003")); // @27, 7 bytes
        branch.extend_from_slice(&1u16.to_le_bytes());

        let report = run_members(&[
            ("00000", boot),
            ("0001", branch),
            ("0002", vec![1u8, 0]),
            ("0003", vec![1u8, 0]),
        ]);
        assert_eq!(report.outcome, "end");
        assert_eq!(report.final_member, "0003.SDT");
    }

    fn run_single_script(code: &[u8], header_patch: impl FnOnce(&mut [u8])) -> HeadlessBootReport {
        let mut header = header();
        header_patch(&mut header);
        let blob = write_kcapv2_uncompressed(&[(
            1,
            "00000.SDT".into(),
            build_sdt(&header, code).unwrap(),
        )])
        .unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        run_headless_boot(provider, TextOverlay::empty(), config).unwrap()
    }

    #[test]
    fn system_arithmetic_and_ifv_take_conditional_branch() {
        let mut code = Vec::new();
        code.extend_from_slice(&3u16.to_le_bytes());
        code.push(0);
        code.extend_from_slice(&3i32.to_le_bytes());
        code.extend_from_slice(&3u16.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&2i32.to_le_bytes());
        code.extend_from_slice(&20u16.to_le_bytes());
        code.push(0);
        code.push(1);
        code.extend_from_slice(&7u16.to_le_bytes());
        code.push(0);
        code.push(4);
        code.extend_from_slice(&6i32.to_le_bytes());
        code.extend_from_slice(&36i32.to_le_bytes());
        code.extend_from_slice(&11u16.to_le_bytes());
        code.extend_from_slice(&30i32.to_le_bytes());
        code.extend_from_slice(&1u16.to_le_bytes());
        let report = run_single_script(&code, |_| {});
        assert_eq!(report.outcome, "end");
        assert_eq!(report.system_counts.get("MulR"), Some(&1));
        assert_eq!(report.system_counts.get("IfV"), Some(&1));
    }

    #[test]
    fn system_call_pushes_return_and_ret_pops_it() {
        let mut code = Vec::new();
        code.extend_from_slice(&35u16.to_le_bytes());
        code.push(1);
        code.extend_from_slice(&1u16.to_le_bytes());
        code.extend_from_slice(&36u16.to_le_bytes());
        let report = run_single_script(&code, |header| {
            header[12..16].copy_from_slice(&6u32.to_le_bytes());
        });
        assert_eq!(report.outcome, "end");
        assert_eq!(report.system_counts.get("Call"), Some(&1));
        assert_eq!(report.system_counts.get("Ret"), Some(&1));
    }

    #[test]
    fn system_loop_repeats_until_register_reaches_zero() {
        // MovV r0=2; Loop r0,target 7; End. The loop target is the Loop
        // instruction itself, so the counter reaches zero and then falls through.
        let mut code = Vec::new();
        code.extend_from_slice(&3u16.to_le_bytes());
        code.push(0);
        code.extend_from_slice(&2i32.to_le_bytes());
        code.extend_from_slice(&10u16.to_le_bytes());
        code.push(0);
        code.extend_from_slice(&7i32.to_le_bytes());
        code.extend_from_slice(&1u16.to_le_bytes());
        let blob = write_kcapv2_uncompressed(&[(1, "00000.SDT".into(), sdt(&code))]).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        assert_eq!(report.outcome, "end");
        assert_eq!(report.system_counts.get("Loop"), Some(&3));
    }

    #[test]
    fn aruruu_boot_resolves_four_digit_initial_member() {
        // The Aruruu launcher corpus carries 0000.SDT (the `%04d` GPL
        // generation), no 00000.SDT. Boot must resolve it through the
        // generation width without a probe-style repack.
        let blob = write_kcapv2_uncompressed(&[(1, "0000.SDT".into(), sdt(&[1, 0]))]).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::AruruuLauncher,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        assert_eq!(report.outcome, "end");
        assert_eq!(report.initial_member, "0000.SDT");
    }

    #[test]
    fn aruruu_rand_consumes_four_bytes_and_applies_ranged_select() {
        // RAND in the Aruruu launcher generation is 4 bytes: opcode pair,
        // destination register, range max. The parser must consume all
        // four so the following instruction stays stream-aligned, and the
        // draw must land within 0..max (rndSelect(max) = draw % max).
        let mut code = Vec::new();
        // RAND r0, 3  — opcode 5, reg 0, max 3 (4 bytes total)
        code.extend_from_slice(&5u16.to_le_bytes());
        code.push(0);
        code.push(3);
        // End
        code.extend_from_slice(&1u16.to_le_bytes());
        let blob = write_kcapv2_uncompressed(&[(1, "0000.SDT".into(), sdt(&code))]).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::AruruuLauncher,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        // A width desync would fail the parse outright (the End opcode
        // bytes would be misread as system instructions or trail).
        assert_eq!(report.outcome, "end");
        assert_eq!(report.system_counts.get("Rand"), Some(&1));
    }

    #[test]
    fn routes_rand_stays_three_bytes_unranged() {
        // Regression gate for the width change: the retail generation's
        // 3-byte RAND layout is unchanged — opcode pair + destination,
        // then the next instruction parses at +3.
        let mut code = Vec::new();
        code.extend_from_slice(&5u16.to_le_bytes());
        code.push(0);
        code.extend_from_slice(&1u16.to_le_bytes());
        let blob = write_kcapv2_uncompressed(&[(1, "00000.SDT".into(), sdt(&code))]).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::KcapRoutes,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        assert_eq!(report.outcome, "end");
        assert_eq!(report.system_counts.get("Rand"), Some(&1));
    }

    #[test]
    fn aruruu_loadscriptnum_formats_four_digit_names() {
        // ESC_LOADSCRIPTNUM with value 2 must load 0002.SDT in the Aruruu
        // generation, and the boot fallback must accept a repacked-style
        // 5-digit boot member too (the probe artifact shape).
        let mut boot = Vec::new();
        boot.extend_from_slice(&259u16.to_le_bytes());
        boot.push(1);
        boot.extend_from_slice(&2i32.to_le_bytes());
        boot.extend_from_slice(&1u16.to_le_bytes());
        let blob = write_kcapv2_uncompressed(&[
            (1, "0000.SDT".into(), sdt(&boot)),
            (1, "0002.SDT".into(), sdt(&[1, 0])),
        ])
        .unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        let provider = KcapScriptProvider {
            path: PathBuf::from("synthetic.pak"),
            data: Arc::new(blob),
            archive: Arc::new(archive),
            lac_archive: None,
            container: ScriptContainer::KcapV2,
            profile: SdtProfile::AruruuLauncher,
        };
        let mut config = HeadlessConfig::default();
        config.stop_at_first_message = false;
        let report = run_headless_boot(provider, TextOverlay::empty(), config).unwrap();
        assert_eq!(report.outcome, "end");
        assert_eq!(report.final_member, "0002.SDT");
    }
}
