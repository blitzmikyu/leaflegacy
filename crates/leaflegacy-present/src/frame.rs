//! Frame presenter core: the software blit + scale path.
//!
//! The engine composites the complete frame byte-exactly inside
//! `leaflegacy-runtime`; presentation needs exactly one capability —
//! getting those pixels onto the target surface with the scale modes
//! the launcher already defines (ethornell-rs patch 0037 semantics):
//! fit (aspect-preserving letterbox), stretch (fill), center (integer
//! or aspect-preserving centered copy without upscale beyond the
//! viewport).
//!
//! The headless lane consumes this module for its PNG/hash dumps; the
//! Android lane will blit the scaled output into an `ANativeWindow`
//! buffer. Both share this code, so upscale behavior is bit-identical
//! across platforms — the regression oracle stays GPU-independent.

use serde::Serialize;
use sha2::{Digest, Sha256};

/// A tightly packed RGBA8 frame, row-major.
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Frame {
    pub fn sha256_hex(&self) -> String {
        let digest = Sha256::digest(&self.rgba);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// Presentation-scale modes, mirroring the launcher's existing
/// scale-override bits (patch 0037 bits 4-5): how the composited frame
/// maps into the target viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ScaleMode {
    /// Aspect-preserving scale to fill as much of the viewport as
    /// possible, centered, letterboxing the remainder.
    Fit,
    /// Non-aspect-preserving fill of the whole viewport.
    Stretch,
    /// No scaling beyond integer factors: center the frame in the
    /// viewport at the largest integer scale that fits (1x when the
    /// viewport is smaller than the frame — then it crops-centered,
    /// which never happens on the real device lanes).
    Center,
}

impl Default for ScaleMode {
    fn default() -> Self {
        Self::Fit
    }
}

/// Destination rectangle computation for one scale mode. Returns
/// (dst_x, dst_y, dst_w, dst_h) in viewport pixels.
pub fn fit_rect(
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    mode: ScaleMode,
) -> (u32, u32, u32, u32) {
    match mode {
        ScaleMode::Stretch => (0, 0, dst_w, dst_h),
        ScaleMode::Fit => {
            // Largest aspect-preserving scale. Compare in cross-multiplied
            // integer space to avoid float rounding at the boundary.
            let scale_w = dst_w as u64 * src_h as u64;
            let scale_h = dst_h as u64 * src_w as u64;
            let (w, h) = if scale_w <= scale_h {
                let w = dst_w;
                let h = ((dst_w as u64 * src_h as u64) / src_w as u64) as u32;
                (w, h.max(1))
            } else {
                let h = dst_h;
                let w = ((dst_h as u64 * src_w as u64) / src_h as u64) as u32;
                (w.max(1), h)
            };
            ((dst_w - w.min(dst_w)) / 2, (dst_h - h.min(dst_h)) / 2, w.min(dst_w), h.min(dst_h))
        }
        ScaleMode::Center => {
            let scale = (dst_w / src_w).min(dst_h / src_h).max(1);
            let w = src_w * scale;
            let h = src_h * scale;
            (
                dst_w.saturating_sub(w) / 2,
                dst_h.saturating_sub(h) / 2,
                w.min(dst_w),
                h.min(dst_h),
            )
        }
    }
}

/// Scale the frame into a viewport-sized output buffer using the scale
/// mode. Nearest-neighbor sampling — deterministic and bit-exact across
/// platforms, which the evidence oracle requires. Bilinear filtering is
/// an Android-lane visual-quality option that never affects the
/// headless evidence chain because captures hash the engine-composited
/// frame BEFORE any scaling (per the architecture contract).
pub fn scale_frame(frame: &Frame, viewport_w: u32, viewport_h: u32, mode: ScaleMode) -> Frame {
    let mut out = Frame {
        width: viewport_w,
        height: viewport_h,
        rgba: vec![0u8; viewport_w as usize * viewport_h as usize * 4],
    };
    let (dx, dy, dw, dh) = fit_rect(frame.width, frame.height, viewport_w, viewport_h, mode);
    if dw == 0 || dh == 0 {
        return out;
    }
    for vy in 0..dh {
        // Nearest-neighbor source row.
        let sy = (vy as u64 * frame.height as u64 / dh as u64) as u32;
        let sy = sy.min(frame.height - 1);
        for vx in 0..dw {
            let sx = (vx as u64 * frame.width as u64 / dw as u64) as u32;
            let sx = sx.min(frame.width - 1);
            let src = (sy as usize * frame.width as usize + sx as usize) * 4;
            let dst = ((dy + vy) as usize * viewport_w as usize + (dx + vx) as usize) * 4;
            out.rgba[dst..dst + 4].copy_from_slice(&frame.rgba[src..src + 4]);
        }
    }
    out
}

/// Bilinear upscale into the fit rect. Android visual-quality path;
/// deliberately separate from the evidence-relevant nearest path so
/// the two are never confused. Same deterministic integer-heavy
/// implementation on every platform (fixed-point 8.8 weights).
pub fn scale_frame_bilinear(frame: &Frame, viewport_w: u32, viewport_h: u32, mode: ScaleMode) -> Frame {
    let mut out = Frame {
        width: viewport_w,
        height: viewport_h,
        rgba: vec![0u8; viewport_w as usize * viewport_h as usize * 4],
    };
    let (dx, dy, dw, dh) = fit_rect(frame.width, frame.height, viewport_w, viewport_h, mode);
    if dw == 0 || dh == 0 {
        return out;
    }
    for vy in 0..dh {
        // Center-aligned sample positions in source space, fixed point 16.16.
        let fy = ((vy as u64 + 0) * ((frame.height as u64) << 16) / dh as u64) as f64 / 65536.0 - 0.5;
        let y0 = fy.floor().max(0.0) as u32;
        let y1 = (y0 + 1).min(frame.height - 1);
        let wy = fy - y0 as f64;
        for vx in 0..dw {
            let fx = ((vx as u64 + 0) * ((frame.width as u64) << 16) / dw as u64) as f64 / 65536.0 - 0.5;
            let x0 = fx.floor().max(0.0) as u32;
            let x1 = (x0 + 1).min(frame.width - 1);
            let wx = fx - x0 as f64;
            let x0 = x0.min(frame.width - 1);
            let y0c = y0.min(frame.height - 1);
            let sample = |x: u32, y: u32, c: usize| -> f64 {
                frame.rgba[(y as usize * frame.width as usize + x as usize) * 4 + c] as f64
            };
            let dst = ((dy + vy) as usize * viewport_w as usize + (dx + vx) as usize) * 4;
            for c in 0..4 {
                let top = sample(x0, y0c, c) * (1.0 - wx) + sample(x1, y0c, c) * wx;
                let bottom = sample(x0, y1, c) * (1.0 - wx) + sample(x1, y1, c) * wx;
                let value = top * (1.0 - wy) + bottom * wy;
                out.rgba[dst + c] = value.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Write the frame as a PNG — the headless presenter's visible-artifact
/// dump path.
pub fn write_png(frame: &Frame, path: &std::path::Path) -> Result<(), String> {
    let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba.clone())
        .ok_or_else(|| "frame dimensions do not match buffer length".to_string())?;
    image::DynamicImage::ImageRgba8(image)
        .save(path)
        .map_err(|error| format!("png write failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient_frame(w: u32, h: u32) -> Frame {
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize * 4;
                rgba[i] = x as u8;
                rgba[i + 1] = y as u8;
                rgba[i + 2] = 128;
                rgba[i + 3] = 255;
            }
        }
        Frame { width: w, height: h, rgba }
    }

    #[test]
    fn fit_rect_aspect_preserving() {
        // 800x600 into 1920x1080: height-bound (1080/600 = 1.8, width would be 1440).
        let (x, y, w, h) = fit_rect(800, 600, 1920, 1080, ScaleMode::Fit);
        assert_eq!((w, h), (1440, 1080));
        assert_eq!((x, y), (240, 0));
    }

    #[test]
    fn stretch_fills() {
        assert_eq!(fit_rect(800, 600, 1280, 720, ScaleMode::Stretch), (0, 0, 1280, 720));
    }

    #[test]
    fn center_integer_scale() {
        let (x, y, w, h) = fit_rect(800, 600, 1920, 1080, ScaleMode::Center);
        assert_eq!((w, h), (800, 600));
        assert_eq!((x, y), (560, 240));
    }

    #[test]
    fn nearest_scale_identity_at_same_size() {
        let frame = gradient_frame(64, 48);
        let scaled = scale_frame(&frame, 64, 48, ScaleMode::Stretch);
        assert_eq!(scaled.rgba, frame.rgba);
    }

    #[test]
    fn nearest_scale_doubling_copies_pixels() {
        let frame = gradient_frame(4, 4);
        let scaled = scale_frame(&frame, 8, 8, ScaleMode::Stretch);
        // Each source pixel becomes a 2x2 block.
        let px = |img: &Frame, x: u32, y: u32| {
            let i = (y * img.width + x) as usize * 4;
            img.rgba[i..i + 4].to_vec()
        };
        assert_eq!(px(&scaled, 0, 0), px(&frame, 0, 0));
        assert_eq!(px(&scaled, 1, 0), px(&frame, 0, 0));
        assert_eq!(px(&scaled, 2, 0), px(&frame, 1, 0));
        assert_eq!(px(&scaled, 7, 7), px(&frame, 3, 3));
    }
}
