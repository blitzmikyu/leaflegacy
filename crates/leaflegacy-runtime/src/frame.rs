use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::LeafBmpImage;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::Path;

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl FrameBuffer {
    pub fn new(width: u32, height: u32, color: [u8; 4]) -> Result<Self> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| EthornellError::Parse("frame dimensions overflow".into()))?;
        let mut rgba = vec![0u8; len];
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&color);
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn blend_pixel(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        let source_alpha = color[3] as f32 / 255.0;
        if source_alpha <= 0.0 {
            return;
        }
        let inverse = 1.0 - source_alpha;
        for channel in 0..3 {
            self.rgba[index + channel] = (color[channel] as f32 * source_alpha
                + self.rgba[index + channel] as f32 * inverse)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        let destination_alpha = self.rgba[index + 3] as f32 / 255.0;
        self.rgba[index + 3] = ((source_alpha + destination_alpha * (1.0 - source_alpha)) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8;
    }

    pub fn fill_rect(&mut self, left: i32, top: i32, right: i32, bottom: i32, color: [u8; 4]) {
        for y in top.max(0)..bottom.min(self.height as i32) {
            for x in left.max(0)..right.min(self.width as i32) {
                self.blend_pixel(x, y, color);
            }
        }
    }

    pub fn draw_rgba(&mut self, source: &[u8], width: u32, height: u32, x: i32, y: i32) -> Result<()> {
        if source.len() != width as usize * height as usize * 4 {
            return Err(EthornellError::Parse("source RGBA length mismatch".into()));
        }
        for source_y in 0..height as i32 {
            let dest_y = y + source_y;
            if dest_y < 0 || dest_y >= self.height as i32 {
                continue;
            }
            for source_x in 0..width as i32 {
                let dest_x = x + source_x;
                if dest_x < 0 || dest_x >= self.width as i32 {
                    continue;
                }
                let index = (source_y as usize * width as usize + source_x as usize) * 4;
                let color = [
                    source[index],
                    source[index + 1],
                    source[index + 2],
                    source[index + 3],
                ];
                self.blend_pixel(dest_x, dest_y, color);
            }
        }
        Ok(())
    }

    pub fn draw_bmp(&mut self, image: &LeafBmpImage, x: i32, y: i32) -> Result<()> {
        self.draw_rgba(&image.rgba, image.width, image.height, x, y)
    }

    pub fn write_png(&self, output: &Path) -> Result<()> {
        if let Some(parent) = output.parent() {
            std::fs::create_dir_all(parent)?;
        }
        image::save_buffer_with_format(
            output,
            &self.rgba,
            self.width,
            self.height,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|error| EthornellError::Other(format!("write PNG {}: {error}", output.display())))
    }

    pub fn sha256(&self) -> String {
        sha256_hex(&self.rgba)
    }

    pub fn metrics(&self) -> FrameMetrics {
        let mut nonblack_pixels = 0u64;
        let mut translucent_pixels = 0u64;
        let mut min_x = self.width;
        let mut min_y = self.height;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut any = false;
        for y in 0..self.height {
            for x in 0..self.width {
                let index = (y as usize * self.width as usize + x as usize) * 4;
                let pixel = &self.rgba[index..index + 4];
                if pixel[3] != 255 {
                    translucent_pixels += 1;
                }
                if pixel[..3].iter().any(|channel| *channel != 0) {
                    nonblack_pixels += 1;
                    any = true;
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        FrameMetrics {
            width: self.width,
            height: self.height,
            rgba_sha256: self.sha256(),
            nonblack_pixels,
            translucent_pixels,
            nonblack_bbox: any.then_some([min_x, min_y, max_x, max_y]),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FrameMetrics {
    pub width: u32,
    pub height: u32,
    pub rgba_sha256: String,
    pub nonblack_pixels: u64,
    pub translucent_pixels: u64,
    pub nonblack_bbox: Option<[u32; 4]>,
}

/// Copy a rectangle out of an RGBA image. Pixels outside the source are
/// transparent black.
pub fn crop_rgba(
    source: &[u8],
    source_width: u32,
    source_height: u32,
    left: u32,
    top: u32,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    if source.len() != source_width as usize * source_height as usize * 4 {
        return Err(EthornellError::Parse("crop source RGBA length mismatch".into()));
    }
    let mut output = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        let Some(source_y) = top.checked_add(y) else {
            continue;
        };
        if source_y >= source_height {
            continue;
        }
        for x in 0..width {
            let Some(source_x) = left.checked_add(x) else {
                continue;
            };
            if source_x >= source_width {
                continue;
            }
            let source_index = (source_y as usize * source_width as usize + source_x as usize) * 4;
            let output_index = (y as usize * width as usize + x as usize) * 4;
            output[output_index..output_index + 4]
                .copy_from_slice(&source[source_index..source_index + 4]);
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_blending_is_source_over() {
        let mut frame = FrameBuffer::new(1, 1, [0, 0, 0, 255]).unwrap();
        frame.blend_pixel(0, 0, [255, 0, 0, 128]);
        assert_eq!(frame.rgba, vec![128, 0, 0, 255]);
    }

    #[test]
    fn crop_outside_source_is_transparent() {
        let source = [1, 2, 3, 255, 5, 6, 7, 255];
        let out = crop_rgba(&source, 2, 1, 1, 0, 2, 1).unwrap();
        assert_eq!(out, vec![5, 6, 7, 255, 0, 0, 0, 0]);
    }
}
