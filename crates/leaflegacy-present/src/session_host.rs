//! The owned host: drives a `LeafSession` through the frame-pump loop
//! exactly the way the Godot shell does, with the drain-row audio
//! consumed by the owned Rust mixer and input resolved through the
//! semantic input model.
//!
//! Two modes, same code path — mirroring the Godot host's split:
//! - evidence mode: scripted click-through, frame captures at stop
//!   edges, choice resolution with a scripted row, JSON evidence report
//!   whose capture/choice keys mirror the godot-evidence document shape
//!   so regression comparison is a direct hash list diff.
//! - interactive planning: the same loop driven by a live input source
//!   (host-interactive and Android lanes consume this through the same
//!   `HostDriver` stepping API).
//!
//! Timing honesty: the engine owns virtual time (1000/60 ms per pumped
//! frame). The mixer advances by exactly that quantum per pump in
//! evidence mode, so the event timeline is deterministic and directly
//! comparable across runs. The wall-clock rows in the Godot evidence
//! documents validate the SAME ordinal sequence with wall timestamps —
//! the comparison methodology is documented in the lane evidence.

use crate::audio::AudioMixer;
use crate::frame::Frame;
use leaflegacy_runtime::{LeafSession, SessionConfig};
use leaflegacy_vm::TextOverlay;
use serde::Serialize;
use std::path::PathBuf;

/// Virtual frame quantum of the engine core (session.rs FRAME_MS).
pub const ENGINE_FRAME_MS: f64 = 1000.0 / 60.0;

/// Host configuration: everything a session create plus a drive needs,
/// in the capability-scoped shape the shared architecture prescribes.
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// Read-only game resource root (BAK.PAK/GRP.PAK/FNT.PAK).
    pub game_dir: PathBuf,
    /// Script archive; defaults to game_dir/SDT.PAK when None.
    pub sdt_pak: Option<PathBuf>,
    /// Unicode fallback font bytes.
    pub font: Vec<u8>,
    /// Host-writable save root; None disables write-through.
    pub save_dir: Option<PathBuf>,
    /// Retail msg_wait 0..3.
    pub msg_wait: u32,
    /// Scripted advance budget before the drive ends (evidence mode).
    pub input_advances: u32,
    /// Scripted choice row.
    pub choice_index: u32,
    /// Max choices to resolve before ending.
    pub max_choices: u32,
    /// Stop-frame capture limit.
    pub capture_limit: u32,
    pub max_instructions: u64,
    pub max_frames: u64,
    /// Consume the audio drain through the owned mixer (production
    /// path). False leaves the drain untouched — diagnostic only.
    pub audio_enabled: bool,
    /// Write PNG captures of stop frames into this directory when set
    /// (the headless presenter's visible-artifact dump lane).
    pub capture_dir: Option<PathBuf>,
    /// Explicit generation descriptor forwarded to the session. Required
    /// for Aruruu-generation corpora; see `SessionConfig::profile_override`.
    pub profile_override: Option<leaflegacy_formats::SdtProfile>,
}

impl Default for HostConfig {
    fn default() -> Self {
        HostConfig {
            game_dir: PathBuf::new(),
            sdt_pak: None,
            font: Vec::new(),
            save_dir: None,
            msg_wait: 2,
            input_advances: 200,
            choice_index: 0,
            max_choices: 8,
            capture_limit: 64,
            max_instructions: 200_000,
            max_frames: 500_000,
            audio_enabled: true,
            capture_dir: None,
            profile_override: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct StopCapture {
    pub stop_index: u32,
    pub frame_number: u64,
    pub rgba_sha256: String,
    pub position: String,
}

#[derive(Debug, Serialize)]
pub struct ChoiceRecord {
    pub rows: Vec<String>,
    pub selected_index: u32,
    pub selected_text: String,
    pub frame_number: u64,
    pub position: String,
    pub presentation_rgba_sha256: String,
}

/// The evidence report — same key shape as the Godot host's document
/// (`godot-ffi-frame-driven` becomes `owned-presenter-frame-driven`,
/// the honest naming of what changed; every other key is consumable by
/// the existing comparison tooling unchanged).
#[derive(Debug, Serialize)]
pub struct HostReport {
    pub execution_model: String,
    pub outcome: String,
    pub frames_pumped: u64,
    pub total_stops: u32,
    pub advances: u32,
    pub pump_iterations: u64,
    pub captures: Vec<StopCapture>,
    pub choices: Vec<ChoiceRecord>,
    pub audio: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostOutcome {
    AdvanceLimit,
    ChoiceLimit,
    Terminal(String),
    DriverIterationLimit,
    PumpError(String),
}

/// The live driver: owns session + mixer, steps one frame at a time.
/// Interactive lanes drive this with real input; the evidence runner
/// (`run_host`) drives it with the scripted input track.
pub struct HostDriver {
    pub session: LeafSession,
    pub mixer: AudioMixer,
    pending_click: bool,
    advances: u32,
    pump_iterations: u64,
    captures: Vec<StopCapture>,
    choices: Vec<ChoiceRecord>,
    capture_limit: u32,
    capture_dir: Option<PathBuf>,
}

impl HostDriver {
    pub fn open(config: &HostConfig) -> Result<Self, String> {
        let sdt_pak = config
            .sdt_pak
            .clone()
            .unwrap_or_else(|| config.game_dir.join("SDT.PAK"));
        let session_config = SessionConfig {
            save_directory: config.save_dir.clone(),
            max_instructions: config.max_instructions,
            max_frames: config.max_frames,
            msg_wait: config.msg_wait,
            profile_override: config.profile_override,
            ..SessionConfig::default()
        };
        let session = LeafSession::open(
            config.game_dir.clone(),
            sdt_pak,
            TextOverlay::empty(),
            config.font.clone(),
            session_config,
        )
        .map_err(|error| format!("session open failed: {error}"))?;
        Ok(HostDriver {
            session,
            mixer: AudioMixer::new(),
            pending_click: false,
            advances: 0,
            pump_iterations: 0,
            captures: Vec::new(),
            choices: Vec::new(),
            capture_limit: config.capture_limit,
            capture_dir: config.capture_dir.clone(),
        })
    }

    /// Composite the current frame into a presentation Frame.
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

    /// Drain the engine's audio command FIFO into the mixer, resolving
    /// member bytes through the session payload channel.
    pub fn drain_audio(&mut self) {
        let rows = serialize_drain(&mut self.session);
        for row in rows {
            // The member reader borrows the session while execute()
            // borrows the mixer mutably — split the borrows by draining
            // rows first and resolving members through a re-entrant
            // session lookup. AudioMixer::execute takes the reader as a
            // closure; the closure needs &mut session, so we execute
            // rows one at a time in a small scope.
            let session = &mut self.session;
            let mut reader = |member: &str| session.audio_member_bytes(member).ok();
            self.mixer.execute(&row, &mut reader);
        }
    }

    /// Advance the mixer by one engine frame quantum.
    pub fn advance_audio(&mut self) {
        let session = &mut self.session;
        let mut reader = |member: &str| session.audio_member_bytes(member).ok();
        self.mixer.advance(ENGINE_FRAME_MS, &mut reader);
    }

    /// Step the evidence drive one frame. Returns Some(outcome) when
    /// the drive is finished.
    pub fn step_evidence(&mut self, config: &HostConfig) -> Result<Option<HostOutcome>, String> {
        self.pump_iterations += 1;
        if self.pump_iterations > 2_000_000 {
            return Ok(Some(HostOutcome::DriverIterationLimit));
        }
        let click = std::mem::take(&mut self.pending_click);
        let events = self
            .session
            .pump_frame(click)
            .map_err(|error| format!("pump failed: {error}"))?;
        if config.audio_enabled {
            self.drain_audio();
            self.advance_audio();
        }
        if events.terminal {
            let outcome = self
                .session
                .outcome()
                .unwrap_or("terminal")
                .to_string();
            return Ok(Some(HostOutcome::Terminal(outcome)));
        }
        if events.stop_reached {
            if self.captures.len() < self.capture_limit as usize {
                self.capture_stop()?;
            }
            if self.advances < config.input_advances {
                self.advances += 1;
                self.pending_click = true;
            } else {
                return Ok(Some(HostOutcome::AdvanceLimit));
            }
        }
        if events.choice_presented {
            if self.choices.len() >= config.max_choices as usize {
                return Ok(Some(HostOutcome::ChoiceLimit));
            }
            self.resolve_choice(config.choice_index)?;
        }
        Ok(None)
    }

    fn capture_stop(&mut self) -> Result<(), String> {
        let frame = self.composite()?;
        let stop_index = self.session.total_stops();
        if let Some(dir) = self.capture_dir.clone() {
            let path = dir.join(format!("stop-{stop_index:03}.png"));
            let _ = std::fs::create_dir_all(&dir);
            let _ = crate::frame::write_png(&frame, &path);
        }
        self.captures.push(StopCapture {
            stop_index,
            frame_number: self.session.frames(),
            rgba_sha256: frame.sha256_hex(),
            position: format!(
                "{}@{}",
                self.session.current_member(),
                self.session.pending_instruction_offset()
            ),
        });
        Ok(())
    }

    /// Scripted choice resolution mirroring the Godot evidence mode:
    /// capture the presentation frame, then select the scripted row.
    fn resolve_choice(&mut self, choice_index: u32) -> Result<(), String> {
        let rows: Vec<String> = self
            .session
            .choices()
            .iter()
            .map(|choice| choice.text.clone())
            .collect();
        let count = rows.len() as u32;
        let selected = choice_index.min(count.saturating_sub(1));
        let frame = self.composite()?;
        let presentation_hash = frame.sha256_hex();
        let frame_number = self.session.frames();
        let position = format!(
            "{}@{}",
            self.session.current_member(),
            self.session.pending_instruction_offset()
        );
        self.session
            .select_choice(selected as usize)
            .map_err(|error| format!("choice select failed: {error}"))?;
        self.choices.push(ChoiceRecord {
            rows: rows.clone(),
            selected_index: selected,
            selected_text: rows.get(selected as usize).cloned().unwrap_or_default(),
            frame_number,
            position,
            presentation_rgba_sha256: presentation_hash,
        });
        Ok(())
    }
}

/// Serialize the engine's pending audio commands into drain rows in
/// the exact wire format of `ll_audio_drain`, then drain the queue.
/// Kept byte-identical to the FFI serialization so a host migrating
/// from FFI consumption sees zero protocol drift.
fn serialize_drain(session: &mut LeafSession) -> Vec<String> {
    use leaflegacy_runtime::AudioCommand;
    let mut rows = Vec::new();
    for command in session.audio_commands_peek() {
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
        session.drain_audio_commands();
    }
    rows
}

/// Run the scripted evidence drive — the regression oracle runner.
pub fn run_host(config: &HostConfig) -> Result<HostReport, String> {
    let mut driver = HostDriver::open(config)?;
    let outcome = loop {
        match driver.step_evidence(config)? {
            Some(outcome) => break outcome,
            None => continue,
        }
    };
    let outcome_text = match &outcome {
        HostOutcome::AdvanceLimit => "advance-limit".to_string(),
        HostOutcome::ChoiceLimit => "choice-limit".to_string(),
        HostOutcome::Terminal(text) => text.clone(),
        HostOutcome::DriverIterationLimit => "driver-iteration-limit".to_string(),
        HostOutcome::PumpError(error) => format!("pump-error: {error}"),
    };
    Ok(HostReport {
        execution_model: "owned-presenter-frame-driven".to_string(),
        outcome: outcome_text,
        frames_pumped: driver.session.frames(),
        total_stops: driver.session.total_stops(),
        advances: driver.advances,
        pump_iterations: driver.pump_iterations,
        captures: driver.captures,
        choices: driver.choices,
        audio: driver.mixer.evidence(),
    })
}
