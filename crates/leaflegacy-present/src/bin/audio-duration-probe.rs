//! Dev probe: decode durations of the BGM members involved in the
//! presentation-module evidence timeline. Validates the mixer's decoded
//! PCM length against the engine's header-scan duration estimate — the
//! two independent measurements the chain-timing analysis needs.
//!
//! Resolves member bytes through a live session's audio payload channel
//! so the probe reads exactly what the host would play.

use leaflegacy_runtime::{LeafSession, SessionConfig};
use leaflegacy_vm::TextOverlay;
use std::path::PathBuf;

fn main() {
    let game_dir = PathBuf::from(
        std::env::args().nth(1).expect("usage: audio-duration-probe GAME_DIR FONT"),
    );
    let font_path = PathBuf::from(std::env::args().nth(2).expect("usage: audio-duration-probe GAME_DIR FONT"));
    let font = std::fs::read(&font_path).expect("read font");
    let mut session = LeafSession::open(
        game_dir.clone(),
        game_dir.join("SDT.PAK"),
        TextOverlay::empty(),
        font,
        SessionConfig::default(),
    )
    .expect("open session");
    for member in [
        "BGM_004.oggA",
        "BGM_004.oggB",
        "BGM_014.oggA",
        "BGM_014.oggB",
        "BGM_027.oggA",
        "BGM_027.oggB",
        "BGM_026.oggA",
        "BGM_026.oggB",
        "BGM_020.ogg",
    ] {
        let data = match session.audio_member_bytes(member) {
            Ok(data) => data,
            Err(error) => {
                println!("{member}: MISSING ({error})");
                continue;
            }
        };
        let scan_ms = leaflegacy_runtime::audio::ogg_duration_ms(&data);
        let decoded = leaflegacy_present::audio::decode_member(member, &data);
        match decoded {
            Ok(pcm) => println!(
                "{member}: scan={}ms decoded={}ms rate={} ch={} frames={}",
                scan_ms.map(|v| format!("{v:.0}")).unwrap_or_else(|| "?".into()),
                pcm.duration_ms() as u64,
                pcm.sample_rate,
                pcm.channels,
                pcm.frames(),
            ),
            Err(error) => println!("{member}: decode error {error}"),
        }
    }
}
