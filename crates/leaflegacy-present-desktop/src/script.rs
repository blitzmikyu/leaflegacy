//! Scripted-interaction drive: the validation lane.
//!
//! Interactive validation posture: the desktop host runs the SAME
//! event loop and the SAME `InteractiveHost` choreography as live play,
//! but input arrives from a scripted track rather than devices, and
//! stop-edge frames are captured/hashed exactly the way the headless
//! evidence lane captures them. The oracle comparison then answers the
//! load-bearing question — does the desktop host reproduce the validated
//! engine execution capture-for-capture — with the full platform stack
//! (winit window, softbuffer blit, cpal ring) live underneath.
//!
//! Script format: a minimal line protocol, deliberately the smallest
//! surface that exercises the interactive modalities:
//!   wait N            pump N frames idle (typewriter progression)
//!   click             one advance click this frame
//!   click_at X Y      pointer click at engine-viewport coordinates
//!   key F1|F2|F3|F5|ESC|UP|DOWN   one key edge
//!   ctrl_hold N       hold ctrl for N frames (skip fast-forward)
//!   choice N          select choice row N when next presented
//!   capture NAME      force-capture the current composited frame
//!   end               finish the drive
//!
//! Auto mode: when the script exhausts, the drive ends at the next
//! stop edge (mirroring the headless advance-limit outcome).

use leaflegacy_present::input::InputFrame;

#[derive(Debug, Clone)]
pub enum ScriptAction {
    Wait(u32),
    Click,
    ClickAt(f32, f32),
    Key(ScriptKey),
    CtrlHold(u32),
    Choice(u32),
    Capture(String),
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptKey {
    F1,
    F2,
    F3,
    F5,
    Escape,
    Up,
    Down,
    /// The system-menu open edge (retail right-click).
    Menu,
}

/// Parse a script file. `#` lines are comments; blank lines skipped.
pub fn parse_script(text: &str) -> Result<Vec<ScriptAction>, String> {
    let mut actions = Vec::new();
    for (lineno, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        let action = match fields.first().copied().unwrap_or("") {
            "wait" if fields.len() == 2 => {
                let n = fields[1]
                    .parse::<u32>()
                    .map_err(|_| format!("line {}: bad wait count", lineno + 1))?;
                ScriptAction::Wait(n)
            }
            "click" if fields.len() == 1 => ScriptAction::Click,
            "click_at" if fields.len() == 3 => {
                let x = fields[1]
                    .parse::<f32>()
                    .map_err(|_| format!("line {}: bad x", lineno + 1))?;
                let y = fields[2]
                    .parse::<f32>()
                    .map_err(|_| format!("line {}: bad y", lineno + 1))?;
                ScriptAction::ClickAt(x, y)
            }
            "key" if fields.len() == 2 => {
                let key = match fields[1].to_ascii_uppercase().as_str() {
                    "F1" => ScriptKey::F1,
                    "F2" => ScriptKey::F2,
                    "F3" => ScriptKey::F3,
                    "F5" => ScriptKey::F5,
                    "ESC" | "ESCAPE" => ScriptKey::Escape,
                    "UP" => ScriptKey::Up,
                    "DOWN" => ScriptKey::Down,
                    "MENU" => ScriptKey::Menu,
                    other => return Err(format!("line {}: unknown key {other}", lineno + 1)),
                };
                ScriptAction::Key(key)
            }
            "ctrl_hold" if fields.len() == 2 => {
                let n = fields[1]
                    .parse::<u32>()
                    .map_err(|_| format!("line {}: bad ctrl_hold count", lineno + 1))?;
                ScriptAction::CtrlHold(n)
            }
            "choice" if fields.len() == 2 => {
                let n = fields[1]
                    .parse::<u32>()
                    .map_err(|_| format!("line {}: bad choice index", lineno + 1))?;
                ScriptAction::Choice(n)
            }
            "capture" if fields.len() == 2 => ScriptAction::Capture(fields[1].to_string()),
            "end" if fields.len() == 1 => ScriptAction::End,
            other => {
                return Err(format!("line {}: unknown action `{other}`", lineno + 1));
            }
        };
        actions.push(action);
    }
    Ok(actions)
}

/// The frame-level input producer: consumes the action track and
/// produces the per-frame InputFrame exactly as a device would — one
/// click edge, held ctrl across consecutive frames, etc.
pub struct ScriptedInput {
    actions: Vec<ScriptAction>,
    index: usize,
    /// Frames remaining in the current wait/ctrl-hold action.
    remaining: u32,
    ctrl_held: bool,
    /// Choice row to auto-select when a choice is presented.
    pub pending_choice: Option<u32>,
    /// One-shot captures requested for the current frame.
    pub pending_captures: Vec<String>,
    finished: bool,
}

impl ScriptedInput {
    pub fn new(actions: Vec<ScriptAction>) -> Self {
        ScriptedInput {
            actions,
            index: 0,
            remaining: 0,
            ctrl_held: false,
            pending_choice: None,
            pending_captures: Vec::new(),
            finished: false,
        }
    }

    /// Whether the scripted track has run out. When true the drive
    /// finishes at the next stop edge.
    pub fn exhausted(&self) -> bool {
        self.finished
    }

    /// Produce the input for one pump. Advances the action track when
    /// the current action completes this frame.
    pub fn next_frame(&mut self) -> InputFrame {
        self.pending_captures.clear();
        let mut frame = InputFrame {
            ctrl_skip_held: self.ctrl_held,
            ..Default::default()
        };
        // The track advances at most one interactive action per frame —
        // consecutive instantaneous actions (click, click) are spread
        // across frames exactly as human input would be, because the
        // engine consumes at most one advance edge per pump.
        loop {
            if self.index >= self.actions.len() {
                self.finished = true;
                break;
            }
            match self.actions[self.index].clone() {
                ScriptAction::Wait(n) => {
                    if self.remaining == 0 {
                        self.remaining = n;
                    }
                    self.remaining -= 1;
                    if self.remaining == 0 {
                        self.index += 1;
                    }
                    break;
                }
                ScriptAction::CtrlHold(n) => {
                    if self.remaining == 0 {
                        self.remaining = n;
                        self.ctrl_held = true;
                    }
                    frame.ctrl_skip_held = true;
                    self.remaining -= 1;
                    if self.remaining == 0 {
                        self.ctrl_held = false;
                        self.index += 1;
                    }
                    break;
                }
                ScriptAction::Click => {
                    frame.accept_edge = true;
                    self.index += 1;
                    break;
                }
                ScriptAction::ClickAt(x, y) => {
                    frame.pointer = Some(leaflegacy_present::input::PointerState {
                        x,
                        y,
                        click_edge: true,
                    });
                    self.index += 1;
                    break;
                }
                ScriptAction::Key(key) => {
                    match key {
                        ScriptKey::F1 => frame.backlog_edge = true,
                        ScriptKey::F2 => frame.save_edge = true,
                        ScriptKey::F3 => frame.load_edge = true,
                        ScriptKey::F5 => frame.read_skip_edge = true,
                        ScriptKey::Escape => frame.cancel_edge = true,
                        ScriptKey::Up => frame.up_edge = true,
                        ScriptKey::Down => frame.down_edge = true,
                        ScriptKey::Menu => frame.menu_edge = true,
                    }
                    self.index += 1;
                    break;
                }
                ScriptAction::Choice(row) => {
                    self.pending_choice = Some(row);
                    self.index += 1;
                    continue; // instantaneous: same frame keeps scanning
                }
                ScriptAction::Capture(name) => {
                    self.pending_captures.push(name);
                    self.index += 1;
                    continue; // instantaneous
                }
                ScriptAction::End => {
                    self.finished = true;
                    self.index += 1;
                    break;
                }
            }
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic_track() {
        let script = "wait 10\nclick\n# comment\n\nkey F1\nchoice 1\nend\n";
        let actions = parse_script(script).expect("parse");
        assert_eq!(actions.len(), 5);
        assert!(matches!(actions[0], ScriptAction::Wait(10)));
        assert!(matches!(actions[1], ScriptAction::Click));
        assert!(matches!(actions[2], ScriptAction::Key(ScriptKey::F1)));
        assert!(matches!(actions[3], ScriptAction::Choice(1)));
        assert!(matches!(actions[4], ScriptAction::End));
    }

    #[test]
    fn click_is_single_frame_edge() {
        let mut input = ScriptedInput::new(vec![ScriptAction::Click, ScriptAction::Click]);
        assert!(input.next_frame().accept_edge);
        assert!(input.next_frame().accept_edge);
        assert!(!input.next_frame().accept_edge);
        assert!(input.exhausted());
    }

    #[test]
    fn ctrl_hold_spans_frames_as_level() {
        let mut input = ScriptedInput::new(vec![ScriptAction::CtrlHold(3)]);
        assert!(input.next_frame().ctrl_skip_held);
        assert!(input.next_frame().ctrl_skip_held);
        assert!(input.next_frame().ctrl_skip_held);
        assert!(!input.next_frame().ctrl_skip_held);
    }

    #[test]
    fn capture_and_choice_are_instantaneous() {
        let mut input = ScriptedInput::new(vec![
            ScriptAction::Capture("one".to_string()),
            ScriptAction::Choice(2),
            ScriptAction::Click,
        ]);
        let frame = input.next_frame();
        assert!(frame.accept_edge); // instantaneous actions folded into click frame
        assert_eq!(input.pending_captures, vec!["one"]);
        assert_eq!(input.pending_choice, Some(2));
    }

    #[test]
    fn parse_rejects_garbage() {
        assert!(parse_script("florp 12").is_err());
        assert!(parse_script("wait abc").is_err());
    }
}
