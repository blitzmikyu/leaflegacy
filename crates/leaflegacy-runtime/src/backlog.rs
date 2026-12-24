//! Retail text-history accumulation — the clean-room mirror of the GPL
//! backLog.cpp ring buffer. The backing store is retail-exact: 100 pages in
//! insertion order with line counts, continuation joining (bPage != 2 rows
//! append to the open page rather than starting a new one), trailing `\n`
//! trimming, and the voice stem attached to the open page by the voice
//! opcode. Display layout and scrolling are host surface; the engine owns
//! exactly what retail owns — the log itself.

use serde::{Deserialize, Serialize};

/// GPL LOG_SIZE is a byte budget for the raw CP932 work area; the host
/// engine stores Unicode rows instead, and the 100-page ring — the only
/// player-visible bound — is the semantic constant. Retail rows cap at a
/// page of three 25-character lines plus continuation; the byte budget is
/// what enforces it there, and the ring wrap is what enforces it here.
pub const BACKLOG_PAGE_COUNT: usize = 100;

/// One backlog page: a completed or still-open message unit. The text is
/// the engine-markup string exactly as the script emitted it (overlay-
/// resolved when a translation pack is active, matching the plate), so the
// backlog display path can re-tokenize it with the same markup machinery
/// the message window uses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BacklogPage {
    /// Message text in engine markup form (the same string the print job
    /// consumed; retail stores the raw CP932 bytes likewise).
    pub text: String,
    /// Display lines the message occupied when printed (GPL logLine[]).
    /// Retail counts these in msgWnd's logMsgLine during printing; this
    /// implementation derives them from the committed plate geometry at
    /// finish time (see the session integration note in the patch header —
    /// the count drives only scroll arithmetic, never rendering).
    pub line_count: u16,
    /// Voice stem attached by the voice opcode (GPL logVoice[]), empty when
    /// the message has no voice. Retail enables click-to-replay in the
    /// backlog UI through this field.
    pub voice: String,
    /// GPL bMsgContinue chain state: true while more message rows will
    /// append to this page (bPage != 2 at the last append).
    pub open: bool,
}

/// Retail 100-page circular backlog. Insertion-order pages with a moving
/// bottom cursor; when the ring wraps, the oldest page drops — exactly the
/// GPL logTop/logBottom chase. The continuation model matches
/// BackLog::SetBackLog: rows whose page parameter is not 2 strcat onto the
/// open page, and the page closes when a row arrives with bPage == 2.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backlog {
    /// Pages oldest-first; at most BACKLOG_PAGE_COUNT entries. (Retail
    /// stores the ring in fixed arrays with modular cursors; the VecDeque
    /// shape is the same information without index arithmetic.)
    pub pages: std::collections::VecDeque<BacklogPage>,
}

impl Default for Backlog {
    fn default() -> Self {
        Self {
            pages: std::collections::VecDeque::new(),
        }
    }
}

impl Backlog {
    /// GPL BackLog::Init — full clear. Retail runs it on title return, on
    /// load, and after capturing the back-select snapshot.
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// GPL BackLog::SetBackLog(msg, line, bPage). `text` is the message in
    /// engine markup; `line_count` the lines it printed across; `page_end`
    /// is the script row's bPage == 2 (end-of-message) flag. Mirrors retail
    /// exactly:
    /// - a trailing `\n` (the two markup bytes) trims and decrements the
    ///   line count by one;
    /// - bPage != 2 rows strcat onto the open page and add line-1 lines;
    /// - the ring drops the oldest page once 100 pages exist.
    pub fn push(&mut self, text: &str, line_count: u16, page_end: bool) {
        let mut text = text.to_string();
        let mut lines = line_count;
        if text.len() >= 2 && text.ends_with("\\n") {
            // GPL trims the trailing newline control and counts one less
            // line. (Retail checks the raw bytes \\ + n; the engine markup
            // carries the identical two ASCII bytes.)
            text.truncate(text.len() - 2);
            lines = lines.saturating_sub(1);
        }
        let continuing = self.pages.back().map(|page| page.open).unwrap_or(false);
        if continuing {
            let page = self.pages.back_mut().expect("checked non-empty");
            page.text.push_str(&text);
            // GPL: continuation rows add (line - 1) lines to the open page.
            page.line_count = page.line_count.saturating_add(lines.saturating_sub(1));
            page.open = !page_end;
        } else {
            if self.pages.len() >= BACKLOG_PAGE_COUNT {
                self.pages.pop_front();
            }
            self.pages.push_back(BacklogPage {
                text,
                line_count: lines.max(1),
                voice: String::new(),
                open: !page_end,
            });
        }
    }

    /// GPL BackLog::SetVoice — attach the voice stem to the OPEN page (the
    /// same entry retail indexes with logBottom). No-op when the log is
    /// empty, matching retail writing into an untouched entry.
    pub fn attach_voice(&mut self, voice: &str) {
        if let Some(page) = self.pages.back_mut() {
            page.voice = voice.to_string();
        }
    }

    /// Total display lines across all retained pages — the scroll-length
    /// input of the retail scrollbar (GPL allLogLine).
    pub fn total_lines(&self) -> u32 {
        self.pages
            .iter()
            .map(|page| u32::from(page.line_count))
            .sum()
    }

    /// Newest-first page view for host display: each row carries the page
    /// index (0 = newest), the page text, line count, and voice stem.
    pub fn newest_first(&self) -> Vec<(usize, &BacklogPage)> {
        self.pages
            .iter()
            .enumerate()
            .rev()
            .map(|(index, page)| (self.pages.len() - 1 - index, page))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuation_rows_join_pages_exactly_like_retail() {
        let mut log = Backlog::default();
        // bPage != 2 opens and continues; bPage == 2 closes.
        log.push("first", 1, false);
        log.push("second", 2, false);
        log.push("third", 1, true);
        assert_eq!(log.pages.len(), 1);
        let page = &log.pages[0];
        assert_eq!(page.text, "firstsecondthird");
        // 1 + (2-1) + (1-1) = 2 lines per the GPL accumulation.
        assert_eq!(page.line_count, 2);
        assert!(!page.open);
        // A closed page starts the next row fresh.
        log.push("next", 1, true);
        assert_eq!(log.pages.len(), 2);
    }

    #[test]
    fn trailing_newline_trims_and_counts_down() {
        let mut log = Backlog::default();
        log.push("line\\n", 2, true);
        assert_eq!(log.pages[0].text, "line");
        assert_eq!(log.pages[0].line_count, 1);
    }

    #[test]
    fn ring_drops_oldest_past_100_pages() {
        let mut log = Backlog::default();
        for index in 0..105 {
            log.push(&format!("row{index}"), 1, true);
        }
        assert_eq!(log.pages.len(), BACKLOG_PAGE_COUNT);
        assert_eq!(log.pages[0].text, "row5");
        assert_eq!(log.pages[99].text, "row104");
    }

    #[test]
    fn voice_attaches_to_open_page() {
        let mut log = Backlog::default();
        log.push("spoken", 1, true);
        log.attach_voice("010001");
        assert_eq!(log.pages[0].voice, "010001");
        // empty log: no-op rather than panic
        let mut empty = Backlog::default();
        empty.attach_voice("x");
        assert!(empty.pages.is_empty());
    }

    #[test]
    fn total_lines_sums_rows() {
        let mut log = Backlog::default();
        log.push("a", 2, true);
        log.push("b", 3, true);
        assert_eq!(log.total_lines(), 5);
    }
}
