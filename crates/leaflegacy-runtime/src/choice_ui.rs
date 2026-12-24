//! Choice-selection rendering for the interactive slice.
//!
//! Visual evidence basis: the engine-family GPL source (select.cpp) centers
//! a vertical cascade of full-width rows, one 60px box per row at 62px
//! pitch in the 640x480 generation, each subsequent row shifted 10px left,
//! with centered outline text. No retail Routes capture of a choice screen
//! exists, so the exact retail 800x600 presentation is unverified; this
//! module scales the documented GPL geometry by 1.25 and paints rows in the
//! translucent-navy idiom of the retail system-menu strips (sys0110 family).
//! The layout constants are exported so hosts can hit-test rows exactly.

use leaflegacy_core::Result;
use serde::Serialize;

use crate::frame::FrameBuffer;
use crate::session::ChoiceItem;
use crate::text::{RetailFont, WidthOracle};

/// GPL-scaled layout constants (640x480 geometry multiplied by 1.25).
pub const CHOICE_ROW_WIDTH: f32 = 800.0;
pub const CHOICE_ROW_HEIGHT: f32 = 75.0;
pub const CHOICE_ROW_PITCH: f32 = 77.5;
pub const CHOICE_CASCADE_STEP_X: f32 = 12.5;
/// Inner width used for text centering: GPL 616 scaled by 1.25.
pub const CHOICE_TEXT_INNER_WIDTH: f32 = 770.0;
/// Text baseline offset inside the row: GPL 14 scaled by 1.25.
pub const CHOICE_TEXT_TOP_OFFSET: f32 = 17.5;

/// Compute the screen rectangle of choice row `index` out of `count` rows,
/// in viewport coordinates. Mirrors the GPL SelectStart layout math scaled
/// to 800x600: rows are vertically centered as a group and cascade left.
pub fn choice_row_rect(index: usize, count: usize) -> [i32; 4] {
    let count = count.max(1) as f32;
    let x0 = (count - 1.0) * CHOICE_CASCADE_STEP_X / 2.0;
    let y0 = (600.0 - CHOICE_ROW_PITCH * count) / 2.0;
    let x = x0 - CHOICE_CASCADE_STEP_X * index as f32;
    let y = y0 + CHOICE_ROW_PITCH * index as f32;
    [
        x.round() as i32,
        y.round() as i32,
        CHOICE_ROW_WIDTH.round() as i32,
        CHOICE_ROW_HEIGHT.round() as i32,
    ]
}

#[derive(Debug, Clone, Serialize)]
pub struct ChoiceDrawReport {
    pub rows_drawn: u32,
    pub highlighted: Option<usize>,
    pub row_rects: Vec<[i32; 4]>,
}

/// Paint the choice rows over the composited frame. `highlight` is the
/// host-controlled hover/keyboard row, rendered brighter like the retail
/// system-menu hover states.
pub fn draw_choice_ui(
    frame: &mut FrameBuffer,
    choices: &[ChoiceItem],
    highlight: Option<usize>,
    font_data: &[u8],
    retail_font: Option<&RetailFont>,
    widths: &WidthOracle,
    widths_overlay: &WidthOracle,
    font_size: u32,
) -> Result<ChoiceDrawReport> {
    use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

    let count = choices.len();
    let mut row_rects = Vec::with_capacity(count);

    // Row boxes: translucent navy idiom matching the retail system strips.
    for (index, _) in choices.iter().enumerate() {
        let [x, y, w, h] = choice_row_rect(index, count);
        row_rects.push([x, y, w, h]);
        let highlighted = highlight == Some(index);
        let fill = if highlighted {
            [48, 64, 140, 200]
        } else {
            [16, 16, 48, 168]
        };
        let border = if highlighted {
            [170, 190, 255, 230]
        } else {
            [96, 96, 160, 190]
        };
        frame.fill_rect(x, y, x + w, y + h, fill);
        // 2px border bands.
        frame.fill_rect(x, y, x + w, y + 2, border);
        frame.fill_rect(x, y + h - 2, x + w, y + h, border);
        frame.fill_rect(x, y, x + 2, y + h, border);
        frame.fill_rect(x + w - 2, y, x + w, y + h, border);
    }

    // Row texts: hybrid retail/fallback glyph painting identical to the
    // message window, centered per GPL (inner width less measured text) /2.
    let font_impl = FontRef::try_from_slice(font_data).map_err(|error| {
        leaflegacy_core::EthornellError::Parse(format!(
            "choice font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let scale = PxScale::from(crate::text::TEXT_SCALE);
    let scaled = font_impl.as_scaled(scale);

    for (index, item) in choices.iter().enumerate() {
        let [x, y, _w, _h] = row_rects[index];
        let oracle = if item.overlay_applied {
            widths_overlay
        } else {
            widths
        };
        let mut text_width = 0.0f32;
        for character in item.text.chars() {
            text_width += oracle.width(character, font_size);
        }
        let inner_x = x as f32 + (CHOICE_ROW_WIDTH - CHOICE_TEXT_INNER_WIDTH) / 2.0;
        let pen_start = inner_x + ((CHOICE_TEXT_INNER_WIDTH - text_width) / 2.0).max(0.0);
        let line_top = y as f32 + CHOICE_TEXT_TOP_OFFSET;
        let mut pen_x = pen_start;
        for character in item.text.chars() {
            if let Some(retail_glyph) =
                crate::text::shape_retail(retail_font, character, item.overlay_applied)
            {
                crate::text::draw_retail_glyph(frame, retail_glyph, pen_x, line_top);
            } else {
                let baseline = line_top + scaled.ascent() + 2.0;
                crate::text::draw_fallback_glyph(
                    &font_impl, &scaled, scale, frame, character, pen_x, baseline,
                );
            }
            pen_x += oracle.width(character, font_size);
        }
    }

    Ok(ChoiceDrawReport {
        rows_drawn: count as u32,
        highlighted: highlight.filter(|index| *index < count),
        row_rects,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_rects_center_single_row() {
        let [x, y, w, h] = choice_row_rect(0, 1);
        assert_eq!((w, h), (800, 75));
        // One row: vertically centered at (600 - 77.5) / 2, no cascade shift.
        assert_eq!(x, 0);
        assert!((y as f32 - (600.0 - 77.5) / 2.0).abs() < 1.5);
    }

    #[test]
    fn row_rects_cascade_left_and_step_down() {
        let first = choice_row_rect(0, 3);
        let second = choice_row_rect(1, 3);
        let third = choice_row_rect(2, 3);
        // GPL cascade: each subsequent row shifts 12.5px left, 77.5px down.
        assert!((first[0] - second[0]) as f32 - 12.5 < 1.5);
        assert!((second[0] - third[0]) as f32 - 12.5 < 1.5);
        // 77.5px pitch rounds to alternating 77/78 steps; cumulative span exact.
        assert!((second[1] - first[1] - 77).abs() <= 1);
        assert!((third[1] - first[1]) as f32 - 155.0 <= 1.0);
        assert!(third[0] < first[0]);
    }

    #[test]
    fn row_rects_group_is_vertically_centered() {
        // For N rows the group spans pitch*N around the screen center.
        let count = 4;
        let top = choice_row_rect(0, count)[1] as f32;
        let bottom = choice_row_rect(count - 1, count)[1] as f32 + 75.0;
        let center = (top + bottom) / 2.0;
        assert!((center - 300.0).abs() < 40.0, "center {center}");
    }
}
