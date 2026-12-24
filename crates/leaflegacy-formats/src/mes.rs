// Comic Party (1999) MES indexed text container. Format ground truth:
// the retail row-read FUN_004163f0 decompilation (Comic.exe sha256
// 078ca1c5…, evidence comic99-sim-0001/reversing) plus the corpus proof
// of 2026-12-24 — the C8 lane corrected the earlier "8-byte metadata
// pairs" misreading.
//
// Corrected layout (u32-indexed against the file image, matching the
// retail decompilation exactly):
//
//   u32 count
//   count u32 row offsets         — piVar2[1 + row]
//   count u32 row text lengths    — piVar2[count + 1 + row]
//   count u32 row voice lengths   — piVar2[2*count + 1 + row]
//   row data region
//
// Each row's data region span is EXACTLY text-length + voice-length bytes
// contiguous (corpus proof: 57,505/57,505 rows exact, zero exceptions).
// The text is a NUL-terminated CP932 string whose length INCLUDES the
// terminator. Immediately after it sits the voice linkage: a second
// NUL-terminated ASCII string naming the voice.pak member
// (`asa05001.wav`) or a lone NUL byte (voice-length 1) for unvoiced
// rows. Voice-length is never zero in the corpus — unvoiced rows carry
// the empty string. Retail copies the voice string into the interpreter
// object at +0x14 and passes it to the waveOut voice channel
// (FUN_00421e10 → voice.pak) when the voice-enable flag DAT_00520874 is
// set and the copied string is nonempty (+0x118).
//
// Corpus validation (C8): 7,548/57,505 rows carry a voice member name;
// 7,548/7,548 resolve byte-exactly against the retail voice.pak member
// inventory — a 100% hit rate with zero misses.

use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, Serialize)]
pub struct MesDocument {
    pub count: usize,
    pub offsets: Vec<u32>,
    /// Per-row text byte length including the NUL terminator (the second
    /// u32 table). The retail copy length for the row text.
    pub text_lengths: Vec<u32>,
    /// Per-row voice-string byte length including the NUL terminator
    /// (the third u32 table). 1 = empty voice string (unvoiced); larger
    /// values carry the voice.pak member filename.
    pub voice_lengths: Vec<u32>,
    /// Row payloads — the full contiguous span (text bytes followed by
    /// the voice-string bytes), NUL terminators included.
    pub rows: Vec<Vec<u8>>,
}

pub fn parse_mes(data: &[u8]) -> Result<MesDocument> {
    if data.len() < 4 {
        return parse_error("truncated MES header");
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    if count > 1_000_000 {
        return parse_error("implausible MES row count");
    }
    let fixed_size = 4 + count * 12;
    if fixed_size > data.len() {
        return parse_error("truncated MES index/metadata");
    }
    let mut offsets = Vec::with_capacity(count);
    let mut text_lengths = Vec::with_capacity(count);
    let mut voice_lengths = Vec::with_capacity(count);
    for index in 0..count {
        let pos = 4 + index * 4;
        offsets.push(u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]));
        let tpos = 4 + (count + index) * 4;
        text_lengths.push(u32::from_le_bytes([
            data[tpos],
            data[tpos + 1],
            data[tpos + 2],
            data[tpos + 3],
        ]));
        let vpos = 4 + (2 * count + index) * 4;
        voice_lengths.push(u32::from_le_bytes([
            data[vpos],
            data[vpos + 1],
            data[vpos + 2],
            data[vpos + 3],
        ]));
    }
    let region_size = data.len() - fixed_size;
    if count > 0 && offsets[0] != 0 {
        return parse_error("MES first row offset is nonzero");
    }
    let mut rows = Vec::with_capacity(count);
    let mut previous = 0usize;
    for (index, offset) in offsets.iter().enumerate() {
        let offset = *offset as usize;
        if offset < previous || offset > region_size {
            return parse_error(format!("MES row offset {index} is not ordered inside the data region"));
        }
        let end = if index + 1 < count {
            offsets[index + 1] as usize
        } else {
            region_size
        };
        if end < offset || end > region_size {
            return parse_error(format!("MES row {index} has an invalid span"));
        }
        let span = end - offset;
        let expect = (text_lengths[index] + voice_lengths[index]) as usize;
        if span != expect {
            return parse_error(format!(
                "MES row {index} span {span} does not equal text+voice lengths {expect}"
            ));
        }
        rows.push(data[fixed_size + offset..fixed_size + end].to_vec());
        previous = offset;
    }
    Ok(MesDocument {
        count,
        offsets,
        text_lengths,
        voice_lengths,
        rows,
    })
}

/// Decode the first NUL-terminated CP932 string of one row.
pub fn mes_row_text(row: &[u8]) -> String {
    let end = row.iter().position(|byte| *byte == 0).unwrap_or(row.len());
    crate::cp932_lossy(&row[..end]).to_string()
}

impl MesDocument {
    pub fn row_text(&self, index: usize) -> Option<String> {
        self.rows.get(index).map(|row| mes_row_text(row))
    }

    /// The voice linkage of one row: the embedded voice.pak member name
    /// (`asa05001.wav`) or `None` when the row is unvoiced (empty voice
    /// string). This is the exact byte content retail copies into the
    /// interpreter voice-name buffer at +0x14 — the C8-proven linkage.
    pub fn row_voice(&self, index: usize) -> Option<Option<String>> {
        let row = self.rows.get(index)?;
        let text_len = *self.text_lengths.get(index)? as usize;
        let voice_len = *self.voice_lengths.get(index)? as usize;
        if voice_len == 0 || text_len + voice_len > row.len() {
            return Some(None);
        }
        let voice_bytes = &row[text_len..text_len + voice_len];
        let end = voice_bytes
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(voice_bytes.len());
        if end == 0 {
            return Some(None);
        }
        Some(Some(String::from_utf8_lossy(&voice_bytes[..end]).to_string()))
    }

    /// Deprecated pair view retained for source compatibility with the
    /// pre-C8 evidence chain: (text_length, voice_length). The C4/C5
    /// "uninterpreted metadata" reading is superseded — these are the
    /// retail copy lengths of the text and voice strings respectively.
    pub fn row_metadata(&self, index: usize) -> Option<(u32, u32)> {
        Some((*self.text_lengths.get(index)?, *self.voice_lengths.get(index)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_sample() -> Vec<u8> {
        // Two rows per the corrected C8 layout: row0 "ab\0" voiced
        // "asa05001.wav\0", row1 "cd\0" unvoiced (lone NUL).
        let text0: &[u8] = b"ab\0";
        let voice0: &[u8] = b"asa05001.wav\0";
        let text1: &[u8] = b"cd\0";
        let voice1: &[u8] = b"\0";
        let mut region = Vec::new();
        let mut offsets = Vec::new();
        for span in [
            [text0, voice0].concat(),
            [text1, voice1].concat(),
        ] {
            offsets.push(region.len() as u32);
            region.extend_from_slice(&span);
        }
        let count = 2u32;
        let mut out = count.to_le_bytes().to_vec();
        for offset in &offsets {
            out.extend_from_slice(&offset.to_le_bytes());
        }
        for len in [text0.len() as u32, text1.len() as u32] {
            out.extend_from_slice(&len.to_le_bytes());
        }
        for len in [voice0.len() as u32, voice1.len() as u32] {
            out.extend_from_slice(&len.to_le_bytes());
        }
        out.extend_from_slice(&region);
        out
    }

    #[test]
    fn parse_rows_and_voice_linkage() {
        let data = build_sample();
        let doc = parse_mes(&data).unwrap();
        assert_eq!(doc.count, 2);
        assert_eq!(doc.row_text(0).as_deref(), Some("ab"));
        assert_eq!(doc.row_text(1).as_deref(), Some("cd"));
        assert_eq!(doc.row_voice(0), Some(Some("asa05001.wav".to_string())));
        assert_eq!(doc.row_voice(1), Some(None));
        assert_eq!(doc.row_voice(2), None);
        assert_eq!(doc.row_metadata(0), Some((3, 13)));
        assert_eq!(doc.row_metadata(1), Some((3, 1)));
    }

    #[test]
    fn nonzero_first_offset_rejected() {
        let mut data = build_sample();
        data[4] = 1; // first offset becomes 1
        assert!(parse_mes(&data).is_err());
    }

    #[test]
    fn span_length_mismatch_rejected() {
        let mut data = build_sample();
        // Corrupt the first voice length: the span check must fail.
        let count = 2usize;
        let vpos = 4 + (2 * count) * 4;
        data[vpos] = 99;
        assert!(parse_mes(&data).is_err());
    }
}
