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

/// Kusari-generation ADV window chrome (GPL 鎖 msgWnd.cpp InitMessageParts /
/// BltMessage, constants cross-verified against the retail kusari.exe
/// binary's push immediates). Everything is 32bpp LGF out of GPARTS.PAK;
/// the plate text surface itself is alpha-premultiplied-free per-pixel
/// alpha exactly like every other LGF, so compositing is the standard
/// alpha blend.
pub struct KusariWindowChrome {
    pub frame: RoutedImage,
    pub base1: RoutedImage,
    pub base2: RoutedImage,
    pub base3: RoutedImage,
    pub name_frame: RoutedImage,
    pub cursor: RoutedImage,
}

impl KusariWindowChrome {
    /// Load the GPL window parts. Every part is optional exactly like the
    /// GPL loadLGF miss path — a missing member degrades that part to
    /// nothing rather than failing the session.
    pub fn load(resources: &mut LeafResources) -> Self {
        let mut part = |member: &str| {
            crate::assets::read_image(resources, "GPARTS.PAK", member)
                .unwrap_or_else(|_| blank_part())
        };
        Self {
            frame: part("TEXTWINDOW.LGF"),
            base1: part("MSGWNDBASE01.LGF"),
            base2: part("MSGWNDBASE02.LGF"),
            base3: part("MSGWNDBASE03.LGF"),
            name_frame: part("NAMEWINDOW.LGF"),
            cursor: part("MSGCURSOR.LGF"),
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

fn apply_panel_alpha(pixel: [u8; 4]) -> [u8; 4] {
    if pixel[3] == 0 {
        return pixel;
    }
    let alpha = (u32::from(pixel[3]) * SYSTEM_PANEL_ALPHA_NUMERATOR / SYSTEM_PANEL_ALPHA_DENOMINATOR) as u8;
    [pixel[0], pixel[1], pixel[2], alpha]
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

fn draw_button(frame: &mut FrameBuffer, image: &RoutedImage, spec: &ButtonSpec) {
    draw_region(
        frame,
        image,
        spec.source_x,
        spec.source_y,
        spec.width,
        spec.height,
        spec.dest_x,
        spec.dest_y,
        true,
    );
}

pub fn draw_system_chrome(
    frame: &mut FrameBuffer,
    images: &SystemImages,
    keywait_point: Option<[i32; 2]>,
    wait_frame: u32,
) -> SystemDrawReport {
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
        true,
    );

    let mut buttons_drawn = Vec::new();
    for spec in SIDE_BUTTONS.iter() {
        draw_button(frame, &images.buttons, spec);
        buttons_drawn.push(spec.name.to_string());
    }
    draw_button(frame, &images.buttons, &SCROLL_KNOB);
    buttons_drawn.push(SCROLL_KNOB.name.to_string());
    draw_button(frame, &images.buttons, &BRIGHTNESS_KNOB);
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
