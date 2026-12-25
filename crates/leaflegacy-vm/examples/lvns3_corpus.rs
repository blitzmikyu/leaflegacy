//! LVNS3 corpus validation harness: parse every member of LVNS3SCN.PAK
//! through the Rust leafpack/scn formats and report the parse rate — the
//! Rust-port mirror of the Python probe's 993/993 corpus validation.
//!
//! usage: lvns3_corpus <LVNS3SCN.PAK>

use leaflegacy_formats::{parse_leafpack, extract_leafpack_member, parse_scn_container, split_indexed_block};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: lvns3_corpus <LVNS3SCN.PAK>");
        std::process::exit(2);
    }
    let data = std::fs::read(&args[0]).expect("read archive");
    let archive = parse_leafpack(&data).expect("parse leafpack");
    let mut members = 0usize;
    let mut parsed = 0usize;
    let mut two_block = 0usize;
    let mut indexed_ok = 0usize;
    let mut placeholders = 0usize;
    let mut message_entries = 0usize;
    let mut event_entries = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for entry in &archive.entries {
        if !entry.name.to_ascii_lowercase().ends_with(".scn") {
            continue;
        }
        members += 1;
        let payload = match extract_leafpack_member(&data, entry) {
            Ok(p) => p,
            Err(err) => {
                failures.push(format!("{}: extract {err}", entry.name));
                continue;
            }
        };
        let blocks = match parse_scn_container(&payload) {
            Ok(b) => b,
            Err(err) => {
                failures.push(format!("{}: container {err}", entry.name));
                continue;
            }
        };
        if blocks.is_empty() {
            placeholders += 1;
            parsed += 1;
            continue;
        }
        if blocks.len() == 2 {
            two_block += 1;
        }
        parsed += 1;
        let mut ok = true;
        for block in &blocks {
            match split_indexed_block(&block.plaintext) {
                Ok(entries) => {
                    if block.index == 0 {
                        event_entries += entries.len();
                    } else if block.index == 1 {
                        message_entries += entries.len();
                    }
                }
                Err(err) => {
                    failures.push(format!("{}: block{} {err}", entry.name, block.index));
                    ok = false;
                }
            }
        }
        if ok {
            indexed_ok += 1;
        }
    }
    println!("members: {members}");
    println!("containers parsed: {parsed}");
    println!("two-block containers: {two_block}");
    println!("placeholders: {placeholders}");
    println!("indexed-clean scripts: {indexed_ok}");
    println!("event entries total: {event_entries}");
    println!("message entries total: {message_entries}");
    println!("failures: {}", failures.len());
    for failure in failures.iter().take(10) {
        println!("  {failure}");
    }
}
