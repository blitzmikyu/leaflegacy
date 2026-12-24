//! C ABI boundary for the interactive leaf-legacy engine session.
//!
//! This crate exposes the validated `LeafSession` engine core to non-Rust
//! hosts — initially the Godot mono shell — through a narrow, explicit C
//! interface. The engine semantics live entirely in `leaflegacy-runtime`;
//! this layer only marshals calls and bytes across the boundary.
//!
//! Contract notes for hosts:
//! - All functions are single-threaded: call them from one host thread only.
//! - Paths are UTF-8 byte strings (not NUL-terminated; explicit lengths).
//! - The framebuffer is 800x600 RGBA8, row-major, tightly packed.
//! - `ll_pump_frame` advances one virtual frame of engine work. Hosts call
//!   it once per rendered frame, passing `click=true` on frames where the
//!   player pressed advance.
//! - Errors are reported through return values plus a thread-local message
//!   readable with `ll_last_error`.

use leaflegacy_runtime::{LeafSession, SessionConfig, SessionPhase};
use leaflegacy_vm::TextOverlay;
use std::cell::RefCell;
use std::ffi::c_char;
use std::path::PathBuf;

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn set_last_error(message: String) {
    LAST_ERROR.with(|slot| *slot.borrow_mut() = message);
}

fn clear_last_error() {
    set_last_error(String::new());
}

/// Opaque host-facing session handle.
pub struct LLSessionHandle {
    session: LeafSession,
}

unsafe fn read_slice<'a>(ptr: *const u8, len: usize) -> Option<&'a [u8]> {
    if ptr.is_null() {
        return None;
    }
    Some(std::slice::from_raw_parts(ptr, len))
}

fn read_path(ptr: *const u8, len: usize) -> Option<PathBuf> {
    if len == 0 {
        return None;
    }
    let bytes = unsafe { read_slice(ptr, len) }?;
    let text = std::str::from_utf8(bytes).ok()?;
    Some(PathBuf::from(text))
}

fn copy_out(text: &str, buf: *mut u8, buf_len: usize) -> i32 {
    let bytes = text.as_bytes();
    if buf.is_null() || buf_len == 0 {
        return bytes.len() as i32;
    }
    let written = bytes.len().min(buf_len.saturating_sub(1));
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, written);
        *buf.add(written) = 0;
    }
    written as i32
}

/// Create an interactive session over owner-local retail game files.
///
/// `game_dir` must contain BAK.PAK/GRP.PAK/FNT.PAK. `sdt_pak` may be empty,
/// in which case `game_dir/SDT.PAK` is used. `font` is a Unicode TTF/OTF
/// fallback font; its bytes are copied. `save_dir` may be empty, in which
/// case persistence write-through is disabled and the bitfield/backlog/save
/// machinery runs in memory only (the pre-0115 behavior); when non-empty it
/// must name a host-writable directory the session owns exclusively —
/// retail writes beside the executable, but suite game sources stay
/// read-only, so hosts pass their app-private userdata directory.
/// Returns null on failure; query `ll_last_error` for the reason.
#[unsafe(no_mangle)]
pub extern "C" fn ll_session_create(
    game_dir: *const u8,
    game_dir_len: usize,
    sdt_pak: *const u8,
    sdt_pak_len: usize,
    font: *const u8,
    font_len: usize,
    msg_wait: u32,
    max_instructions: u64,
    max_frames: u64,
    save_dir: *const u8,
    save_dir_len: usize,
) -> *mut LLSessionHandle {
    clear_last_error();
    let result = std::panic::catch_unwind(|| {
        let Some(game_dir) = read_path(game_dir, game_dir_len) else {
            set_last_error("game_dir is not valid UTF-8".to_string());
            return std::ptr::null_mut();
        };
        let sdt_pak = read_path(sdt_pak, sdt_pak_len)
            .unwrap_or_else(|| game_dir.join("SDT.PAK"));
        let Some(font_bytes) = (unsafe { read_slice(font, font_len) }) else {
            set_last_error("font pointer is null".to_string());
            return std::ptr::null_mut();
        };
        let font_vec = font_bytes.to_vec();
        let save_dir = read_path(save_dir, save_dir_len);
        let config = SessionConfig {
            save_directory: save_dir,
            max_instructions,
            max_frames,
            msg_wait,
            ..SessionConfig::default()
        };
        match LeafSession::open(
            game_dir,
            sdt_pak,
            TextOverlay::empty(),
            font_vec,
            config,
        ) {
            Ok(session) => Box::into_raw(Box::new(LLSessionHandle { session })),
            Err(error) => {
                set_last_error(format!("session open failed: {error}"));
                std::ptr::null_mut()
            }
        }
    });
    match result {
        Ok(handle) => handle,
        Err(_) => {
            set_last_error("panic during session creation".to_string());
            std::ptr::null_mut()
        }
    }
}

/// Destroy a session handle. Safe to call with null.
///
/// # Safety
/// The handle must have been returned by `ll_session_create` and not yet
/// destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_session_destroy(handle: *mut LLSessionHandle) {
    if handle.is_null() {
        return;
    }
    unsafe {
        drop(Box::from_raw(handle));
    }
}

fn with_session<R>(
    handle: *mut LLSessionHandle,
    error_value: R,
    action: impl FnOnce(&mut LeafSession) -> R,
) -> R {
    if handle.is_null() {
        set_last_error("null session handle".to_string());
        return error_value;
    }
    let session = unsafe { &mut (*handle).session };
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| action(session))) {
        Ok(value) => value,
        Err(_) => {
            set_last_error("panic in engine call".to_string());
            error_value
        }
    }
}

/// Pump one virtual frame. `click` is the player's advance input for this
/// frame. Returns event bitflags: bit0 = a stop edge was reached, bit1 =
/// the active print job finished, bit2 = terminal state (end or error
/// outcome), bit3 = the script parked at a choice and waits for
/// `ll_choice_select`; or 0xFFFF0000 on error.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_pump_frame(handle: *mut LLSessionHandle, click: bool) -> u32 {
    with_session(handle, 0xFFFF0000, |session| {
        match session.pump_frame(click) {
            Ok(events) => {
                (events.stop_reached as u32)
                    | ((events.job_finished as u32) << 1)
                    | ((events.terminal as u32) << 2)
                    | ((events.choice_presented as u32) << 3)
            }
            Err(error) => {
                set_last_error(format!("pump failed: {error}"));
                0xFFFF0000
            }
        }
    })
}

/// Session phase: 0 executing, 1 printing, 2 stopped (awaiting advance),
/// 3 choice, 4 finished.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_phase(handle: *mut LLSessionHandle) -> u32 {
    with_session(handle, 4, |session| match session.phase() {
        SessionPhase::Executing => 0,
        SessionPhase::Printing => 1,
        SessionPhase::Stopped => 2,
        SessionPhase::Choice => 3,
        SessionPhase::Finished => 4,
    })
}

/// Virtual frames pumped so far.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_frame_counter(handle: *mut LLSessionHandle) -> u64 {
    with_session(handle, 0, |session| session.frames())
}

/// Total stop edges reached so far.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_total_stops(handle: *mut LLSessionHandle) -> u32 {
    with_session(handle, 0, |session| session.total_stops())
}

/// Framebuffer width in pixels (currently always 800).
#[unsafe(no_mangle)]
pub extern "C" fn ll_frame_width() -> u32 {
    800
}

/// Framebuffer height in pixels (currently always 600).
#[unsafe(no_mangle)]
pub extern "C" fn ll_frame_height() -> u32 {
    600
}

/// Composite the current frame and copy it into `out`, which must hold at
/// least `ll_frame_width() * ll_frame_height() * 4` bytes. Returns 0 on
/// success, -1 on error.
///
/// # Safety
/// `handle` must be a live session handle and `out` must be writable for
/// `out_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_copy_frame(
    handle: *mut LLSessionHandle,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    with_session(handle, -1, |session| {
        let needed = 800usize * 600 * 4;
        if out.is_null() || out_len < needed {
            set_last_error(format!("frame buffer too small: need {needed} bytes"));
            return -1;
        }
        match session.composite_frame() {
            Ok((frame, _, _)) => {
                if frame.rgba.len() > out_len {
                    set_last_error("frame buffer length mismatch".to_string());
                    return -1;
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(frame.rgba.as_ptr(), out, frame.rgba.len());
                }
                0
            }
            Err(error) => {
                set_last_error(format!("composite failed: {error}"));
                -1
            }
        }
    })
}

/// Copy the terminal outcome string (for example `first-choice`) into `buf`
/// as NUL-terminated UTF-8. Returns bytes written (excluding NUL), or the
/// required length if `buf` is null, or -1 if the session has no outcome
/// yet.
///
/// # Safety
/// `handle` must be a live session handle and `buf` writable for `buf_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_outcome(
    handle: *mut LLSessionHandle,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    with_session(handle, -1, |session| match session.outcome() {
        Some(outcome) => copy_out(outcome, buf, buf_len),
        None => -1,
    })
}

/// Copy the current message-window plate text (lines joined with `\n`) into
/// `buf` as NUL-terminated UTF-8. Intended for debugging and host-side
/// backlog experiments.
///
/// # Safety
/// `handle` must be a live session handle and `buf` writable for `buf_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_plate_text(
    handle: *mut LLSessionHandle,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    with_session(handle, -1, |session| {
        let text = session.plate_lines().join("\n");
        copy_out(&text, buf, buf_len)
    })
}

/// Copy the last error message into `buf` as NUL-terminated UTF-8. Returns
/// bytes written (excluding NUL).
///
/// # Safety
/// `buf` must be writable for `buf_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_last_error(buf: *mut u8, buf_len: usize) -> i32 {
    LAST_ERROR.with(|slot| {
        let text = slot.borrow();
        copy_out(&text, buf, buf_len)
    })
}

/// Copy the member/instruction position for debugging, formatted as
/// `member@offset`. Returns bytes written (excluding NUL).
///
/// # Safety
/// `handle` must be a live session handle and `buf` writable for `buf_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_position(
    handle: *mut LLSessionHandle,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    with_session(handle, -1, |session| {
        let text = format!(
            "{}@{}",
            session.current_member(),
            session.pending_instruction_offset()
        );
        copy_out(&text, buf, buf_len)
    })
}

/// Drain pending host audio playback commands, serialized as newline-
/// separated tab-delimited rows in UTF-8:
///   music_start<TAB>MEMBER[<TAB>LOOP_MEMBER]
///   music_fade<TAB>DURATION_MS
///   music_stop
///   music_volume<TAB>VOLUME_0_10
///   se_start<TAB>CHANNEL<TAB>MEMBER<TAB>VOLUME<TAB>LOOPING_0_1
///   se_stop<TAB>CHANNEL
///   se_volume<TAB>CHANNEL<TAB>VOLUME
/// The drain is destructive and atomic: when the pending rows do not
/// fit the buffer nothing is drained and -1 is returned. Hosts should
/// pass at least 4096 bytes; a frame of script audio activity is far
/// smaller. Hosts execute rows in order against the wall clock.
/// Returns bytes written excluding the NUL terminator, 0 when the
/// queue is empty, or -1 on error.
///
/// # Safety
/// handle must be a live session handle and buf writable for buf_len.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_audio_drain(
    handle: *mut LLSessionHandle,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    use leaflegacy_runtime::AudioCommand;
    with_session(handle, -1, |session| {
        let commands = session.audio_commands_peek();
        if commands.is_empty() {
            if !buf.is_null() && buf_len > 0 {
                unsafe { *buf = 0 };
            }
            return 0;
        }
        let mut rows = Vec::new();
        for command in commands {
            let row = match command {
                AudioCommand::MusicStart { member, loop_member } => match loop_member {
                    Some(looping) => format!("music_start	{}	{}", member, looping),
                    None => format!("music_start	{}", member),
                },
                AudioCommand::MusicFadeOut { duration_ms } => format!("music_fade	{}", duration_ms),
                AudioCommand::MusicStop => "music_stop".to_string(),
                AudioCommand::MusicVolume { volume } => format!("music_volume	{}", volume),
                AudioCommand::SeStart { channel, member, volume, looping } => format!(
                    "se_start	{}	{}	{}	{}",
                    channel, member, volume, looping as i32
                ),
                AudioCommand::SeStop { channel } => format!("se_stop	{}", channel),
                AudioCommand::SeVolume { channel, volume } => format!("se_volume	{}	{}", channel, volume),
                AudioCommand::VoiceStart { member, volume } => format!("voice_start	{}	{}", member, volume),
                AudioCommand::VoiceStop { fade_frames } => format!("voice_stop	{}", fade_frames),
            };
            rows.push(row);
        }
        let mut text = rows.join("\n");
        text.push('\n');
        if buf.is_null() || buf_len < text.len() + 1 {
            set_last_error(format!("audio drain buffer too small: need {}", text.len() + 1));
            return -1;
        }
        session.drain_audio_commands();
        copy_out(&text, buf, buf_len)
    })
}

/// Copy an audio archive member (BGM_*/SE_* names) into out as raw bytes
/// for host playback. Returns bytes written, or the negated required size
/// when out is null or too small, or 0 on error with ll_last_error set.
///
/// # Safety
/// handle must be a live session handle and out writable for out_len.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_audio_member_copy(
    handle: *mut LLSessionHandle,
    member: *const u8,
    member_len: usize,
    out: *mut u8,
    out_len: usize,
) -> i32 {
    with_session(handle, 0, |session| {
        let Some(name_bytes) = (unsafe { read_slice(member, member_len) }) else {
            set_last_error("member name pointer is null".to_string());
            return 0;
        };
        let Ok(name) = std::str::from_utf8(name_bytes) else {
            set_last_error("member name is not valid UTF-8".to_string());
            return 0;
        };
        match session.audio_member_bytes(name) {
            Ok(bytes) => {
                if out.is_null() || out_len < bytes.len() {
                    return -(bytes.len() as i32);
                }
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), out, bytes.len());
                }
                bytes.len() as i32
            }
            Err(error) => {
                set_last_error(format!("audio member read failed: {error}"));
                0
            }
        }
    })
}

// Silence unused-crate warnings for the cdylib-only dependency edge.
#[allow(unused)]
fn force_link(_: c_char) {}


/// Number of choice rows accumulated for the pending SETSELECT. Valid when
/// bit3 of the pump events is set (or phase == 3).
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_choice_count(handle: *mut LLSessionHandle) -> i32 {
    with_session(handle, 0, |session| session.choices().len() as i32)
}

/// Copy choice row `index` text as NUL-terminated UTF-8 into `buf`. Returns
/// bytes written (excluding NUL), the required length if `buf` is null, or
/// -1 on error.
///
/// # Safety
/// `handle` must be a live session handle and `buf` writable for `buf_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_choice_text(
    handle: *mut LLSessionHandle,
    index: u32,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    with_session(handle, -1, |session| {
        let choices = session.choices();
        let Some(item) = choices.get(index as usize) else {
            set_last_error(format!("choice index {index} out of range"));
            return -1;
        };
        copy_out(&item.text, buf, buf_len)
    })
}

/// Set the highlighted choice row for hover/keyboard rendering. Pass
/// `index` = -1 to clear the highlight. Returns 0 on success, -1 on error.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_choice_highlight(handle: *mut LLSessionHandle, index: i32) -> i32 {
    with_session(handle, -1, |session| {
        if index < 0 {
            session.highlight_choice(None);
        } else {
            session.highlight_choice(Some(index as usize));
        }
        0
    })
}

/// Select choice row `index`, writing it to the SETSELECT target register
/// and resuming execution. Returns 0 on success, -1 on error (no choice
/// presented or index out of range).
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_choice_select(handle: *mut LLSessionHandle, index: u32) -> i32 {
    with_session(handle, -1, |session| match session.select_choice(index as usize) {
        Ok(()) => 0,
        Err(error) => {
            set_last_error(format!("select failed: {error}"));
            -1
        }
    })
}

/// Feed skip input for subsequent frames. `ctrl_skip` is the held state of
/// the ctrl fast-forward key (GPL data_skip); `read_skip_toggle` is an edge
/// flipping the already-read skip mode (GPL ID_READSKIP) — pass true once
/// per toggle keypress. The mode also force-clears on player advance clicks
/// and at choice presentation, per retail.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_set_skip_input(
    handle: *mut LLSessionHandle,
    ctrl_skip: bool,
    read_skip_toggle: bool,
) -> i32 {
    with_session(handle, -1, |session| {
        session.set_skip_input(leaflegacy_runtime::SkipInput {
            ctrl_skip,
            read_skip_toggle,
        });
        0
    })
}

/// Skip-state diagnostics for hosts/evidence: bit0 = ctrl or read-skip
/// currently fast-forwarding messages, bit1 = read-skip mode engaged.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_skip_state(handle: *mut LLSessionHandle) -> u32 {
    with_session(handle, 0, |session| {
        let skipping = session.window_skip_active();
        let mode = session.read_skip_mode();
        (skipping as u32) | ((mode as u32) << 1)
    })
}

/// Write the row rectangle (x, y, width, height, viewport pixels) for
/// choice `index` into `out`, which must hold 4 i32 values. For host mouse
/// hit-testing. Returns 0 on success, -1 on error.
///
/// # Safety
/// `handle` must be a live session handle and `out` writable for 4 i32s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_choice_rect(
    handle: *mut LLSessionHandle,
    index: u32,
    out: *mut i32,
) -> i32 {
    with_session(handle, -1, |session| {
        if out.is_null() {
            set_last_error("rect out pointer is null".to_string());
            return -1;
        }
        let Some(rect) = session.choice_row_rect(index as usize) else {
            set_last_error(format!("no rect for choice index {index}"));
            return -1;
        };
        unsafe {
            for (slot, value) in (0..4).zip(rect) {
                *out.add(slot) = value;
            }
        }
        0
    })
}

// ---------------------------------------------------------------------
// Save/load + backlog surface (patch 0113)
// ---------------------------------------------------------------------

/// Bitflags for `ll_save_state`: bit0 = the session is at a saveable stop
/// or choice point (retail's event/select exec-mode gate), bit1 = a save
/// directory is configured so slot writes/backlog persistence are live.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_save_state(handle: *mut LLSessionHandle) -> u32 {
    with_session(handle, 0, |session| {
        let saveable = session.save_point_available();
        // The directory presence is a session-construction fact; expose it
        // through the save probe itself.
        let persist = session.save_directory_configured();
        (saveable as u32) | ((persist as u32) << 1)
    })
}

/// Capture and write a numbered save slot (retail grid 1..=50; 98 is the
/// back-select snapshot slot). Returns 1 on success, 0 when the session is
/// not at a save point or no save directory is configured, -1 on error.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_save_write(handle: *mut LLSessionHandle, slot: u32) -> i32 {
    with_session(handle, -1, |session| match session.write_save_slot(slot) {
        Ok(Some(_)) => 1,
        Ok(None) => 0,
        Err(error) => {
            set_last_error(format!("save write failed: {error}"));
            -1
        }
    })
}

/// Load a numbered save slot. Returns 1 when a save existed and was
/// restored, 0 when no such slot file exists or no save directory is
/// configured, -1 on error (corrupt/incompatible save).
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_save_load(handle: *mut LLSessionHandle, slot: u32) -> i32 {
    with_session(handle, -1, |session| match session.load_save_slot(slot) {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(error) => {
            set_last_error(format!("save load failed: {error}"));
            -1
        }
    })
}

/// Save slot info for the grid UI: writes the unix save time into
/// `out_time` and copies the preview text into `buf`. Returns bytes of
/// preview written (excluding NUL), 0 when the slot is empty, -1 on error.
///
/// # Safety
/// `handle` must be a live session handle; `buf` writable for `buf_len`;
/// `out_time` writable for one u64 when non-null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_save_slot_info(
    handle: *mut LLSessionHandle,
    slot: u32,
    out_time: *mut u64,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    with_session(handle, -1, |session| match session.save_slot_info(slot) {
        Some((unix_time, preview)) => {
            if !out_time.is_null() {
                unsafe { *out_time = unix_time };
            }
            copy_out(&preview, buf, buf_len)
        }
        None => 0,
    })
}

/// Flush the scenario read-flag bitfield to save_99.sav in the configured
/// save directory. Returns 1 when the file was written, 0 when no save
/// directory is configured, -1 on error. Hosts typically call this after
/// every pump frame or on a timer — the write is 64 KiB and the dirty-row
/// drain makes repeat calls cheap no-ops only when paired with the row
/// drain; this convenience rewrites the whole bitfield each time, which is
/// what retail effectively does row-wise. Call frequency is host policy.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_save_flush_flags(handle: *mut LLSessionHandle) -> i32 {
    with_session(handle, -1, |session| match session.flush_scenario_flags() {
        Ok(Some(_)) => 1,
        Ok(None) => 0,
        Err(error) => {
            set_last_error(format!("flag flush failed: {error}"));
            -1
        }
    })
}

/// Number of backlog pages currently retained (retail ring caps at 100).
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_backlog_len(handle: *mut LLSessionHandle) -> i32 {
    with_session(handle, 0, |session| session.backlog().pages.len() as i32)
}

/// Copy backlog page `index` (0 = oldest) text as NUL-terminated UTF-8
/// into `buf`. The text is the engine-markup message as printed; hosts
/// render it with their own chrome. Returns bytes written (excluding
/// NUL), the required length when `buf` is null, or -1 on error.
///
/// # Safety
/// `handle` must be a live session handle and `buf` writable for `buf_len`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_backlog_text(
    handle: *mut LLSessionHandle,
    index: u32,
    buf: *mut u8,
    buf_len: usize,
) -> i32 {
    with_session(handle, -1, |session| {
        let Some(page) = session.backlog().pages.get(index as usize) else {
            set_last_error(format!("backlog index {index} out of range"));
            return -1;
        };
        copy_out(&page.text, buf, buf_len)
    })
}

/// Open the backlog display (GPL SideWnd button/DispInit semantics: opens
/// at the newest content, suspends text advance while open). Returns 1
/// when the display state changed, 0 when already open or terminal.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_backlog_open(handle: *mut LLSessionHandle) -> u32 {
    with_session(handle, 0, |session| {
        let was = session.backlog_open();
        session.open_backlog();
        session.backlog_open() as u32 | ((was != session.backlog_open()) as u32) << 1
    }) & 1
}

/// Backlog-mode input edges for one frame: up/down scroll one visual line,
/// cancel closes; down past the newest line closes inside the engine (GPL
/// BackLog::Exec). Returns 1 while the display is open after processing,
/// 0 when closed.
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_backlog_input(
    handle: *mut LLSessionHandle,
    up: bool,
    down: bool,
    cancel: bool,
) -> u32 {
    with_session(handle, 0, |session| {
        session.backlog_input(up, down, cancel);
        session.backlog_open() as u32
    })
}

/// Whether the backlog display is currently open (modal state probe for
/// host input routing).
///
/// # Safety
/// `handle` must be a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ll_backlog_is_open(handle: *mut LLSessionHandle) -> u32 {
    with_session(handle, 0, |session| session.backlog_open() as u32)
}
