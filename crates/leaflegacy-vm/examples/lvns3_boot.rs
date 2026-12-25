//! LVNS3 boot harness: open LVNS3SCN.PAK, boot the scene VM on script 0,
//! auto-advance through choices/keywaits, and emit the execution report as
//! JSON. Validation harness for the To Heart scene-VM lane.
//!
//! usage: lvns3_boot <LVNS3SCN.PAK> <thfont.tbl> [max-event-steps] [choice-index]

use leaflegacy_vm::{LvnsFontTable, LvnsScriptProvider, LvnsVm, LvnsVmConfig};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: lvns3_boot <LVNS3SCN.PAK> <thfont.tbl> [max-event-steps] [choice-index]");
        std::process::exit(2);
    }
    let provider = match LvnsScriptProvider::open(&args[0]) {
        Ok(p) => p,
        Err(err) => {
            println!("open FAIL: {err}");
            std::process::exit(1);
        }
    };
    let font_bytes = match std::fs::read(&args[1]) {
        Ok(b) => b,
        Err(err) => {
            println!("font read FAIL: {err}");
            std::process::exit(1);
        }
    };
    let font = LvnsFontTable::from_bytes(&font_bytes);
    println!("font glyphs: {}", font.glyphs.len());
    let max = args
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2_000_000u64);
    let choice_index = args
        .get(3)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0usize);
    let config = LvnsVmConfig {
        max_event_steps: max,
        choice_index,
        ..LvnsVmConfig::default()
    };
    let mut vm = match LvnsVm::new(provider, font, config) {
        Ok(vm) => vm,
        Err(err) => {
            println!("boot init FAIL: {err}");
            std::process::exit(1);
        }
    };
    let mut iterations = 0u64;
    loop {
        iterations += 1;
        if iterations > 20_000_000 {
            println!("driver iteration limit");
            break;
        }
        if vm.is_finished() {
            break;
        }
        if vm.has_pending_choice() {
            vm.select_choice(choice_index);
            continue;
        }
        match vm.step() {
            Ok(true) => {}
            Ok(false) => {
                if vm.has_pending_choice() {
                    continue;
                }
                break;
            }
            Err(err) => {
                println!("step FAIL: {err}");
                break;
            }
        }
    }
    let report = vm.report();
    let json = serde_json::to_string_pretty(&report).unwrap();
    println!("{json}");
}
