# Desktop interactive shell — implementation state and validation

Status: implemented 2026-12-24 — `crates/leaflegacy-present-desktop`,
the reference implementation of the interactive-host lane the
presentation-module design §8.2 calls "host-interactive lane (winit or
minifb window + cpal output, both small consumers of the same traits)".
This document is the lane record: architecture, validation evidence,
cross-platform posture.

## 1. What exists — `crates/leaflegacy-present-desktop`

```
crates/leaflegacy-present-desktop/
  src/lib.rs                module documentation
  src/desktop_host.rs       the winit event-loop host: window + softbuffer
                            blit + InteractiveHost choreography + scripted
                            validation drive + oracle auto-advance cadence
  src/audio_out.rs          cpal output lane — the same SPSC ring pattern
                            the Android AAudio lane validated; mixer stays
                            authoritative on the event-loop thread
  src/input_map.rs          winit keyboard/mouse → InputFrame production;
                            gilrs → shared GamepadInput keycode-surface bridge
  src/script.rs             scripted-interaction line protocol + per-frame
                            input producer (the validation lane)
  src/bin/leaflegacy-desktop.rs   the CLI
```

Plus the shared-module promotion this lane forced (the second-consumer
effect the shared architecture predicts): `host.rs`/`pad.rs` moved from
`leaflegacy-present-android` into `leaflegacy-present` as
`interactive_host.rs`/`pad.rs` — they were always documented as
platform-neutral; with two consumers (Android JNI glue, desktop shell)
they now live in the shared crate. The Android crate re-exports them so
its glue module paths are unchanged; its unit tests move with the
modules and stay green.

## 2. Architecture decisions

### Display: softbuffer, no GPU

The design's memory-traffic budget check (§4 of the presentation-module
doc) concluded no GPU is needed: 800×600×4 = 1.92 MB/frame, trivially
within any bandwidth at 60fps for a text-paced engine. softbuffer is
the CPU-blit lane matching that design exactly — on Linux it uses the
pure-Rust x11rb X11 backend (or Wayland), on Windows win32, on macOS
coregraphics. The presenter is stateless per frame (full-frame copies
only), so window resize/surface-loss recovery is "blit the next frame"
— identical posture to the Android ANativeWindow lane.

Pixel path: engine composite (RGBA8) → `scale_frame` nearest-neighbor
into the viewport (fit/stretch/center per the validated scaler) →
u32 0x00RRGGBB copy into the softbuffer surface. Captures hash the
engine-composited frame BEFORE scaling, exactly as the headless oracle
lane — scaler choice never affects the oracle per the architecture
contract.

### Audio: cpal through the validated ring pattern

The Android lane's threading discipline transfers verbatim: the mixer
is single-threaded authoritative on the event-loop thread; the realtime
output callback only copies pre-mixed blocks out of an SPSC ring and
zero-fills on underrun. Mixer state-machine advancement never crosses
threads, so the drain-row protocol keeps its single-threaded authority.
The pump renders `wall_delta × 1.5` headroom so pump-cadence jitter
never underruns the callback — the same constant the Android lane uses,
for the same reason.

The output lane is an optional capability by design: when no output
device exists (CI containers, silent hosts) the host runs with full
mixer state validation and zero audible output — the design's
output-duality principle (mix() renders for output lanes; the headless
lane validates the same decode+state machine without ever mixing).

Linux audio routing on WSL specifically: cpal's Linux backend is ALSA.
WSLg exposes PulseAudio, not ALSA hardware. The lane documents the
user-level bridge: extract `libasound2-plugins` (the PulseAudio ALSA
plugin) into a user sysroot, set `ALSA_PLUGIN_DIR`, and configure
`~/.asoundrc` to route `default` through `type pulse` — no root
required. This is a host-configuration note, not a code dependency:
on real Linux desktops with ALSA/PulseAudio/PipeWire the default
device works out of the box.

### Input: shared semantics, platform production

winit keyboard/mouse events produce the platform-neutral `InputFrame`
surface through the retail binding (enter/space/click advance, escape
cancel, ctrl skip, F1 backlog, F2/F3 quicksave/load, F5 read-skip,
arrows navigate). The pointer maps through the presentation scale rect
into engine-viewport coordinates — letterbox positions produce no
pointer, so letterbox clicks cannot hit-test.

gilrs gamepad events feed the SHARED `GamepadInput` translation layer
through its Android-keycode-shaped surface — the multi-contributor
merge, direction auto-repeat cadence, and trigger handling are the
validated code verbatim, not a reimplementation. The standard-layout
mapping: South/West confirm, East cancel, North/L1 backlog, R1/L2
ctrl-skip, Select read-skip, dpad/stick directions (gilrs stick Y is
up-positive, mapped to the down-positive Android space the shared layer
expects).

Modal authority stays engine-side exactly as the design prescribes —
the desktop lane only produces input; `InteractiveHost::step` performs
the modal routing the Godot host's Main.cs defined.

### The session loop

`InteractiveHost` choreography identical to the Android lane: skip
write-through, backlog routing through the engine-authoritative open
probe, choice presentation with keyboard/pointer hit-testing, F2/F3
slot-1 quicksave/load, the 600-frame save-flush cadence. Frame pacing:
live mode targets the retail 60fps wall quantum (vsync-equivalent);
scripted validation runs unpaced because the oracle dimensions (frame
content, audio command rows) are virtual-time deterministic — wall
pacing only affects the informational playback-consequence interleaving
per the design §3.

## 3. Validation: scripted-interaction oracle comparison

The validation posture answers the load-bearing question — does the
desktop host reproduce the validated engine execution capture-for-capture
— with the full platform stack live underneath: real winit window, real
softbuffer blits, real cpal stream, real gilrs context.

Method: the oracle auto-advance drive (`--auto-advances 200`) injects a
click edge exactly one frame after every stop edge — bit-for-bit the
headless evidence drive's cadence — through the SAME `InputFrame`
surface human input uses. Stop frames capture with the oracle's tuple
shape (stop_index, frame_number, rgba_sha256, position), hashing the
engine-composited frame pre-scaling. The resulting evidence document
compares through the existing `present-compare` oracle gate against
`evidence/presentation-module-0001/owned-evidence-run2.json` (itself
exact-match-validated against the Godot chain).

Evidence lives in `evidence/desktop-shell-0001/` — see the validation
summary there for the measured outcome.

### The composite-purity finding (measured, 2026-12-24)

The validation surfaced a load-bearing engine fact this lane is the
first to exercise: **`LeafSession::composite_frame` is not a pure read
of engine state.** The desktop host composites every frame — the only
correct behavior for an interactive host, and what the Android lane
does — while the headless evidence lane composites only at capture
points. Measured consequence: with every-frame compositing, 61 of 64
oracle captures match byte-exactly and three diverge in a 25×20-pixel
region at subpixel magnitude (±1–4 in dark channels, invisible in play);
with compositing throttled to every 500th frame (`--present-every`, a
forensic throttle never meant for play), **all 64 captures match the
oracle byte-exactly**, and desktop runs are fully self-deterministic
across repeats in both modes.

The divergence is therefore engine-side composite-frequency dependence,
not host-shell divergence: the host introduces zero frame drift of its
own. The exact mutation is upstream forensic work — the visible pattern
(a small dark-region fade tail rendering slightly more faded with more
composite calls) points at the animated-effect paths that re-animate
inside composite (transition/character-fade/noise polling), whose
implementation comments already concede state-machine polling inside
what the header calls "a pure read." A further honesty note: the retail
engine composites every frame too, so whichever regime matches retail
is an open upstream question — it is possible the every-frame desktop
behavior is the MORE retail-faithful one and the sparse-composite
oracle the anomaly. Either way the effect is below visible threshold,
players see correct frames in all modes, and the Android lane inherits
the desktop behavior by design (it composites every frame identically).
Oracle-grade byte-exactness currently depends on composite frequency —
the engine should either make composite truly pure or document the
frequency contract explicitly. Tracked as upstream follow-up; it does
not block this lane.

## 4. Platform validation notes — WSLg measured behavior

Validation host: WSL2 Ubuntu 24.04 with WSLg (X11 at `:0`, Wayland at
`wayland-0`, PulseAudio at `unix:/mnt/wslg/PulseServer`). Measured
findings that shaped the lane:

1. **The Wayland backend is unusable on WSLg for real workloads.** The
   window opens and trivial presentation works (the window-smoke test
   presents ~1,800 frames in 6s cleanly), but the full session drive
   dies with `Io error: Connection reset by peer` at a consistent
   ~2.2–2.7 seconds — wall-time correlated, independent of frame pacing
   (60fps paced and unpaced both die), window size, and backend forcing
   env vars. The compositor weston/RDP bridge kills the client for
   reasons not fully diagnosed (not flooding, not the resize path, not
   session-open blocking inside the event loop — all three hypotheses
   tested and eliminated). The X11 backend does not exhibit the failure:
   the same drive completes 13,204 frames cleanly. Lane decision: X11
   is the validated path on this host; the wayland death is documented
   as a WSLg compositor defect, not a host-shell defect, pending a
   reproducer against upstream softbuffer/winit.
2. **X11 needs libxkbcommon-x11 at runtime** (xkbcommon-dl dlopens it);
   WSL Ubuntu does not ship it by default. The lane extracts
   `libxkbcommon-x11-0` + `libxcb-xkb1` debs into the user sysroot and
   exports `LD_LIBRARY_PATH` — no root required.
3. **X11 visual verification is architecturally impossible on WSLg**:
   the X server is a rootless proxy where client windows are invisible
   in the window tree (only 3 compositor-owned windows exist) and the
   root capture is the black pre-composite surface. `ffmpeg x11grab` of
   the root window captures nothing. Visible-pixel evidence therefore
   comes from the PNG capture dumps (engine-composited frames written
   by the host itself) rather than screen scraping — which is arguably
   the stronger evidence anyway since it is byte-exact rather than
   compositor-dependent. On real X11 desktops x11grab/xwd work fine.
4. **Audio works through the user-sysroot PulseAudio bridge.** cpal's
   ALSA backend opens `default` at exactly 44100Hz stereo f32 (ratio
   1.000) once `libasound2-plugins` is extracted into the sysroot,
   `ALSA_PLUGIN_DIR` points at it, and `~/.asoundrc` routes default
   through `type pulse` — the WSLg PulseAudio server picks it up with
   zero root involvement. Measured device report: `audio device
   'default' rate 44100 ratio 1.000`.
5. **Session open must not happen inside the event loop.** Heavy
   initialization (archive parsing, seconds) inside `resumed()` starves
   the event queue; even though this was not the wayland death cause,
   it is incorrect posture on every platform — the shell opens the
   session before `run_app`.

## 5. Cross-platform posture

The implementation is portable by construction: winit, softbuffer,
cpal, and gilrs are all cross-platform crates with Windows/macOS/Linux
backends. Platform-specific surface in this lane is limited to:

| Concern | Linux | Windows | macOS |
|---|---|---|---|
| windowing | x11rb (pure Rust) or Wayland | win32 | cocoa |
| pixel blit | softbuffer x11/wayland | softbuffer win32 (DIB) | softbuffer coregraphics |
| audio output | cpal/ALSA | cpal/WASAPI | cpal/CoreAudio |
| gamepad | gilrs evdev | gilrs XInput/wgi | gilrs IOKit |
| build deps | ALSA dev headers (user sysroot works) | none beyond MSVC | none beyond Xcode CLT |

Compile-check posture: validated on Linux (this lane). Windows/macOS
compile-checks are documented aspirations — the dependency selections
are the standard cross-platform quartet, no platform-specific code
exists in the crate itself beyond what the dependency backends
encapsulate. Known platform-risk items honestly assessed:

1. softbuffer macOS requires the window be layer-backed; the crate
   handles this internally since 0.4 but it is untested here.
2. cpal WASAPI default format is almost always f32 stereo — the
   rate-adaptation path in `pump_audio` covers non-44100 device rates
   with nearest-point adaptation (documented approximation).
3. gilrs macOS controller support is IOKit-backed and narrower than
   evdev/XInput; keyboard/mouse play is unaffected.

## 6. What this lane is not

- Not a launcher: game selection/pack installation is suite-side work;
  this shell takes explicit `--game-dir`/`--font` arguments.
- Not a piaradish host: the Presenter/InputFrame/AudioMixer contracts
  are engine-agnostic by construction, but piaradish adoption is its
  own lane per the presentation-module design §8.3.
- Not GPU-accelerated: deliberately, per the design's GPU-independence
  constraint. The software path is the reference implementation future
  hosts should follow until a measured need says otherwise.
