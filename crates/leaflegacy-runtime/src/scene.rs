use leaflegacy_core::Result;
use serde::Serialize;

use crate::assets::RoutedImage;
use crate::frame::{FrameBuffer, crop_rgba};

pub const BACKING_WIDTH: u32 = 880;
pub const BACKING_HEIGHT: u32 = 660;
pub const VIEWPORT_X: u32 = 40;
pub const VIEWPORT_Y: u32 = 30;
pub const VIEWPORT_WIDTH: u32 = 800;
pub const VIEWPORT_HEIGHT: u32 = 600;
pub const BITMAP_SLOT_COUNT: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl SceneRect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }
}

#[derive(Debug, Clone)]
pub struct BackgroundLayer {
    pub image: RoutedImage,
    pub cg_type: i32,
    pub bak_no: i32,
    pub bt_point: (i32, i32),
    pub bt_rect: SceneRect,
}

#[derive(Debug, Clone)]
pub struct BitmapLayer {
    pub image: RoutedImage,
    pub layer: i32,
    pub nuki: i32,
    pub dst_rect: SceneRect,
    pub src_rect: SceneRect,
    pub brightness: [u8; 3],
    pub alpha: f32,
    pub visible: bool,
}

impl BitmapLayer {
    pub fn new(image: RoutedImage, layer: i32, nuki: i32) -> Self {
        let width = image.image.width as i32;
        let height = image.image.height as i32;
        let (offset_x, offset_y) = image.image.position.unwrap_or((0, 0));
        let left = offset_x as i32;
        let top = offset_y as i32;
        Self {
            image,
            layer,
            nuki,
            dst_rect: SceneRect {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            src_rect: SceneRect {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            brightness: [128, 128, 128],
            alpha: 1.0,
            visible: true,
        }
    }
}

fn full_rect(width: u32, height: u32) -> SceneRect {
    SceneRect {
        left: 0,
        top: 0,
        right: width as i32,
        bottom: height as i32,
    }
}

pub const STCHAR_MAX: usize = 4;

/// GPL character in/out effect types (Routes-generation enum values).
pub const CHR_DIRECT: i32 = -1;
pub const CHR_FADE: i32 = 0;
pub const CHR_WAIT: i32 = 3;

/// GPL character locate anchors (EOprC param2 after normalization).
pub const CHR_LEFT: i32 = 0;
pub const CHR_CENTER: i32 = 1;
pub const CHR_RIGHT: i32 = 2;
pub const CHR_LL: i32 = 3;
pub const CHR_RR: i32 = 4;

/// One retail character slot — the mirror of GPL StdCharInf. Characters
/// occupy positional slots keyed by their script char_no; the visual state
/// covers the loaded pose image, the crossfade source image when a pose
/// change fades, the locate-resolved backing offset, and the virtual-ms
/// fade deadline shared by fade-in and fade-out animation.
///
/// Timing note: retail counts these deadlines on the wall clock through
/// timeGetTime; this engine runs the same semantics on virtual frame time,
/// which is the host-aligned wall clock at interactive frame rates.
#[derive(Debug, Clone)]
pub struct CharacterSlot {
    pub char_no: i32,
    pub pose: i32,
    pub locate: i32,
    pub layer: i32,
    /// The current pose image; None when the archive member is missing
    /// (GPL loadLGF failure still configures the slot — it just draws
    /// nothing).
    pub image: Option<RoutedImage>,
    /// Crossfade source for pose-change fades (GPL bak_colorBuf): the
    /// previous pose image and its backing offset.
    pub previous: Option<RoutedImage>,
    pub previous_offset: (i32, i32),
    /// Backing-canvas position resolved at display time: the BMP-carried
    /// position metadata plus the locate x adjustment, clamped non-negative
    /// exactly like c_disp.
    pub offset: (i32, i32),
    pub in_type: i32,
    pub out_type: i32,
    /// In-flight fade deadline in virtual ms (GPL look_cnt) and the fade
    /// duration it was armed with (look_max). Direction is carried by
    /// fade_out: in fades count alpha up, out fades count down and release
    /// the slot at completion.
    pub fade_deadline_ms: Option<f64>,
    pub fade_duration_ms: f64,
    pub fade_out: bool,
}

impl CharacterSlot {
    /// True while a fade deadline is still in flight at the given time.
    pub fn fade_active(&self, now_ms: f64) -> bool {
        matches!(self.fade_deadline_ms, Some(deadline) if deadline > now_ms)
    }

    /// GPL GetEffectStep alpha: linear progress of the in-flight fade in
    /// the fade's own direction. Fade-in counts up to opaque; fade-out
    /// counts down to transparent. Completed or absent fades are opaque.
    pub fn alpha_at(&self, now_ms: f64) -> f32 {
        let Some(deadline) = self.fade_deadline_ms else {
            return 1.0;
        };
        if self.fade_duration_ms <= 0.0 {
            return if self.fade_out { 0.0 } else { 1.0 };
        }
        let remaining = (deadline - now_ms).max(0.0);
        let down = (remaining / self.fade_duration_ms) as f32;
        if self.fade_out {
            down
        } else {
            1.0 - down
        }
    }
}

/// Per-pixel threshold mask for pattern transitions (GPL PtnFade). One byte
/// per pixel: low thresholds transition early, high thresholds late, as the
/// 0..0x1fe ramp sweeps across the transition duration.
#[derive(Debug, Clone)]
pub struct PatternMask {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

/// GPL g_disp background-transition state. The snapshot is the backing
/// composite captured at arm time (retail copies g_DibInf.colorBuf into
/// bak_backColorBuf before loading the new background); during the transition
/// window the backing renders as a blend of snapshot (old) and the live
/// composite (new) driven by virtual-frame elapsed time.
#[derive(Debug, Clone)]
pub struct SceneTransition {
    pub in_type: i32,
    pub start_ms: f64,
    pub duration_ms: f64,
    pub snapshot: FrameBuffer,
    pub pattern: Option<PatternMask>,
}

/// GPL SetBackFade state (ESC_FB). The from buffer is the screen at arm time (retail
/// bak_backColorBuf), the to buffer the brightness-scaled target left in
/// backColorBuf. After the deadline the target persists as the displayed
/// frame until a background redraw event clears it.
#[derive(Debug, Clone)]
pub struct ScreenFade {
    pub from: FrameBuffer,
    pub to: FrameBuffer,
    pub start_ms: f64,
    pub duration_ms: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SceneSummary {
    pub background: Option<String>,
    pub background_archive: Option<String>,
    pub background_rect: Option<[i32; 4]>,
    pub background_point: Option<[i32; 2]>,
    pub bitmap_slots: Vec<String>,
    pub tone_type: [i32; 2],
}

#[derive(Debug, Clone)]
pub struct SceneState {
    pub tone_type: [i32; 2],
    pub background: Option<BackgroundLayer>,
    pub bitmaps: Vec<Option<BitmapLayer>>,
    /// Retail character slots in positional order (GPL charInf[STCHAR_MAX]).
    pub characters: Vec<Option<CharacterSlot>>,
    pub unsupported_parameters: Vec<String>,
    pub transition: Option<SceneTransition>,
    pub screen_fade: Option<ScreenFade>,
    /// Retail bak_backColorBuf as left by the last ESC_FB; persists across
    /// fades so a following FB derives its target from it.
    pub fade_bak: Option<FrameBuffer>,
    /// Retail bgInf.in_type == _BAK_CFADE: set by FB, reset when a
    /// background transition completes.
    pub fade_cfade: bool,
}

impl Default for SceneState {
    fn default() -> Self {
        Self {
            tone_type: [0, 0],
            background: None,
            bitmaps: (0..BITMAP_SLOT_COUNT).map(|_| None).collect(),
            characters: (0..STCHAR_MAX).map(|_| None).collect(),
            unsupported_parameters: Vec::new(),
            transition: None,
            screen_fade: None,
            fade_bak: None,
            fade_cfade: false,
        }
    }
}

impl SceneState {
    pub fn set_tone_mode(&mut self, main: i32, sub: i32) {
        self.tone_type = [main, if sub == -1 { 0 } else { sub }];
    }

    pub fn clear_background(&mut self) {
        self.background = None;
    }

    pub fn set_background(
        &mut self,
        image: RoutedImage,
        cg_type: i32,
        bak_no: i32,
        x: i32,
        y: i32,
    ) {
        let width = image.image.width as i32;
        let height = image.image.height as i32;
        let bt_rect = SceneRect {
            left: x,
            top: y,
            right: width,
            bottom: height,
        };
        let mut bt_point = (0, 0);
        let visible_width = bt_rect.width();
        let visible_height = bt_rect.height();
        if BACKING_WIDTH as i32 > visible_width {
            bt_point.0 = (BACKING_WIDTH as i32 - visible_width) / 2;
        }
        if BACKING_HEIGHT as i32 > visible_height {
            bt_point.1 = (BACKING_HEIGHT as i32 - visible_height) / 2;
        }
        if cg_type == 1 || cg_type == 2 {
            bt_point = (VIEWPORT_X as i32, VIEWPORT_Y as i32);
        }
        self.background = Some(BackgroundLayer {
            image,
            cg_type,
            bak_no,
            bt_point,
            bt_rect,
        });
    }

    pub fn set_bitmap(&mut self, slot: usize, image: RoutedImage, layer: i32, nuki: i32) {
        if slot < BITMAP_SLOT_COUNT {
            self.bitmaps[slot] = Some(BitmapLayer::new(image, layer, nuki));
        }
    }

    pub fn reset_bitmap(&mut self, slot: usize) {
        if slot < BITMAP_SLOT_COUNT {
            self.bitmaps[slot] = None;
        }
    }

    pub fn reset_all_bitmaps(&mut self) {
        for slot in &mut self.bitmaps {
            *slot = None;
        }
    }

    pub fn bitmap_mut(&mut self, slot: usize) -> Option<&mut BitmapLayer> {
        self.bitmaps.get_mut(slot).and_then(Option::as_mut)
    }

    pub fn set_bitmap_pos(
        &mut self,
        slot: usize,
        dx: i32,
        dy: i32,
        sx: i32,
        sy: i32,
        width: i32,
        height: i32,
    ) {
        if let Some(bitmap) = self.bitmap_mut(slot) {
            bitmap.dst_rect = SceneRect {
                left: dx + VIEWPORT_X as i32,
                top: dy + VIEWPORT_Y as i32,
                right: dx + VIEWPORT_X as i32 + width,
                bottom: dy + VIEWPORT_Y as i32 + height,
            };
            bitmap.src_rect = SceneRect {
                left: sx,
                top: sy,
                right: sx + width,
                bottom: sy + height,
            };
        }
    }

    pub fn set_bitmap_move(&mut self, slot: usize, x: i32, y: i32) {
        if let Some(bitmap) = self.bitmap_mut(slot) {
            let width = bitmap.dst_rect.width();
            let height = bitmap.dst_rect.height();
            bitmap.dst_rect = SceneRect {
                left: x + VIEWPORT_X as i32,
                top: y + VIEWPORT_Y as i32,
                right: x + VIEWPORT_X as i32 + width,
                bottom: y + VIEWPORT_Y as i32 + height,
            };
        }
    }

    pub fn set_bitmap_zoom(&mut self, slot: usize, x: i32, y: i32, width: i32, height: i32) {
        if width <= 0 || height <= 0 {
            return;
        }
        if let Some(bitmap) = self.bitmap_mut(slot) {
            let image_width = bitmap.image.image.width as i32;
            let image_height = bitmap.image.image.height as i32;
            let mut dst = SceneRect {
                left: x + VIEWPORT_X as i32,
                top: y + VIEWPORT_Y as i32,
                right: x + VIEWPORT_X as i32 + width,
                bottom: y + VIEWPORT_Y as i32 + height,
            };
            let mut src = SceneRect {
                left: 0,
                top: 0,
                right: image_width,
                bottom: image_height,
            };
            if y < 0 {
                src.top = ((-y) as f32 / height as f32 * image_height as f32) as i32;
                dst.top = VIEWPORT_Y as i32;
            }
            if y + height > VIEWPORT_HEIGHT as i32 {
                src.bottom = ((1.0
                    - ((y + height) - VIEWPORT_HEIGHT as i32) as f32 / height as f32)
                    * image_height as f32) as i32;
                dst.bottom = (VIEWPORT_Y + VIEWPORT_HEIGHT) as i32;
            }
            if x < 0 {
                src.left = ((-x) as f32 / width as f32 * image_width as f32) as i32;
                dst.left = VIEWPORT_X as i32;
            }
            if x + width > VIEWPORT_WIDTH as i32 {
                src.right = ((1.0
                    - ((x + width) - VIEWPORT_WIDTH as i32) as f32 / width as f32)
                    * image_width as f32) as i32;
                dst.right = (VIEWPORT_X + VIEWPORT_WIDTH) as i32;
            }
            bitmap.dst_rect = dst;
            bitmap.src_rect = src;
        }
    }

    pub fn set_bitmap_bright(&mut self, slot: usize, r: i32, g: i32, b: i32) {
        if let Some(bitmap) = self.bitmap_mut(slot) {
            let g = if g == -1 { r } else { g };
            let b = if b == -1 { r } else { b };
            bitmap.brightness = [
                r.clamp(0, 255) as u8,
                g.clamp(0, 255) as u8,
                b.clamp(0, 255) as u8,
            ];
        }
    }

    pub fn set_bitmap_layer(&mut self, slot: usize, layer: i32) {
        if let Some(bitmap) = self.bitmap_mut(slot) {
            bitmap.layer = layer;
        }
    }

    pub fn set_bitmap_visible(&mut self, slot: usize, visible: bool) {
        if let Some(bitmap) = self.bitmap_mut(slot) {
            bitmap.visible = visible;
        }
    }

    pub fn set_bitmap_parameter(&mut self, slot: usize, parameter: i32, value: i32) {
        if parameter == 17 {
            if let Some(bitmap) = self.bitmap_mut(slot) {
                bitmap.alpha = (value as f32 / 256.0).clamp(0.0, 1.0);
            }
        } else {
            self.unsupported_parameters
                .push(format!("SetBmpParam kind {parameter}"));
        }
    }

    fn blend_source_pixel(frame: &mut FrameBuffer, x: i32, y: i32, pixel: [u8; 4], alpha_scale: f32) {
        if pixel[3] == 0 || alpha_scale <= 0.0 {
            return;
        }
        let alpha = (pixel[3] as f32 * alpha_scale).round().clamp(0.0, 255.0) as u8;
        frame.blend_pixel(x, y, [pixel[0], pixel[1], pixel[2], alpha]);
    }

    fn draw_image_rect(
        frame: &mut FrameBuffer,
        image: &RoutedImage,
        src: SceneRect,
        dst_x: i32,
        dst_y: i32,
        alpha_scale: f32,
    ) {
        for y in 0..src.height().max(0) {
            let source_y = src.top + y;
            if source_y < 0 || source_y >= image.image.height as i32 {
                continue;
            }
            for x in 0..src.width().max(0) {
                let source_x = src.left + x;
                if source_x < 0 || source_x >= image.image.width as i32 {
                    continue;
                }
                if let Some(pixel) = image.image.pixel(source_x as u32, source_y as u32) {
                    Self::blend_source_pixel(frame, dst_x + x, dst_y + y, pixel, alpha_scale);
                }
            }
        }
    }

    fn brightness_channel(input: u8, control: u8) -> u8 {
        if control <= 0x80 {
            let factor = if control < 0x80 {
                u32::from(control) * 2
            } else {
                255
            };
            (u32::from(input) * factor / 255) as u8
        } else {
            let factor = u32::from(control - 0x80) * 2;
            (u32::from(input) + (255 - u32::from(input)) * factor / 255).min(255) as u8
        }
    }

    fn draw_bitmap(frame: &mut FrameBuffer, bitmap: &BitmapLayer) {
        let src_width = bitmap.src_rect.width();
        let src_height = bitmap.src_rect.height();
        let dst_width = bitmap.dst_rect.width();
        let dst_height = bitmap.dst_rect.height();
        if src_width <= 0 || src_height <= 0 || dst_width <= 0 || dst_height <= 0 {
            return;
        }
        let xrange = 2048i64 * i64::from(src_width) / i64::from(dst_width);
        let yrange = 2048i64 * i64::from(src_height) / i64::from(dst_height);
        for y in 0..dst_height {
            let source_y = bitmap.src_rect.top + ((yrange * i64::from(y)) >> 11) as i32;
            if source_y < 0 || source_y >= bitmap.image.image.height as i32 {
                continue;
            }
            for x in 0..dst_width {
                let source_x = bitmap.src_rect.left + ((xrange * i64::from(x)) >> 11) as i32;
                if source_x < 0 || source_x >= bitmap.image.image.width as i32 {
                    continue;
                }
                if let Some(mut pixel) = bitmap.image.image.pixel(source_x as u32, source_y as u32) {
                    if bitmap.brightness != [128, 128, 128] {
                        pixel[0] = Self::brightness_channel(pixel[0], bitmap.brightness[0]);
                        pixel[1] = Self::brightness_channel(pixel[1], bitmap.brightness[1]);
                        pixel[2] = Self::brightness_channel(pixel[2], bitmap.brightness[2]);
                    }
                    Self::blend_source_pixel(
                        frame,
                        bitmap.dst_rect.left + x,
                        bitmap.dst_rect.top + y,
                        pixel,
                        bitmap.alpha,
                    );
                }
            }
        }
    }

    /// GPL c_disp character display. The image is preloaded by the caller
    /// (archive IO lives outside the scene); None mirrors a failed loadLGF,
    /// which still configures the slot but draws nothing. Returns true when
    /// the display state actually changed — same-pose/same-locate direct
    /// redisplays and drops on in-flight fades are no-ops exactly like the
    /// retail re-entrant c_disp.
    pub fn display_character(
        &mut self,
        char_no: i32,
        pose: i32,
        locate: i32,
        in_type: i32,
        layer: i32,
        frame_ms: f64,
        now_ms: f64,
        image: Option<RoutedImage>,
    ) -> bool {
        if char_no == 0 {
            return false;
        }
        // Existing-slot path. A fade-in still in flight swallows the
        // redisplay entirely: retail c_disp either keeps blocking (the
        // fire-and-forget SETCHAR case drops the instruction) or finalizes
        // the completed fade and consumes the instruction as its re-entry.
        if let Some(index) = self.char_slot_index(char_no) {
            let slot = self.characters[index].as_mut().expect("indexed slot");
            if slot.in_type == CHR_FADE && slot.fade_deadline_ms.is_some() {
                if slot.fade_deadline_ms.is_some_and(|deadline| deadline <= now_ms) {
                    slot.fade_deadline_ms = None;
                    slot.in_type = CHR_DIRECT;
                    slot.previous = None;
                }
                return false;
            }
            // Locate inheritance: non-WAIT redisplays keep the slot's
            // existing locate regardless of the passed parameter.
            let locate = if in_type != CHR_WAIT { slot.locate } else { locate };
            match in_type {
                CHR_FADE => {
                    slot.previous = slot.image.clone();
                    slot.previous_offset = slot.offset;
                }
                CHR_DIRECT | CHR_WAIT => {
                    if pose == slot.pose && locate == slot.locate {
                        return false;
                    }
                    slot.previous = None;
                }
                _ => {
                    slot.previous = None;
                }
            }
            self.configure_char_slot(index, char_no, pose, locate, in_type, layer, frame_ms, now_ms, image, false);
            return true;
        }
        // Fresh-slot path: scan slots 0..STCHAR_MAX-2 for the first empty
        // one and fall through to the final slot when all are occupied,
        // exactly like the retail loop bound.
        let mut index = STCHAR_MAX - 1;
        for candidate in 0..(STCHAR_MAX - 1) {
            if self.characters[candidate].is_none() {
                index = candidate;
                break;
            }
        }
        self.configure_char_slot(index, char_no, pose, locate, in_type, layer, frame_ms, now_ms, image, true);
        true
    }

    fn char_slot_index(&self, char_no: i32) -> Option<usize> {
        self.characters
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|slot| slot.char_no == char_no))
    }

    fn configure_char_slot(
        &mut self,
        index: usize,
        char_no: i32,
        pose: i32,
        locate: i32,
        in_type: i32,
        layer: i32,
        frame_ms: f64,
        now_ms: f64,
        image: Option<RoutedImage>,
        fresh: bool,
    ) {
        // Position: the BMP-carried metadata is the locate-anchor base; the
        // locate adjustment is additive exactly like c_disp's switch.
        let mut offset = image
            .as_ref()
            .and_then(|image| image.image.position)
            .map(|(x, y)| (x as i32, y as i32))
            .unwrap_or((0, 0));
        offset.0 += match locate {
            CHR_LL => -220 + 40,
            CHR_RR => 220 + 40,
            _ => (locate - 1) * 180 + 40,
        };
        if offset.1 < 0 {
            offset.1 = 0;
        }
        if offset.0 < 0 {
            offset.0 = 0;
        }
        // Only same-character redisplays carry the crossfade source forward;
        // overflow evictions and fresh slots start clean. The out_type is
        // preserved across redisplays exactly like retail — c_disp never
        // resets it, so a redisplay landing mid-fade-out keeps fading out.
        let prior = self.characters[index].take();
        let (previous, previous_offset, keep_layer, keep_out_type) = match (prior, fresh) {
            (Some(slot), false) => (slot.previous, slot.previous_offset, slot.layer, slot.out_type),
            (Some(_), true) => (None, (0, 0), layer, CHR_DIRECT),
            (None, _) => (None, (0, 0), layer, CHR_DIRECT),
        };
        // GPL re-arms fade deadlines for every type except DIRECT/WAIT/WAVE.
        let (deadline, duration) = match in_type {
            CHR_DIRECT | CHR_WAIT | 4 => (None, 0.0),
            _ => (Some(now_ms + frame_ms), frame_ms),
        };
        self.characters[index] = Some(CharacterSlot {
            char_no,
            pose,
            locate,
            layer: if fresh { layer } else { keep_layer },
            image,
            previous,
            previous_offset,
            offset,
            in_type,
            out_type: keep_out_type,
            fade_deadline_ms: deadline,
            fade_duration_ms: duration,
            fade_out: keep_out_type == CHR_FADE,
        });
    }

    /// GPL c_cls. Mutates the slot exactly like the retail first entry:
    /// absent characters are no-ops, DIRECT releases immediately, WAIT only
    /// stages the out_type, FADE arms the deadline — unless a fade is still
    /// in flight, in which case the existing deadline stands (retail does
    /// not re-arm over a nonzero look_cnt) and the character hard-cuts at
    /// the original deadline.
    pub fn clear_character(&mut self, char_no: i32, out_type: i32, frame_ms: f64, now_ms: f64) {
        let Some(index) = self.char_slot_index(char_no) else {
            return;
        };
        let slot = self.characters[index].as_mut().expect("indexed slot");
        slot.out_type = out_type;
        if out_type == CHR_WAIT {
            return;
        }
        if out_type == CHR_DIRECT {
            self.characters[index] = None;
            return;
        }
        if out_type == CHR_FADE {
            if slot.fade_deadline_ms.is_none() {
                slot.fade_duration_ms = frame_ms;
                slot.fade_deadline_ms = Some(now_ms + frame_ms);
            }
            slot.fade_out = true;
            if slot.fade_deadline_ms.is_some_and(|deadline| deadline <= now_ms) {
                self.characters[index] = None;
            }
        }
    }

    /// g_disp bak_clear=true: every character slot releases.
    pub fn release_all_characters(&mut self) {
        for slot in &mut self.characters {
            *slot = None;
        }
    }

    /// g_disp bak_clear=false (BC/BCT): WAIT-staged ins become visible,
    /// WAIT-staged outs release.
    pub fn resolve_wait_characters(&mut self) {
        for index in 0..STCHAR_MAX {
            let (reveal, release) = match &self.characters[index] {
                Some(slot) => (slot.in_type == CHR_WAIT, slot.out_type == CHR_WAIT),
                None => (false, false),
            };
            if release {
                self.characters[index] = None;
            } else if reveal {
                if let Some(slot) = self.characters[index].as_mut() {
                    slot.in_type = CHR_DIRECT;
                }
            }
        }
    }

    pub fn character_present(&self, char_no: i32) -> bool {
        self.char_slot_index(char_no).is_some()
    }

    /// waitChar pacing query: the in-flight fade-in deadline of the named
    /// character. GPL waitChar keys strictly on _CHR_FADE — slides and
    /// other animating types pass instantly here even though c_disp armed
    /// the same deadline for them.
    pub fn character_fade_in_deadline(&self, char_no: i32) -> Option<f64> {
        let index = self.char_slot_index(char_no)?;
        let slot = self.characters[index].as_ref().expect("indexed slot");
        if slot.in_type == CHR_FADE {
            slot.fade_deadline_ms
        } else {
            None
        }
    }

    /// c_disp re-entry pacing query: the deadline a blocking ESC_C polls.
    /// Unlike waitChar this covers every animating in_type — slides arm the
    /// deadline in the same c_disp default branch — and matches the GPL
    /// re-entrant poll that completes the instruction.
    pub fn character_display_deadline(&self, char_no: i32) -> Option<f64> {
        let index = self.char_slot_index(char_no)?;
        let slot = self.characters[index].as_ref().expect("indexed slot");
        if slot.in_type == CHR_DIRECT {
            return None;
        }
        slot.fade_deadline_ms
    }

    /// Fade-out deadline of the named character post-clear, for CR blocking.
    pub fn character_fade_out_deadline(&self, char_no: i32) -> Option<f64> {
        let index = self.char_slot_index(char_no)?;
        let slot = self.characters[index].as_ref().expect("indexed slot");
        if slot.fade_out {
            slot.fade_deadline_ms
        } else {
            None
        }
    }

    /// True while any character fade (in or out) is still animating — the
    /// composite cache bypass condition.
    pub fn character_fade_active(&self, now_ms: f64) -> bool {
        self.characters
            .iter()
            .flatten()
            .any(|slot| slot.fade_active(now_ms))
    }

    /// Release slots whose fade-out deadline has passed and settle in_type
    /// of completed fade-ins/slides to DIRECT. Mirrors the lazy completion
    /// retail performs through re-entrant polling; virtual-time deadlines
    /// make the flip deterministic. Returns true when state changed.
    pub fn expire_character_fades(&mut self, now_ms: f64) -> bool {
        let mut changed = false;
        for index in 0..STCHAR_MAX {
            let (release, settle) = match &self.characters[index] {
                Some(slot) => {
                    let passed = slot.fade_deadline_ms.is_some_and(|deadline| deadline <= now_ms);
                    if !passed {
                        (false, false)
                    } else if slot.fade_out {
                        (true, false)
                    } else {
                        (false, slot.in_type != CHR_DIRECT || slot.previous.is_some())
                    }
                }
                None => (false, false),
            };
            if release {
                self.characters[index] = None;
                changed = true;
            } else if settle {
                if let Some(slot) = self.characters[index].as_mut() {
                    slot.in_type = CHR_DIRECT;
                    slot.previous = None;
                    slot.fade_deadline_ms = None;
                }
                changed = true;
            }
        }
        changed
    }

    /// GPL drawChar: layer-outer (0..STCHAR_MAX), slot-inner, characters
    /// composite over the bitmap layers with per-pixel alpha scaled by the
    /// fade scalar. Slides and WAVE draw nothing in the Routes-generation
    /// switch — they pop visible when the deadline settles them to DIRECT.
    fn draw_characters(&self, backing: &mut FrameBuffer, now_ms: f64) {
        for layer in 0..STCHAR_MAX as i32 {
            for slot in self.characters.iter().flatten() {
                if slot.layer != layer {
                    continue;
                }
                if slot.out_type == CHR_FADE {
                    if slot.previous.is_none() {
                        if let Some(image) = &slot.image {
                            let alpha = slot.alpha_at(now_ms);
                            Self::draw_image_rect(
                                backing,
                                image,
                                full_rect(image.image.width, image.image.height),
                                slot.offset.0,
                                slot.offset.1,
                                alpha,
                            );
                        }
                    }
                    continue;
                }
                match slot.in_type {
                    CHR_WAIT => {}
                    CHR_FADE => {
                        let alpha = slot.alpha_at(now_ms);
                        match (&slot.previous, &slot.image) {
                            (None, Some(image)) => {
                                Self::draw_image_rect(
                                    backing,
                                    image,
                                    full_rect(image.image.width, image.image.height),
                                    slot.offset.0,
                                    slot.offset.1,
                                    alpha,
                                );
                            }
                            (Some(previous), _) => {
                                // Copy32_2to24A approximation: the two poses
                                // composite at complementary alphas; retail
                                // lerps both in one closed-lib pass, but the
                                // offsets are authored near-identical so the
                                // visual difference is sub-pixel.
                                Self::draw_image_rect(
                                    backing,
                                    previous,
                                    full_rect(previous.image.width, previous.image.height),
                                    slot.previous_offset.0,
                                    slot.previous_offset.1,
                                    1.0 - alpha,
                                );
                                if let Some(image) = &slot.image {
                                    Self::draw_image_rect(
                                        backing,
                                        image,
                                        full_rect(image.image.width, image.image.height),
                                        slot.offset.0,
                                        slot.offset.1,
                                        alpha,
                                    );
                                }
                            }
                            (None, None) => {}
                        }
                    }
                    CHR_DIRECT => {
                        if let Some(image) = &slot.image {
                            Self::draw_image_rect(
                                backing,
                                image,
                                full_rect(image.image.width, image.image.height),
                                slot.offset.0,
                                slot.offset.1,
                                1.0,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// GPL frame composition order: drawBG, bitmap layers (SetBmpDraw),
    /// then characters (drawChar) onto the backing before the viewport crop
    /// in drawBack. The timestamp drives character fade animation; scene
    /// mutations alone do not capture in-flight fades.
    pub fn composite_backing(&self, now_ms: f64) -> Result<FrameBuffer> {
        let mut backing = FrameBuffer::new(BACKING_WIDTH, BACKING_HEIGHT, [0, 0, 0, 255])?;
        if let Some(background) = &self.background {
            Self::draw_image_rect(
                &mut backing,
                &background.image,
                background.bt_rect,
                background.bt_point.0,
                background.bt_point.1,
                1.0,
            );
        }
        for layer in (0..BITMAP_SLOT_COUNT as i32).rev() {
            for bitmap in self.bitmaps.iter().flatten() {
                if bitmap.visible && bitmap.layer == layer {
                    Self::draw_bitmap(&mut backing, bitmap);
                }
            }
        }
        self.draw_characters(&mut backing, now_ms);
        Ok(backing)
    }

    /// Arm a background transition: snapshot the current backing composite
    /// exactly as retail copies the screen into bak_backColorBuf before the
    /// new background loads. The pattern mask is present only for in_type >= 40
    /// (GPL _BAK_PATTERN0); every other non-direct type renders as the
    /// plain crossfade in the Routes generation.
    pub fn arm_transition(
        &mut self,
        in_type: i32,
        start_ms: f64,
        duration_ms: f64,
        pattern: Option<PatternMask>,
    ) -> Result<()> {
        let snapshot = self.composite_backing_display(start_ms)?;
        self.transition = Some(SceneTransition {
            in_type,
            start_ms,
            duration_ms,
            snapshot,
            pattern,
        });
        Ok(())
    }

    /// What the screen currently shows (retail g_DibInf.colorBuf): the
    /// held or animating ESC_FB frame when one exists, otherwise the scene
    /// composite with any in-flight background transition.
    pub fn composite_backing_display(&self, now_ms: f64) -> Result<FrameBuffer> {
        if let Some(fade) = &self.screen_fade {
            let elapsed = (now_ms - fade.start_ms).max(0.0);
            if fade.duration_ms <= 0.0 || elapsed >= fade.duration_ms {
                return Ok(fade.to.clone());
            }
            let alpha = (255.0 * elapsed / fade.duration_ms).round().clamp(0.0, 255.0) as u32;
            let mut out = fade.to.clone();
            for index in 0..out.rgba.len() {
                if index % 4 == 3 {
                    continue;
                }
                let old_px = fade.from.rgba[index] as u32;
                let new_px = fade.to.rgba[index] as u32;
                out.rgba[index] = ((old_px * (255 - alpha) + new_px * alpha) / 255) as u8;
            }
            return Ok(out);
        }
        self.composite_backing_blended(now_ms)
    }

    /// GPL SetBackFade arming. First fade (not in CFADE): bak = screen,
    /// target = Bright(screen). While in CFADE: target = Bright(previous
    /// bak) and bak = screen — the stateful accumulation that lets a
    /// FB(128) restore the pre-flash scene after FB(255).
    pub fn arm_screen_fade(&mut self, r: i32, g: i32, b: i32, start_ms: f64, duration_ms: f64) -> Result<()> {
        let screen = self.composite_backing_display(start_ms)?;
        let source = match (&self.fade_bak, self.fade_cfade) {
            (Some(previous), true) => previous.clone(),
            _ => screen.clone(),
        };
        let control = [r.clamp(0, 255) as u8, g.clamp(0, 255) as u8, b.clamp(0, 255) as u8];
        let mut to = source;
        for pixel in to.rgba.chunks_exact_mut(4) {
            for channel in 0..3 {
                pixel[channel] = Self::brightness_channel(pixel[channel], control[channel]);
            }
        }
        self.fade_bak = Some(screen.clone());
        self.screen_fade = Some(ScreenFade { from: screen, to, start_ms, duration_ms });
        self.fade_cfade = true;
        Ok(())
    }

    pub fn screen_fade_active(&self, now_ms: f64) -> bool {
        self.screen_fade
            .as_ref()
            .is_some_and(|fade| now_ms < fade.start_ms + fade.duration_ms)
    }

    /// Retail bgFlag redraw: the next scene draw rebuilds backColorBuf from
    /// the background and drops any held fade target.
    pub fn clear_screen_fade(&mut self) {
        self.screen_fade = None;
    }

    /// True while a transition deadline has not yet passed at the given time.
    pub fn transition_active(&self, now_ms: f64) -> bool {
        match &self.transition {
            Some(tr) => now_ms < tr.start_ms + tr.duration_ms,
            None => false,
        }
    }

    /// Clear the transition once its deadline passes (mirrors retail's
    /// in_type reset to _BAK_DIRECT on completion).
    pub fn finish_transition_if_expired(&mut self, now_ms: f64) {
        if let Some(tr) = &self.transition {
            if now_ms >= tr.start_ms + tr.duration_ms {
                self.transition = None;
                self.fade_cfade = false;
            }
        }
    }

    /// GPL BltFast2/PtnFade blend of the pre-transition snapshot (old) and the
    /// live backing composite (new). Crossfade alpha ramps linearly over the
    /// duration; pattern fades sweep each pixel by its mask threshold.
    pub fn composite_backing_blended(&self, now_ms: f64) -> Result<FrameBuffer> {
        let fresh = self.composite_backing(now_ms)?;
        let Some(tr) = &self.transition else {
            return Ok(fresh);
        };
        let elapsed = (now_ms - tr.start_ms).max(0.0);
        let ratio = if tr.duration_ms > 0.0 {
            (elapsed / tr.duration_ms).min(1.0)
        } else {
            1.0
        };
        let width = fresh.width.min(tr.snapshot.width);
        let height = fresh.height.min(tr.snapshot.height);
        let mut out = fresh.clone();
        match &tr.pattern {
            None => {
                let alpha = (255.0 * ratio).round().clamp(0.0, 255.0) as u32;
                for y in 0..height as usize {
                    for x in 0..width as usize {
                        let index = (y * fresh.width as usize + x) * 4;
                        for channel in 0..3 {
                            let old_px = tr.snapshot.rgba[index + channel] as u32;
                            let new_px = fresh.rgba[index + channel] as u32;
                            out.rgba[index + channel] =
                                ((old_px * (255 - alpha) + new_px * alpha) / 255) as u8;
                        }
                    }
                }
            }
            Some(mask) => {
                let add = (0x1fe as f64 * ratio) as i64;
                for y in 0..height as usize {
                    // Retail f00XX masks are 800x600 viewport-sized bitmaps
                    // swept over the bg area: align the lookup to the
                    // viewport origin inside the backing, not the backing
                    // origin. Pixels outside the viewport keep the late
                    // threshold so the sweep finishes with the scene area.
                    let view_y = y as i64 - VIEWPORT_Y as i64;
                    let mask_y = (view_y.max(0) as u64 * mask.height as u64 / VIEWPORT_HEIGHT as u64) as usize;
                    for x in 0..width as usize {
                        let view_x = x as i64 - VIEWPORT_X as i64;
                        let mask_x = (view_x.max(0) as u64 * mask.width as u64 / VIEWPORT_WIDTH as u64) as usize;
                        let in_viewport = view_x >= 0 && view_y >= 0
                            && view_x < VIEWPORT_WIDTH as i64
                            && view_y < VIEWPORT_HEIGHT as i64;
                        let mask_byte = if in_viewport && mask_x < mask.width as usize && mask_y < mask.height as usize {
                            mask.bytes[mask_y * mask.width as usize + mask_x] as i64
                        } else {
                            0xff
                        };
                        let alpha = (add + mask_byte - 0xff).clamp(0, 0xff) as u32;
                        let index = (y * fresh.width as usize + x) * 4;
                        for channel in 0..3 {
                            let old_px = tr.snapshot.rgba[index + channel] as u32;
                            let new_px = fresh.rgba[index + channel] as u32;
                            out.rgba[index + channel] =
                                ((old_px * (255 - alpha) + new_px * alpha) / 255) as u8;
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn composite_viewport(&self, now_ms: f64) -> Result<FrameBuffer> {
        let backing = if self.screen_fade.is_some() {
            self.composite_backing_display(now_ms)?
        } else {
            self.composite_backing(now_ms)?
        };
        Self::crop_viewport(backing)
    }

    /// Viewport composite with any in-flight transition blend applied. The
    /// crop is identical to composite_viewport; only the backing differs.
    pub fn composite_viewport_blended(&self, now_ms: f64) -> Result<FrameBuffer> {
        let backing = self.composite_backing_display(now_ms)?;
        Self::crop_viewport(backing)
    }

    fn crop_viewport(backing: FrameBuffer) -> Result<FrameBuffer> {
        let rgba = crop_rgba(
            &backing.rgba,
            backing.width,
            backing.height,
            VIEWPORT_X,
            VIEWPORT_Y,
            VIEWPORT_WIDTH,
            VIEWPORT_HEIGHT,
        )?;
        Ok(FrameBuffer {
            width: VIEWPORT_WIDTH,
            height: VIEWPORT_HEIGHT,
            rgba,
        })
    }

    pub fn summary(&self) -> SceneSummary {
        SceneSummary {
            background: self
                .background
                .as_ref()
                .map(|background| background.image.member_name.clone()),
            background_archive: self
                .background
                .as_ref()
                .map(|background| background.image.archive_name.clone()),
            background_rect: self.background.as_ref().map(|background| {
                [
                    background.bt_rect.left,
                    background.bt_rect.top,
                    background.bt_rect.right,
                    background.bt_rect.bottom,
                ]
            }),
            background_point: self.background.as_ref().map(|background| {
                [background.bt_point.0, background.bt_point.1]
            }),
            bitmap_slots: self
                .bitmaps
                .iter()
                .enumerate()
                .filter_map(|(slot, bitmap)| {
                    bitmap.as_ref().map(|bitmap| {
                        format!(
                            "{slot}:{} layer={} alpha={:.3} dst={},{},{},{}",
                            bitmap.image.member_name,
                            bitmap.layer,
                            bitmap.alpha,
                            bitmap.dst_rect.left,
                            bitmap.dst_rect.top,
                            bitmap.dst_rect.right,
                            bitmap.dst_rect.bottom
                        )
                    })
                })
                .collect(),
            tone_type: self.tone_type,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_matches_routes_centered_control_semantics() {
        assert_eq!(SceneState::brightness_channel(200, 128), 200);
        assert_eq!(SceneState::brightness_channel(200, 0), 0);
        assert_eq!(SceneState::brightness_channel(200, 255), 254);
        assert_eq!(SceneState::brightness_channel(100, 64), 50);
    }

    fn solid_image(rgba: [u8; 4]) -> RoutedImage {
        let width = 880u32;
        let height = 660u32;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&rgba);
        }
        RoutedImage {
            archive_name: "test".into(),
            member_name: "test".into(),
            image: leaflegacy_formats::LeafBmpImage {
                width,
                height,
                rgba: pixels,
                bits_per_pixel: 32,
                bottom_up: false,
                position: None,
                backing_size: None,
                alpha_plane: false,
            },
        }
    }

    fn scene_with_background(rgba: [u8; 4]) -> SceneState {
        let mut scene = SceneState::default();
        scene.set_background(solid_image(rgba), 0, 0, 0, 0);
        scene
    }

    #[test]
    fn crossfade_ramps_linearly_over_the_deadline() {
        // GPL BltFast2: alpha = 0xff * elapsed/duration; out = old*(255-a) + new*a.
        let mut scene = scene_with_background([200, 100, 50, 255]);
        scene.arm_transition(1, 1000.0, 600.0, None).unwrap();
        scene.set_background(solid_image([0, 100, 200, 255]), 0, 0, 0, 0);
        let start = scene.composite_backing_blended(1000.0).unwrap();
        assert_eq!(start.rgba[0], 200, "zero elapsed is pure old content");
        let end = scene.composite_backing_blended(1600.0).unwrap();
        assert_eq!(end.rgba[0], 0, "full elapsed is pure new content");
        let mid = scene.composite_backing_blended(1300.0).unwrap();
        let red = mid.rgba[0];
        assert!((96..=104).contains(&red), "half-elapsed red ~100, got {red}");
        let blue = mid.rgba[2];
        assert!((120..=128).contains(&blue), "half-elapsed blue ~(50+200)/2=125, got {blue}");
    }

    #[test]
    fn pattern_mask_thresholds_order_the_sweep() {
        // GPL PtnFade: alpha = clamp(add + mask - 0xff, 0, 0xff) with
        // add = 0x1fe * elapsed/duration — high-mask pixels reach full alpha
        // first, so they lead the sweep into the new image.
        let mut scene = scene_with_background([255, 255, 255, 255]);
        // Masks are viewport-sized (800x600) and viewport-aligned inside the
        // backing: mask pixel (0,0) lands at backing (VIEWPORT_X, VIEWPORT_Y).
        let width = VIEWPORT_WIDTH;
        let height = VIEWPORT_HEIGHT;
        let mut bytes = vec![0x00u8; (width * height) as usize];
        bytes[0] = 0xff; // viewport top-left pixel leads the sweep
        scene
            .arm_transition(40, 1000.0, 600.0, Some(PatternMask { width, height, bytes }))
            .unwrap();
        scene.set_background(solid_image([0, 0, 0, 255]), 0, 0, 0, 0);
        // Halfway through: add = 0x1fe*0.5 = 255. The 0xff pixel:
        // alpha = 255 + 255 - 255 = 255 -> fully new (black). The 0x00 rest:
        // alpha = 255 + 0 - 255 = 0 -> still fully old (white).
        let lead_index = ((VIEWPORT_Y as usize * BACKING_WIDTH as usize) + VIEWPORT_X as usize) * 4;
        let rest_index = lead_index + 8;
        let mid = scene.composite_backing_blended(1300.0).unwrap();
        let lead = mid.rgba[lead_index];
        let rest = mid.rgba[rest_index];
        assert!(
            lead < rest,
            "high-threshold pixel leads the sweep: lead={lead} rest={rest}"
        );
        assert_eq!(lead, 0, "lead pixel fully transitioned at half sweep");
        assert_eq!(rest, 255, "rest of screen untouched at half sweep");
        let end = scene.composite_backing_blended(1600.0).unwrap();
        assert_eq!(end.rgba[lead_index], 0, "sweep completes to pure new content");
        assert_eq!(end.rgba[rest_index], 0, "sweep completes everywhere");
    }

    #[test]
    fn transition_expiry_restores_direct_compositing() {
        let mut scene = scene_with_background([255, 0, 0, 255]);
        scene.arm_transition(1, 1000.0, 600.0, None).unwrap();
        scene.set_background(solid_image([0, 0, 255, 255]), 0, 0, 0, 0);
        assert!(scene.transition_active(1500.0));
        assert!(!scene.transition_active(1600.0));
        scene.finish_transition_if_expired(1600.0);
        assert!(scene.transition.is_none());
        let frame = scene.composite_backing_blended(1601.0).unwrap();
        assert_eq!(frame.rgba[2], 255, "post-expiry renders pure new content");
    }

    #[test]
    fn screen_fade_flash_cycle_restores_original_scene() {
        let mut scene = scene_with_background([100, 50, 200, 255]);
        let base = scene.composite_backing_display(0.0).unwrap();
        scene.arm_screen_fade(255, 255, 255, 1000.0, 0.0).unwrap();
        let white = scene.composite_backing_display(1000.0).unwrap();
        assert!(white.rgba.chunks_exact(4).all(|p| p[..3].iter().all(|&c| c >= 254)));
        scene.arm_screen_fade(128, 128, 128, 1100.0, 0.0).unwrap();
        let restored = scene.composite_backing_display(1100.0).unwrap();
        assert_eq!(restored.rgba, base.rgba);
        scene.arm_screen_fade(255, 255, 255, 1200.0, 0.0).unwrap();
        let again = scene.composite_backing_display(1200.0).unwrap();
        assert!(again.rgba.chunks_exact(4).all(|p| p[..3].iter().all(|&c| c >= 254)));
    }

    #[test]
    fn screen_fade_ramps_and_clears_on_redraw() {
        let mut scene = scene_with_background([200, 200, 200, 255]);
        scene.arm_screen_fade(0, 0, 0, 1000.0, 600.0).unwrap();
        assert!(scene.screen_fade_active(1300.0));
        let mid = scene.composite_backing_display(1300.0).unwrap();
        let px = &mid.rgba[((BACKING_WIDTH * 10 + 10) * 4) as usize..][..3];
        assert!((i32::from(px[0]) - 100).abs() <= 2, "midpoint {px:?}");
        assert!(!scene.screen_fade_active(1600.0));
        let held = scene.composite_backing_display(2000.0).unwrap();
        assert_eq!(held.rgba[0], 0);
        scene.clear_screen_fade();
        let clean = scene.composite_backing_display(2000.0).unwrap();
        assert_eq!(clean.rgba[0], 200);
    }

    fn sprite_image(width: u32, height: u32, rgba: [u8; 4], position: Option<(u32, u32)>) -> RoutedImage {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.copy_from_slice(&rgba);
        }
        RoutedImage {
            archive_name: "GRP.PAK".into(),
            member_name: "c020000.bmp".into(),
            image: leaflegacy_formats::LeafBmpImage {
                width,
                height,
                rgba: pixels,
                bits_per_pixel: 32,
                bottom_up: false,
                position,
                backing_size: position.map(|_| (800, 660)),
                alpha_plane: false,
            },
        }
    }

    const CHR_FRAME: f64 = 1000.0 / 60.0;

    #[test]
    fn display_resolves_position_from_metadata_and_locate() {
        // GPL c_disp: offset starts at the BMP-carried position metadata;
        // the locate adjustment is additive — center(1) adds (1-1)*180+40.
        let mut scene = SceneState::default();
        let image = sprite_image(100, 200, [255, 0, 0, 255], Some((300, 60)));
        scene.display_character(2, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(image));
        let slot = scene.characters[0].as_ref().unwrap();
        assert_eq!(slot.offset, (340, 60));
        // left(0) subtracts 140: (0-1)*180+40 = -140
        let mut scene = SceneState::default();
        let image = sprite_image(100, 200, [255, 0, 0, 255], Some((300, 60)));
        scene.display_character(2, 0, CHR_LEFT, CHR_DIRECT, 0, 0.0, 0.0, Some(image));
        assert_eq!(scene.characters[0].as_ref().unwrap().offset, (160, 60));
        // LL adds -180 total; RR adds +260; negative x clamps to zero
        let mut scene = SceneState::default();
        let image = sprite_image(100, 200, [255, 0, 0, 255], Some((100, 60)));
        scene.display_character(2, 0, CHR_LL, CHR_DIRECT, 0, 0.0, 0.0, Some(image));
        assert_eq!(scene.characters[0].as_ref().unwrap().offset, (0, 60));
        let mut scene = SceneState::default();
        let image = sprite_image(100, 200, [255, 0, 0, 255], Some((300, 60)));
        scene.display_character(2, 0, CHR_RR, CHR_DIRECT, 0, 0.0, 0.0, Some(image));
        assert_eq!(scene.characters[0].as_ref().unwrap().offset, (560, 60));
    }

    #[test]
    fn redisplay_inherits_locate_and_layer_but_not_pose() {
        // GPL c_disp forces the slot's existing locate for non-WAIT
        // redisplays and never rewrites save.layer for known characters.
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_RIGHT, CHR_DIRECT, 2, 0.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        let first_offset = scene.characters[0].as_ref().unwrap().offset;
        // redisplay passing a different locate and layer: both are ignored
        scene.display_character(2, 1, CHR_LEFT, CHR_DIRECT, 0, 0.0, 100.0, Some(sprite_image(10, 10, [0, 255, 0, 255], Some((100, 50)))));
        let slot = scene.characters[0].as_ref().unwrap();
        assert_eq!(slot.locate, CHR_RIGHT);
        assert_eq!(slot.layer, 2);
        assert_eq!(slot.offset, first_offset);
        assert_eq!(slot.pose, 1);
    }

    #[test]
    fn same_pose_locate_direct_redisplay_is_noop() {
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        let before = scene.characters[0].clone();
        let changed = scene.display_character(2, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 100.0, Some(sprite_image(10, 10, [0, 255, 0, 255], Some((100, 50)))));
        assert!(!changed);
        let after = scene.characters[0].as_ref().unwrap();
        assert_eq!(after.image.as_ref().unwrap().image.rgba[1], before.as_ref().unwrap().image.as_ref().unwrap().image.rgba[1]);
    }

    #[test]
    fn pose_change_fade_stages_crossfade_source() {
        // GPL: bak_colorBuf = colorBuf — the departing pose crossfades into
        // the new one at complementary alphas.
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        scene.display_character(2, 1, CHR_CENTER, CHR_FADE, 0, 30.0 * CHR_FRAME, 100.0, Some(sprite_image(10, 10, [0, 255, 0, 255], Some((100, 50)))));
        let slot = scene.characters[0].as_ref().unwrap();
        assert!(slot.previous.is_some());
        assert_eq!(slot.previous.as_ref().unwrap().image.rgba[0], 255);
        assert_eq!(slot.image.as_ref().unwrap().image.rgba[1], 255);
        assert_eq!(slot.in_type, CHR_FADE);
        assert!((slot.fade_deadline_ms.unwrap() - (100.0 + 30.0 * CHR_FRAME)).abs() < 0.001);
    }

    #[test]
    fn redisplay_drops_while_fade_in_flies() {
        // GPL c_disp returns FALSE mid-fade — the fire-and-forget SETCHAR
        // case silently drops the redisplay.
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_CENTER, CHR_FADE, 0, 30.0 * CHR_FRAME, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        let changed = scene.display_character(2, 5, CHR_CENTER, CHR_FADE, 0, 30.0 * CHR_FRAME, 10.0, Some(sprite_image(10, 10, [0, 255, 0, 255], Some((100, 50)))));
        assert!(!changed);
        assert_eq!(scene.characters[0].as_ref().unwrap().pose, 0);
        // after the deadline the fade finalizes and the instruction is
        // still consumed — the redisplayed pose never applies
        let changed = scene.display_character(2, 5, CHR_CENTER, CHR_FADE, 0, 30.0 * CHR_FRAME, 30.0 * CHR_FRAME + 1.0, Some(sprite_image(10, 10, [0, 255, 0, 255], Some((100, 50)))));
        assert!(!changed);
        let slot = scene.characters[0].as_ref().unwrap();
        assert_eq!(slot.pose, 0);
        assert_eq!(slot.in_type, CHR_DIRECT);
    }

    #[test]
    fn overflow_evicts_the_final_slot() {
        // GPL scans slots 0..STCHAR_MAX-2 for the first empty one and falls
        // through to STCHAR_MAX-1 when every slot is occupied.
        let mut scene = SceneState::default();
        for char_no in 1..=4 {
            scene.display_character(char_no, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        }
        assert!(scene.characters.iter().all(|s| s.is_some()));
        // the fifth character lands in the final slot, evicting char 4
        scene.display_character(9, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        assert_eq!(scene.characters[3].as_ref().unwrap().char_no, 9);
        assert!(scene.characters[..3].iter().all(|s| s.is_some()));
    }

    #[test]
    fn clear_arms_fade_out_deadline_and_expire_releases() {
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        scene.clear_character(2, CHR_FADE, 30.0 * CHR_FRAME, 100.0);
        let slot = scene.characters[0].as_ref().unwrap();
        assert!(slot.fade_out);
        assert!((slot.fade_deadline_ms.unwrap() - (100.0 + 30.0 * CHR_FRAME)).abs() < 0.001);
        // still present mid-fade, released once the deadline passes
        assert!(!scene.expire_character_fades(100.0 + 15.0 * CHR_FRAME));
        assert!(scene.characters[0].is_some());
        assert!(scene.expire_character_fades(100.0 + 30.0 * CHR_FRAME + 1.0));
        assert!(scene.characters[0].is_none());
    }

    #[test]
    fn clear_does_not_rearm_over_in_flight_fade() {
        // GPL c_cls honors the existing nonzero look_cnt: a fade-in still
        // in flight keeps its original deadline and the character hard-cuts
        // when it passes instead of fading the full param2 duration.
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_CENTER, CHR_FADE, 0, 30.0 * CHR_FRAME, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        let in_deadline = scene.characters[0].as_ref().unwrap().fade_deadline_ms.unwrap();
        scene.clear_character(2, CHR_FADE, 45.0 * CHR_FRAME, 5.0);
        let slot = scene.characters[0].as_ref().unwrap();
        assert!((slot.fade_deadline_ms.unwrap() - in_deadline).abs() < 0.001);
        assert!(slot.fade_out);
    }

    #[test]
    fn character_alpha_ramps_linearly() {
        let mut scene = SceneState::default();
        scene.display_character(2, 0, CHR_CENTER, CHR_FADE, 0, 500.0, 0.0, Some(sprite_image(10, 10, [255, 0, 0, 255], Some((100, 50)))));
        let slot = scene.characters[0].clone().unwrap();
        assert!((slot.alpha_at(0.0) - 0.0).abs() < 0.01);
        assert!((slot.alpha_at(250.0) - 0.5).abs() < 0.01);
        assert!((slot.alpha_at(500.0) - 1.0).abs() < 0.01);
        assert!((slot.alpha_at(700.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn characters_composite_over_bitmaps_with_per_pixel_alpha() {
        // drawChar runs after SetBmpDraw: a semi-transparent sprite pixel
        // blends over the backing, and the fade scalar modulates it.
        let mut scene = scene_with_background([0, 0, 0, 255]);
        let mut sprite = sprite_image(4, 4, [200, 100, 50, 128], Some((100, 50)));
        // make alpha explicit — 50% coverage pixel
        scene.display_character(2, 0, CHR_CENTER, CHR_DIRECT, 0, 0.0, 0.0, Some(sprite_image(4, 4, [200, 100, 50, 128], Some((100, 50)))));
        let backing = scene.composite_backing(0.0).unwrap();
        // offset center: x = 100 + (1-1)*180+40 = 140, y = 50
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * backing.width + x) * 4) as usize;
            [backing.rgba[i], backing.rgba[i + 1], backing.rgba[i + 2], backing.rgba[i + 3]]
        };
        let blended = px(140, 50);
        // src-over: 200*0.5 + 0*0.5 = 100 (plus rounding)
        assert!((blended[0] as i32 - 100).abs() <= 2, "red channel {blended:?}");
        // outside the sprite the backing stays black
        assert_eq!(px(10, 10)[0], 0);
        sprite.image.rgba.clear();
    }

    #[test]
    fn wait_staged_characters_are_hidden_until_resolved() {
        let mut scene = scene_with_background([0, 0, 0, 255]);
        scene.display_character(2, 0, CHR_CENTER, CHR_WAIT, 0, 0.0, 0.0, Some(sprite_image(880, 660, [255, 0, 0, 255], Some((0, 0)))));
        let backing = scene.composite_backing(0.0).unwrap();
        // center locate pushes x to 40: sample well inside the coverage
        let inside = ((100 * 880 + 100) * 4) as usize;
        assert_eq!(backing.rgba[inside], 0, "WAIT-staged character must not draw");
        scene.resolve_wait_characters();
        let backing = scene.composite_backing(0.0).unwrap();
        assert!(backing.rgba[inside] > 200, "resolved character must draw");
    }

    #[test]
    fn slides_draw_nothing_then_pop_at_deadline() {
        // Routes-generation GPL drawChar has no slide cases — the character
        // is invisible for the slide duration and appears when the deadline
        // settles the slot to DIRECT.
        let mut scene = scene_with_background([0, 0, 0, 255]);
        scene.display_character(2, 0, CHR_CENTER, 1, 0, 30.0 * CHR_FRAME, 0.0, Some(sprite_image(880, 660, [255, 0, 0, 255], Some((0, 0)))));
        let inside = ((100 * 880 + 100) * 4) as usize;
        let backing = scene.composite_backing(100.0).unwrap();
        assert_eq!(backing.rgba[inside], 0, "slide-in must not draw mid-flight");
        scene.expire_character_fades(30.0 * CHR_FRAME + 1.0);
        let backing = scene.composite_backing(30.0 * CHR_FRAME + 2.0).unwrap();
        assert!(backing.rgba[inside] > 200, "slide pops visible after the deadline");
    }

}
