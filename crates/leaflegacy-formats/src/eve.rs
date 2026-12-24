// Comic Party (1999) eve.dat event-control programs — the MES generation
// script bytecode. Recovered 2026-12-22 (docs/leaflegacy-comic99-support.md):
// the retail interpreter FUN_00413e40 is a compiled switch over raw u32
// opcodes; widths counted case-by-case from the decompilation's pc-advance
// pattern. Corpus proof: 915/916 entries parse end-to-end, 2,947/2,947
// branch targets land exactly on instruction boundaries across the ten
// heroine programs.
//
// Container: u32 entry count, then count u32 **word indices** into the
// instruction region following the table. Entry i starts at word
// offset[i] (byte 4 + count*4 + offset[i]*4) and extends to offset[i+1].
//
// Execution semantics notes derived from the FUN_00413e40 decompilation
// (preserved in runtime/leaflegacy/evidence/comic99-eve-0001/):
// - branches write pc = entry_base + target*4 — operands are word indices
//   inside the CURRENT entry.
// - the call family (0x1f..0x23, opcode 323) indexes a DIFFERENT table than
//   the entry table visible in this file: FUN_00413b00 bounds-checks the
//   index against *puVar1 (the eve blob's first word, count) and reads
//   puVar1[index+1] as the start word. Note the +1 — the interpreter sees
//   the raw blob including the count word, so table index N corresponds to
//   entry N of this parser (word offset[N] lands at blob word N+1+offset[N]
//   which equals count+offset[N] when indexed from the blob start… the
//   exact reconciliation: puVar1[index+1] + *puVar1 + 1 = offset[index] +
//   count + 1 measured in words from blob start, and the entry base in
//   blob words is (4 + count*4)/4 + offset[index] = count + 1 +
//   offset[index]. Identical — the table is self-consistent.)

use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, Serialize)]
pub struct EveEntry {
    pub index: usize,
    pub word_offset: usize,
    pub words: Vec<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EveDocument {
    pub count: usize,
    pub entries: Vec<EveEntry>,
    pub region_words: usize,
}

/// Operand widths in u32 words following the opcode. Opcode 20 (EV_CHOICE)
/// is variable-length: first operand is a count N followed by N string-id
/// words, total width 1+N — represented as -1 and resolved by
/// `eve_opcode_width`.
pub fn eve_opcode_width_static(opcode: u32) -> Option<i32> {
    let width = match opcode {
        0 => 0, 1 => 1, 2 => 1, 3 => 1, 4 => 2, 5 => 2, 6 => 1, 7 => 1, 8 => 1, 9 => 1,
        10 => 1, 11 => 1, 14 => 1, 15 => 1, 16 => 2, 20 => -1, 21 => 2, 30 => 1, 31 => 1,
        32 => 2, 33 => 1, 34 => 2, 35 => 0, 36 => 1, 40 => 1, 41 => 3, 42 => 4, 43 => 0,
        44 => 0, 45 => 3, 46 => 2, 47 => 1, 50 => 0, 51 => 1, 52 => 0, 53 => 0, 54 => 1,
        55 => 1, 60 => 0, 61 => 2, 62 => 2, 63 => 2, 64 => 1, 65 => 1, 66 => 2, 70 => 0,
        71 => 0, 72 => 0, 73 => 0, 76 => 0, 77 => 0, 78 => 1, 79 => 1, 80 => 1, 81 => 0,
        90 => 1, 91 => 1, 100 => 1, 101 => 0, 102 => 0, 110 => 1, 111 => 0, 112 => 1,
        113 => 0,
        300 => 2, 301 => 2, 302 => 1, 303 => 1, 304 => 1, 305 => 2, 306 => 2,
        315 => 3, 316 => 3, 317 => 3, 318 => 3, 319 => 3, 320 => 3, 323 => 3,
        451..=469 => 3,
        470..=475 => 2,
        480..=485 => 2,
        490 => 1, 500 => 0, 501 => 0, 600 => 1, 601 => 0, 700 => 0, 701 => 1,
        _ => return None,
    };
    Some(width)
}

pub const EVE_CHOICE_OPCODE: u32 = 20;
pub const EVE_MSG_OPCODE: u32 = 51;
/// Entry terminator family: execution of these ends the current frame.
pub const EVE_END_OPCODES: [u32; 2] = [71, 111];

/// Width resolution for one instruction. `following` is the word after the
/// opcode, required for the variable-length choice opcode.
pub fn eve_opcode_width(opcode: u32, following: Option<u32>) -> Option<usize> {
    let width = eve_opcode_width_static(opcode)?;
    if width >= 0 {
        return Some(width as usize);
    }
    following.map(|n| 1 + n as usize)
}

/// Branch instructions and which operand index carries the jump target (a
/// word index inside the current entry). The call family (31-34) operands
/// reference entry indices rather than word positions and are not here.
pub fn eve_branch_operand_index(opcode: u32) -> Option<usize> {
    match opcode {
        30 | 36 => Some(0),
        21 => Some(1),
        315..=320 => Some(2),
        323 => Some(2),
        451..=469 => Some(2),
        470..=475 => Some(1),
        480..=485 => Some(1),
        _ => None,
    }
}

pub fn parse_eve(data: &[u8]) -> Result<EveDocument> {
    if data.len() < 4 {
        return parse_error("truncated eve.dat header");
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if count > 100_000 {
        return parse_error("implausible eve.dat entry count");
    }
    let base = 4 + count * 4;
    if base > data.len() {
        return parse_error("truncated eve.dat offset table");
    }
    let mut offsets = Vec::with_capacity(count);
    for index in 0..count {
        let pos = 4 + index * 4;
        offsets.push(u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]) as usize);
    }
    let region_bytes = data.len() - base;
    if region_bytes % 4 != 0 {
        return parse_error("eve.dat instruction region is not word-aligned");
    }
    let region_words = region_bytes / 4;
    for (index, offset) in offsets.iter().enumerate() {
        if index > 0 && *offset < offsets[index - 1] {
            return parse_error(format!("eve.dat entry offset {index} is not monotonically ordered"));
        }
        if *offset > region_words {
            return parse_error(format!("eve.dat entry offset {index} is outside the instruction region"));
        }
    }
    let mut entries = Vec::with_capacity(count);
    for (index, offset) in offsets.iter().enumerate() {
        let end = if index + 1 < count {
            offsets[index + 1]
        } else {
            region_words
        };
        let start_byte = base + offset * 4;
        let nwords = end - offset;
        let mut words = Vec::with_capacity(nwords);
        for w in 0..nwords {
            let pos = start_byte + w * 4;
            words.push(u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]));
        }
        entries.push(EveEntry {
            index,
            word_offset: *offset,
            words,
        });
    }
    Ok(EveDocument {
        count,
        entries,
        region_words,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EveInstruction {
    pub start_word: usize,
    pub opcode: u32,
    pub operands: Vec<u32>,
}

impl EveInstruction {
    pub fn end_word(&self) -> usize {
        self.start_word + 1 + self.operands.len()
    }
}

pub fn parse_eve_entry(words: &[u32]) -> Result<Vec<EveInstruction>> {
    let mut instructions = Vec::new();
    let mut position = 0usize;
    while position < words.len() {
        let opcode = words[position];
        let width = if opcode == EVE_CHOICE_OPCODE {
            if position + 1 >= words.len() {
                return parse_error(format!("eve choice opcode truncated at word {position}"));
            }
            1 + words[position + 1] as usize
        } else {
            match eve_opcode_width_static(opcode) {
                Some(w) if w >= 0 => w as usize,
                _ => return parse_error(format!("unknown eve opcode {opcode} at word {position}")),
            }
        };
        if position + 1 + width > words.len() {
            return parse_error(format!("eve instruction operands overrun at word {position}"));
        }
        let operands = words[position + 1..position + 1 + width].to_vec();
        instructions.push(EveInstruction {
            start_word: position,
            opcode,
            operands,
        });
        position += 1 + width;
    }
    Ok(instructions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_eve() -> Vec<u8> {
        // Two entries: entry0 = [30, 2, 71, 0] (jmp word 2; end; pad),
        // entry1 = [51, 5, 111].
        let entry0: [u32; 4] = [30, 2, 71, 0];
        let entry1: [u32; 3] = [51, 5, 111];
        let mut data = 2u32.to_le_bytes().to_vec();
        data.extend_from_slice(&0u32.to_le_bytes()); // entry 0 at word 0
        data.extend_from_slice(&4u32.to_le_bytes()); // entry 1 at word 4
        for w in entry0.iter().chain(entry1.iter()) {
            data.extend_from_slice(&w.to_le_bytes());
        }
        data
    }

    #[test]
    fn entry_table_parse() {
        let doc = parse_eve(&sample_eve()).unwrap();
        assert_eq!(doc.count, 2);
        assert_eq!(doc.entries[0].words, vec![30, 2, 71, 0]);
        assert_eq!(doc.entries[1].words, vec![51, 5, 111]);
        assert_eq!(doc.region_words, 7);
    }

    #[test]
    fn instruction_parse_and_widths() {
        let doc = parse_eve(&sample_eve()).unwrap();
        let insts = parse_eve_entry(&doc.entries[0].words).unwrap();
        assert_eq!(insts.len(), 3);
        assert_eq!(insts[0].opcode, 30);
        assert_eq!(insts[0].operands, vec![2]);
        assert_eq!(insts[1].opcode, 71);
        assert_eq!(insts[2].opcode, 0);
    }

    #[test]
    fn choice_variable_width() {
        let words: Vec<u32> = vec![20, 2, 100, 101, 71];
        let insts = parse_eve_entry(&words).unwrap();
        assert_eq!(insts.len(), 2);
        assert_eq!(insts[0].operands, vec![2, 100, 101]);
        assert_eq!(insts[1].start_word, 4);
    }

    #[test]
    fn unknown_opcode_rejected() {
        let words: Vec<u32> = vec![999];
        assert!(parse_eve_entry(&words).is_err());
    }

    #[test]
    fn branch_operand_index_table() {
        assert_eq!(eve_branch_operand_index(30), Some(0));
        assert_eq!(eve_branch_operand_index(21), Some(1));
        assert_eq!(eve_branch_operand_index(315), Some(2));
        assert_eq!(eve_branch_operand_index(323), Some(2));
        assert_eq!(eve_branch_operand_index(451), Some(2));
        assert_eq!(eve_branch_operand_index(470), Some(1));
        assert_eq!(eve_branch_operand_index(480), Some(1));
        assert_eq!(eve_branch_operand_index(31), None);
        assert_eq!(eve_branch_operand_index(51), None);
    }
}
