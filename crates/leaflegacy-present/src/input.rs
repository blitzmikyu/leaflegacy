//! Platform-input to semantic-edge translation.
//!
//! The design's split: platform input arrives as host-neutral edges and
//! levels (a platform event source on Android, a scripted input track
//! headless); this module maps them onto the semantic input surface the
//! engine consumes. Modal authority stays in the engine — this module
//! only mirrors the routing shape the Godot host implements: while the
//! backlog is open, advance clicks are swallowed and up/down/cancel
//! scroll/close; while a choice is presented, advance interacts with
//! the choice rather than the text.
//!
//! VK-shaped semantics follow the piaradish VK-native model in spirit:
//! the platform-neutral surface here is named for what the ORIGINAL
//! engine consumed (keyboard keys, mouse buttons, pads), because the
//! retail generation's input semantics are defined in those terms.

/// One frame of raw platform input, already edge-detected by the
/// platform layer. "Edge" means pressed-this-frame; "held" means
/// currently down. All fields default false/idle; platforms populate
/// only what they can produce.
#[derive(Debug, Clone, Default)]
pub struct InputFrame {
    /// Advance/accept edges: confirm button, enter/space, left-click,
    /// single-finger tap — the sources differ per platform but they all
    /// mean the retail advance click.
    pub accept_edge: bool,
    /// Cancel edge (escape / pad cancel on Android). The two-finger tap
    /// is NOT a cancel — it is the backlog edge per the touch.rs gesture
    /// map; cancel inside the backlog closes it through the modal routing.
    pub cancel_edge: bool,
    /// Direction edges for backlog scroll and choice navigation.
    pub up_edge: bool,
    pub down_edge: bool,
    /// Held ctrl fast-forward (GPL data_skip): keyboard ctrl, or pad
    /// R1/L2 held per the Godot host's mapping.
    pub ctrl_skip_held: bool,
    /// Edge-toggle of the already-read skip mode (GPL ID_READSKIP):
    /// F5 on keyboard, pad select edge.
    pub read_skip_edge: bool,
    /// F1 backlog open/close edge, pad Y/L1, or the two-finger tap on
    /// Android (the touch.rs gesture map).
    pub backlog_edge: bool,
    /// System-menu open edge: right-click in the retail binding, the
    /// pad menu button, or the two-finger double-tap on Android.
    /// Opens/closes the engine-modal system screens
    /// (save/load/sidebar-option).
    pub menu_edge: bool,
    /// F2/F3 quicksave/quickload edges.
    pub save_edge: bool,
    pub load_edge: bool,
    /// Pointer state in engine-viewport coordinates (800x600 space)
    /// for choice hit-testing and hover highlight. `None` when the
    /// platform has no pointer or it is outside the surface.
    pub pointer: Option<PointerState>,
}

#[derive(Debug, Clone, Copy)]
pub struct PointerState {
    /// Viewport-space position (engine pixels, not platform pixels —
    /// the platform layer has already mapped through the presentation
    /// scale rect).
    pub x: f32,
    pub y: f32,
    /// Primary-button/touch-release edge for click semantics.
    pub click_edge: bool,
}

/// The semantic input one frame of platform input resolves to, given
/// the session's modal state. This is what the host applies to the
/// engine — and it is the exact contract surface an Android input
/// producer must reproduce.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SemanticInput {
    /// The advance click passed to `pump_frame`.
    pub click: bool,
    /// Skip surface to write through `set_skip_input` this frame.
    pub ctrl_skip: bool,
    pub read_skip_toggle: bool,
    /// When true the host must not treat accept as a text advance —
    /// the input was consumed by the backlog or choice interaction
    /// instead.
    pub consumed_by_modal: bool,
    /// Backlog open/scroll/close edges for this frame; the host feeds
    /// them to the engine's backlog interface.
    pub backlog_open_edge: bool,
    pub backlog_up: bool,
    pub backlog_down: bool,
    pub backlog_cancel: bool,
    /// Quicksave/quickload slot-1 edges.
    pub quicksave: bool,
    pub quickload: bool,
}

impl SemanticInput {
    /// Resolve raw platform input against the modal state. `backlog_open`
    /// is the engine-authoritative state probed through the FFI/session;
    /// `choice_presented` is the pump-event/phase fact. `menu_open` is the
    /// system-menu modal authority (the save/load/system screens): while
    /// open, advance clicks are swallowed exactly like the backlog modal —
    /// the screens are pointer-driven and the host routes pointer input
    /// into the engine's menu-input surface rather than this semantic
    /// struct, so the menu branch only needs to suppress the click.
    pub fn resolve(input: &InputFrame, backlog_open: bool, choice_presented: bool) -> Self {
        Self::resolve_with_menu(input, backlog_open, choice_presented, false)
    }

    /// The full modal matrix including the system-menu authority.
    pub fn resolve_with_menu(
        input: &InputFrame,
        backlog_open: bool,
        choice_presented: bool,
        menu_open: bool,
    ) -> Self {
        let mut out = SemanticInput {
            ctrl_skip: input.ctrl_skip_held,
            read_skip_toggle: input.read_skip_edge,
            ..SemanticInput::default()
        };
        if menu_open {
            out.consumed_by_modal = true;
            out.click = false;
            return out;
        }
        if backlog_open {
            // While the backlog display is open, input routes to it and
            // text advance is swallowed (GPL modal authority; the engine
            // additionally suspends advance internally).
            out.backlog_up = input.up_edge;
            out.backlog_down = input.down_edge;
            out.backlog_cancel = input.cancel_edge || input.backlog_edge;
            out.consumed_by_modal = true;
            out.click = false;
            return out;
        }
        if input.backlog_edge {
            out.backlog_open_edge = true;
        }
        out.quicksave = input.save_edge;
        out.quickload = input.load_edge;
        if choice_presented {
            // Choice interaction consumes the accept/pointer input; the
            // host's choice-handling layer (session_host) interprets
            // direction edges and click hit-tests against row rectangles.
            out.consumed_by_modal = true;
            out.click = false;
        } else {
            out.click = input.accept_edge || input.pointer.map(|p| p.click_edge).unwrap_or(false);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_becomes_click_outside_modals() {
        let input = InputFrame { accept_edge: true, ..Default::default() };
        let semantic = SemanticInput::resolve(&input, false, false);
        assert!(semantic.click);
        assert!(!semantic.consumed_by_modal);
    }

    #[test]
    fn backlog_swallows_advance() {
        let input = InputFrame { accept_edge: true, down_edge: true, ..Default::default() };
        let semantic = SemanticInput::resolve(&input, true, false);
        assert!(!semantic.click);
        assert!(semantic.consumed_by_modal);
        assert!(semantic.backlog_down);
    }

    #[test]
    fn choice_consumes_accept() {
        let input = InputFrame { accept_edge: true, ..Default::default() };
        let semantic = SemanticInput::resolve(&input, false, true);
        assert!(!semantic.click);
        assert!(semantic.consumed_by_modal);
    }

    #[test]
    fn backlog_cancel_edge_comes_from_cancel_or_f1() {
        let cancel = InputFrame { cancel_edge: true, ..Default::default() };
        assert!(SemanticInput::resolve(&cancel, true, false).backlog_cancel);
        let f1 = InputFrame { backlog_edge: true, ..Default::default() };
        assert!(SemanticInput::resolve(&f1, true, false).backlog_cancel);
    }

    #[test]
    fn skip_surface_passes_through_regardless_of_modals() {
        let input = InputFrame { ctrl_skip_held: true, read_skip_edge: true, ..Default::default() };
        let semantic = SemanticInput::resolve(&input, true, false);
        assert!(semantic.ctrl_skip);
        assert!(semantic.read_skip_toggle);
    }

    #[test]
    fn system_menu_swallows_advance() {
        let input = InputFrame { accept_edge: true, ..Default::default() };
        let semantic = SemanticInput::resolve_with_menu(&input, false, false, true);
        assert!(!semantic.click);
        assert!(semantic.consumed_by_modal);
        // closed menu passes the click through
        let semantic = SemanticInput::resolve_with_menu(&input, false, false, false);
        assert!(semantic.click);
    }
}
