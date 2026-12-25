//! leaflegacy-desktop: the desktop interactive shell CLI.
//!
//! Live mode:  leaflegacy-desktop --game-dir DIR --font FONT.ttf
//! Scripted:   leaflegacy-desktop --game-dir DIR --font FONT.ttf \
//!               --script drive.txt --capture-dir out/ --evidence-out evidence.json

use clap::Parser;
use leaflegacy_present::frame::ScaleMode;
use leaflegacy_present_desktop::desktop_host::{DesktopConfig, run_desktop};
use leaflegacy_present_desktop::script::parse_script;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "leaflegacy-desktop")]
#[command(about = "Desktop interactive presentation host for leaflegacy games")]
struct Args {
    /// Directory containing the owner-local retail BAK.PAK/GRP.PAK files.
    #[arg(long)]
    game_dir: PathBuf,
    /// Retail KCAPv2 script archive. Defaults to game-dir/SDT.PAK.
    #[arg(long)]
    sdt_pak: Option<PathBuf>,
    /// Unicode TTF/OTF fallback font file.
    #[arg(long)]
    font: PathBuf,
    /// Host-writable save directory passed to the session.
    #[arg(long)]
    save_dir: Option<PathBuf>,
    /// Validated kotohako leaf-legacy zip language pack mounted at
    /// session open — the translation-overlay pass-through.
    #[arg(long)]
    pack: Option<PathBuf>,
    /// Explicit generation descriptor: kcap-routes | kusari |
    /// aruruu-launcher. Required for Aruruu-generation corpora — the LAC
    /// container auto-detection misfires on them (probe-measured).
    /// Omitting selects the container default, correct for retail Routes
    /// (KCAP) and Kusari (LAC).
    #[arg(long)]
    profile: Option<String>,
    /// Retail msg_wait config 0..3.
    #[arg(long, default_value_t = 2)]
    msg_wait: u32,
    /// Presentation scale mode: fit (default), stretch, center.
    #[arg(long, default_value = "fit")]
    scale_mode: String,
    /// Initial window width in physical pixels.
    #[arg(long, default_value_t = 800)]
    window_w: u32,
    #[arg(long, default_value_t = 600)]
    window_h: u32,
    /// Scripted-drive input track file; omit for live play.
    #[arg(long)]
    script: Option<PathBuf>,
    /// Directory for PNG capture dumps (scripted mode).
    #[arg(long)]
    capture_dir: Option<PathBuf>,
    /// Evidence JSON output path (scripted mode).
    #[arg(long)]
    evidence_out: Option<PathBuf>,
    #[arg(long, default_value_t = 64)]
    capture_limit: u32,
    #[arg(long, default_value_t = 500_000)]
    max_frames: u64,
    /// Oracle auto-advance budget: click one frame after every stop edge,
    /// ending at the stop after this many advances (the validation mode
    /// reproducing the headless evidence drive's cadence). 0 disables.
    #[arg(long, default_value_t = 0)]
    auto_advances: u32,
    /// Advance the mixer in virtual engine-frame quanta rather than wall
    /// deltas — the strongest oracle-validation posture, reproducing the
    /// headless evidence lane's playback-consequence timeline exactly.
    /// Audible output is not meaningful in this mode when the drive runs
    /// unpaced; use it for evidence runs.
    #[arg(long)]
    virtual_audio: bool,
    /// Scripted-lane presentation throttle: present every Nth frame.
    /// Forensic option for composite-frequency analysis — 1 (default)
    /// is the correct interactive behavior.
    #[arg(long, default_value_t = 1)]
    present_every: u32,
    /// Run without opening an audio device.
    #[arg(long)]
    no_audio: bool,
}

fn main() {
    let args = Args::parse();
    let font = std::fs::read(&args.font).expect("read font file");
    let scale_mode = match args.scale_mode.as_str() {
        "fit" => ScaleMode::Fit,
        "stretch" => ScaleMode::Stretch,
        "center" => ScaleMode::Center,
        other => {
            eprintln!("unknown scale mode {other} — using fit");
            ScaleMode::Fit
        }
    };
    let script = match &args.script {
        Some(path) => {
            let text = std::fs::read_to_string(path).expect("read script file");
            match parse_script(&text) {
                Ok(actions) => Some(actions),
                Err(error) => {
                    eprintln!("script parse failed: {error}");
                    std::process::exit(2);
                }
            }
        }
        None => None,
    };
    let profile_override = match &args.profile {
        Some(selector) => match leaflegacy_formats::SdtProfile::from_selector(selector) {
            Some(profile) => Some(profile),
            None => {
                eprintln!(
                    "unknown profile {selector} — expected kcap-routes, kusari, or aruruu-launcher"
                );
                std::process::exit(2);
            }
        },
        None => None,
    };
    let config = DesktopConfig {
        game_dir: args.game_dir,
        sdt_pak: args.sdt_pak,
        font,
        save_dir: args.save_dir,
        pack: args.pack,
        profile_override,
        msg_wait: args.msg_wait,
        scale_mode,
        window_w: args.window_w,
        window_h: args.window_h,
        script,
        capture_dir: args.capture_dir,
        capture_limit: args.capture_limit,
        evidence_out: args.evidence_out,
        max_frames: args.max_frames,
        auto_advances: args.auto_advances,
        present_every: args.present_every,
        virtual_audio_pacing: args.virtual_audio,
        disable_audio: args.no_audio,
    };
    match run_desktop(config) {
        Ok(outcome) => {
            println!("leaflegacy-desktop outcome={outcome}");
        }
        Err(error) => {
            eprintln!("desktop host failed: {error}");
            std::process::exit(1);
        }
    }
}
