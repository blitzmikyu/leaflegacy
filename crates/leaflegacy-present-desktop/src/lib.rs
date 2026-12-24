//! Desktop interactive presentation host for leaflegacy — the reference
//! implementation of the interactive-host lane documented in
//! `docs/presentation-module.md` §8.2.
//!
//! Platform layering, mirroring the Android native activity shape:
//! - windowing/display: winit window + softbuffer CPU blit of the
//!   software-presented frame (no GPU — the engine composits everything,
//!   the presenter copies and nearest-neighbor scales, exactly as the
//!   module design prescribes).
//! - audio output: cpal stream fed through the same SPSC ring pattern
//!   the Android AAudio lane uses — the mixer stays authoritative on the
//!   event-loop thread, the realtime callback only copies mixed blocks.
//! - input: winit keyboard/mouse + gilrs gamepad feeding the shared
//!   `InputFrame`/`GamepadInput` translation surface of
//!   `leaflegacy-present`; modal authority stays engine-side.
//! - the session loop: `interactive_host::InteractiveHost` choreography,
//!   identical code to what the Android lane validates.
//!
//! Validation posture: `--script` drives a scripted input track through
//! the same event loop with frame captures at stop edges, producing
//! evidence directly comparable against the headless oracle chain —
//! same engine, same frames.

pub mod audio_out;
pub mod desktop_host;
pub mod input_map;
pub mod script;

#[cfg(test)]
mod audio_proxy_test;
