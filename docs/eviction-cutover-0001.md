# Eviction cutover 0001 — the Android native presentation host

Status: implemented and host-validated 2026-12-24. This is the lane record
for the Android cutover of the presentation module — phase 4 of the shared
architecture's migration order, the Godot eviction endgame documented as
"the Android native activity design" in `docs/presentation-module.md` §6.

## 1. What was built

### Engine side (this repository)

- `crates/leaflegacy-present-android` — the native Android presentation
  host (~1,100 lines of Rust):
  - `host.rs` — the interactive host core: owns LeafSession + AudioMixer
    and implements the modal input choreography of the device-validated
    Godot host (Main.cs): skip-input write-through, engine-authoritative
    backlog routing, choice highlight/hover/select semantics, quicksave/
    quickload, the 600-frame save-flush cadence. Platform-neutral.
  - `pad.rs` — the gamepad translation layer, a Rust port of
    GamepadInput.cs: multi-source direction merge (dpad buttons + hat
    axes + left stick), trigger-axis contributors, group contributor
    semantics, direction auto-repeat cadence (24-frame delay, 6-frame
    interval — keyboard echo parity). 10 host unit tests.
  - `android_glue.rs` — the JNI surface: session create/destroy, surface
    attach/detach, key/touch/motion producers, the vsync pump
    (`nativePump` — semantic input resolution → pump_frame → drain audio
    → advance mixer by wall-clock delta → composite → scale → post),
    the AAudio output lane.
- ANativeWindow presentation: geometry pinned to the scaled frame size,
  RGBX/RGBA-8888 byte-compatible opaque presentation, row-wise memcpy
  honoring buffer stride. Stateless per frame — surface loss recovery is
  literally "next attach posts the current frame".
- AAudio output: shared-mode stream, 44100 stereo f32 (exactly what the
  mixer renders), LowLatency performance mode. The data callback pulls
  from a lock-free SPSC ring; the pump thread publishes mixed blocks
  bounded by wall delta with 1.5× jitter headroom. Mixer state-machine
  advancement is pump-thread-only, so the drain-row protocol keeps its
  single-threaded authority; the callback never touches mixer state.
- `android/` packaging lane transformed: build_android.sh is now
  cargo-ndk cross-build + javac + jar + AAR assembly. No Godot editor,
  no .NET SDK, no export templates, no gradle export, no pck merging.
  `export_android.py` and `project/` are retained as archaeological
  reference only; `pck.py` remains tested archive tooling.

### Launcher side (kotohako series patch 0138)

- `LeaflegacyActivity.java` deleted from the launcher tree; the activity
  implementation ships inside the AAR's classes.jar — the exact consume
  shape the diesel (`dev.nyanroid.GameActivity`) and nscripter
  (`com.yuri.onscripter.ONScripter`) lanes already use. Single-sourced in
  this repository under `android/native/`, versioned with the native
  host crate.
- `build.gradle.kts` drops the `godot-4.5.1-mono` AAR dependency —
  nothing in the launcher consumes Godot anymore.
- `LauncherActivity.playLeafLegacy` drops the dead
  `--rendering-method gl_compatibility` args; the argument contract
  (`--game-dir`/`--save-dir` after `--`) is unchanged.
- The Wa2Android plugin meta-data (leafavg vestige) is removed.
- `tools/ci/package_android.py`: stops verifying/injecting the leafavg
  artifact entirely, drops the mono-runtime verification in favor of
  `verify_leaflegacy_native_host` — hard-fails on stale pre-cutover
  artifacts carrying mono/pck/ffi payload, requires
  libleaflegacy_present_android.so per ABI. leafavg license tree leaves
  the APK entirely (no Godot/.NET obligations remain anywhere).

## 2. Size math — the payoff, measured

| Artifact | Before (Godot era) | After (native) |
|---|---|---|
| kotohako-leaflegacy.aar | 26,211,667 bytes | 1,753,713 bytes |
| arm64 payload | ffi 1.84 MB + mono 4.9 MB + pck 56.6 MB (in asset) | host 1.64 MB stripped |
| x86_64 payload | ffi 1.83 MB + mono 5.1 MB | host 1.82 MB stripped |

APK-level eviction totals (per the dependency-map measurement on the
538.5 MB series-0133 APK, both ABIs where applicable):

| Payload evicted | Size |
|---|---|
| libgodot_android.so | 157.6 MB |
| mono runtime (libmonosgen + components + libSystem.*) | ~9.5 MB |
| leaflegacy.pck | 56.6 MB |
| libleaflegacy_ffi.so (merged into the host cdylib) | ~3.8 MB |
| **subtotal evicted** | **~227.5 MB** |
| added back: libleaflegacy_present_android.so ×2 ABIs | ~3.5 MB |
| **net APK reduction** | **~224 MB** |

## 3. Validation evidence

### Oracle regression — the acceptance gate

`present-host` against the Routes DVD disc1 INSTALL tree with the same
workload as the android-0001 reference chain (scripted 200-advance
click-through, msg_wait 2):

```
outcome=advance-limit stops=201 frames=13204 captures=201
```

Byte-exact against `evidence/presentation-module-0001/owned-evidence-full.json`:
201/201 (stop_index, frame_number, rgba_sha256, position) tuples match
positionally; audio command counters 7/7 exact (music_starts 6,
music_fades 1, music_stops 4, se_starts 89, se_stops 10,
se_volume_writes 1, decode_failures 0). The engine core is untouched by
the cutover — the oracle confirms the presentation migration introduces
zero behavioral drift. Evidence: `evidence/cutover-0001/` (local-only,
gitignored).

### Structural artifact validation

- AAR contents: `jni/arm64-v8a/libleaflegacy_present_android.so` +
  `jni/x86_64/...` + `classes.jar` (4 classes: LeaflegacyNative,
  LeaflegacyActivity + 2 inner classes) — nothing else. Eviction
  invariants enforced in packaging: no `.pck` entries, no mono libraries,
  no `libleaflegacy_ffi` (merged into the host).
- ELF validation: ELF64 correct-machine, 16 KiB page-aligned (the
  packager's check_elf_16k gate passes on both ABIs).
- License payload: MPL-2.0.txt + upstream-source.txt +
  THIRD-PARTY-NOTICES.txt in `licenses/leaflegacy/`, sums sidecar covers
  the full artifact root.
- javac: the two activity classes compile standalone against android.jar
  platform 36 with zero diagnostics — they depend on nothing but the
  platform (no androidx, no Godot).

### Test suites

- cargo workspace: 218/218 green (incl. 10 new pad-translation tests)
- python tooling: 100/100 green (incl. the rewritten artifact-shape test
  asserting the eviction invariants)
- kotohako python suite: 189/189 green (packaging fixture rewritten for
  the native artifact shape)
- kotohako series verification: fresh application of all 138 patches in
  series order byte-reproduces the patched workspace tree exactly; patch
  file modes 100644 throughout.

## 4. Honest residuals and risks

1. **AAudio/surface quirks are untested on device.** The design's flagged
   unknowns — surface-format behavior on the emulator fleet and AAudio
   latency tuning — are implemented per the paper design but not yet
   device-validated. The stateless presenter makes surface-loss recovery
   trivial by construction; the risk is format negotiation (R8G8B8X8
   request honored or not) and callback cadence, both bounded.
2. **The mixer ring has a design seam**: `mix()` renders a static
   snapshot per advance step (documented in audio.rs), so audio frame
   positions quantize to vsync boundaries. For a text-paced VN this is
   inaudible; music chain seams improve versus the Godot host because
   wall-clock advance is exact rather than frame-quantized.
3. **Threading**: the host state crosses threads through a mutex with an
   `unsafe impl Send` wrapper justified by exclusive access (the Rc
   caches never escape the mixer). Input production and pumping never
   race by construction; the AAudio callback touches only the ring.
4. **Touch-as-pointer**: the Godot host's two-finger backlog gesture is
   preserved (second finger down = backlog toggle), but the choice-row
   hit-testing uses the release position — long-press-drag-release
   outside a row correctly does not select. Mouse-hover highlight has no
   touch equivalent (hover requires a pointing device); on touch-only
   devices choice navigation falls back to dpad/pad cycling, exactly
   mirroring the Godot host's behavior.
5. **KEYCODE_BACK** is consumed as cancel (backlog close / cancel edge).
   This means the system-back gesture never finishes the activity while a
   session runs — deliberate, matching the suite's other lanes; the
   activity finishes itself at session terminal.
6. **Font dependency**: the fallback font comes from /system/fonts
   (NotoSansCJK chain), same as the Godot host. Devices lacking all four
   candidates fail closed with a logged error. The dependency-map noted
   the APK-bundled NotoSansCJK belongs to the kirikiri/cocos lane — no
   coupling introduced.
7. **0118's gamepad shim shape is superseded, not lost**: the shim
   existed because Godot's input system needed joystick registration and
   hat translation. The native host consumes key/motion events directly,
   so registration shims are meaningless; the semantics they produced
   (dpad directions work on the MuMu virtual pad) are preserved because
   key events arrive regardless of source bits and the motion lane keeps
   the hasKeys fallback.

## 5. Device-validation matrix for the coordinator

The coordinator's build cycle should validate, on VM0 (main emulator)
at minimum, VM2 for the gamepad layer:

1. **Boot**: Routes launches through the real launcher path — tile tap →
   LeaflegacyActivity in `:leaflegacy` process → title screen renders.
   Logcat evidence: `leaflegacy-present: session created` + zero
   FATAL/SIGSEGV.
2. **Presentation correctness**: first stop frame visually matches the
   host evidence (title/prologue text). Screenshot capture. Aspect-fit
   letterboxing correct in landscape (800×600 in the device viewport).
3. **Audio**: BGM starts at the title (the BGM_004 chain in the evidence
   timeline); SE clicks on advance. No underrun crackling during 2+
   minutes of idle title music (the loop chain must fire — the AAudio
   path's chaining is sample-clock-driven).
4. **Input**: tap advances text; two-finger tap opens/closes the backlog;
   backlog scrolls with dpad up/down; F1/F5-equivalents unreachable on
   the emulator fleet are covered by pad bindings.
5. **Gamepad (VM2 checklist)**: MuMu virtual pad — A advances, B cancels,
   Y/L1 backlog, R1 ctrl-skip (fast-forward), Select read-skip toggle,
   dpad/stick choice navigation with auto-repeat. The hasKeys-fallback
   path must be exercised because the MuMu pad's source bits are
   unstable.
6. **Choice interaction**: reach the first Routes choice (row 1 in the
   evidence drive); tap-select a row and keyboard-style cycle+accept
   both work.
7. **Save roundtrip**: quicksave (no F2 on the emulator — pad binding or
   the future system-UI lane) — at minimum verify save_99.sav flag
   persistence across activity restart (save flush on pause).
8. **Lifecycle**: rotation/home-button pause/resume — audio pauses,
   surface loss recovers on return (frame re-posts), no crash, no
   position loss. Process death + relaunch returns to launcher cleanly.
9. **Regression**: Muramasa (diesel family predicate unchanged), WA2
   (nyanroid lane unaffected), one BGI game (Daitoshokan host regression
   gate per house rules).
10. **APK size check**: measure the assembled APK against the series-0133
    538.5 MB baseline — expected roughly ~225–230 MB: −88 MB leafavg
    payload removal (series 0136/0137, already landed) and −224 MB
    leaflegacy Godot eviction (this lane), subject to what else changed
    since 0133.
