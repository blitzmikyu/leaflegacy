// LVNS3 keyed LEAFPACK archive + SCN two-block LZSS container formats.
//
// Ported from tools/leaflegacy.py (parse_leafpack / extract_leafpack_member /
// parse_scn_container / split_indexed_block), whose corpus-wide validation
// against both To Heart editions is documented in
// docs/leaflegacy-toheart97-support.md: 993/993 SCN + 584/584 DAT members
// parse, every SCN container holds exactly two blocks, every block splits
// into indexed entries without rejections, 8,022/8,022 message entries
// decode end-clean.
//
// Format facts (Python + probe evidence):
// - Archive: 'LEAFPACK' magic + u16 count, 24-byte entries in a trailer
//   table, both member payloads and the table itself keyed by
//   position-dependent subtraction of a 12-byte key (decryption subtracts).
// - Entry layout: 8-byte stem + 3-byte extension + NUL pad (12 bytes total),
//   then u32 offset, u32 size, u32 next-offset.
// - SCN container: 16-byte header (u16 at 0, u16 sector-ish offsets),
//   then per-block u32 plaintext size + inverted-bit LZSS stream, blocks
//   16-byte aligned, zero-padded tail. Block plaintext is the LZSS output
//   XORed with 0xff.
// - Each block is an indexed table: u16 count, count u16 offsets, then
//   entry data. Message entries end in 0xAF.

use leaflegacy_core::{EthornellError, Result};

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

/// The To Heart renewal/1997 LEAFPACK key (both editions share it —
/// measured byte-identical in the 2026-12-24 probe). Exactly 11 bytes,
// matching the retail executable's `% 0xb` decryption loop (FUN_0040c330).
pub const TOHEART_LEAFPACK_KEY: [u8; 11] = [
    0xd1, 0x58, 0x6a, 0x56, 0x9a, 0x13, 0xa5, 0xf7, 0x7c, 0x3e, 0x74,
];

fn xor_sub(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter()
        .enumerate()
        .map(|(index, value)| value.wrapping_sub(key[index % key.len()]))
        .collect()
}

#[derive(Debug, Clone)]
pub struct LeafpackEntry {
    pub index: usize,
    pub name: String,
    pub offset: usize,
    pub size: usize,
    pub next_offset: usize,
}

#[derive(Debug, Clone)]
pub struct LeafpackArchive {
    pub entries: Vec<LeafpackEntry>,
    pub table_offset: usize,
    pub count: usize,
}

impl LeafpackArchive {
    /// Case-insensitive member lookup, matching Leaf loader behavior.
    pub fn find_entry(&self, name: &str) -> Option<&LeafpackEntry> {
        let needle = name.to_ascii_lowercase();
        self.entries
            .iter()
            .find(|entry| entry.name.to_ascii_lowercase() == needle)
    }
}

pub fn parse_leafpack(data: &[u8]) -> Result<LeafpackArchive> {
    parse_leafpack_with_key(data, &TOHEART_LEAFPACK_KEY)
}

pub fn parse_leafpack_with_key(data: &[u8], key: &[u8]) -> Result<LeafpackArchive> {
    if key.is_empty() {
        return parse_error("LEAFPACK encryption key is empty");
    }
    if data.len() < 10 || &data[..8] != b"LEAFPACK" {
        return parse_error("not a LEAFPACK archive");
    }
    let count = u16::from_le_bytes([data[8], data[9]]) as usize;
    let table_size = count * 24;
    if data.len() < 10 + table_size {
        return parse_error("truncated LEAFPACK table");
    }
    let table_offset = data.len() - table_size;
    if table_offset < 10 {
        return parse_error("LEAFPACK table overlaps header");
    }
    let table = xor_sub(&data[table_offset..], key);
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let record = &table[index * 24..(index + 1) * 24];
        let stem = cp932_trim(&record[..8]);
        let ext = cp932_trim(&record[8..11]);
        let name = if ext.is_empty() {
            stem
        } else {
            format!("{stem}.{ext}")
        };
        let offset = u32::from_le_bytes([record[12], record[13], record[14], record[15]]) as usize;
        let size = u32::from_le_bytes([record[16], record[17], record[18], record[19]]) as usize;
        let next_offset =
            u32::from_le_bytes([record[20], record[21], record[22], record[23]]) as usize;
        if offset < 10 || offset + size > table_offset {
            return parse_error(format!(
                "LEAFPACK member {name:?} is outside the payload area"
            ));
        }
        entries.push(LeafpackEntry {
            index,
            name,
            offset,
            size,
            next_offset,
        });
    }
    Ok(LeafpackArchive {
        entries,
        table_offset,
        count,
    })
}

fn cp932_trim(raw: &[u8]) -> String {
    let end = raw
        .iter()
        .position(|b| *b == 0)
        .unwrap_or(raw.len());
    let trimmed = &raw[..end];
    let trimmed_len = trimmed
        .iter()
        .rposition(|b| *b != b' ')
        .map(|p| p + 1)
        .unwrap_or(0);
    crate::sdt::cp932_lossy(&trimmed[..trimmed_len]).to_string()
}

pub fn extract_leafpack_member(data: &[u8], entry: &LeafpackEntry) -> Result<Vec<u8>> {
    extract_leafpack_member_with_key(data, entry, &TOHEART_LEAFPACK_KEY)
}

pub fn extract_leafpack_member_with_key(
    data: &[u8],
    entry: &LeafpackEntry,
    key: &[u8],
) -> Result<Vec<u8>> {
    if entry.offset + entry.size > data.len() {
        return parse_error(format!(
            "LEAFPACK member {:?} is outside the archive",
            entry.name
        ));
    }
    Ok(xor_sub(&data[entry.offset..entry.offset + entry.size], key))
}

// ---------------------------------------------------------------------------
// SCN container

/// Inverted-bit LZSS decompressor for the SCN container. Mirrors
/// tools/leaflegacy.py `toheart_scn_lzss_decompress`: flag bits are inverted
/// (0 = literal), compressed stream bytes are XORed with 0xff on read, ring
// is 4 KiB initialized to zero, output is capped at `output_size`.
/// Inverted-bit LVNS/SCN LZSS decompressor — the exact port of
/// tools/leaflegacy.py `toheart_scn_lzss_decompress`: ring initialized to
/// 0xff, insertion at 0xFEE, flag bits consumed MSB-first (set bit = pair,
/// clear = literal), literals copied raw, pair bytes XORed with 0xff before
/// use. The OUTPUT stays xored — the caller applies the final ^0xff pass,
/// preserving exact consumed-input accounting.
fn scn_lzss_decompress(data: &[u8], output_size: usize) -> Result<(Vec<u8>, usize)> {
    let mut ring = [0xffu8; 4096];
    let mut ring_position = 0xFEEusize;
    let mut out = Vec::with_capacity(output_size);
    let mut position = 0usize;
    while out.len() < output_size {
        if position >= data.len() {
            return parse_error("SCN LZSS input underrun");
        }
        let flags = data[position];
        position += 1;
        for bit in (0..8).rev() {
            if out.len() >= output_size {
                break;
            }
            if (flags >> bit) & 1 == 0 {
                if position >= data.len() {
                    return parse_error("SCN LZSS literal underrun");
                }
                let value = data[position];
                position += 1;
                out.push(value);
                ring[ring_position] = value;
                ring_position = (ring_position + 1) & 0xfff;
            } else {
                if position + 1 >= data.len() {
                    return parse_error("SCN LZSS pair underrun");
                }
                let first = data[position] ^ 0xff;
                let second = data[position + 1] ^ 0xff;
                position += 2;
                let source = ((first >> 4) as usize) | ((second as usize) << 4);
                let length = (first & 15) as usize + 3;
                for copy_index in 0..length {
                    let value = ring[(source + copy_index) & 0xfff];
                    out.push(value);
                    ring[ring_position] = value;
                    ring_position = (ring_position + 1) & 0xfff;
                    if out.len() >= output_size {
                        break;
                    }
                }
            }
        }
    }
    Ok((out, position))
}

#[derive(Debug, Clone)]
pub struct ScnBlock {
    pub index: usize,
    pub plaintext: Vec<u8>,
    pub container_offset: usize,
    pub compressed_size: usize,
}

/// Parse an SCN two-block container. Mirrors parse_scn_container: the
/// two-byte `\x01\x00` system/placeholder shape yields zero blocks.
pub fn parse_scn_container(data: &[u8]) -> Result<Vec<ScnBlock>> {
    if data == b"\x01\x00" {
        return Ok(Vec::new());
    }
    if data.len() < 16 {
        return parse_error("truncated SCN container header");
    }
    let mut blocks = Vec::new();
    let mut position = 16usize;
    while position + 4 <= data.len() {
        let output_size = u32::from_le_bytes([
            data[position],
            data[position + 1],
            data[position + 2],
            data[position + 3],
        ]) as usize;
        if output_size == 0 {
            break;
        }
        let (compressed, consumed) = scn_lzss_decompress(&data[position + 4..], output_size)?;
        let plaintext: Vec<u8> = compressed.iter().map(|v| v ^ 0xff).collect();
        let index = blocks.len();
        blocks.push(ScnBlock {
            index,
            plaintext,
            container_offset: position,
            compressed_size: consumed,
        });
        position = (position + 4 + consumed + 15) & !15;
    }
    if position > data.len() {
        return parse_error("SCN block alignment overruns container");
    }
    if data[position..].iter().any(|v| *v != 0) {
        return parse_error("nonzero trailing data in SCN container");
    }
    Ok(blocks)
}

/// Split an indexed SCN block into its entries (u16 count + u16 offsets).
pub fn split_indexed_block(block: &[u8]) -> Result<Vec<Vec<u8>>> {
    if block.len() < 2 {
        return parse_error("truncated indexed SCN block");
    }
    let count = u16::from_le_bytes([block[0], block[1]]) as usize;
    if 2 + count * 2 > block.len() {
        return parse_error("truncated indexed SCN entry table");
    }
    let mut offsets = Vec::with_capacity(count);
    for index in 0..count {
        offsets.push(u16::from_le_bytes([block[2 + index * 2], block[3 + index * 2]]) as usize);
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        let start = offsets[index];
        let end = if index + 1 < count {
            offsets[index + 1]
        } else {
            block.len()
        };
        if start < 2 + count * 2 || end < start || end > block.len() {
            return parse_error(format!("invalid indexed SCN entry span {index}"));
        }
        entries.push(block[start..end].to_vec());
    }
    Ok(entries)
}

/// Indexed-block entry offset lookup matching the retail interpreter's
/// addressing: `*(u16*)(block + 2 + index*2)` is the byte offset of entry
/// `index` within the block. Returns None for out-of-range indices.
pub fn indexed_entry_offset(block: &[u8], index: usize) -> Option<usize> {
    if block.len() < 2 {
        return None;
    }
    let count = u16::from_le_bytes([block[0], block[1]]) as usize;
    if index >= count || 2 + index * 2 + 2 > block.len() {
        return None;
    }
    Some(u16::from_le_bytes([block[2 + index * 2], block[3 + index * 2]]) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xor_sub_roundtrip() {
        let key = &TOHEART_LEAFPACK_KEY;
        let plain = b"hello world, leafpack";
        let mut cipher: Vec<u8> = plain
            .iter()
            .enumerate()
            .map(|(i, v)| v.wrapping_add(key[i % key.len()]))
            .collect();
        let back = xor_sub(&cipher, key);
        assert_eq!(back, plain);
        cipher[0] ^= 1;
        assert_ne!(xor_sub(&cipher, key), plain);
    }

    #[test]
    fn leafpack_key_is_11_bytes() {
        // Documentation-level invariant: the probe key hex
        // 'D1586A569A13A5F77C3E74' is exactly 11 bytes, matching the retail
        // executable's `% 0xb` decryption loop.
        assert_eq!(TOHEART_LEAFPACK_KEY.len(), 11);
        assert_eq!(
            TOHEART_LEAFPACK_KEY
                .iter()
                .map(|b| format!("{b:02X}"))
                .collect::<String>(),
            "D1586A569A13A5F77C3E74"
        );
    }

    #[test]
    fn split_indexed_block_rejects_truncation() {
        assert!(split_indexed_block(&[]).is_err());
        assert!(split_indexed_block(&[1]).is_err());
        // count=1, offset pointing before the entry area is invalid
        assert!(split_indexed_block(&[1, 0, 0, 0, 0xaa]).is_err());
        // count=1 valid: one entry spanning [4, len)
        let block = [1, 0, 4, 0, 0xaa, 0xbb];
        let entries = split_indexed_block(&block).unwrap();
        assert_eq!(entries, vec![vec![0xaa, 0xbb]]);
    }

    #[test]
    fn parse_scn_container_placeholder() {
        let blocks = parse_scn_container(b"\x01\x00").unwrap();
        assert!(blocks.is_empty());
    }
}
