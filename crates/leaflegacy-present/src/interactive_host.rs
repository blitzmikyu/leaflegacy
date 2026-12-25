//! The interactive host core: owns the LeafSession + AudioMixer + the
//! modal input choreography the Godot host's Main.cs implements, driven
//! one frame at a time by the platform loop. This module is platform-
//! neutral and host-testable: Android glues key/touch/motion events into
//! InputFrame and pulls composited frames; the host-side unit tests drive
//! it with synthetic input exactly the way the device loop does.
//!
//! Semantics mirrored from Main.cs (the device-validated reference):
//! - ctrl-skip surface written through set_skip_input when active or on
//!   the deactivation transition
//! - backlog is engine-authoritative: F1/two-finger toggles through
//!   open_backlog/backlog_input(cancel); down-past-bottom closes inside
//!   the engine and the host resyncs through the open probe
//! - choice presentation: up/down cycling with wrap, hover hit-test
//!   through row rects, accept selects the highlight, click selects the
//!   hovered row
//! - F2/F3 quick-save/load slot 1
//! - periodic save flush mirroring the Godot host's 600-frame cadence

use crate::audio::AudioMixer;
use crate::frame::Frame;
use crate::input::InputFrame;
use crate::pad::{GamepadInput, PadSnapshot};
use crate::session_host::ENGINE_FRAME_MS;
use leaflegacy_runtime::{LeafSession, SessionConfig};
use leaflegacy_vm::TextOverlay;
use std::path::PathBuf;

/// Everything needed to open a session, in the Android-lane shape.
#[derive(Debug, Clone)]
pub struct InteractiveConfig {
    pub game_dir: PathBuf,
    pub sdt_pak: Option<PathBuf>,
    pub font: Vec<u8>,
    pub save_dir: Option<PathBuf>,
    pub msg_wait: u32,
    /// Validated kotohako leaf-legacy zip language pack mounted at
    /// session open — the runtime-overlay translation seam. The pack is
    /// validated against the script archive exactly as the leaflegacy-boot
    /// headless lane does (profile/game identity plus the archive's
    /// size/sha256 source binding); an invalid pack fails the session
    /// open rather than silently running untranslated. None runs the
    /// original script text.
    pub pack: Option<PathBuf>,
    /// Explicit generation descriptor forwarded to the session. Required
    /// for Aruruu-generation corpora — the LAC container auto-detection
    /// misfires on them (probe-measured); see
    /// `SessionConfig::profile_override`.
    pub profile_override: Option<leaflegacy_formats::SdtProfile>,
}

pub enum FrameOutcome {
    /// The session is still running.
    Running,
    /// The session reached a terminal state (end of script or VM limit).
    Terminal(String),
}

/// Read the self-declared profile/game identity out of a pack zip's
/// pack.json — the expectation-input half of the pack-mounting posture
/// documented at the open() call site. Validation proper stays inside
/// leaflegacy_vm::read_pack; this peek exists only because the
/// interactive host is engine-generic across the KCAP generation and
/// the identity strings are per-game metadata, not correctness gates
/// (the sha256 source binding is).
fn peek_pack_identity(pack_path: &std::path::Path) -> Result<(String, String), String> {
    let file = std::fs::File::open(pack_path)
        .map_err(|error| format!("pack open {}: {error}", pack_path.display()))?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|error| format!("pack zip open: {error}"))?;
    let mut entry = zip
        .by_name("pack.json")
        .map_err(|_| "pack.json missing — not a kotohako-language-pack".to_string())?;
    let mut text = String::new();
    use std::io::Read;
    entry
        .read_to_string(&mut text)
        .map_err(|error| format!("pack.json read: {error}"))?;
    let manifest: serde_json::Value =
        serde_json::from_str(&text).map_err(|error| format!("pack.json parse: {error}"))?;
    let profile = manifest
        .get("profile")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "pack.json profile missing".to_string())?
        .to_string();
    let game = manifest
        .get("game")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "pack.json game missing".to_string())?
        .to_string();
    Ok((profile, game))
}

/// Keyboard edge state: the platform lane feeds raw key edges; this
/// struct mirrors the IsPhysicalKeyPressed edge-detection Main.cs does.
#[derive(Debug, Default)]
pub struct KeyState {
    pub ctrl_held: bool,
    pub f1_held: bool,
    pub f2_held: bool,
    pub f3_held: bool,
    pub f5_held: bool,
    pub enter_held: bool,
    pub space_held: bool,
    pub escape_edge: bool,
    pub up_edge: bool,
    pub down_edge: bool,
}

pub struct InteractiveHost {
    pub session: LeafSession,
    pub mixer: AudioMixer,
    pub pad: GamepadInput,
    pump_iterations: u64,
    keyboard_highlight: Option<usize>,
    hover_highlight: Option<usize>,
    skip_input_was_active: bool,
    frames_since_flush: u32,
}

impl InteractiveHost {
    pub fn open(config: &InteractiveConfig) -> Result<Self, String> {
        let sdt_pak = config
            .sdt_pak
            .clone()
            .unwrap_or_else(|| config.game_dir.join("SDT.PAK"));
        let session_config = SessionConfig {
            save_directory: config.save_dir.clone(),
            max_instructions: 200_000,
            max_frames: 500_000,
            msg_wait: config.msg_wait,
            profile_override: config.profile_override,
            ..SessionConfig::default()
        };
        // Translation-pack mounting: the overlay resolution seam. The
        // pack binds to the script archive by file name, size, and sha256
        // — that content binding is the authoritative correctness gate,
        // so a pack built for a different edition fails loudly here
        // rather than miskeying overlays at runtime. The profile/game
        // expectation strings are metadata-tier checks the pack manifest
        // self-declares: the host reads them out of the pack and hands
        // them back as the expectation, which keeps the validator's
        // internal-consistency checks (text header profile agreement)
        // live without hardcoding a per-game table the interactive host
        // has no business owning. Documented posture: cross-edition
        // protection is the sha256 binding's job, and it is intact.
        let overlay = match &config.pack {
            Some(pack_path) => {
                let (profile, game) = peek_pack_identity(pack_path)?;
                let provider = leaflegacy_vm::KcapScriptProvider::open(&sdt_pak)
                    .map_err(|error| format!("pack script-archive probe failed: {error}"))?;
                let expectation = leaflegacy_vm::PackExpectation {
                    profile,
                    game,
                    required_file_name: sdt_pak
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("SDT.PAK")
                        .to_string(),
                    required_size: provider.archive_bytes().len() as u64,
                    required_sha256: provider.archive_sha256(),
                };
                let pack = leaflegacy_vm::read_pack(pack_path, &expectation)
                    .map_err(|error| format!("pack validation failed: {error}"))?;
                pack.overlay
            }
            None => TextOverlay::empty(),
        };
        let session = LeafSession::open(
            config.game_dir.clone(),
            sdt_pak,
            overlay,
            config.font.clone(),
            session_config,
        )
        .map_err(|error| format!("session open failed: {error}"))?;
        Ok(InteractiveHost {
            session,
            mixer: AudioMixer::new(),
            pad: GamepadInput::new(),
            pump_iterations: 0,
            keyboard_highlight: None,
            hover_highlight: None,
            skip_input_was_active: false,
            frames_since_flush: 0,
        })
    }

    pub fn composite(&mut self) -> Result<Frame, String> {
        let (buffer, _, _) = self
            .session
            .composite_frame()
            .map_err(|error| format!("composite failed: {error}"))?;
        Ok(Frame {
            width: buffer.width,
            height: buffer.height,
            rgba: buffer.rgba,
        })
    }

    /// Drain the engine's audio command FIFO into the mixer.
    pub fn drain_audio(&mut self) {
        use leaflegacy_runtime::AudioCommand;
        let mut rows = Vec::new();
        for command in self.session.audio_commands_peek() {
            let row = match command {
                AudioCommand::MusicStart { member, loop_member } => match loop_member {
                    Some(looping) => format!("music_start\t{}\t{}", member, looping),
                    None => format!("music_start\t{}", member),
                },
                AudioCommand::MusicFadeOut { duration_ms } => format!("music_fade\t{}", duration_ms),
                AudioCommand::MusicStop => "music_stop".to_string(),
                AudioCommand::MusicVolume { volume } => format!("music_volume\t{}", volume),
                AudioCommand::SeStart { channel, member, volume, looping } => {
                    format!("se_start\t{}\t{}\t{}\t{}", channel, member, volume, looping as i32)
                }
                AudioCommand::SeStop { channel } => format!("se_stop\t{}", channel),
                AudioCommand::SeVolume { channel, volume } => {
                    format!("se_volume\t{}\t{}", channel, volume)
                }
                AudioCommand::VoiceStart { member, volume } => {
                    format!("voice_start\t{}\t{}", member, volume)
                }
                AudioCommand::VoiceStop { fade_frames } => format!("voice_stop\t{}", fade_frames),
            };
            rows.push(row);
        }
        if !rows.is_empty() {
            self.session.drain_audio_commands();
        }
        for row in rows {
            let session = &mut self.session;
            let mut reader = |member: &str| session.audio_member_bytes(member).ok();
            self.mixer.execute(&row, &mut reader);
        }
    }

    /// Advance the mixer by a wall-clock delta (the Android-lane pacing
    /// per the presentation-module design §3/§6).
    pub fn advance_audio(&mut self, dt_ms: f64) {
        let session = &mut self.session;
        let mut reader = |member: &str| session.audio_member_bytes(member).ok();
        self.mixer.advance(dt_ms, &mut reader);
    }

    /// One host frame: resolve input against modal state, pump the
    /// engine, drain audio, handle choice/backlog interaction. Returns
    /// the frame outcome plus whether a redraw is required.
    pub fn step(&mut self, input: &InputFrame, pad: PadSnapshot) -> Result<(FrameOutcome, bool), String> {
        self.pump_iterations += 1;
        if self.pump_iterations > 2_000_000 {
            return Ok((FrameOutcome::Terminal("driver-iteration-limit".to_string()), false));
        }

        // Merge the pad snapshot into the platform input surface: the
        // Java lane delivers both keyboard-shaped edges (a physical
        // keyboard on the emulator) and pad events; GamepadInput.cs's
        // host ORs the surfaces identically.
        let accept_edge = input.accept_edge || pad.confirm_edge;
        let cancel_edge = input.cancel_edge || pad.cancel_edge;
        let up_edge = input.up_edge || pad.up_edge;
        let down_edge = input.down_edge || pad.down_edge;
        let ctrl_skip = input.ctrl_skip_held || pad.ctrl_skip_held;
        let read_skip_toggle = input.read_skip_edge || pad.read_skip_edge;
        let backlog_edge = input.backlog_edge || pad.backlog_edge;

        // Skip input surface (Main.cs semantics): write through when
        // active, when toggling, and once on deactivation.
        if ctrl_skip || read_skip_toggle || self.skip_input_was_active {
            self.session.set_skip_input(leaflegacy_runtime::SkipInput {
                ctrl_skip,
                read_skip_toggle,
            });
            self.skip_input_was_active = ctrl_skip || read_skip_toggle;
        }

        let mut click = false;
        // Pointer feed: the engine's sidebar hover behavior (retail
        // TYPE A/C cursor-proximity brightening) tracks the viewport
        // pointer every frame, in and out of modal states alike.
        self.session.set_pointer_position(
            input.pointer.map(|p| (p.x.round() as i32, p.y.round() as i32)),
        );
        // System-menu choreography: the engine is the modal authority,
        // mirroring the backlog discipline exactly. The menu open edge
        // (retail right-click, or pad Start) opens the root screen or
        // unwinds one level when already open — retail's right-click-
        // cancel semantics.
        // Modal state at frame start — the consumption discipline keys
        // on this, never on the post-input state, so a click closing a
        // modal this frame stays consumed for the whole frame.
        let menu_was_open = self.session.system_menu_open();
        let backlog_was_open = self.session.backlog_open();
        let menu_edge = input.menu_edge || pad.menu_edge;
        if menu_edge {
            if self.session.system_menu_open() {
                self.session.system_menu_input(leaflegacy_runtime::system_menu::SystemMenuInput {
                    cancel_edge: true,
                    ..Default::default()
                });
            } else if !self.session.backlog_open() {
                self.session.open_system_menu();
            }
        }
        if self.session.system_menu_open() {
            let pointer = input
                .pointer
                .map(|p| (p.x.round() as i32, p.y.round() as i32));
            let pointer_click = input.pointer.map(|p| p.click_edge).unwrap_or(false);
            // The menu consumes both the pointer click AND keyboard
            // accept/cancel: accept behaves as a click at the current
            // hover position is NOT retail behavior (the retail screens
            // are pointer-first), so keyboard accept does nothing inside
            // the menu beyond cancel unwinding.
            self.session.system_menu_input(leaflegacy_runtime::system_menu::SystemMenuInput {
                cancel_edge,
                pointer,
                pointer_click_edge: pointer_click,
                accept_edge,
            });
            click = false;
        }

        // Backlog choreography: the engine is the modal authority.
        if backlog_edge {
            if self.session.backlog_open() {
                self.session.backlog_input(false, false, true);
            } else {
                self.session.open_backlog();
            }
        }
        if self.session.backlog_open() {
            if up_edge || down_edge || cancel_edge {
                self.session.backlog_input(up_edge, down_edge, cancel_edge);
            }
            click = false;
        }

        // Quick-save/load slot 1 (F2/F3 in the retail binding). Gated
        // out while the system menu is open — the modal grid is the
        // save/load surface then, and hotkeys behind it would be a
        // parallel path the retail exec modes do not have.
        if input.save_edge && !self.session.system_menu_open() {
            let _ = self.session.write_save_slot(1);
        }
        if input.load_edge && !self.session.system_menu_open() {
            let _ = self.session.load_save_slot(1);
        }

        let choice_active = self.session.choice_presented();
        if choice_active {
            self.handle_choice_input(accept_edge, input, up_edge, down_edge);
        } else if !backlog_was_open && !menu_was_open {
            // The menu-open test keys on the state at frame START
            // (menu_was_open), not the post-input state: a click that
            // closes the menu this frame — EXIT MENU, or TEXT OFF — is
            // modal input for its whole frame and must not fall through
            // as a text advance. The leak was measured in the
            // increment-2 desktop drive: TEXT OFF's closing click both
            // latched text_hidden and instantly unhid/advanced it,
            // defeating the latch entirely.
            click = accept_edge || input.pointer.map(|p| p.click_edge).unwrap_or(false);
        }

        let events = self
            .session
            .pump_frame(click)
            .map_err(|error| format!("pump failed: {error}"))?;
        self.drain_audio();

        // Save-flag flush cadence mirroring the Godot host (every ~10s
        // at 60fps) plus flush-on-terminal.
        self.frames_since_flush += 1;
        if self.frames_since_flush >= 600 {
            let _ = self.session.flush_scenario_flags();
            self.frames_since_flush = 0;
        }

        if events.terminal {
            let _ = self.session.flush_scenario_flags();
            let outcome = self.session.outcome().unwrap_or("terminal").to_string();
            return Ok((FrameOutcome::Terminal(outcome), true));
        }
        if events.choice_presented {
            self.keyboard_highlight = None;
            self.hover_highlight = None;
        }
        Ok((FrameOutcome::Running, true))
    }

    /// Interactive choice input mirroring Main.cs HandleChoiceInput:
    /// up/down cycling with wrap starting at row 0, pointer hover
    /// hit-testing the FFI row rects, click selects the hovered row,
    /// accept selects the keyboard highlight.
    fn handle_choice_input(
        &mut self,
        accept_edge: bool,
        input: &InputFrame,
        up_edge: bool,
        down_edge: bool,
    ) {
        let count = self.session.choices().len();
        if count == 0 {
            return;
        }
        if up_edge || down_edge {
            let current = self.keyboard_highlight;
            let next = match (current, down_edge) {
                (None, _) => 0,
                (Some(index), true) => (index + 1) % count,
                (Some(index), false) => (index + count - 1) % count,
            };
            self.keyboard_highlight = Some(next);
            self.session.highlight_choice(Some(next));
        }

        // Pointer hover hit-test in engine-viewport coordinates.
        if let Some(pointer) = input.pointer {
            let mut hover = None;
            for row in 0..count {
                if let Some([x, y, w, h]) = self.session.choice_row_rect(row) {
                    let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
                    if pointer.x >= x && pointer.x < x + w && pointer.y >= y && pointer.y < y + h {
                        hover = Some(row);
                        break;
                    }
                }
            }
            if hover != self.hover_highlight {
                self.hover_highlight = hover;
                if let Some(row) = hover {
                    self.keyboard_highlight = Some(row);
                    self.session.highlight_choice(Some(row));
                }
            }
            if pointer.click_edge {
                if let Some(row) = hover {
                    let _ = self.session.select_choice(row);
                    self.keyboard_highlight = None;
                    self.hover_highlight = None;
                    return;
                }
            }
        }
        if accept_edge {
            if let Some(row) = self.keyboard_highlight {
                let _ = self.session.select_choice(row);
                self.keyboard_highlight = None;
                self.hover_highlight = None;
            }
        }
    }
}

/// Virtual-time advance for tests: one engine-frame quantum.
pub fn advance_one_frame(host: &mut InteractiveHost) {
    host.advance_audio(ENGINE_FRAME_MS);
}
