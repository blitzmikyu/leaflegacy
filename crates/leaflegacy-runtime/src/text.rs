use ab_glyph::{Font, FontRef, PxScale, PxScaleFont, ScaleFont, point};
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

mod font;
pub(crate) mod fnt;

use crate::frame::{FrameBuffer, sha256_hex};

pub use font::RetailFont;
pub use fnt::FntFont;

pub const TEXT_LEFT: f32 = 20.0;
pub const TEXT_LINE_TOP: f32 = 50.0;
pub const TEXT_SCALE: f32 = 24.0;
pub const TEXT_LINE_STEP: f32 = 36.0;
pub const TEXT_MAX_WIDTH: f32 = 716.0;
pub const FULLWIDTH_ADVANCE: f32 = 28.0;

#[derive(Debug, Clone, PartialEq, Eq)]
enum TextToken {
    Glyph(char),
    Newline,
    Keywait,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MessageWait {
    Keywait,
    End,
}

#[derive(Debug, Clone)]
pub struct MessagePlayback {
    tokens: Vec<TextToken>,
    cursor: usize,
    normalized_markup: bool,
    pub visible_text: String,
    pub waiting: Option<MessageWait>,
    pub completed: bool,
    pub keywait_count: u32,
    pub advance_count: u32,
}

fn push_ruby_base(tokens: &mut Vec<TextToken>, body: &str) {
    let base = body.split('|').next().unwrap_or(body);
    for character in base.chars() {
        tokens.push(TextToken::Glyph(character));
    }
}

fn parse_engine_markup(input: &str) -> Vec<TextToken> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\\' => match chars.next() {
                Some('n') => tokens.push(TextToken::Newline),
                Some('k') => tokens.push(TextToken::Keywait),
                Some(other) => {
                    tokens.push(TextToken::Glyph('\\'));
                    tokens.push(TextToken::Glyph(other));
                }
                None => tokens.push(TextToken::Glyph('\\')),
            },
            '<' => {
                let mut body = String::new();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '>' {
                        closed = true;
                        break;
                    }
                    body.push(next);
                }
                if !closed {
                    tokens.push(TextToken::Glyph('<'));
                    for body_character in body.chars() {
                        tokens.push(TextToken::Glyph(body_character));
                    }
                } else if let Some(ruby) = body.strip_prefix('R') {
                    push_ruby_base(&mut tokens, ruby);
                }
            }
            '\n' => tokens.push(TextToken::Newline),
            value => tokens.push(TextToken::Glyph(value)),
        }
    }
    tokens
}

fn parse_normalized_markup(input: &str) -> Vec<TextToken> {
    let mut tokens = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '{' {
            if character == '\n' {
                tokens.push(TextToken::Newline);
            } else {
                tokens.push(TextToken::Glyph(character));
            }
            continue;
        }
        let mut token = String::new();
        let mut closed = false;
        for next in chars.by_ref() {
            if next == '}' {
                closed = true;
                break;
            }
            token.push(next);
        }
        if !closed {
            tokens.push(TextToken::Glyph('{'));
            for token_character in token.chars() {
                tokens.push(TextToken::Glyph(token_character));
            }
            continue;
        }
        match token.as_str() {
            "br" | "page" => tokens.push(TextToken::Newline),
            "keywait" => tokens.push(TextToken::Keywait),
            _ if token.starts_with("ruby:") => push_ruby_base(&mut tokens, &token[5..]),
            _ if token.starts_with("glyph:") => {
                let replacement = match &token[6..] {
                    "longdash" => Some('—'),
                    "note" => Some('♪'),
                    "heart" => Some('♥'),
                    "wavedash" => Some('〜'),
                    _ => None,
                };
                if let Some(replacement) = replacement {
                    tokens.push(TextToken::Glyph(replacement));
                }
            }
            _ if token.starts_with("wait:")
                || token.starts_with("tag:")
                || token.starts_with("/tag")
                || token.starts_with("size:")
                || token.starts_with("speed:")
                || token.starts_with("xoffset:") => {}
            _ => {
                tokens.push(TextToken::Glyph('{'));
                for token_character in token.chars() {
                    tokens.push(TextToken::Glyph(token_character));
                }
                tokens.push(TextToken::Glyph('}'));
            }
        }
    }
    tokens
}

impl MessagePlayback {
    pub fn new(input: &str, normalized_markup: bool) -> Self {
        let tokens = if normalized_markup {
            parse_normalized_markup(input)
        } else {
            parse_engine_markup(input)
        };
        let mut playback = Self {
            tokens,
            cursor: 0,
            normalized_markup,
            visible_text: String::new(),
            waiting: None,
            completed: false,
            keywait_count: 0,
            advance_count: 0,
        };
        playback.pump();
        playback
    }

    fn pump(&mut self) {
        self.waiting = None;
        while self.cursor < self.tokens.len() {
            match self.tokens[self.cursor] {
                TextToken::Glyph(character) => {
                    self.visible_text.push(character);
                    self.cursor += 1;
                }
                TextToken::Newline => {
                    self.visible_text.push('\n');
                    self.cursor += 1;
                }
                TextToken::Keywait => {
                    self.cursor += 1;
                    self.keywait_count += 1;
                    self.waiting = Some(MessageWait::Keywait);
                    return;
                }
            }
        }
        self.waiting = Some(MessageWait::End);
    }

    pub fn advance(&mut self) -> bool {
        if self.completed || self.waiting.is_none() {
            return false;
        }
        self.advance_count += 1;
        if self.waiting == Some(MessageWait::End) {
            self.completed = true;
            self.waiting = None;
            return false;
        }
        self.pump();
        true
    }

    pub fn waiting_at_text_end(&self) -> bool {
        self.waiting == Some(MessageWait::End)
    }
}

fn fullwidth(character: char) -> bool {
    matches!(character,
        '\u{2025}'..='\u{2026}'
        | '\u{3000}'..='\u{303f}'
        | '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{ff00}'..='\u{ff60}'
        | '\u{ffe0}'..='\u{ffe6}'
    )
}

fn advance<F: Font>(scaled: &PxScaleFont<F>, character: char) -> f32 {
    if fullwidth(character) {
        FULLWIDTH_ADVANCE
    } else {
        scaled.h_advance(scaled.glyph_id(character))
    }
}

pub(crate) fn shape_retail<'a>(
    retail_font: Option<&'a RetailFont>,
    character: char,
    overlay_mode: bool,
) -> Option<font::RetailGlyph<'a>> {
    if overlay_mode && character.is_ascii() {
        return None;
    }
    retail_font?.shape(character)
}

fn hybrid_advance<F: Font>(
    scaled: &PxScaleFont<F>,
    character: char,
    retail_font: Option<&RetailFont>,
    overlay_mode: bool,
) -> f32 {
    if let Some(glyph) = shape_retail(retail_font, character, overlay_mode) {
        glyph.advance
    } else {
        advance(scaled, character)
    }
}

fn measure<F: Font>(
    scaled: &PxScaleFont<F>,
    text: &str,
    retail_font: Option<&RetailFont>,
    overlay_mode: bool,
) -> f32 {
    text.chars()
        .map(|character| hybrid_advance(scaled, character, retail_font, overlay_mode))
        .sum()
}

fn wrap_line<F: Font>(
    scaled: &PxScaleFont<F>,
    line: &str,
    max_width: f32,
    retail_font: Option<&RetailFont>,
    overlay_mode: bool,
) -> Vec<String> {
    if measure(scaled, line, retail_font, overlay_mode) <= max_width {
        return vec![line.to_string()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut width = 0.0;
    for character in line.chars() {
        let character_width = hybrid_advance(scaled, character, retail_font, overlay_mode);
        if !current.is_empty() && width + character_width > max_width {
            lines.push(current.trim_end().to_string());
            current.clear();
            width = 0.0;
            if character.is_whitespace() {
                continue;
            }
        }
        current.push(character);
        width += character_width;
    }
    if !current.is_empty() || line.is_empty() {
        lines.push(current.trim_end().to_string());
    }
    lines
}

fn wrap_lines<F: Font>(
    scaled: &PxScaleFont<F>,
    text: &str,
    retail_font: Option<&RetailFont>,
    overlay_mode: bool,
) -> Vec<String> {
    let mut wrapped = Vec::new();
    for line in text.split('\n') {
        wrapped.extend(wrap_line(
            scaled,
            line,
            TEXT_MAX_WIDTH,
            retail_font,
            overlay_mode,
        ));
    }
    wrapped
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageDrawReport {
    pub visible_utf8_sha256: String,
    pub visible_utf8_byte_len: usize,
    pub logical_lines: usize,
    pub rendered_lines: usize,
    pub glyphs_drawn: u32,
    pub retail_glyphs_drawn: u32,
    pub fallback_glyphs_drawn: u32,
    pub coverage_pixels: u32,
    pub waiting: Option<MessageWait>,
    pub completed: bool,
    pub keywait_count: u32,
    pub advance_count: u32,
    pub keywait_point: Option<[i32; 2]>,
}

pub fn wrap_message_text(font_data: &[u8], text: &str) -> Result<Vec<String>> {
    let font = FontRef::try_from_slice(font_data).map_err(|error| {
        EthornellError::Parse(format!(
            "message font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let scaled = font.as_scaled(PxScale::from(TEXT_SCALE));
    Ok(wrap_lines(&scaled, text, None, false))
}

/// Blend one retail-font coverage pixel. `fill` is the glyph fill color;
/// the outline passes black. For white fill the per-channel additive is
/// exactly `coverage`, matching the pre-color-table behavior bit for bit.
fn blend_retail_pixel(frame: &mut FrameBuffer, x: i32, y: i32, coverage: u8, fill: [u8; 3]) {
    if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 {
        return;
    }
    let coverage = u32::from(coverage);
    let inverse = 255 - coverage;
    let index = (y as usize * frame.width as usize + x as usize) * 4;
    for channel in 0..3 {
        let destination = u32::from(frame.rgba[index + channel]);
        let additive = coverage * u32::from(fill[channel]) / 255;
        frame.rgba[index + channel] = ((inverse * destination) / 256 + additive) as u8;
    }
}

fn draw_bitmap(
    frame: &mut FrameBuffer,
    bitmap: font::BitmapSlice<'_>,
    left: i32,
    top: i32,
    fill: [u8; 3],
) -> u32 {
    let mut covered = 0u32;
    for y in 0..bitmap.height {
        for x in 0..bitmap.width {
            let value = bitmap.value(x, y);
            if value == 0 {
                continue;
            }
            blend_retail_pixel(frame, left + x as i32, top + y as i32, value * 17, fill);
            covered += 1;
        }
    }
    covered
}

pub(crate) fn draw_retail_glyph(
    frame: &mut FrameBuffer,
    glyph: font::RetailGlyph<'_>,
    pen_x: f32,
    line_top: f32,
) -> u32 {
    draw_retail_glyph_colored(frame, glyph, pen_x, line_top, [255, 255, 255])
}

/// Color-aware variant: the fill layer paints in the scoped markup color
/// (retail `FCT` table lookup); the outline layer stays black.
pub(crate) fn draw_retail_glyph_colored(
    frame: &mut FrameBuffer,
    glyph: font::RetailGlyph<'_>,
    pen_x: f32,
    line_top: f32,
    fill_color: [u8; 3],
) -> u32 {
    let padding = glyph.padding as i32;
    let fill_left = pen_x.round() as i32 - padding;
    let fill_top = line_top.round() as i32 + padding;
    let mut covered = 0;
    if let Some(outline) = glyph.outline {
        covered += draw_bitmap(
            frame,
            outline,
            fill_left - padding,
            fill_top - padding,
            [0, 0, 0],
        );
    }
    if let Some(fill) = glyph.fill {
        covered += draw_bitmap(frame, fill, fill_left, fill_top, fill_color);
    }
    covered
}

/// Shape one character through an FNT font with the same overlay-mode
/// contract as [`shape_retail`]: overlay ASCII stays on the fallback TTF.
pub(crate) fn shape_fnt<'a>(
    fnt_font: Option<&'a FntFont>,
    character: char,
    overlay_mode: bool,
) -> Option<fnt::FntGlyph<'a>> {
    if overlay_mode && character.is_ascii() {
        return None;
    }
    fnt_font?.shape(character)
}

/// Draw one FNT glyph. GPL OutputOutlineFont semantics: fill values draw
/// the ink color at scaled intensity (retail multiplies the text color,
/// which for white ink is coverage blending), outline values draw black
/// at partial alpha — the single plane carries both layers, unlike the
/// fd0/fk0 fill/outline split. `system` selects the system-font fill
/// curve (brighter floor, no separate outline treatment) per the GPL
/// `size==systemFontSize` branch. Draws at (pen_x, line_top) cell
/// coordinates exactly like the retail blit — no padding expansion, the
/// outline spread is baked into the cells.
pub(crate) fn draw_fnt_glyph_colored(
    frame: &mut FrameBuffer,
    glyph: fnt::FntGlyph<'_>,
    pen_x: f32,
    line_top: f32,
    fill_color: [u8; 3],
    system: bool,
) -> u32 {
    let left = pen_x.round() as i32;
    let top = line_top.round() as i32;
    let mut covered = 0u32;
    // Outline pass first (values 65..128, black) then fill pass — within
    // one plane the GPL loop writes fill over outline wherever both
    // overlap, so the two passes reproduce the retail composite exactly.
    for pass in 0..2 {
        for y in 0..glyph.height {
            for x in 0..glyph.width {
                let value = glyph.value(x, y);
                if value == 0 {
                    continue;
                }
                let (is_outline, alpha) = if system {
                    fnt::system_font_pixel(value)
                } else {
                    fnt::main_font_pixel(value)
                };
                if alpha == 0 {
                    continue;
                }
                if (pass == 0) != is_outline && !system {
                    continue;
                }
                let color = if is_outline && !system {
                    [0u8, 0u8, 0u8]
                } else {
                    // Fill intensity scales the ink color — for white
                    // ink this is a plain coverage; for scoped colors it
                    // matches retail's channel multiply.
                    [
                        (u32::from(fill_color[0]) * u32::from(alpha) / 255) as u8,
                        (u32::from(fill_color[1]) * u32::from(alpha) / 255) as u8,
                        (u32::from(fill_color[2]) * u32::from(alpha) / 255) as u8,
                    ]
                };
                let px = left + x as i32;
                let py = top + y as i32;
                if px < 0 || py < 0 || px >= frame.width as i32 || py >= frame.height as i32 {
                    continue;
                }
                let index = (py as usize * frame.width as usize + px as usize) * 4;
                let paint_alpha = if is_outline && !system { alpha } else { 255 };
                for channel in 0..3 {
                    let destination = u32::from(frame.rgba[index + channel]);
                    let blended = (u32::from(color[channel]) * u32::from(paint_alpha)
                        + destination * (255 - u32::from(paint_alpha)))
                        / 255;
                    frame.rgba[index + channel] = blended as u8;
                }
                frame.rgba[index + 3] = 255;
                covered += 1;
            }
        }
        if system {
            break;
        }
    }
    covered
}

pub(crate) fn draw_fallback_glyph<F: Font>(
    font: F,
    scaled: &PxScaleFont<F>,
    scale: PxScale,
    frame: &mut FrameBuffer,
    character: char,
    pen_x: f32,
    baseline: f32,
) -> u32 {
    draw_fallback_glyph_colored(
        font,
        scaled,
        scale,
        frame,
        character,
        pen_x,
        baseline,
        [255, 255, 255],
    )
}

/// Color-aware variant for scoped markup colors.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_fallback_glyph_colored<F: Font>(
    font: F,
    scaled: &PxScaleFont<F>,
    scale: PxScale,
    frame: &mut FrameBuffer,
    character: char,
    pen_x: f32,
    baseline: f32,
    fill_color: [u8; 3],
) -> u32 {
    let id = scaled.glyph_id(character);
    let glyph = id.with_scale_and_position(scale, point(pen_x, baseline));
    let mut covered = 0u32;
    if let Some(outlined) = font.outline_glyph(glyph) {
        let bounds = outlined.px_bounds();
        outlined.draw(|x, y, coverage| {
            if coverage <= 0.0 {
                return;
            }
            let absolute_x = bounds.min.x as i32 + x as i32;
            let absolute_y = bounds.min.y as i32 + y as i32;
            let alpha = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
            frame.blend_pixel(
                absolute_x,
                absolute_y,
                [fill_color[0], fill_color[1], fill_color[2], alpha],
            );
            covered += 1;
        });
    }
    covered
}

fn draw_message_impl(
    frame: &mut FrameBuffer,
    playback: &MessagePlayback,
    font_data: &[u8],
    retail_font: Option<&RetailFont>,
) -> Result<MessageDrawReport> {
    let font_impl = FontRef::try_from_slice(font_data).map_err(|error| {
        EthornellError::Parse(format!(
            "message font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let font = &font_impl;
    let scale = PxScale::from(TEXT_SCALE);
    let scaled = font.as_scaled(scale);
    let overlay_mode = playback.normalized_markup;
    let wrapped = wrap_lines(&scaled, &playback.visible_text, retail_font, overlay_mode);
    let logical_lines = playback.visible_text.split('\n').count();
    let mut glyphs_drawn = 0u32;
    let mut retail_glyphs_drawn = 0u32;
    let mut fallback_glyphs_drawn = 0u32;
    let mut coverage_pixels = 0u32;
    let mut last_pen_x = TEXT_LEFT;
    let mut last_line_top = TEXT_LINE_TOP;

    for (line_index, line) in wrapped.iter().enumerate() {
        let line_top = TEXT_LINE_TOP + line_index as f32 * TEXT_LINE_STEP;
        let baseline = line_top + scaled.ascent() + 2.0;
        let mut pen_x = TEXT_LEFT;
        for character in line.chars() {
            if let Some(retail_glyph) = shape_retail(retail_font, character, overlay_mode) {
                let covered = draw_retail_glyph(frame, retail_glyph, pen_x, line_top);
                coverage_pixels += covered;
                if covered != 0 {
                    glyphs_drawn += 1;
                    retail_glyphs_drawn += 1;
                }
                pen_x += retail_glyph.advance;
            } else {
                let covered =
                    draw_fallback_glyph(font, &scaled, scale, frame, character, pen_x, baseline);
                coverage_pixels += covered;
                if covered != 0 {
                    glyphs_drawn += 1;
                    fallback_glyphs_drawn += 1;
                }
                pen_x += advance(&scaled, character);
            }
        }
        last_pen_x = pen_x;
        last_line_top = line_top;
    }

    let keywait_point = playback.waiting.map(|_| {
        [
            (last_pen_x - 4.0).round() as i32,
            last_line_top.round() as i32,
        ]
    });
    Ok(MessageDrawReport {
        visible_utf8_sha256: sha256_hex(playback.visible_text.as_bytes()),
        visible_utf8_byte_len: playback.visible_text.len(),
        logical_lines,
        rendered_lines: wrapped.len(),
        glyphs_drawn,
        retail_glyphs_drawn,
        fallback_glyphs_drawn,
        coverage_pixels,
        waiting: playback.waiting,
        completed: playback.completed,
        keywait_count: playback.keywait_count,
        advance_count: playback.advance_count,
        keywait_point,
    })
}

pub fn draw_message(
    frame: &mut FrameBuffer,
    playback: &MessagePlayback,
    font_data: &[u8],
) -> Result<MessageDrawReport> {
    draw_message_impl(frame, playback, font_data, None)
}

pub fn draw_message_with_retail(
    frame: &mut FrameBuffer,
    playback: &MessagePlayback,
    font_data: &[u8],
    retail_font: Option<&RetailFont>,
) -> Result<MessageDrawReport> {
    draw_message_impl(frame, playback, font_data, retail_font)
}

#[derive(Debug, Clone, Serialize)]
pub struct WindowDrawReport {
    pub plate_utf8_sha256: String,
    pub plate_lines: Vec<String>,
    pub glyphs_drawn: u32,
    pub retail_glyphs_drawn: u32,
    pub fallback_glyphs_drawn: u32,
    pub ruby_glyphs_drawn: u32,
    pub coverage_pixels: u32,
    pub stopped: bool,
    pub keywait_point: Option<[i32; 2]>,
}

/// Render the committed plate glyphs of an interactive message window.
/// Positions come from print-time pen placement; the hybrid retail/fallback
/// painting matches the playback renderer.
pub fn draw_window_text(
    frame: &mut FrameBuffer,
    window: &crate::message_window::MessageWindow,
    font_data: &[u8],
    retail_font: Option<&RetailFont>,
    ruby_font: Option<&RetailFont>,
    overlay_mode: bool,
) -> Result<WindowDrawReport> {
    draw_window_text_fnt(frame, window, font_data, retail_font, ruby_font, None, overlay_mode)
}

/// The FNT-aware variant consumed by bottom-window-generation sessions:
/// `main_fnt` is the decoded MAINFONT.FNT fixed-grid font — glyphs shape
/// through it preferentially over both the fd0/fk0 surface (absent in
/// this generation) and the fallback TTF, restoring retail-exact glyph
/// shapes for the Kusari/Aruruu plate.
#[allow(clippy::too_many_arguments)]
pub fn draw_window_text_fnt(
    frame: &mut FrameBuffer,
    window: &crate::message_window::MessageWindow,
    font_data: &[u8],
    retail_font: Option<&RetailFont>,
    ruby_font: Option<&RetailFont>,
    main_fnt: Option<&FntFont>,
    overlay_mode: bool,
) -> Result<WindowDrawReport> {
    draw_window_text_fnt_full(
        frame, window, font_data, retail_font, ruby_font, main_fnt, None, overlay_mode,
    )
}

/// The full bottom-window font surface: `system_fnt` is the decoded
/// SYSTEMFONT.FNT — GPL ruby annotations print in the system font
/// (msgWnd.cpp `OutputOutlineFont(..., systemFontSize)`), so ruby glyphs
/// shape through it preferentially in this generation.
#[allow(clippy::too_many_arguments)]
pub fn draw_window_text_fnt_full(
    frame: &mut FrameBuffer,
    window: &crate::message_window::MessageWindow,
    font_data: &[u8],
    retail_font: Option<&RetailFont>,
    ruby_font: Option<&RetailFont>,
    main_fnt: Option<&FntFont>,
    system_fnt: Option<&FntFont>,
    overlay_mode: bool,
) -> Result<WindowDrawReport> {
    let font_impl = FontRef::try_from_slice(font_data).map_err(|error| {
        EthornellError::Parse(format!(
            "message font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let font = &font_impl;
    let geometry = window.geometry;
    let mut glyphs_drawn = 0u32;
    let mut retail_glyphs_drawn = 0u32;
    let mut fallback_glyphs_drawn = 0u32;
    let mut coverage_pixels = 0u32;

    for placed in &window.glyphs {
        let pen_x = geometry.text_left + placed.x;
        let line_top = geometry.text_top + placed.y;
        // Scoped markup color (retail FCT lookup); out-of-table indexes
        // clamp to the final entry because retail table overrun is
        // undefined behavior the corpus never triggers.
        let fill_color = crate::message_window::TEXT_COLOR_TABLE
            .get(placed.color as usize)
            .copied()
            .unwrap_or([255, 255, 255]);
        if let Some(fnt_glyph) = shape_fnt(main_fnt, placed.ch, overlay_mode) {
            let covered = draw_fnt_glyph_colored(frame, fnt_glyph, pen_x, line_top, fill_color, false);
            coverage_pixels += covered;
            if covered != 0 {
                glyphs_drawn += 1;
                retail_glyphs_drawn += 1;
            }
        } else if let Some(retail_glyph) = shape_retail(retail_font, placed.ch, overlay_mode) {
            let covered =
                draw_retail_glyph_colored(frame, retail_glyph, pen_x, line_top, fill_color);
            coverage_pixels += covered;
            if covered != 0 {
                glyphs_drawn += 1;
                retail_glyphs_drawn += 1;
            }
        } else {
            // The fallback TTF scale follows the glyph's print-time font
            // size directly: the engine family renders at font-size pixels
            // and TEXT_SCALE is the reference rasterization size, scaling
            // linearly (Routes glyphs are all size 28 so TEXT_SCALE itself
            // is invariant for the byte-exact gates; Kusari's 24px main
            // font scales proportionally, exactly like the width oracle).
            let glyph_scale = PxScale::from(
                TEXT_SCALE * placed.font_size as f32 / 28.0,
            );
            let glyph_scaled = font.as_scaled(glyph_scale);
            let baseline = line_top + glyph_scaled.ascent() + 2.0;
            let covered = draw_fallback_glyph_colored(
                font,
                &glyph_scaled,
                glyph_scale,
                frame,
                placed.ch,
                pen_x,
                baseline,
                fill_color,
            );
            coverage_pixels += covered;
            if covered != 0 {
                glyphs_drawn += 1;
                fallback_glyphs_drawn += 1;
            }
        }
    }

    // Ruby annotations (GPL DisplayMessage `<Rbase|ruby>`): the reading
    // draws in the size-14 system font above the base span. Centering and
    // distribution follow the retail byte-count approximations rather than
    // shaped widths, and ruby glyphs draw at the approximated positions.
    let mut ruby_glyphs_drawn = 0u32;
    for note in &window.ruby_notes {
        let span_x = geometry.text_left + note.x;
        let ruby_top = geometry.text_top + note.line_top - 13.0;
        let mut ruby_bytes = 0u32;
        for character in note.ruby.chars() {
            ruby_bytes += if (character as u32) > 0x7F { 2 } else { 1 };
        }
        let ruby_width = ruby_bytes as f32 * 7.0;
        let ruby_chars = (ruby_bytes / 2).max(1) as f32;
        let (start_x, advance) = if ruby_width < note.base_width && ruby_bytes >= 2 {
            let pad = (note.base_width - ruby_width) / ruby_chars;
            (span_x + pad / 2.0, pad + 14.0)
        } else {
            ((span_x - (ruby_width - note.base_width) / 2.0).max(0.0), 14.0)
        };
        let ruby_color = crate::message_window::TEXT_COLOR_TABLE
            .get(note.color as usize)
            .copied()
            .unwrap_or([255, 255, 255]);
        let mut pen_x = start_x;
        for character in note.ruby.chars() {
            if let Some(fnt_glyph) = shape_fnt(system_fnt, character, overlay_mode) {
                // GPL system-font ruby: the system curve (brighter floor,
                // no separate outline) at the 12px cell metrics. The pen
                // advance below follows the GPL byte-count approximation,
                // not the glyph advance — measure/paint lockstep comes
                // from the approximation itself being positional law.
                coverage_pixels +=
                    draw_fnt_glyph_colored(frame, fnt_glyph, pen_x, ruby_top, ruby_color, true);
                ruby_glyphs_drawn += 1;
            } else if let Some(retail_glyph) = shape_retail(ruby_font, character, overlay_mode) {
                coverage_pixels +=
                    draw_retail_glyph_colored(frame, retail_glyph, pen_x, ruby_top, ruby_color);
                ruby_glyphs_drawn += 1;
            } else {
                // Overlay fallback: the shared TTF at the ruby size (half the
                // generation main font — 14px in every retail generation).
                let ruby_scale = PxScale::from(geometry.main_font_size as f32 / 2.0);
                let ruby_scaled = font.as_scaled(ruby_scale);
                let baseline = ruby_top + ruby_scaled.ascent() + 2.0;
                coverage_pixels += draw_fallback_glyph_colored(
                    font, &ruby_scaled, ruby_scale, frame, character, pen_x, baseline, ruby_color,
                );
                ruby_glyphs_drawn += 1;
            }
            pen_x += advance;
        }
    }

    let plate_lines = window.plate_lines();
    let plate_text = plate_lines.join("\n");
    let keywait_point = window.stopped.then(|| window.pen_viewport_point());
    Ok(WindowDrawReport {
        plate_utf8_sha256: sha256_hex(plate_text.as_bytes()),
        plate_lines,
        glyphs_drawn,
        retail_glyphs_drawn,
        fallback_glyphs_drawn,
        ruby_glyphs_drawn,
        coverage_pixels,
        stopped: window.stopped,
        keywait_point,
    })
}

/// Kusari-generation speaker-plate ink (GPL 鎖 msgWnd.cpp case 'N'): the
/// name prints into the 144x24 namePlate surface at main font size in
/// forced white with the black outline, x-centered by the GPL byte-count
/// approximation `(12 - cp932_bytes) * font/4`, surface top-left at
/// viewport (0,448) — retail blits the surface at y448 under the
/// NAMEWINDOW frame at y444. Fallback-font sessions (the current Kusari
/// state — SYSTEMFONT.FNT is a different unimplemented format) draw with
/// the shared TTF at the same nominal size; glyph coverage differs from
/// the retail bitmap font but positioning and layering are retail-exact.
/// Returns the drawn glyph count for evidence.
pub fn draw_kusari_name_plate(
    frame: &mut FrameBuffer,
    window: &crate::message_window::MessageWindow,
    font_data: &[u8],
) -> Result<u32> {
    draw_bottom_window_name_plate(frame, window, font_data, crate::system_ui::KUSARI_NAMEPLATE_ORIGIN)
}

/// Binding-aware variant: the Aruruu unified chrome anchors its NAMEFRAME
/// relative to the bottom-anchored window plate rather than the Kusari
/// generation's fixed (0,448) surface, so the nameplate ink positions at
/// the binding's plate origin.
pub fn draw_bottom_window_name_plate(
    frame: &mut FrameBuffer,
    window: &crate::message_window::MessageWindow,
    font_data: &[u8],
    plate_origin: (i32, i32),
) -> Result<u32> {
    draw_bottom_window_name_plate_fnt(frame, window, font_data, plate_origin, None)
}

/// FNT-aware variant: the decoded MAINFONT.FNT shapes the speaker name
/// through the retail bitmap glyphs — forced white fill with the format's
/// baked outline, exactly GPL OutputOutlineFont's useKage discipline at
/// main font size. Characters outside the CP932 grid fall back to the
/// shared TTF path with the black-pass approximation.
pub fn draw_bottom_window_name_plate_fnt(
    frame: &mut FrameBuffer,
    window: &crate::message_window::MessageWindow,
    font_data: &[u8],
    plate_origin: (i32, i32),
    main_fnt: Option<&FntFont>,
) -> Result<u32> {
    if window.speaker_name.is_empty() {
        return Ok(0);
    }
    let font_impl = FontRef::try_from_slice(font_data).map_err(|error| {
        EthornellError::Parse(format!(
            "message font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let font = &font_impl;
    let font_size = window.geometry.main_font_size;
    let scale = PxScale::from(TEXT_SCALE * font_size as f32 / 28.0);
    let scaled = font.as_scaled(scale);
    // GPL x-centering: (12 - len) * (mainFontSize/2) / 2 with len counting
    // cp932 bytes-per-character (2 for wide, 1 for ASCII). Surface x is 0
    // in the plate; viewport x is the plate blit origin 0 plus the surface
    // text origin x=12 offset the GPL blits use — the GPL prints into the
    // surface at the centered x and blits the whole surface at (0,448),
    // so the viewport position is the centered print position itself.
    let mut byte_len = 0i32;
    for character in window.speaker_name.chars() {
        byte_len += if (character as u32) > 0x7F { 2 } else { 1 };
    }
    let mut pen_x = ((12 - byte_len) * (font_size as i32 / 2) / 2) as f32 + plate_origin.0 as f32;
    if pen_x < 0.0 {
        pen_x = 0.0;
    }
    let line_top = plate_origin.1 as f32;
    let mut drawn = 0u32;
    for character in window.speaker_name.chars() {
        if let Some(fnt_glyph) = shape_fnt(main_fnt, character, false) {
            // The FNT format carries the outline baked into the cell —
            // forced white ink exactly like the GPL name-plate call
            // (which passes no scoped color).
            drawn += draw_fnt_glyph_colored(frame, fnt_glyph, pen_x, line_top, [255, 255, 255], false);
            pen_x += fnt_glyph.advance;
            continue;
        }
        // GPL OutputOutlineFont with useKage: a black outline pass offset
        // one pixel down-right under the white fill — the fallback renderer
        // approximates it with the same black pass at +1/+1, matching how
        // the retail bitmap font's outline layer composites.
        let baseline = line_top + scaled.ascent() + 2.0;
        draw_fallback_glyph_colored(
            font,
            &scaled,
            scale,
            frame,
            character,
            pen_x + 1.0,
            baseline + 1.0,
            [0, 0, 0],
        );
        drawn += draw_fallback_glyph_colored(
            font,
            &scaled,
            scale,
            frame,
            character,
            pen_x,
            baseline,
            [255, 255, 255],
        );
        pen_x += advance(&scaled, character);
    }
    Ok(drawn)
}

/// Print-time advance width oracle matching the hybrid shaping used for
/// rendering: retail per-glyph advances for CP932-covered original text,
/// scaled fallback advances otherwise. Font-size changes scale linearly
/// from the 28px base.
pub fn hybrid_width_oracle<'a>(
    font_data: &'a [u8],
    retail_font: Option<&'a RetailFont>,
    overlay_mode: bool,
) -> Result<impl Fn(char, u32) -> f32 + 'a> {
    let font_impl = FontRef::try_from_slice(font_data).map_err(|error| {
        EthornellError::Parse(format!(
            "message font is not a supported TTF/OTF font: {error}"
        ))
    })?;
    let scale = PxScale::from(TEXT_SCALE);
    Ok(move |character: char, font_size: u32| {
        let scaled = (&font_impl).as_scaled(scale);
        let base = hybrid_advance(&scaled, character, retail_font, overlay_mode);
        // The divisor normalizes against the 28px calibration font size —
        // full-width advances measure as 28 at any generation, so the
        // scaling yields exactly `font_size` per full-width cell in every
        // generation (Kusari's 24px cells included). Generation-invariant
        // by construction.
        base * font_size as f32 / 28.0
    })
}

/// Owned variant of the hybrid width oracle for long-lived engine sessions.
/// The closure form borrows the font data, which a session struct cannot do;
/// this version shares the font bytes and retail bitmap font behind `Arc`s so
/// it can be stored inside the session. Semantics match
/// `hybrid_width_oracle` exactly.
#[derive(Clone)]
pub struct WidthOracle {
    font: ab_glyph::FontArc,
    retail_font: Option<std::sync::Arc<RetailFont>>,
    /// LAC-generation fixed-grid main font — when present its cell
    /// advances are the width authority exactly like the retail fd0/fk0
    /// surface (wide glyphs advance the cell size, half-width half).
    main_fnt: Option<std::sync::Arc<FntFont>>,
    overlay_mode: bool,
}

impl WidthOracle {
    pub fn new(
        font_data: &[u8],
        retail_font: Option<std::sync::Arc<RetailFont>>,
        overlay_mode: bool,
    ) -> Result<Self> {
        let font = ab_glyph::FontArc::try_from_vec(font_data.to_vec()).map_err(|error| {
            EthornellError::Parse(format!(
                "message font is not a supported TTF/OTF font: {error}"
            ))
        })?;
        Ok(Self {
            font,
            retail_font,
            main_fnt: None,
            overlay_mode,
        })
    }

    /// Attach the LAC-generation FNT font — bottom-window sessions call
    /// this once the GPARTS members decode.
    pub fn with_fnt(mut self, main_fnt: Option<std::sync::Arc<FntFont>>) -> Self {
        self.main_fnt = main_fnt;
        self
    }

    pub fn width(&self, character: char, font_size: u32) -> f32 {
        // The FNT cell advance is exact at the font's own pixel size;
        // scaling to other sizes is linear, the same normalization the
        // fd0/fk0 path applies through the 28px divisor below.
        if let Some(glyph) = shape_fnt(self.main_fnt.as_deref(), character, self.overlay_mode) {
            if let Some(fnt) = &self.main_fnt {
                return glyph.advance * font_size as f32 / fnt.size() as f32;
            }
        }
        let scaled = (&self.font).as_scaled(PxScale::from(TEXT_SCALE));
        let base = hybrid_advance(
            &scaled,
            character,
            self.retail_font.as_deref(),
            self.overlay_mode,
        );
        base * font_size as f32 / 28.0
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_keywait_stops_before_following_line() {
        let playback = MessagePlayback::new("first\\k\\nsecond", false);
        assert_eq!(playback.visible_text, "first");
        assert_eq!(playback.waiting, Some(MessageWait::Keywait));
    }

    #[test]
    fn advance_reveals_text_after_keywait() {
        let mut playback = MessagePlayback::new("first\\k\\nsecond", false);
        assert!(playback.advance());
        assert_eq!(playback.visible_text, "first\nsecond");
        assert_eq!(playback.waiting, Some(MessageWait::End));
    }

    #[test]
    fn normalized_keywait_and_ruby_are_lowered() {
        let playback = MessagePlayback::new("one{keywait}{br}{ruby:漢字|かんじ}", true);
        assert_eq!(playback.visible_text, "one");
        assert_eq!(playback.waiting, Some(MessageWait::Keywait));
    }

    #[test]
    fn fullwidth_ranges_include_kana_and_ideographic_space() {
        assert!(fullwidth('キ'));
        assert!(fullwidth('　'));
        assert!(!fullwidth('A'));
    }

    #[test]
    fn overlay_ascii_uses_unicode_fallback_while_cp932_uses_retail_font() {
        let retail = RetailFont::from_parts(2, vec![0u8; 14_203], None).unwrap();
        assert!(shape_retail(Some(&retail), 'A', false).is_some());
        assert!(shape_retail(Some(&retail), 'A', true).is_none());
        assert!(shape_retail(Some(&retail), 'キ', true).is_some());
        assert!(shape_retail(Some(&retail), 'é', false).is_none());
    }

    #[test]
    fn colored_fill_modulates_toward_table_color() {
        // Single full-coverage fill pixel: white fill converges to white,
        // pure-red fill (table index 6) converges toward red only.
        use crate::message_window::TEXT_COLOR_TABLE;
        let mut fill = vec![0u8; 14_203];
        fill[315 * 2] = 0x11; // lowest nibble nonzero -> one coverage step
        let retail = RetailFont::from_parts(2, fill, None).unwrap();
        let glyph = retail.shape('キ').unwrap();

        let mut white_frame = FrameBuffer::new(8, 12, [0, 0, 0, 255]).unwrap();
        draw_retail_glyph(&mut white_frame, glyph, 4.0, 6.0);
        let mut red_frame = FrameBuffer::new(8, 12, [0, 0, 0, 255]).unwrap();
        draw_retail_glyph_colored(&mut red_frame, glyph, 4.0, 6.0, TEXT_COLOR_TABLE[6]);

        let px = |frame: &FrameBuffer, x: usize, y: usize| {
            let index = (y * frame.width as usize + x) * 4;
            frame.rgba[index..index + 3].to_vec()
        };
        // find the painted pixel in the white frame
        let mut painted = None;
        for y in 0..12usize {
            for x in 0..8usize {
                if px(&white_frame, x, y) != vec![0, 0, 0] {
                    painted = Some((x, y));
                }
            }
        }
        let (x, y) = painted.expect("a fill pixel is painted");
        let white = px(&white_frame, x, y);
        let red = px(&red_frame, x, y);
        assert_eq!(white[0], white[1], "white fill paints equal channels");
        assert_eq!(white[1], white[2]);
        assert!(red[0] > 0, "red channel gains coverage");
        assert_eq!(red[1], 0, "green stays zero for pure red");
        assert_eq!(red[2], 0, "blue stays zero for pure red");
        assert_eq!(red[0], white[0], "red fill coverage matches white in r");
    }

    #[test]
    fn retail_outline_renderer_layers_black_under_fill() {
        let mut fill = vec![0u8; 14_203];
        fill[315 * 2] = 0x21;
        fill[315 * 2 + 1] = 0x43;
        let mut outline = vec![0u8; 57_444];
        outline[..4].copy_from_slice(&1u32.to_le_bytes());
        outline[4 + 315 * 8..4 + 316 * 8].fill(0xff);
        outline[4 + 315 * 8] = 0xf1;
        let retail = RetailFont::from_parts(2, fill, Some(outline)).unwrap();
        let glyph = retail.shape('キ').unwrap();
        let mut frame = FrameBuffer::new(8, 12, [100, 50, 200, 255]).unwrap();
        assert_eq!(draw_retail_glyph(&mut frame, glyph, 4.0, 6.0), 20);
        let pixel = |x: usize, y: usize| {
            let index = (y * frame.width as usize + x) * 4;
            frame.rgba[index..index + 4].to_vec()
        };
        assert_eq!(pixel(2, 5), [100, 50, 200, 255]);
        assert_eq!(pixel(2, 6), [92, 46, 185, 255]);
        assert_eq!(pixel(3, 7), [17, 17, 17, 255]);
        assert_eq!(pixel(4, 7), [34, 34, 34, 255]);
        assert_eq!(pixel(3, 8), [51, 51, 51, 255]);
        assert_eq!(pixel(4, 8), [68, 68, 68, 255]);
        assert_eq!(pixel(5, 8), [0, 0, 0, 255]);
    }
}
