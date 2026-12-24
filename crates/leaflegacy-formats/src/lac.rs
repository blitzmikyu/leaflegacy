// LAC-inner archive support for the Kusari/Aruruu generation of the legacy
// Leaf family. This generation ships game content in per-family inner .PAK
// archives that share only the 'LAC\0' magic with retail KCAPv2: entries are
// 40-byte rows with bitwise-NOT obfuscated 31-byte CP932 names, a compression
// flag byte, and stored/seek positions. Compressed members carry a u32 output
// -size prefix followed by the GPL readFile.cpp LZSS variant (Ns=4096, Fs=18,
// zero-initialized ring, insertion starting at Ns-Fs, LSB-first control bits)
// — a different initial ring state and bit order from retail KCAP LZSS.
// Format ground truth: tools/leaflegacy_lac.py plus the GPL mirror
// readFile.cpp, both validated extraction-side against the retail Kusari
// SCRIPT.PAK corpus (560/560 members decode into parse-exact SDT streams).

use byteorder::{ByteOrder, LittleEndian};
use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

pub const LAC_MAGIC: &[u8; 4] = b"LAC\0";
pub const LAC_ENTRY_SIZE: usize = 40;
pub const LAC_MAX_DECODED_MEMBER_BYTES: usize = 256 * 1024 * 1024;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LacEntry {
    pub index: usize,
    pub name: String,
    pub compressed: bool,
    pub pack_size: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LacArchive {
    pub entries: Vec<LacEntry>,
    pub table_size: usize,
}

impl LacArchive {
    pub fn find_entry(&self, name: &str) -> Option<&LacEntry> {
        self.entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    }
}

/// Decode the obfuscated 31-byte name field. Retail rows pad the plaintext
/// field with NUL bytes before the bitwise-NOT obfuscation, so the decoded
/// tail reads as 0xFF garbage: the name terminates at the first 0x00 or
/// 0xFF byte. (The extraction-lane python mirror historically split only on
/// NUL and carried the 0xFF tail harmlessly because every lookup was a
/// prefix of it; the runtime must trim correctly because member names key
/// overlay lookups.)
fn lac_name(raw: &[u8]) -> String {
    let inverted: Vec<u8> = raw.iter().map(|byte| !byte).collect();
    let end = inverted
        .iter()
        .position(|byte| *byte == 0 || *byte == 0xff)
        .unwrap_or(inverted.len());
    SHIFT_JIS.decode(&inverted[..end]).0.into_owned()
}

/// Parse the index of a LAC-inner archive. `archive_len` — when given —
/// validates member ranges against the complete image; pass `None` for
/// streaming providers that only read the index head of a large file.
pub fn parse_lac_index_impl(data: &[u8], archive_len: Option<u64>) -> Result<LacArchive> {
    if data.len() < 8 || &data[..4] != LAC_MAGIC {
        return parse_error("not a LAC inner archive");
    }
    let count = LittleEndian::read_u32(&data[4..8]) as usize;
    let table_size = 8usize
        .checked_add(
            count
                .checked_mul(LAC_ENTRY_SIZE)
                .ok_or_else(|| EthornellError::Parse("LAC index size overflow".into()))?,
        )
        .ok_or_else(|| EthornellError::Parse("LAC index size overflow".into()))?;
    if count > 1_000_000 || table_size > data.len() {
        return parse_error("truncated or implausible LAC index");
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let base = 8 + index * LAC_ENTRY_SIZE;
        let name = lac_name(&data[base..base + 31]);
        let compressed = data[base + 31] != 0;
        let pack_size = LittleEndian::read_u32(&data[base + 32..base + 36]);
        let offset = LittleEndian::read_u32(&data[base + 36..base + 40]);
        let end = u64::from(offset) + u64::from(pack_size);
        if archive_len.is_some_and(|len| end > len) {
            return parse_error(format!("LAC member {name:?} is outside the archive"));
        }
        entries.push(LacEntry {
            index,
            name,
            compressed,
            pack_size,
            offset,
        });
    }
    Ok(LacArchive {
        entries,
        table_size,
    })
}

pub fn parse_lac_archive(data: &[u8]) -> Result<LacArchive> {
    parse_lac_index_impl(data, Some(data.len() as u64))
}

pub fn parse_lac_index(table_data: &[u8]) -> Result<LacArchive> {
    parse_lac_index_impl(table_data, None)
}

/// GPL readFile.cpp LZSS: Ns=4096, Fs=18, zero-initialized ring, insertion
/// starts at Ns-Fs, control bits consumed LSB-first, one control byte per
/// eight tokens. Input carries a u32 output-size prefix.
pub fn decompress_lac_lzss(data: &[u8]) -> Result<Vec<u8>> {
    if data.len() < 4 {
        return parse_error("truncated LAC LZSS input");
    }
    let output_size = LittleEndian::read_u32(&data[..4]) as usize;
    if output_size > LAC_MAX_DECODED_MEMBER_BYTES {
        return parse_error(format!(
            "LAC decoded member is too large: {output_size} bytes"
        ));
    }
    let src = &data[4..];
    let mut ring = [0u8; 4096];
    let mut ring_position = 4096usize - 18;
    let mut out = Vec::with_capacity(output_size);
    let mut position = 0usize;
    let mut flags = 0u8;
    let mut flag_bits = 0u8;
    while out.len() < output_size && position < src.len() {
        if flag_bits == 0 {
            flags = src[position];
            position += 1;
            flag_bits = 8;
        }
        if flags & 1 != 0 {
            if position >= src.len() {
                break;
            }
            let value = src[position];
            position += 1;
            out.push(value);
            ring[ring_position] = value;
            ring_position = (ring_position + 1) % 4096;
        } else {
            if position + 2 > src.len() {
                break;
            }
            let mut source = usize::from(src[position]) | (usize::from(src[position + 1] & 0xF0) << 4);
            let repeat = usize::from(src[position + 1] & 0x0F) + 3;
            position += 2;
            for _ in 0..repeat {
                if out.len() >= output_size {
                    break;
                }
                let value = ring[source % 4096];
                out.push(value);
                ring[ring_position] = value;
                ring_position = (ring_position + 1) % 4096;
                source += 1;
            }
        }
        flags >>= 1;
        flag_bits -= 1;
    }
    if out.len() != output_size {
        return parse_error(format!(
            "LAC LZSS underrun: got {} of {output_size} bytes",
            out.len()
        ));
    }
    Ok(out)
}

pub fn extract_lac_member(data: &[u8], entry: &LacEntry) -> Result<Vec<u8>> {
    let start = usize::try_from(entry.offset)
        .map_err(|_| EthornellError::Parse("LAC offset does not fit usize".into()))?;
    let size = usize::try_from(entry.pack_size)
        .map_err(|_| EthornellError::Parse("LAC size does not fit usize".into()))?;
    let end = start
        .checked_add(size)
        .ok_or_else(|| EthornellError::Parse("LAC member range overflow".into()))?;
    if end > data.len() {
        return parse_error(format!(
            "LAC member {:?} is outside the archive",
            entry.name
        ));
    }
    let stored = &data[start..end];
    if entry.compressed {
        decompress_lac_lzss(stored)
    } else {
        Ok(stored.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lac_entry_row(name: &str, compressed: bool, pack_size: u32, offset: u32) -> Vec<u8> {
        let encoded = SHIFT_JIS.encode(name).0;
        assert!(encoded.len() <= 31);
        let mut row = vec![0u8; LAC_ENTRY_SIZE];
        for (index, byte) in encoded.iter().enumerate() {
            row[index] = !byte;
        }
        // Untouched padding stays NUL pre-obfuscation -> 0xFF decoded.
        row[31] = u8::from(compressed);
        row[32..36].copy_from_slice(&pack_size.to_le_bytes());
        row[36..40].copy_from_slice(&offset.to_le_bytes());
        row
    }

    #[test]
    fn parses_index_and_trims_obfuscated_padding() {
        let mut blob = Vec::new();
        blob.extend_from_slice(LAC_MAGIC);
        blob.extend_from_slice(&1u32.to_le_bytes());
        blob.extend_from_slice(&lac_entry_row("00000.SDT", false, 3, 8 + LAC_ENTRY_SIZE as u32));
        blob.extend_from_slice(b"abc");
        let archive = parse_lac_archive(&blob).unwrap();
        assert_eq!(archive.entries.len(), 1);
        assert_eq!(archive.entries[0].name, "00000.SDT");
        assert!(!archive.entries[0].compressed);
        assert_eq!(
            extract_lac_member(&blob, &archive.entries[0]).unwrap(),
            b"abc"
        );
        assert!(archive.find_entry("00000.sdt").is_some());
    }

    #[test]
    fn lzss_literal_stream_roundtrips() {
        // One control byte 0xFF -> eight literals follow.
        let plain = b"abcdefgh";
        let mut stream = Vec::new();
        stream.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        stream.push(0xff);
        stream.extend_from_slice(plain);
        assert_eq!(decompress_lac_lzss(&stream).unwrap(), plain);
    }

    #[test]
    fn lzss_zero_ring_reference_yields_zeroes() {
        // Control 0x00 then one backreference token pointing at ring[0]
        // (zero-initialized): repeat length 3+ at minimum.
        let mut stream = Vec::new();
        stream.extend_from_slice(&3u32.to_le_bytes());
        stream.push(0x00);
        stream.extend_from_slice(&[0x00, 0x00]);
        assert_eq!(decompress_lac_lzss(&stream).unwrap(), [0, 0, 0]);
    }
}
