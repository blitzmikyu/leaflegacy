// Comic Party (1999) MES indexed text container. Format ground truth:
// tools/leaflegacy.py parse_mes, validated extraction-side against the
// retail corpus (57,495 rows across the ten heroine files in event.pak).
//
// Layout: u32 count, count u32 region-relative row offsets, count*8 bytes
// of per-row metadata (two u32s — the voice-group/index pair whose exact
// semantics are documented as open in docs/leaflegacy-comic99-support.md),
// then the row data region of NUL-terminated CP932 strings.

use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, Serialize)]
pub struct MesDocument {
    pub count: usize,
    pub offsets: Vec<u32>,
    /// Raw count*8 metadata bytes — two u32s per row, uninterpreted.
    pub metadata: Vec<u8>,
    /// Row payloads (NUL-terminated CP932 text, trailing NUL included in
    /// the span when present in the source).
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
    for index in 0..count {
        let pos = 4 + index * 4;
        offsets.push(u32::from_le_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]));
    }
    let metadata = data[4 + count * 4..fixed_size].to_vec();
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
        rows.push(data[fixed_size + offset..fixed_size + end].to_vec());
        previous = offset;
    }
    Ok(MesDocument {
        count,
        offsets,
        metadata,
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

    /// Per-row metadata pair (two u32s). Semantics unproven — exposed for
    /// evidence correlation only.
    pub fn row_metadata(&self, index: usize) -> Option<(u32, u32)> {
        let pos = index * 8;
        if pos + 8 > self.metadata.len() {
            return None;
        }
        let a = u32::from_le_bytes([
            self.metadata[pos],
            self.metadata[pos + 1],
            self.metadata[pos + 2],
            self.metadata[pos + 3],
        ]);
        let b = u32::from_le_bytes([
            self.metadata[pos + 4],
            self.metadata[pos + 5],
            self.metadata[pos + 6],
            self.metadata[pos + 7],
        ]);
        Some((a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_sample() -> Vec<u8> {
        // Two rows: "ab\0" and "cd\0ef" (multi-string tail included).
        let rows: [&[u8]; 2] = [b"ab\0", b"cd\0ef"];
        let mut out = 2u32.to_le_bytes().to_vec();
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&3u32.to_le_bytes());
        // metadata: (0x11, 0x22), (0x33, 0x44)
        out.extend_from_slice(&0x11u32.to_le_bytes());
        out.extend_from_slice(&0x22u32.to_le_bytes());
        out.extend_from_slice(&0x33u32.to_le_bytes());
        out.extend_from_slice(&0x44u32.to_le_bytes());
        for row in rows {
            out.extend_from_slice(row);
        }
        out
    }

    #[test]
    fn parse_rows_and_metadata() {
        let data = build_sample();
        let doc = parse_mes(&data).unwrap();
        assert_eq!(doc.count, 2);
        assert_eq!(doc.row_text(0).as_deref(), Some("ab"));
        assert_eq!(doc.row_text(1).as_deref(), Some("cd"));
        assert_eq!(doc.row_metadata(0), Some((0x11, 0x22)));
        assert_eq!(doc.row_metadata(1), Some((0x33, 0x44)));
        assert_eq!(doc.row_metadata(2), None);
    }

    #[test]
    fn nonzero_first_offset_rejected() {
        let mut data = build_sample();
        data[4] = 1; // first offset becomes 1
        assert!(parse_mes(&data).is_err());
    }
}
