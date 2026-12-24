// AR10 archive support for the Comic Party DCE generation of the legacy Leaf
// family. AR10 is the console-generation container: a fixed 13-byte header
// ('ar10' + u32 count + u32 data base + u8 archive key), a count-sized table
// of NUL-terminated CP932 names each followed by a u32 data-relative offset,
// and the member payloads concatenated at the data base. Every member is XOR
// encrypted: the stored stream opens with a u32 plaintext size, one key-
// length byte XORed with the archive key, that many key bytes, and then the
// ciphertext — each payload byte xors against the cycling key bytes only.
// Format ground truth: tools/leaflegacy.py parse_ar10/extract_ar10_member,
// validated extraction-side byte-exact against the retail DCE SCRIPT.AR1
// corpus (1,257/1,257 members round-trip).

use byteorder::{ByteOrder, LittleEndian};
use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

pub const AR10_MAGIC: &[u8; 4] = b"ar10";
pub const AR10_MAX_DECODED_MEMBER_BYTES: usize = 256 * 1024 * 1024;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ar10Entry {
    pub index: usize,
    pub name: String,
    /// Offset within the data region as stored in the index.
    pub relative_offset: u32,
    /// Absolute file offset: data_base + relative_offset.
    pub absolute_offset: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ar10Archive {
    pub entries: Vec<Ar10Entry>,
    pub archive_key: u8,
    pub data_base: u32,
}

impl Ar10Archive {
    pub fn find_entry(&self, name: &str) -> Option<&Ar10Entry> {
        self.entries
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    }
}

/// Parse the index of an AR10 archive. `archive_len` — when given —
/// validates the data base against the complete image; individual member
/// extents depend on the variable-length key fields and are validated at
/// extraction time.
pub fn parse_ar10_index_impl(data: &[u8], archive_len: Option<u64>) -> Result<Ar10Archive> {
    if data.len() < 13 || &data[..4] != AR10_MAGIC {
        return parse_error("not an AR10 archive");
    }
    let count = LittleEndian::read_u32(&data[4..8]) as usize;
    if count > 1_000_000 {
        return parse_error("implausible AR10 member count");
    }
    let data_base = LittleEndian::read_u32(&data[8..12]);
    let archive_key = data[12];
    let mut position = 13usize;
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let name_end = data[position..]
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| EthornellError::Parse("truncated AR10 member name".into()))?
            + position;
        let name = SHIFT_JIS.decode(&data[position..name_end]).0.into_owned();
        position = name_end + 1;
        if position + 4 > data.len() {
            return parse_error("truncated AR10 index");
        }
        let relative_offset = LittleEndian::read_u32(&data[position..position + 4]);
        position += 4;
        entries.push(Ar10Entry {
            index,
            name,
            relative_offset,
            absolute_offset: data_base.wrapping_add(relative_offset),
        });
    }
    if position as u64 != u64::from(data_base) {
        return parse_error(format!(
            "AR10 data base mismatch: directory ends at {position:#x}, header says {data_base:#x}"
        ));
    }
    if archive_len.is_some_and(|len| u64::from(data_base) > len) {
        return parse_error("AR10 data base is outside the archive");
    }
    Ok(Ar10Archive {
        entries,
        archive_key,
        data_base,
    })
}

pub fn parse_ar10_archive(data: &[u8]) -> Result<Ar10Archive> {
    parse_ar10_index_impl(data, Some(data.len() as u64))
}

pub fn parse_ar10_index(table_data: &[u8]) -> Result<Ar10Archive> {
    parse_ar10_index_impl(table_data, None)
}

/// XOR-decrypt one member. Layout at the member's absolute offset:
/// u32 plaintext size, u8 key-length XOR archive key, key bytes, ciphertext.
/// The ciphertext length equals the plaintext size exactly — trailing bytes
/// up to the next member belong to subsequent members, not padding.
pub fn decrypt_ar10_member(stored: &[u8], archive_key: u8) -> Result<Vec<u8>> {
    if stored.len() < 5 {
        return parse_error("truncated AR10 member header");
    }
    let size = LittleEndian::read_u32(&stored[..4]) as usize;
    let key_length = (stored[4] ^ archive_key) as usize;
    if key_length == 0 {
        return parse_error("AR10 member key is empty");
    }
    if 5 + key_length + size > stored.len() {
        return parse_error("truncated AR10 member payload");
    }
    if size > AR10_MAX_DECODED_MEMBER_BYTES {
        return parse_error("AR10 member plaintext size is implausible");
    }
    let key = &stored[5..5 + key_length];
    let ciphertext = &stored[5 + key_length..5 + key_length + size];
    let mut out = Vec::with_capacity(size);
    for (index, byte) in ciphertext.iter().enumerate() {
        out.push(byte ^ key[index % key_length]);
    }
    Ok(out)
}

pub fn extract_ar10_member(data: &[u8], archive_key: u8, entry: &Ar10Entry) -> Result<Vec<u8>> {
    let base = entry.absolute_offset as usize;
    if base + 5 > data.len() {
        return parse_error(format!(
            "AR10 member {:?} is outside the archive",
            entry.name
        ));
    }
    let size = LittleEndian::read_u32(&data[base..base + 4]) as usize;
    let key_length = (data[base + 4] ^ archive_key) as usize;
    let end = base + 5 + key_length + size;
    if end > data.len() {
        return parse_error(format!("truncated AR10 member {:?}", entry.name));
    }
    decrypt_ar10_member(&data[base..end], archive_key)
}
