# leaflegacy

A reimplementation of the legacy Leaf visual-novel runtime family —
the KCAP/SDT generation (Routes, Kusari) and the Comic Party generation
(Comic Party 1999, Comic Party DCE) — built with oracle-validated
behavioral fidelity against the original engines.

leaflegacy is a Rust engine workspace plus a Godot host shell and an
Android packaging lane. It executes the original script bytecode,
composites the original scene artwork, decodes the original archive and
image formats, and reproduces the original message/cadence/choice
semantics. No game data ever enters this repository; game data is owned
by the user locally and the engine reads it at runtime from outside the
repo.

## Architecture

* `crates/leaflegacy-formats` — archive/format parsers: ar10, bmp, cz10,
  escript (Routes SDT), escript_kusari, eve/evs (comic99/DCE), grp/c16/msk,
  kcap, lac, lgf, mes, pak1, sdt, spt.
* `crates/leaflegacy-vm` — script VMs: headless SDT driver, mesvm
  (comic99), sptvm (comicdce), expression evaluation, markup, overlay
  resolution, language-pack mounting, software render.
* `crates/leaflegacy-runtime` — the session engine: boot, assets, audio
  semantics, backlog, choice/message/system UI, frame pacing, savestate,
  scene compositing, font shaping; plus the probe binary family
  (visual-proof, skip/save/char/transition/fb/audio/comic probes).
* `crates/leaflegacy-ffi` — the C ABI surface (`ll_session_create`,
  frame pumps, audio drain, save/backlog exports) consumed by the host
  shell, plus `ffi-driver` and `bench-composite` binaries.
* `crates/leaflegacy-cli` — `leaflegacy-boot`, the headless boot
  validation harness.
* `crates/leaflegacy-core` — the shared error/result shim the engine
  crates consume.
* `crates/leaflegacy-present` — the owned presentation module: frame
  presenter core (fit/stretch/center scaling), the drain-row audio mixer
  (lewton vorbis/wav decode, intro/loop chaining, linear fades), the
  semantic input model, and the host-headless evidence driver.
* `crates/leaflegacy-present-android` — the native Android presentation
  host: interactive host core (session + mixer + modal input
  choreography), gamepad translation, and the JNI/ANativeWindow/AAudio
  glue the launcher activity drives. This is the Godot-eviction lane.
* `host/godot` — the retired reference host shell (C#, Godot 4.5 mono),
  kept as the executable specification of the presentation semantics the
  native host replicates. No longer built or shipped.
* `android` — the Android packaging lane producing
  `kotohako-leaflegacy.aar`: cargo-ndk cross-build of the native host
  crate plus the activity classes, repackaged as an Android library.
  Since the 2026-12-24 eviction lane the artifact carries no Godot
  runtime, no mono, and no project pack.
* `tools` — python extraction/translation/pack tooling: archive
  extraction, escript lifting, translation workspace management, and the
  language-pack builder the overlay pipeline consumes.
* `tests` — the python test suite for the tooling.

## Validation methodology

The engine is developed against oracle-validated behavioral fidelity:
correctness is proven by byte-exact differential comparison against the
original engine artifacts, not by eyeballing.

* The Routes regression gate boots the retail game headlessly and
  compares instruction counts, stop structure, and per-stop RGBA capture
  hashes byte-exact across engine changes.
* The Kusari boot regression does the same for the second-generation
  title.
* Comic Party corpus sweeps execute scripts at corpus scale (913/914
  comic99 entries, 1,257/1,257 DCE scripts).
* Retail bitmap-font glyph rendering was validated pixel-exact against a
  retail Windows capture (99.92% exact pixels, mean abs diff 0.005).

## Evidence convention

Validation evidence lives in `evidence/` at the repository root
(gitignored, local-only — hashes, logs, captures, structured JSON, never
game data). Each lane writes `evidence/<lane>-NNNN/` with a README
stating the verdict, the methodology, and the honest gaps. Pre-extraction
evidence remains in the Kotohako repository under
`runtime/leaflegacy/evidence/` as the frozen historical record.

## Relationship to Kotohako and ethornell-rs

leaflegacy originated as a crate family inside the
[Kotohako](https://github.com/blitzmikyu/kotohako) visual-novel porting
suite's ethornell-rs patch series (patches 0088–0134, frozen there as the
archaeological record) and was extracted into this standalone repository
in December 2026. The first commit is the byte-exact series-head tree
state with the upstream-coupling surface (`ethornell_core::Result` /
`EthornellError`) replaced by the `leaflegacy-core` shim — a pure
relocation, verified by the byte-exact regression gates.

The Android artifact contract (AAR + producer SHA256SUMS + manifest) is
unchanged by the extraction: Kotohako's packaging lane consumes the
artifact exactly as before.

## Building

Host validation binaries:

```
cargo build --workspace
```

Android AAR lane (requires Godot 4.5.1 mono, .NET 9, Android NDK
28.1.13356709, JDK 17):

```
android/build_android.sh
```

## Tests

Rust:

```
cargo test --workspace
```

Python tooling:

```
python3 -m unittest discover -s tests
```

Neither requires game data.

## License

MPL-2.0. Copyright the Kotohako contributors. See `LICENSE`.
