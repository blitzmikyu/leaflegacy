//! Native Android presentation host for leaflegacy — the Godot eviction.
//!
//! This crate is the engine side of the native activity documented in
//! `docs/presentation-module.md` §6: the owned presentation module driving
//! a LeafSession with ANativeWindow frame presentation and AAudio audio
//! output, replacing the Godot 4.5.1 mono shell entirely.
//!
//! Structure:
//! - `host` — the interactive host core (session + mixer + modal input
//!   choreography mirroring the device-validated Main.cs), platform-neutral.
//! - `pad` — the gamepad translation layer, a Rust port of the validated
//!   GamepadInput.cs semantics, host-unit-tested.
//! - `jni` (Android only) — the JNI entry surface the Java
//!   LeaflegacyActivity drives: surface attach/detach, input event
//!   production, the vsync-paced render-thread pump, and the AAudio
//!   callback pulling mixer.mix() blocks.

pub mod host;
pub mod pad;

#[cfg(target_os = "android")]
mod android_glue;
