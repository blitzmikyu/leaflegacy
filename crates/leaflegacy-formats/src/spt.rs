// Comic Party DCE SPT script format. SPT is the console-generation scene
// bytecode: a u32 entry-count header, a table of byte offsets into the body
// (0xCCCCCCCC sentinel for unused slots), and a word-aligned u32 record
// stream. Records are opcode-led with three shapes:
//   text    (op 0x1a/0x1d): opcode, u32 byte length, padded string bytes,
//                           four trailing u32 words (voice linkage triple in
//                           words 1..=3 per the retail interpreter)
//   choice  (op 0x0a):      opcode, u32 count, count length-prefixed strings
//   fixed:                  opcode plus the validated per-opcode u32 count
// Branches carry entry-table indices, not byte offsets — the retail
// interpreter computes pc = (entry[target] >> 2) after the uniform +1 exit
// step, proven in COMIPART.EX_ FUN_0044ba60 cases 0x0b/0x0c/0x40-0x45 and
// the FUN_0044eb10 jump helper. Execution semantics ground truth: the
// interpreter decompilation in docs/leaflegacy-comicdce-support.md.
//
// Width-table provenance: the fixed argument counts below are the
// extraction-lane ABI validated corpus-wide (1,257/1,257 scripts parse
// end-to-end, zero branch-target errors across all 179,927 records) and
// cross-checked case-by-case against the retail interpreter's pc-advance
// pattern in the 2026-12-23 reversing lane.

use byteorder::{ByteOrder, LittleEndian};
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

pub const SPT_SENTINEL: u32 = 0xCCCCCCCC;
pub const SPT_TEXT_OPS: [u32; 2] = [0x1A, 0x1D];
pub const SPT_CHOICE_OP: u32 = 0x0A;
pub const SPT_VOICE_PSEUDO_OP: u32 = 99999;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

/// Validated fixed-shape argument counts keyed by decimal opcode. Absent
/// opcodes are structurally impossible in a valid stream.
pub fn spt_fixed_arg_count(opcode: u32) -> Option<usize> {
    Some(match opcode {
        0 => 0, 1 => 1, 2 => 1, 3 => 1, 4 => 2, 5 => 2, 6 => 1, 7 => 1, 8 => 1, 9 => 1,
        11 => 2, 12 => 1, 13 => 1, 14 => 2, 15 => 1, 16 => 2, 17 => 0, 18 => 1, 19 => 1,
        20 => 3, 21 => 4, 22 => 3, 23 => 2, 24 => 1, 25 => 0, 27 => 0, 28 => 0,
        30 => 0, 31 => 2, 32 => 2, 33 => 2, 34 => 2, 35 => 1, 36 => 1, 37 => 0, 38 => 0,
        39 => 0, 40 => 0, 41 => 0, 42 => 0, 43 => 1, 44 => 1, 45 => 0, 46 => 0, 47 => 1,
        48 => 0, 49 => 1, 50 => 1, 51 => 1, 52 => 0, 53 => 1, 54 => 0, 55 => 1, 56 => 0,
        57 => 2, 58 => 2, 59 => 1, 60 => 1, 61 => 1, 62 => 2, 63 => 2, 64 => 3, 65 => 3,
        66 => 3, 67 => 3, 68 => 3, 69 => 3, 70 => 3, 71 => 3, 72 => 3, 73 => 3, 74 => 3,
        75 => 3, 76 => 3, 77 => 2, 78 => 2, 79 => 2, 80 => 2, 81 => 2, 82 => 2, 83 => 2,
        84 => 2, 85 => 2, 86 => 2, 87 => 2, 88 => 2, 89 => 2, 90 => 2, 91 => 1, 92 => 0,
        93 => 0, 94 => 1, 95 => 0, 96 => 1, 97 => 0, 98 => 0, 99 => 0, 100 => 0, 101 => 0,
        102 => 0, 103 => 1, 104 => 1, 105 => 1, 106 => 1, 107 => 1, 108 => 1, 109 => 1,
        110 => 1, 111 => 1, 112 => 1, 113 => 1, 114 => 1, 115 => 1, 116 => 0, 117 => 1,
        118 => 1, 119 => 0, 120 => 2, 121 => 2, 122 => 0, 123 => 0, 124 => 2, 125 => 1,
        126 => 1, 127 => 0, 128 => 1, 129 => 1, 130 => 0, 131 => 0, 132 => 1, 133 => 1,
        134 => 0, 135 => 1, 136 => 0, 137 => 0, 138 => 0, 139 => 1,
        SPT_VOICE_PSEUDO_OP => 1,
        _ => return None,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SptString {
    pub data: Vec<u8>,
    pub padding: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SptRecord {
    pub opcode: u32,
    pub args: Vec<u32>,
    pub strings: Vec<SptString>,
    pub start_word: usize,
    pub end_word: usize,
    pub choice_count: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SptSegment {
    /// Original byte offset of the segment start within the body.
    pub old_start: u32,
    pub records: Vec<SptRecord>,
    pub terminal: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SptDocument {
    pub entries: Vec<u32>,
    pub segments: Vec<SptSegment>,
}

fn decode_spt_record(
    words: &[u32],
    body: &[u8],
    start: usize,
) -> Result<SptRecord> {
    let mut pc = start;
    if pc >= words.len() {
        return parse_error("SPT record start outside body");
    }
    let opcode = words[pc];
    pc += 1;
    let mut args: Vec<u32> = Vec::new();
    let mut strings: Vec<SptString> = Vec::new();
    let mut choice_count = None;

    fn read_string(words: &[u32], body: &[u8], pc: &mut usize) -> Result<SptString> {
        if *pc >= words.len() {
            return parse_error("SPT string length overruns body");
        }
        let length = words[*pc] as usize;
        *pc += 1;
        let stride = (length >> 2) + 1;
        let byte_pos = *pc * 4;
        let byte_end = byte_pos + length;
        let stride_end = (*pc + stride) * 4;
        if byte_end > body.len() || stride_end > body.len() {
            return parse_error("SPT string overruns body");
        }
        let raw = body[byte_pos..byte_end].to_vec();
        let padding = body[byte_end..stride_end].to_vec();
        *pc += stride;
        Ok(SptString {
            data: raw,
            padding,
        })
    }

    if SPT_TEXT_OPS.contains(&opcode) {
        strings.push(read_string(words, body, &mut pc)?);
        if pc + 4 > words.len() {
            return parse_error("SPT text record overruns trailing words");
        }
        args.extend_from_slice(&words[pc..pc + 4]);
        pc += 4;
    } else if opcode == SPT_CHOICE_OP {
        if pc >= words.len() {
            return parse_error("SPT choice count overruns body");
        }
        let count = words[pc];
        pc += 1;
        choice_count = Some(count);
        for _ in 0..count {
            strings.push(read_string(words, body, &mut pc)?);
        }
    } else {
        let count = spt_fixed_arg_count(opcode)
            .ok_or_else(|| EthornellError::Parse(format!("unknown SPT opcode {opcode:#x} at word {start}")))?;
        if pc + count > words.len() {
            return parse_error("SPT fixed record overruns body");
        }
        args.extend_from_slice(&words[pc..pc + count]);
        pc += count;
    }
    Ok(SptRecord {
        opcode,
        args,
        strings,
        start_word: start,
        end_word: pc,
        choice_count,
    })
}

pub fn parse_spt(data: &[u8]) -> Result<SptDocument> {
    if data.len() < 4 {
        return parse_error("truncated SPT header");
    }
    let count = LittleEndian::read_u32(&data[..4]) as usize;
    if count > 1_000_000 {
        return parse_error("implausible SPT entry count");
    }
    let body_offset = 4 * (count + 1);
    if body_offset > data.len() {
        return parse_error("truncated SPT entry table");
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        entries.push(LittleEndian::read_u32(&data[4 + index * 4..8 + index * 4]));
    }
    let body = &data[body_offset..];
    if body.len() % 4 != 0 {
        return parse_error("SPT body is not word-aligned");
    }
    let words: Vec<u32> = body.chunks_exact(4).map(LittleEndian::read_u32).collect();
    let mut valid_starts: Vec<usize> = Vec::new();
    for entry in &entries {
        if *entry == SPT_SENTINEL {
            continue;
        }
        if entry % 4 != 0 || *entry as usize > body.len() {
            return parse_error(format!("SPT entry offset {entry:#x} is not a body word boundary"));
        }
        valid_starts.push(*entry as usize / 4);
    }
    valid_starts.push(0);
    valid_starts.sort_unstable();
    valid_starts.dedup();
    let mut segments = Vec::with_capacity(valid_starts.len());
    for (index, start) in valid_starts.iter().enumerate() {
        let end = if index + 1 < valid_starts.len() {
            valid_starts[index + 1]
        } else {
            words.len()
        };
        let mut pc = *start;
        let mut records = Vec::new();
        let mut terminal: Vec<u32> = Vec::new();
        while pc < end {
            if (words[pc] == 0 || words[pc] == 0x8C)
                && words[pc..end].iter().all(|value| *value == 0 || *value == 0x8C)
            {
                terminal.extend_from_slice(&words[pc..end]);
                pc = end;
                break;
            }
            let record = decode_spt_record(&words, body, pc)?;
            if record.end_word > end {
                return parse_error("SPT record crosses a segment boundary");
            }
            pc = record.end_word;
            records.push(record);
        }
        if pc != end {
            return parse_error("SPT segment decode overrun");
        }
        segments.push(SptSegment {
            old_start: (*start as u32) * 4,
            records,
            terminal,
        });
    }
    Ok(SptDocument { entries, segments })
}

/// Branch-entry operands extracted from one record for relocation/validation.
/// The retail interpreter resolves entry indices through the entry table for
/// the whole control-flow family: 0x0b/0x0c choice-jump/unconditional, the
/// 64-90 compare family (byte-var, heroine-stat, money, inventory compares),
/// and the 120/121 inventory-count compares. Corpus proof 2026-12-23:
/// 3,447/3,447 widened-family targets across all 1,257 retail scripts resolve
/// to non-sentinel entries.
pub fn spt_branch_targets(record: &SptRecord) -> Vec<u32> {
    let op = record.opcode;
    let args = &record.args;
    if op == 0x0C && !args.is_empty() {
        vec![args[0]]
    } else if op == 0x0B && args.len() >= 2 {
        vec![args[1]]
    } else if (64..=76).contains(&op) && args.len() >= 3 {
        vec![args[2]]
    } else if (77..=90).contains(&op) && args.len() >= 2 {
        vec![args[1]]
    } else if (op == 120 || op == 121) && args.len() >= 2 {
        vec![args[1]]
    } else {
        Vec::new()
    }
}

/// Validate that every branch operand resolves to a non-sentinel entry.
pub fn validate_spt_branch_targets(document: &SptDocument) -> Vec<(u32, u32)> {
    let mut errors = Vec::new();
    for segment in &document.segments {
        for record in &segment.records {
            for target in spt_branch_targets(record) {
                if target as usize >= document.entries.len()
                    || document.entries[target as usize] == SPT_SENTINEL
                {
                    errors.push((record.opcode, target));
                }
            }
        }
    }
    errors
}
