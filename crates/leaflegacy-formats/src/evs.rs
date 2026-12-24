// Comic Party DCE EVS simulation-program support. EVS files are the
// console-generation event choreography bytecode: five compiled u32 word
// streams (ALWAYS/COMIPA core loops, C_MOVE/H_MOVE movement, H_TEL telephone)
// with zero embedded text. Semantics reversed from COMIPART.EX_
// FUN_00443690/FUN_00444bc0/FUN_00444710 in the 2026-12-23 D3 lane
// (docs/leaflegacy-comicdce-support.md section 7).
//
// Record model (corpus-validated 1,620/1,620 records across all five files):
// every record opens with a 5-word header [len, start_month, start_day,
// end_month, end_day] where len is the total record length in words; an
// end of (0,0) means a single-day record. The body is a state-machine matcher
// program: each matcher operation ends by paving the next state through a
// jump-operand word (state 2 reads the word verbatim as the next state).
//
// Matcher states:
//   1  — date/context validator [op, param] (+1 extra word compared against
//        the scan context in movement/telephone files, slots 1/2/4)
//   2  — jump trampoline: operand becomes the next state
//   3  — heroine-affection compare chain (FUN_00444bc0): groups of
//        [varidx, mode, value, link], a varidx of -1 marks an inverted
//        (NOT) group, link 8/9 = AND/OR-continue, 12 = end, -2 = end of an
//        inversion section (a trailing outer-linkage word may follow before
//        the outer chain continues or ends on a bare 12)
//   4/10 — stride-4 compare chains [varspec, mode, value, link] against the
//        heroine-stat byte array (4) and the typing-score family (10)
//   5..9/12 — stride-3 compare chains [mode, value, link] against fixed sim
//        scalars (5 = typing score, 6/7 = money/income family, 8/9 = the
//        +0x29e38/+0x29e3c state dwords)
//   11 — single-word schedule-shape validator (FUN_00445070)
//   13 — condition pairs [cond, link]: random rolls, time-of-day and
//        schedule-shape gates; link 12 ends
//   14/15/16 — event select [row, col]: the terminal success record; the
//        (row,col) pair is the 1-based index into the EventFile.TBL name
//        table (idx = (col-1) + (row-1)*200)
//   -2 — end-of-record marker
//
// Compare modes are binary-exact EQ NE GE LE GT LT for mode values 0/1..5
// with 6/7 meaning !=, matching the SPT compare family ordering.

use byteorder::{ByteOrder, LittleEndian};
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

pub const EVS_CHAIN_END: i32 = 12;
pub const EVS_CHAIN_INVERSION_END: i32 = -2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvsHeader {
    /// Total record length in words including the header.
    pub len: u32,
    pub start_month: i32,
    pub start_day: i32,
    pub end_month: i32,
    pub end_day: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvsCondGroup {
    /// Variable/heroine index as encoded; -1 inversion markers are
    /// normalized away — `inverted` carries that instead.
    pub var: i32,
    pub inverted: bool,
    pub mode: i32,
    pub value: i32,
    /// Raw chain link after the group: 8 AND, 9 OR, 12 end, -2 inversion-end.
    pub link: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum EvsOp {
    /// State 1: [op, param] (+optional context third word in consume3 files).
    Validate { op: i32, param: i32, context: Option<i32> },
    /// State 3 heroine-affection chain.
    Chain3 { groups: Vec<EvsCondGroup> },
    /// States 4/10: stride-4 chains sharing the [varspec, mode, value, link] shape.
    Chain4 { state: i32, groups: Vec<EvsCondGroup> },
    /// States 5..9/12: stride-3 chains against fixed scalars. Groups carry
    /// var == state for uniformity; mode/value/link are the real payload.
    ChainFixed { state: i32, groups: Vec<EvsCondGroup> },
    /// State 11 single-word validator.
    Validate11 { op: i32 },
    /// State 13 condition pairs: (cond, link) rows, link 12 ending.
    CondPairs { pairs: Vec<(i32, i32)> },
    /// States 14/15/16: event select, 1-based (row, col).
    Event { row: i32, col: i32, variant: i32 },
    /// End-of-record marker (-2).
    End,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvsRecord {
    pub word_offset: usize,
    pub header: EvsHeader,
    /// The matcher program as a flat op sequence; jump paving is implicit
    /// (each op is followed by the next state's operand word in the stream
    /// and the parser threads them in order).
    pub ops: Vec<EvsOp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EvsDocument {
    pub records: Vec<EvsRecord>,
    pub word_count: usize,
}

fn words_of(data: &[u8]) -> Vec<u32> {
    let n = data.len() / 4;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        out.push(LittleEndian::read_u32(&data[i * 4..i * 4 + 4]));
    }
    out
}

fn i32w(v: u32) -> i32 {
    v as i32
}

/// Parse one record body starting after the 5-word header. `consume3`
/// selects the movement/telephone validator shape (states in slots scanned
//  with param_1 in {1,2,4} consume a third context word in state 1).
fn parse_body(
    words: &[u32],
    mut pos: usize,
    end: usize,
    consume3: bool,
    ops: &mut Vec<EvsOp>,
) -> Result<usize> {
    let mut state: i32 = 1;
    let mut steps = 0;
    while steps < 300 {
        steps += 1;
        if pos > end {
            return parse_error("EVS op stream overran record");
        }
        match state {
            1 => {
                let n = if consume3 { 3 } else { 2 };
                if pos + n > end {
                    return parse_error("EVS state-1 validator truncated");
                }
                let op = i32w(words[pos]);
                let param = i32w(words[pos + 1]);
                let context = if consume3 { Some(i32w(words[pos + 2])) } else { None };
                ops.push(EvsOp::Validate { op, param, context });
                pos += n;
                state = 2;
            }
            2 => {
                if pos + 1 > end {
                    return parse_error("EVS jump operand truncated");
                }
                state = i32w(words[pos]);
                pos += 1;
                if state == -1 {
                    return parse_error("EVS record rejects unconditionally");
                }
            }
            3 => {
                let mut groups = Vec::new();
                loop {
                    if pos >= end {
                        return parse_error("EVS chain3 truncated");
                    }
                    let mut var = i32w(words[pos]);
                    pos += 1;
                    let mut inverted = false;
                    if var == -1 {
                        if pos >= end {
                            return parse_error("EVS chain3 inversion truncated");
                        }
                        var = i32w(words[pos]);
                        pos += 1;
                        inverted = true;
                    }
                    if pos + 3 > end {
                        return parse_error("EVS chain3 group truncated");
                    }
                    let mode = i32w(words[pos]);
                    let value = i32w(words[pos + 1]);
                    let link = i32w(words[pos + 2]);
                    pos += 3;
                    groups.push(EvsCondGroup { var, inverted, mode, value, link });
                    if link == EVS_CHAIN_END {
                        break;
                    }
                    if link == EVS_CHAIN_INVERSION_END {
                        // End of an inversion section. The stream then
                        // carries either a bare 12 (chain end), an outer
                        // linkage word (8/9) optionally followed by a bare
                        // 12, or the next group's varidx directly.
                        if pos >= end {
                            return parse_error("EVS chain3 section-end truncated");
                        }
                        let w = i32w(words[pos]);
                        if w == EVS_CHAIN_END {
                            pos += 1;
                            break;
                        }
                        if w == 8 || w == 9 {
                            pos += 1;
                            if pos >= end {
                                return parse_error("EVS chain3 outer-linkage truncated");
                            }
                            if i32w(words[pos]) == EVS_CHAIN_END {
                                pos += 1;
                                break;
                            }
                        }
                        // otherwise fall through: w is the next varidx
                    }
                    // 8/9: continue
                }
                ops.push(EvsOp::Chain3 { groups });
                state = 2;
            }
            4 | 10 => {
                let mut groups = Vec::new();
                loop {
                    if pos + 4 > end {
                        return parse_error("EVS chain4 truncated");
                    }
                    let var = i32w(words[pos]);
                    let mode = i32w(words[pos + 1]);
                    let value = i32w(words[pos + 2]);
                    let link = i32w(words[pos + 3]);
                    pos += 4;
                    groups.push(EvsCondGroup { var, inverted: false, mode, value, link });
                    if link == EVS_CHAIN_END {
                        break;
                    }
                }
                ops.push(EvsOp::Chain4 { state, groups });
                state = 2;
            }
            5..=9 | 12 => {
                let mut groups = Vec::new();
                loop {
                    if pos + 3 > end {
                        return parse_error("EVS fixed-scalar chain truncated");
                    }
                    let mode = i32w(words[pos]);
                    let value = i32w(words[pos + 1]);
                    let link = i32w(words[pos + 2]);
                    pos += 3;
                    groups.push(EvsCondGroup { var: state, inverted: false, mode, value, link });
                    if link == EVS_CHAIN_END {
                        break;
                    }
                }
                ops.push(EvsOp::ChainFixed { state, groups });
                state = 2;
            }
            11 => {
                if pos + 1 > end {
                    return parse_error("EVS state-11 truncated");
                }
                ops.push(EvsOp::Validate11 { op: i32w(words[pos]) });
                pos += 1;
                state = 2;
            }
            13 => {
                let mut pairs = Vec::new();
                loop {
                    if pos + 2 > end {
                        return parse_error("EVS cond-pairs truncated");
                    }
                    let cond = i32w(words[pos]);
                    let link = i32w(words[pos + 1]);
                    pos += 2;
                    let end_pair = link == EVS_CHAIN_END;
                    pairs.push((cond, link));
                    if end_pair {
                        break;
                    }
                }
                ops.push(EvsOp::CondPairs { pairs });
                state = 2;
            }
            14..=16 => {
                if pos + 2 > end {
                    return parse_error("EVS event-select truncated");
                }
                let row = i32w(words[pos]);
                let col = i32w(words[pos + 1]);
                pos += 2;
                ops.push(EvsOp::Event { row, col, variant: state });
                if pos == end {
                    return Ok(pos);
                }
                return parse_error("EVS trailing words after event-select");
            }
            -2 => {
                ops.push(EvsOp::End);
                return if pos == end {
                    Ok(pos)
                } else {
                    parse_error("EVS trailing words after end marker")
                };
            }
            0 => {
                // Additional date header group mid-record (multi-part
                // records): consume 5 words and restart at state 1.
                if pos + 5 > end {
                    return parse_error("EVS mid-record header truncated");
                }
                pos += 5;
                state = 1;
            }
            other => {
                return parse_error(format!("EVS unknown matcher state {other}"));
            }
        }
    }
    parse_error("EVS matcher program step limit")
}

/// Parse an EVS word stream into records. Returns an error on the first
//  malformed record; the corpus-validated shape parses all five retail
/// files exactly.
pub fn parse_evs(data: &[u8], consume3: bool) -> Result<EvsDocument> {
    let words = words_of(data);
    let mut records = Vec::new();
    let mut pos = 0usize;
    while pos < words.len() {
        let len = words[pos] as usize;
        if len < 5 || pos + len > words.len() {
            return parse_error(format!(
                "EVS record at word {pos} has implausible len {len} (total {})",
                words.len()
            ));
        }
        let end = pos + len;
        let header = EvsHeader {
            len: len as u32,
            start_month: i32w(words[pos + 1]),
            start_day: i32w(words[pos + 2]),
            end_month: i32w(words[pos + 3]),
            end_day: i32w(words[pos + 4]),
        };
        let mut ops = Vec::new();
        parse_body(&words, pos + 5, end, consume3, &mut ops)?;
        records.push(EvsRecord { word_offset: pos, header, ops });
        pos = end;
    }
    Ok(EvsDocument { records, word_count: words.len() })
}

/// The five EVS files and whether their scans consume the third validator
/// context word. Slot order per the retail constructor load: ALWAYS and
/// COMIPA are scanned with param_1 = 0 (2-word validators); the movement
/// and telephone programs are scanned through nonzero slots (3-word).
pub fn evs_file_consume3(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.contains("C_MOVE") || upper.contains("H_MOVE") || upper.contains("H_TEL")
}

/// EventFile.TBL binding: 3,800 fixed 16-byte NUL-terminated CP932 rows.
/// The (row,col) event pair is 1-based; the name index is
/// `(col - 1) + (row - 1) * 200`. Corpus validation: all 1,620 EVS event
/// selections resolve to names that exist as SCRIPT.AR1 members.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventTable {
    pub names: Vec<String>,
}

pub const EVENT_TABLE_STRIDE: usize = 16;
pub const EVENT_TABLE_ROW_WIDTH: i32 = 200;

pub fn parse_event_table(data: &[u8]) -> Result<EventTable> {
    if data.len() % EVENT_TABLE_STRIDE != 0 {
        return parse_error("EVENTF~1.TBL size is not a multiple of 16");
    }
    let mut names = Vec::with_capacity(data.len() / EVENT_TABLE_STRIDE);
    for chunk in data.chunks(EVENT_TABLE_STRIDE) {
        let end = chunk.iter().position(|&b| b == 0).unwrap_or(chunk.len());
        names.push(crate::cp932_lossy(&chunk[..end]).to_string());
    }
    Ok(EventTable { names })
}

impl EventTable {
    /// Resolve a 1-based (row, col) event pair to its script stem.
    pub fn resolve(&self, row: i32, col: i32) -> Option<&str> {
        if row < 1 || col < 1 {
            return None;
        }
        let idx = (col - 1) + (row - 1) * EVENT_TABLE_ROW_WIDTH;
        if idx < 0 || idx as usize >= self.names.len() {
            return None;
        }
        let name = &self.names[idx as usize];
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }
}

/// EventLable.TBL: 4,000 rows of (u16 offset, u16 count) densely packing
/// per-row columns within each 200-row block. The runtime uses it for
//  validation/diagnostics; the loader arithmetic itself never consults it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventLabelTable {
    pub rows: Vec<(u16, u16)>,
}

pub fn parse_event_label_table(data: &[u8]) -> Result<EventLabelTable> {
    if data.len() % 4 != 0 {
        return parse_error("EVENTL~1.TBL size is not a multiple of 4");
    }
    let mut rows = Vec::with_capacity(data.len() / 4);
    for chunk in data.chunks(4) {
        rows.push((LittleEndian::read_u16(&chunk[0..2]), LittleEndian::read_u16(&chunk[2..4])));
    }
    Ok(EventLabelTable { rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u32s(values: &[u32]) -> Vec<u8> {
        let mut out = Vec::with_capacity(values.len() * 4);
        for v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// The canonical len-15 ALWAYS record shape: header, validator,
    /// chain3 with one group, event select. Corpus anchor: ALWAYS.EVS
    /// record 0 = [15, 1, 1, 0, 0, 9, 1, 3, 520, 1, 1, 12, 14, 1, 48].
    #[test]
    fn parses_reference_record_shape() {
        let data = u32s(&[15, 1, 1, 0, 0, 9, 1, 3, 520, 1, 1, 12, 14, 1, 48]);
        let doc = parse_evs(&data, false).expect("reference record parses");
        assert_eq!(doc.records.len(), 1);
        let rec = &doc.records[0];
        assert_eq!(rec.header.len, 15);
        assert_eq!((rec.header.start_month, rec.header.start_day), (1, 1));
        // validator [9, 1] then chain3 then event (1, 48)
        assert!(matches!(&rec.ops[0], EvsOp::Validate { op: 9, .. }));
        match &rec.ops[1] {
            EvsOp::Chain3 { groups } => {
                assert_eq!(groups.len(), 1);
                assert_eq!((groups[0].var, groups[0].mode, groups[0].value), (520, 1, 1));
                assert_eq!(groups[0].link, 12);
            }
            other => panic!("expected chain3, got {other:?}"),
        }
        assert!(matches!(&rec.ops[2], EvsOp::Event { row: 1, col: 48, .. }));
    }

    /// Inversion-section chain shape: -1 varidx inversion, -2 section end
    /// with a trailing outer linkage word, then the outer chain end.
    #[test]
    fn parses_inversion_section_chain() {
        // [len, m, d, 0, 0, s1op, s1param, jmp3, <chain>, jmp14, row, col]
        // chain: -1 1503 1 1 9 1503 1 2 -2 8 1516 1 1 12
        let chain: &[u32] = &[
            0xffffffff, 1503, 1, 1, 9, 1503, 1, 2, 0xfffffffe, 8, 1516, 1, 1, 12,
        ];
        let len = (5 + 2 + 1 + chain.len() + 1 + 2) as u32;
        let mut words = vec![len, 9, 15, 0, 0, 9, 2, 3];
        words.extend_from_slice(chain);
        words.extend_from_slice(&[14, 1, 60]);
        assert_eq!(words.len(), len as usize);
        let doc = parse_evs(&u32s(&words), false).expect("inversion chain parses");
        match &doc.records[0].ops[1] {
            EvsOp::Chain3 { groups } => {
                assert_eq!(groups.len(), 3);
                assert!(groups[0].inverted);
                assert!(!groups[1].inverted);
                assert_eq!(groups[1].link, -2);
                assert_eq!(groups[2].var, 1516);
                assert_eq!(groups[2].link, 12);
            }
            other => panic!("expected chain3, got {other:?}"),
        }
    }

    /// Multi-record streams consume exactly.
    #[test]
    fn multi_record_stream_exact() {
        let rec: &[u32] = &[15, 1, 1, 0, 0, 9, 1, 3, 520, 1, 1, 12, 14, 1, 48];
        let mut words = Vec::new();
        words.extend_from_slice(rec);
        words.extend_from_slice(rec);
        let doc = parse_evs(&u32s(&words), false).expect("two records parse");
        assert_eq!(doc.records.len(), 2);
        assert_eq!(doc.records[1].word_offset, 15);
    }

    /// The movement-file validator consumes a third context word.
    #[test]
    fn consume3_validator_shape() {
        // header + s1[op, param, ctx] + jmp3 + chain[1014,1,1,12] + jmp14 + [2, 37]
        let words: &[u32] = &[16, 8, 12, 0, 0, 12, 0, 17, 3, 1014, 1, 1, 12, 14, 2, 37];
        let doc = parse_evs(&u32s(words), true).expect("consume3 record parses");
        match &doc.records[0].ops[0] {
            EvsOp::Validate { op, param, context } => {
                assert_eq!((*op, *param, *context), (12, 0, Some(17)));
            }
            other => panic!("expected validator, got {other:?}"),
        }
        assert!(matches!(&doc.records[0].ops[2], EvsOp::Event { row: 2, col: 37, .. }));
        // and the same bytes must NOT parse cleanly in consume2 mode
        assert!(parse_evs(&u32s(words), false).is_err());
    }

    /// Event-table arithmetic: (row, col) 1-based -> idx (col-1)+(row-1)*200.
    #[test]
    fn event_table_binding_arithmetic() {
        let mut data = vec![0u8; 16 * 3800];
        // name at idx 47 (row1 col48) = 'mz_d0101'
        data[47 * 16..47 * 16 + 8].copy_from_slice(b"mz_d0101");
        // name at idx 233 (row2 col34) = 'EVmin031'
        data[233 * 16..233 * 16 + 8].copy_from_slice(b"EVmin031");
        let table = parse_event_table(&data).expect("table parses");
        assert_eq!(table.resolve(1, 48), Some("mz_d0101"));
        assert_eq!(table.resolve(2, 34), Some("EVmin031"));
        assert_eq!(table.resolve(0, 0), None);
        assert_eq!(table.resolve(1, 49), None); // empty slot
    }

    /// consume3 file classification.
    #[test]
    fn consume3_file_classification() {
        assert!(!evs_file_consume3("ALWAYS.EVS"));
        assert!(!evs_file_consume3("Comipa.evs"));
        assert!(evs_file_consume3("C_MOVE.EVS"));
        assert!(evs_file_consume3("H_move.evs"));
        assert!(evs_file_consume3("H_TEL.EVS"));
    }
}
