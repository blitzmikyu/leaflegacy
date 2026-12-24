//! Kusari-generation horror noise-screen effects (GPL 鎖 graphic.cpp
//! ColorBuf::NoiseBlt). SETNOISESCREEN arms a randomized 1-7 noise type
//! with min/max frame windows; while active the canvas raster-mangles for
//! a 200ms burst before re-arming at a randomized later time. The three
//! independent layers keyed off the type bits:
//!
//! - bit 2 (type & 2): vertical roll — the canvas content shifts down by
//!   `700 * step` pixels with wraparound copy semantics (GPL CopyMemory
//!   blocks; the top `offset` rows zero, then the tail re-copies the
//!   bottom rows 100px further down the roll).
//! - bit 4 (type & 4): horizontal wave bands — 1-3 randomized bands with
//!   widths 4-6 and y offsets randomized in 0..500, each row shifting
//!   horizontally by a powf-shaped offset curve.
//! - any nonzero type: the noise-pattern overlay — noisePattern.LGF rows
//!   800x600 stacked 20 deep, selected by `step10 = elapsed/10` capped at
//!   19, alpha-blended over the canvas.
//!
//! Deterministic-lane honesty: retail randomizes type, band layout, and
//! re-arm times through the CRT rand() stream, which is host-seeded and
//! irreproducible in principle. This implementation uses a session-local
//! MSVCRT-compatible LCG with a fixed boot seed so headless validation is
//! byte-deterministic; the distribution shapes are retail-exact and the
//! raster mechanics are GPL-verbatim. Virtual time substitutes for
//! timeGetTime exactly like every other timing lane in the engine.

use crate::frame::FrameBuffer;

/// MSVCRT rand() compatibility: the retail noise randomness draws through
/// the CRT stream. Fixed seed for headless determinism.
pub struct MsvcRand {
    state: u32,
}

impl MsvcRand {
    pub fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_mul(214013).wrapping_add(2531011);
        (self.state >> 16) & 0x7fff
    }

    /// GPL rndSelect(n): CRT rand modulo n.
    pub fn select(&mut self, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        self.next() % n
    }
}

/// Session noise-screen state machine. Times are virtual milliseconds
/// (the engine's 1/60s frame quantization; retail uses wall clock).
#[derive(Debug, Clone)]
pub struct NoiseScreenState {
    /// min/max frame windows from SETNOISESCREEN (GPL noiseFrameMin/Max).
    pub min_frames: i32,
    pub max_frames: i32,
    /// GPL noiseTime: the next activation boundary in virtual ms.
    pub trigger_ms: f64,
    /// Active noise type for the current 200ms burst (1-7), zero when no
    /// burst is in flight.
    pub active_type: i32,
    /// Virtual-ms timestamp of the current burst start.
    pub burst_start_ms: f64,
    /// GPL sysInf.noiseCnt band count plus per-band width/offset rows,
    /// drawn once per burst.
    pub bands: Vec<(i32, i32)>,
    /// Deterministic RNG stream (MSVCRT shape, fixed seed).
    pub rng: MsvcRand,
}

/// GPL noiseWait: the burst length in milliseconds.
pub const NOISE_WAIT_MS: f64 = 200.0;

impl Clone for MsvcRand {
    fn clone(&self) -> Self {
        Self { state: self.state }
    }
}

impl std::fmt::Debug for MsvcRand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MsvcRand").finish_non_exhaustive()
    }
}

impl NoiseScreenState {
    /// Arm the state machine at SETNOISESCREEN time: GPL sets
    /// noiseTime = now + min*1000/60 immediately.
    pub fn arm(now_ms: f64, min_frames: i32, max_frames: i32) -> Self {
        Self {
            min_frames,
            max_frames,
            trigger_ms: now_ms + min_frames as f64 * 1000.0 / 60.0,
            active_type: 0,
            burst_start_ms: 0.0,
            bands: Vec::new(),
            rng: MsvcRand::new(1),
        }
    }

    /// GPL NoiseBlt time logic: nothing happens before noiseTime; when the
    /// burst window (noiseWait ms) expires the state re-arms at a
    /// randomized later time and redraws the type/bands. Returns true when
    /// a burst is active at `now_ms`.
    pub fn poll(&mut self, now_ms: f64) -> bool {
        if self.trigger_ms > now_ms {
            return false;
        }
        if self.trigger_ms + NOISE_WAIT_MS < now_ms {
            // Re-arm: next burst after a randomized window inside min..max.
            self.trigger_ms = now_ms + self.min_frames as f64 * 1000.0 / 60.0;
            let span = (self.max_frames - self.min_frames).max(0) as u32;
            self.trigger_ms += span as f64 * self.rng.select(100) as f64 * 1000.0 / 60.0 / 100.0;
            self.active_type = self.rng.select(7) as i32 + 1;
            // GPL: band layout redraws when the burst ends (noiseCnt = 0
            // reset), so the next burst rolls fresh bands.
            self.bands.clear();
            return false;
        }
        if self.active_type == 0 {
            // Burst entry: the type was drawn at arming/re-arming in GPL;
            // the first burst after SETNOISESCREEN draws on entry here.
            self.active_type = self.rng.select(7) as i32 + 1;
            self.burst_start_ms = self.trigger_ms;
        }
        true
    }

    /// GPL noiseStep: triangular ramp 0 -> 1 -> 0 across the 200ms window.
    fn step(&self, now_ms: f64) -> f32 {
        let half = NOISE_WAIT_MS / 2.0;
        let elapsed = now_ms - self.burst_start_ms;
        ((half - (elapsed - half).abs()) / half) as f32
    }

    /// Apply the noise raster to the viewport frame in place. `pattern` is
    /// the decoded noisePattern.LGF sheet: 800 wide, 20 frames of 600 rows
    /// stacked vertically (GPL indexes source rows by step * WIN_SIZEY).
    /// `now_ms` must be inside an active burst (poll returned true).
    /// Layer order follows GPL NoiseBlt exactly: the vertical roll writes
    /// the canvas reading the pristine backing, then the wave bands shift
    /// row segments of the ALREADY-ROLLED canvas in place (GPL operates on
    /// pBuf directly), then the noise pattern overlays everything.
    pub fn apply(&mut self, frame: &mut FrameBuffer, pattern: Option<&[u8]>, now_ms: f64) {
        if self.active_type == 0 {
            return;
        }
        let width = frame.width as usize;
        let height = frame.height as usize;
        let step = self.step(now_ms);
        let noise_type = self.active_type;

        if noise_type & 2 != 0 {
            // Vertical roll: content shifts down by 700*step pixels, the
            // canvas writing while GPL reads the pristine backing.
            let pristine = frame.rgba.clone();
            let offset = (700.0 * step) as usize;
            if offset < height {
                for y in 0..height {
                    let dst_row = y * width * 4;
                    if y < offset {
                        for px in frame.rgba[dst_row..dst_row + width * 4].iter_mut() {
                            *px = 0;
                        }
                    } else {
                        let src_row = (y - offset) * width * 4;
                        frame.rgba[dst_row..dst_row + width * 4]
                            .copy_from_slice(&pristine[src_row..src_row + width * 4]);
                    }
                }
            }
            // GPL second pass: the lower rows wrap back in 100px up the roll.
            if offset > 100 {
                let offset2 = offset - 100;
                if offset2 < height {
                    for y in 0..offset2 {
                        let src_y = height - offset2 + y;
                        let dst_row = y * width * 4;
                        let src_row = src_y * width * 4;
                        frame.rgba[dst_row..dst_row + width * 4]
                            .copy_from_slice(&pristine[src_row..src_row + width * 4]);
                    }
                }
            }
        }
        if noise_type & 4 != 0 {
            // GPL: band layout draws once per burst (noiseCnt==0 roll).
            if self.bands.is_empty() {
                let count = self.rng.select(3) + 1;
                for _ in 0..count {
                    let w = self.rng.select(3) + 4;
                    let off = self.rng.select(500);
                    self.bands.push((w as i32, off as i32));
                }
            }
            // Horizontal wave bands shift row segments of the canvas in
            // place — GPL MoveMemory on pBuf, so the input is the current
            // (post-roll) canvas content of the same row.
            for (band_index, (noise_w, noise_offset)) in self.bands.clone().iter().enumerate() {
                for y in 0..300usize {
                    let row_y = y + *noise_offset as usize;
                    if row_y >= height {
                        continue;
                    }
                    let wide = 1.0 + *noise_w as f32 * 0.01;
                    let base = wide.powf(300.0);
                    let curve = wide.powf(300.0 - y as f32) / base;
                    let mut offset = (130.0 * step * curve) as i32;
                    if band_index == 1 {
                        offset = -offset;
                    }
                    let row_start = row_y * width * 4;
                    let row = frame.rgba[row_start..row_start + width * 4].to_vec();
                    let dst = &mut frame.rgba[row_start..row_start + width * 4];
                    if offset >= 0 {
                        let off = (offset as usize).min(width);
                        for x in 0..width {
                            let dst_px = x * 4;
                            if x < off {
                                dst[dst_px..dst_px + 4].copy_from_slice(&[0, 0, 0, 0]);
                            } else {
                                let src_px = (x - off) * 4;
                                dst[dst_px..dst_px + 4].copy_from_slice(&row[src_px..src_px + 4]);
                            }
                        }
                    } else {
                        let off = ((-offset) as usize).min(width);
                        for x in 0..width {
                            let dst_px = x * 4;
                            if x + off >= width {
                                dst[dst_px..dst_px + 4].copy_from_slice(&[0, 0, 0, 0]);
                            } else {
                                let src_px = (x + off) * 4;
                                dst[dst_px..dst_px + 4].copy_from_slice(&row[src_px..src_px + 4]);
                            }
                        }
                    }
                }
            }
        }
        if noise_type != 0 {
            // Noise-pattern overlay: 20 stacked 800x600 frames, index by
            // elapsed/10 capped at 19, alpha-blended.
            if let Some(pattern) = pattern {
                let elapsed = now_ms - self.burst_start_ms;
                let mut step_index = (elapsed / 10.0) as usize;
                if step_index >= 20 {
                    step_index = 19;
                }
                let sheet_width = 800usize;
                let sheet_row_len = sheet_width * 4;
                let frame_rows = 600usize;
                let sheet_base = step_index * frame_rows * sheet_row_len;
                for y in 0..height.min(frame_rows) {
                    for x in 0..width.min(sheet_width) {
                        let si = sheet_base + y * sheet_row_len + x * 4;
                        if si + 4 > pattern.len() {
                            break;
                        }
                        let alpha = pattern[si + 3];
                        if alpha == 0 {
                            continue;
                        }
                        let di = (y * width + x) * 4;
                        let inv = 255u32 - alpha as u32;
                        for ch in 0..3 {
                            let s = pattern[si + ch] as u32;
                            let d = frame.rgba[di + ch] as u32;
                            frame.rgba[di + ch] = ((s * alpha as u32 + d * inv) / 255) as u8;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msvc_rand_matches_crt_sequence() {
        // MSVCRT rand() with seed 1: the documented reference sequence
        // starts 41, 18467, 6334, 26500.
        let mut rng = MsvcRand::new(1);
        assert_eq!(rng.next(), 41);
        assert_eq!(rng.next(), 18467);
        assert_eq!(rng.next(), 6334);
        assert_eq!(rng.next(), 26500);
    }

    #[test]
    fn inactive_before_trigger() {
        let mut noise = NoiseScreenState::arm(1000.0, 60, 120);
        assert!(!noise.poll(1000.0));
        assert!(!noise.poll(1000.0 + 999.0));
        assert!(noise.poll(1000.0 + 1000.0 + 1.0));
    }

    #[test]
    fn burst_rearms_after_window() {
        let mut noise = NoiseScreenState::arm(0.0, 0, 0);
        assert!(noise.poll(1.0), "trigger at min_frames 0 fires immediately");
        let first_type = noise.active_type;
        assert!((1..=7).contains(&first_type));
        // after 200ms the burst expires and re-arms
        assert!(!noise.poll(1.0 + 201.0 + 1000.0));
    }

    #[test]
    fn vertical_roll_shifts_content_down_with_zero_fill() {
        // Force a type-2 burst: vertical roll only. GPL: at step 1.0 the
        // offset is 700 — beyond the 600px height so the wrap pass governs.
        // Use mid-step timing for a partial roll: at elapsed 100ms step
        // peaks at 1.0; at elapsed 50ms step is 0.5 -> offset 350.
        let mut noise = NoiseScreenState::arm(0.0, 0, 0);
        assert!(noise.poll(1.0));
        noise.active_type = 2;
        noise.burst_start_ms = 1.0;
        let mut frame = FrameBuffer::new(4, 4, [0, 0, 0, 255]).unwrap();
        // mark row 0 red
        for x in 0..4 {
            frame.rgba[x * 4] = 255;
        }
        // step at elapsed 37.5ms of 200 half-100: (100 - |37.5-100|)/100 = 0.375 -> offset 262 > height 4
        // pick height larger for a meaningful partial roll: rebuild 800x600-scale semantics cheaply:
        let mut big = FrameBuffer::new(2, 800, [0, 0, 0, 255]).unwrap();
        for x in 0..2 {
            big.rgba[x * 4] = 255; // row 0 red
        }
        noise.apply(&mut big, None, 1.0 + 50.0);
        // offset = 700*0.5 = 350: rows 0..350 zeroed, row 350 = original row 0 (red)
        let row0_red = big.rgba[0] == 255;
        assert!(!row0_red, "row 0 zero-filled after roll");
        let row350 = 350 * 2 * 4;
        assert_eq!(big.rgba[row350], 255, "row 350 carries original row 0");
    }

    #[test]
    fn noise_pattern_overlay_blends_when_sheet_present() {
        let mut noise = NoiseScreenState::arm(0.0, 0, 0);
        assert!(noise.poll(1.0));
        noise.active_type = 1; // pattern overlay only
        noise.burst_start_ms = 1.0;
        let mut frame = FrameBuffer::new(800, 600, [0, 0, 0, 255]).unwrap();
        // sheet: one white full-alpha pixel at (0,0)
        let mut sheet = vec![0u8; 800 * 12000 * 4];
        sheet[0] = 255;
        sheet[1] = 255;
        sheet[2] = 255;
        sheet[3] = 255;
        noise.apply(&mut frame, Some(&sheet), 1.0 + 5.0);
        assert_eq!(frame.rgba[0], 255, "overlay pixel blended in");
        assert_eq!(frame.rgba[4], 0, "unmarked pixels untouched");
    }
}
