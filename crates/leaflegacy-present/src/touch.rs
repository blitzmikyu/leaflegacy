//! Touch-gesture disambiguation — the platform-neutral recognizer for the
//! Android touch lane, feeding resolved semantic gesture edges into
//! `InputFrame`.
//!
//! Gesture map (the suite-aligned contract, 2026-12-24 alignment lane):
//!
//! | Gesture                  | Semantic surface                        |
//! |--------------------------|-----------------------------------------|
//! | single-finger tap        | pointer click — advance/confirm/choice  |
//! | two-finger tap           | `backlog_edge` — backlog open/close     |
//! | two-finger double-tap    | `menu_edge` — system menu open/cancel   |
//! | two-finger vertical drag | `up_edge`/`down_edge` wheel notches     |
//!
//! Semantics reference (in order of authority):
//! 1. User direction: "double tap 2 fingers for right menu" — the
//!    two-finger DOUBLE tap is the system-menu path, the touch analog of
//!    the retail right-click desktop binding (and the BGI shell's
//!    two-finger right-click menu UX in feel).
//! 2. The Godot-era Main.cs muscle memory: two fingers landing together
//!    toggled the backlog — preserved here as the two-finger single tap.
//! 3. The BGI host shell (GameActivity.java): a two-finger vertical drag
//!    is a wheel — the backlog scroll input. Same direction convention
//!    (fingers moving down scroll up, like a wheel turned up) and the
//!    same notch-travel shape.
//!
//! The deferred-resolution design: a clean two-finger tap does NOT fire
//! the backlog edge at release — it fires when the double-tap window
//! expires without a follow-up tap (or is displaced by an unrelated
//! gesture). The cost is ≤300 ms of latency on the backlog open; the
//! benefit is that the double-tap menu path never flashes the backlog
//! open first — which would not merely be ugly but broken: the
//! interactive host swallows menu_edge while the backlog modal is open,
//! so an immediate-fire design makes the menu unreachable. Tap-vs-
//! double-tap deferral is the standard mobile-platform resolution for
//! exactly this reason. The single-finger advance tap is NOT deferred:
//! it never conflicted (it fires on release with no competitor).
//!
//! Conservative choices documented:
//! - NO long-press binding. Long-press-for-skip was considered and
//!   rejected: a resting finger is indistinguishable from a deliberate
//!   hold during reading, so a long-press fire would surprise-skip text
//!   the user was reading. Skip is ctrl/pad-R1/on-screen surface
//!   territory, not touch-gesture territory.
//! - NO single-finger double-tap binding: it is unresolvable against
//!   rapid successive advance taps without adding latency to the primary
//!   interaction — the posture the BGI shell also takes.
//! - The tap-vs-drag slop applies only to the two-finger gestures; a
//!   single-finger release is ALWAYS a tap (pointer click), matching
//!   every engine shell in the suite.
//!
//! This module also fixes a pre-alignment defect documented for the
//! record: the pre-lane glue fired click_edge on EVERY final release,
//! so lifting the last finger of a two-finger backlog gesture also
//! advanced the text. The recognizer only emits `Tap` for a release
//! whose press never gained a second finger.
//!
//! Time is caller-supplied in milliseconds (`feed`/`tick` return effect
//! lists; the platform layer owns the clock) so the recognizer is
//! host-testable and identical between Android wall time (uptimeMillis)
//! and synthetic test time. `tick` must be called once per frame even
//! with no pending touch events: the deferred backlog edge resolves
//! there.

/// A resolved gesture effect, emitted by `feed`/`tick` as raw touches
/// arrive and time passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchGesture {
    /// A clean single-finger tap completed — the advance/confirm click
    /// (pointer `click_edge` in the InputFrame surface).
    Tap,
    /// The two-finger double-tap completed: system-menu open/cancel
    /// edge — `InputFrame::menu_edge`.
    Menu,
    /// The two-finger single tap resolved (double-tap window expired
    /// or displaced): backlog open/close edge — `InputFrame::backlog_edge`.
    Backlog,
    /// The two-finger drag turned one wheel notch up (fingers moved
    /// down past the notch travel, like a wheel turned up):
    /// `InputFrame::up_edge` — backlog scroll toward older lines.
    ScrollUp,
    /// One wheel notch down — `InputFrame::down_edge`.
    ScrollDown,
    /// System cancellation or interruption reset the recognizer —
    /// informational, no semantic surface. Emitted so the platform lane
    /// and tests can observe lifecycle transitions.
    Reset,
}

/// Recognizer tuning constants, mirroring the BGI shell where a
/// precedent exists and documented otherwise.
pub mod constants {
    /// Maximum duration of one two-finger tap (second-finger-down to
    /// first finger release) — Android's long-press timeout is 500 ms;
    /// a chord held longer reads as a hold/drag, not a tap.
    pub const TAP_TIMEOUT_MS: u64 = 400;
    /// Maximum gap between the END of one two-finger tap and the START
    /// (second-finger-down) of the next for the pair to be a double-tap
    /// — the standard double-click window shape (Android's
    /// ViewConfiguration double-tap timeout is 300 ms).
    pub const DOUBLE_TAP_GAP_MS: u64 = 300;
    /// Maximum vertical travel in engine-viewport pixels (800x600
    /// space) of the two-finger average point during a tap; beyond this
    /// the gesture is a drag, not a tap. 20 engine pixels ≈ deliberate
    /// small motion; finger jitter on release is typically under 10.
    pub const TAP_SLOP_PX: f32 = 20.0;
    /// Wheel notch travel in engine-viewport pixels (800x600 space).
    /// The BGI shell uses 48 density-independent surface pixels; mapped
    /// into the 600-line engine space at the emulator fleet's typical
    /// presentation scale that is ≈24–27 engine pixels. 24 gives a
    /// comfortable notch cadence (roughly two scroll steps per
    /// deliberate drag stroke).
    pub const WHEEL_NOTCH_PX: f32 = 24.0;
}

/// Raw touch events the platform lane forwards. Coordinates are in
/// engine-viewport space (the Java lane has already mapped through the
/// presentation scale rect); the recognizer only consumes Y for drag
/// measurement and the chord-start position for slop — the continuous
/// pointer feed to the engine is a separate lane concern.
#[derive(Debug, Clone, Copy)]
pub enum RawTouch {
    /// First finger down.
    Down { x: f32, y: f32 },
    /// Second finger down while the first is held. x/y is the
    /// two-finger average at that instant.
    SecondDown { x: f32, y: f32 },
    /// Movement sample. For the two-finger chord the platform feeds the
    /// two-finger average position (matching the BGI shell's averageY);
    /// single-finger moves feed the finger position.
    Move { x: f32, y: f32 },
    /// The chord's first finger release while the other remains down,
    /// or the release ending the chord — same resolution either way:
    /// the chord is over.
    SecondUp,
    /// Final single-finger release (no chord active).
    Up,
    /// System cancellation — window focus loss, gesture interception.
    Cancel,
}

/// The gesture recognizer state machine. Feed raw touch events in
/// engine-viewport coordinates; collect the emitted effects.
///
/// Lifecycle invariants:
/// - exactly one single-finger sequence may be pending at a time; the
///   arrival of a second finger ends the pending-tap candidacy (the
///   release is no longer a click).
/// - the two-finger chord resolves at first finger release as tap /
///   double-tap / nothing (drag or timeout), then resets.
/// - a resolved-but-uncommitted first tap sits in `pending_tap`
///   until the double-tap window expires (tick emits Backlog) or a
///   follow-up tap completes the double (feed emits Menu).
/// - MOVE events outside a two-finger window are meaningless to the
///   recognizer (the pointer position feed is the Java lane's separate
///   concern).
#[derive(Debug)]
pub struct TouchRecognizer {
    /// A single finger is down and still a tap candidate (no second
    /// finger has landed).
    single_pending: bool,
    /// Two fingers are (or were, mid-release) down in the current
    /// unresolved chord.
    two_finger_active: bool,
    /// Engine-space average-Y of the two-finger chord at the last
    /// sample, for drag-delta measurement.
    chord_y: f32,
    /// Travel accumulation for wheel notches (BGI-shell semantics).
    wheel_travel: f32,
    /// Whether the current chord has moved past the tap slop or the
    /// tap timeout — disqualification from tap candidacy.
    chord_disqualified: bool,
    /// Engine-space average position where the chord started (slop
    /// measurement baseline).
    chord_start_y: f32,
    /// Wall time the chord's second finger landed (ms, caller clock).
    chord_started_ms: u64,
    /// Whether the current single-finger sequence saw a second finger
    /// — its final release is NOT a tap regardless of release order.
    saw_second: bool,
    /// The first tap of a possible double: its chord-start time. A
    /// second tap whose chord starts within DOUBLE_TAP_GAP_MS of this
    /// instant is the double-tap — menu. Otherwise this tap resolves as
    /// the backlog edge when the window expires.
    pending_tap: Option<(u64, u64)>,
}

impl Default for TouchRecognizer {
    fn default() -> Self {
        Self::new()
    }
}

impl TouchRecognizer {
    pub fn new() -> Self {
        TouchRecognizer {
            single_pending: false,
            two_finger_active: false,
            chord_y: 0.0,
            wheel_travel: 0.0,
            chord_disqualified: false,
            chord_start_y: 0.0,
            chord_started_ms: 0,
            saw_second: false,
            pending_tap: None,
        }
    }

    /// Whether a single-finger tap candidate is currently pending —
    /// exposed for tests and diagnostics.
    pub fn single_tap_pending(&self) -> bool {
        self.single_pending
    }

    /// Feed one raw touch event; `now_ms` is the platform clock
    /// (Android uptimeMillis domain). Returns the effects this event
    /// resolves — often empty, sometimes several wheel notches from one
    /// MOVE.
    pub fn feed(&mut self, event: RawTouch, now_ms: u64) -> Vec<TouchGesture> {
        let mut out = Vec::new();
        match event {
            RawTouch::Down { .. } => {
                self.single_pending = true;
                self.saw_second = false;
            }
            RawTouch::SecondDown { y, .. } => {
                self.single_pending = false;
                self.saw_second = true;
                self.two_finger_active = true;
                self.chord_disqualified = false;
                self.chord_start_y = y;
                self.chord_y = y;
                self.wheel_travel = 0.0;
                self.chord_started_ms = now_ms;
            }
            RawTouch::Move { y, .. } => {
                if !self.two_finger_active {
                    return out;
                }
                let dy_total = y - self.chord_start_y;
                // Slop disqualification: moved too far to be a tap.
                if dy_total.abs() > constants::TAP_SLOP_PX {
                    self.chord_disqualified = true;
                }
                // Wheel notches (BGI-shell semantics): fingers moving
                // down scroll UP, like a wheel turned up.
                let delta = y - self.chord_y;
                self.chord_y = y;
                self.wheel_travel += delta;
                while self.wheel_travel.abs() >= constants::WHEEL_NOTCH_PX {
                    let notch = constants::WHEEL_NOTCH_PX * self.wheel_travel.signum();
                    self.wheel_travel -= notch;
                    if notch > 0.0 {
                        out.push(TouchGesture::ScrollUp);
                    } else {
                        out.push(TouchGesture::ScrollDown);
                    }
                }
            }
            RawTouch::SecondUp => {
                if self.two_finger_active {
                    self.resolve_chord(now_ms, &mut out);
                }
            }
            RawTouch::Up => {
                if self.two_finger_active {
                    // The chord ended with its final release without a
                    // SecondUp observation (defensive: the Java lane
                    // normally emits SecondUp first).
                    self.resolve_chord(now_ms, &mut out);
                } else if self.single_pending && !self.saw_second {
                    // Clean single-finger release — the advance click.
                    // Never fired when a second finger participated in
                    // the sequence at any point. An intervening tap
                    // abandons any pending double-tap pairing: flush
                    // the first tap's backlog edge so no input is lost.
                    if self.pending_tap.is_some() {
                        out.push(TouchGesture::Backlog);
                        self.pending_tap = None;
                    }
                    out.push(TouchGesture::Tap);
                }
                self.single_pending = false;
            }
            RawTouch::Cancel => {
                if self.two_finger_active
                    || self.single_pending
                    || self.pending_tap.is_some()
                {
                    out.push(TouchGesture::Reset);
                }
                self.single_pending = false;
                self.two_finger_active = false;
                self.wheel_travel = 0.0;
                self.saw_second = false;
                self.pending_tap = None;
            }
        }
        out
    }

    /// Resolve a completed two-finger chord: clean taps pair against
    /// the pending first tap or become it; drags/overtime chords
    /// resolve nothing.
    fn resolve_chord(&mut self, now_ms: u64, out: &mut Vec<TouchGesture>) {
        let duration = now_ms.saturating_sub(self.chord_started_ms);
        let clean = !self.chord_disqualified && duration <= constants::TAP_TIMEOUT_MS;
        self.two_finger_active = false;
        self.wheel_travel = 0.0;
        if !clean {
            return;
        }
        // The pairing window is measured START-to-START: the follow-up
        // chord must begin within DOUBLE_TAP_GAP_MS of the first
        // chord's second-finger-down. Start-to-start is the Android
        // GestureDetector double-tap convention (press-to-press) — the
        // end-to-start alternative misclassifies real double taps
        // because the tap's own duration (100+ ms of two-finger
        // contact) eats most of the window.
        let tap_start = self.chord_started_ms;
        match self.pending_tap {
            Some((first_start, _))
                if tap_start.saturating_sub(first_start)
                    <= constants::DOUBLE_TAP_GAP_MS =>
            {
                // The follow-up tap completed inside the window: the
                // double-tap — system menu. The first tap never fires
                // (deferred resolution — see module docs).
                out.push(TouchGesture::Menu);
                self.pending_tap = None;
            }
            Some(_) => {
                // Too slow to be a double — but the first tap has not
                // expired through tick yet (the platform is not ticking
                // every frame). Fire its backlog edge now so no input
                // is lost, then this tap becomes the new pending.
                out.push(TouchGesture::Backlog);
                self.pending_tap = Some((tap_start, now_ms));
            }
            None => {
                self.pending_tap = Some((tap_start, now_ms));
            }
        }
    }

    /// Time-based resolution hook — call once per frame with the
    /// current clock even when no touch events arrived:
    /// - the deferred single-tap backlog edge fires here when the
    ///   double-tap window expires,
    /// - an overlong chord is disqualified so a late release is not a
    ///   tap.
    pub fn tick(&mut self, now_ms: u64) -> Vec<TouchGesture> {
        let mut out = Vec::new();
        // Expiry is suspended while a chord is in progress: a follow-up
        // tap that STARTED inside the window must be allowed to
        // complete — otherwise every real double-tap fires the first
        // tap's backlog mid-flight and swallows the menu edge.
        if let Some((start, _)) = self.pending_tap {
            if !self.two_finger_active
                && now_ms.saturating_sub(start) > constants::DOUBLE_TAP_GAP_MS
            {
                out.push(TouchGesture::Backlog);
                self.pending_tap = None;
            }
        }
        if self.two_finger_active
            && now_ms.saturating_sub(self.chord_started_ms) > constants::TAP_TIMEOUT_MS
        {
            self.chord_disqualified = true;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed_seq(rec: &mut TouchRecognizer, events: &[(RawTouch, u64)]) -> Vec<TouchGesture> {
        let mut all = Vec::new();
        for (event, at) in events {
            all.extend(rec.tick(*at));
            all.extend(rec.feed(*event, *at));
        }
        all
    }

    /// A clean two-finger tap as an event list fragment, starting at
    /// `start` ms.
    fn two_finger_tap(start: u64) -> Vec<(RawTouch, u64)> {
        vec![
            (RawTouch::Down { x: 100.0, y: 100.0 }, start),
            (RawTouch::SecondDown { x: 110.0, y: 105.0 }, start + 60),
            (RawTouch::SecondUp, start + 200),
            (RawTouch::Up, start + 210),
        ]
    }

    #[test]
    fn clean_single_tap_emits_tap_at_release() {
        let mut rec = TouchRecognizer::new();
        let effects = feed_seq(
            &mut rec,
            &[(RawTouch::Down { x: 100.0, y: 100.0 }, 0), (RawTouch::Up, 150)],
        );
        assert_eq!(effects, vec![TouchGesture::Tap]);
        assert!(!rec.single_tap_pending());
    }

    #[test]
    fn release_after_second_finger_is_not_a_tap() {
        // The pre-alignment defect: the final release of a two-finger
        // sequence must NOT produce the advance click.
        let mut rec = TouchRecognizer::new();
        let effects = feed_seq(&mut rec, &two_finger_tap(0));
        assert!(!effects.contains(&TouchGesture::Tap));
    }

    #[test]
    fn two_finger_tap_defers_then_fires_backlog_at_window_expiry() {
        let mut rec = TouchRecognizer::new();
        let effects = feed_seq(&mut rec, &two_finger_tap(0));
        // Nothing fires at release — the resolution is deferred.
        assert!(!effects.contains(&TouchGesture::Backlog));
        assert!(!effects.contains(&TouchGesture::Menu));
        // The window is keyed on the chord start (t=60): expiry at 360.
        assert!(rec.tick(360).is_empty());
        let expiry = rec.tick(361);
        assert_eq!(expiry, vec![TouchGesture::Backlog]);
        // No double-fire on later ticks.
        assert!(rec.tick(900).is_empty());
    }

    #[test]
    fn two_finger_double_tap_is_menu_and_never_backlog() {
        let mut rec = TouchRecognizer::new();
        let mut events = two_finger_tap(0);
        events.extend(two_finger_tap(250));
        let effects = feed_seq(&mut rec, &events);
        assert_eq!(
            effects.iter().filter(|e| **e == TouchGesture::Menu).count(),
            1,
            "exactly one menu edge from the double tap: {effects:?}"
        );
        assert!(
            !effects.contains(&TouchGesture::Backlog),
            "the first tap of the double must never fire the backlog: {effects:?}"
        );
        // And no late backlog fires after the fact.
        assert!(rec.tick(1200).is_empty());
    }

    #[test]
    fn two_taps_outside_gap_are_two_independent_backlogs() {
        let mut rec = TouchRecognizer::new();
        let mut events = two_finger_tap(0);
        events.extend(two_finger_tap(900));
        let mut all = feed_seq(&mut rec, &events);
        // Sweep well past both expiries and collect every resolution.
        all.extend((400..1500).step_by(50).flat_map(|at| rec.tick(at)));
        assert_eq!(
            all.iter().filter(|e| **e == TouchGesture::Backlog).count(),
            2,
            "each tap resolves to exactly its own backlog edge: {all:?}"
        );
        assert!(!all.contains(&TouchGesture::Menu), "{all:?}");
    }

    #[test]
    fn long_two_finger_hold_resolves_nothing() {
        let mut rec = TouchRecognizer::new();
        let effects = feed_seq(
            &mut rec,
            &[
                (RawTouch::Down { x: 100.0, y: 100.0 }, 0),
                (RawTouch::SecondDown { x: 110.0, y: 105.0 }, 60),
                // Held for 700 ms — beyond the tap timeout, no motion.
                (RawTouch::SecondUp, 760),
                (RawTouch::Up, 770),
            ],
        );
        assert!(!effects.contains(&TouchGesture::Backlog));
        assert!(!effects.contains(&TouchGesture::Menu));
        assert!(rec.tick(1200).is_empty());
    }

    #[test]
    fn two_finger_drag_produces_wheel_notches_not_tap() {
        let mut rec = TouchRecognizer::new();
        let effects = feed_seq(
            &mut rec,
            &[
                (RawTouch::Down { x: 100.0, y: 100.0 }, 0),
                (RawTouch::SecondDown { x: 110.0, y: 100.0 }, 60),
                // Fingers move down 60 engine px: two and a half
                // 24px notches — fingers down scroll UP.
                (RawTouch::Move { x: 110.0, y: 160.0 }, 160),
                (RawTouch::SecondUp, 200),
                (RawTouch::Up, 210),
            ],
        );
        assert_eq!(
            effects.iter().filter(|e| **e == TouchGesture::ScrollUp).count(),
            2,
            "60px of downward drag = two upward notches: {effects:?}"
        );
        assert!(!effects.contains(&TouchGesture::Backlog));
        assert!(rec.tick(900).is_empty(), "a drag leaves no pending tap");
    }

    #[test]
    fn upward_drag_scrolls_down() {
        let mut rec = TouchRecognizer::new();
        let effects = feed_seq(
            &mut rec,
            &[
                (RawTouch::Down { x: 100.0, y: 300.0 }, 0),
                (RawTouch::SecondDown { x: 110.0, y: 300.0 }, 60),
                (RawTouch::Move { x: 110.0, y: 270.0 }, 120),
                (RawTouch::Move { x: 110.0, y: 245.0 }, 160),
                (RawTouch::SecondUp, 200),
                (RawTouch::Up, 210),
            ],
        );
        assert_eq!(
            effects
                .iter()
                .filter(|e| **e == TouchGesture::ScrollDown)
                .count(),
            2,
            "55px upward = two downward notches: {effects:?}"
        );
    }

    #[test]
    fn jitter_under_slop_still_taps() {
        let mut rec = TouchRecognizer::new();
        feed_seq(
            &mut rec,
            &[
                (RawTouch::Down { x: 100.0, y: 100.0 }, 0),
                (RawTouch::SecondDown { x: 110.0, y: 100.0 }, 60),
                // 8px of jitter — well under the 20px slop.
                (RawTouch::Move { x: 110.0, y: 108.0 }, 120),
                (RawTouch::SecondUp, 200),
                (RawTouch::Up, 210),
            ],
        );
        let expiry_effects = rec.tick(600);
        assert_eq!(expiry_effects, vec![TouchGesture::Backlog]);
    }

    #[test]
    fn cancel_clears_double_tap_memory() {
        let mut rec = TouchRecognizer::new();
        let mut events = two_finger_tap(0);
        events.push((RawTouch::Cancel, 250));
        events.extend(two_finger_tap(400));
        let effects = feed_seq(&mut rec, &events);
        assert!(effects.contains(&TouchGesture::Reset));
        assert!(
            !effects.contains(&TouchGesture::Menu),
            "the post-cancel tap must not pair with the pre-cancel tap: {effects:?}"
        );
        // The post-cancel tap resolves as a lone backlog at its own expiry.
        assert_eq!(rec.tick(900), vec![TouchGesture::Backlog]);
    }

    #[test]
    fn tick_disqualifies_overtime_chord() {
        let mut rec = TouchRecognizer::new();
        rec.feed(RawTouch::Down { x: 0.0, y: 0.0 }, 0);
        rec.feed(RawTouch::SecondDown { x: 0.0, y: 0.0 }, 50);
        assert!(rec.tick(600).is_empty()); // 550 ms into the chord — beyond timeout
        let effects = rec.feed(RawTouch::SecondUp, 610);
        assert!(effects.is_empty(), "overtime chord resolves nothing");
    }

    #[test]
    fn intervening_single_tap_breaks_the_pairing() {
        // A single-finger tap between the two halves of a would-be
        // double-tap means the user is not performing a double-tap:
        // the first tap's backlog flushes at the intervening touch (no
        // input lost), the intervening tap is a normal advance, and the
        // second two-finger tap starts a fresh pairing.
        let mut rec = TouchRecognizer::new();
        let mut events = two_finger_tap(0);
        events.push((RawTouch::Down { x: 300.0, y: 300.0 }, 300));
        events.push((RawTouch::Up, 380));
        events.extend(two_finger_tap(500));
        let effects = feed_seq(&mut rec, &events);
        assert!(effects.contains(&TouchGesture::Tap), "intervening tap is an advance: {effects:?}");
        assert!(
            !effects.contains(&TouchGesture::Menu),
            "pairing broken by the intervening input: {effects:?}"
        );
        // The first tap flushed early at the intervening touch.
        assert!(effects.contains(&TouchGesture::Backlog));
    }
}
