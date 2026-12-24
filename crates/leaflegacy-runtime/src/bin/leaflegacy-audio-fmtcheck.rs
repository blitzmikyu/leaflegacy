//! Audio format validation: probes duration math against real retail
//! assets. Reads files passed on the command line and prints one JSON
//! object per file with the engine-probed duration, for comparison
//! against ffprobe ground truth in the lane evidence.

use leaflegacy_runtime::audio::{ogg_duration_ms, wav_duration_ms};

fn main() {
    let mut any = false;
    for path in std::env::args().skip(1) {
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                println!("{{\"file\": {:?}, \"error\": {:?}}}", path, error.to_string());
                continue;
            }
        };
        let name = std::path::Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let upper = name.to_ascii_uppercase();
        let probed = if upper.starts_with("BGM_") || upper.ends_with(".OGG")
            || upper.ends_with(".OGGA") || upper.ends_with(".OGGB")
        {
            ogg_duration_ms(&bytes)
        } else {
            wav_duration_ms(&bytes)
        };
        println!(
            "{{\"file\": {:?}, \"size\": {}, \"probed_ms\": {}}}",
            name,
            bytes.len(),
            probed.map(|v| format!("{v:.1}")).unwrap_or_else(|| "null".to_string())
        );
        any = true;
    }
    if !any {
        eprintln!("usage: leaflegacy-audio-fmtcheck FILE...");
    }
}
