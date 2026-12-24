//! Native Android presentation host for leaflegacy — the Godot eviction.
//!
//! This crate is the engine side of the native activity documented in
//! `docs/presentation-module.md` §6: the owned presentation module driving
//! a LeafSession with ANativeWindow frame presentation and AAudio audio
//! output, replacing the Godot 4.5.1 mono shell entirely.
//!
//! Structure:
//! - `host`/`pad` — the interactive host core (session + mixer + modal
//!   input choreography mirroring the device-validated Main.cs) and the
//!   gamepad translation layer. Both are platform-neutral and live in
//!   `leaflegacy-present` since the desktop interactive lane is their
//!   second consumer; this crate re-exports them so the Android glue
//!   module paths stay stable.
//! - `jni` (Android only) — the JNI entry surface the Java
//!   LeaflegacyActivity drives: surface attach/detach, input event
//!   production, the vsync-paced render-thread pump, and the AAudio
//!   callback pulling mixer.mix() blocks.

pub use leaflegacy_present::interactive_host as host;
pub use leaflegacy_present::pad;

#[cfg(target_os = "android")]
mod android_glue;
