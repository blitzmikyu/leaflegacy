//! Owned presentation module for leaflegacy — the first host-side
//! implementation of the shared presentation-core contract documented in
//! kotohako `docs/presentation-module-design.md` (2026-12-23).
//!
//! What this crate is:
//! - The promoted host-headless presenter: the regression harness shape
//!   (scripted input, frame-hash capture, evidence JSON) as production
//!   infrastructure rather than validation scaffolding.
//! - The drain-row audio consumer: vorbis/wav decode in Rust, 8 SE + 1
//!   music + 1 voice channels, intro/loop chaining, linear-in-amplitude
//!   fades, with virtual-time validation against the wall-clock timeline
//!   the Godot host's AudioSink produced.
//! - The frame presenter core: software blit + scale (nearest/bilinear)
//!   in the presentation-scale modes fit/stretch/center, plus PNG/hash
//!   dump for the headless lane.
//! - The semantic input model: platform input arrives as host-neutral
//!   edges/levels and is translated to engine semantic input (advance,
//!   skip surface, backlog routing, choice navigation/selection). The
//!   engine remains the modal authority exactly as in the Godot host.
//!
//! What this crate is not (yet): the Android surface/AAudio glue. The
//! ANativeWindow presenter and platform event sources are deliberately
//! out of the host-side lane; `docs/presentation-module.md` records the
//! Android-path design they will plug into.

pub mod audio;
pub mod evidence;
pub mod frame;
pub mod input;
pub mod interactive_host;
pub mod pad;
pub mod session_host;
pub mod touch;
pub mod visual;

pub use frame::{Frame, ScaleMode, scale_frame};
pub use input::{InputFrame, PointerState, SemanticInput};
pub use session_host::{HostConfig, HostOutcome, HostReport, run_host};
