//! Visual presenters: where composited frames go.
//!
//! The headless lane: hash/PNG dump (already wired inside the session
//! host for captures; this module adds the continuous per-frame dump
//! mode for transition animation validation).
//!
//! The Android lane design target: ANativeWindow lock/post of the
//! scaled frame. Not implemented in this host-side lane — the scaler
//! and surface-rect math are platform-neutral and live in frame.rs, so
//! the Android presenter is glue, not design. The structure below
//! documents the exact surface the Android implementation must satisfy.

use crate::frame::{Frame, ScaleMode, scale_frame, write_png};
use std::path::{Path, PathBuf};

/// What a presenter consumes. Implementations: headless (this crate),
/// ANativeWindow (Android lane), possibly a host-interactive winit or
/// minifb window later. The contract is deliberately tiny: one frame
/// plus presentation intent per vsync.
pub trait Presenter {
    /// Present one composited frame. Blocking or vsync-timed at the
    /// implementation's discretion — headless is instant, Android is
    /// vsync-paced.
    fn present(&mut self, frame: &Frame) -> Result<(), String>;
    /// Current viewport size in pixels, for the scale computation.
    fn viewport(&self) -> (u32, u32);
}

/// Headless presenter: no pixels anywhere. Optionally dumps every Nth
/// frame as PNG for animation/transition evidence.
pub struct HeadlessPresenter {
    pub scale_mode: ScaleMode,
    pub viewport_w: u32,
    pub viewport_h: u32,
    dump_dir: Option<PathBuf>,
    dump_every: u32,
    frame_counter: u64,
    /// Hash of the last presented (scaled) frame, for scaled-output
    /// determinism validation of the presenter core itself.
    pub last_scaled_sha256: Option<String>,
}

impl HeadlessPresenter {
    pub fn new(viewport_w: u32, viewport_h: u32, scale_mode: ScaleMode) -> Self {
        HeadlessPresenter {
            scale_mode,
            viewport_w,
            viewport_h,
            dump_dir: None,
            dump_every: 0,
            frame_counter: 0,
            last_scaled_sha256: None,
        }
    }

    pub fn with_dumps(mut self, dir: &Path, every: u32) -> Self {
        self.dump_dir = Some(dir.to_path_buf());
        self.dump_every = every.max(1);
        self
    }
}

impl Presenter for HeadlessPresenter {
    fn present(&mut self, frame: &Frame) -> Result<(), String> {
        self.frame_counter += 1;
        let scaled = scale_frame(frame, self.viewport_w, self.viewport_h, self.scale_mode);
        self.last_scaled_sha256 = Some(scaled.sha256_hex());
        if let Some(dir) = &self.dump_dir {
            if self.frame_counter % self.dump_every as u64 == 0 {
                std::fs::create_dir_all(dir).map_err(|e| format!("dump dir: {e}"))?;
                let path = dir.join(format!("frame-{:06}.png", self.frame_counter));
                write_png(&scaled, &path)?;
            }
        }
        Ok(())
    }

    fn viewport(&self) -> (u32, u32) {
        (self.viewport_w, self.viewport_h)
    }
}
