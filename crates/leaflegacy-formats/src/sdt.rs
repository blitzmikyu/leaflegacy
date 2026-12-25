use byteorder::{ByteOrder, LittleEndian};
use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

use crate::escript::{ESCRIPT_NAMES, ESCRIPT_SIGNATURES};
use crate::escript_kusari::{ESCRIPT_KUSARI_NAMES, ESCRIPT_KUSARI_SIGNATURES};

/// Event-opcode table generation of an SDT script corpus. The legacy Leaf
/// Escript family keeps one binary instruction encoding but each game
/// generation compiles against its own event-opcode numbering: retail Routes
/// (2003 DVD) uses a 210-entry table for opcodes 64..=273, while Kusari
/// (2005) uses a divergent 223-entry table for opcodes 64..=286 that is
/// identical only through opcode 236 and then inserts ESC_SETBMPANIMEPLAY /
/// ESC_STANDBYTIME, drops ESC_VC, and extends the table with the voice/item/
/// chapter opcodes. The Aruruu-to-Asobo Routes-mini scenario parses under
/// the Routes table unchanged. System opcodes 0..41 are shared across every
/// observed generation — except for the single measured RAND width
/// divergence described on [`SdtProfile::AruruuLauncher`].
///
/// The profile is a generation descriptor rather than a bare table selector:
/// besides the event-opcode table it carries the system-instruction encoding
/// widths that diverge between generations, the script-member name width of
/// the generation's `%0Nd.sdt` formatting, and the presentation generation
/// the runtime layer keys window geometry/chrome on. Every dimension is
/// evidence-bounded — the divergences were measured in the Aruruu probe
/// (docs/leaflegacy-aruruu-support.md) and the Kusari lane, not speculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SdtProfile {
    /// Retail Routes DVD / Aruruu Routes-mini generation (210 entries).
    /// System encoding 3-byte RAND, 5-digit script members (`%05d.sdt` —
    /// measured: Routes-mini LOADSCRIPT chains to `0004.SDT`, and names
    /// shorter than the width resolve verbatim because they already meet
    /// the minimum), NVL full-screen text presentation.
    #[default]
    KcapRoutes,
    /// Kusari (2005) divergent generation (223 entries). System encoding
    /// 3-byte RAND (the Kusari corpus parses clean under the retail widths),
    /// 5-digit script members, ADV bottom-window presentation with `<N>`
    /// name plates.
    Kusari,
    /// Aruruu-to-Asobo launcher generation (FanDisc4.exe, 2004): the event
    /// table is byte-identical to retail Routes — same 210 entries, zero
    /// diffs across names and signatures (GPL Escr.h machine comparison,
    /// evidence aruruu-probe-0001/launcher-table.txt) — and diverges in
    /// exactly one system-instruction width: RAND is 4 bytes because the
    /// generation's `EXEC_OprRand` reads a second byte parameter and calls
    /// `rndSelect(max)` (ranged `rand() % max`) rather than the retail raw
    /// `rand() % 65535`. 4-digit script members (`%04d.sdt`), ADV
    /// bottom-window presentation with `<N>` name plates.
    AruruuLauncher,
    /// Aruruu Routes-mini generation (Routes_mini.exe, 2004): the retail
    /// Routes event table AND the retail 3-byte RAND encoding verbatim —
    /// the probe established the corpus as the exact retail-Routes engine
    /// generation — with the fan disc's 4-digit script members (corpus
    /// measurement: members `0000.SDT`/`0004.SDT`/`0500.SDT`; the GPL
    /// mirror is the same source tree as retail, so the `%05d`/`%04d`
    /// formatting drift is a build-level difference the descriptor
    /// carries honestly). Bottom-window presentation with `<N>` speaker
    /// plates — corpus-measured: 1,021 `<N…>` markup hits across the 10
    /// members (皐月/宗一/リサ speaker plates), so despite running the
    /// retail-Routes opcode generation the scenario presents through the
    /// fan-disc bottom-window msgWnd like the launcher it ships beside.
    AruruuRoutesMini,
}

/// Presentation generation of the ADV text surface. Routes DVD is the
/// NVL-style full-screen monologue layout; the Aruruu fan-disc generation
/// introduced the bottom-window msgWnd with `<N>` speaker plates that
/// Kusari inherits. The runtime keys window geometry, plate markup, and
/// window chrome on this rather than re-deriving it per profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentationGeneration {
    /// Retail Routes DVD: NVL full-screen text, no name plates.
    Nvl,
    /// Aruruu/Kusari fan-disc generation: ADV bottom window, `<N>` speaker
    /// plates, msgWnd chrome parts.
    BottomWindow,
}

impl SdtProfile {
    pub fn event_name(self, opcode: u16) -> Option<&'static str> {
        if opcode < 64 {
            return None;
        }
        let index = usize::from(opcode - 64);
        match self {
            Self::KcapRoutes | Self::AruruuLauncher | Self::AruruuRoutesMini => {
                ESCRIPT_NAMES.get(index).copied()
            }
            Self::Kusari => ESCRIPT_KUSARI_NAMES.get(index).copied(),
        }
    }

    pub fn event_signature(self, opcode: u16) -> Option<&'static str> {
        if opcode < 64 {
            return None;
        }
        let index = usize::from(opcode - 64);
        match self {
            Self::KcapRoutes | Self::AruruuLauncher | Self::AruruuRoutesMini => {
                ESCRIPT_SIGNATURES.get(index).copied()
            }
            Self::Kusari => ESCRIPT_KUSARI_SIGNATURES.get(index).copied(),
        }
    }

    pub fn table_id(self) -> &'static str {
        match self {
            Self::KcapRoutes => "kcap-routes",
            Self::Kusari => "kusari",
            Self::AruruuLauncher => "aruruu-launcher",
            Self::AruruuRoutesMini => "aruruu-routes-mini",
        }
    }

    /// Byte length of one fixed-layout system instruction in this
    /// generation. Returns `None` for variable-length instructions
    /// (Calc/SLoad) and unknown opcodes, exactly like the historic shared
    /// table. The single measured divergence is RAND (opcode 5): the
    /// Aruruu launcher generation reads a second parameter byte for its
    /// ranged `rndSelect(max)` where every other generation is 3 bytes.
    pub fn fixed_system_length(self, opcode: u16) -> Option<usize> {
        let length = match opcode {
            1 => 2,
            2 => 4,
            3 => 7,
            4 => 4,
            5 => {
                if self == Self::AruruuLauncher {
                    4
                } else {
                    3
                }
            }
            6 => 9,
            7 => 12,
            // IfElse carries both true and false absolute targets. The
            // reference implementation reads the second target immediately
            // after the first; therefore these entries are four bytes longer
            // than IfR/IfV even though retail Routes does not appear to emit
            // either opcode.
            8 => 13,
            9 => 16,
            10 => 7,
            11 => 6,
            12 | 13 | 14 | 15 => 3,
            16 | 18 | 20 | 22 | 24 | 26 | 28 | 30 => 4,
            17 | 19 | 21 | 23 | 25 | 27 | 29 | 31 => 7,
            33 | 34 => 2,
            35 => 3,
            36 => 2,
            37 | 38 => 4,
            39 => 2,
            41 => 2,
            _ => return None,
        };
        Some(length)
    }

    /// Width in digits of the generation's `%0Nd.sdt` script-member
    /// formatting (GPL: retail Routes `%05d`, the Aruruu fan-disc
    /// generation `%04d` — corpus-measured for both Aruruu pieces; Kusari
    /// returns to `%05d`, corpus-measured `00000.SDT`/`01050_0.SDT`).
    /// Member-name resolution pads numeric stems to this width when the
    /// archive carries the wide spelling; shorter spellings resolve
    /// verbatim first because LOADSCRIPT immediates already meet the
    /// generation minimum.
    pub fn script_name_width(self) -> usize {
        match self {
            Self::AruruuLauncher | Self::AruruuRoutesMini => 4,
            Self::KcapRoutes | Self::Kusari => 5,
        }
    }

    /// Presentation generation of the profile's ADV text surface.
    pub fn presentation(self) -> PresentationGeneration {
        match self {
            Self::KcapRoutes => PresentationGeneration::Nvl,
            Self::Kusari | Self::AruruuLauncher | Self::AruruuRoutesMini => {
                PresentationGeneration::BottomWindow
            }
        }
    }

    /// Parse a profile selector name (CLI/config surface). Accepts the
    /// table ids plus the historic shorthand aliases the probe harnesses
    /// used. `routes` names retail Routes exactly — the Routes-mini corpus
    /// is `aruruu-routes-mini`/`routes-mini`, never the bare alias, because
    /// its member-name width diverges from retail.
    pub fn from_selector(selector: &str) -> Option<Self> {
        match selector {
            "kcap-routes" | "routes" => Some(Self::KcapRoutes),
            "kusari" => Some(Self::Kusari),
            "aruruu-launcher" | "aruruu" | "launcher" => Some(Self::AruruuLauncher),
            "aruruu-routes-mini" | "routes-mini" | "routesmini" => Some(Self::AruruuRoutesMini),
            _ => None,
        }
    }
}

pub const SDT_HEADER_SIZE: usize = 1032;
pub const SDT_BLOCK_COUNT: usize = 256;
pub const SDT_SYSTEM_NAMES: [&str; 42] = [
    "Start", "End", "MovR", "MovV", "Swap", "Rand", "IfR", "IfV", "IfElseR", "IfElseV", "Loop",
    "Goto", "Inc", "Dec", "Not", "Neg", "AddR", "AddV", "SubR", "SubV", "MulR", "MulV", "DivR",
    "DivV", "ModR", "ModV", "AndR", "AndV", "OrR", "OrV", "XorR", "XorV", "Calc", "Pusha", "Popa",
    "Call", "Ret", "Wait", "TWait", "Run", "SLoad", "TStart",
];

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

pub fn cp932_lossy(bytes: &[u8]) -> String {
    SHIFT_JIS.decode(bytes).0.into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SdtNumber {
    Register(i32),
    Literal { value: i32, mode: u8 },
    Expression(Vec<u8>),
}

impl SdtNumber {
    pub fn expression_text(&self) -> Option<String> {
        match self {
            Self::Expression(raw) => Some(cp932_lossy(raw)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum SdtParam {
    Register(u8),
    Add(u8),
    Asc(u8),
    Count(u16),
    Number(SdtNumber),
    String(Vec<u8>),
    LongString(Vec<u8>),
    Comparison {
        register: u8,
        comparison: u8,
        value: SdtNumber,
    },
}

impl SdtParam {
    pub fn string_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::String(bytes) | Self::LongString(bytes) => Some(bytes),
            _ => None,
        }
    }

    pub fn number(&self) -> Option<&SdtNumber> {
        match self {
            Self::Number(number) => Some(number),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SdtInstruction {
    pub offset: usize,
    pub opcode: u16,
    pub length: usize,
    pub name: String,
    pub params: Vec<SdtParam>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SdtDocument {
    pub header: Vec<u8>,
    pub code: Vec<u8>,
    pub instructions: Vec<SdtInstruction>,
}

impl SdtDocument {
    pub fn block_addresses(&self) -> [u32; SDT_BLOCK_COUNT] {
        std::array::from_fn(|index| {
            LittleEndian::read_u32(&self.header[8 + index * 4..12 + index * 4])
        })
    }

    /// Return the zero-based byte position of a script block in the instruction
    /// stream. Retail block table entries are one-based; zero means absent.
    pub fn block_entry_offset(&self, block: usize) -> Option<usize> {
        if block >= SDT_BLOCK_COUNT {
            return None;
        }
        let address = self.block_addresses()[block];
        if address == 0 {
            None
        } else {
            Some((address - 1) as usize)
        }
    }

    pub fn instruction_at(&self, offset: usize) -> Option<&SdtInstruction> {
        self.instructions
            .binary_search_by_key(&offset, |instruction| instruction.offset)
            .ok()
            .map(|index| &self.instructions[index])
    }
}

fn read_sdt_number(code: &[u8], position: usize) -> Result<(SdtNumber, usize)> {
    if position >= code.len() {
        return parse_error("truncated SDT numeric parameter");
    }
    let mode = code[position];
    let mut position = position + 1;
    if mode == 2 {
        if position >= code.len() {
            return parse_error("truncated SDT expression length");
        }
        let length = usize::from(code[position]);
        position += 1;
        if position + length > code.len() {
            return parse_error("truncated SDT expression bytes");
        }
        let raw = code[position..position + length].to_vec();
        position += length;
        return Ok((SdtNumber::Expression(raw), position));
    }
    if position + 4 > code.len() {
        return parse_error("truncated SDT numeric literal");
    }
    let value = LittleEndian::read_i32(&code[position..position + 4]);
    position += 4;
    if mode == 0 {
        Ok((SdtNumber::Register(value), position))
    } else {
        Ok((SdtNumber::Literal { value, mode }, position))
    }
}

fn decode_sdt_event(
    code: &[u8],
    position: usize,
    opcode: u16,
    profile: SdtProfile,
) -> Result<(usize, Vec<SdtParam>)> {
    let Some(signature) = profile.event_signature(opcode) else {
        return parse_error(format!(
            "unknown SDT event opcode {opcode:#x} at {position:#x} (profile {})",
            profile.table_id()
        ));
    };
    let mut params = Vec::new();
    let mut relative = 2usize;
    for kind in signature.bytes() {
        let current = position + relative;
        match kind {
            b'R' | b'A' | b'a' => {
                if current >= code.len() {
                    return parse_error("truncated SDT byte parameter");
                }
                let value = code[current];
                params.push(match kind {
                    b'R' => SdtParam::Register(value),
                    b'A' => SdtParam::Add(value),
                    _ => SdtParam::Asc(value),
                });
                relative += 1;
            }
            b'c' => {
                if current + 2 > code.len() {
                    return parse_error("truncated SDT count parameter");
                }
                params.push(SdtParam::Count(LittleEndian::read_u16(
                    &code[current..current + 2],
                )));
                relative += 2;
            }
            b'N' => {
                let (value, end) = read_sdt_number(code, current)?;
                params.push(SdtParam::Number(value));
                relative = end - position;
            }
            b's' => {
                if current >= code.len() {
                    return parse_error("truncated SDT string length");
                }
                let length = usize::from(code[current]);
                if current + 1 + length > code.len() {
                    return parse_error("truncated SDT string bytes");
                }
                params.push(SdtParam::String(
                    code[current + 1..current + 1 + length].to_vec(),
                ));
                relative += 1 + length;
            }
            b'S' => {
                if current + 2 > code.len() {
                    return parse_error("truncated SDT long-string length");
                }
                let length = usize::from(LittleEndian::read_u16(&code[current..current + 2]));
                if current + 2 + length > code.len() {
                    return parse_error("truncated SDT long-string bytes");
                }
                params.push(SdtParam::LongString(
                    code[current + 2..current + 2 + length].to_vec(),
                ));
                relative += 2 + length;
            }
            b'C' => {
                if current + 2 > code.len() {
                    return parse_error("truncated SDT comparison parameter");
                }
                let (value, end) = read_sdt_number(code, current + 2)?;
                params.push(SdtParam::Comparison {
                    register: code[current],
                    comparison: code[current + 1],
                    value,
                });
                relative = end - position;
            }
            _ => return parse_error(format!("unknown SDT parameter kind {kind:#x}")),
        }
    }
    Ok((relative, params))
}

fn system_instruction_length(
    code: &[u8],
    position: usize,
    opcode: u16,
    profile: SdtProfile,
) -> Result<usize> {
    if let Some(length) = profile.fixed_system_length(opcode) {
        return Ok(length);
    }
    match opcode {
        32 => {
            if position + 5 > code.len() {
                return parse_error("truncated SDT Calc instruction");
            }
            Ok(5 + usize::from(LittleEndian::read_u16(&code[position + 3..position + 5])))
        }
        40 => {
            if position + 3 > code.len() {
                return parse_error("truncated SDT SLoad instruction");
            }
            Ok(3 + usize::from(code[position + 2]))
        }
        _ => parse_error(format!(
            "unknown SDT system opcode {opcode} at {position:#x}"
        )),
    }
}

pub fn parse_sdt_instructions(code: &[u8]) -> Result<Vec<SdtInstruction>> {
    parse_sdt_instructions_with_profile(code, SdtProfile::KcapRoutes)
}

pub fn parse_sdt_instructions_with_profile(
    code: &[u8],
    profile: SdtProfile,
) -> Result<Vec<SdtInstruction>> {
    let mut instructions = Vec::new();
    let mut position = 0usize;
    while position < code.len() {
        if position + 2 > code.len() {
            return parse_error(format!(
                "trailing byte in SDT instruction stream at {position:#x}"
            ));
        }
        let opcode = LittleEndian::read_u16(&code[position..position + 2]);
        let (length, params, name) = if opcode < 42 {
            (
                system_instruction_length(code, position, opcode, profile)?,
                Vec::new(),
                SDT_SYSTEM_NAMES[usize::from(opcode)].to_string(),
            )
        } else {
            let (length, params) = decode_sdt_event(code, position, opcode, profile)?;
            let name = profile
                .event_name(opcode)
                .map(str::to_string)
                .unwrap_or_else(|| format!("EVENT{opcode}"));
            (length, params, name)
        };
        if length == 0 || position + length > code.len() {
            return parse_error(format!(
                "SDT instruction at {position:#x} has invalid length {length}"
            ));
        }
        instructions.push(SdtInstruction {
            offset: position,
            opcode,
            length,
            name,
            params,
        });
        position += length;
    }
    Ok(instructions)
}

pub fn parse_sdt(data: &[u8]) -> Result<SdtDocument> {
    if data.len() < SDT_HEADER_SIZE {
        return parse_error("truncated SDT header");
    }
    if data[0..2] != [b'L', 0] || data[2..4] != [b'F', 0] {
        return parse_error("bad SDT header magic");
    }
    let declared_size = LittleEndian::read_u32(&data[4..8]) as usize;
    if declared_size != data.len() {
        return parse_error(format!(
            "SDT declared size {declared_size} does not match input size {}",
            data.len()
        ));
    }
    let header = data[..SDT_HEADER_SIZE].to_vec();
    let code = data[SDT_HEADER_SIZE..].to_vec();
    let instructions = parse_sdt_instructions(&code)?;
    Ok(SdtDocument {
        header,
        code,
        instructions,
    })
}

pub fn parse_sdt_with_profile(data: &[u8], profile: SdtProfile) -> Result<SdtDocument> {
    if data.len() < SDT_HEADER_SIZE {
        return parse_error("truncated SDT header");
    }
    if data[0..2] != [b'L', 0] || data[2..4] != [b'F', 0] {
        return parse_error("bad SDT header magic");
    }
    let declared_size = LittleEndian::read_u32(&data[4..8]) as usize;
    if declared_size != data.len() {
        return parse_error(format!(
            "SDT declared size {declared_size} does not match input size {}",
            data.len()
        ));
    }
    let header = data[..SDT_HEADER_SIZE].to_vec();
    let code = data[SDT_HEADER_SIZE..].to_vec();
    let instructions = parse_sdt_instructions_with_profile(&code, profile)?;
    Ok(SdtDocument {
        header,
        code,
        instructions,
    })
}

/// Canonical execution-space opcode numbers for the Kusari-only extension
/// opcodes. The Kusari table diverges from retail Routes at opcode 237: two
/// one-slot insertions shift the shared tail, and the table extends through
/// 286 with generation-specific machinery. Runtime execution semantics are
/// keyed to the Routes-canonical numbering, so Kusari-parsed documents are
/// normalized post-parse: shared names rewrite to the Routes number (their
/// parsed parameters already reflect the Kusari signature widths, which is
/// the generation-correct shape), and Kusari-only opcodes rewrite into this
/// collision-free extension space at 0x200+. Branch immediates are byte
/// positions and therefore unaffected by the rewrite; overlay keys are
/// (member, instruction byte offset, string index) and equally unaffected.
pub mod kusari_ext {
    pub const ESC_VV: u16 = 0x200;
    pub const ESC_VA: u16 = 0x201;
    pub const ESC_VB: u16 = 0x202;
    pub const ESC_VC: u16 = 0x203;
    pub const ESC_VX: u16 = 0x204;
    pub const ESC_VW: u16 = 0x205;
    pub const ESC_VS: u16 = 0x206;
    pub const ESC_VI: u16 = 0x207;
    pub const ESC_SETNOISESCREEN: u16 = 0x208;
    pub const ESC_GETITEM: u16 = 0x209;
    pub const ESC_SETCHAPTER: u16 = 0x20a;
    pub const ESC_SETROOM: u16 = 0x20b;
    pub const ESC_SETBMPANIMEPLAY: u16 = 0x20c;
    pub const ESC_STANDBYTIME: u16 = 0x20d;
}

/// Rewrite a Kusari-parsed document's opcodes into the canonical execution
/// numbering described on [`kusari_ext`]. No-op for documents already in the
/// canonical space or parsed under the Routes profile.
pub fn normalize_kusari_opcodes(document: &mut SdtDocument) {
    use crate::escript::ESCRIPT_NAMES;
    use kusari_ext::*;
    for instruction in &mut document.instructions {
        if instruction.opcode < 64 {
            continue;
        }
        let mapped = match instruction.name.as_str() {
            "ESC_VV" => Some(ESC_VV),
            "ESC_VA" => Some(ESC_VA),
            "ESC_VB" => Some(ESC_VB),
            "ESC_VC" => Some(ESC_VC),
            "ESC_VX" => Some(ESC_VX),
            "ESC_VW" => Some(ESC_VW),
            "ESC_VS" => Some(ESC_VS),
            "ESC_VI" => Some(ESC_VI),
            "ESC_SETNOISESCREEN" => Some(ESC_SETNOISESCREEN),
            "ESC_GETITEM" => Some(ESC_GETITEM),
            "ESC_SETCHAPTER" => Some(ESC_SETCHAPTER),
            "ESC_SETROOM" => Some(ESC_SETROOM),
            "ESC_SETBMPANIMEPLAY" => Some(ESC_SETBMPANIMEPLAY),
            "ESC_STANDBYTIME" => Some(ESC_STANDBYTIME),
            name => {
                // Shared name: find the canonical Routes number. Names below
                // the divergence point already carry the right number; the
                // lookup is still exact for them, so this branch handles the
                // shifted tail uniformly.
                ESCRIPT_NAMES
                    .iter()
                    .position(|candidate| *candidate == name)
                    .map(|index| 64 + index as u16)
            }
        };
        if let Some(opcode) = mapped {
            instruction.opcode = opcode;
        }
    }
}

pub fn build_sdt(header: &[u8], code: &[u8]) -> Result<Vec<u8>> {
    if header.len() != SDT_HEADER_SIZE {
        return parse_error("SDT header must be exactly 1032 bytes");
    }
    let mut updated = header.to_vec();
    let size = u32::try_from(SDT_HEADER_SIZE + code.len())
        .map_err(|_| EthornellError::Parse("SDT output size exceeds u32".into()))?;
    updated[4..8].copy_from_slice(&size.to_le_bytes());
    updated.extend_from_slice(code);
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn test_header() -> Vec<u8> {
        let mut header = vec![0u8; SDT_HEADER_SIZE];
        header[0] = b'L';
        header[2] = b'F';
        header[8..12].copy_from_slice(&1u32.to_le_bytes());
        header
    }

    #[test]
    fn parses_minimal_document() {
        let mut code = Vec::new();
        code.extend_from_slice(&39u16.to_le_bytes());
        code.extend_from_slice(&1u16.to_le_bytes());
        let mut header = test_header();
        header[4..8].copy_from_slice(&((SDT_HEADER_SIZE + code.len()) as u32).to_le_bytes());
        let mut file = header.clone();
        file.extend_from_slice(&code);
        let document = parse_sdt(&file).unwrap();
        assert_eq!(document.instructions.len(), 2);
        assert_eq!(document.block_entry_offset(0), Some(0));
        assert_eq!(document.instructions[0].name, "Run");
        assert_eq!(build_sdt(&header, &code).unwrap(), file);
    }

    #[test]
    fn parses_setmessage2_long_string() {
        let text = "ABC".as_bytes();
        let mut code = Vec::new();
        code.extend_from_slice(&39u16.to_le_bytes());
        code.extend_from_slice(&184u16.to_le_bytes());
        code.extend_from_slice(&(text.len() as u16).to_le_bytes());
        code.extend_from_slice(text);
        code.push(2);
        code.extend_from_slice(&1u16.to_le_bytes());
        code.extend_from_slice(&1u16.to_le_bytes());
        let mut header = test_header();
        header[4..8].copy_from_slice(&((SDT_HEADER_SIZE + code.len()) as u32).to_le_bytes());
        let mut file = header;
        file.extend_from_slice(&code);
        let document = parse_sdt(&file).unwrap();
        let instruction = &document.instructions[1];
        assert_eq!(instruction.name, "ESC_SETMESSAGE2");
        assert_eq!(instruction.length, 2 + 2 + text.len() + 1 + 2);
        assert_eq!(instruction.params[0].string_bytes(), Some(text));
    }
}
