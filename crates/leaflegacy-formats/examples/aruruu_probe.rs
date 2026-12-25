//! Aruruu-to-Asobo boot probe: parse-level compatibility measurement of the
//! fan-disc scripts against the known leaflegacy opcode tables. Read-only
//! measurement harness — owner-local retail data paths are argv inputs.
//!
//! Usage: aruruu_probe <sdt-file> [<sdt-file>...]
//!
//! For each file: parse under both the KcapRoutes and Kusari profiles, report
//! instruction counts, parse failures, first divergence, opcode-use inventory,
//! and block/branch alignment checks. The alignment checks are the
//! signature-level evidence: an SDT stream is self-synchronizing only when
//! every parameter shape is right, so wrong-table parses desynchronize.

use leaflegacy_formats::{SdtProfile, parse_sdt_with_profile};

use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: aruruu_probe <sdt-file>...");
        std::process::exit(2);
    }
    for arg in &args {
        let path = Path::new(arg);
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(err) => {
                println!("{arg}: read error: {err}");
                continue;
            }
        };
        println!("=== {} ({} bytes)", path.display(), data.len());
        for profile in [
            SdtProfile::KcapRoutes,
            SdtProfile::Kusari,
            SdtProfile::AruruuLauncher,
        ] {
            match parse_sdt_with_profile(&data, profile) {
                Ok(document) => {
                    let mut use_counts: BTreeMap<String, u64> = BTreeMap::new();
                    for ins in &document.instructions {
                        *use_counts.entry(ins.name.clone()).or_default() += 1;
                    }
                    // block alignment: nonzero block table entries must land
                    // exactly on instruction boundaries.
                    let blocks = document.block_addresses();
                    let nonzero_blocks = blocks.iter().filter(|a| **a != 0).count();
                    let aligned_blocks = blocks
                        .iter()
                        .filter(|a| **a != 0)
                        .filter(|a| document.instruction_at((**a - 1) as usize).is_some())
                        .count();
                    println!(
                        "  {:?}: OK {} instructions, {} distinct opcodes, blocks {}/{} aligned",
                        profile,
                        document.instructions.len(),
                        use_counts.len(),
                        aligned_blocks,
                        nonzero_blocks,
                    );
                    let top: Vec<(&String, &u64)> = {
                        let mut v: Vec<_> = use_counts.iter().collect();
                        v.sort_by_key(|(_, c)| std::cmp::Reverse(**c));
                        v.truncate(20);
                        v
                    };
                    for (name, count) in top {
                        println!("    {count:>6} {name}");
                    }
                }
                Err(err) => {
                    println!("  {:?}: FAIL: {}", profile, err);
                }
            }
        }
    }
}
