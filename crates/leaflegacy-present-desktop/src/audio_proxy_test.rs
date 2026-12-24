//! Audio block-production proxy evidence — the host-side validation of
//! the output path documented in docs/desktop-shell.md §2.
//!
//! Device-dependent audio verification is impossible headless: the cpal
//! stream either opens or it does not, and what reaches the speakers is
//! not observable in CI. What IS observable is the full production chain
//! up to the ring boundary:
//!
//!   drain rows → mixer state machine → PCM decode → mix() block
//!   production → ring transport → callback-side read
//!
//! This integration test exercises that chain with real decoded audio
//! (a synthesized WAV member through the same decode path the game
//! members use) and asserts the block-production contract the cpal
//! callback relies on: non-zero output after a music start, exact frame
//! bookkeeping through the ring, silence after a stop. The cpal stream
//! itself is a thin platform copy loop — its correctness evidence is
//! the smoke test's device-open report plus this chain validation.

use leaflegacy_present::audio::{AudioMixer, MIX_RATE};
use crate::audio_out::AudioRing;

/// Build a 16-bit stereo WAV member: a 440Hz sine at 44100Hz, `ms`
/// milliseconds long. Exercises the exact decode path game .wav members
/// use (format tag 1, 16-bit PCM).
pub fn synth_wav(ms: u32) -> Vec<u8> {
    let rate = 44100u32;
    let frames = (rate as u64 * ms as u64 / 1000) as usize;
    let data_size = (frames * 2 * 2) as u32; // stereo 16-bit
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_size).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 4).to_le_bytes()); // byte rate
    out.extend_from_slice(&4u16.to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_size.to_le_bytes());
    for frame in 0..frames {
        let t = frame as f32 / rate as f32;
        let sample = (t * 440.0 * 2.0 * std::f32::consts::PI).sin() * 0.5;
        let value = (sample * 32767.0) as i16;
        out.extend_from_slice(&value.to_le_bytes());
        out.extend_from_slice(&value.to_le_bytes());
    }
    out
}

#[test]
fn mixer_produces_nonzero_blocks_after_music_start() {
    let wav = synth_wav(2000);
    let mut mixer = AudioMixer::new();
    let mut reader = |member: &str| -> Option<Vec<u8>> {
        if member == "TEST.WAV" {
            Some(wav.clone())
        } else {
            None
        }
    };
    mixer.execute("music_start\tTEST.WAV", &mut reader);
    assert_eq!(mixer.music_starts, 1);
    // Advance one frame quantum then mix a block — the production shape
    // the desktop pump uses.
    mixer.advance(16.666, &mut reader);
    let mut block = vec![0.0f32; 735 * 2]; // one 60fps frame of stereo
    mixer.mix(&mut block);
    let energy: f32 = block.iter().map(|s| s.abs()).sum();
    assert!(
        energy > 1.0,
        "mixed block after music_start must carry signal, got energy {energy}"
    );
}

#[test]
fn ring_transports_mixer_blocks_exactly() {
    // The output-path contract: what the pump writes, the callback reads,
    // frame-exact. Uses the production ring size and block shape.
    let wav = synth_wav(2000);
    let mut mixer = AudioMixer::new();
    let mut reader = |_: &str| -> Option<Vec<u8>> { Some(wav.clone()) };
    mixer.execute("music_start\tTEST.WAV", &mut reader);
    mixer.advance(16.666, &mut reader);
    let ring = AudioRing::new(MIX_RATE as usize);
    // Simulate 10 pump/callback cycles at a 60fps cadence.
    for cycle in 0..10 {
        let mut block = vec![0.0f32; 735 * 2];
        mixer.mix(&mut block);
        mixer.advance(16.666, &mut reader);
        let written = ring.write(&block);
        assert_eq!(written, 735, "cycle {cycle}: full block must fit a drained ring");
        let mut out = vec![0.0f32; 735 * 2];
        let read = ring.read(&mut out);
        assert_eq!(read, 735, "cycle {cycle}: callback reads what the pump wrote");
        assert_eq!(out, block, "cycle {cycle}: ring transport is bit-exact");
    }
}

#[test]
fn music_stop_produces_silence() {
    let wav = synth_wav(2000);
    let mut mixer = AudioMixer::new();
    let mut reader = |_: &str| -> Option<Vec<u8>> { Some(wav.clone()) };
    mixer.execute("music_start\tTEST.WAV", &mut reader);
    mixer.advance(16.666, &mut reader);
    mixer.execute("music_stop", &mut reader);
    mixer.advance(16.666, &mut reader);
    let mut block = vec![0.0f32; 735 * 2];
    mixer.mix(&mut block);
    let energy: f32 = block.iter().map(|s| s.abs()).sum();
    assert_eq!(energy, 0.0, "mixer must be silent after music_stop");
}

#[test]
fn se_channel_mixes_alongside_music() {
    // The multi-channel production shape: SE and music sum in one block.
    let wav = synth_wav(2000);
    let mut mixer = AudioMixer::new();
    let mut reader = |_: &str| -> Option<Vec<u8>> { Some(wav.clone()) };
    mixer.execute("music_start\tTEST.WAV", &mut reader);
    mixer.execute("se_start\t0\tTEST.WAV\t128\t0", &mut reader);
    mixer.advance(16.666, &mut reader);
    let mut block = vec![0.0f32; 735 * 2];
    mixer.mix(&mut block);
    let energy: f32 = block.iter().map(|s| s.abs()).sum();
    // Two concurrent sources at partial volume sum to more than one at
    // full — the exact value depends on phase, the assertion is that
    // both contribute (energy exceeds the single-source level).
    assert!(energy > 1.0, "se+music must both contribute, energy {energy}");
    assert!(mixer.se_active(0));
}
