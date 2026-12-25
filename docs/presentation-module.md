# Owned presentation module — implementation state and the Android-path design

Status: host-side core implemented and oracle-validated, 2026-12-24; the
Android native activity (phase 4, the endgame) is **implemented and
host-validated** as of the same day — see `docs/eviction-cutover-0001.md`
for the cutover lane record. This is the first module of the shared
presentation architecture (kotohako `docs/presentation-module-design.md`,
`docs/shared-module-architecture.md`), covering phases 1–4 of the design's
migration order: host-headless backend, audio mixer, frame presenter core,
and the Android native presentation host. Section 6 below is the design as
paper-validated before implementation; the cutover doc records what the
implementation actually looks like (it matches the design).

## 1. What exists — `crates/leaflegacy-present`

```
crates/leaflegacy-present/
  src/lib.rs               module documentation + re-exports
  src/frame.rs             Frame type, ScaleMode (fit/stretch/center), nearest
                           + bilinear software scalers, PNG dump
  src/input.rs             InputFrame/PointerState platform-neutral input,
                           SemanticInput resolution against modal state
  src/audio.rs             AudioMixer — the drain-row consumer: lewton vorbis
                           + wav/mu-law decode, 8 SE + 1 music + 1 voice
                           channels, intro/loop chaining, linear fades,
                           PCM mixing for output lanes
  src/session_host.rs      HostDriver — the frame-pump loop mirroring the
                           Godot host's Main.cs semantics: scripted evidence
                           drive + the stepping API interactive lanes consume
  src/evidence.rs          compare_reports — the acceptance oracle comparator
  src/visual.rs            Presenter trait + HeadlessPresenter
  src/bin/present-host.rs  the evidence runner CLI
  src/bin/present-compare.rs  the oracle comparison CLI (exit-code gateable)
  src/bin/audio-duration-probe.rs  dev probe: decode-vs-scan duration validation
```

Measured scope: ~1,900 lines of Rust across the crate (well inside the
design's 3,000–5,000 estimate for the full module including Android glue —
the host-side core was predicted at roughly half the total).

## 2. Acceptance evidence — `evidence/presentation-module-0001/`

The oracle: the owned presenter must reproduce the Godot host's evidence
chain (`android-0001/godot-evidence-0116.json`, itself validated as
byte-exact against the pure-Rust ffi-driver chain) capture-for-capture.

**Result: `exact-match-within-capture-coverage`.**

- **Frames: byte-exact.** 64/64 captures matched as
  (stop_index, frame_number, rgba_sha256, position) tuples over 13,204
  frames / 201 stops of the scripted Routes drive — identical outcome
  (`advance-limit`), identical per-stop hashes. The presentation module
  introduces zero frame divergence, which is exactly what the design
  predicted: the engine composits everything, the presenter only copies.
- **Audio command execution: exact.** All seven command-driven counters
  match (music_starts 6, music_fades 1, music_stops 4, se_starts 89,
  se_stops 10, se_volume_writes 1, decode_failures 0), all 33 members
  loaded identically, and the command-row ordinal sequence matches
  row-for-row (11/11 rows).
- **Determinism**: identical reruns produce byte-identical reports (the
  mixer advances in virtual engine time — see §3).
- **Decode validation** (`audio-duration-probe`): lewton-decoded PCM
  durations match the engine's header-scan durations within 1ms on all
  nine BGM members in the evidence timeline (e.g. BGM_004.oggA scan
  9558ms vs decoded 9557ms) — two independent measurement paths agreeing.

## 3. The honest divergence: playback-consequence timing

One dimension diverges from the reference and **provably cannot** be oracle-
gated: the interleaving of playback-consequence events (loop_chain,
fade_complete) with command events.

Measured evidence that the reference host itself is non-deterministic here:
the same Godot host on the same input produced `loop_chains 3` in
host-audio-0001's final run and `loop_chains 4` in android-0001's run — the
`loop_chain BGM_004.oggB` event lands before or after the `music_fade 825ms`
command depending on wall-clock racing. The mechanism: the 9.6-second
BGM_004.oggA intro finishes in wall-clock time before the fade arrives
(10.1s elapsed) but the fade arrives in engine-virtual time before the intro
would finish (9.6s of virtual playback at the 19.2s virtual mark — virtual
time advances at ~half wall speed on the evidence workload because the host
pumps frames faster than real time).

This is the drain-row protocol working as designed: the engine is the
timing authority for *commands*; playback consequences are host-side
real-time behavior. The oracle therefore compares:

- command rows ordinally (deterministic — gated),
- consequence rows as a sorted multiset plus consequence counters
  informationally (never gated),
- consequence counters (fade_completions, loop_chains) informationally.

The candidate produces all four loop chains plus one fade completion; the
analyzed correctness difference is that under virtual-time pacing a fade
that the wall-clock host interrupted mid-flight actually completes. Both
are protocol-valid executions of the same command stream; per the design's
timing documentation, interactive hosts (the lanes that matter) pump at
render frame rate keeping virtual and wall time within a frame of each
other, where the two models converge.

**Android-lane consequence**: the device host must advance the mixer in
wall-clock render deltas, not virtual frame quanta, because device frame
pacing is wall-clock. The mixer API takes an explicit `dt_ms` for exactly
this reason — the virtual-time advance is the headless-lane determinism
choice, not a mixer constraint.

## 4. Frame presenter core — what the Android lane inherits

`frame.rs` implements fit/stretch/center in integer-exact nearest-neighbor
plus a fixed-point bilinear path. The evidence chain hashes frames BEFORE
scaling, so scaler choice never affects the oracle — per the shared
architecture's GPU-independence constraint. The scaler's own unit tests
cover the aspect math (1920×1080 fit of 800×600 → 1440×1080 centered at
x=240 etc.).

Memory-traffic budget check from the design: 800×600×4 = 1.92 MB/frame,
scaled to a 1080p surface ~8.3 MB/frame of write traffic, trivially within
mobile bandwidth at 60fps for a text-paced engine. No GPU needed.

## 5. Input translation — what the Android lane inherits

`input.rs` implements the semantic-edge resolution with modal routing
(backlog open swallows advance; choice presentation consumes accept) as a
pure function — unit-tested for the modal matrix. Platform input producers
map onto `InputFrame`:

| Platform source | InputFrame field |
|---|---|
| tap / confirm button / enter / left-click | accept_edge (pointer click) |
| escape / pad cancel | cancel_edge |
| ctrl held / pad R1-L2 | ctrl_skip_held |
| F5 / pad select | read_skip_edge |
| F1 / pad Y-L1 / two-finger tap | backlog_edge |
| two-finger double-tap / pad Start / right-click | menu_edge |
| two-finger vertical drag | up_edge/down_edge (wheel notches) |
| F2/F3 | save_edge/load_edge |
| dpad/stick directions | up_edge/down_edge |
| mouse/touch position mapped through the scale rect | pointer |

The touch-gesture rows are the 2026-12-24 gesture-alignment lane contract
implemented in `touch.rs` — the platform-neutral recognizer the Android
activity forwards raw multi-touch observations into. See the touch.rs
module docs for the full gesture map, the deferred double-tap resolution
design, and the conservative rejections (no long-press skip, no
single-finger double-tap).

The gamepad-compat knowledge from GamepadInput.cs (emulator source-bits
quirk, hasKeys fallback — the AGENTS.md compat class) transfers to the
Android lane as Java/Kotlin-side event production, exactly as the design
states: the translation semantics are host-neutral, the device-registration
shims are platform code.

## 6. The Android native activity design (paper-validated)

The endgame host shape, consuming this crate unchanged:

```
android/
  LeaflegacyActivity.kt     lifecycle + SurfaceView holder + input events
  rust (cdylib leaflegacy-present-android):
    android_main / JNI glue
    presenter: ANativeWindow_lock/post of scale_frame output
    audio: AAudio output callback pulling mixer.mix() blocks
    input: key/touch/controller events → InputFrame
    loop: vsync-paced (Choreographer or surface frame callback):
        pump_frame(semantic.click) → drain audio rows → advance mixer
        by wall delta → composite → scale → post to surface
```

Design decisions validated on paper:

1. **ANativeWindow format**: the surface buffer is RGBA_8888 or RGBX_8888
   depending on device; the engine frame is RGBA8. The copy is a straight
   memcpy for same-size presentation and the scaler output otherwise.
   Format conversion (alpha byte ignored) is a per-row byte shuffle —
   trivial, but must be measured on-device once.
2. **Audio output**: AAudio callback in shared mode, 44100 stereo f32 —
   exactly what `mix()` renders. The callback pulls fixed blocks; the
   mixer advances by block duration. This makes wall-clock playback
   position exact by construction and eliminates the frame-granular
   chain seam the Godot host documented (AAudio callbacks are
   sample-clock-driven, closer to the GPL in-decoder chaining than the
   spike host ever was).
3. **Lifecycle**: surface loss/rotation reallocates the window buffer —
   the presenter is stateless per frame (full-frame copies only), so
   recovery is: lock new buffer, post current frame. Pause/resume: the
   engine has no wall-clock dependencies, so pause is literally "stop
   pumping"; audio output pauses through AAudio stream pause. Save
   flush on pause, mirroring the Godot host's flag-flush cadence.
4. **The `--main-pack` hack disappears entirely** — no Godot project
   exists, so the staging complexity of the pck/monorepo packaging lane
   evaporates with it. The launcher integration surface reduces to:
   `libleaflegacy_present_android.so` + game args, same shape as the
   artemis/nyanroid native lanes the suite already operates.
5. **Font discovery**: the engine consumes font bytes at session create;
   the Android lane reads the same bundled font asset the suite already
   ships — zero new design.

Cost estimate for the Android lane per the design (3–5h), unchanged in
light of host-side experience: the risky unknowns are surface-format
quirks on the emulator fleet and AAudio latency tuning, both bounded.

## 7. Honest assessment vs the design's predictions

| Prediction | Outcome |
|---|---|
| host-headless backend 1–2h | accurate — the core loop was a half-day including oracle tooling |
| audio mixer 3–4h | accurate — decode + state machine + the timing-analysis iteration |
| "the frame is already composited; zero frame divergence" | **confirmed byte-exact** — 64/64 captures on the first working run |
| "the drain-row interface survives migration unchanged" | **confirmed** — the mixer consumes rows serialized byte-identically to `ll_audio_drain` |
| evidence harness reproducible capture-for-capture | **confirmed** with one correction: playback-consequence interleaving is not reproducible even by the reference host itself; the oracle discipline had to be refined to command-row ordinality (§3). The design's "capture-for-capture" phrasing was right for frames and needed sharpening for audio. |
| scope 3,000–5,000 lines incl. Android | tracking: host core ~1,900 lines, Android glue estimated +800–1,200 — landing at the low end |

## 8. What remains after the cutover lane

1. Device validation replaying the android-0001 boot evidence chain —
   the coordinator's build cycle; the validation matrix is in
   `docs/eviction-cutover-0001.md` §5.
2. Host-interactive lane (optional; development convenience — winit or
   minifb window + cpal output, both small consumers of the same traits).
3. piaradish adoption: the Presenter/InputFrame/AudioMixer contracts are
   engine-agnostic by construction (member bytes arrive through a host
   closure, command rows are the drain-row schema); adoption validates
   the shared-architecture claim but is piaradish-lane work.
