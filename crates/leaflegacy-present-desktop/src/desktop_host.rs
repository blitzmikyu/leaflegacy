//! The desktop interactive host: winit event loop + softbuffer blit +
//! cpal ring output driving one `InteractiveHost`.
//!
//! Frame discipline mirrors the Android nativePump choreography:
//!   drain input events → resolve through the shared semantic surface →
//!   host.step() → advance mixer by wall delta → composite → scale →
//!   present → publish mixed audio block into the ring.
//!
//! Two drive modes share the loop body:
//! - live: input comes from devices (winit events + gilrs)
//! - scripted: input comes from a `ScriptedInput` track with stop-edge
//!   captures written as evidence — the oracle-validation lane.

use crate::audio_out::{AudioOutput, pump_audio};
use crate::input_map::{DesktopInput, GilrsPad};
use crate::script::{ScriptAction, ScriptedInput};
use leaflegacy_present::frame::{Frame, ScaleMode, fit_rect, scale_frame, write_png};
use leaflegacy_present::input::InputFrame;
use leaflegacy_present::interactive_host::{FrameOutcome, InteractiveConfig, InteractiveHost};
use serde::Serialize;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

/// Engine viewport of the retail generation this host serves.
pub const ENGINE_W: u32 = 800;
pub const ENGINE_H: u32 = 600;

#[derive(Debug, Clone)]
pub struct DesktopConfig {
    pub game_dir: PathBuf,
    pub sdt_pak: Option<PathBuf>,
    pub font: Vec<u8>,
    pub save_dir: Option<PathBuf>,
    pub msg_wait: u32,
    /// Validated kotohako leaf-legacy zip language pack mounted at
    /// session open — the translation-overlay pass-through the desktop
    /// launcher consumes. None runs original script text.
    pub pack: Option<PathBuf>,
    pub scale_mode: ScaleMode,
    /// Initial window size in physical pixels.
    pub window_w: u32,
    pub window_h: u32,
    /// Script actions for the validation lane; None runs live.
    pub script: Option<Vec<ScriptAction>>,
    /// Evidence capture directory (scripted mode).
    pub capture_dir: Option<PathBuf>,
    /// Stop-frame capture limit (scripted mode).
    pub capture_limit: u32,
    /// Evidence JSON output path (scripted mode).
    pub evidence_out: Option<PathBuf>,
    /// Maximum frames before the drive force-terminates (both modes).
    pub max_frames: u64,
    /// Oracle-exact auto-advance: click one frame after every stop edge,
    /// mirroring the headless evidence drive's cadence bit-for-bit. This
    /// is the validation mode — captures then compare capture-for-capture
    /// against the headless oracle chain. The line-protocol script layers
    /// additional interactions (backlog, nonzero choice rows, skip) on
    /// top; auto-advance is the baseline cadence.
    pub auto_advances: u32,
    /// Scripted-lane presentation throttle: present every Nth frame
    /// instead of every frame. 1 presents every frame (the correct
    /// interactive behavior); higher values exist for the composite-
    /// frequency forensics documented in docs/desktop-shell.md — the
    /// engine's composite_frame is not a pure read (the noise state
    /// machine polls an RNG inside it), so compositing frequency is
    /// observable in capture hashes at subpixel level.
    pub present_every: u32,
    /// Mixer pacing mode: false advances the mixer by wall-clock deltas
    /// (the interactive-lane discipline per the design §3); true advances
    /// by the virtual engine-frame quantum per pump, reproducing the
    /// headless oracle's playback-consequence timeline exactly — the
    /// strongest validation posture, used as the second evidence run.
    pub virtual_audio_pacing: bool,
    /// Headless-capable posture: audio device absent or disabled is a
    /// supported configuration (CI containers), mirroring the design's
    /// output-duality — mixer state validation never depends on output.
    pub disable_audio: bool,
    /// Explicit generation descriptor forwarded through the interactive
    /// host to the session (`--profile` on the CLI). Required for
    /// Aruruu-generation corpora; see `SessionConfig::profile_override`.
    pub profile_override: Option<leaflegacy_formats::SdtProfile>,
}

impl Default for DesktopConfig {
    fn default() -> Self {
        DesktopConfig {
            game_dir: PathBuf::new(),
            sdt_pak: None,
            font: Vec::new(),
            save_dir: None,
            msg_wait: 2,
            pack: None,
            scale_mode: ScaleMode::Fit,
            window_w: 800,
            window_h: 600,
            script: None,
            capture_dir: None,
            capture_limit: 64,
            evidence_out: None,
            max_frames: 500_000,
            auto_advances: 0,
            present_every: 1,
            virtual_audio_pacing: false,
            disable_audio: false,
            profile_override: None,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct DesktopCapture {
    pub name: String,
    pub stop_index: u32,
    pub frame_number: u64,
    pub rgba_sha256: String,
    pub position: String,
}

#[derive(Debug, Serialize)]
pub struct DesktopEvidence {
    pub execution_model: String,
    pub outcome: String,
    pub frames_pumped: u64,
    pub total_stops: u32,
    pub captures: Vec<DesktopCapture>,
    pub audio: serde_json::Value,
    pub audio_output: serde_json::Value,
}

struct CaptureState {
    captures: Vec<DesktopCapture>,
    stop_captures: u32,
}

pub struct DesktopApp {
    config: DesktopConfig,
    context: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    window: Option<Rc<Window>>,
    host: Option<InteractiveHost>,
    audio: Option<AudioOutput>,
    input: DesktopInput,
    gilrs: Option<gilrs::Gilrs>,
    pad: GilrsPad,
    scripted: Option<ScriptedInput>,
    capture: CaptureState,
    last_frame: Instant,
    outcome: Option<String>,
    /// Oracle auto-advance state: click edge pending for the next pump,
    /// plus how many auto-advances have fired (the advance-limit
    /// discipline of the headless drive).
    pending_auto_click: bool,
    auto_advances_fired: u32,
    /// The stop count at the last pump — stop-edge detection for the
    /// auto-advance/capture cadence.
    last_stop_count: u32,
}

impl DesktopApp {
    pub fn new(config: DesktopConfig) -> Self {
        let scripted = config.script.clone().map(ScriptedInput::new);
        DesktopApp {
            config,
            context: None,
            surface: None,
            window: None,
            host: None,
            audio: None,
            input: DesktopInput::default(),
            gilrs: gilrs::Gilrs::new().ok(),
            pad: GilrsPad::new(),
            scripted,
            capture: CaptureState {
                captures: Vec::new(),
                stop_captures: 0,
            },
            last_frame: Instant::now(),
            outcome: None,
            pending_auto_click: false,
            auto_advances_fired: 0,
            last_stop_count: 0,
        }
    }

    /// The presentation scale rect for the current window size.
    fn scale_rect(&self) -> (u32, u32, u32, u32) {
        let Some(window) = &self.window else {
            return (0, 0, ENGINE_W, ENGINE_H);
        };
        let size = window.inner_size();
        fit_rect(ENGINE_W, ENGINE_H, size.width.max(1), size.height.max(1), self.config.scale_mode)
    }

    /// One host frame: the shared choreography of input → step → audio →
    /// composite → present. Returns false when the drive ends.
    fn pump(&mut self, event_loop: &ActiveEventLoop) -> bool {
        let wall_delta_ms = self.last_frame.elapsed().as_secs_f64() * 1000.0;
        self.last_frame = Instant::now();

        // Gilrs events: drain all pending into the pad translation layer.
        if let Some(gilrs) = &mut self.gilrs {
            while let Some(event) = gilrs.next_event() {
                self.pad.feed_event(&event);
            }
        }

        let rect = self.scale_rect();
        let auto_advance = self.config.auto_advances > 0;
        let scripted_mode = self.scripted.is_some() || auto_advance;
        let mut input = match &mut self.scripted {
            Some(scripted) => scripted.next_frame(),
            None => {
                if auto_advance {
                    // Oracle validation discipline: device input must not
                    // perturb the drive — the auto-advance lane consumes
                    // only its own injected clicks so the evidence is
                    // reproducible regardless of what the windowing
                    // environment delivers (focus events, stray pointers).
                    InputFrame::default()
                } else {
                    self.input.drain(rect)
                }
            }
        };
        // Oracle auto-advance: inject the pending click edge exactly one
        // frame after the stop that armed it — the headless evidence
        // drive's cadence. Routed through accept_edge identically to a
        // human enter key.
        if auto_advance && std::mem::take(&mut self.pending_auto_click) {
            input.accept_edge = true;
        }
        let pad = self.pad.take_snapshot();
        let captures_this_frame: Vec<String> = self
            .scripted
            .as_ref()
            .map(|s| s.pending_captures.clone())
            .unwrap_or_default();

        // Take the host out of self so session access and presenter/
        // capture access can coexist — the split-borrow discipline the
        // Android lane documents for exactly this struct shape. The host
        // is put back before every return path below.
        let mut host = match self.host.take() {
            Some(host) => host,
            None => return false,
        };

        let step = host.step(&input, pad);
        match step {
            Ok((outcome, _)) => {
                let mixer_dt = if self.config.virtual_audio_pacing {
                    leaflegacy_present::session_host::ENGINE_FRAME_MS
                } else {
                    wall_delta_ms
                };
                host.advance_audio(mixer_dt);
                if let Some(audio) = &self.audio {
                    pump_audio(&host.mixer, audio, wall_delta_ms);
                }
                // Scripted choice auto-resolution, same frame the choice
                // is presented — mirroring the headless evidence drive's
                // resolve_choice timing exactly: the choice blocks the VM
                // and is resolved within the pump iteration that presents
                // it, so the frame cadence matches the oracle.
                if scripted_mode && host.session.choice_presented() {
                    let row = self
                        .scripted
                        .as_mut()
                        .and_then(|s| s.pending_choice.take())
                        .unwrap_or(0);
                    let count = host.session.choices().len() as u32;
                    if count > 0 {
                        let _ = host.session.select_choice(row.min(count - 1) as usize);
                    }
                }
                // Composite + present. Scripted lanes can throttle the
                // presentation rate through present_every — the composite
                // frequency is observable in capture hashes (see config).
                let present_mod = self.config.present_every.max(1);
                if host.session.frames() % present_mod as u64 == 0 {
                    if let Ok(frame) = host.composite() {
                        self.present_frame(&frame);
                    }
                }
                // Scripted captures: one-shot named captures.
                for name in captures_this_frame {
                    self.capture_frame(&mut host, &name);
                }
                // Stop-edge handling, mirroring the headless evidence
                // drive's cadence exactly: capture the stop frame this
                // pump, arm the auto-advance click for the NEXT pump
                // (one frame later — the oracle click timing), and end
                // the drive when the advance budget exhausts at a stop.
                let stops = host.session.total_stops();
                // Quickload edge case: a load jumps the stop count
                // backward, and the session parks at the restored stop
                // edge — a stop transition the edge detector never sees
                // (the count went down, not up). Resync the baseline and
                // arm a click directly so the cadence resumes from the
                // restored position. The oracle drive never exercises
                // loads; this is scripted-lane modality correctness.
                if stops < self.last_stop_count {
                    self.last_stop_count = stops;
                    if auto_advance && !self.pending_auto_click {
                        self.pending_auto_click = true;
                    }
                }
                let stop_edge = stops > self.last_stop_count;
                self.last_stop_count = stops;
                if stop_edge && scripted_mode {
                    if self.capture.stop_captures < self.config.capture_limit {
                        self.capture.stop_captures += 1;
                        let name = format!("stop-{stops:03}");
                        self.capture_frame(&mut host, &name);
                    }
                    if auto_advance {
                        if self.auto_advances_fired < self.config.auto_advances {
                            self.auto_advances_fired += 1;
                            self.pending_auto_click = true;
                        } else {
                            self.host = Some(host);
                            self.finish(event_loop, "advance-limit".to_string());
                            return false;
                        }
                    }
                }
                // Scripted-track exhaustion without auto-advance: the
                // drive ends at the stop edge after the script runs out.
                if !auto_advance {
                    if let Some(scripted) = &self.scripted {
                        if scripted.exhausted() && stop_edge {
                            self.host = Some(host);
                            self.finish(event_loop, "script-exhausted".to_string());
                            return false;
                        }
                    }
                }
                match outcome {
                    FrameOutcome::Running => {
                        if host.session.frames() >= self.config.max_frames {
                            self.host = Some(host);
                            self.finish(event_loop, "frame-limit".to_string());
                            return false;
                        }
                        self.host = Some(host);
                        true
                    }
                    FrameOutcome::Terminal(text) => {
                        self.host = Some(host);
                        self.finish(event_loop, format!("terminal: {text}"));
                        false
                    }
                }
            }
            Err(error) => {
                self.host = Some(host);
                self.finish(event_loop, format!("pump-error: {error}"));
                false
            }
        }
    }

    fn finish(&mut self, event_loop: &ActiveEventLoop, outcome: String) {
        if self.outcome.is_none() {
            self.outcome = Some(outcome.clone());
            if let Some(host) = &mut self.host {
                let _ = host.session.flush_scenario_flags();
            }
            self.write_evidence(&outcome);
        }
        event_loop.exit();
    }

    fn write_evidence(&mut self, outcome: &str) {
        let Some(path) = self.config.evidence_out.clone() else {
            return;
        };
        let Some(host) = &mut self.host else {
            return;
        };
        let audio_output = match &self.audio {
            Some(output) => serde_json::json!({
                "device": output.device_name,
                "sample_rate": output.sample_rate,
                "rate_ratio": output.rate_ratio,
                "active": true,
            }),
            None => serde_json::json!({ "active": false }),
        };
        let evidence = DesktopEvidence {
            execution_model: "desktop-interactive-scripted".to_string(),
            outcome: outcome.to_string(),
            frames_pumped: host.session.frames(),
            total_stops: host.session.total_stops(),
            captures: std::mem::take(&mut self.capture.captures),
            audio: host.mixer.evidence(),
            audio_output,
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match serde_json::to_string_pretty(&evidence) {
            Ok(json) => {
                if let Err(error) = std::fs::write(&path, json) {
                    eprintln!("evidence write failed: {error}");
                }
            }
            Err(error) => eprintln!("evidence serialize failed: {error}"),
        }
    }

    /// Capture one frame: PNG dump (when capture_dir set) plus the hash
    /// record. Hashes the ENGINE-composited frame pre-scaling, exactly
    /// as the headless oracle lane does — the scaler never affects the
    /// oracle per the architecture contract.
    fn capture_frame(&mut self, host: &mut InteractiveHost, name: &str) {
        let Ok(frame) = host.composite() else {
            return;
        };
        if let Some(dir) = &self.config.capture_dir {
            let _ = std::fs::create_dir_all(dir);
            let _ = write_png(&frame, &dir.join(format!("{name}.png")));
        }
        self.capture.captures.push(DesktopCapture {
            name: name.to_string(),
            stop_index: host.session.total_stops(),
            frame_number: host.session.frames(),
            rgba_sha256: frame.sha256_hex(),
            position: format!(
                "{}@{}",
                host.session.current_member(),
                host.session.pending_instruction_offset()
            ),
        });
    }

    /// Present one composited frame through softbuffer: nearest-neighbor
    /// scale into the window viewport then a straight pixel copy. The
    /// presenter is stateless per frame — window resize reallocates the
    /// surface, matching the Android surface-loss posture.
    fn present_frame(&mut self, frame: &Frame) {
        let (Some(surface), Some(window)) = (&mut self.surface, &self.window) else {
            return;
        };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        if let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) {
            let _ = surface.resize(nw, nh);
        }
        let scaled = if frame.width == w && frame.height == h {
            frame.clone()
        } else {
            scale_frame(frame, w, h, self.config.scale_mode)
        };
        let mut buffer = match surface.buffer_mut() {
            Ok(buffer) => buffer,
            Err(_) => return,
        };
        // softbuffer pixels are u32 0x00RRGGBB on every supported lane.
        let pixels: &mut [u32] = &mut buffer;
        for (dst, src) in pixels.iter_mut().zip(scaled.rgba.chunks_exact(4)) {
            let r = src[0] as u32;
            let g = src[1] as u32;
            let b = src[2] as u32;
            *dst = (r << 16) | (g << 8) | b;
        }
        let _ = buffer.present();
    }
}

impl ApplicationHandler for DesktopApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attributes = WindowAttributes::default()
            .with_title("leaflegacy desktop")
            .with_inner_size(winit::dpi::PhysicalSize::new(
                self.config.window_w,
                self.config.window_h,
            ))
            .with_resizable(true);
        let window = match event_loop.create_window(attributes) {
            Ok(window) => Rc::new(window),
            Err(error) => {
                eprintln!("window creation failed: {error}");
                event_loop.exit();
                return;
            }
        };
        let context = softbuffer::Context::new(window.clone());
        let surface = context
            .as_ref()
            .ok()
            .and_then(|ctx| softbuffer::Surface::new(ctx, window.clone()).ok());
        if surface.is_none() {
            eprintln!("softbuffer surface creation failed");
            event_loop.exit();
            return;
        }
        self.context = context.ok();
        self.surface = surface;
        self.window = Some(window);
        self.last_frame = Instant::now();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.finish(event_loop, "window-closed".to_string());
            }
            WindowEvent::KeyboardInput { event, .. } => {
                self.input.key_event(&event.physical_key, event.state);
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.input.mouse_moved(position.x as f32, position.y as f32);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.input.mouse_button(button, state);
            }
            WindowEvent::Resized(_) => {
                // Stateless presenter: the next pump re-scales into the
                // new viewport; nothing to do here.
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.outcome.is_some() {
            return;
        }
        if self.window.is_some() && self.host.is_some() {
            self.pump(event_loop);
        }
        // Frame pacing: live mode targets the retail 60fps frame quantum
        // in wall time, mirroring the device lanes' vsync pacing — the
        // pump consumes the real elapsed delta for audio advancement, so
        // pacing jitter never distorts playback timing. Scripted drives
        // run unpaced: the oracle compares frame content (virtual-time
        // deterministic) and audio COMMAND rows (also deterministic);
        // wall-paced playback consequences are informational per the
        // presentation-module design §3 in every lane.
        if self.scripted.is_none() && self.config.auto_advances == 0 {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + std::time::Duration::from_micros(16_666),
            ));
        }
    }
}

/// Run the desktop host. Blocks until the drive ends; returns the
/// outcome string for CLI reporting/evidence.
pub fn run_desktop(config: DesktopConfig) -> Result<String, String> {
    // Open the session BEFORE the event loop starts. Session open parses
    // the archives and takes seconds — blocking inside the resumed()
    // callback starves the compositor event queue, and the WSLg/weston
    // compositor kills unresponsive clients (the connection-reset death
    // this lane measured at a consistent ~2.3s, exactly the session-open
    // duration). Platform lesson documented in docs/desktop-shell.md:
    // heavy initialization belongs before run_app, never inside it.
    let interactive_config = InteractiveConfig {
        game_dir: config.game_dir.clone(),
        sdt_pak: config.sdt_pak.clone(),
        font: config.font.clone(),
        save_dir: config.save_dir.clone(),
        msg_wait: config.msg_wait,
        pack: config.pack.clone(),
        profile_override: config.profile_override,
    };
    let host = InteractiveHost::open(&interactive_config)
        .map_err(|error| format!("session open failed: {error}"))?;
    let audio = if config.disable_audio {
        None
    } else {
        let output = AudioOutput::open();
        if output.is_none() {
            eprintln!("no audio output device — running silent (supported posture)");
        }
        output
    };
    let event_loop = EventLoop::new().map_err(|error| format!("event loop: {error}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = DesktopApp::new(config);
    app.host = Some(host);
    app.audio = audio;
    event_loop
        .run_app(&mut app)
        .map_err(|error| format!("event loop run: {error}"))?;
    Ok(app.outcome.unwrap_or_else(|| "no-outcome".to_string()))
}
