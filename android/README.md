# leaf-legacy Android packaging lane

This directory builds the Kotohako leaf-legacy engine host (the validated
Rust core plus the C# Godot 4.5.1 mono shell in `../godot-host/`) into an
Android library artifact, following the exact leafavg pattern:

- `build_android.sh` — end-to-end local build: cargo-ndk cross-build of
  `libleaflegacy_ffi.so` for arm64-v8a + x86_64, Godot export of the staged
  export project, repackaging into `kotohako-leaflegacy.aar`.
- `export_android.py` — Gradle-template install + headless export driver,
  derived from the pinned WA2 upstream `tools/build_android.py` reduced to
  this project (no Java plugin, no FFmpeg/WMV media payload, no game data).
- `pck.py` — Godot pack-format v2 reader/writer. The lane's central move:
  `--export-pack` output carries project binary/scenes/scripts but NOT the
  mono publish payload (the C# export plugin only publishes on the gradle
  path), so the tooling merges the gradle-produced arm64/x86_64 publish
  trees into one standard non-sparse pck.
- `package_artifact.py` — AAR assembler: combines the merged pack, injects
  the Rust ffi per ABI, emits the producer SHA256SUMS. Much smaller than the
  leafavg artifact — no FFmpeg/WMV payload, no Java plugin, and the mono
  publish rides inside the pack rather than the sparse asset index.
- `project/` — the export-only Godot project files (`project.godot`,
  `export_presets.cfg`). The C# sources stay authoritative in
  `../godot-host/` and are copied into the staged export tree at build time.

## Architecture: two Godot projects in one launcher APK

The Kotohako launcher APK already embeds one Godot mono project (leafavg,
WHITE ALBUM 2) plus the shared `godot-4.5.1-mono` runtime AAR. leaflegacy is
a second, independent Godot project. The coexistence mechanism:

1. **One shared Godot runtime** — both AARs reference the identical
   `godot-4.5.1-mono-debug.aar` / `-release.aar` (same SHA-256). Gradle
   dependency resolution deduplicates it; there is exactly one
   `libgodot_android.so` and one mono runtime (`libmonosgen-2.0.so`) per ABI
   in the APK.

2. **Project data as a single pack** — the leaflegacy AAR ships exactly one
   project payload, `assets/leaflegacy/leaflegacy.pck`, a standard non-sparse
   Godot pack combining the `--export-pack` skeleton with both ABIs' mono
   publish trees. Nothing lands in the APK-shared `assets/` root, so nothing
   collides with leafavg's `project.binary`, scenes, or sparse index. The
   mono framework assemblies duplicate inside the pack (they are small
   against the engine budgets and the alternative — sparse-index surgery on
   the leafavg artifact — is strictly more fragile).

3. **Per-activity project selection** — the launcher's leaflegacy activity
   passes `--main-pack <path>` in the Godot `command_line_params`, which the
   Godot Android java layer forwards into `GodotLib.setup` verbatim (device-
   verified 2026-12-22: the parameter reaches the engine and the pack boots).
   The path points at the app-private copy the activity stages out of the
   AAR asset on first launch (Godot's `--main-pack` takes a filesystem path,
   not an asset-manager path). The leafavg activity does not pass
   `--main-pack`, so it boots the default `assets/project.binary` exactly as
   before. `--main-pack` path overrides are supported on Android in the
   4.5.x line the suite pins (the restriction landing in 4.6 is documented
   upstream as an unintended regression — godotengine/godot#119376).

4. **Process isolation** — leaflegacy runs in its own `:leaflegacy` process
   with a distinct task affinity, matching the `:leafavg` isolation model.
   A native fault in either engine cannot take down the other or the
   launcher.

## Save/userdata contract

The launcher passes `files/userdata/<game>` as `--save-dir`; the host feeds
it to `ll_session_create` (patch 0115 extends the FFI with the trailing
save-directory parameter pair). The engine writes `save_99.sav` and the
numbered save grid exclusively there — game resources stay read-only per
house rules.

## Validation status

See `../evidence/android-0001/` (created by the lane validation runs).

## Remaining work (2026-12-22 handoff)

1. **Full launcher-integrated APK device leg.** The launcher integration
   (0117/0118) is host-validated and every mechanism it depends on is
   device-proven in isolation (most importantly --main-pack booting the
   app-private pack), but the assembled suite APK has not run on device.
   Blocker is build economics, not engineering: 	ools/ci/package_android.py
   requires provenance-complete artifact directories for all seven engines,
   and artifact synthesis is defeated by design (verify_engine_artifact
   binds input hashes to the checkout). Locally warm today: kirikiri (full
   artifact at ~/august-suite-build/kirikiri-artifact), leafavg debug
   (~/wa2-build/leafavg-dist), leaflegacy (untime/leaflegacy/bin-android/),
   hxv4 .so both ABIs (untime/hxv4/target), artemis .so
   (~/august-suite-build/artemis-build). Missing/stale: diesel AAR (never
   built locally), nscripter AAR (stale Dec-8 build at nsbuild/out.aar —
   predates patches 0007/0008), npa AAR (differently-named validation copy).
   The honest incremental path is rebuilding diesel/nscripter/npa from their
   warm trees (est. 1-3 hours with failure loops) or running the engine
   workflows when the user lifts the cloud-build budget.
2. **Touch-accessible save/system UI.** Numbered slots are keyboard-bound
   (F2/F3) in the host; MuMu does not deliver F-keys. The system-UI strip
   interactivity lane (documented 0114 follow-up) is the correct fix.
3. **Gamepad VM2 checklist** in the gamepad handoff — needs the full-APK
   build or a pad-mapped standalone revalidation.
4. **Orientation**: evidence ran portrait-letterboxed; the export preset is
   corrected to sensor_landscape and the launcher manifest forces landscape.
