//! The retail system-menu modal screens — the Routes-generation saveWnd/
//! systemWnd surface implemented in-engine exactly like the backlog
//! viewer: pre-rendered bitmap backdrops (the sys010x/sys013x family in
//! GRP.PAK) composited over the dimmed game snapshot, with dynamic text
//! overlays (slot number, 30-byte message preview, save date) drawn
//! through the same font path the plate uses.
//!
//! Geometry provenance: measured off the decoded retail bitmaps
//! (evidence system-screens-0001 sysart PNGs; measurement script notes in
//! docs/system-screens.md §4). The slot grid in sys0102/0103 spans the
//! outer panel x 46..753 with rows split at y 98/180/262/344/426/504 and
//! columns split at x 404 — ten cells per page, two columns of five.
//! PREV/NEXT page buttons sit in the title row at y 64..85, RETURN at the
//! bottom right. The confirmation strips sys0136/0137 are 800x149 dialogs
//! composited vertically centered. Hit rectangles are functional —
//! generous inside the art's visual borders — not pixel-exact border
//! scans; the honest-approximation discipline matches choice_ui's.
//!
//! Modal discipline mirrors the GPL exec-mode design the backlog viewer
//! implements: while the menu is open the game pump is suspended for
//! advance purposes (the host swallows clicks through the modal input
//! contract), cancel unwinds one screen level, and RETURN/EXIT close
//! back to the game.

use leaflegacy_core::Result;
use serde::Serialize;

use crate::assets::{RoutedImage, read_image};
use crate::frame::FrameBuffer;
use crate::resources::LeafResources;

/// The modal screens, in the retail menu's navigation tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum SystemScreen {
    /// The root menu (sys0101): DATA SAVE / DATA LOAD / TEXT OFF /
    /// SIDEBAR OPTION / EXIT MENU.
    Menu,
    /// The save slot grid (sys0102).
    SaveGrid,
    /// The load slot grid (sys0103).
    LoadGrid,
    /// The sidebar-option screen (sys0104): the TYPE A..D rows.
    SidebarOption,
}

/// Slots per grid page — the retail 2x5 layout.
pub const GRID_SLOTS_PER_PAGE: u32 = 10;
/// The grid pages cover retail's 50 numbered slots: 5 pages.
pub const GRID_PAGE_COUNT: u32 = crate::savestate::SAVE_SLOT_COUNT / GRID_SLOTS_PER_PAGE;

/// Grid geometry measured off sys0102/0103 (viewport coordinates).
pub const GRID_LEFT: i32 = 46;
pub const GRID_RIGHT: i32 = 753;
pub const GRID_COL_SPLIT: i32 = 404;
pub const GRID_ROW_TOPS: [i32; 5] = [98, 182, 264, 346, 428];
pub const GRID_ROW_BOTTOMS: [i32; 5] = [180, 262, 344, 426, 504];
/// Text inset inside a cell: the No. black box sits at the left
/// (~x+4..x+47 of the cell), the SENTENCE/DATE content right of the
/// pre-rendered labels. Measured off the 2x-zoomed cell art: the No.
/// content centers in the black box; sentence/date text starts at
/// x+112 and renders at the size-14 UI font metrics.
pub const CELL_NO_X_OFFSET: i32 = 8;
pub const CELL_TEXT_X_OFFSET: i32 = 112;
pub const CELL_SENTENCE_Y_OFFSET: i32 = 10;
pub const CELL_DATE_Y_OFFSET: i32 = 48;
/// UI text renders at the retail size-14 system-font metrics — half the
/// message font. The width oracle scales linearly off the size-28 base.
pub const UI_FONT_SIZE: u32 = 14;

/// Title-row buttons measured off the 2x-zoomed sys0102 title strip:
/// PREV x 497..622, the '/' indicator x 630..662, NEXT x 667..760,
/// all at y 60..85; RETURN bottom-right.
pub const PREV_RECT: [i32; 4] = [497, 60, 125, 26];
pub const NEXT_RECT: [i32; 4] = [667, 60, 93, 26];
pub const RETURN_RECT: [i32; 4] = [650, 512, 100, 22];

/// Root-menu buttons (sys0101 top strip, y 36..56; five buttons measured
/// off the art's evenly spaced layout).
pub const MENU_BUTTON_Y: i32 = 36;
pub const MENU_BUTTON_HEIGHT: i32 = 21;
pub const MENU_BUTTONS: [(&str, i32, i32); 5] = [
    ("data-save", 20, 170),
    ("data-load", 175, 325),
    ("text-off", 330, 480),
    ("sidebar-option", 485, 630),
    ("exit-menu", 635, 785),
];

/// Sidebar-option rows (sys0104): four TYPE rows measured off the art.
pub const SIDEBAR_ROWS: [[i32; 4]; 4] = [
    [124, 150, 676, 220],
    [124, 232, 676, 300],
    [124, 304, 676, 372],
    [124, 376, 676, 448],
];
pub const SIDEBAR_RETURN_RECT: [i32; 4] = [560, 452, 110, 24];

/// The confirmation dialog strip: sys0136 (overwrite-save) / sys0137
/// (load) are 800x149, composited vertically centered at y=225; the
/// yes/no buttons measured off the 2x-zoomed strip art: yes x 260..387
/// y 92..132 in strip-local coordinates, no x 404..531 same rows.
pub const CONFIRM_Y: i32 = 225;
pub const CONFIRM_YES_RECT: [i32; 4] = [260, 225 + 92, 127, 40];
pub const CONFIRM_NO_RECT: [i32; 4] = [404, 225 + 92, 127, 40];

/// What the player is confirming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ConfirmKind {
    /// Overwriting an occupied save slot.
    OverwriteSave,
    /// Loading a slot (abandoning the current position).
    Load,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemMenuState {
    /// The screen currently displayed; None when the modal is closed.
    pub screen: Option<SystemScreen>,
    /// Active grid page 0..GRID_PAGE_COUNT.
    pub page: u32,
    /// Pending confirmation: which kind plus which slot.
    pub confirm: Option<(ConfirmKind, u32)>,
    /// Host-driven hover slot for highlight rendering.
    pub hover_slot: Option<u32>,
    /// Sidebar visibility type 0..=3 (A..D); persisted host-side as a
    /// config value. The engine tracks the selection because the screen
    /// renders the selection state.
    pub sidebar_type: u32,
}

impl Default for SystemMenuState {
    fn default() -> Self {
        Self {
            screen: None,
            page: 0,
            confirm: None,
            hover_slot: None,
            sidebar_type: 0,
        }
    }
}

impl SystemMenuState {
    pub fn open(&mut self) {
        self.screen = Some(SystemScreen::Menu);
        self.confirm = None;
        self.page = 0;
    }

    pub fn close(&mut self) {
        self.screen = None;
        self.confirm = None;
    }

    pub fn is_open(&self) -> bool {
        self.screen.is_some()
    }

    /// Cancel unwinds one level: confirm dialog -> grid, grid/option ->
    /// root menu, root menu -> closed. Returns true when the state changed.
    pub fn cancel(&mut self) -> bool {
        if self.confirm.take().is_some() {
            return true;
        }
        match self.screen {
            Some(SystemScreen::Menu) => {
                self.screen = None;
                true
            }
            Some(SystemScreen::SaveGrid) | Some(SystemScreen::LoadGrid) | Some(SystemScreen::SidebarOption) => {
                self.screen = Some(SystemScreen::Menu);
                true
            }
            None => false,
        }
    }

    /// The grid cell rectangle for page-local index 0..10, in viewport
    /// coordinates [x, y, w, h].
    pub fn cell_rect(index: u32) -> [i32; 4] {
        let col = (index % 2) as i32;
        let row = (index / 2) as i32;
        let x = if col == 0 { GRID_LEFT } else { GRID_COL_SPLIT + 2 };
        let right = if col == 0 { GRID_COL_SPLIT - 2 } else { GRID_RIGHT };
        let y = GRID_ROW_TOPS[row as usize];
        let bottom = GRID_ROW_BOTTOMS[row as usize];
        [x + 2, y + 2, right - x - 4, bottom - y - 4]
    }

    /// Hit-test the grid: returns the absolute slot number (1-based,
    /// retail numbering) for a pointer position, or None.
    pub fn hit_test_grid(&self, x: i32, y: i32) -> Option<u32> {
        for local in 0..GRID_SLOTS_PER_PAGE {
            let [cx, cy, cw, ch] = Self::cell_rect(local);
            if x >= cx && x < cx + cw && y >= cy && y < cy + ch {
                return Some(self.page * GRID_SLOTS_PER_PAGE + local + 1);
            }
        }
        None
    }
}

fn hit(rect: [i32; 4], x: i32, y: i32) -> bool {
    x >= rect[0] && x < rect[0] + rect[2] && y >= rect[1] && y < rect[1] + rect[3]
}

/// Public hit-test for the session's input routing (the private `hit`
/// serves the module's own tests; the session's modal input handler is
/// the other consumer).
pub fn hit_test_pub(rect: [i32; 4], x: i32, y: i32) -> bool {
    hit(rect, x, y)
}

/// Input the host feeds into the modal for one frame. Pointer positions
/// are engine-viewport coordinates, mirroring the choice hit-test path.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemMenuInput {
    pub cancel_edge: bool,
    pub pointer: Option<(i32, i32)>,
    pub pointer_click_edge: bool,
    /// Keyboard accept on the hovered/selected item — keyboard navigation
    /// parity with the choice UI is future polish; the retail screens are
    /// pointer-first.
    pub accept_edge: bool,
}

/// What the engine asks the session to do as a result of menu input.
/// The session match-executes these because they touch savestate and
/// window state the menu module does not own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemMenuAction {
    None,
    /// Save the current state into this slot (confirmed).
    SaveToSlot(u32),
    /// Load this slot (confirmed).
    LoadSlot(u32),
    /// Toggle the message window hidden state (TEXT OFF is momentary in
    /// retail: hides the window while the screen closes).
    TextOff,
}

pub struct SystemMenuImages {
    pub menu_backdrop: RoutedImage,
    pub save_backdrop: RoutedImage,
    pub load_backdrop: RoutedImage,
    pub sidebar_backdrop: RoutedImage,
    pub confirm_save_strip: RoutedImage,
    pub confirm_load_strip: RoutedImage,
}

impl SystemMenuImages {
    /// Load the sys010x/sys013x family. Every part is optional-degrading
    /// exactly like SystemImages: a generation without this art family
    /// (Kusari's GPARTS generation) degrades to absent-member blanks and
    /// `present()` reports false — the host can still operate the modal
    /// logically, and evidence honestly reports the chromeless state.
    pub fn load(resources: &mut LeafResources) -> Self {
        let mut part = |member: &str| {
            read_image(resources, "GRP.PAK", member).unwrap_or_else(|_| blank_part())
        };
        Self {
            menu_backdrop: part("sys0101.bmp"),
            save_backdrop: part("sys0102.bmp"),
            load_backdrop: part("sys0103.bmp"),
            sidebar_backdrop: part("sys0104.bmp"),
            confirm_save_strip: part("sys0136.bmp"),
            confirm_load_strip: part("sys0137.bmp"),
        }
    }

    pub fn present(&self) -> bool {
        !self.menu_backdrop.member_name.is_empty()
    }
}

fn blank_part() -> RoutedImage {
    RoutedImage {
        archive_name: String::new(),
        member_name: String::new(),
        image: leaflegacy_formats::LeafBmpImage {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 0],
            bits_per_pixel: 32,
            bottom_up: false,
            position: None,
            backing_size: None,
            alpha_plane: false,
        },
    }
}

fn draw_image_whole(frame: &mut FrameBuffer, image: &RoutedImage, dest_x: i32, dest_y: i32) {
    for y in 0..image.image.height as i32 {
        for x in 0..image.image.width as i32 {
            if let Some(pixel) = image.image.pixel(x as u32, y as u32) {
                if pixel[3] == 0 {
                    continue;
                }
                frame.blend_pixel(dest_x + x, dest_y + y, pixel);
            }
        }
    }
}

/// One grid cell's dynamic content, supplied by the session (which owns
/// the save-directory probing).
#[derive(Debug, Clone)]
pub struct SlotCellContent {
    pub slot: u32,
    /// None for an empty slot: only the art's pre-rendered labels draw.
    pub preview: Option<String>,
    pub date_text: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemMenuDrawReport {
    pub screen: Option<SystemScreen>,
    pub cells_drawn: u32,
    pub glyphs_drawn: u32,
    pub confirm_active: bool,
    pub chromeless: bool,
}

/// Composite the active system-menu screen over the frame. The caller
/// passes the game frame already composited for this frame; the menu
/// dims it exactly like the backlog's GPL alpha-0.4 discipline, then
/// draws the backdrop and the dynamic content.
pub fn draw_system_menu(
    frame: &mut FrameBuffer,
    state: &SystemMenuState,
    images: &SystemMenuImages,
    cells: &[SlotCellContent],
    font_data: &[u8],
    retail_font: Option<&crate::text::RetailFont>,
    widths: &crate::text::WidthOracle,
) -> Result<SystemMenuDrawReport> {
    let mut report = SystemMenuDrawReport {
        screen: state.screen,
        cells_drawn: 0,
        glyphs_drawn: 0,
        confirm_active: state.confirm.is_some(),
        chromeless: !images.present(),
    };
    let Some(screen) = state.screen else {
        return Ok(report);
    };
    // Dim the game snapshot — the same 2/5 multiply the backlog applies.
    for pixel in frame.rgba.chunks_exact_mut(4) {
        pixel[0] = (u32::from(pixel[0]) * 2 / 5) as u8;
        pixel[1] = (u32::from(pixel[1]) * 2 / 5) as u8;
        pixel[2] = (u32::from(pixel[2]) * 2 / 5) as u8;
    }
    let backdrop = match screen {
        SystemScreen::Menu => &images.menu_backdrop,
        SystemScreen::SaveGrid => &images.save_backdrop,
        SystemScreen::LoadGrid => &images.load_backdrop,
        SystemScreen::SidebarOption => &images.sidebar_backdrop,
    };
    draw_image_whole(frame, backdrop, 0, 0);

    // Dynamic text overlays. Grid screens draw the per-cell content at
    // the retail UI font size (the size-14 system font per the reversing
    // record — half the message font; the width oracle scales linearly).
    if matches!(screen, SystemScreen::SaveGrid | SystemScreen::LoadGrid) {
        use ab_glyph::{Font, ScaleFont};
        let font_impl = ab_glyph::FontRef::try_from_slice(font_data)
            .map_err(|error| leaflegacy_core::EthornellError::Parse(format!("font: {error}")))?;
        let scale = ab_glyph::PxScale::from(crate::text::TEXT_SCALE * UI_FONT_SIZE as f32 / 28.0);
        let scaled = font_impl.as_scaled(scale);
        // Pen advance measured through the SAME fallback font the glyphs
        // draw with — the width oracle's retail-first metrics mismatch
        // the fallback glyph shapes (digits overlapped measurably in the
        // first validation pass). The oracle remains the plate's
        // authority; menu UI text is fallback-rendered by design (see
        // draw_one_glyph's note), so it is fallback-measured.
        let _ = widths;
        let advance = |scaled: &ab_glyph::PxScaleFont<&ab_glyph::FontRef>, character: char| {
            scaled.h_advance(scaled.glyph_id(character))
        };
        for content in cells {
            let local = (content.slot - 1) % GRID_SLOTS_PER_PAGE;
            let [cx, cy, _, _] = SystemMenuState::cell_rect(local);
            let ink = [230, 230, 240];
            // Slot number inside the No. black box, BELOW the art's
            // pre-rendered "No." label (the label occupies the box's top
            // ~20px; the digits center under it).
            let number = format!("{:02}", content.slot);
            let mut pen_x = (cx + CELL_NO_X_OFFSET) as f32;
            let number_y = (cy + 34) as f32;
            for character in number.chars() {
                report.glyphs_drawn += draw_one_glyph(
                    frame, &font_impl, &scaled, scale, retail_font, character, pen_x, number_y, ink,
                );
                pen_x += advance(&scaled, character);
            }
            if let Some(preview) = &content.preview {
                let mut pen_x = (cx + CELL_TEXT_X_OFFSET) as f32;
                let y = (cy + CELL_SENTENCE_Y_OFFSET) as f32;
                // The cell preview clips at the retail 30-byte surface;
                // the width walk stops at the cell's right edge.
                let right = (cx + CELL_TEXT_X_OFFSET + 230) as f32;
                for character in preview.chars() {
                    if pen_x + advance(&scaled, character) > right {
                        break;
                    }
                    report.glyphs_drawn += draw_one_glyph(
                        frame, &font_impl, &scaled, scale, retail_font, character, pen_x, y, ink,
                    );
                    pen_x += advance(&scaled, character);
                }
            }
            if let Some(date) = &content.date_text {
                let mut pen_x = (cx + CELL_TEXT_X_OFFSET) as f32;
                let y = (cy + CELL_DATE_Y_OFFSET) as f32;
                for character in date.chars() {
                    report.glyphs_drawn += draw_one_glyph(
                        frame, &font_impl, &scaled, scale, retail_font, character, pen_x, y, ink,
                    );
                    pen_x += advance(&scaled, character);
                }
            }
            report.cells_drawn += 1;
        }
        // Page indicator: page+1 / GRID_PAGE_COUNT in the black box
        // between PREV and NEXT (measured x 630..662, content centered
        // around the art's pre-rendered separator).
        let label = format!("{}/{}", state.page + 1, GRID_PAGE_COUNT);
        let mut pen_x = 632.0f32;
        let y = 62.0f32;
        for character in label.chars() {
            report.glyphs_drawn += draw_one_glyph(
                frame, &font_impl, &scaled, scale, retail_font, character, pen_x, y, [230, 230, 240],
            );
            pen_x += advance(&scaled, character);
        }
    }

    // The confirm strip draws over everything, vertically centered.
    if let Some((kind, _slot)) = state.confirm {
        let strip = match kind {
            ConfirmKind::OverwriteSave => &images.confirm_save_strip,
            ConfirmKind::Load => &images.confirm_load_strip,
        };
        draw_image_whole(frame, strip, 0, CONFIRM_Y);
    }
    Ok(report)
}

fn draw_one_glyph(
    frame: &mut FrameBuffer,
    font_impl: &ab_glyph::FontRef,
    scaled: &ab_glyph::PxScaleFont<&ab_glyph::FontRef>,
    scale: ab_glyph::PxScale,
    retail_font: Option<&crate::text::RetailFont>,
    character: char,
    pen_x: f32,
    y: f32,
    ink: [u8; 3],
) -> u32 {
    use ab_glyph::ScaleFont;
    // The retail UI renders through the size-14 system bitmap font; this
    // implementation's retail-font surface is the size-28 message font,
    // so UI text deliberately uses the fallback TTF at the scaled size
    // rather than oversized size-28 bitmap glyphs. The font14 UI-font
    // lane is a documented follow-up (the ruby-font loader already
    // decodes font14 — wiring it here is plumbing, not reversing).
    let _ = retail_font;
    let baseline = y + scaled.ascent() + 2.0;
    crate::text::draw_fallback_glyph_colored(
        font_impl, scaled, scale, frame, character, pen_x, baseline, ink,
    );
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_unwinds_one_level_at_a_time() {
        let mut state = SystemMenuState::default();
        assert!(!state.cancel());
        state.open();
        assert_eq!(state.screen, Some(SystemScreen::Menu));
        state.screen = Some(SystemScreen::SaveGrid);
        assert!(state.cancel());
        assert_eq!(state.screen, Some(SystemScreen::Menu));
        assert!(state.cancel());
        assert_eq!(state.screen, None);
    }

    #[test]
    fn confirm_dialog_cancels_before_the_screen() {
        let mut state = SystemMenuState::default();
        state.open();
        state.screen = Some(SystemScreen::SaveGrid);
        state.confirm = Some((ConfirmKind::OverwriteSave, 3));
        assert!(state.cancel());
        assert_eq!(state.screen, Some(SystemScreen::SaveGrid));
        assert!(state.confirm.is_none());
    }

    #[test]
    fn grid_hit_test_maps_cells_to_absolute_slots() {
        let mut state = SystemMenuState::default();
        state.page = 0;
        // top-left cell center
        let [x, y, w, h] = SystemMenuState::cell_rect(0);
        assert_eq!(state.hit_test_grid(x + w / 2, y + h / 2), Some(1));
        // second column first row -> slot 2
        let [x, y, w, h] = SystemMenuState::cell_rect(1);
        assert_eq!(state.hit_test_grid(x + w / 2, y + h / 2), Some(2));
        // row 5 left -> slot 9; page 2 -> slot 29
        let [x, y, w, h] = SystemMenuState::cell_rect(8);
        assert_eq!(state.hit_test_grid(x + w / 2, y + h / 2), Some(9));
        state.page = 2;
        assert_eq!(state.hit_test_grid(x + w / 2, y + h / 2), Some(29));
        // outside the grid
        assert_eq!(state.hit_test_grid(5, 5), None);
    }

    #[test]
    fn pages_cover_the_50_slots() {
        assert_eq!(GRID_PAGE_COUNT, 5);
        assert_eq!(GRID_PAGE_COUNT * GRID_SLOTS_PER_PAGE, crate::savestate::SAVE_SLOT_COUNT);
    }

    #[test]
    fn hit_rect_helper() {
        assert!(hit(RETURN_RECT, 700, 520));
        assert!(!hit(RETURN_RECT, 100, 520));
    }
}
