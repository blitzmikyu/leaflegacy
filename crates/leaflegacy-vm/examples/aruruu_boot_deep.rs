//! Aruruu deep-boot measurement: run without the first-message stop and
//! measure how far execution gets before missing semantics bite.

use leaflegacy_vm::{HeadlessConfig, KcapScriptProvider, TextOverlay, run_headless_boot};
use leaflegacy_formats::SdtProfile;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: aruruu_boot_deep <script.pak> <routes|kusari> [max]");
        std::process::exit(2);
    }
    let profile = match args[1].as_str() {
        "routes" => SdtProfile::KcapRoutes,
        "kusari" => SdtProfile::Kusari,
        _ => std::process::exit(2),
    };
    let max = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(200_000u64);
    let provider = match KcapScriptProvider::open_with_profile(&args[0], Some(profile)) {
        Ok(p) => p,
        Err(err) => {
            println!("open FAIL: {err}");
            std::process::exit(1);
        }
    };
    let config = HeadlessConfig {
        max_instructions: max,
        stop_at_first_message: false,
        include_text: true,
    };
    match run_headless_boot(provider, TextOverlay::empty(), config) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
        }
        Err(err) => {
            println!("boot FAIL: {err}");
            std::process::exit(1);
        }
    }
}
