//! cpal audio output lane, mirroring the Android AAudio design.
//!
//! Threading: the mixer is single-threaded authoritative on the
//! event-loop thread. The output path is the same SPSC ring pattern the
//! Android lane validated — the pump publishes mixed blocks into the
//! ring, the cpal realtime callback copies them out and zero-fills on
//! underrun (correct behavior for a text-paced VN). Mixer state-machine
//! advancement never happens on the audio thread, so the drain-row
//! protocol keeps its single-threaded authority.
//!
//! Sample-clock note from the presentation-module design §6.2: the
//! output callback is sample-clock-driven. The ring decouples callback
//! cadence from pump cadence exactly as on Android; the pump renders
//! `wall_delta * 1.5` headroom so jitter never underruns steady-state.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use leaflegacy_present::audio::MIX_RATE;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// Simple SPSC ring of f32 stereo frames shared between the pump thread
/// (producer) and the cpal callback (consumer). Identical design to the
/// Android lane's ring — the two lanes are byte-compatible in behavior.
pub struct AudioRing {
    buffer: Vec<AtomicU32>,
    capacity_frames: usize,
    write_pos: AtomicUsize,
    read_pos: AtomicUsize,
}

impl AudioRing {
    pub fn new(capacity_frames: usize) -> Self {
        let mut buffer = Vec::with_capacity(capacity_frames * 2);
        for _ in 0..capacity_frames * 2 {
            buffer.push(AtomicU32::new(0));
        }
        AudioRing {
            buffer,
            capacity_frames,
            write_pos: AtomicUsize::new(0),
            read_pos: AtomicUsize::new(0),
        }
    }

    /// Write interleaved stereo frames; drops the tail when full —
    /// audio must never block the pump.
    pub fn write(&self, samples: &[f32]) -> usize {
        let frames = samples.len() / 2;
        let write = self.write_pos.load(Ordering::Relaxed);
        let read = self.read_pos.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        let free = self.capacity_frames.saturating_sub(used);
        let count = frames.min(free);
        for frame in 0..count {
            let base = write.wrapping_add(frame) % self.capacity_frames;
            self.buffer[base * 2].store(samples[frame * 2].to_bits(), Ordering::Relaxed);
            self.buffer[base * 2 + 1].store(samples[frame * 2 + 1].to_bits(), Ordering::Relaxed);
        }
        self.write_pos.store(write.wrapping_add(count), Ordering::Release);
        count
    }

    pub fn read(&self, out: &mut [f32]) -> usize {
        let frames = out.len() / 2;
        let write = self.write_pos.load(Ordering::Acquire);
        let read = self.read_pos.load(Ordering::Relaxed);
        let available = write.wrapping_sub(read).min(self.capacity_frames);
        let count = frames.min(available);
        for frame in 0..count {
            let base = read.wrapping_add(frame) % self.capacity_frames;
            out[frame * 2] = f32::from_bits(self.buffer[base * 2].load(Ordering::Relaxed));
            out[frame * 2 + 1] = f32::from_bits(self.buffer[base * 2 + 1].load(Ordering::Relaxed));
        }
        // Zero-fill the underrun tail.
        for frame in count..frames {
            out[frame * 2] = 0.0;
            out[frame * 2 + 1] = 0.0;
        }
        self.read_pos.store(read.wrapping_add(count), Ordering::Release);
        count
    }
}

/// The running output lane. Owns the cpal stream; dropping stops output.
/// The ring is shared with the pump side through `Arc`.
pub struct AudioOutput {
    pub ring: std::sync::Arc<AudioRing>,
    _stream: cpal::Stream,
    /// Reported device configuration for evidence/diagnostics.
    pub device_name: String,
    pub sample_rate: u32,
    /// Whether the output runs at the mixer rate natively. When false
    /// the pump renders at MIX_RATE regardless and the stream performs
    /// cpal-side format conversion only for channel/sample-type — rate
    /// mismatch is resampled poorly by ALSA/dmix, so we prefer the
    /// device's native rate when it is 44100 and otherwise accept the
    /// documented approximation (linear resample in the pump).
    pub rate_ratio: f64,
}

impl AudioOutput {
    /// Open the default output device. Returns None when no output
    /// device exists (headless CI containers) — the desktop host treats
    /// audio as an optional capability, exactly as the design's
    /// output-duality prescribes: the mixer state machine and evidence
    /// validation do not depend on an output lane existing.
    pub fn open() -> Option<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device()?;
        let name = device.name().unwrap_or_else(|_| "unknown".to_string());
        let ring = std::sync::Arc::new(AudioRing::new(MIX_RATE as usize)); // 1s stereo

        // Prefer the mixer's native rate; fall back to the device default.
        let supported = device
            .supported_output_configs()
            .ok()?
            .collect::<Vec<_>>();
        let chosen = supported
            .iter()
            .find(|c| {
                c.channels() == 2
                    && c.min_sample_rate().0 <= MIX_RATE
                    && c.max_sample_rate().0 >= MIX_RATE
                    && c.sample_format() == cpal::SampleFormat::F32
            })
            .cloned()
            .map(|c| c.with_sample_rate(cpal::SampleRate(MIX_RATE)))
            .or_else(|| {
                device
                    .default_output_config()
                    .ok()
                    .filter(|c| c.sample_format() == cpal::SampleFormat::F32)
            })?;
        let stream_rate = chosen.sample_rate().0;
        let rate_ratio = stream_rate as f64 / MIX_RATE as f64;

        let ring_cb = ring.clone();
        let stream = device
            .build_output_stream(
                &chosen.config(),
                move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
                    ring_cb.read(data);
                },
                move |error| {
                    eprintln!("cpal output error: {error}");
                },
                None,
            )
            .ok()?;
        stream.play().ok()?;
        Some(AudioOutput {
            ring,
            _stream: stream,
            device_name: name,
            sample_rate: stream_rate,
            rate_ratio,
        })
    }
}

/// Render one pump's worth of audio into the ring. `wall_delta_ms` is
/// the event-loop wall delta; the 1.5x headroom mirrors the Android
/// lane so pump-cadence jitter never underruns the callback.
pub fn pump_audio(
    mixer: &leaflegacy_present::audio::AudioMixer,
    output: &AudioOutput,
    wall_delta_ms: f64,
) {
    let mut frames = ((wall_delta_ms.max(1.0) * 1.5 / 1000.0) * MIX_RATE as f64).ceil() as usize;
    frames = frames.clamp(64, 8192);
    // When the device rate differs from MIX_RATE, render proportionally
    // more/less source material — linear-rate approximation documented
    // in the mixer module (inaudible at VN workloads).
    let source_frames = (frames as f64 / output.rate_ratio.max(0.25)).round() as usize;
    let mut block = vec![0.0f32; source_frames.max(1) * 2];
    mixer.mix(&mut block);
    if (source_frames as f64 - frames as f64).abs() < 1.0 {
        output.ring.write(&block);
    } else {
        // Nearest-point rate adaptation: the honest simple path — at
        // 44100 vs 48000 the pitch drift of a naive write would be far
        // worse than the jitter of sample-drop adaptation. Full linear
        // resampling is out of spike scope and documented as future work.
        let mut adapted = vec![0.0f32; frames * 2];
        for frame in 0..frames {
            let src = (frame as f64 * source_frames as f64 / frames as f64) as usize;
            let src = src.min(source_frames.saturating_sub(1));
            adapted[frame * 2] = block[src * 2];
            adapted[frame * 2 + 1] = block[src * 2 + 1];
        }
        output.ring.write(&adapted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_write_read_roundtrip() {
        let ring = AudioRing::new(128);
        let input: Vec<f32> = (0..64).map(|i| i as f32).collect();
        assert_eq!(ring.write(&input), 32); // 64 samples = 32 frames
        let mut out = vec![0.0f32; 64];
        assert_eq!(ring.read(&mut out), 32);
        assert_eq!(out, input);
    }

    #[test]
    fn ring_underrun_zero_fills() {
        let ring = AudioRing::new(128);
        let input: Vec<f32> = vec![1.0; 16]; // 8 frames
        ring.write(&input);
        let mut out = vec![9.0f32; 32]; // 16 frames requested
        assert_eq!(ring.read(&mut out), 8);
        assert_eq!(&out[..16], &[1.0f32; 16]);
        assert_eq!(&out[16..], &[0.0f32; 16]);
    }

    #[test]
    fn ring_overflow_drops_tail() {
        let ring = AudioRing::new(8); // 8 frames capacity
        let input: Vec<f32> = vec![1.0; 32]; // 16 frames
        assert_eq!(ring.write(&input), 8);
    }

    #[test]
    fn ring_wraparound() {
        let ring = AudioRing::new(8);
        let input: Vec<f32> = (0..12).map(|i| i as f32).collect(); // 6 frames
        ring.write(&input);
        let mut out = vec![0.0f32; 12];
        ring.read(&mut out);
        // Write again to force wrap.
        ring.write(&input);
        let mut out2 = vec![0.0f32; 12];
        assert_eq!(ring.read(&mut out2), 6);
        assert_eq!(out2, input);
    }
}
