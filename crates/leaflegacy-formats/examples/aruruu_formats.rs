//! Aruruu probe part 2: run the existing leaflegacy format parsers against the
//! subgame asset containers. Measures concretely what is supported by
//! construction. Read-only; paths are argv.
//!
//! usage: aruruu_formats <ar10-file> [<ar10-file>...]

use leaflegacy_formats::{decode_lgf, parse_ar10_archive, extract_ar10_member};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: aruruu_formats <ar10-file>...");
        std::process::exit(2);
    }
    for arg in &args {
        let data = std::fs::read(arg).unwrap();
        println!("=== {arg} ({} bytes)", data.len());
        match parse_ar10_archive(&data) {
            Ok(archive) => {
                println!(
                    "  ar10: {} members, key {:#x}, data_base {:#x}",
                    archive.entries.len(),
                    archive.archive_key,
                    archive.data_base
                );
                for entry in archive.entries.iter().take(6) {
                    match extract_ar10_member(&data, archive.archive_key, entry) {
                        Ok(blob) => {
                            println!(
                                "    {} -> {} bytes head {:02x?}",
                                entry.name,
                                blob.len(),
                                &blob[..blob.len().min(16)]
                            );
                            // try text decode for .bin members
                            if entry.name.ends_with(".bin") {
                                let text: String = blob
                                    .iter()
                                    .take(200)
                                    .map(|b| {
                                        if (0x20..0x7f).contains(b) {
                                            *b as char
                                        } else {
                                            '.'
                                        }
                                    })
                                    .collect();
                                println!("      ascii: {text}");
                            }
                            if entry.name.ends_with(".cz2") || entry.name.ends_with(".sd") {
                                println!("      (media member)");
                            }
                        }
                        Err(err) => println!("    {} extract FAIL: {err}", entry.name),
                    }
                }
            }
            Err(err) => println!("  ar10 parse FAIL: {err}"),
        }
    }
    // LGF sanity check on argv-independent decoded file if present
    if std::path::Path::new("/mnt/d/tmp/aruruu-probe/lgf-sample.bin").exists() {
        let data = std::fs::read("/mnt/d/tmp/aruruu-probe/lgf-sample.bin").unwrap();
        match decode_lgf(&data) {
            Ok(img) => println!(
                "lgf sample decode OK: {}x{} bpp {} offsets {}/{}",
                img.width, img.height, img.bpp, img.offset_x, img.offset_y
            ),
            Err(err) => println!("lgf sample decode FAIL: {err}"),
        }
    }
    // cz2-vs-cz10 kinship test: rewrite magic in-memory and try the cz10 decoder
    if std::path::Path::new("/mnt/d/tmp/aruruu-probe/cz2-sample.bin").exists() {
        let mut data = std::fs::read("/mnt/d/tmp/aruruu-probe/cz2-sample.bin").unwrap();
        println!("cz2 sample: {} bytes magic {:02x?}", data.len(), &data[..4]);
        data[..4].copy_from_slice(b"cz10");
        match leaflegacy_formats::decode_cz10(&data, None) {
            Ok(img) => {
                let nonzero = img.rgba.iter().filter(|b| **b != 0).count();
                println!(
                    "cz2-as-cz10 decode OK: {}x{} channels {} rgba {} bytes nonzero {}",
                    img.width,
                    img.height,
                    img.channels,
                    img.rgba.len(),
                    nonzero
                );
                // statistical sanity: pixel entropy — random garbage vs image
                let mut hist = [0u32; 256];
                for b in img.rgba.iter().step_by(4) {
                    hist[*b as usize] += 1;
                }
                let total = img.rgba.len() / 4;
                let top = hist.iter().max().unwrap();
                println!(
                    "  red-channel top-bin share {}/{} = {:.3} (image-like if structured)",
                    top, total, *top as f64 / total as f64
                );
            }
            Err(err) => println!("cz2-as-cz10 decode FAIL: {err}"),
        }
    }
}
