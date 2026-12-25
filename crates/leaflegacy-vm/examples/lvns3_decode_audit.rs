//! LVNS3 decode audit: decode ALL 8,022 message entries through the Rust
//! font/glyph pipeline and report end-clean + missing-glyph counts — the
//! corpus-wide mirror of the extractor's 8,022/8,022 validation.
//!
//! usage: lvns3_decode_audit <LVNS3SCN.PAK> <thfont.tbl>

use leaflegacy_formats::{parse_leafpack, extract_leafpack_member, parse_scn_container, split_indexed_block};
use leaflegacy_vm::LvnsFontTable;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: lvns3_decode_audit <LVNS3SCN.PAK> <thfont.tbl>");
        std::process::exit(2);
    }
    let data = std::fs::read(&args[0]).expect("read archive");
    let font_bytes = std::fs::read(&args[1]).expect("read font table");
    let font = LvnsFontTable::from_bytes(&font_bytes);
    let archive = parse_leafpack(&data).expect("parse leafpack");
    let mut entries_total = 0usize;
    let mut end_clean = 0usize;
    let mut missing_glyphs = 0usize;
    let mut glyphs_total = 0usize;
    for entry in &archive.entries {
        if !entry.name.to_ascii_lowercase().ends_with(".scn") {
            continue;
        }
        let payload = extract_leafpack_member(&data, entry).expect("extract");
        let blocks = match parse_scn_container(&payload) {
            Ok(b) => b,
            Err(_) => continue,
        };
        if blocks.len() < 2 {
            continue;
        }
        let messages = split_indexed_block(&blocks[1].plaintext).expect("split");
        for message in &messages {
            entries_total += 1;
            let mut pos = 0usize;
            let mut terminated = false;
            while pos < message.len() {
                let value = message[pos];
                pos += 1;
                if value == 0xaf {
                    terminated = true;
                    break;
                }
                if value < 0x20 {
                    if pos >= message.len() {
                        break;
                    }
                    let code = ((value as u16) << 8) | message[pos] as u16;
                    pos += 1;
                    glyphs_total += 1;
                    if font.glyph(code).is_none() {
                        missing_glyphs += 1;
                    }
                    continue;
                }
                // skip operands per the width table — reuse the VM's width
                // knowledge by checking the extraction-validated table
                let width = lvns_width(value);
                pos = (pos + width).min(message.len());
            }
            entries_total += 0; // counted above
            if terminated {
                end_clean += 1;
            }
        }
    }
    println!("message entries: {entries_total}");
    println!("end-clean: {end_clean}");
    println!("glyphs total: {glyphs_total}");
    println!("missing glyphs: {missing_glyphs}");
}

fn lvns_width(value: u8) -> usize {
    match value {
        0x3c | 0x3d | 0x3f | 0x40 | 0x41 | 0x42 | 0x45 | 0x46 | 0x47 | 0x48 | 0x72 | 0x73
        | 0x77 | 0x78 | 0x7b | 0x7c | 0x80 | 0x83 | 0x84 | 0x87 | 0xa0 | 0xa4 | 0xa5 | 0xb4
        | 0xb5 | 0xb6 | 0xb7 | 0xb9 | 0xbc | 0xcf | 0xf3 | 0xf5 | 0xf6 | 0xf7 | 0xf8 => 1,
        0x44 | 0x61 | 0x62 | 0xa2 | 0xa7 | 0xba | 0xc8 | 0xcc | 0xce => 2,
        0x43 | 0xbd | 0xbe | 0xbf | 0xc0 | 0xc1 | 0xc2 | 0xc3 => 3,
        0xc4 => 6,
        0xc5 | 0xc6 => 9,
        _ => 0,
    }
}
