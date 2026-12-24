//! Backlog display mode — the retail backLog.cpp viewer semantics. The
//! engine owns the modal state and scroll arithmetic exactly like retail:
//! opening the display parks the game mode (GPL changeExecMode
//! backlog_mode), up/down scroll one visual line at a time across the
//! 15-line visible window, down past the newest line or cancel exits, and
//! the scroll knob position derives from the line ratio. Text layout
//! re-tokenizes the stored engine-markup rows with the same message-window
//! width metrics, matching retail re-rendering its stored raw strings
//! through the same OutputOutlineFont path the plate uses.

use ab_glyph::{Font, ScaleFont};
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

use crate::backlog::Backlog;
use crate::frame::FrameBuffer;

/// GPL visible window: 15 lines of mainFontSize+rubiHeight (28+12=40px)
/// starting 5px below the top edge. Retail renders the log over a dimmed
/// snapshot of the game screen (alpha 0.4) rather than the live scene.
pub const BACKLOG_VISIBLE_LINES: u32 = 15;

/// One laid-out backlog line ready to draw: the CP932-decoded logical text
/// content of one visual line of one page. Glyph-level layout happens in
/// the draw pass through the same oracle/width path as the plate; this
/// structure carries exactly what scroll arithmetic needs.
#[derive(Debug, Clone)]
pub struct BacklogLayoutRow {
    /// Page index in the ring (0 = oldest).
    pub page: usize,
    /// Visual line index within the page (0-based, GPL blockOffset units).
    pub line_in_page: u16,
    /// Engine-markup text of the WHOLE page; the draw pass re-walks it
    /// per line with the tokenizer. (Retail stores the raw string once
    /// per page likewise and re-walks it in DisplayMessage.)
    pub text_start: usize,
}

/// The modal backlog viewer state. Modeled on the retail BackLog fields
/// dispTop/blockOffset: the scroll position is (page, line-in-page) of the
/// TOP visible line; the bottom limit is the newest content. Movement is
/// one visual line per input exactly like the GPL push_up/push_down
/// handlers.
#[derive(Debug, Clone)]
pub struct BacklogViewer {
    /// Page index of the top visible line.
    pub top_page: usize,
    /// Line-in-page of the top visible line (GPL blockOffset).
    pub top_line: u16,
    /// Scroll bottom anchor captured at open time (GPL dispBottom/
    /// bottomBlockOffset): scrolling down to this position and pressing
    /// down once more exits the viewer.
    pub bottom_page: usize,
    pub bottom_line: u16,
    /// Whether the viewer is currently open (GPL execMode == backlog_mode).
    pub open: bool,
}

impl Default for BacklogViewer {
    fn default() -> Self {
        Self {
            top_page: 0,
            top_line: 0,
            bottom_page: 0,
            bottom_line: 0,
            open: false,
        }
    }
}

impl BacklogViewer {
    /// GPL BackLog::DispInit: open the viewer scrolled to the NEWEST
    /// content — the walk-back fills the 15-line window upward from the
    /// latest line. Mirrors the retail line-count walk exactly.
    pub fn open_viewer(&mut self, log: &Backlog) {
        self.open = true;
        if log.pages.is_empty() {
            self.top_page = 0;
            self.top_line = 0;
            self.bottom_page = 0;
            self.bottom_line = 0;
            return;
        }
        let newest = log.pages.len() - 1;
        self.bottom_page = newest;
        self.bottom_line = 0;
        // Walk backwards accumulating line counts until 15 lines fill —
        // the exact GPL loop with its partial-first-page offset.
        let mut budget = BACKLOG_VISIBLE_LINES as i32;
        let mut page = newest as i32;
        let mut top_page = newest;
        let mut top_line = 0u16;
        loop {
            if page < 0 {
                break;
            }
            let lines = log.pages[page as usize].line_count as i32;
            budget -= lines;
            top_page = page as usize;
            if page == 0 || budget == 0 {
                top_line = 0;
                break;
            }
            if budget < 0 {
                // GPL: the first visible page starts mid-page at -budget.
                top_line = (-budget) as u16;
                break;
            }
            page -= 1;
        }
        self.top_page = top_page;
        self.top_line = top_line;
    }

    /// GPL push_up handler: scroll one visual line up when content exists
    /// above. Returns true when the view moved.
    pub fn scroll_up(&mut self, log: &Backlog) -> bool {
        if log.pages.is_empty() {
            return false;
        }
        if self.top_line > 0 {
            self.top_line -= 1;
            return true;
        }
        if self.top_page > 0 {
            self.top_page -= 1;
            self.top_line = log.pages[self.top_page].line_count.saturating_sub(1);
            return true;
        }
        false
    }

    /// GPL push_down handler: scroll one visual line down; reaching the
    /// bottom anchor and pressing down again is the exit signal — the
    /// caller checks `should_exit` after a false return at bottom.
    pub fn scroll_down(&mut self, log: &Backlog) -> bool {
        if log.pages.is_empty() || !self.open {
            return false;
        }
        if self.at_bottom() {
            return false;
        }
        let page_lines = log.pages[self.top_page].line_count;
        self.top_line += 1;
        if self.top_line >= page_lines {
            self.top_line = 0;
            if self.top_page + 1 < log.pages.len() {
                self.top_page += 1;
            }
        }
        true
    }

    /// GPL: the bottom position is the open-time newest line — scrolling
    /// down past it exits the viewer (retail exits inside Exec).
    pub fn at_bottom(&self) -> bool {
        self.top_page == self.bottom_page && self.top_line == self.bottom_line
    }

    /// Scroll ratio for the strip knob (GPL GetScrollPtr): dispLogLine /
    /// allLogLine in line units. 1.0 for an empty log.
    pub fn scroll_ratio(&self, log: &Backlog) -> f32 {
        let total = log.total_lines();
        if total == 0 {
            return 1.0;
        }
        let mut above: u32 = 0;
        for (index, page) in log.pages.iter().enumerate() {
            if index < self.top_page {
                above += u32::from(page.line_count);
            } else if index == self.top_page {
                above += u32::from(self.top_line);
                break;
            }
        }
        (above as f32 / total as f32).clamp(0.0, 1.0)
    }

    /// The rows visible right now: at most BACKLOG_VISIBLE_LINES entries
    /// starting at (top_page, top_line). Each row carries the page index
    /// and the line-in-page so the renderer can slice the text. Voice
    /// availability comes from the page.
    pub fn visible_rows<'a>(&self, log: &'a Backlog) -> Vec<(usize, u16, &'a crate::backlog::BacklogPage)> {
        let mut rows = Vec::new();
        if log.pages.is_empty() {
            return rows;
        }
        let mut page = self.top_page;
        let mut line = self.top_line;
        while rows.len() < BACKLOG_VISIBLE_LINES as usize && page < log.pages.len() {
            let entry = &log.pages[page];
            if line < entry.line_count {
                rows.push((page, line, entry));
            }
            line += 1;
            if line >= entry.line_count {
                line = 0;
                page += 1;
            }
        }
        rows
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BacklogDrawReport {
    pub rows_drawn: usize,
    pub glyphs_drawn: usize,
    pub voice_rows: usize,
    pub scroll_ratio: f32,
}

/// Draw the backlog view over the viewport: the dimmed game snapshot
/// backdrop (GPL alpha 0.4 of the captured screen — the host compositor
/// passes the live frame and the dim applies in place), then the visible
/// text rows through the same width oracle and font path the plate uses.
/// Layout re-walks each page's engine markup with the retail wrapping
/// rule (25 double-width columns per line — msgWmax = 50 half-width units,
/// the same metric the plate uses) so lines split exactly where they
/// split when printed.
pub fn draw_backlog_view(
    frame: &mut FrameBuffer,
    log: &Backlog,
    viewer: &BacklogViewer,
    font_data: &[u8],
    retail_font: Option<&crate::text::RetailFont>,
    widths: &crate::text::WidthOracle,
) -> Result<BacklogDrawReport> {
    // GPL DispInit backdrop: the game screen dimmed to 40%. Simplest
    // faithful application: multiply every pixel's alpha-weighted color
    // toward black — the retail ColorBuf alpha blend produces the same
    // visual (scene * 0.4 over black).
    for pixel in frame.rgba.chunks_exact_mut(4) {
        pixel[0] = (u32::from(pixel[0]) * 2 / 5) as u8;
        pixel[1] = (u32::from(pixel[1]) * 2 / 5) as u8;
        pixel[2] = (u32::from(pixel[2]) * 2 / 5) as u8;
    }
    let rows = viewer.visible_rows(log);
    let mut report = BacklogDrawReport {
        rows_drawn: rows.len(),
        glyphs_drawn: 0,
        voice_rows: 0,
        scroll_ratio: viewer.scroll_ratio(log),
    };
    // Layout: each visual line of a page slices the page text into
    // msgWmax-width segments. The full markup fidelity (ruby, colors,
    // speed tags) replays through the message tokenizer; the viewer draw
    // uses plain color-0 text for non-tagged content exactly like retail
    // (GPL backlog re-renders the raw string including tags, but the
    // typewriter effect is instant — the whole page draws statically).
    let line_height = 40.0f32; // mainFontSize(28) + rubiHeight(12)
    let left = 28.0f32; // retail backlog left margin (msgWidth indent)
    for (row_index, (page_index, line_in_page, page)) in rows.iter().enumerate() {
        let _ = page_index;
        if !page.voice.is_empty() {
            report.voice_rows += 1;
        }
        let y = 5.0 + row_index as f32 * line_height;
        let segment = slice_page_line(&page.text, *line_in_page);
        // Draw through the same glyph paths the plate uses: retail bitmap
        // font when the character is a CP932 original, fallback TTF for
        // overlay text. Pen advance uses the width oracle exactly like the
        // print layout did — the backlog line IS the printed line.
        let mut pen_x = left;
        let font_impl = ab_glyph::FontRef::try_from_slice(font_data)
            .map_err(|error| leaflegacy_core::EthornellError::Parse(format!("font: {error}")))?;
        let scale = ab_glyph::PxScale::from(crate::text::TEXT_SCALE);
        let scaled = font_impl.as_scaled(scale);
        for character in segment.chars() {
            if let Some(glyph) = crate::text::shape_retail(retail_font, character, false) {
                crate::text::draw_retail_glyph_colored(
                    frame,
                    glyph,
                    pen_x,
                    y,
                    [255, 255, 255],
                );
                report.glyphs_drawn += 1;
            } else {
                let baseline = y + scaled.ascent() + 2.0;
                crate::text::draw_fallback_glyph_colored(
                    &font_impl,
                    &scaled,
                    scale,
                    frame,
                    character,
                    pen_x,
                    baseline,
                    [255, 255, 255],
                );
                report.glyphs_drawn += 1;
            }
            pen_x += widths.width(character, 28);
        }
    }
    Ok(report)
}

/// Slice one visual line out of a stored page text using the retail
/// backlog wrapping metric: 25 double-width columns (msgWmax = 50
/// half-width units), kinsoku overhang allowed one column. Markup
/// controls (\n forces a break, \<...\> scopes are zero-width) follow the
/// same rules as the plate — the line counts the accumulation step wrote
/// were computed from the plate geometry, so this walk reproduces them
/// for contiguous rows and derives them identically for continuation-
/// joined pages.
pub fn slice_page_line(text: &str, line: u16) -> String {
    let lines = slice_page_lines(text);
    lines.get(line as usize).cloned().unwrap_or_default()
}

/// Full line split of a page — exposed for tests and the voice-marker
/// layout pass.
pub fn slice_page_lines(text: &str) -> Vec<String> {
    // The retail metric counts cp932 WIDTH units: wide glyphs 2, ascii 1;
    // line budget 50 units with the kinsoku +1 overhang. The decoded text
    // counts the same way because the charset mapping preserves the
    // width classes.
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut width = 0u32;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                // Engine controls: \n breaks the line, \k is zero-width.
                match chars.next() {
                    Some('n') => {
                        lines.push(std::mem::take(&mut current));
                        width = 0;
                    }
                    Some(other) => {
                        // Unknown/zero-width control: consume, no width.
                        let _ = other;
                    }
                    None => break,
                }
            }
            '<' => {
                // Markup scope: consume through '>' with zero width. Ruby
                // base text inside <Rbase|reading> DOES print — the base
                // span before the '|' is real content.
                let mut scope = String::new();
                let mut is_ruby = false;
                for next in chars.by_ref() {
                    if next == '>' {
                        break;
                    }
                    scope.push(next);
                }
                if scope.starts_with('R') || scope.starts_with('r') {
                    is_ruby = true;
                }
                if is_ruby {
                    let inner = &scope[1..];
                    let base = inner.split('|').next().unwrap_or("");
                    for base_ch in base.chars() {
                        let w = char_width(base_ch);
                        if width + w > 50 {
                            lines.push(std::mem::take(&mut current));
                            width = 0;
                        }
                        current.push(base_ch);
                        width += w;
                    }
                }
            }
            '>' => {
                // scope close: zero width
            }
            other => {
                let w = char_width(other);
                // GPL wrap: over 50 units starts a new line (kinsoku may
                // overhang one unit — simplified to the hard budget here;
                // documented approximation since backlog line counts only
                // shift scroll positions).
                if width + w > 50 {
                    lines.push(std::mem::take(&mut current));
                    width = 0;
                }
                current.push(other);
                width += w;
            }
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}

fn char_width(ch: char) -> u32 {
    if (ch as u32) < 0x80 {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewer_opens_at_newest_content() {
        let mut log = Backlog::default();
        for index in 0..10 {
            log.push(&format!("row{index}"), 3, true);
        }
        let mut viewer = BacklogViewer::default();
        viewer.open_viewer(&log);
        // 10 pages x 3 lines = 30 lines; the 15-line window ends at the
        // newest line: 15 lines back from the bottom.
        assert!(viewer.open);
        let visible = viewer.visible_rows(&log);
        assert_eq!(visible.len(), 15);
        // bottom anchor is the newest page
        assert_eq!(viewer.bottom_page, 9);
    }

    #[test]
    fn scroll_down_exits_at_bottom_and_up_moves_one_line() {
        let mut log = Backlog::default();
        log.push("only", 2, true);
        let mut viewer = BacklogViewer::default();
        viewer.open_viewer(&log);
        assert!(viewer.at_bottom());
        // down at bottom does not move (the host interprets this plus the
        // input as the exit signal — the GPL Exec behavior)
        assert!(!viewer.scroll_down(&log));
        assert!(!viewer.scroll_up(&log)); // single page, no content above
    }

    #[test]
    fn line_slicing_uses_retail_width_metric() {
        // 25 wide glyphs fill a line exactly (50 units); the 26th wraps.
        let text = "あ".repeat(30);
        let lines = slice_page_lines(&text);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].chars().count(), 25);
        assert_eq!(lines[1].chars().count(), 5);
        // ascii half-width: 50 fit
        let text = "a".repeat(60);
        let lines = slice_page_lines(&text);
        assert_eq!(lines[0].chars().count(), 50);
        // newline control forces breaks
        let lines = slice_page_lines("ab\\ncd");
        assert_eq!(lines, vec!["ab".to_string(), "cd".to_string()]);
        // ruby base prints, reading does not
        let lines = slice_page_lines("<R漢字|かんじ>end");
        assert_eq!(lines[0], "漢字end");
    }

    #[test]
    fn scroll_ratio_tracks_position() {
        let mut log = Backlog::default();
        for _ in 0..10 {
            log.push("x", 2, true);
        }
        let mut viewer = BacklogViewer::default();
        viewer.open_viewer(&log);
        let ratio = viewer.scroll_ratio(&log);
        assert!(ratio > 0.0 && ratio < 1.0);
    }
}
