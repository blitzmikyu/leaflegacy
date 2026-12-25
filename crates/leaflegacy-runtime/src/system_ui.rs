use leaflegacy_core::Result;
use serde::Serialize;

use crate::assets::{RoutedImage, read_image};
use crate::frame::FrameBuffer;
use crate::resources::LeafResources;

pub const RIGHT_PANEL_BACKING_WIDTH: u32 = 32;
pub const WAIT_FRAME_WIDTH: u32 = 34;
pub const WAIT_FRAME_HEIGHT: u32 = 34;
pub const WAIT_FRAME_COUNT: u32 = 30;
pub const DEFAULT_WAIT_FRAME: u32 = 25;

/// Retail system-strip transparency default. The engine family stores a
/// Transparent percentage in the system INI and uses
/// it as the resting global alpha for the right-side panel and its buttons. Retail Routes first-message captures match a resting alpha of approximately 0.25 (63/255);
/// the panel only brightens while the cursor hovers over it. The vertical
/// slice has no cursor, so the resting value is always used.
pub const SYSTEM_PANEL_ALPHA_NUMERATOR: u32 = 63;
pub const SYSTEM_PANEL_ALPHA_DENOMINATOR: u32 = 255;

/// The retail sidebar visibility modes the SIDEBAR OPTION screen rows
/// select (measured off the sys0104 art's own labels):
///   TYPE A [USUALLY TRANSLUCENT] — rests at the INI transparent alpha,
///     brightens to opaque while the cursor is over the panel.
///   TYPE B [ALWAYS APPEARS] — always fully opaque.
///   TYPE C [USUALLY TRANSPARENT] — invisible at rest, fades in while
///     the cursor is over the panel.
///   TYPE D [ALWAYS HIDES] — never drawn; the sidebar is unused.
/// Retail stores the selection in the system INI; the engine models it
/// as compositing state because the modes alter what draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarVisibility {
    #[default]
    Translucent,
    AlwaysOn,
    TransparentRest,
    AlwaysHidden,
}

impl SidebarVisibility {
    pub fn from_type_index(index: u32) -> Self {
        match index {
            1 => Self::AlwaysOn,
            2 => Self::TransparentRest,
            3 => Self::AlwaysHidden,
            _ => Self::Translucent,
        }
    }
}

/// The panel strip occupies the right ~29px of the viewport (sys0000 is
/// 29x600 backed at x 768..800); the buttons sit inside it. Hover is
/// measured against this rectangle, matching the retail "cursor
/// approaches" semantics the TYPE A/C labels describe — the cursor need
/// only be inside the strip, not on a button.
pub fn panel_contains(x: i32, frame_width: u32) -> bool {
    x >= frame_width as i32 - RIGHT_PANEL_BACKING_WIDTH as i32
}

/// Button sheet (sys0001.bmp) geometry, in destination screen coordinates
/// and source sheet rectangles. Verified against both the retail sheet
/// layout (84x152, 4 state columns of 21 px for the lower buttons, two 36 px
/// rows for the arrows) and the engine family's side-window implementation.
/// Only the normal (resting) state is composited in this slice.
pub struct ButtonSpec {
    pub name: &'static str,
    pub dest_x: i32,
    pub dest_y: i32,
    pub source_x: u32,
    pub source_y: u32,
    pub width: u32,
    pub height: u32,
}

pub const SIDE_BUTTONS: [ButtonSpec; 6] = [
    ButtonSpec { name: "backlog-up", dest_x: 780, dest_y: 315, source_x: 15, source_y: 0, width: 15, height: 36 },
    ButtonSpec { name: "backlog-down", dest_x: 780, dest_y: 356, source_x: 15, source_y: 36, width: 15, height: 36 },
    ButtonSpec { name: "save", dest_x: 777, dest_y: 399, source_x: 21, source_y: 72, width: 21, height: 20 },
    ButtonSpec { name: "load", dest_x: 777, dest_y: 422, source_x: 21, source_y: 92, width: 21, height: 20 },
    ButtonSpec { name: "message-window", dest_x: 777, dest_y: 445, source_x: 21, source_y: 112, width: 21, height: 20 },
    ButtonSpec { name: "config", dest_x: 777, dest_y: 468, source_x: 21, source_y: 132, width: 21, height: 20 },
];

impl ButtonSpec {
    /// The sheet's state columns: resting glyphs sit in the leftmost
    /// column family (the `source_x` the spec records) and each state
    /// steps right by one button-width cell — measured off the decoded
    /// sheet (sys0001): the 21px lower buttons repeat at x+21/42/63 with
    /// hover-brightened and pressed-variant art (yellow-ink glyphs), the
    /// 15px arrows repeat at x+15/30/45 identically. Column selection:
    /// resting = source_x as recorded; hover = one cell right of the
    /// sheet's own state-family base — the sheet layout shows state
    /// columns at x 42 (gold highlight) and x 63 (yellow ink) with the
    /// column-0/1 pair carrying the resting/possibly-disabled variants.
    /// Which of columns 2/3 is retail's hover versus pressed state is
    /// not reversing-verified; the composite selects the x+2-cell column
    /// for hover because its ink matches the panel-brightening grade the
    /// TYPE A hover implies, and documents the uncertainty.
    fn hover_source_x(&self) -> u32 {
        let cell = self.width.max(15);
        // the state family steps in cell-width strides from the sheet
        // origin of the family — for the 21px buttons the family base is
        // x 0 and states are 0/21/42/63; for the 15px arrows the base is
        // x 0 with states 0/15/30/45. The spec's resting source_x is the
        // resting column within its row, so the hover column is two cell
        // strides right of the FAMILY base, not of the resting column.
        let family_base = self.source_x % cell;
        let _ = family_base;
        // measured: resting columns for the lower buttons sit at x 21
        // (second column of the 0/21/42/63 family), arrows at x 15 —
        // i.e. source_x IS one cell into the family. Hover art lives at
        // source_x + cell (the third column, gold highlight).
        self.source_x + cell
    }

    /// Rectangle in destination coordinates for host hit-testing.
    pub fn dest_rect(&self) -> [i32; 4] {
        [self.dest_x, self.dest_y, self.width as i32, self.height as i32]
    }
}

/// Backlog scroll knob drawn near the top of the groove. With an empty
/// backlog the scroll position is zero, giving destination y=10.
pub const SCROLL_KNOB: ButtonSpec = ButtonSpec {
    name: "scroll-knob",
    dest_x: 781,
    dest_y: 10,
    source_x: 60,
    source_y: 0,
    width: 13,
    height: 30,
};

/// Panel-brightness slider knob. Destination y is 584 - 93*transparent/100;
/// at the default transparent=50 this is 538.
pub const BRIGHTNESS_KNOB: ButtonSpec = ButtonSpec {
    name: "brightness-knob",
    dest_x: 779,
    dest_y: 538,
    source_x: 60,
    source_y: 60,
    width: 19,
    height: 6,
};

#[derive(Debug, Clone)]
pub struct SystemImages {
    pub right_strip: RoutedImage,
    pub buttons: RoutedImage,
    pub wait_sheet: RoutedImage,
}

impl SystemImages {
    pub fn load(resources: &mut LeafResources) -> Result<Self> {
        // Routes-generation chrome (sys0000/0001/0010) is required in a
        // Routes session because the corpus guarantees it. Kusari's chrome
        // is a different asset family (WINDOWBASE/NAMEWINDOW in GPARTS.PAK)
        // whose layout is generation-specific and not implemented in this
        // lane — a missing sys0000 in a LAC-generation session degrades to
        // chromeless composition rather than failing the boot.
        let strip = read_image(resources, "GRP.PAK", "sys0000.bmp");
        let Ok(right_strip) = strip else {
            return Ok(Self::empty_fallback());
        };
        Ok(Self {
            right_strip,
            buttons: read_image(resources, "GRP.PAK", "sys0001.bmp")?,
            wait_sheet: read_image(resources, "GRP.PAK", "sys0010.bmp")?,
        })
    }

    /// Chromeless fallback for generations whose system assets are not the
    /// Routes sys-family. Reuses a 1x1 transparent image for every slot so
    /// the compositor paths run unchanged and draw nothing visible.
    fn empty_fallback() -> Self {
        let blank = crate::assets::RoutedImage {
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
        };
        Self {
            right_strip: blank.clone(),
            buttons: blank.clone(),
            wait_sheet: blank,
        }
    }

    /// Whether real generation chrome loaded — evidence reports surface
    /// the chromeless fallback honestly instead of hiding it.
    pub fn chromeless(&self) -> bool {
        self.right_strip.member_name.is_empty()
    }
}

/// Bottom-window-generation ADV window chrome. Two measured bindings of
/// the same msgWnd idiom share this struct:
///
/// **Kusari binding** (GPL 鎖 msgWnd.cpp InitMessageParts / BltMessage,
/// constants cross-verified against the retail kusari.exe binary's push
/// immediates): TEXTWINDOW frame strip + three MSGWNDBASE parts +
/// NAMEWINDOW + MSGCURSOR sheet, all 32bpp LGF out of GPARTS.PAK.
///
/// **Aruruu binding** (corpus-measured in this lane, evidence
/// aruruu-onboard-0001): the fan-disc generation ships the older unified
/// parts — MSGWNDMAIN.LGF is the whole window plate (800×178 in
/// routesmini, 800×110 in the launcher, bottom-anchored), NAMEFRAME.LGF
/// the speaker plate (174×55), MSGWAIT.LGF the wait-cursor sheet
/// (1020×34 rows). Same compositing idiom — window plate under the text
/// ink, speaker plate gated on the `<N>` armed state — one generation
/// earlier than Kusari's split parts.
///
/// The plate text surface itself is alpha-premultiplied-free per-pixel
/// alpha exactly like every other LGF, so compositing is the standard
/// alpha blend.
pub struct KusariWindowChrome {
    pub frame: RoutedImage,
    pub base1: RoutedImage,
    pub base2: RoutedImage,
    pub base3: RoutedImage,
    pub name_frame: RoutedImage,
    pub cursor: RoutedImage,
    /// Which binding loaded — the compositing geometry differs between
    /// generations (Kusari's multi-part assembly vs Aruruu's unified
    /// bottom-anchored plate).
    pub binding: BottomWindowBinding,
    /// Measured pixel dimensions of the window-plate part, used by the
    /// Aruruu compositor to bottom-anchor the plate.
    pub frame_width: u32,
    pub frame_height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomWindowBinding {
    /// Kusari multi-part assembly (TEXTWINDOW + MSGWNDBASE01..03).
    KusariParts,
    /// Aruruu unified plate (MSGWNDMAIN bottom-anchored).
    AruruuUnified,
    /// No binding parts resolved — chromeless degrade.
    Absent,
}

impl KusariWindowChrome {
    /// Load the window parts, generation-neutral across the two measured
    /// bindings: the Kusari part names probe first, then the Aruruu
    /// unified names. Every part is optional exactly like the GPL
    /// loadLGF miss path — a missing member degrades that part to
    /// nothing rather than failing the session.
    pub fn load(resources: &mut LeafResources) -> Self {
        let mut part = |member: &str| {
            crate::assets::read_image(resources, "GPARTS.PAK", member)
                .unwrap_or_else(|_| blank_part())
        };
        let kusari_frame = part("TEXTWINDOW.LGF");
        if !kusari_frame.member_name.is_empty() {
            let frame_width = kusari_frame.image.width;
            let frame_height = kusari_frame.image.height;
            return Self {
                frame: kusari_frame,
                base1: part("MSGWNDBASE01.LGF"),
                base2: part("MSGWNDBASE02.LGF"),
                base3: part("MSGWNDBASE03.LGF"),
                name_frame: part("NAMEWINDOW.LGF"),
                cursor: part("MSGCURSOR.LGF"),
                binding: BottomWindowBinding::KusariParts,
                frame_width,
                frame_height,
            };
        }
        let aruruu_frame = part("MSGWNDMAIN.LGF");
        if !aruruu_frame.member_name.is_empty() {
            let frame_width = aruruu_frame.image.width;
            let frame_height = aruruu_frame.image.height;
            return Self {
                frame: aruruu_frame,
                base1: blank_part(),
                base2: blank_part(),
                base3: blank_part(),
                name_frame: part("NAMEFRAME.LGF"),
                cursor: part("MSGWAIT.LGF"),
                binding: BottomWindowBinding::AruruuUnified,
                frame_width,
                frame_height,
            };
        }
        Self {
            frame: kusari_frame,
            base1: blank_part(),
            base2: blank_part(),
            base3: blank_part(),
            name_frame: blank_part(),
            cursor: blank_part(),
            binding: BottomWindowBinding::Absent,
            frame_width: 0,
            frame_height: 0,
        }
    }

    /// Whether the core pieces exist (evidence honesty, same contract as
    /// SystemImages::chromeless).
    pub fn present(&self) -> bool {
        !self.frame.member_name.is_empty()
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

// GPL BltMessage compositing geometry (retail-binary-verified):
//   msgFrame  TEXTWINDOW.LGF 678x140 at (offset.x+10, offset.y+116) = (10,456)
//   msgBase[0] MSGWNDBASE01 at (offset.x+0,   offset.y+0)   = (0,340)
//   msgBase[1] MSGWNDBASE02 at (offset.x+686, offset.y+0)   = (686,340)
//   msgBase[2] MSGWNDBASE03 at (offset.x+0,   offset.y+242) = (0,582)
//   nameFrame  NAMEWINDOW.LGF at (0,444); namePlate surface at (0,448)
//   wait cursor: msgCursor sheet, 48px frames, at (offset.x+624, offset.y+206)
//     = (624,546) — the resting position; the auto-read/skip variant rows
//     are evidence-documented but out of this lane's scope.
pub const KUSARI_FRAME_ORIGIN: (i32, i32) = (10, 456);
pub const KUSARI_BASE_OFFSETS: [(i32, i32); 3] = [(0, 340), (686, 340), (0, 582)];
pub const KUSARI_NAMEFRAME_ORIGIN: (i32, i32) = (0, 444);
pub const KUSARI_NAMEPLATE_ORIGIN: (i32, i32) = (0, 448);
pub const KUSARI_NAMEPLATE_TEXT_ORIGIN: (i32, i32) = (12, 448);
pub const KUSARI_CURSOR_ORIGIN: (i32, i32) = (624, 546);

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

/// GPL BltMessage chrome layer for the Kusari generation: frame strip,
/// base parts, and the name-frame — drawn UNDER the plate ink (the plate
/// text draws after this in composite order, matching the GPL blit order
/// where msgPlate is alpha-blended over the frame). The caller draws this
/// before text and the name plate after text. `speaker_armed` is the GPL
/// bName state: the name frame/plate alpha-fades out when no speaker is
/// armed (narration lines) — the fade itself is retail polish outside
/// this lane, so the frame keys visibility directly on the armed state.
pub fn draw_kusari_window_frame(
    frame: &mut FrameBuffer,
    chrome: &KusariWindowChrome,
    speaker_armed: bool,
) {
    if !chrome.present() {
        return;
    }
    match chrome.binding {
        BottomWindowBinding::KusariParts => {
            draw_image_whole(frame, &chrome.frame, KUSARI_FRAME_ORIGIN.0, KUSARI_FRAME_ORIGIN.1);
            draw_image_whole(frame, &chrome.base1, KUSARI_BASE_OFFSETS[0].0, KUSARI_BASE_OFFSETS[0].1);
            draw_image_whole(frame, &chrome.base2, KUSARI_BASE_OFFSETS[1].0, KUSARI_BASE_OFFSETS[1].1);
            draw_image_whole(frame, &chrome.base3, KUSARI_BASE_OFFSETS[2].0, KUSARI_BASE_OFFSETS[2].1);
            if speaker_armed {
                draw_image_whole(
                    frame,
                    &chrome.name_frame,
                    KUSARI_NAMEFRAME_ORIGIN.0,
                    KUSARI_NAMEFRAME_ORIGIN.1,
                );
            }
        }
        BottomWindowBinding::AruruuUnified => {
            // Aruruu unified binding, corpus-measured geometry: MSGWNDMAIN
            // is the full-width bottom window plate (800x178 routesmini /
            // 800x110 launcher) bottom-anchored at the viewport base;
            // NAMEFRAME (174x55) sits just above the plate's left edge.
            // The Kusari generation's GPL-documented msgWnd offset math
            // (msgWnd window y = 600 - plate height, nameplate just above
            // it) is the same idiom one generation earlier — this
            // generation simply never split the plate into parts.
            let plate_y = 600 - chrome.frame_height as i32;
            let plate_x = (800 - chrome.frame_width as i32) / 2;
            draw_image_whole(frame, &chrome.frame, plate_x, plate_y);
            if speaker_armed {
                draw_image_whole(frame, &chrome.name_frame, plate_x + 24, plate_y - 30);
            }
        }
        BottomWindowBinding::Absent => {}
    }
}

/// The animated wait cursor (GPL msgCursor sheet rows, 48px tall frames):
/// the row selects by time in the retail engine; this lane draws the
/// resting row-0 arrow plus the small underline strip (rows 0 and the
/// animated row selection is future calibration work — documented in the
/// lane evidence). Drawn only while the window holds at a stop.
pub fn draw_kusari_wait_cursor(frame: &mut FrameBuffer, chrome: &KusariWindowChrome) {
    if !chrome.present() || chrome.cursor.member_name.is_empty() {
        return;
    }
    // msgCursor sheet: 48 wide, 142 tall total; GPL draws rows 0..48 at
    // (624,546) — the row-0 resting arrow — plus the highlight strip rows
    // 48..62 alpha-pulsed. Lane scope: the resting arrow only.
    let sheet = &chrome.cursor;
    for y in 0..48i32.min(sheet.image.height as i32) {
        for x in 0..48i32.min(sheet.image.width as i32) {
            if let Some(pixel) = sheet.image.pixel(x as u32, y as u32) {
                if pixel[3] == 0 {
                    continue;
                }
                frame.blend_pixel(KUSARI_CURSOR_ORIGIN.0 + x, KUSARI_CURSOR_ORIGIN.1 + y, pixel);
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemDrawReport {
    pub strip_member: String,
    pub strip_origin: [i32; 2],
    pub panel_alpha_numerator: u32,
    pub panel_alpha_denominator: u32,
    pub buttons_drawn: Vec<String>,
    pub wait_member: Option<String>,
    pub wait_frame: Option<u32>,
    pub wait_origin: Option<[i32; 2]>,
}

impl SystemDrawReport {
    /// The keywait cursor belongs to the message surface, not the panel:
    /// even when the sidebar visibility mode draws no chrome, the cursor
    /// still composites exactly like the chromeful path.
    fn with_wait_cursor(
        mut self,
        frame: &mut FrameBuffer,
        images: &SystemImages,
        keywait_point: Option<[i32; 2]>,
        wait_frame: u32,
    ) -> Self {
        if let Some(point) = keywait_point {
            let frame_index = wait_frame.min(WAIT_FRAME_COUNT - 1);
            let source_left = frame_index * WAIT_FRAME_WIDTH;
            if source_left + WAIT_FRAME_WIDTH <= images.wait_sheet.image.width {
                draw_region(
                    frame,
                    &images.wait_sheet,
                    source_left,
                    0,
                    WAIT_FRAME_WIDTH,
                    WAIT_FRAME_HEIGHT,
                    point[0],
                    point[1],
                    false,
                );
                self.wait_member = Some(images.wait_sheet.member_name.clone());
                self.wait_origin = Some(point);
                self.wait_frame = Some(frame_index);
            }
        }
        self
    }
}

fn apply_panel_alpha(pixel: [u8; 4]) -> [u8; 4] {
    if pixel[3] == 0 {
        return pixel;
    }
    let alpha = (u32::from(pixel[3]) * SYSTEM_PANEL_ALPHA_NUMERATOR / SYSTEM_PANEL_ALPHA_DENOMINATOR) as u8;
    [pixel[0], pixel[1], pixel[2], alpha]
}

/// Panel alpha discipline per sidebar visibility type: `resting` applies
/// the INI transparent alpha only when the mode rests translucent or the
/// hover brightening is inactive. TYPE B hovers opaque by construction
/// (it is always opaque); TYPE A/C hover opaquely when the cursor is in
/// the strip. The hover brightening itself is the retail cursor-proximity
/// behavior — no fade animation is modeled (retail's fade is a polish
/// layer; state selection is the validated behavior).
fn alpha_for(visibility: SidebarVisibility, hovered: bool) -> Option<bool> {
    match visibility {
        // None: do not draw the panel at all.
        SidebarVisibility::AlwaysHidden => None,
        // Some(panel_alpha): draw; true applies the resting alpha
        // multiply, false draws opaque.
        SidebarVisibility::AlwaysOn => Some(false),
        SidebarVisibility::Translucent => Some(!hovered),
        SidebarVisibility::TransparentRest => {
            if hovered {
                Some(false)
            } else {
                None
            }
        }
    }
}

fn draw_region(
    frame: &mut FrameBuffer,
    image: &RoutedImage,
    source_left: u32,
    source_top: u32,
    width: u32,
    height: u32,
    dest_x: i32,
    dest_y: i32,
    panel_alpha: bool,
) {
    for y in 0..height {
        for x in 0..width {
            if let Some(pixel) = image.image.pixel(source_left + x, source_top + y) {
                if pixel[3] == 0 {
                    continue;
                }
                let pixel = if panel_alpha { apply_panel_alpha(pixel) } else { pixel };
                frame.blend_pixel(dest_x + x as i32, dest_y + y as i32, pixel);
            }
        }
    }
}

fn draw_button_alpha(frame: &mut FrameBuffer, image: &RoutedImage, spec: &ButtonSpec, panel_alpha: bool) {
    draw_region(
        frame,
        image,
        spec.source_x,
        spec.source_y,
        spec.width,
        spec.height,
        spec.dest_x,
        spec.dest_y,
        panel_alpha,
    );
}

/// Hover-state variant: the same destination cell sourced from the
/// sheet's hover column. Per the hover_source_x provenance note, the
/// hover/pressed column identities are a measured-layout best-selection
/// with documented uncertainty, not reversing-verified semantics.
fn draw_button_hover(frame: &mut FrameBuffer, image: &RoutedImage, spec: &ButtonSpec, panel_alpha: bool) {
    draw_region(
        frame,
        image,
        spec.hover_source_x(),
        spec.source_y,
        spec.width,
        spec.height,
        spec.dest_x,
        spec.dest_y,
        panel_alpha,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_system_chrome(
    frame: &mut FrameBuffer,
    images: &SystemImages,
    keywait_point: Option<[i32; 2]>,
    wait_frame: u32,
    visibility: SidebarVisibility,
    panel_hovered: bool,
    pointer: Option<(i32, i32)>,
) -> SystemDrawReport {
    let Some(panel_alpha) = alpha_for(visibility, panel_hovered) else {
        // TYPE D at all times, TYPE C at rest: the panel and its buttons
        // draw nothing. The wait cursor is plate-side ink, not panel
        // chrome — it still renders (retail hides the sidebar, not the
        // message surface).
        return SystemDrawReport {
            strip_member: String::new(),
            strip_origin: [0, 0],
            panel_alpha_numerator: 0,
            panel_alpha_denominator: SYSTEM_PANEL_ALPHA_DENOMINATOR,
            buttons_drawn: Vec::new(),
            wait_member: None,
            wait_frame: None,
            wait_origin: None,
        }
        .with_wait_cursor(frame, images, keywait_point, wait_frame);
    };
    let metadata_position = images.right_strip.image.position.unwrap_or((0, 0));
    let backing_width = images
        .right_strip
        .image
        .backing_size
        .map(|size| size.0)
        .unwrap_or(RIGHT_PANEL_BACKING_WIDTH);
    let strip_x = frame.width as i32 - backing_width as i32 + metadata_position.0 as i32;
    let strip_y = metadata_position.1 as i32;
    draw_region(
        frame,
        &images.right_strip,
        0,
        0,
        images.right_strip.image.width,
        images.right_strip.image.height,
        strip_x,
        strip_y,
        panel_alpha,
    );

    let mut buttons_drawn = Vec::new();
    for spec in SIDE_BUTTONS.iter() {
        // Hover-state art: the sheet's state columns composite when the
        // pointer sits inside the button's destination cell (retail's
        // per-button brighten; the sheet column identity is documented
        // in hover_source_x). The knobs are drag-controls whose resting
        // art is not part of the state family — resting only.
        let hovered = pointer
            .map(|(px, py)| {
                let [dx, dy, dw, dh] = spec.dest_rect();
                px >= dx && px < dx + dw && py >= dy && py < dy + dh
            })
            .unwrap_or(false);
        if hovered {
            draw_button_hover(frame, &images.buttons, spec, panel_alpha);
        } else {
            draw_button_alpha(frame, &images.buttons, spec, panel_alpha);
        }
        buttons_drawn.push(spec.name.to_string());
    }
    draw_button_alpha(frame, &images.buttons, &SCROLL_KNOB, panel_alpha);
    buttons_drawn.push(SCROLL_KNOB.name.to_string());
    draw_button_alpha(frame, &images.buttons, &BRIGHTNESS_KNOB, panel_alpha);
    buttons_drawn.push(BRIGHTNESS_KNOB.name.to_string());

    let mut wait_member = None;
    let mut wait_origin = None;
    let mut used_wait_frame = None;
    if let Some(point) = keywait_point {
        let frame_index = wait_frame.min(WAIT_FRAME_COUNT - 1);
        let source_left = frame_index * WAIT_FRAME_WIDTH;
        if source_left + WAIT_FRAME_WIDTH <= images.wait_sheet.image.width {
            draw_region(
                frame,
                &images.wait_sheet,
                source_left,
                0,
                WAIT_FRAME_WIDTH,
                WAIT_FRAME_HEIGHT,
                point[0],
                point[1],
                false,
            );
            wait_member = Some(images.wait_sheet.member_name.clone());
            wait_origin = Some(point);
            used_wait_frame = Some(frame_index);
        }
    }

    SystemDrawReport {
        strip_member: images.right_strip.member_name.clone(),
        strip_origin: [strip_x, strip_y],
        panel_alpha_numerator: SYSTEM_PANEL_ALPHA_NUMERATOR,
        panel_alpha_denominator: SYSTEM_PANEL_ALPHA_DENOMINATOR,
        buttons_drawn,
        wait_member,
        wait_frame: used_wait_frame,
        wait_origin,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_visibility_matrix_matches_the_retail_labels() {
        // TYPE A [USUALLY TRANSLUCENT]: resting alpha, opaque on hover.
        assert_eq!(alpha_for(SidebarVisibility::Translucent, false), Some(true));
        assert_eq!(alpha_for(SidebarVisibility::Translucent, true), Some(false));
        // TYPE B [ALWAYS APPEARS]: opaque regardless of hover.
        assert_eq!(alpha_for(SidebarVisibility::AlwaysOn, false), Some(false));
        assert_eq!(alpha_for(SidebarVisibility::AlwaysOn, true), Some(false));
        // TYPE C [USUALLY TRANSPARENT]: hidden at rest, opaque on hover.
        assert_eq!(alpha_for(SidebarVisibility::TransparentRest, false), None);
        assert_eq!(alpha_for(SidebarVisibility::TransparentRest, true), Some(false));
        // TYPE D [ALWAYS HIDES]: never drawn.
        assert_eq!(alpha_for(SidebarVisibility::AlwaysHidden, false), None);
        assert_eq!(alpha_for(SidebarVisibility::AlwaysHidden, true), None);
    }

    #[test]
    fn type_index_mapping_follows_the_row_order() {
        assert_eq!(SidebarVisibility::from_type_index(0), SidebarVisibility::Translucent);
        assert_eq!(SidebarVisibility::from_type_index(1), SidebarVisibility::AlwaysOn);
        assert_eq!(SidebarVisibility::from_type_index(2), SidebarVisibility::TransparentRest);
        assert_eq!(SidebarVisibility::from_type_index(3), SidebarVisibility::AlwaysHidden);
    }

    #[test]
    fn panel_hit_region_is_the_right_strip() {
        assert!(panel_contains(771, 800));
        assert!(panel_contains(799, 800));
        assert!(!panel_contains(767, 800));
        assert!(!panel_contains(400, 800));
    }

    #[test]
    fn hover_column_steps_one_cell_right() {
        let save = &SIDE_BUTTONS[2];
        assert_eq!(save.name, "save");
        assert_eq!(save.hover_source_x(), save.source_x + 21);
        let arrow = &SIDE_BUTTONS[0];
        assert_eq!(arrow.hover_source_x(), arrow.source_x + 15);
    }
}
