// Comic Party (1999) PAK1 version 2 container support — the MES generation
// archive layer. Format ground truth: tools/leaflegacy.py parse_pak1v2 /
// pak1v2_lzss_decompress, validated extraction-side against the retail
// corpus (event.pak sha256-prefix-identical member extraction feeds the
// 57,495-row comic-party-1999 production workspace; no-op rebuilds are
// byte-exact).
//
// Layout: u32 count, then count 28-byte entries (16-byte NUL-padded CP932
// name, u32 stored size, u32 compression, u32 absolute offset), then member
// data. compression 0 = stored, 1 = custom LZSS. Compressed members open
// with u32 compressed-size (including the 8-byte header) + u32 original
// size, then the LZSS stream: 8-control-bit groups, dictionary capacity
// 0x800, back-reference token (source << 4) | repeat-nibble with the
// nibble-15 extension byte, copy length repeat+3.

use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pak1Entry {
    pub index: usize,
    pub name: String,
    pub stored_size: u32,
    pub compression: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Pak1Archive {
    pub entries: Vec<Pak1Entry>,
    pub table_size: usize,
}

impl Pak1Archive {
    pub fn find_entry(&self, name: &str) -> Option<&Pak1Entry> {
        let want = name.to_ascii_lowercase();
        self.entries
            .iter()
            .find(|entry| entry.name.to_ascii_lowercase() == want)
    }
}

pub fn parse_pak1v2_index(data: &[u8]) -> Result<Pak1Archive> {
    if data.len() < 4 {
        return parse_error("truncated PAK1-v2 header");
    }
    let count = u32::from_le_bytes([data[0], data[1], data[2], data[3]]) as usize;
    let table_size = 4usize + count * 28;
    if count > 1_000_000 || table_size > data.len() {
        return parse_error("truncated or implausible PAK1-v2 index");
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let pos = 4 + index * 28;
        let raw_name = &data[pos..pos + 16];
        let end = raw_name
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(raw_name.len());
        let name = crate::cp932_lossy(&raw_name[..end]).to_string();
        let stored_size = u32::from_le_bytes([data[pos + 16], data[pos + 17], data[pos + 18], data[pos + 19]]);
        let compression = u32::from_le_bytes([data[pos + 20], data[pos + 21], data[pos + 22], data[pos + 23]]);
        let offset = u32::from_le_bytes([data[pos + 24], data[pos + 25], data[pos + 26], data[pos + 27]]);
        if offset as usize + stored_size as usize > data.len() {
            return parse_error(format!("PAK1-v2 member {name:?} is outside the archive"));
        }
        entries.push(Pak1Entry {
            index,
            name,
            stored_size,
            compression,
            offset,
        });
    }
    Ok(Pak1Archive { entries, table_size })
}

pub fn parse_pak1v2(data: &[u8]) -> Result<Pak1Archive> {
    parse_pak1v2_index(data)
}

/// Decode the custom PAK1-v2 LZSS variant. `capacity` is the dictionary
/// ring size (0x800 retail).
pub fn pak1v2_lzss_decompress(data: &[u8], output_size: usize, capacity: usize) -> Result<Vec<u8>> {
    let capacity = if capacity == 0 { 0x800 } else { capacity };
    let mut dictionary = vec![0u8; capacity];
    let mut dictionary_position = 0usize;
    let mut dictionary_size = 0usize;
    let mut out: Vec<u8> = Vec::with_capacity(output_size);
    let mut position = 0usize;
    let mut control: u32 = 0;
    while out.len() < output_size && position < data.len() {
        control >>= 1;
        if control & 0x100 == 0 {
            control = data[position] as u32 | 0xff00;
            position += 1;
        }
        if control & 1 != 0 {
            if position >= data.len() {
                break;
            }
            let value = data[position];
            position += 1;
            out.push(value);
            dictionary[dictionary_position] = value;
            dictionary_position = (dictionary_position + 1) % capacity;
            if dictionary_size < capacity {
                dictionary_size += 1;
            }
        } else {
            if position + 1 >= data.len() {
                break;
            }
            let token = data[position] as usize | ((data[position + 1] as usize) << 8);
            position += 2;
            let mut source = token >> 4;
            let mut repeat = token & 15;
            if repeat == 15 {
                if position >= data.len() {
                    break;
                }
                repeat += data[position] as usize;
                position += 1;
            }
            repeat += 3;
            let copy_start = out.len();
            for _ in 0..repeat {
                if out.len() >= output_size || dictionary_size == 0 {
                    break;
                }
                let value = dictionary[source % dictionary_size.max(1)];
                out.push(value);
                source += 1;
            }
            for value in out[copy_start..].to_vec() {
                dictionary[dictionary_position] = value;
                dictionary_position = (dictionary_position + 1) % capacity;
                if dictionary_size < capacity {
                    dictionary_size += 1;
                }
            }
        }
    }
    if out.len() != output_size {
        return parse_error(format!(
            "PAK1-v2 LZSS underrun: got {} of {output_size} bytes",
            out.len()
        ));
    }
    Ok(out)
}

pub fn extract_pak1v2_member(data: &[u8], entry: &Pak1Entry) -> Result<Vec<u8>> {
    let start = entry.offset as usize;
    let end = start + entry.stored_size as usize;
    if end > data.len() {
        return parse_error(format!("PAK1-v2 member {:?} is outside the archive", entry.name));
    }
    let stored = &data[start..end];
    if entry.compression == 0 {
        return Ok(stored.to_vec());
    }
    if entry.compression != 1 {
        return parse_error(format!(
            "unsupported PAK1-v2 compression type {} for {:?}",
            entry.compression, entry.name
        ));
    }
    if stored.len() < 8 {
        return parse_error(format!("truncated PAK1-v2 compressed member {:?}", entry.name));
    }
    let compressed_size = u32::from_le_bytes([stored[0], stored[1], stored[2], stored[3]]) as usize;
    let original_size = u32::from_le_bytes([stored[4], stored[5], stored[6], stored[7]]) as usize;
    if compressed_size > stored.len() || compressed_size < 8 {
        return parse_error(format!("bad PAK1-v2 compressed size for {:?}", entry.name));
    }
    pak1v2_lzss_decompress(&stored[8..compressed_size], original_size, 0x800)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a small compressed member made only of literals, matching the
    /// python literal-stored helper shape: control byte per 8-literal group.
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

    #[test]
    fn literal_lzss_round_trip() {
        let payload: Vec<u8> = (0u8..200).cycle().take(503).collect();
        let stored = literal_compressed(&payload);
        let compressed_size = u32::from_le_bytes([stored[0], stored[1], stored[2], stored[3]]) as usize;
        let original = u32::from_le_bytes([stored[4], stored[5], stored[6], stored[7]]) as usize;
        let out = pak1v2_lzss_decompress(&stored[8..compressed_size], original, 0x800).unwrap();
        assert_eq!(out, payload);
    }

    #[test]
    fn index_parse_and_stored_extraction() {
        // One stored member "test.bin" with bytes 0..16.
        let payload: Vec<u8> = (0u8..16).collect();
        let mut archive = 1u32.to_le_bytes().to_vec();
        let name = *b"test.bin\0\0\0\0\0\0\0\0";
        archive.append(&mut name.to_vec());
        let offset = (4 + 28) as u32;
        archive.extend_from_slice(&16u32.to_le_bytes());
        archive.extend_from_slice(&0u32.to_le_bytes());
        archive.extend_from_slice(&offset.to_le_bytes());
        archive.extend_from_slice(&payload);
        let parsed = parse_pak1v2(&archive).unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].name, "test.bin");
        let extracted = extract_pak1v2_member(&archive, &parsed.entries[0]).unwrap();
        assert_eq!(extracted, payload);
    }

    #[test]
    fn underrun_rejected() {
        // Claim output of 100 bytes with an empty stream.
        let result = pak1v2_lzss_decompress(&[], 100, 0x800);
        assert!(result.is_err());
    }
}
