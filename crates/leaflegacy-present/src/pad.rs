//! Gamepad input translation — the Rust port of the validated Godot host's
//! GamepadInput.cs semantics, feeding the platform-neutral InputFrame
//! surface of leaflegacy-present. Kept platform-agnostic and host-testable:
//! the Android Java layer delivers key/axis events; this module performs
//! the multi-source merge (dpad buttons + hat axes + left stick) and edge
//! synthesis including direction auto-repeat.
//!
//! Mapping (suite baseline of patch 0001, mirroring GamepadInput.cs):
//!   A / X / R2        confirm + advance
//!   B                 cancel / close backlog
//!   Y / L1            backlog open/close
//!   R1 / L2           ctrl-skip fast-forward (held)
//!   Select            read-skip mode toggle (edge)
//!   Start             system-menu open/cancel (the engine-modal screens)
//!   D-pad/stick/hat   directions (choice navigation + backlog scroll)

/// Android keycodes for the buttons this layer consumes (API-stable
/// constants from android.view.KeyEvent).
pub const KEYCODE_BUTTON_A: i32 = 96;
pub const KEYCODE_BUTTON_B: i32 = 97;
pub const KEYCODE_BUTTON_X: i32 = 99;
pub const KEYCODE_BUTTON_Y: i32 = 100;
pub const KEYCODE_BUTTON_L1: i32 = 102;
pub const KEYCODE_BUTTON_R1: i32 = 103;
pub const KEYCODE_BUTTON_SELECT: i32 = 109;
pub const KEYCODE_BUTTON_START: i32 = 108;
pub const KEYCODE_BUTTON_L2: i32 = 104;
pub const KEYCODE_BUTTON_R2: i32 = 105;
pub const KEYCODE_DPAD_UP: i32 = 19;
pub const KEYCODE_DPAD_DOWN: i32 = 20;
pub const KEYCODE_DPAD_LEFT: i32 = 21;
pub const KEYCODE_DPAD_RIGHT: i32 = 22;

/// MotionEvent axis constants consumed from the generic-motion lane.
pub const AXIS_X: i32 = 0;
pub const AXIS_Y: i32 = 1;
pub const AXIS_HAT_X: i32 = 15;
pub const AXIS_HAT_Y: i32 = 16;
pub const AXIS_LTRIGGER: i32 = 17;
pub const AXIS_RTRIGGER: i32 = 18;

const STICK_DEAD_ZONE: f32 = 0.45;
const HAT_THRESHOLD: f32 = 0.5;
const TRIGGER_THRESHOLD: f32 = 0.5;
const REPEAT_DELAY_FRAMES: u32 = 24; // ~400ms at 60fps
const REPEAT_INTERVAL_FRAMES: u32 = 6; // ~100ms at 60fps

/// Per-frame pad snapshot mirroring GamepadInput.Snapshot.
#[derive(Debug, Clone, Copy, Default)]
pub struct PadSnapshot {
    pub confirm_edge: bool,
    pub cancel_edge: bool,
    pub backlog_edge: bool,
    pub ctrl_skip_held: bool,
    pub read_skip_edge: bool,
    /// System-menu open edge (Start) — the binding the mapping table
    /// documented as the system-menu placeholder from the beginning.
    pub menu_edge: bool,
    pub up_edge: bool,
    pub down_edge: bool,
    pub up_held: bool,
    pub down_held: bool,
    pub any_activity: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Group {
    Confirm,
    Cancel,
    Backlog,
    CtrlSkip,
    ReadSkip,
    Menu,
}

/// The pad translation state. Feed events, snapshot once per host frame.
pub struct GamepadInput {
    held: std::collections::HashMap<Group, std::collections::HashSet<i64>>,
    dpad_up: bool,
    dpad_down: bool,
    dpad_left: bool,
    dpad_right: bool,
    stick_x: f32,
    stick_y: f32,
    hat_x: f32,
    hat_y: f32,
    dir_up: bool,
    dir_down: bool,
    dir_left: bool,
    dir_right: bool,
    prev_confirm: bool,
    prev_cancel: bool,
    prev_backlog: bool,
    prev_read_skip: bool,
    prev_menu: bool,
    prev_up: bool,
    prev_down: bool,
    prev_left: bool,
    prev_right: bool,
    up_held_frames: u32,
    down_held_frames: u32,
    left_held_frames: u32,
    right_held_frames: u32,
}

impl Default for GamepadInput {
    fn default() -> Self {
        Self::new()
    }
}

impl GamepadInput {
    pub fn new() -> Self {
        GamepadInput {
            held: std::collections::HashMap::new(),
            dpad_up: false,
            dpad_down: false,
            dpad_left: false,
            dpad_right: false,
            stick_x: 0.0,
            stick_y: 0.0,
            hat_x: 0.0,
            hat_y: 0.0,
            dir_up: false,
            dir_down: false,
            dir_left: false,
            dir_right: false,
            prev_confirm: false,
            prev_cancel: false,
            prev_backlog: false,
            prev_read_skip: false,
            prev_menu: false,
            prev_up: false,
            prev_down: false,
            prev_left: false,
            prev_right: false,
            up_held_frames: 0,
            down_held_frames: 0,
            left_held_frames: 0,
            right_held_frames: 0,
        }
    }

    fn set_contribution(&mut self, group: Group, contributor: i64, is_held: bool) {
        let members = self.held.entry(group).or_default();
        if is_held {
            members.insert(contributor);
        } else {
            members.remove(&contributor);
        }
    }

    fn group_held(&self, group: Group) -> bool {
        self.held.get(&group).map(|m| !m.is_empty()).unwrap_or(false)
    }

    /// Feed a key event. Returns true when the key is gamepad input this
    /// layer consumes. Non-pad keys (F-keys, volume) return false so the
    /// caller can route them to the keyboard lane.
    pub fn key_event(&mut self, keycode: i32, pressed: bool) -> bool {
        let contributor = keycode as i64;
        match keycode {
            KEYCODE_BUTTON_A | KEYCODE_BUTTON_X => {
                self.set_contribution(Group::Confirm, contributor, pressed);
                true
            }
            KEYCODE_BUTTON_B => {
                self.set_contribution(Group::Cancel, contributor, pressed);
                true
            }
            KEYCODE_BUTTON_Y | KEYCODE_BUTTON_L1 => {
                self.set_contribution(Group::Backlog, contributor, pressed);
                true
            }
            KEYCODE_BUTTON_R1 | KEYCODE_BUTTON_L2 => {
                // Some pads surface L2 as a digital button rather than an
                // axis — GamepadInput.cs treats it identically.
                self.set_contribution(Group::CtrlSkip, contributor, pressed);
                true
            }
            KEYCODE_BUTTON_SELECT => {
                self.set_contribution(Group::ReadSkip, contributor, pressed);
                true
            }
            KEYCODE_DPAD_UP => {
                self.dpad_up = pressed;
                self.refresh_directions();
                true
            }
            KEYCODE_DPAD_DOWN => {
                self.dpad_down = pressed;
                self.refresh_directions();
                true
            }
            KEYCODE_DPAD_LEFT => {
                self.dpad_left = pressed;
                self.refresh_directions();
                true
            }
            KEYCODE_DPAD_RIGHT => {
                self.dpad_right = pressed;
                self.refresh_directions();
                true
            }
            KEYCODE_BUTTON_START => {
                self.set_contribution(Group::Menu, contributor, pressed);
                true
            }
            _ => false,
        }
    }

    /// Feed one motion-axes sample (the Java layer batches all axes of one
    /// MotionEvent into a single call; devices merge by strongest
    /// deflection, which for a single user means last-writer-wins is fine).
    pub fn motion_event(
        &mut self,
        stick_x: f32,
        stick_y: f32,
        hat_x: f32,
        hat_y: f32,
        ltrigger: f32,
        rtrigger: f32,
    ) {
        self.stick_x = stick_x;
        self.stick_y = stick_y;
        self.hat_x = hat_x;
        self.hat_y = hat_y;
        self.set_contribution(Group::CtrlSkip, 1000 + AXIS_LTRIGGER as i64, ltrigger > TRIGGER_THRESHOLD);
        self.set_contribution(Group::Confirm, 1000 + AXIS_RTRIGGER as i64, rtrigger > TRIGGER_THRESHOLD);
        self.refresh_directions();
    }

    fn refresh_directions(&mut self) {
        self.dir_left = self.dpad_left || self.stick_x < -STICK_DEAD_ZONE || self.hat_x < -HAT_THRESHOLD;
        self.dir_right = self.dpad_right || self.stick_x > STICK_DEAD_ZONE || self.hat_x > HAT_THRESHOLD;
        // Screen-space Y: negative is up for both sticks and hats.
        self.dir_up = self.dpad_up || self.stick_y < -STICK_DEAD_ZONE || self.hat_y < -HAT_THRESHOLD;
        self.dir_down = self.dpad_down || self.stick_y > STICK_DEAD_ZONE || self.hat_y > HAT_THRESHOLD;
    }

    /// Snapshot the pad state for one host frame — call exactly once per
    /// pump iteration after all events for the frame have been fed.
    pub fn take_snapshot(&mut self) -> PadSnapshot {
        let confirm = self.group_held(Group::Confirm);
        let cancel = self.group_held(Group::Cancel);
        let backlog = self.group_held(Group::Backlog);
        let read_skip = self.group_held(Group::ReadSkip);
        let ctrl_skip = self.group_held(Group::CtrlSkip);
        let menu = self.group_held(Group::Menu);
        let up_edge = repeat_edge(self.dir_up, self.prev_up, &mut self.up_held_frames);
        let down_edge = repeat_edge(self.dir_down, self.prev_down, &mut self.down_held_frames);
        let _left_edge = repeat_edge(self.dir_left, self.prev_left, &mut self.left_held_frames);
        let _right_edge = repeat_edge(self.dir_right, self.prev_right, &mut self.right_held_frames);
        let snapshot = PadSnapshot {
            confirm_edge: confirm && !self.prev_confirm,
            cancel_edge: cancel && !self.prev_cancel,
            backlog_edge: backlog && !self.prev_backlog,
            ctrl_skip_held: ctrl_skip,
            read_skip_edge: read_skip && !self.prev_read_skip,
            menu_edge: menu && !self.prev_menu,
            up_edge,
            down_edge,
            up_held: self.dir_up,
            down_held: self.dir_down,
            any_activity: confirm || cancel || backlog || read_skip || ctrl_skip || menu
                || self.dir_up || self.dir_down || self.dir_left || self.dir_right,
        };
        self.prev_confirm = confirm;
        self.prev_cancel = cancel;
        self.prev_backlog = backlog;
        self.prev_read_skip = read_skip;
        self.prev_menu = menu;
        self.prev_up = self.dir_up;
        self.prev_down = self.dir_down;
        self.prev_left = self.dir_left;
        self.prev_right = self.dir_right;
        snapshot
    }
}

fn repeat_edge(held: bool, prev_held: bool, held_frames: &mut u32) -> bool {
    if !held {
        *held_frames = 0;
        return false;
    }
    if !prev_held {
        *held_frames = 1;
        return true;
    }
    *held_frames += 1;
    *held_frames >= REPEAT_DELAY_FRAMES
        && (*held_frames - REPEAT_DELAY_FRAMES) % REPEAT_INTERVAL_FRAMES == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirm_edges_once_per_press() {
        let mut pad = GamepadInput::new();
        pad.key_event(KEYCODE_BUTTON_A, true);
        assert!(pad.take_snapshot().confirm_edge);
        // Held across frames: no repeat on confirm.
        assert!(!pad.take_snapshot().confirm_edge);
        pad.key_event(KEYCODE_BUTTON_A, false);
        pad.take_snapshot();
        pad.key_event(KEYCODE_BUTTON_A, true);
        assert!(pad.take_snapshot().confirm_edge);
    }

    #[test]
    fn r1_hold_is_ctrl_skip_held() {
        let mut pad = GamepadInput::new();
        pad.key_event(KEYCODE_BUTTON_R1, true);
        let snap = pad.take_snapshot();
        assert!(snap.ctrl_skip_held);
        assert!(pad.take_snapshot().ctrl_skip_held);
        pad.key_event(KEYCODE_BUTTON_R1, false);
        assert!(!pad.take_snapshot().ctrl_skip_held);
    }

    #[test]
    fn l2_trigger_axis_contributes_ctrl_skip() {
        let mut pad = GamepadInput::new();
        pad.motion_event(0.0, 0.0, 0.0, 0.0, 0.8, 0.0);
        assert!(pad.take_snapshot().ctrl_skip_held);
        pad.motion_event(0.0, 0.0, 0.0, 0.0, 0.2, 0.0);
        assert!(!pad.take_snapshot().ctrl_skip_held);
    }

    #[test]
    fn r2_trigger_axis_contributes_confirm() {
        let mut pad = GamepadInput::new();
        pad.motion_event(0.0, 0.0, 0.0, 0.0, 0.0, 0.9);
        assert!(pad.take_snapshot().confirm_edge);
    }

    #[test]
    fn dpad_and_stick_merge_directions() {
        let mut pad = GamepadInput::new();
        pad.key_event(KEYCODE_DPAD_DOWN, true);
        assert!(pad.take_snapshot().down_edge);
        pad.key_event(KEYCODE_DPAD_DOWN, false);
        pad.take_snapshot(); // release frame: direction drops, prev state resyncs
        // Stick past deadzone carries the direction after dpad release —
        // a fresh edge because the logical direction fell in between.
        pad.motion_event(0.0, 0.7, 0.0, 0.0, 0.0, 0.0);
        let snap = pad.take_snapshot();
        assert!(snap.down_edge);
        assert!(snap.down_held);
    }

    #[test]
    fn hat_axes_drive_directions() {
        let mut pad = GamepadInput::new();
        pad.motion_event(0.0, 0.0, 0.0, -1.0, 0.0, 0.0);
        assert!(pad.take_snapshot().up_edge);
    }

    #[test]
    fn stick_inside_deadzone_is_idle() {
        let mut pad = GamepadInput::new();
        pad.motion_event(0.3, 0.3, 0.0, 0.0, 0.0, 0.0);
        let snap = pad.take_snapshot();
        assert!(!snap.up_edge && !snap.down_edge && !snap.any_activity);
    }

    #[test]
    fn direction_autorepeat_cadence() {
        let mut pad = GamepadInput::new();
        pad.key_event(KEYCODE_DPAD_DOWN, true);
        assert!(pad.take_snapshot().down_edge); // press edge, frame 1
        let mut repeat_frames = Vec::new();
        for frame in 2..60 {
            if pad.take_snapshot().down_edge {
                repeat_frames.push(frame);
            }
        }
        // First repeat at held_frames == 24 (frame 24 of the hold), then
        // every 6 frames: 24, 30, 36, 42, 48, 54.
        assert_eq!(repeat_frames, vec![24, 30, 36, 42, 48, 54]);
    }

    #[test]
    fn multi_contributor_group_needs_all_released() {
        let mut pad = GamepadInput::new();
        pad.key_event(KEYCODE_BUTTON_Y, true);
        assert!(pad.take_snapshot().backlog_edge); // the press edge
        pad.key_event(KEYCODE_BUTTON_L1, true);
        pad.key_event(KEYCODE_BUTTON_Y, false);
        // L1 still held: group remains continuously held, no new edge.
        assert!(!pad.take_snapshot().backlog_edge);
        pad.key_event(KEYCODE_BUTTON_L1, false);
        pad.take_snapshot();
        pad.key_event(KEYCODE_BUTTON_L1, true);
        assert!(pad.take_snapshot().backlog_edge);
    }

    #[test]
    fn start_produces_the_menu_edge() {
        let mut pad = GamepadInput::new();
        assert!(pad.key_event(KEYCODE_BUTTON_START, true));
        let snap = pad.take_snapshot();
        assert!(snap.menu_edge);
        assert!(snap.any_activity);
        // held start does not re-edge
        assert!(!pad.take_snapshot().menu_edge);
        pad.key_event(KEYCODE_BUTTON_START, false);
        pad.take_snapshot();
        pad.key_event(KEYCODE_BUTTON_START, true);
        assert!(pad.take_snapshot().menu_edge);
    }
}
