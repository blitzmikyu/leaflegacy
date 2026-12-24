//! Platform-input production: winit keyboard/mouse events and gilrs
//! gamepad state mapped onto the platform-neutral `InputFrame` surface.
//!
//! Retail binding (mirroring the Android lane and the Godot host):
//!   enter / space / left-click    advance+accept
//!   escape                        cancel / backlog close
//!   ctrl (held)                   ctrl-skip fast-forward
//!   F5                            read-skip toggle
//!   F1                            backlog open/close
//!   F2 / F3                       quicksave / quickload slot 1
//!   up / down arrows              choice navigation, backlog scroll
//!
//! Edge discipline: winit delivers pressed/released transitions; this
//! module holds the pressed-edge surface for exactly one frame (the
//! event loop drains it at pump time), while held keys track level
//! state. Gamepad input routes through the shared `GamepadInput`
//! translation layer in leaflegacy-present — gilrs button/axis events
//! feed the same keycode-shaped surface the Android lane validates.

use leaflegacy_present::input::{InputFrame, PointerState};
use leaflegacy_present::pad::GamepadInput;
use winit::event::{ElementState, MouseButton};
use winit::keyboard::{KeyCode, PhysicalKey};

/// Keyboard/mouse input accumulator. The event loop feeds events as
/// they arrive and drains one InputFrame per pump; edges set during the
/// frame are consumed exactly once, matching the Android lane's
/// pending-event queue discipline.
#[derive(Default)]
pub struct DesktopInput {
    // Held-level state.
    ctrl_held: bool,
    // Edge latches (cleared on drain).
    accept_edge: bool,
    cancel_edge: bool,
    up_edge: bool,
    down_edge: bool,
    read_skip_edge: bool,
    backlog_edge: bool,
    menu_edge: bool,
    save_edge: bool,
    load_edge: bool,
    // Pointer state in window pixels; mapping into engine-viewport
    // coordinates happens at drain time against the scale rect.
    pointer_pos: Option<(f32, f32)>,
    pointer_click_edge: bool,
}

impl DesktopInput {
    /// Feed one winit keyboard event. Returns true when the key is one
    /// this host consumes.
    pub fn key_event(&mut self, key: &PhysicalKey, state: ElementState) -> bool {
        let pressed = state == ElementState::Pressed;
        match key {
            PhysicalKey::Code(KeyCode::ControlLeft) | PhysicalKey::Code(KeyCode::ControlRight) => {
                self.ctrl_held = pressed;
                true
            }
            PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::Space) => {
                if pressed {
                    self.accept_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::Escape) => {
                if pressed {
                    self.cancel_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::ArrowUp) => {
                if pressed {
                    self.up_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::ArrowDown) => {
                if pressed {
                    self.down_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::F1) => {
                if pressed {
                    self.backlog_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::F2) => {
                if pressed {
                    self.save_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::F3) => {
                if pressed {
                    self.load_edge = true;
                }
                true
            }
            PhysicalKey::Code(KeyCode::F5) => {
                if pressed {
                    self.read_skip_edge = true;
                }
                true
            }
            _ => false,
        }
    }

    /// Feed mouse motion in window pixel coordinates.
    pub fn mouse_moved(&mut self, x: f32, y: f32) {
        self.pointer_pos = Some((x, y));
    }

    /// Feed a mouse button transition.
    pub fn mouse_button(&mut self, button: MouseButton, state: ElementState) {
        if button == MouseButton::Left && state == ElementState::Pressed {
            self.pointer_click_edge = true;
        }
        // Retail binding: right-click is the system-menu open/cancel
        // edge (the retail engine's RClick system-menu invocation).
        if button == MouseButton::Right && state == ElementState::Pressed {
            self.menu_edge = true;
        }
    }

    /// Drain the accumulated input into one InputFrame, mapping the
    /// pointer through the presentation scale rect. `rect` is
    /// (dst_x, dst_y, dst_w, dst_h) in window pixels of the 800x600
    /// engine viewport presentation area.
    pub fn drain(&mut self, rect: (u32, u32, u32, u32)) -> InputFrame {
        let frame = InputFrame {
            accept_edge: self.accept_edge,
            cancel_edge: self.cancel_edge,
            up_edge: self.up_edge,
            down_edge: self.down_edge,
            ctrl_skip_held: self.ctrl_held,
            read_skip_edge: self.read_skip_edge,
            backlog_edge: self.backlog_edge,
            menu_edge: self.menu_edge,
            save_edge: self.save_edge,
            load_edge: self.load_edge,
            pointer: self.map_pointer(rect),
        };
        // Clear edge latches — held levels persist.
        self.accept_edge = false;
        self.cancel_edge = false;
        self.up_edge = false;
        self.down_edge = false;
        self.read_skip_edge = false;
        self.backlog_edge = false;
        self.menu_edge = false;
        self.save_edge = false;
        self.load_edge = false;
        self.pointer_click_edge = false;
        frame
    }

    fn map_pointer(&self, rect: (u32, u32, u32, u32)) -> Option<PointerState> {
        let (wx, wy) = self.pointer_pos?;
        let (dx, dy, dw, dh) = rect;
        // Map window pixels into engine-viewport coordinates; outside
        // the presentation rect the pointer is None (letterbox clicks
        // must not hit-test).
        let rx = wx - dx as f32;
        let ry = wy - dy as f32;
        if rx >= 0.0 && ry >= 0.0 && rx < dw as f32 && ry < dh as f32 && dw > 0 && dh > 0 {
            let ex = rx * 800.0 / dw as f32;
            let ey = ry * 600.0 / dh as f32;
            Some(PointerState {
                x: ex,
                y: ey,
                click_edge: self.pointer_click_edge,
            })
        } else {
            None
        }
    }
}

/// gilrs → GamepadInput bridge. Standard-layout mapping:
///   South(A/cross) / West(X/square)  → confirm   (KEYCODE_BUTTON_A/X)
///   East(B/circle)                   → cancel    (KEYCODE_BUTTON_B)
///   North(Y/triangle) / LeftTrigger  → backlog   (KEYCODE_BUTTON_Y/L1)
///   RightTrigger / LeftTrigger2      → ctrl-skip (KEYCODE_BUTTON_R1/L2)
///   Select                           → read-skip (KEYCODE_BUTTON_SELECT)
///   DPad                             → directions
/// Feeding the shared layer the Android-keycode-shaped surface it was
/// validated against reuses the multi-contributor/repeat logic verbatim.
pub struct GilrsPad {
    pub inner: GamepadInput,
    /// Current analog axis state: [stick_x, stick_y, l2, r2, hat_x, hat_y].
    /// gilrs delivers one axis per event while the shared layer samples
    /// atomically, so the bridge accumulates and re-samples the batch.
    axes: [f32; 6],
}

impl Default for GilrsPad {
    fn default() -> Self {
        Self::new()
    }
}

impl GilrsPad {
    pub fn new() -> Self {
        GilrsPad {
            inner: GamepadInput::new(),
            axes: [0.0; 6],
        }
    }

    /// Translate one gilrs event into the shared pad layer's surface.
    pub fn feed_event(&mut self, event: &gilrs::Event) {
        use gilrs::EventType;
        match &event.event {
            EventType::ButtonPressed(button, _) => self.feed_button(*button, true),
            EventType::ButtonReleased(button, _) => self.feed_button(*button, false),
            EventType::AxisChanged(axis, value, _) => {
                match axis {
                    gilrs::Axis::LeftStickX => self.axes[0] = *value,
                    gilrs::Axis::LeftStickY => self.axes[1] = *value,
                    gilrs::Axis::LeftZ => self.axes[2] = *value, // L2 analog
                    gilrs::Axis::RightZ => self.axes[3] = *value, // R2 analog
                    gilrs::Axis::DPadX => self.axes[4] = *value,
                    gilrs::Axis::DPadY => self.axes[5] = *value,
                    _ => {}
                }
                self.inner.motion_event(
                    self.axes[0],
                    -self.axes[1], // gilrs stick Y is up-positive; Android space is down-positive
                    self.axes[4],
                    self.axes[5],
                    normalize_trigger(self.axes[2]),
                    normalize_trigger(self.axes[3]),
                );
            }
            _ => {}
        }
    }

    fn feed_button(&mut self, button: gilrs::Button, pressed: bool) {
        use leaflegacy_present::pad::*;
        let keycode = match button {
            gilrs::Button::South => Some(KEYCODE_BUTTON_A),
            gilrs::Button::West => Some(KEYCODE_BUTTON_X),
            gilrs::Button::East => Some(KEYCODE_BUTTON_B),
            gilrs::Button::North => Some(KEYCODE_BUTTON_Y),
            gilrs::Button::LeftTrigger => Some(KEYCODE_BUTTON_L1),
            gilrs::Button::RightTrigger => Some(KEYCODE_BUTTON_R1),
            gilrs::Button::LeftTrigger2 => Some(KEYCODE_BUTTON_L2),
            gilrs::Button::RightTrigger2 => Some(KEYCODE_BUTTON_R2),
            gilrs::Button::Select => Some(KEYCODE_BUTTON_SELECT),
            gilrs::Button::Start => Some(KEYCODE_BUTTON_START),
            gilrs::Button::DPadUp => Some(KEYCODE_DPAD_UP),
            gilrs::Button::DPadDown => Some(KEYCODE_DPAD_DOWN),
            gilrs::Button::DPadLeft => Some(KEYCODE_DPAD_LEFT),
            gilrs::Button::DPadRight => Some(KEYCODE_DPAD_RIGHT),
            _ => None,
        };
        if let Some(code) = keycode {
            self.inner.key_event(code, pressed);
        }
    }

    /// Sample one frame of pad state — call exactly once per pump after
    /// all events for the frame have been fed.
    pub fn take_snapshot(&mut self) -> leaflegacy_present::pad::PadSnapshot {
        self.inner.take_snapshot()
    }
}

/// gilrs trigger axes range -1..1 on some backends, 0..1 on others;
/// the shared layer expects 0..1 with the 0.5 threshold.
fn normalize_trigger(raw: f32) -> f32 {
    ((raw + 1.0) / 2.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_produces_accept_edge_once() {
        let mut input = DesktopInput::default();
        input.key_event(&PhysicalKey::Code(KeyCode::Enter), ElementState::Pressed);
        let frame = input.drain((0, 0, 800, 600));
        assert!(frame.accept_edge);
        let frame2 = input.drain((0, 0, 800, 600));
        assert!(!frame2.accept_edge);
    }

    #[test]
    fn ctrl_is_held_level_not_edge() {
        let mut input = DesktopInput::default();
        input.key_event(&PhysicalKey::Code(KeyCode::ControlLeft), ElementState::Pressed);
        assert!(input.drain((0, 0, 800, 600)).ctrl_skip_held);
        assert!(input.drain((0, 0, 800, 600)).ctrl_skip_held);
        input.key_event(&PhysicalKey::Code(KeyCode::ControlLeft), ElementState::Released);
        assert!(!input.drain((0, 0, 800, 600)).ctrl_skip_held);
    }

    #[test]
    fn pointer_maps_through_scale_rect() {
        let mut input = DesktopInput::default();
        // 1600x1200 window, fit rect is the whole window (4:3 matches).
        input.mouse_moved(800.0, 600.0); // center
        let frame = input.drain((0, 0, 1600, 1200));
        let pointer = frame.pointer.expect("pointer inside rect");
        assert!((pointer.x - 400.0).abs() < 0.5);
        assert!((pointer.y - 300.0).abs() < 0.5);
    }

    #[test]
    fn letterbox_pointer_is_none() {
        let mut input = DesktopInput::default();
        // 1920x1080 fit of 800x600: rect is x=240..1680 (1440 wide).
        input.mouse_moved(100.0, 540.0); // in the left letterbox
        let frame = input.drain((240, 0, 1440, 1080));
        assert!(frame.pointer.is_none());
    }

    #[test]
    fn click_edge_consumed_once() {
        let mut input = DesktopInput::default();
        input.mouse_moved(400.0, 300.0);
        input.mouse_button(MouseButton::Left, ElementState::Pressed);
        let frame = input.drain((0, 0, 800, 600));
        assert!(frame.pointer.unwrap().click_edge);
        let frame2 = input.drain((0, 0, 800, 600));
        assert!(!frame2.pointer.unwrap().click_edge);
    }
}
