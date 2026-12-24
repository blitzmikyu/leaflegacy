use byteorder::{ByteOrder, LittleEndian};
use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

pub const KCAP_MAGIC: &[u8; 4] = b"KCAP";
pub const KCAPV2_ENTRY_SIZE: usize = 36;
pub const KCAP_MAX_DECODED_MEMBER_BYTES: usize = 256 * 1024 * 1024;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

fn cp932_name(raw: &[u8]) -> String {
    let end = raw.iter().position(|byte| *byte == 0).unwrap_or(raw.len());
    SHIFT_JIS.decode(&raw[..end]).0.into_owned()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KcapEntry {
    pub index: usize,
    pub entry_type: u32,
    pub name: String,
    pub offset: u32,
    pub size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KcapArchive {
    pub entries: Vec<KcapEntry>,
    pub table_size: usize,
}

impl KcapArchive {
    pub fn find_entry(&self, name: &str) -> Option<&KcapEntry> {
        self.entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    }
}

fn parse_kcapv2_impl(data: &[u8], archive_len: Option<u64>) -> Result<KcapArchive> {
    if data.len() < 8 || &data[..4] != KCAP_MAGIC {
        return parse_error("not a KCAP archive");
    }
    let count = LittleEndian::read_u32(&data[4..8]) as usize;
    let table_size = 8usize
        .checked_add(
            count
                .checked_mul(KCAPV2_ENTRY_SIZE)
                .ok_or_else(|| EthornellError::Parse("KCAP index size overflow".into()))?,
        )
        .ok_or_else(|| EthornellError::Parse("KCAP index size overflow".into()))?;
    if count > 1_000_000 || table_size > data.len() {
        return parse_error("truncated or implausible KCAP index");
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let pos = 8 + index * KCAPV2_ENTRY_SIZE;
        let entry_type = LittleEndian::read_u32(&data[pos..pos + 4]);
        let name = cp932_name(&data[pos + 4..pos + 28]);
        let offset = LittleEndian::read_u32(&data[pos + 28..pos + 32]);
        let size = LittleEndian::read_u32(&data[pos + 32..pos + 36]);
        let end = u64::from(offset) + u64::from(size);
        if archive_len.is_some_and(|len| end > len) {
            return parse_error(format!("KCAP member {name:?} is outside the archive"));
        }
        entries.push(KcapEntry {
            index,
            entry_type,
            name,
            offset,
            size,
        });
    }
    Ok(KcapArchive {
        entries,
        table_size,
    })
}

/// Parse a complete KCAPv2 archive image, validating that every member range
/// lies inside the input archive image.
pub fn parse_kcapv2(data: &[u8]) -> Result<KcapArchive> {
    parse_kcapv2_impl(data, Some(data.len() as u64))
}

/// Parse only the KCAPv2 index. Member ranges are intentionally not checked
/// against the input length so large archives can be accessed through a
/// streaming file-backed provider; that provider must validate ranges against
/// the real file length before reading.
pub fn parse_kcapv2_index(table_data: &[u8]) -> Result<KcapArchive> {
    parse_kcapv2_impl(table_data, None)
}

/// Decode retail KCAP LZSS using its exact initial 4 KiB ring state.
///
/// Positions 0..4077 begin as spaces, positions 4078..4095 begin as zeroed
/// static storage, and insertion starts at 4078 (0xFEE).
pub fn decompress_kcap_lzss(data: &[u8], output_size: usize) -> Result<Vec<u8>> {
    if output_size > KCAP_MAX_DECODED_MEMBER_BYTES {
        return parse_error(format!(
            "KCAP decoded member is too large: {output_size} bytes"
        ));
    }
    let mut dictionary = [0u8; 4096];
    dictionary[..0xFEE].fill(b' ');
    let mut dictionary_position = 0xFEEusize;
    let mut out = Vec::with_capacity(output_size);
    let mut position = 0usize;
    let mut control = 0u32;
    while out.len() < output_size && position < data.len() {
        control >>= 1;
        if control & 0x100 == 0 {
            control = u32::from(data[position]) | 0xff00;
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
            dictionary_position = (dictionary_position + 1) & 0xfff;
        } else {
            if position + 1 >= data.len() {
                break;
            }
            let low = usize::from(data[position]);
            let high = usize::from(data[position + 1]);
            position += 2;
            let mut source = low | ((high & 0xf0) << 4);
            let repeat = (high & 0x0f) + 3;
            for _ in 0..repeat {
                if out.len() >= output_size {
                    break;
                }
                let value = dictionary[source];
                source = (source + 1) & 0xfff;
                out.push(value);
                dictionary[dictionary_position] = value;
                dictionary_position = (dictionary_position + 1) & 0xfff;
            }
        }
    }
    if out.len() != output_size {
        return parse_error(format!(
            "KCAP LZSS underrun: got {} of {output_size} bytes",
            out.len()
        ));
    }
    Ok(out)
}

pub fn extract_kcapv2_member(data: &[u8], entry: &KcapEntry) -> Result<Vec<u8>> {
    let start = usize::try_from(entry.offset)
        .map_err(|_| EthornellError::Parse("KCAP offset does not fit usize".into()))?;
    let size = usize::try_from(entry.size)
        .map_err(|_| EthornellError::Parse("KCAP size does not fit usize".into()))?;
    let end = start
        .checked_add(size)
        .ok_or_else(|| EthornellError::Parse("KCAP member range overflow".into()))?;
    if end > data.len() {
        return parse_error(format!(
            "KCAP member {:?} is outside the archive",
            entry.name
        ));
    }
    let stored = &data[start..end];
    if entry.size == 0 {
        return Ok(Vec::new());
    }
    match entry.entry_type {
        0 => Ok(stored.to_vec()),
        1 => {
            if stored.len() < 8 {
                return parse_error(format!("truncated compressed KCAP member {:?}", entry.name));
            }
            let compressed_size = LittleEndian::read_u32(&stored[..4]) as usize;
            let original_size = LittleEndian::read_u32(&stored[4..8]) as usize;
            if compressed_size != stored.len() {
                return parse_error(format!(
                    "KCAP compressed-size mismatch for {:?}",
                    entry.name
                ));
            }
            decompress_kcap_lzss(&stored[8..], original_size)
        }
        value => parse_error(format!(
            "unsupported KCAP entry type {value} for {:?}",
            entry.name
        )),
    }
}

/// Write a KCAPv2 archive using stored, uncompressed members.
///
/// This is primarily useful for synthetic fixtures and validation. Production
/// translation support is intended to use runtime overlays rather than rewrite
/// owner archives.
pub fn write_kcapv2_uncompressed(rows: &[(u32, String, Vec<u8>)]) -> Result<Vec<u8>> {
    let count = rows.len();
    let mut position = 8 + count * KCAPV2_ENTRY_SIZE;
    let mut table = Vec::new();
    let mut payload = Vec::new();
    for (original_type, name, data) in rows {
        let (encoded, _, had_errors) = SHIFT_JIS.encode(name);
        if had_errors || encoded.is_empty() || encoded.len() > 23 || encoded.contains(&0) {
            return parse_error(format!("bad KCAP member name {name:?}"));
        }
        let entry_type = if data.is_empty() { *original_type } else { 0 };
        let offset = u32::try_from(position)
            .map_err(|_| EthornellError::Parse("KCAP output offset exceeds u32".into()))?;
        table.extend_from_slice(&entry_type.to_le_bytes());
        let name_start = table.len();
        table.extend_from_slice(&encoded);
        table.resize(name_start + 24, 0);
        table.extend_from_slice(&offset.to_le_bytes());
        table.extend_from_slice(&(data.len() as u32).to_le_bytes());
        payload.extend_from_slice(data);
        position += data.len();
    }
    let mut out = Vec::with_capacity(position);
    out.extend_from_slice(KCAP_MAGIC);
    out.extend_from_slice(&(count as u32).to_le_bytes());
    out.extend_from_slice(&table);
    out.extend_from_slice(&payload);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lzss_initial_ring_has_spaces_then_zero_static_tail() {
        let compressed = [0x00, 0x00, 0x00];
        assert_eq!(decompress_kcap_lzss(&compressed, 3).unwrap(), b"   ");
        let compressed_tail_reference = [0x00, 0xee, 0xf0];
        assert_eq!(
            decompress_kcap_lzss(&compressed_tail_reference, 3).unwrap(),
            [0, 0, 0]
        );
    }

    #[test]
    fn lzss_literal_control_bit_copies_byte() {
        let compressed = [0x01, b'X'];
        assert_eq!(decompress_kcap_lzss(&compressed, 1).unwrap(), b"X");
    }

    #[test]
    fn stored_archive_roundtrips_member() {
        let blob = write_kcapv2_uncompressed(&[(1, "00000.SDT".into(), b"abc".to_vec())]).unwrap();
        let archive = parse_kcapv2(&blob).unwrap();
        assert_eq!(archive.entries.len(), 1);
        assert_eq!(archive.entries[0].entry_type, 0);
        assert_eq!(
            extract_kcapv2_member(&blob, &archive.entries[0]).unwrap(),
            b"abc"
        );
        assert!(archive.find_entry("00000.sdt").is_some());
    }

    #[test]
    fn index_only_parse_accepts_truncated_payload_input() {
        let blob =
            write_kcapv2_uncompressed(&[(1, "00000.sdt".into(), b"abcdef".to_vec())]).unwrap();
        let table_len = 8 + KCAPV2_ENTRY_SIZE;
        let index = parse_kcapv2_index(&blob[..table_len]).unwrap();
        assert_eq!(index.entries.len(), 1);
        assert!(parse_kcapv2(&blob[..table_len]).is_err());
    }

    fn literal_lzss(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for chunk in data.chunks(8) {
            out.push(((1u16 << chunk.len()) - 1) as u8);
            out.extend_from_slice(chunk);
        }
        out
    }

    #[test]
    fn compressed_archive_member_roundtrips_literals() {
        let plain = b"literal compressed member";
        let compressed = literal_lzss(plain);
        let stored_len = 8 + compressed.len();
        let mut blob = Vec::new();
        blob.extend_from_slice(KCAP_MAGIC);
        blob.extend_from_slice(&1u32.to_le_bytes());
        blob.extend_from_slice(&1u32.to_le_bytes());
        blob.extend_from_slice(b"00000.SDT");
        blob.extend_from_slice(&[0; 15]);
        blob.extend_from_slice(&(44u32).to_le_bytes());
        blob.extend_from_slice(&(stored_len as u32).to_le_bytes());
        blob.extend_from_slice(&(stored_len as u32).to_le_bytes());
        blob.extend_from_slice(&(plain.len() as u32).to_le_bytes());
        blob.extend_from_slice(&compressed);
        let archive = parse_kcapv2(&blob).unwrap();
        assert_eq!(
            extract_kcapv2_member(&blob, &archive.entries[0]).unwrap(),
            plain
        );
    }
}
