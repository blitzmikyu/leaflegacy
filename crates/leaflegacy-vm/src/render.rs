use ab_glyph::{Font, FontRef, PxScale, PxScaleFont, ScaleFont, point};
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

use crate::markup::flatten_normalized_markup;

pub const RENDER_WIDTH: u32 = 640;
pub const RENDER_HEIGHT: u32 = 480;
const TEXT_SCALE: f32 = 22.0;
const TEXT_LEFT: f32 = 42.0;
const TEXT_TOP: f32 = 366.0;
const TEXT_WIDTH: f32 = 556.0;
const LINE_HEIGHT: f32 = 29.0;
const MAX_RENDERED_LINES: usize = 3;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct SoftwareRenderReport {
    pub width: u32,
    pub height: u32,
    pub flattened_utf8_sha256: String,
    pub font_sha256: String,
    pub logical_lines: usize,
    pub rendered_lines: usize,
    pub clipped_lines: usize,
    pub glyphs_drawn: u32,
    pub coverage_pixels: u32,
    pub control_counts: BTreeMap<String, u64>,
    pub unsupported_tokens: Vec<String>,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct RenderedMessage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub flattened_text: String,
    pub report: SoftwareRenderReport,
}

fn measure_text<F: Font>(scaled: &PxScaleFont<F>, text: &str) -> f32 {
    text.chars()
        .map(|character| scaled.h_advance(scaled.glyph_id(character)))
        .sum()
}

fn push_wrapped_line(lines: &mut Vec<String>, line: &str) {
    let trimmed = line.trim_end();
    if !trimmed.is_empty() || line.is_empty() {
        lines.push(trimmed.to_string());
    }
}

/// Greedy word-aware wrapping. It intentionally uses the target font metrics
/// rather than CP932 byte length, matching the overlay-pack architecture.
fn wrap_line<F: Font>(scaled: &PxScaleFont<F>, line: &str, max_width: f32) -> Vec<String> {
    if measure_text(scaled, line) <= max_width {
        return vec![line.to_string()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    for character in line.chars() {
        let mut candidate = current.clone();
        candidate.push(character);
        if measure_text(scaled, &candidate) <= max_width || current.is_empty() {
            current = candidate;
            continue;
        }
        if character.is_whitespace() {
            push_wrapped_line(&mut lines, &current);
            current.clear();
            continue;
        }
        if let Some(space) = current.rfind(char::is_whitespace) {
            let whitespace = current[space..]
                .chars()
                .next()
                .expect("rfind matched a character");
            let head = current[..space].trim_end().to_string();
            let tail = current[space + whitespace.len_utf8()..].to_string();
            if !head.is_empty() {
                lines.push(head);
            }
            current = tail;
            current.push(character);
            if measure_text(scaled, &current) > max_width && current.chars().count() > 1 {
                let overflow = current.pop().expect("nonempty current");
                push_wrapped_line(&mut lines, &current);
                current = overflow.to_string();
            }
        } else {
            push_wrapped_line(&mut lines, &current);
            current.clear();
            current.push(character);
        }
    }
    push_wrapped_line(&mut lines, &current);
    if lines.is_empty() && line.is_empty() {
        lines.push(String::new());
    }
    lines
}

fn blend_pixel(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    color: [u8; 4],
    coverage: f32,
) {
    if x >= width || y >= height || coverage <= 0.0 {
        return;
    }
    let index = (y as usize * width as usize + x as usize) * 4;
    let source_alpha = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if source_alpha <= 0.0 {
        return;
    }
    let inverse = 1.0 - source_alpha;
    for channel in 0..3 {
        rgba[index + channel] = (color[channel] as f32 * source_alpha
            + rgba[index + channel] as f32 * inverse)
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    let destination_alpha = rgba[index + 3] as f32 / 255.0;
    rgba[index + 3] = ((source_alpha + destination_alpha * (1.0 - source_alpha)) * 255.0)
        .round()
        .clamp(0.0, 255.0) as u8;
}

fn fill_rect(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
    color: [u8; 4],
) {
    for y in top.min(height)..bottom.min(height) {
        for x in left.min(width)..right.min(width) {
            blend_pixel(rgba, width, height, x, y, color, 1.0);
        }
    }
}

/// Render the first substituted message into a deterministic software frame.
///
/// This is a proof of Unicode text layout/compositing and pack-font consumption,
/// not a recreation of the retail Routes message window, event graphics, input,
/// or timed text state machine.
pub fn render_message_software(markup_text: &str, font_data: &[u8]) -> Result<RenderedMessage> {
    let flattened = flatten_normalized_markup(markup_text);
    let font = FontRef::try_from_slice(font_data).map_err(|error| {
        EthornellError::Parse(format!(
            "pack font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let scale = PxScale::from(TEXT_SCALE);
    let scaled = font.as_scaled(scale);

    let width = RENDER_WIDTH;
    let height = RENDER_HEIGHT;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height {
        for x in 0..width {
            let index = (y as usize * width as usize + x as usize) * 4;
            rgba[index] = (5 + y / 80) as u8;
            rgba[index + 1] = (9 + x / 160) as u8;
            rgba[index + 2] = 24;
            rgba[index + 3] = 255;
        }
    }

    fill_rect(&mut rgba, width, height, 24, 348, 616, 470, [3, 8, 28, 232]);
    fill_rect(
        &mut rgba,
        width,
        height,
        24,
        348,
        616,
        350,
        [68, 116, 172, 255],
    );
    fill_rect(
        &mut rgba,
        width,
        height,
        24,
        468,
        616,
        470,
        [42, 76, 124, 255],
    );
    fill_rect(
        &mut rgba,
        width,
        height,
        24,
        348,
        26,
        470,
        [52, 94, 146, 255],
    );
    fill_rect(
        &mut rgba,
        width,
        height,
        614,
        348,
        616,
        470,
        [52, 94, 146, 255],
    );

    let logical_lines: Vec<&str> = flattened.text.split('\n').collect();
    let mut wrapped = Vec::new();
    for line in &logical_lines {
        if line.is_empty() {
            wrapped.push(String::new());
        } else {
            wrapped.extend(wrap_line(&scaled, line, TEXT_WIDTH));
        }
    }
    let clipped_lines = wrapped.len().saturating_sub(MAX_RENDERED_LINES);
    let rendered_lines = wrapped.len().min(MAX_RENDERED_LINES);
    let line_step = (LINE_HEIGHT + scaled.line_gap().max(0.0)).max(scaled.height() + 3.0);
    let mut glyphs_drawn = 0u32;
    let mut coverage_pixels = 0u32;

    for (line_index, line) in wrapped.iter().take(MAX_RENDERED_LINES).enumerate() {
        let baseline = TEXT_TOP + scaled.ascent() + line_index as f32 * line_step;
        let mut pen_x = TEXT_LEFT;
        for character in line.chars() {
            let id = scaled.glyph_id(character);
            let advance = scaled.h_advance(id);
            let glyph = id.with_scale_and_position(scale, point(pen_x, baseline));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                let mut glyph_covered = false;
                outlined.draw(|x, y, coverage| {
                    let absolute_x = bounds.min.x as i64 + i64::from(x);
                    let absolute_y = bounds.min.y as i64 + i64::from(y);
                    if absolute_x < 0
                        || absolute_y < 0
                        || absolute_x >= i64::from(width)
                        || absolute_y >= i64::from(height)
                    {
                        return;
                    }
                    if coverage > 0.02 {
                        glyph_covered = true;
                        coverage_pixels = coverage_pixels.saturating_add(1);
                    }
                    blend_pixel(
                        &mut rgba,
                        width,
                        height,
                        absolute_x as u32,
                        absolute_y as u32,
                        [238, 242, 250, 255],
                        coverage,
                    );
                });
                if glyph_covered {
                    glyphs_drawn = glyphs_drawn.saturating_add(1);
                }
            }
            pen_x += advance;
        }
    }

    let report = SoftwareRenderReport {
        width,
        height,
        flattened_utf8_sha256: sha256_hex(flattened.text.as_bytes()),
        font_sha256: sha256_hex(font_data),
        logical_lines: logical_lines.len(),
        rendered_lines,
        clipped_lines,
        glyphs_drawn,
        coverage_pixels,
        control_counts: flattened.control_counts.clone(),
        unsupported_tokens: flattened.unsupported_tokens.clone(),
        note:
            "deterministic software first-message proof; not retail message-window/event semantics"
                .to_string(),
    };
    Ok(RenderedMessage {
        width,
        height,
        rgba,
        flattened_text: flattened.text,
        report,
    })
}

pub fn write_rendered_png(rendered: &RenderedMessage, output: &Path) -> Result<()> {
    if rendered.rgba.len() != rendered.width as usize * rendered.height as usize * 4 {
        return parse_error("software render RGBA buffer length mismatch");
    }
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image::save_buffer_with_format(
        output,
        &rendered.rgba,
        rendered.width,
        rendered.height,
        image::ColorType::Rgba8,
        image::ImageFormat::Png,
    )
    .map_err(|error| EthornellError::Other(format!("write PNG {}: {error}", output.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_font_is_rejected() {
        assert!(render_message_software("test", &[]).is_err());
    }
}
