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
