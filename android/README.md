# leaf-legacy Android packaging lane

This directory builds the Kotohako leaf-legacy engine host — the native
presentation host of `crates/leaflegacy-present-android` — into an Android
library artifact, `kotohako-leaflegacy.aar`.

Since the 2026-12-24 Godot-eviction lane the artifact is small and native:

- `jni/<abi>/libleaflegacy_present_android.so` — the engine core + owned
  presentation module + ANativeWindow/AAudio/input glue in one cdylib
  (~0.6 MB per ABI), page-aligned for 16 KiB devices.
- `classes.jar` — the launcher-package activity classes
  (`com.xmoezzz.ethornell.LeaflegacyActivity` + `LeaflegacyNative`),
  compiled against android.jar with zero androidx/Godot dependencies.

The pre-eviction shape (Godot 4.5.1 mono export: leaflegacy.pck, mono
native runtime, libgodot_android.so consumed from the leafavg lane) is
retired; see `docs/presentation-module.md` §6 for the design and
`../docs/eviction-cutover-0001.md` for the cutover lane record. The retired
C# shell survives in `host/godot/` as the executable specification of the
presentation semantics the native host replicates — it is no longer built
or shipped.

## Files

- `build_android.sh` — end-to-end local build: cargo-ndk cross-build of
  the native host crate for arm64-v8a + x86_64, javac compile of the
  activity classes, AAR assembly.
- `package_artifact.py` — AAR assembler with the eviction invariants
  (16 KiB ELF alignment check, no godot/mono/pck payload).
- `native/` — the canonical activity sources. The launcher integration
  (kotohako series patches) carries these exact files; edit them here
  first.
- `pck.py` — Godot pack-format tooling, retained for the archaeological
  record of the pre-eviction lane; no longer part of the build.
- `export_android.py`, `project/` — pre-eviction Godot export machinery,
  retired. Kept for reference until the leafavg producer lane is formally
  wound down; safe to delete after that.

## Runtime architecture

The launcher starts `LeaflegacyActivity` (unexported, `:leaflegacy`
process, same registration as the Godot era — the launcher contract is
unchanged). The activity:

1. creates a full-window `SurfaceView` and hands its `Surface` to the
   native host (`ANativeWindow`);
2. pumps the engine once per vsync (`Choreographer`): semantic input
   resolution → `pump_frame` → drain audio rows → advance the mixer by
   wall-clock delta → composite → scale → post to the surface;
3. outputs audio through an AAudio shared-mode callback stream pulling
   mixed blocks out of a ring buffer the pump thread publishes;
4. produces input from key/touch/motion events per the mapping table in
   `docs/presentation-module.md` §5, including the emulator gamepad-compat
   shims (InputDevice.hasKeys fallback — source bits alone are not
   sufficient on the MuMu emulator fleet).

The `--main-pack` staging complexity of the Godot era is gone entirely:
there is no project pack, no staging, no mono. Launch args arrive in
`command_line_params` exactly as before (`--game-dir`/`--save-dir` after
`--`), so the launcher integration surface is unchanged.

## Save/userdata contract

Unchanged: the launcher passes `files/userdata/<game>` as `--save-dir`;
the engine writes `save_99.sav` and the numbered save grid exclusively
there — game resources stay read-only per house rules.

## Validation status

Host-side gates in `../docs/eviction-cutover-0001.md`: oracle regression
byte-exact (201/201 stop frames), artifact structural validation, size
comparison. Device validation is coordinator-sequenced with the next
full APK build.
