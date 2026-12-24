//! Micro-benchmark for frame compositing cost: opens a session and measures
//! (a) repeated composites while stopped at a keywait (cache-hit path) and
//! (b) the realistic interactive loop of pump+composite per frame during
//! printing, which exercises the scene-layer cache under typewriter load.

use clap::Parser;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    game_dir: PathBuf,
    #[arg(long)]
    font: PathBuf,
    /// Number of composite iterations to time at the stop.
    #[arg(long, default_value_t = 300)]
    iterations: u32,
    /// Number of pump+composite frames to time during printing.
    #[arg(long, default_value_t = 300)]
    print_frames: u32,
}

fn main() {
    let args = Args::parse();
    let font_data = std::fs::read(&args.font).expect("read font");
    let game_dir = args.game_dir.to_string_lossy().to_string();

    let handle = unsafe {
        leaflegacy_ffi::ll_session_create(
            game_dir.as_ptr(),
            game_dir.len(),
            std::ptr::null(),
            0,
            font_data.as_ptr(),
            font_data.len(),
            6,
            200_000,
            500_000,
            std::ptr::null(),
            0,
        )
    };
    assert!(!handle.is_null(), "session creation failed");

    let mut frame_buf = vec![0u8; 800 * 600 * 4];

    // Pump to the first stop edge.
    loop {
        let events = unsafe { leaflegacy_ffi::ll_pump_frame(handle, false) };
        assert!(events & 0xFFFF0000 == 0, "pump error");
        if events & 1 != 0 {
            break;
        }
    }

    // (a) cache-hit cost: composite repeatedly while stopped.
    let start = Instant::now();
    for _ in 0..args.iterations {
        let rc = unsafe {
            leaflegacy_ffi::ll_copy_frame(handle, frame_buf.as_mut_ptr(), frame_buf.len())
        };
        assert!(rc == 0, "copy failed");
    }
    let per_hit = start.elapsed().as_secs_f64() * 1000.0 / args.iterations as f64;
    println!(
        "stopped (cache-hit) copy_frame: {:.3} ms/frame over {} iterations",
        per_hit, args.iterations
    );

    // Click past the stop, then run the realistic printing loop.
    let events = unsafe { leaflegacy_ffi::ll_pump_frame(handle, true) };
    assert!(events & 0xFFFF0000 == 0, "advance error");
    let start = Instant::now();
    let mut pumped = 0u32;
    for _ in 0..args.print_frames {
        let events = unsafe { leaflegacy_ffi::ll_pump_frame(handle, false) };
        assert!(events & 0xFFFF0000 == 0, "pump error");
        let rc = unsafe {
            leaflegacy_ffi::ll_copy_frame(handle, frame_buf.as_mut_ptr(), frame_buf.len())
        };
        assert!(rc == 0, "copy failed");
        pumped += 1;
        if events & 1 != 0 {
            break;
        }
    }
    let per_print = start.elapsed().as_secs_f64() * 1000.0 / pumped as f64;
    println!(
        "printing (pump+composite) loop: {:.3} ms/frame amortized over {} frames",
        per_print, pumped
    );
    unsafe { leaflegacy_ffi::ll_session_destroy(handle) };
}
