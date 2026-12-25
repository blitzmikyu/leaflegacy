//! Kusari-generation system screens — the LAC generation's save/load
//! data window plus the OPTION config screen, implemented against the
//! GPL 鎖 mirror semantics (saveWnd.cpp / systemWnd.cpp) with art
//! composited per-part out of GPARTS.PAK.
//!
//! **Architecture divergence from Routes** (the generation-neutral modal
//! machine's second binding): the LAC generation has NO unified root
//! system menu. Retail save/load are direct exec modes entered from the
//! in-window msgBtn chrome or the native menu bar (msgWnd.cpp
//! CheckButton / system.cpp ID_SAVEEXEC/ID_LOADEXEC); the OPTION screen
//! is a third independent exec mode. There is no sys0101-style root
//! screen at all — host `menu_edge` in this generation opens the LOAD
//! grid exactly like retail's right-click-adjacent affordances, and the
//! save grid is reachable through the msgBtn surface or host binding.
//! This is honestly different from the Routes modal tree, so the state
//! machine here is generation-specific while the modal discipline
//! (suspend-while-open, cancel unwinds, confirm strips) reuses the
//! machine's shape.
//!
//! **Layout provenance** — every constant below is GPL saveWnd.cpp /
//! systemWnd.cpp source-measured (the constructor/selectExec/Blt code
//! paths cite exact expressions), cross-checked against the decoded
//! part PNG dimensions:
//!
//! Save/load data window (GPL SaveWnd):
//! - backdrop: savebg/loadbg 800×600 fullscreen (mode-selected), the
//!   DATA SAVE / DATA LOAD vertical title strip baked in at x≈713;
//! - five slot rows, ONE column — not the Routes 2×5 grid. Row stride
//!   100px starting y=18, panel art database00 (empty) / database01
//!   (occupied) / database02 (cursor flash) 686×96 at x=20;
//! - the grid pages by FIVES through a 10-page shortcut row: pageBtn[0..10]
//!   40×40 cells at x=286+j*42 y=528, plus prev/next arrows btn[0]/btn[1]
//!   at x=22/190 y=528 — 50 slots total exactly like Routes;
//! - cell content composited into the shared infoWnd surface then blitted
//!   at (20,18): thumbnail 120×90 at cell+(44,3), slot-number digits from
//!   the saveFont sheet (8px digit cells, tens at cell+(20,28), ones at
//!   cell+(28,28)), message preview at cell+(179,17), chapter at
//!   cell+(179,57), timestamp digit-sheet ink at cell+(438,57);
//! - RETURN button retBtn at (709,565) 86×25, state rows of returnBtn;
//! - confirm flow: clicking an occupied slot (or any slot in save mode)
//!   raises the yes/no strip IN-PLACE at the row — yesnoBtn cells at
//!   x=20+289/20+385, y=18+128+100*row, sourced from saveYesNo; the
//!   confirm text strip (saveConfirm rows: overwrite prompt 0..40,
//!   written notice 40..80, load prompt 80..120, loaded notice 120..160)
//!   composites at x=20+115, y=18+86+100*row. Empty-slot saves write
//!   immediately with no confirm, exactly like Routes;
//! - the SAVENEW flash marker composited at cell+(24,46) over the
//!   newest slot (alpha pulse unmodeled — resting composite only).
//!
//! OPTION screen (GPL OptionMode): optionbg backdrop + optionbase plate
//! 686×554 at (20,9); five meter rows (text speed / auto speed at y
//! 141/173, bgm/voice/se volume at y 273/305/337, all x=326 width 260);
//! 16 checkboxes at the GPL checkBtnOffset positions; screen windowed/
//! fullscreen radio at (276/460,38) — meaningful in retail, cosmetic in
//! a hosted runtime (state-only); voice-set radio row at (276,382)
//! stride 92; the voice-character plate grid (optionchr) at (122,417)
//! stride 128×24; INIT button (19,567) raising the saveYesNo init
//! confirm; RETURN retBtn same position as the data window.
//!
//! Input semantics: GPL CheckState — hit tests are pointer-in-rect plus
//! click edge; keyboard navigation exists in retail (push_up/down/left/
//! right) but the lane is pointer-first like the Routes lanes.
//!
//! Fade animations (500ms in/out alpha ramps, the confirm-strip slide)
//! are retail polish outside the validated behavior: state selection and
//! compositing content are the implemented contract, documented in the
//! lane evidence.

use leaflegacy_core::Result;
use serde::Serialize;

use crate::assets::{RoutedImage, read_image};
use crate::frame::FrameBuffer;
use crate::resources::LeafResources;

/// Slots per data-window page — the GPL single-column 5-row layout.
pub const KUSARI_SLOTS_PER_PAGE: u32 = 5;
/// 50 slots across 10 pages, exactly the GPL useTable[50] / pageBtn[10].
pub const KUSARI_PAGE_COUNT: u32 = 10;

// ---- data-window geometry (GPL saveWnd.cpp constructor/Blt) ----
/// Row stride and origin: panels at (20, 18+100*i), panel height 96.
pub const KUSARI_GRID_LEFT: i32 = 20;
pub const KUSARI_GRID_TOP: i32 = 18;
pub const KUSARI_ROW_STRIDE: i32 = 100;
pub const KUSARI_ROW_WIDTH: i32 = 686;
pub const KUSARI_ROW_HEIGHT: i32 = 96;
/// Hit rectangle per GPL selectExec: x 20..706, y 18+100i .. +96.
pub const KUSARI_HIT_RIGHT: i32 = 706;

/// Prev/next arrow buttons: btn[0] at (22,528), btn[1] at (190,528),
/// 40×40 cells sourced from SavePageBtn.
pub const KUSARI_PREV_RECT: [i32; 4] = [22, 528, 40, 40];
pub const KUSARI_NEXT_RECT: [i32; 4] = [190, 528, 40, 40];
/// Page shortcut row: pageBtn[j] at x=286+j*42 y=528, 40×40.
pub const KUSARI_PAGE_SHORTCUT_Y: i32 = 528;
pub const KUSARI_PAGE_SHORTCUT_X0: i32 = 286;
pub const KUSARI_PAGE_SHORTCUT_STRIDE: i32 = 42;
pub const KUSARI_PAGE_SHORTCUT_SIZE: i32 = 40;
/// RETURN button shared across screens: (709,565) 86×25.
pub const KUSARI_RETURN_RECT: [i32; 4] = [709, 565, 86, 25];

/// Confirm yes/no cells in viewport coordinates for a given row:
/// yes at (20+289, 18+128+100*row), no at (20+385, same), 86×25 each.
pub fn kusari_confirm_rects(row: u32) -> ([i32; 4], [i32; 4]) {
    let y = 18 + 128 + 100 * row as i32;
    ([20 + 289, y, 86, 25], [20 + 385, y, 86, 25])
}
/// The confirm text strip position for a row: (20+115, 18+86+100*row).
pub fn kusari_confirm_strip_origin(row: u32) -> (i32, i32) {
    (20 + 115, 18 + 86 + 100 * row as i32)
}

// ---- OPTION screen geometry (GPL systemWnd.cpp OptionMode) ----
/// Meter rows: x 326 width 260 height 16; text/auto at y 141/173,
/// bgm/voice/se at y 273/305/337.
pub const OPTION_METERS: [(&str, i32, i32); 5] = [
    ("msg-speed", 326, 141),
    ("auto-speed", 326, 173),
    ("bgm-volume", 326, 273),
    ("voice-volume", 326, 305),
    ("se-volume", 326, 337),
];
pub const OPTION_METER_WIDTH: i32 = 260;
pub const OPTION_METER_HEIGHT: i32 = 16;
/// The 16 checkbox positions, GPL checkBtnOffset[16] verbatim.
pub const OPTION_CHECK_POSITIONS: [(i32, i32); 16] = [
    (138, 69), (138, 93), (138, 200), (138, 224),
    (100, 419), (240, 419), (370, 419), (510, 419),
    (100, 443), (240, 443),
    (100, 467), (240, 467), (370, 467), (510, 467),
    (138, 503), (138, 527),
];
pub const OPTION_CHECK_SIZE: i32 = 20;
/// Screen-mode radio pair (windowed/fullscreen) at (276/460, 38), 182×20.
pub const OPTION_SCREEN_RECTS: [[i32; 4]; 2] = [
    [276, 38, 182, 20],
    [276 + 184, 38, 182, 20],
];
/// Voice-set radio row: four buttons at x 276+92*j y 382, 90×20.
pub const OPTION_VOICESET_Y: i32 = 382;
pub const OPTION_VOICESET_X0: i32 = 276;
pub const OPTION_VOICESET_STRIDE: i32 = 92;
pub const OPTION_VOICESET_W: i32 = 90;
pub const OPTION_VOICESET_H: i32 = 20;
/// INIT button at (19,567) 132×25.
pub const OPTION_INIT_RECT: [i32; 4] = [19, 567, 132, 25];
/// Init-confirm yes/no: yes (490,562), no (586,562), 86×25.
pub const OPTION_INIT_YES_RECT: [i32; 4] = [490, 562, 86, 25];
pub const OPTION_INIT_NO_RECT: [i32; 4] = [586, 562, 86, 25];

/// Which modal surface is open in the Kusari generation. No root menu
/// exists in this generation — the screens are direct entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum KusariScreen {
    SaveGrid,
    LoadGrid,
    Option,
}

/// What a confirm strip is asking about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum KusariConfirmKind {
    OverwriteSave,
    Load,
    /// The OPTION screen's INIT confirmation (restore defaults).
    OptionInit,
}

#[derive(Debug, Clone, Serialize)]
pub struct KusariMenuState {
    pub screen: Option<KusariScreen>,
    /// Data-window page offset in GPL units: 0..45 in strides of 5
    /// (the absolute slot index of the first visible row minus one).
    pub offset: u32,
    /// Pending confirm: kind plus the absolute 1-based slot (save/load)
    /// or 0 for the option-init confirm.
    pub confirm: Option<(KusariConfirmKind, u32)>,
    /// Hovered row 0..5 on the data window (cursor-flash panel).
    pub hover_row: Option<u32>,
    /// Engine config state the OPTION screen edits. These mirror the
    /// sysInf fields retail exposes; the lane implements them as state
    /// because most behavioral consumption (text speed cadence, skip
    /// gates, volume levels) already exists engine-internally and the
    /// wiring is the follow-up documented in the lane evidence.
    pub config: KusariConfig,
}

/// The OPTION screen's editable state, mirroring GPL sysInf fields.
/// Defaults are the retail INIT values (OptionMode state-4 reset).
#[derive(Debug, Clone, Serialize)]
pub struct KusariConfig {
    /// Text speed meter 0..10 (retail default 5).
    pub msg_speed: u32,
    /// Auto-read speed meter 0..10 (default 5).
    pub auto_speed: u32,
    /// BGM/voice/SE volume meters 0..10 (defaults 7/8/8).
    pub bgm_volume: u32,
    pub voice_volume: u32,
    pub se_volume: u32,
    /// Checkbox row 0: bBackStop — backlog stop behavior (default off).
    pub back_stop: bool,
    /// Checkbox row 1: bMsgWndCls — window clear behavior (default ON).
    pub msg_wnd_cls: bool,
    /// Checkbox row 2: bAllSkip — ctrl-skip skips unread text (default off).
    pub all_skip: bool,
    /// Checkbox row 3: bGEffectSkip — skip interrupts effects (default ON).
    pub g_effect_skip: bool,
    /// Per-character voice enable bits 0..11 (retail voiceFlag; the INIT
    /// default enables characters 0..9, disables 10/11 — the two unknown
    /// extra rows at (138,503/527), honestly unlabeled in the GPL flow).
    pub voice_flags: u16,
    /// Voice-set radio selection 0..3 (all/none/protagonist-off/custom).
    pub voice_select: u32,
    /// Screen mode: false windowed / true fullscreen — state-only in a
    /// hosted runtime (retail drives ScreenChange).
    pub full_screen: bool,
}

impl Default for KusariConfig {
    fn default() -> Self {
        // GPL INIT reset values (OptionMode::Exec state 4 yes branch).
        Self {
            msg_speed: 5,
            auto_speed: 5,
            bgm_volume: 7,
            voice_volume: 8,
            se_volume: 8,
            back_stop: false,
            msg_wnd_cls: true,
            all_skip: false,
            g_effect_skip: true,
            voice_flags: 0x3ff,
            voice_select: 0,
            full_screen: false,
        }
    }
}

impl Default for KusariMenuState {
    fn default() -> Self {
        Self {
            screen: None,
            offset: 0,
            confirm: None,
            hover_row: None,
            config: KusariConfig::default(),
        }
    }
}

impl KusariMenuState {
    pub fn open_save(&mut self) {
        self.screen = Some(KusariScreen::SaveGrid);
        self.confirm = None;
    }

    pub fn open_load(&mut self) {
        self.screen = Some(KusariScreen::LoadGrid);
        self.confirm = None;
    }

    /// GPL SaveWnd constructor discipline: a fresh data window opens at
    /// the page containing the NEWEST save (`offsetNum = ((new_time-1)
    /// /5)*5`), or page zero when no slots are occupied. The cursor
    /// flash additionally lands on the newest row in retail; the lane
    /// keeps hover host-driven but the page selection is behavioral.
    pub fn open_data_window(&mut self, saving: bool, newest_slot: Option<u32>) {
        if saving {
            self.open_save();
        } else {
            self.open_load();
        }
        self.offset = newest_slot
            .map(|slot| ((slot - 1) / KUSARI_SLOTS_PER_PAGE) * KUSARI_SLOTS_PER_PAGE)
            .unwrap_or(0)
            .min(45);
    }

    pub fn open_option(&mut self) {
        self.screen = Some(KusariScreen::Option);
        self.confirm = None;
    }

    pub fn close(&mut self) {
        self.screen = None;
        self.confirm = None;
    }

    pub fn is_open(&self) -> bool {
        self.screen.is_some()
    }

    pub fn page(&self) -> u32 {
        self.offset / KUSARI_SLOTS_PER_PAGE
    }

    /// Cancel unwinds: confirm → back to the screen; screen → closed.
    pub fn cancel(&mut self) -> bool {
        if self.confirm.take().is_some() {
            return true;
        }
        if self.screen.take().is_some() {
            return true;
        }
        false
    }

    /// The row rectangle in viewport coordinates, rows 0..5.
    pub fn row_rect(row: u32) -> [i32; 4] {
        [
            KUSARI_GRID_LEFT,
            KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32,
            KUSARI_HIT_RIGHT - KUSARI_GRID_LEFT,
            KUSARI_ROW_HEIGHT,
        ]
    }

    /// Hit-test the data grid: returns the row index 0..5 (the caller
    /// adds offset+1 for the absolute slot). GPL hit rect x 20..706.
    pub fn hit_test_rows(&self, x: i32, y: i32) -> Option<u32> {
        for row in 0..KUSARI_SLOTS_PER_PAGE {
            let [rx, ry, rw, rh] = Self::row_rect(row);
            if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                return Some(row);
            }
        }
        None
    }

    /// Page shortcut hit: returns the page 0..10 for a position.
    pub fn hit_test_page_shortcut(x: i32, y: i32) -> Option<u32> {
        if y < KUSARI_PAGE_SHORTCUT_Y || y >= KUSARI_PAGE_SHORTCUT_Y + KUSARI_PAGE_SHORTCUT_SIZE {
            return None;
        }
        for page in 0..KUSARI_PAGE_COUNT {
            let px = KUSARI_PAGE_SHORTCUT_X0 + page as i32 * KUSARI_PAGE_SHORTCUT_STRIDE;
            if x >= px && x < px + KUSARI_PAGE_SHORTCUT_SIZE {
                return Some(page);
            }
        }
        None
    }
}

/// Input contract identical in shape to the Routes modal's.
#[derive(Debug, Clone, Copy, Default)]
pub struct KusariMenuInput {
    pub cancel_edge: bool,
    pub pointer: Option<(i32, i32)>,
    pub pointer_click_edge: bool,
}

fn hit(rect: [i32; 4], x: i32, y: i32) -> bool {
    x >= rect[0] && x < rect[0] + rect[2] && y >= rect[1] && y < rect[1] + rect[3]
}

pub fn hit_test_pub(rect: [i32; 4], x: i32, y: i32) -> bool {
    hit(rect, x, y)
}

/// The GPARTS art binding for the Kusari screens. Loaded
/// optional-degrading exactly like the Routes SystemMenuImages — missing
/// members composite nothing and `present()` reports honestly.
pub struct KusariMenuImages {
    pub save_backdrop: RoutedImage,
    pub load_backdrop: RoutedImage,
    /// database00/01/02 — empty panel, occupied panel, cursor flash.
    pub panel_empty: RoutedImage,
    pub panel_filled: RoutedImage,
    pub panel_flash: RoutedImage,
    /// SavePageBtn arrow sheet (80×200 — two 40px columns × 5 state rows).
    pub page_button: RoutedImage,
    /// SavePageNoBtn1/2 — the page-shortcut digit sheet (mode-selected:
    /// save uses 1, load uses 2 per the GPL constructor).
    pub page_no_btn_save: RoutedImage,
    pub page_no_btn_load: RoutedImage,
    /// saveFont digit/label sheet (200×76): 8px digit cells row y66..76,
    /// 18px time digits row 0..24/24..48, '/'-and-colon cells, the page
    /// digits at y48..66 20px cells.
    pub save_font: RoutedImage,
    pub save_new: RoutedImage,
    pub return_btn: RoutedImage,
    pub confirm_strip: RoutedImage,
    pub yes_no: RoutedImage,
    // OPTION screen family.
    pub option_bg: RoutedImage,
    pub option_base: RoutedImage,
    pub option_check: RoutedImage,
    pub option_meter: RoutedImage,
    pub option_screen: RoutedImage,
    pub option_voice_set: RoutedImage,
    pub option_chr: RoutedImage,
    pub option_init: RoutedImage,
    pub option_confirm: RoutedImage,
}

impl KusariMenuImages {
    pub fn load(resources: &mut LeafResources) -> Self {
        let mut part = |member: &str| {
            read_image(resources, "GPARTS.PAK", member).unwrap_or_else(|_| blank_part())
        };
        Self {
            save_backdrop: part("SAVEBG.LGF"),
            load_backdrop: part("LOADBG.LGF"),
            panel_empty: part("DATABASE00.LGF"),
            panel_filled: part("DATABASE01.LGF"),
            panel_flash: part("DATABASE02.LGF"),
            page_button: part("SAVEPAGEBTN.LGF"),
            page_no_btn_save: part("SAVEPAGENOBTN1.LGF"),
            page_no_btn_load: part("SAVEPAGENOBTN2.LGF"),
            save_font: part("SAVEFONT.LGF"),
            save_new: part("SAVENEW.LGF"),
            return_btn: part("RETURNBTN.LGF"),
            confirm_strip: part("SAVECONFIRM.LGF"),
            yes_no: part("SAVEYESNO.LGF"),
            option_bg: part("OPTIONBG.LGF"),
            option_base: part("OPTIONBASE.LGF"),
            option_check: part("OPTIONCHECK.LGF"),
            option_meter: part("OPTIONMETER.LGF"),
            option_screen: part("OPTIONSCREEN.LGF"),
            option_voice_set: part("OPTIONVOICESET.LGF"),
            option_chr: part("OPTIONCHR.LGF"),
            option_init: part("OPTIONINIT.LGF"),
            option_confirm: part("OPTIONCONFIRM.LGF"),
        }
    }

    pub fn present(&self) -> bool {
        !self.save_backdrop.member_name.is_empty()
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

/// Blit a rectangle region out of a sheet, alpha-blended.
fn draw_region(
    frame: &mut FrameBuffer,
    image: &RoutedImage,
    source_x: u32,
    source_y: u32,
    width: u32,
    height: u32,
    dest_x: i32,
    dest_y: i32,
) {
    for y in 0..height {
        for x in 0..width {
            if let Some(pixel) = image.image.pixel(source_x + x, source_y + y) {
                if pixel[3] == 0 {
                    continue;
                }
                frame.blend_pixel(dest_x + x as i32, dest_y + y as i32, pixel);
            }
        }
    }
}

/// One data-window row's dynamic content, mirroring the Routes
/// SlotCellContent contract plus the chapter line Kusari saves carry.
#[derive(Debug, Clone)]
pub struct KusariSlotContent {
    /// Absolute 1-based slot number.
    pub slot: u32,
    pub occupied: bool,
    /// The GPL save_head.message preview (already capped).
    pub preview: Option<String>,
    /// The chapter title line (SETCHAPTER bookkeeping in the save).
    pub chapter: Option<String>,
    /// The GPL saveBmp thumbnail — 120×90 RGB rows. None degrades to the
    /// database plate's own NO PICTURE art exactly like a missing read.
    pub thumbnail_rgb: Option<Vec<u8>>,
    /// Preformatted timestamp "yyyy mmdd hh:mm" digits for the sheet ink.
    pub date_text: Option<String>,
    /// Whether this slot is the newest across the table (SAVENEW flash).
    pub newest: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct KusariMenuDrawReport {
    pub screen: Option<KusariScreen>,
    pub rows_drawn: u32,
    pub glyphs_drawn: u32,
    pub confirm_active: bool,
    pub chromeless: bool,
}

/// Composite the active Kusari screen. Same modal discipline as the
/// Routes implementation: dim the game snapshot, draw the backdrop, the
/// per-row panel art, the dynamic cell content, and the confirm strip.
/// Text renders through the FNT main font when decoded (the lane's
/// font-binding surface) or the fallback TTF otherwise.
#[allow(clippy::too_many_arguments)]
pub fn draw_kusari_menu(
    frame: &mut FrameBuffer,
    state: &KusariMenuState,
    images: &KusariMenuImages,
    cells: &[KusariSlotContent],
    font_data: &[u8],
    main_font: Option<&crate::text::FntFont>,
    overlay_mode: bool,
) -> Result<KusariMenuDrawReport> {
    let mut report = KusariMenuDrawReport {
        screen: state.screen,
        rows_drawn: 0,
        glyphs_drawn: 0,
        confirm_active: state.confirm.is_some(),
        chromeless: !images.present(),
    };
    let Some(screen) = state.screen else {
        return Ok(report);
    };
    // GPL compositing discipline — NO global dim in this generation:
    // the SaveWnd constructor alpha-blends the savebg/loadbg art over
    // the scene composite at full brightness (the backdrop's own
    // scanline texture carries the darkening), unlike the Routes
    // generation's monolithic dimmed-modal idiom. The confirm mask is
    // the only dimming layer, applied per-region at confirm time below.
    // (The message-window plate continues to show through only where
    // the backdrop is transparent — the GPL backWnd never carries the
    // plate because the msgWnd compositing happens over g_DibInf AFTER
    // backWnd in the retail frame pipeline; the lane composites the
    // screen over the full game frame, which includes the plate — the
    // fullscreen 800x600 backdrop art overwrites it entirely either
    // way.)
    match screen {
        KusariScreen::SaveGrid | KusariScreen::LoadGrid => {
            let backdrop = if screen == KusariScreen::SaveGrid {
                &images.save_backdrop
            } else {
                &images.load_backdrop
            };
            draw_image_whole(frame, backdrop, 0, 0);
            report.glyphs_drawn += draw_data_window(frame, state, images, cells, font_data, main_font, overlay_mode, screen)?;
            report.rows_drawn = KUSARI_SLOTS_PER_PAGE;
        }
        KusariScreen::Option => {
            draw_image_whole(frame, &images.option_bg, 0, 0);
            draw_image_whole(frame, &images.option_base, 20, 9);
            draw_option_screen(frame, state, images);
        }
    }
    // Confirm strips composite over everything at the row position —
    // and GPL SaveWnd::Blt dims everything EXCEPT the selected row
    // while the strip is up (the maskWnd halves: above the row, below
    // the row, the left/right slivers beside it). The mask focuses the
    // player's attention on the row being confirmed; implement it as
    // the same 2/5 multiply the modal dim uses, applied per-region.
    if let Some((kind, slot)) = state.confirm {
        if matches!(kind, KusariConfirmKind::OverwriteSave | KusariConfirmKind::Load) {
            let row = (slot - 1) % KUSARI_SLOTS_PER_PAGE;
            let row_top = KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32;
            let row_bottom = row_top + KUSARI_ROW_HEIGHT;
            dim_region(frame, 0, 0, frame.width as i32, row_top);
            dim_region(frame, 0, row_bottom, frame.width as i32, frame.height as i32 - row_bottom);
            dim_region(frame, 0, row_top, KUSARI_GRID_LEFT, row_bottom - row_top);
            dim_region(
                frame,
                KUSARI_HIT_RIGHT,
                row_top,
                frame.width as i32 - KUSARI_HIT_RIGHT,
                row_bottom - row_top,
            );
        }
        draw_confirm(frame, state, images, kind, slot);
    }
    Ok(report)
}

/// Multiply one viewport rectangle toward black — the GPL maskWnd
/// discipline exactly: the mask surface is black at alpha 0.5 (the
/// constructor sets maskWnd.alpha = alpha×0.5f, steady-state alpha 1.0),
/// so covered pixels halve their brightness.
fn dim_region(frame: &mut FrameBuffer, x: i32, y: i32, w: i32, h: i32) {
    for py in y.max(0)..(y + h).min(frame.height as i32) {
        for px in x.max(0)..(x + w).min(frame.width as i32) {
            let index = (py as usize * frame.width as usize + px as usize) * 4;
            frame.rgba[index] = (u32::from(frame.rgba[index]) / 2) as u8;
            frame.rgba[index + 1] = (u32::from(frame.rgba[index + 1]) / 2) as u8;
            frame.rgba[index + 2] = (u32::from(frame.rgba[index + 2]) / 2) as u8;
        }
    }
}

fn draw_data_window(
    frame: &mut FrameBuffer,
    state: &KusariMenuState,
    images: &KusariMenuImages,
    cells: &[KusariSlotContent],
    font_data: &[u8],
    main_font: Option<&crate::text::FntFont>,
    overlay_mode: bool,
    screen: KusariScreen,
) -> Result<u32> {
    let mut glyphs = 0u32;
    // Row panels: database01 for occupied rows, database00 implicit in
    // the backdrop composite — GPL composites database00 into backWnd at
    // construction (baked into our backdrop? NO — GPL bakes panel[0]
    // into backWnd, then composites panel[1] per occupied row and
    // panel[2] flash per cursor row). Mirror that: draw the empty panels
    // first, then occupied overlays, then the flash.
    for row in 0..KUSARI_SLOTS_PER_PAGE {
        let y = KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32;
        draw_image_whole(frame, &images.panel_empty, KUSARI_GRID_LEFT, y);
    }
    for cell in cells {
        if cell.occupied {
            let row = (cell.slot - 1) % KUSARI_SLOTS_PER_PAGE;
            let y = KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32;
            draw_image_whole(frame, &images.panel_filled, KUSARI_GRID_LEFT, y);
        }
    }
    // Cursor flash panel (panel[2], alpha pulse unmodeled — resting).
    if let Some(row) = state.hover_row {
        let y = KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32;
        draw_image_whole(frame, &images.panel_flash, KUSARI_GRID_LEFT, y);
    }

    // Cell dynamic content.
    use ab_glyph::{Font, ScaleFont};
    let font_impl = ab_glyph::FontRef::try_from_slice(font_data)
        .map_err(|error| leaflegacy_core::EthornellError::Parse(format!("font: {error}")))?;
    // GPL prints cell text at mainFontSize (24px) into the info surface.
    let scale = ab_glyph::PxScale::from(crate::text::TEXT_SCALE * 24.0 / 28.0);
    let scaled = font_impl.as_scaled(scale);
    let ink = [230, 230, 240];
    for cell in cells {
        let row = (cell.slot - 1) % KUSARI_SLOTS_PER_PAGE;
        let base_y = KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32;
        // Slot number digits from the saveFont sheet, small row y66..76:
        // white 8px digit cells. GPL prints the tens digit at cell+(20,28)
        // only when the slot reaches double digits, the ones digit at
        // cell+(28,28). Digit d sources sheet x=d*8 — measured off the
        // decoded sheet: row-4 cells carry white 8px-tall digit ink.
        let slot = cell.slot;
        if slot >= 10 {
            let tens = (slot / 10) % 10;
            draw_region(
                frame,
                &images.save_font,
                tens * 8,
                66,
                8,
                10,
                KUSARI_GRID_LEFT + 20,
                base_y + 28,
            );
        }
        let ones = slot % 10;
        draw_region(
            frame,
            &images.save_font,
            ones * 8,
            66,
            8,
            10,
            KUSARI_GRID_LEFT + 28,
            base_y + 28,
        );
        if !cell.occupied {
            continue;
        }
        // Thumbnail: GPL blits the 120×90 saveBmp at info surface (44,3)
        // — viewport cell+(20+44, 3) since the info surface blits at
        // (20,18): x=64 absolute in the row frame, y=row+3. Opaque
        // overpaint of the plate's NO PICTURE region.
        if let Some(rgb) = &cell.thumbnail_rgb {
            let tw = crate::savestate::SAVE_THUMBNAIL_W;
            let th = crate::savestate::SAVE_THUMBNAIL_H;
            if rgb.len() >= (tw * th * 3) as usize {
                for ty in 0..th {
                    for tx in 0..tw {
                        let si = ((ty * tw + tx) * 3) as usize;
                        let pixel = [rgb[si], rgb[si + 1], rgb[si + 2], 255];
                        frame.blend_pixel(
                            KUSARI_GRID_LEFT + 44 + tx as i32,
                            base_y + 3 + ty as i32,
                            pixel,
                        );
                    }
                }
            }
        }
        if let Some(preview) = &cell.preview {
            glyphs += draw_cell_text(
                frame, &font_impl, &scaled, scale, main_font, overlay_mode,
                preview, KUSARI_GRID_LEFT + 179, base_y + 17, 24, ink,
            );
        }
        if let Some(chapter) = &cell.chapter {
            glyphs += draw_cell_text(
                frame, &font_impl, &scaled, scale, main_font, overlay_mode,
                chapter, KUSARI_GRID_LEFT + 179, base_y + 57, 24, ink,
            );
        }
        // Timestamp through the digit sheet (GPL time_info): digits
        // 18px cells in sheet row y0..24 save / y24..48 load, ':' at
        // x180, spaces advance 6 — drawn at cell+(438,57).
        if let Some(date) = &cell.date_text {
            let digit_row = if screen == KusariScreen::LoadGrid { 24 } else { 0 };
            let mut pen_x = KUSARI_GRID_LEFT + 438;
            for character in date.chars() {
                match character {
                    '0'..='9' => {
                        let digit = character as u32 - '0' as u32;
                        draw_region(
                            frame,
                            &images.save_font,
                            digit * 18,
                            digit_row,
                            18,
                            24,
                            pen_x,
                            base_y + 57,
                        );
                        pen_x += 18;
                    }
                    ':' => {
                        draw_region(frame, &images.save_font, 180, digit_row, 6, 24, pen_x, base_y + 57);
                        pen_x += 6;
                    }
                    _ => {
                        pen_x += 6;
                    }
                }
            }
        }
        // SAVENEW flash marker on the newest slot — resting composite of
        // the upper (non-flash) half per the GPL Blt order.
        if cell.newest {
            let row = (cell.slot - 1) % KUSARI_SLOTS_PER_PAGE;
            let y = KUSARI_GRID_TOP + KUSARI_ROW_STRIDE * row as i32;
            draw_region(frame, &images.save_new, 0, 0, 40, 22, KUSARI_GRID_LEFT + 4, y + 46);
        }
    }

    // Page digit between the arrows: GPL Blt draws the current page's
    // 20px digit from saveFont row y48..66 at (110,540) — x=(offset/5)*20.
    let page = state.offset / KUSARI_SLOTS_PER_PAGE;
    draw_region(
        frame,
        &images.save_font,
        page * 20,
        48,
        20,
        18,
        110,
        540,
    );

    // Prev/next arrows: btn[0] left column of SavePageBtn, btn[1] right
    // column, state row 0 resting.
    draw_region(frame, &images.page_button, 0, 0, 40, 40, KUSARI_PREV_RECT[0], KUSARI_PREV_RECT[1]);
    draw_region(frame, &images.page_button, 40, 0, 40, 40, KUSARI_NEXT_RECT[0], KUSARI_NEXT_RECT[1]);
    // Page shortcut digits: pageBtn[j] cells from the mode-selected
    // SavePageNoBtn sheet — 40×40 cells, sheet column j, state row 0;
    // the active page draws the locked row (row 4 per GPL btn_lock on
    // the 5-row sheet) — measured: sheet rows 0..5 states at 40px
    // strides, current page row highlights.
    let sheet = if screen == KusariScreen::SaveGrid {
        &images.page_no_btn_save
    } else {
        &images.page_no_btn_load
    };
    for page_index in 0..KUSARI_PAGE_COUNT {
        let dest_x = KUSARI_PAGE_SHORTCUT_X0 + page_index as i32 * KUSARI_PAGE_SHORTCUT_STRIDE;
        let state_row = if page_index == page { 4 } else { 0 };
        draw_region(
            frame,
            sheet,
            page_index * 40,
            state_row * 40,
            40,
            40,
            dest_x,
            KUSARI_PAGE_SHORTCUT_Y,
        );
    }
    // RETURN button, resting row.
    draw_region(frame, &images.return_btn, 0, 0, 86, 25, KUSARI_RETURN_RECT[0], KUSARI_RETURN_RECT[1]);
    Ok(glyphs)
}

/// Draw one string of cell text through the hybrid FNT/fallback path at
/// the 24px main font size. Returns glyphs drawn.
#[allow(clippy::too_many_arguments)]
fn draw_cell_text(
    frame: &mut FrameBuffer,
    font_impl: &ab_glyph::FontRef,
    scaled: &ab_glyph::PxScaleFont<&ab_glyph::FontRef>,
    scale: ab_glyph::PxScale,
    main_font: Option<&crate::text::FntFont>,
    overlay_mode: bool,
    text: &str,
    x: i32,
    y: i32,
    font_size: u32,
    ink: [u8; 3],
) -> u32 {
    let mut glyphs = 0u32;
    use ab_glyph::ScaleFont as _;
    let mut pen_x = x as f32;
    let line_top = y as f32;
    let baseline = line_top + scaled.ascent() + 2.0;
    let right_edge = (x + 320) as f32;
    for character in text.chars() {
        if let Some(glyph) = crate::text::shape_fnt(main_font, character, overlay_mode) {
            if pen_x + glyph.advance > right_edge {
                break;
            }
            glyphs += crate::text::draw_fnt_glyph_colored(
                frame, glyph, pen_x, line_top, ink, false,
            );
            pen_x += glyph.advance;
        } else {
            let step = scaled.h_advance(scaled.glyph_id(character));
            if pen_x + step > right_edge {
                break;
            }
            crate::text::draw_fallback_glyph_colored(
                font_impl, scaled, scale, frame, character, pen_x, baseline, ink,
            );
            glyphs += 1;
            pen_x += step;
        }
    }
    let _ = font_size;
    glyphs
}

/// The OPTION screen composite: backdrop+base already drawn by the
/// caller; this layers the meters, checkboxes, radios, charname plates,
/// and buttons per the GPL OptionMode::Draw order.
fn draw_option_screen(
    frame: &mut FrameBuffer,
    state: &KusariMenuState,
    images: &KusariMenuImages,
) {
    let config = &state.config;
    // Meter fills: sheet row 0..16 the hover highlight (unmodeled),
    // rows 16..32/32..48 the fill tracks per meter pair. GPL: msgSpeed
    // fill uses sheet rows 16..32 composited width-proportional
    // (260*value/10) at the meter position; bgm/voice/se share rows
    // 32..48. Text/auto meters occupy the upper pair, volume meters the
    // lower — both tracks fill from the same sheet rows in GPL, so the
    // rows are: rows 16..32 for meter 0/1? — reading closely: GPL draws
    // msgSpeed and autoMsg from rect.top 16..32, and the three volume
    // meters from rect.top 32..48. Mirror exactly.
    let meter_values = [
        (config.msg_speed, 141, 16u32),
        (config.auto_speed, 173, 16u32),
        (config.bgm_volume, 273, 32u32),
        (config.voice_volume, 305, 32u32),
        (config.se_volume, 337, 32u32),
    ];
    for (value, y, sheet_row) in meter_values {
        let width = 260 * value / 10;
        if width > 0 {
            draw_region(frame, &images.option_meter, 0, sheet_row, width, 16, 326, y);
        }
    }
    // Checkboxes: 20px cells, checked state row 1 (y20..40), unchecked
    // row 0. GPL CheckCheckBtnState toggles on click; the composite just
    // reflects state.
    let checks = config.check_states();
    for (index, (cx, cy)) in OPTION_CHECK_POSITIONS.iter().enumerate() {
        let row = if checks.get(index).copied().unwrap_or(false) { 20 } else { 0 };
        draw_region(frame, &images.option_check, 0, row, 20, 20, *cx, *cy);
    }
    // Voice-character name plates: 10 characters in the 128×24 grid at
    // (122,417), alpha-dimmed when the character's voice flag is off —
    // the lane composites full/half brightness through alpha blending.
    for i in 0..10u32 {
        let (ox, oy) = if i < 6 {
            (i % 4, i / 4)
        } else {
            (i - 6, 2)
        };
        let dest_x = 122 + ox as i32 * 128;
        let dest_y = 417 + oy as i32 * 24;
        let enabled = config.voice_flags & (1 << i) != 0;
        draw_region_alpha(
            frame,
            &images.option_chr,
            ox * 128,
            oy * 24,
            128,
            24,
            dest_x,
            dest_y,
            enabled,
        );
    }
    // Screen radio: two 182×20 buttons, per-column sheets at top rows
    // 0/20 (windowed) and 40/60 (fullscreen); selected state row is the
    // odd one. Measured off the GPL constructor: column j sources rows
    // 20*i (j==0) or 40*i (j==1), state i — selected draws row 1.
    for j in 0..2u32 {
        let selected = (j == 1) == config.full_screen;
        let row = if j == 0 {
            if selected { 20 } else { 0 }
        } else if selected {
            60
        } else {
            40
        };
        draw_region(
            frame,
            &images.option_screen,
            0,
            row,
            182,
            20,
            OPTION_SCREEN_RECTS[j as usize][0],
            OPTION_SCREEN_RECTS[j as usize][1],
        );
    }
    // Voice-set radio: four buttons, each sourcing rows (20*(j+1))*i —
    // j+1-th column pair, state row i. Selected = row 1 of its pair.
    for j in 0..4u32 {
        let selected = config.voice_select == j;
        let base = 20 * (j + 1);
        let row = if selected { base } else { 0 };
        // GPL sources btnRect[i].top = (20*(j+1))*i — for i=0 that's 0
        // for every button?! No: for the unselected state (i=0) top=0,
        // selected (i=1) top=(20*(j+1)). So the sheet column layout is
        // NOT per-button columns — each button's pushed art sits at row
        // 20*(j+1). Draw exactly that.
        let _ = base;
        let src_y = if selected { 20 * (j + 1) } else { 0 };
        draw_region(
            frame,
            &images.option_voice_set,
            0,
            src_y,
            90,
            20,
            OPTION_VOICESET_X0 + j as i32 * OPTION_VOICESET_STRIDE,
            OPTION_VOICESET_Y,
        );
        let _ = row;
    }
    // INIT + RETURN buttons, resting rows.
    draw_region(frame, &images.option_init, 0, 0, 132, 25, OPTION_INIT_RECT[0], OPTION_INIT_RECT[1]);
    draw_region(frame, &images.return_btn, 0, 0, 86, 25, KUSARI_RETURN_RECT[0], KUSARI_RETURN_RECT[1]);
}

fn draw_region_alpha(
    frame: &mut FrameBuffer,
    image: &RoutedImage,
    source_x: u32,
    source_y: u32,
    width: u32,
    height: u32,
    dest_x: i32,
    dest_y: i32,
    full: bool,
) {
    for y in 0..height {
        for x in 0..width {
            if let Some(pixel) = image.image.pixel(source_x + x, source_y + y) {
                if pixel[3] == 0 {
                    continue;
                }
                let pixel = if full {
                    pixel
                } else {
                    [pixel[0], pixel[1], pixel[2], pixel[3] / 2]
                };
                frame.blend_pixel(dest_x + x as i32, dest_y + y as i32, pixel);
            }
        }
    }
}

/// Confirm strip compositing per GPL SaveWnd::Blt / OptionMode::Draw:
/// the save/load strips composite at the row position with the prompt
/// row of saveConfirm; the option-init strip at the fixed bottom
/// position with the yes/no buttons.
fn draw_confirm(
    frame: &mut FrameBuffer,
    state: &KusariMenuState,
    images: &KusariMenuImages,
    kind: KusariConfirmKind,
    slot: u32,
) {
    match kind {
        KusariConfirmKind::OverwriteSave | KusariConfirmKind::Load => {
            let row = (slot - 1) % KUSARI_SLOTS_PER_PAGE;
            let (sx, sy) = kusari_confirm_strip_origin(row);
            // saveConfirm sheet rows: overwrite prompt y0..40, load
            // prompt y80..120. Width 530 per the GPL blit rect.
            let src_y = if kind == KusariConfirmKind::Load { 80 } else { 0 };
            draw_region(frame, &images.confirm_strip, 0, src_y, 530, 40, sx, sy);
            let (yes, no) = kusari_confirm_rects(row);
            let _ = no;
            // yes/no buttons: yes column 0 of saveYesNo, no column 1,
            // resting row 0.
            draw_region(frame, &images.yes_no, 0, 0, 86, 25, yes[0], yes[1]);
            draw_region(frame, &images.yes_no, 86, 0, 86, 25, no[0], no[1]);
        }
        KusariConfirmKind::OptionInit => {
            // optionConfirm 532×80: prompt row 0..40 at (156,554) —
            // the GPL animates the slide; resting composite at rest.
            draw_region(frame, &images.option_confirm, 0, 0, 532, 40, 156, 554);
            draw_region(frame, &images.yes_no, 0, 0, 86, 25, OPTION_INIT_YES_RECT[0], OPTION_INIT_YES_RECT[1]);
            draw_region(frame, &images.yes_no, 86, 0, 86, 25, OPTION_INIT_NO_RECT[0], OPTION_INIT_NO_RECT[1]);
        }
    }
    let _ = state;
}

impl KusariConfig {
    /// Checkbox states in the GPL index order: 0 bBackStop, 1 bMsgWndCls,
    /// 2 bAllSkip, 3 bGEffectSkip, 4..13 voice character bits 0..9,
    /// 14/15 voice bits 10/11.
    pub fn check_states(&self) -> [bool; 16] {
        let mut states = [false; 16];
        states[0] = self.back_stop;
        states[1] = self.msg_wnd_cls;
        states[2] = self.all_skip;
        states[3] = self.g_effect_skip;
        for i in 0..12 {
            states[4 + i] = self.voice_flags & (1 << i) != 0;
        }
        states
    }

    /// GPL voice-select radio semantics: 0=all voices on, 1=all off,
    /// 2=protagonist off (characters 0..5 on, 6..9 off per the GPL
    /// voiceSetBtn case-2 bit pattern), 3=custom (untouched flags).
    pub fn apply_voice_select(&mut self, select: u32) {
        self.voice_select = select;
        match select {
            0 => {
                for j in 0..10 {
                    self.voice_flags |= 1 << j;
                }
            }
            1 => {
                for j in 0..10 {
                    self.voice_flags &= !(1 << j);
                }
            }
            2 => {
                for j in 0..6 {
                    self.voice_flags |= 1 << j;
                }
                for j in 6..10 {
                    self.voice_flags &= !(1 << j);
                }
            }
            _ => {}
        }
    }

    /// Toggle one checkbox, applying the GPL side effects: voice-bit
    /// boxes force voice_select to 3 (custom).
    pub fn toggle_check(&mut self, index: usize) {
        match index {
            0 => self.back_stop = !self.back_stop,
            1 => self.msg_wnd_cls = !self.msg_wnd_cls,
            2 => self.all_skip = !self.all_skip,
            3 => self.g_effect_skip = !self.g_effect_skip,
            4..=15 => {
                let bit = index - 4;
                self.voice_flags ^= 1 << bit;
                if (4..=13).contains(&index) {
                    self.voice_select = 3;
                }
            }
            _ => {}
        }
    }

    /// GPL INIT reset (the yes-branch of the option confirm).
    pub fn reset_defaults(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_unwinds_confirm_then_screen() {
        let mut state = KusariMenuState::default();
        assert!(!state.cancel());
        state.open_load();
        state.confirm = Some((KusariConfirmKind::Load, 3));
        assert!(state.cancel());
        assert!(state.confirm.is_none());
        assert_eq!(state.screen, Some(KusariScreen::LoadGrid));
        assert!(state.cancel());
        assert_eq!(state.screen, None);
    }

    #[test]
    fn row_hit_test_maps_to_rows() {
        let state = KusariMenuState::default();
        // row 0 center
        assert_eq!(state.hit_test_rows(400, 18 + 50), Some(0));
        // row 2
        assert_eq!(state.hit_test_rows(400, 18 + 200 + 50), Some(2));
        // row 4
        assert_eq!(state.hit_test_rows(400, 18 + 400 + 95), Some(4));
        // outside: right of the hit edge, and below the grid
        assert_eq!(state.hit_test_rows(707, 50), None);
        assert_eq!(state.hit_test_rows(400, 520), None);
    }

    #[test]
    fn page_shortcut_hit_test() {
        assert_eq!(KusariMenuState::hit_test_page_shortcut(286 + 20, 528 + 20), Some(0));
        assert_eq!(KusariMenuState::hit_test_page_shortcut(286 + 42 * 3 + 20, 540), Some(3));
        assert_eq!(KusariMenuState::hit_test_page_shortcut(286 + 42 * 9 + 39, 567), Some(9));
        assert_eq!(KusariMenuState::hit_test_page_shortcut(100, 540), None);
        assert_eq!(KusariMenuState::hit_test_page_shortcut(300, 500), None);
    }

    #[test]
    fn confirm_rects_track_the_row() {
        let (yes, no) = kusari_confirm_rects(0);
        assert_eq!(yes, [309, 146, 86, 25]);
        assert_eq!(no, [405, 146, 86, 25]);
        let (yes2, _) = kusari_confirm_rects(3);
        assert_eq!(yes2[1], 18 + 128 + 300);
    }

    #[test]
    fn voice_select_bit_patterns_match_gpl() {
        let mut config = KusariConfig::default();
        config.voice_flags = 0;
        config.apply_voice_select(0);
        assert_eq!(config.voice_flags & 0x3ff, 0x3ff);
        config.apply_voice_select(1);
        assert_eq!(config.voice_flags & 0x3ff, 0);
        config.apply_voice_select(2);
        assert_eq!(config.voice_flags & 0x3ff, 0x03f);
        // custom toggle forces select 3 — index 5 is voice bit 1
        // (index−4); select-2 set bits 0..5, so the first toggle CLEARS
        // bit 1 and the second re-sets it.
        config.toggle_check(5);
        assert_eq!(config.voice_select, 3);
        assert!(config.voice_flags & (1 << 1) == 0);
        config.toggle_check(5);
        assert!(config.voice_flags & (1 << 1) != 0);
    }

    #[test]
    fn init_defaults_match_gpl_reset() {
        let config = KusariConfig::default();
        assert_eq!(config.msg_speed, 5);
        assert_eq!(config.bgm_volume, 7);
        assert_eq!(config.voice_volume, 8);
        assert!(config.msg_wnd_cls);
        assert!(!config.all_skip);
        assert!(config.g_effect_skip);
        assert_eq!(config.voice_flags, 0x3ff);
    }

    #[test]
    fn check_states_order() {
        let config = KusariConfig::default();
        let states = config.check_states();
        assert!(!states[0]);
        assert!(states[1]);
        assert!(!states[2]);
        assert!(states[3]);
        assert!(states[4]); // voice bit 0 on by default
        assert!(!states[14]); // bit 10 off by default
        assert!(!states[15]);
    }
}
