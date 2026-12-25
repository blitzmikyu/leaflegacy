// Quick LGF decode probe: measure MSGWNDMAIN/NAMEFRAME/MSGWAIT dimensions
// and alpha structure for the Aruruu msgWnd chrome binding. With `--png OUT`
// as the first two args, writes every decoded image as a PNG next to the
// measurement rows (PPM-less, uses the image crate through the workspace).
use leaflegacy_formats::decode_lgf;

fn write_png(path: &str, width: u32, height: u32, rgba: &[u8]) {
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec()).expect("png dimensions");
    image.save(path).expect("png write");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut png_prefix: Option<String> = None;
    let mut files: &[String] = &args;
    if args.len() >= 2 && args[0] == "--png" {
        png_prefix = Some(args[1].clone());
        files = &args[2..];
    }
    for arg in files {
        let data = std::fs::read(arg).expect("read");
        match decode_lgf(&data) {
            Ok(image) => {
                println!(
                    "{}: {}x{} bpp={} offset=({}, {})",
                    arg, image.width, image.height, image.bpp, image.offset_x, image.offset_y
                );
                // Alpha statistics: how much of the image is transparent vs opaque.
                let total = (image.width * image.height) as usize;
                let mut transparent = 0usize;
                let mut partial = 0usize;
                let mut opaque = 0usize;
                for index in 0..total {
                    let alpha = image.rgba[index * 4 + 3];
                    if alpha == 0 {
                        transparent += 1;
                    } else if alpha == 255 {
                        opaque += 1;
                    } else {
                        partial += 1;
                    }
                }
                println!(
                    "  alpha: opaque {opaque}/{} ({:.0}%), transparent {transparent}, partial {partial}",
                    total,
                    opaque as f64 * 100.0 / total as f64
                );
                // Row-profile: for each row, count opaque pixels — reveals the
                // window band structure (where text area transparency sits).
                let rows = image.height.min(600);
                let mut bands = Vec::new();
                for y in 0..rows {
                    let mut row_opaque = 0usize;
                    for x in 0..image.width {
                        let index = (y * image.width + x) as usize;
                        if image.rgba[index * 4 + 3] > 0 {
                            row_opaque += 1;
                        }
                    }
                    bands.push((y, row_opaque));
                }
                // Print compressed band profile: transitions between mostly-empty
                // and mostly-full rows.
                let threshold = (image.width as usize) / 4;
                let mut prev_full = false;
                let mut transitions = Vec::new();
                for (y, count) in &bands {
                    let full = *count > threshold;
                    if full != prev_full {
                        transitions.push((*y, full));
                        prev_full = full;
                    }
                }
                println!("  band transitions (row, opaque-dominant): {transitions:?}");
                if let Some(prefix) = &png_prefix {
                    let stem = std::path::Path::new(arg)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("image")
                        .replace('.', "_");
                    let out = format!("{prefix}-{stem}.png");
                    write_png(&out, image.width, image.height, &image.rgba);
                    println!("  wrote {out}");
                }
            }
            Err(err) => println!("{arg}: decode FAIL {err}"),
        }
    }
}
