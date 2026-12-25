//! JNI glue: the Android-lane host loop per docs/presentation-module.md §6.
//!
//! Threading model:
//! - The Java activity creates the host on its render thread and drives
//!   `nativePump` once per vsync (Choreographer). All session/presenter
//!   access happens on that thread.
//! - The AAudio data callback runs on a real-time audio thread and only
//!   touches the audio ring: the pump thread publishes mixed PCM blocks
//!   into an atomic ring buffer; the callback copies them out.
//!   Mixer state machine advancement happens on the pump thread only, so
//!   the drain-row protocol keeps a single-threaded authority.
//!
//! Frame presentation: ANativeWindow lock/post of the scaler output,
//! stateless per frame — surface loss recovery is lock-new-buffer/post.
//!
//! Input: the Java lane translates key/touch/motion events into the flat
//! producer calls below; the pad translation (multi-source merge, repeat
//! cadence) happens in `pad.rs` on the pump thread.

use crate::host::{FrameOutcome, InteractiveConfig, InteractiveHost};
use leaflegacy_present::frame::{Frame, ScaleMode, scale_frame};
use leaflegacy_present::input::{InputFrame, PointerState};
use leaflegacy_present::touch::{RawTouch, TouchGesture, TouchRecognizer};
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jstring};
use jni::JNIEnv;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

const TAG: &str = "leaflegacy-present";

/// Scale mode the device lane presents in: aspect-preserving fit, the
/// launcher's documented default for this generation.
const SCALE_MODE: ScaleMode = ScaleMode::Fit;

struct HostState {
    host: InteractiveHost,
    window: Option<ndk::native_window::NativeWindow>,
    /// Pending input events queued by the Java-side producers, drained at
    /// the top of each pump. Event production happens on the UI thread,
    /// consumption on the render thread — the queue is the handoff.
    pending: Vec<InputEvent>,
    keys: KeyHeld,
    scale_mode: ScaleMode,
    status: String,
    /// The platform-neutral gesture recognizer (leaflegacy-present).
    /// Java forwards raw multi-touch events with both-finger average
    /// coordinates and the uptimeMillis clock; disambiguation — tap vs
    /// double-tap vs drag vs cancellation — happens here on the pump
    /// thread, keeping semantic authority host-neutral exactly as the
    /// input.rs contract prescribes.
    recognizer: TouchRecognizer,
    /// Latest uptimeMillis-domain clock observation — fed by touch events
    /// and by `nativeTouchClock` once per pump so the recognizer's
    /// deferred resolutions (double-tap window expiry) advance in wall
    /// time even during idle frames.
    last_clock_ms: u64,
}

/// Map one resolved recognizer effect onto the InputFrame surface.
/// Centralized so both the event-drain path and the per-frame tick path
/// apply identical semantics.
fn apply_gesture(gesture: TouchGesture, input: &mut InputFrame, click_edge: &mut bool) {
    match gesture {
        TouchGesture::Tap => *click_edge = true,
        TouchGesture::Menu => input.menu_edge = true,
        TouchGesture::Backlog => input.backlog_edge = true,
        TouchGesture::ScrollUp => input.up_edge = true,
        TouchGesture::ScrollDown => input.down_edge = true,
        TouchGesture::Reset => {}
    }
}

#[derive(Debug, Clone)]
enum InputEvent {
    Key { keycode: i32, pressed: bool },
    /// A raw touch observation. `avg` is the two-finger average position
    /// for chord events (SecondDown/Move while two fingers are down),
    /// the pressing finger position otherwise. `at_ms` is the platform
    /// uptimeMillis clock at event time.
    Touch { x: f32, y: f32, kind: TouchKind, at_ms: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TouchKind {
    Down,
    Up,
    Move,
    SecondDown,
    SecondUp,
    Cancel,
}

#[derive(Debug, Default)]
struct KeyHeld {
    ctrl: bool,
    f1: bool,
    f5: bool,
    enter: bool,
}

/// Android keycodes the keyboard lane consumes.
const KEY_CTRL_LEFT: i32 = 113;
const KEY_CTRL_RIGHT: i32 = 114;
const KEY_F1: i32 = 131;
const KEY_F2: i32 = 132;
const KEY_F3: i32 = 133;
const KEY_F5: i32 = 135;
const KEY_ENTER: i32 = 66;
const KEY_SPACE: i32 = 62;
const KEY_ESCAPE: i32 = 111;
const KEY_BACK: i32 = 4;

/// HostState contains the AudioMixer's Rc-shared decode caches, which are
/// not Send. The mutex guarantees exclusive access — no two threads ever
/// touch the state simultaneously, and the Rc values never escape the
/// mixer — so the cross-thread handoff through the mutex is sound.
struct SendHost(Box<HostState>);
unsafe impl Send for SendHost {}

impl std::ops::Deref for SendHost {
    type Target = HostState;
    fn deref(&self) -> &HostState {
        &self.0
    }
}
impl std::ops::DerefMut for SendHost {
    fn deref_mut(&mut self) -> &mut HostState {
        &mut self.0
    }
}

static HOST: Mutex<Option<SendHost>> = Mutex::new(None);
/// Set when the pump hit a terminal session state; the Java lane polls
/// this to finish the activity.
static TERMINAL: AtomicBool = AtomicBool::new(false);

fn log_line(message: &str) {
    log::info!("{TAG}: {message}");
}

fn jni_string(env: &mut JNIEnv, value: JString) -> String {
    if value.is_null() {
        return String::new();
    }
    env.get_string(&value)
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "system" fn JNI_OnLoad(
    _vm: jni::JavaVM,
    _reserved: *mut std::ffi::c_void,
) -> jni::sys::jint {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag(TAG),
    );
    jni::sys::JNI_VERSION_1_6
}

/// Create the session host. Called once before the first pump. Returns 0
/// on success; on failure a Java exception is pending and the return is -1.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeCreate(
    mut env: JNIEnv,
    _class: JClass,
    game_dir: JString,
    sdt_pak: JString,
    save_dir: JString,
    font_path: JString,
    msg_wait: jint,
) -> jint {
    let game_dir = jni_string(&mut env, game_dir);
    let sdt_pak = jni_string(&mut env, sdt_pak);
    let save_dir = jni_string(&mut env, save_dir);
    let font_path = jni_string(&mut env, font_path);
    let font = match std::fs::read(&font_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = env.throw_new(
                "java/lang/IllegalStateException",
                format!("font unreadable at {font_path}: {error}"),
            );
            return -1;
        }
    };
    let config = InteractiveConfig {
        game_dir: std::path::PathBuf::from(&game_dir),
        sdt_pak: if sdt_pak.is_empty() { None } else { Some(std::path::PathBuf::from(sdt_pak)) },
        font,
        save_dir: if save_dir.is_empty() { None } else { Some(std::path::PathBuf::from(save_dir)) },
        msg_wait: msg_wait as u32,
        // The Android lane's pack pass-through is launcher-side Java work
        // (the LeaflegacyActivity integration owns pack installation);
        // the field exists for the desktop lane. Android runs original
        // text until the launcher wires it.
        pack: None,
        // Generation-descriptor pass-through is launcher-side Java work
        // exactly like the pack seam; Android onboards the auto-detected
        // generations until the launcher wires explicit profile selection.
        profile_override: None,
    };
    match InteractiveHost::open(&config) {
        Ok(host) => {
            log_line(&format!("session created: game_dir={game_dir}"));
            let mut guard = HOST.lock().unwrap();
            *guard = Some(SendHost(Box::new(HostState {
                host,
                window: None,
                pending: Vec::new(),
                keys: KeyHeld::default(),
                scale_mode: SCALE_MODE,
                status: "running".to_string(),
                recognizer: TouchRecognizer::new(),
                last_clock_ms: 0,
            })));
            TERMINAL.store(false, Ordering::Relaxed);
            0
        }
        Err(error) => {
            let _ = env.throw_new("java/lang/IllegalStateException", format!("session open failed: {error}"));
            -1
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeSurfaceReady(
    env: JNIEnv,
    _class: JClass,
    surface: jni::objects::JObject,
) {
    if surface.is_null() {
        return;
    }
    // ANativeWindow_fromSurface acquires a reference we take ownership of.
    let ptr = unsafe {
        ndk_sys::ANativeWindow_fromSurface(env.get_raw(), surface.as_raw())
    };
    let mut guard = HOST.lock().unwrap();
    if let Some(state) = guard.as_mut() {
        if let Some(ptr) = std::ptr::NonNull::new(ptr) {
            state.window = Some(unsafe { ndk::native_window::NativeWindow::from_ptr(ptr) });
            log_line("surface attached");
        } else {
            log::error!("{TAG}: ANativeWindow_fromSurface returned null");
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeSurfaceLost(
    _env: JNIEnv,
    _class: JClass,
) {
    let mut guard = HOST.lock().unwrap();
    if let Some(state) = guard.as_mut() {
        state.window = None;
        log_line("surface detached");
    }
}

/// Key event production from the Java activity. Pad keycodes route into
/// the pad translation layer; keyboard-shaped keys (F1/F2/F3/F5, ctrl,
/// enter/space, escape/back) feed the edge surface directly. Returns
/// whether the event was consumed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeKeyEvent(
    _env: JNIEnv,
    _class: JClass,
    keycode: jint,
    pressed: jboolean,
) -> jboolean {
    let pressed = pressed != 0;
    let mut guard = HOST.lock().unwrap();
    let Some(state) = guard.as_mut() else {
        return 0;
    };
    // Pad buttons first — GamepadInput consumes them entirely (including
    // the dpad keycodes, which on Android serve both pad hats and
    // keyboard arrows; direction semantics are identical either way).
    if state.host.pad.key_event(keycode, pressed) {
        return 1;
    }
    match keycode {
        KEY_CTRL_LEFT | KEY_CTRL_RIGHT => state.keys.ctrl = pressed,
        KEY_F1 => {
            if pressed {
                state.keys.f1 = true;
            }
        }
        KEY_F5 => {
            if pressed {
                state.keys.f5 = true;
            }
        }
        KEY_ENTER | KEY_SPACE => {
            if pressed && !state.keys.enter {
                state.pending.push(InputEvent::Key { keycode, pressed: true });
            }
            state.keys.enter = pressed;
        }
        KEY_F2 | KEY_F3 => {
            if pressed {
                state.pending.push(InputEvent::Key { keycode, pressed: true });
            }
        }
        KEY_ESCAPE | KEY_BACK => {
            if pressed {
                state.pending.push(InputEvent::Key { keycode, pressed: true });
            }
        }
        _ => return 0,
    }
    1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeMotionEvent(
    _env: JNIEnv,
    _class: JClass,
    stick_x: jni::sys::jfloat,
    stick_y: jni::sys::jfloat,
    hat_x: jni::sys::jfloat,
    hat_y: jni::sys::jfloat,
    ltrigger: jni::sys::jfloat,
    rtrigger: jni::sys::jfloat,
) {
    let mut guard = HOST.lock().unwrap();
    if let Some(state) = guard.as_mut() {
        state
            .host
            .pad
            .motion_event(stick_x, stick_y, hat_x, hat_y, ltrigger, rtrigger);
    }
}

/// Touch production. x/y are in engine-viewport coordinates — the Java
/// layer has already mapped through the presentation scale rect, which it
/// reads back through nativeScaleRect. For two-finger chord events the
/// coordinates are the two-finger average (the recognizer's drag input);
/// `at_ms` is the uptimeMillis clock at event time so the recognizer's
/// double-tap timing is the platform's, not the pump cadence's.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeTouchEvent(
    _env: JNIEnv,
    _class: JClass,
    x: jni::sys::jfloat,
    y: jni::sys::jfloat,
    kind: jint,
    at_ms: jni::sys::jlong,
) {
    let mut guard = HOST.lock().unwrap();
    if let Some(state) = guard.as_mut() {
        let kind = match kind {
            0 => TouchKind::Down,
            1 => TouchKind::Up,
            2 => TouchKind::Move,
            4 => TouchKind::SecondUp,
            5 => TouchKind::Cancel,
            _ => TouchKind::SecondDown,
        };
        state.pending.push(InputEvent::Touch { x, y, kind, at_ms: at_ms.max(0) as u64 });
    }
}

/// Report the presentation rectangle for the current surface so the Java
/// touch lane can map input coordinates: returns
/// [dst_x, dst_y, dst_w, dst_h] in surface pixels, or empty without a
/// surface.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeScaleRect<'a>(
    env: JNIEnv<'a>,
    _class: JClass,
) -> jni::objects::JIntArray<'a> {
    let guard = HOST.lock().unwrap();
    let zero = env.new_int_array(0).unwrap();
    let Some(state) = guard.as_ref() else {
        return zero;
    };
    let Some(window) = state.window.as_ref() else {
        return zero;
    };
    let (vw, vh) = (window.width() as u32, window.height() as u32);
    let (dx, dy, dw, dh) = leaflegacy_present::frame::fit_rect(800, 600, vw, vh, state.scale_mode);
    let out = env.new_int_array(4).unwrap();
    let _ = env.set_int_array_region(&out, 0, &[dx as i32, dy as i32, dw as i32, dh as i32]);
    out
}

/// One vsync pump. Returns 1 while the session runs, 0 when it reached a
/// terminal state — the Java lane finishes the activity. `now_ms` is the
/// platform uptimeMillis clock at pump time: the gesture recognizer's
/// deferred resolutions advance in wall time even during idle frames
/// (no touch events), which is what makes the double-tap window expire.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativePump(
    _env: JNIEnv,
    _class: JClass,
    wall_delta_ms: jni::sys::jdouble,
    now_ms: jni::sys::jlong,
) -> jint {
    let mut guard = HOST.lock().unwrap();
    let Some(state) = guard.as_mut() else {
        return 0;
    };
    if TERMINAL.load(Ordering::Relaxed) {
        return 0;
    }

    // Drain queued input events into the edge/held surface for this frame.
    let mut input = InputFrame::default();
    let mut pointer_pos: Option<(f32, f32)> = None;
    let mut click_edge = false;
    // The wall clock moves forward every pump even with no touch input;
    // event timestamps refine it within the frame.
    let mut last_touch_at_ms = (now_ms.max(0) as u64).max(state.last_clock_ms);
    let events = std::mem::take(&mut state.pending);
    for event in events {
        match event {
            InputEvent::Key { keycode, pressed } => {
                let _ = pressed;
                match keycode {
                    KEY_ENTER | KEY_SPACE => input.accept_edge = true,
                    KEY_F2 => input.save_edge = true,
                    KEY_F3 => input.load_edge = true,
                    KEY_ESCAPE | KEY_BACK => input.cancel_edge = true,
                    _ => {}
                }
            }
            InputEvent::Touch { x, y, kind, at_ms } => {
                pointer_pos = Some((x, y));
                let raw = match kind {
                    TouchKind::Down => Some(RawTouch::Down { x, y }),
                    TouchKind::SecondDown => Some(RawTouch::SecondDown { x, y }),
                    TouchKind::Move => Some(RawTouch::Move { x, y }),
                    TouchKind::SecondUp => Some(RawTouch::SecondUp),
                    TouchKind::Up => Some(RawTouch::Up),
                    TouchKind::Cancel => Some(RawTouch::Cancel),
                };
                if let Some(raw) = raw {
                    for gesture in state.recognizer.feed(raw, at_ms) {
                        apply_gesture(gesture, &mut input, &mut click_edge);
                    }
                }
                last_touch_at_ms = at_ms;
            }
        }
    }
    // The recognizer's deferred resolutions (the backlog edge of a lone
    // two-finger tap expires its double-tap window; overlong chord
    // disqualification) advance in wall time even when no touch event
    // arrived this frame — tick with the latest observed clock.
    state.last_clock_ms = last_touch_at_ms;
    for gesture in state.recognizer.tick(last_touch_at_ms) {
        apply_gesture(gesture, &mut input, &mut click_edge);
    }
    // Held/edge keyboard surface: F1/F5 are edge-triggered, consumed once.
    input.ctrl_skip_held = state.keys.ctrl;
    if state.keys.f1 {
        state.keys.f1 = false;
        input.backlog_edge = true;
    }
    if state.keys.f5 {
        state.keys.f5 = false;
        input.read_skip_edge = true;
    }
    if let Some((x, y)) = pointer_pos {
        input.pointer = Some(PointerState { x, y, click_edge });
    }

    let pad = state.host.pad.take_snapshot();
    match state.host.step(&input, pad) {
        Ok((FrameOutcome::Running, _)) => {
            state.host.advance_audio(wall_delta_ms);
            present(state);
            1
        }
        Ok((FrameOutcome::Terminal(outcome), _)) => {
            state.status = format!("terminal: {outcome}");
            log_line(&format!("session terminal: {outcome}"));
            TERMINAL.store(true, Ordering::Relaxed);
            present(state);
            0
        }
        Err(error) => {
            state.status = format!("pump error: {error}");
            log::error!("{TAG}: pump error: {error}");
            TERMINAL.store(true, Ordering::Relaxed);
            0
        }
    }
}

/// Present the composited frame into the ANativeWindow. Stateless per
/// frame: surface loss simply skips presentation until the next attach.
fn present(state: &mut HostState) {
    let Some(window) = state.window.as_ref() else {
        return;
    };
    let frame = match state.host.composite() {
        Ok(frame) => frame,
        Err(error) => {
            log::error!("{TAG}: composite failed: {error}");
            return;
        }
    };
    let (vw, vh) = (window.width().max(1) as u32, window.height().max(1) as u32);
    let scaled = if vw == frame.width && vh == frame.height {
        frame
    } else {
        scale_frame(&frame, vw, vh, state.scale_mode)
    };
    present_window(window, &scaled);
}

/// Blit one frame into the window buffer. R8G8B8A8 and R8G8B8X8 are
/// byte-compatible for opaque presentation (the X byte is ignored), so
/// the copy is a straight row-wise memcpy honoring the buffer stride.
fn present_window(window: &ndk::native_window::NativeWindow, frame: &Frame) {
    use ndk::hardware_buffer_format::HardwareBufferFormat;
    // Pin the geometry so the buffer shape matches our frame exactly;
    // the composer reallocates when it differs. RGBX is preferred —
    // opaque presentation, no alpha composition cost.
    let format = match window.format() {
        HardwareBufferFormat::R8G8B8A8_UNORM | HardwareBufferFormat::R8G8B8X8_UNORM => window.format(),
        _ => HardwareBufferFormat::R8G8B8X8_UNORM,
    };
    let _ = window.set_buffers_geometry(
        frame.width as i32,
        frame.height as i32,
        Some(format),
    );
    let mut guard = match window.lock(None) {
        Ok(guard) => guard,
        Err(error) => {
            log::error!("{TAG}: window lock failed: {error}");
            return;
        }
    };
    let stride_pixels = guard.stride();
    let width = frame.width as usize;
    let height = frame.height as usize;
    if stride_pixels < width || guard.height() < height {
        log::error!("{TAG}: window buffer smaller than frame");
        return;
    }
    if let Some(lines) = guard.lines() {
        for (row, line) in lines.take(height).enumerate() {
            let src = &frame.rgba[row * width * 4..(row + 1) * width * 4];
            let dst = &mut line[..width * 4];
            for (d, s) in dst.iter_mut().zip(src.iter()) {
                d.write(*s);
            }
        }
    }
    // guard drop posts the buffer.
}

/// Simple SPSC ring of f32 stereo frames shared between the pump thread
/// (producer) and the AAudio callback (consumer). Underrun outputs
/// silence — correct behavior for a text-paced VN.
struct AudioRing {
    buffer: Vec<std::sync::atomic::AtomicU32>,
    capacity_frames: usize,
    write_pos: std::sync::atomic::AtomicUsize,
    read_pos: std::sync::atomic::AtomicUsize,
}

impl AudioRing {
    fn new(capacity_frames: usize) -> Self {
        let mut buffer = Vec::with_capacity(capacity_frames * 2);
        for _ in 0..capacity_frames * 2 {
            buffer.push(std::sync::atomic::AtomicU32::new(0));
        }
        AudioRing {
            buffer,
            capacity_frames,
            write_pos: std::sync::atomic::AtomicUsize::new(0),
            read_pos: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Write interleaved stereo frames; drops the tail when full —
    /// audio must never block the pump.
    fn write(&self, samples: &[f32]) -> usize {
        let frames = samples.len() / 2;
        let write = self.write_pos.load(Ordering::Relaxed);
        let read = self.read_pos.load(Ordering::Acquire);
        let used = write.wrapping_sub(read);
        let free = self.capacity_frames.saturating_sub(used);
        let count = frames.min(free);
        for frame in 0..count {
            let base = write.wrapping_add(frame) % self.capacity_frames;
            self.buffer[base * 2].store(samples[frame * 2].to_bits(), Ordering::Relaxed);
            self.buffer[base * 2 + 1].store(samples[frame * 2 + 1].to_bits(), Ordering::Relaxed);
        }
        self.write_pos.store(write.wrapping_add(count), Ordering::Release);
        count
    }

    fn read(&self, out: &mut [f32]) -> usize {
        let frames = out.len() / 2;
        let write = self.write_pos.load(Ordering::Acquire);
        let read = self.read_pos.load(Ordering::Relaxed);
        let available = write.wrapping_sub(read).min(self.capacity_frames);
        let count = frames.min(available);
        for frame in 0..count {
            let base = read.wrapping_add(frame) % self.capacity_frames;
            out[frame * 2] = f32::from_bits(self.buffer[base * 2].load(Ordering::Relaxed));
            out[frame * 2 + 1] = f32::from_bits(self.buffer[base * 2 + 1].load(Ordering::Relaxed));
        }
        // Zero-fill the underrun tail.
        for frame in count..frames {
            out[frame * 2] = 0.0;
            out[frame * 2 + 1] = 0.0;
        }
        self.read_pos.store(read.wrapping_add(count), Ordering::Release);
        count
    }
}

static AUDIO_RING: std::sync::OnceLock<AudioRing> = std::sync::OnceLock::new();

fn audio_ring() -> &'static AudioRing {
    AUDIO_RING.get_or_init(|| AudioRing::new(44100)) // 1s of stereo at MIX_RATE
}

/// AudioStream is not Send because of the callback trait objects, but the
/// AAudio stream-control API (start/pause/stop) is thread-safe in practice
/// and the stream lives activity-lifetime here behind the mutex.
struct SendStream(Box<ndk::audio::AudioStream>);
unsafe impl Send for SendStream {}

static STREAM: Mutex<Option<SendStream>> = Mutex::new(None);

/// Start the AAudio output stream. Called by the Java lane after
/// nativeCreate. The pump thread publishes mixed blocks via
/// nativeAudioPump; the callback consumes them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeAudioStart(
    _env: JNIEnv,
    _class: JClass,
) -> jint {
    use ndk::audio::{AudioDirection, AudioFormat, AudioPerformanceMode, AudioSharingMode, AudioStreamBuilder};
    use ndk::audio::AudioCallbackResult;
    let ring = audio_ring();
    let ring_ptr: *const AudioRing = ring;
    let callback = move |_stream: &ndk::audio::AudioStream, data: *mut std::ffi::c_void, frames: i32| {
        let ring = unsafe { &*ring_ptr };
        let out = unsafe {
            std::slice::from_raw_parts_mut(data as *mut f32, frames as usize * 2)
        };
        ring.read(out);
        AudioCallbackResult::Continue
    };
    let builder = AudioStreamBuilder::new()
        .expect("aaudio builder")
        .direction(AudioDirection::Output)
        .sharing_mode(AudioSharingMode::Shared)
        .performance_mode(AudioPerformanceMode::LowLatency)
        .format(AudioFormat::PCM_Float)
        .channel_count(2)
        .sample_rate(leaflegacy_present::audio::MIX_RATE as i32)
        .data_callback(Box::new(callback));
    match builder.open_stream() {
        Ok(stream) => {
            let _ = stream.request_start();
            let mut guard = STREAM.lock().unwrap();
            *guard = Some(SendStream(Box::new(stream)));
            0
        }
        Err(error) => {
            log::error!("{TAG}: aaudio open failed: {error:?}");
            -1
        }
    }
}

/// Publish mixed audio blocks. Called from the pump thread once per
/// vsync: renders the mixer's current snapshot into the ring. The amount
/// rendered is bounded by the wall delta so the ring neither overruns
/// nor starves at steady state.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeAudioPump(
    _env: JNIEnv,
    _class: JClass,
    wall_delta_ms: jni::sys::jdouble,
) {
    let mut guard = HOST.lock().unwrap();
    let Some(state) = guard.as_mut() else {
        return;
    };
    // Render slightly more than the wall delta (1.5x headroom) so jitter
    // in pump cadence never underruns the callback.
    let frames = ((wall_delta_ms.max(1.0) * 1.5 / 1000.0) * leaflegacy_present::audio::MIX_RATE as f64)
        .ceil() as usize;
    let frames = frames.clamp(64, 8192);
    let mut block = vec![0.0f32; frames * 2];
    state.host.mixer.mix(&mut block);
    audio_ring().write(&block);
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeAudioPause(
    _env: JNIEnv,
    _class: JClass,
) {
    let guard = STREAM.lock().unwrap();
    if let Some(stream) = guard.as_ref() {
        let _ = stream.0.request_pause();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeAudioResume(
    _env: JNIEnv,
    _class: JClass,
) {
    let guard = STREAM.lock().unwrap();
    if let Some(stream) = guard.as_ref() {
        let _ = stream.0.request_start();
    }
}

/// Flush saves on pause, mirroring the Godot host's flag-flush cadence.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeFlushSaves(
    _env: JNIEnv,
    _class: JClass,
) {
    let mut guard = HOST.lock().unwrap();
    if let Some(state) = guard.as_mut() {
        let _ = state.host.session.flush_scenario_flags();
    }
}

/// Destroy the session host.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeDestroy(
    _env: JNIEnv,
    _class: JClass,
) {
    let mut guard = HOST.lock().unwrap();
    if let Some(mut state) = guard.take() {
        let _ = state.host.session.flush_scenario_flags();
    }
    TERMINAL.store(false, Ordering::Relaxed);
    let mut stream = STREAM.lock().unwrap();
    if let Some(s) = stream.take() {
        let _ = s.0.request_stop();
    }
}

/// Status string for diagnostics/selftest evidence.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_com_xmoezzz_ethornell_LeaflegacyNative_nativeStatus(
    env: JNIEnv,
    _class: JClass,
) -> jstring {
    let guard = HOST.lock().unwrap();
    let status = guard
        .as_ref()
        .map(|s| {
            format!(
                "{} frames={} stops={}",
                s.status,
                s.host.session.frames(),
                s.host.session.total_stops()
            )
        })
        .unwrap_or_else(|| "no-host".to_string());
    env.new_string(status)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
