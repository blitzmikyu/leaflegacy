# Legacy Leaf runtime and translation-pack plan

Status: architecture recommendation recorded on 2026-12-19; shared extraction/workspace tooling was implemented on 2026-12-20. As of 2026-12-22 the Routes-profile engine covers the full engine-semantics stack host-side: retail bitmap fonts (0094), the interactive message window (0095), the Godot shell/Rust-core host boundary (0096), choice selection (0097), ruby text (0098), scoped speed/color markup (0101), retail-calibrated typewriter cadence (0106), cooperative frame pacing (0107), background transition interpolation (0108), audio engine semantics plus Godot host playback (0109), character sprite composition (0110), and ESC_FB stateful screen color fades (0111), all regression-gated byte-exact against the retail boot drive. Remaining ahead: backlog/save/system UI, video playback, skip-mode input, event-object semantics stragglers (SetBmpParam kinds 1/7/11), Android packaging (Godot AAR per the leafavg pattern), explicit profile detection, and the non-Routes profiles (To Heart, Comic Party). The byte-level evidence behind the format work is in docs/format-analysis.md.


## 2026-12-20 Rust headless spike implementation note

The first runtime milestone is implemented in the ethornell-rs patch series as suite-owned Rust code, not in the WA2 Godot tree:

- `crates/leaflegacy-formats` implements retail KCAPv2 parsing/extraction, the validated 4 KiB LZSS variant, bounded archive size/count checks, CP932 member names, zero-length sentinel tolerance, SDT header/block-table parsing, system instruction decoding, Routes event-opcode signatures, synthetic KCAP writers, and branch-preserving SDT reassembly.
- `crates/leaflegacy-vm` implements a deterministic headless system-VM skeleton: 50 registers, the 512-entry long stack, arithmetic/branch/loop/call/return/load-script execution, numeric expression decoding, frame/wait accounting, per-opcode counts, script-provider normalization, and structured JSON reporting. Event opcodes are dispatched by profile-specific names/signatures; text operations are detected, while non-text event semantics remain explicit no-ops in this spike.
- `ethornell leaf-legacy-boot SDT.PAK [--overlay text/en.jsonl] [--include-text] [--out report.json]` is the owner-local validation interface. It consumes an extracted overlay text JSONL in this spike; complete zip-pack installation is Android integration work, not part of the headless proof.
- Structured text overlays are keyed by archive member, zero-based SDT instruction offset, and string index. Lookup is case-insensitive for member spelling while preserving archive metadata for format keys.

Owner-local Routes validation passed without copying or modifying game data. Both the unsubstituted and overlay boots reached `first-message` after 15,102 fast-forwarded instructions. They loaded `00000.SDT` then `00010.SDT`, crossed two frame boundaries, and executed six system opcode kinds plus 36 event opcode kinds on that path. Overlay boot replaced exactly one row at `00010.SDT` offset 46 (`ESC_SETMESSAGE2`) while preserving identical control-flow counts, and committed evidence retains only hashes/lengths. The original CP932 parameter was 64 bytes and SHA-256 `861dc82a8a4d08e83b83244ca0e7858bea208e112963b516d1471d5c32d8d0c5`; unsubstituted UTF-8 output was 94 bytes and SHA-256 `82e84e6812d3ab91b18cfd87fbedadf93426443dd8b62609391aad871960a86c`; substituted UTF-8 output was 26 bytes and SHA-256 `6a55fd1874280ac2c93a77c29580c90e4d12a931ddf7b5623cfe72d66371a3a6`. Sanitized evidence is in `runtime/leaflegacy/evidence/runtime-spike-0001/`.

This is a narrow milestone. It validates archive decoding, script loading, system control flow, event dispatch/decoding, expression evaluation, and overlay key resolution. It does not validate visible rendering, input, audio, message-window behavior, event-object state, tone/composition, APC/video playback, save/load, system UI, retail `.sav` compatibility, full Routes opcode semantics, Android integration, or zip-pack installation. Overlay targets are currently substituted as structured UTF-8 text; normalized pack markup has not yet been lowered into engine control tokens or rendered.

## 2026-12-21 zip-pack/software-render proof

The next host-side increment consumes the production pack container directly rather than only extracted `text/en.jsonl` files. `leaflegacy-vm` now validates `kotohako-language-pack` v1 zips with `engine: leaf-legacy`, requires the `kcap-routes` manifest/profile/source archive identity for the loaded `SDT.PAK`, verifies every listed payload size/SHA-256 against the zip members, rejects duplicate/traversal paths, parses the normalized text header and physical overlay keys, and exposes pack fonts deterministically. `ethornell leaf-legacy-boot` accepts `--pack` plus optional `--render-png`/`--render-report`/`--font`; the old extracted-JSONL path remains available as a control.

A first normalized-markup lowering and deterministic 640x480 software renderer now proves that a substituted UTF-8 row and a pack-carried TTF/OTF can produce visible text. `{br}`, `{keywait}`, waits, tags, and other static controls are lowered or counted; ruby emits base text; substitutions remain reported rather than invented; unknown markup is fail-visible. Owner-local Routes validation mounted a one-row synthetic pack, applied it at `00010.SDT` instruction 46, rendered `Overlay integration probe.` with the bundled DejaVu font, matched the extracted-JSONL control byte-for-byte, and rejected source-hash, payload-hash, and traversal tampering. Sanitized evidence is in `runtime/leaflegacy/evidence/runtime-pack-0001/`.

This is still not a playable renderer. The proof does not composite event graphics, recreate the retail message window, implement text timing/input/backlog/save/system UI, consume image overlays, play audio/video, execute LVNS3/PAK1/AR10 profiles, or install packs through Android. It is the bridge from the text-only headless VM to a real leaf-legacy runtime host.

## 2026-12-20 host visual vertical slice (patch 0090)

The parallel native host vertical slice called for below now exists. The new `leaflegacy-runtime` crate boots retail Routes through the headless VM while executing the visual event opcode stream with evaluated operands, and `leaflegacy-visual-proof` captures deterministic 800x600 software-composited frames. Owner-local validation reaches `first-message` in the same 15,102 instructions as the headless control, produces bit-identical capture hashes across runs in both extracted-overlay and validated zip pack modes, and records honest warnings rather than hiding approximations. Sanitized evidence plus retail-capture comparison metrics are in `runtime/leaflegacy/evidence/runtime-visual-0001/`.

Reverse-engineering outcomes encoded in this slice:

- Leaf BMP dual-plane 8bpp images carry the alpha plane in top-down row order even when the color plane is bottom-up positive-height; palette index 0 is always the color key. Position/backing metadata rides in the pels-per-meter fields when `bfReserved1` is nonzero.
- The system strip/button geometry matches the GPL Aquaplus Routes-omake `systemWnd.cpp`: sys0000 strip at the right edge, sys0001 normal-state button rectangles for backlog-up/down (780,315)/(780,356), save/load/message-window/config at x777 y399/422/445/468, scroll knob at (781,10), brightness knob at (779,538) for the default transparency.
- The resting panel alpha in retail Routes is approximately 63/255, measured against the owner-local retail capture; the retail binary contains no `Transparent` INI string, so the GPL INI mechanism is a generation divergence.
- Retail Routes positions the keywait feather at end-of-text, diverging from the GPL fixed bottom-right placement; the retail capture shows it directly after the first line at approximately (453-465, 60-75).
- The GPL `msgWnd.cpp`/`select.cpp`/`graphic.cpp` sources document the retail-generation message engine in detail (bottom window at y422, 728x120 plate at offset 20,26, 28px font cells, nibble-antialiased bitmap fonts with black outline, 3-line pages, exact SetBmpPos/SetBmpBright/SetBmpZoom compositing semantics). The retail opening monologue renders near the top of the screen instead, so retail placement remains authoritative where the generations diverge. `ESC_EOprSetBmpParam` is deliberately blanked in the GPL release, so kinds 1/7/11 remain a retail-disassembly reverse-engineering target.

Honest slice caveats: timing is fast-forwarded (no frame-accurate transitions/typewriter/audio/video), text uses a Unicode substitute font rather than the retail bitmap font, interactive input/button states are out of scope, and SetBmpParam kinds 1/7/11 are observed but unimplemented without affecting the final first-message composition.

## 2026-12-21 retail bitmap-font host-build validation

Patch 0094 (`0094-leaflegacy-retail-bitmap-fonts.patch`, SHA-256 `9d7a8485bf87847472ff022e63f580e3659635ed7667796711339485ec72d09e`) serializes the next host increment: retail `font28.fd0`/`font28.fk0` consumption from `FNT.PAK`, compact CP932 coverage-table glyph lookup, nibble-antialiased fill and row-aligned outline decoding, black-outline/white-fill compositing, and hybrid retail/Unicode fallback shaping for overlay rows. The local host binaries were built without putting `target/` in `workspace/ethornell-rs-patched/`; `leaflegacy-visual-proof` then booted directly from the owner-local unmodified `Routes DVD/disc1/INSTALL` archives read-only. It reached `first-message` in 15,102 instructions, rendered the initial unmodified Japanese line entirely through retail glyphs (14/14 initial glyphs; no fallback glyphs), produced byte-identical PNGs across repeat and stripped-binary checks, and matched the retail Windows capture in the game area at 461,632/462,000 exactly equal pixels (99.9203%; mean absolute RGB difference 0.005246). `ethornell leaf-legacy-boot` independently reached the same headless outcome, and the pack-overlay regression still applied its probe row in 15,102 instructions. Evidence is `runtime/leaflegacy/evidence/host-build-0001/validation-summary.json`.

This closes the first-message retail-font gap only. It is still not an interactive/playable engine: timing, input, audio/video, transitions, full event semantics, backlog, save/load, system menus, rubi typesetting, Android integration, and non-Routes profiles remain ahead. SetBmpParam kinds 1/7/11 are still observed but unimplemented on this path.

## 2026-12-21 interactive message-engine validation

Patch 0095 (`0095-leaflegacy-interactive-message-engine.patch`, SHA-256 `7c25c80c586833286b0f967ed3b6f1b532a9692b697d1c4f3a921909453e32af`) converts the visual boot into a frame-driven interactive slice. The decisive behavioral evidence came from the archived GPL Aquaplus fan-disc engine source (`github.com/autch/aquaplus_gpl`, used strictly as behavioral reference): text opcodes are re-entrant blocking operations that the interpreter re-invokes every frame; there is no implicit end-of-text wait — inline `\k` placement drives all pausing, messages whose first numeric parameter is 2 additionally stop at end-of-text and clear the window before the next message, parameter-1==1 messages flow continuously (the following string's leading `\k` supplies the pause), pages hold 3 lines with stop-then-clear-on-advance overflow, clicking during printing fast-forwards the burst (at-once), and kinsoku line-head-forbidden glyphs overhang rather than wrapping early.

The runtime now holds text opcodes at the program counter while the new `MessageWindow` engine pumps deterministic virtual 60 fps frames; scripted input clicks advance stops. Owner-local read-only retail Routes DVD validation with `--input-advances 200` reaches **first-choice** in 15,124 instructions and 3,274 virtual frames through 69 scripted click-throughs, rendering 33 stop-edge captures that are byte-identical across repeat runs and across the stripped host binary. The first capture byte-matches the 0094-validated retail first-keywait state exactly, so the transition to interactivity is regression-free at the prior anchor. The stop-sequence evidence shows correct within-message accumulation, parameter-keyed window clears, continuous flow, leading-`\k` stops, and page-overflow clearing; the translation-pack overlay regression also reaches first-choice with `overlay_applied=true` through the same semantics. Evidence: `runtime/leaflegacy/evidence/host-interactive-0095/validation-summary.json`.

Newly sharpened semantic constants from the GPL evidence: kinsoku forbidden-head set `、。，．…・？！゛゜ヽヾゝゞ々ー）］｝」』♂♀`; message speed default 6 with per-glyph delay `(10-speed)*10` ms; `<W>` units are 1/30 second; `^`/`~` substitute to space/comma at glyph type time.

Honest caveats: this is still not a playable engine. The proof stops AT the first choice (no selection input yet); monologue layout uses the empirically matched top-of-screen constants and ruby-text rendering is unimplemented (the bottom-window/name-plate hypothesis was still open at this point — see the 0098 section for its evidence-based correction); the 716px monologue wrap budget and typewriter cadence are structural constants not yet calibrated against retail captures of later states (mid-word wrap split points are therefore approximate); non-text opcodes still execute as instant ordered events without frame pacing; transitions, audio/video, backlog, save/load, system menus, and Android integration remain ahead.

## 2026-12-21 host architecture decision: fresh Godot shell + Rust core (patch 0096 spike validated)

Per user direction the host question was reopened with a hard constraint: legacy Leaf must be its own engine and must not risk August/BGI compatibility. A coupling audit established that the constraint was already structurally satisfied — zero leaflegacy references in ethornell-mobile/app/render/vm/core, so the Android BGI runtime never links leaflegacy code; patch contact is workspace membership plus one additive CLI subcommand only.

Three options were evaluated honestly: the documented parallel Rust/wgpu host, a fresh Godot shell hosting the validated Rust core, and steering the upstream WA2 Godot tree itself. Direct source inspection of the WA2 mobile port (165 C# files) settled the third option: its core is the wrong engine generation — `Wa2Script` is a word-oriented compiled VM consuming external slot-indexed string banks, while legacy Escript is a byte-stream VM with CP932 text embedded in the instruction stream; the text pipeline is entangled with WA2-translation-project concepts (`Wa2GameData`, `DialogueOrigins`, verified-Mao-script logic); and its visual model is node-composited PNG-era assets rather than the 880x660 software-composited backing canvas the validated core already produces byte-exactly. The WA2 tree is therefore a pipeline and parts donor (build_android.sh, Gradle/AAR path, LeafActivity process pattern, controller-shim knowledge, system-UI reference code), not a host.

The spike validated the second option end-to-end. Patch 0096 (`0096-leaflegacy-session-ffi-host-boundary.patch`, SHA-256 `936c82ff67f3c4679bf1df4ccf5763fc6a938cf54a5271e65892520fd1401a1f`) extracts the engine into a host-agnostic `LeafSession` object — semantics-preserving by construction, since burst-executing non-text instructions is observably identical to the harness's one-instruction-per-iteration loop — and exposes it through the new `leaflegacy-ffi` cdylib C ABI (create/pump_frame/copy_frame/phase/outcome/destroy, 800x600 RGBA8 framebuffer, stripped release build 1.3 MiB). The regression gate passed byte-exactly (all 33 captures plus the full report JSON identical to the 0095 evidence). The Godot shell in `runtime/leaflegacy/godot-host/` — a small fresh C# project on the WA2-pipeline Godot 4.5.1 mono + .NET 9 toolchain, NOT a WA2 fork — pumps one virtual frame per rendered frame, blits the framebuffer through a TextureRect, and forwards input. Headless evidence validation against owner-local unmodified retail Routes files reached first-choice in the same 3,274 virtual frames and 69 stops with all 32 comparable stops byte-exact on frame number and RGBA SHA-256, deterministic across repeat runs. Evidence: `runtime/leaflegacy/evidence/godot-spike-0001/validation-summary.json`.

Host-integration lessons recorded: dotnet must be on PATH in addition to DOTNET_ROOT (Godot shells out to it); stdout piping needs stdbuf; the C# assembly name must match the project name; .NET default probing cannot find the cdylib under the editor host, so the shell registers an explicit `DllImportResolver` (env override, project dir, assembly dir).

What this means for the roadmap: engine-semantics lanes (choices, cadence calibration, transitions, audio behavior) continue in the Rust core exactly as before — they are host-agnostic and equally validated under either shell. The Godot shell becomes the presumptive product host for desktop and Android (AAR packaging per the leafavg pattern), pending two open spike follow-ups: an interactive windowed desktop run with real input, and per-frame blit performance measurement with dirty-tracking so composite work is not repeated for unchanged frames. The pure-Rust/wgpu host path documented below remains as the fallback.

## 2026-12-21 choice selection + dirty-tracking (patch 0097)

Both 0096 spike follow-ups are now resolved. Patch 0097 (`0097-leaflegacy-choice-selection.patch`, SHA-256 `a290ecc032803d3c3da29c083ff133ebe3d48e21fe3a882703397d0047d69bfc`) implements retail choice semantics and frame dirty-tracking in the host-agnostic core.

**Dirty-tracking** measurement and fix: naive compositing cost 14.25ms/frame in release — nearly the entire 60fps budget before any host work. The two-tier cache (scene layer keyed by visual-event revision; final frame keyed by scene/window/ui revisions, where the window revision bumps only on visible plate changes — not typewriter timer advancement) cuts unchanged-frame cost to 0.69ms and the realistic printing loop to 1.17ms/frame amortized. Byte-exactness is preserved: caching is keyed conservatively and the 32/32 pre-choice regression passes through both hosts.

**Choice semantics** derive from the GPL engine source plus retail disassembly of the 00010.SDT opening choice (three unconditional SETSELECTMES rows, SETSELECT writing register 0, then an IfV equality chain dispatching to per-row scripts with a Goto fallthrough). The session accumulates rows gated by ESC_GameFlagBuf conditions (the VM now implements SETFLAG/GETFLAG/SETGAMEFLAG/GETGAMEFLAG with dual 256-entry stores persisting across LOADSCRIPT), parks at SETSELECT, and host selection writes the target register so retail dispatch chains run unmodified. Validation: rows 0/1/2 dispatch into 00011/00012/00013 and converge into 00020.SDT through both the Rust harness and the ffi-driver, with deep progression past 300 stops. Corpus statistics: 130 SETSELECTMES across 41 scripts, only two conditional rows (00060.SDT). Choice strings resolve through the structured overlay path identically to message text, so translation QA covers choices — visually verified with English replacements rendering in the choice UI.

**Honest caveats**: choice rendering is a documented structural approximation — no retail choice-screen capture exists, so the GPL 640x480 cascade geometry scaled to 800x600 in the retail system-menu idiom is unverified against the original engine; cancel-selection is unwired (retail Routes never offers it); the highlight pulse animation is static; SETSELECTMESEX/SETSELECTEX are unimplemented (zero retail uses). The interactive Godot input path (mouse hover hit-testing, keyboard navigation per retail selectExec) is implemented but validated only through evidence-mode scripted selection so far. Evidence: `runtime/leaflegacy/evidence/host-choice-0097/validation-summary.json`.

The next lanes per the roadmap below: ruby text (the bottom-window/name-plate hypothesis was about to be evidence-tested — see the next section), typewriter cadence calibration against retail captures, transitions/event-object semantics, then audio.

## 2026-12-21 ruby text + lane-premise correction (patch 0098)

Reversing for the planned bottom-window/name-plate lane produced an evidence-based correction: **retail Routes is NVL-style full-screen text throughout**. The `<N` name-plate markup has zero uses anywhere in the retail script corpus; no bottom-window assets exist in retail GRP.PAK (the sys-family images are all menu/save/config chrome); SETWINDOW/RESETWINDOW have zero script uses; dialogue and narration share the unified SETMESSAGE2 stream with quoted speech inline; and the empirically validated monologue wrap budget is a 716px nearly-full-width measure inconsistent with a 640-generation bottom window. The bottom-window msgWnd documented in the GPL source is the Aruruu-fan-disc generation's presentation, not Routes'. The real text-rendering fidelity gap was ruby markup: 1,419 `<R` uses across the corpus, with FNT.PAK carrying font14.fd0/fk0 precisely because ruby draws in the size-14 system font (the size constants are generation-invariant — retail does not scale fonts for 800x600).

Patch 0098 (`0098-leaflegacy-ruby-text.patch`, SHA-256 `8dea011a627192e9f1127c3cc8d04940c689282b707ea53d7622f78c5948f846`) implements ruby per the GPL msgWnd.cpp `DisplayMessage` `<R` handler: base spans print atomically — the retail typewriter never waits inside or after a ruby span, a distinctive cadence behavior verified in evidence (the first frame-timing divergence is exactly the first ruby-bearing stop, and stops 1-44 remain frame-exact) — and the reading draws above the base span in the retail font14 bitmap font, centered/distributed with the GPL byte-count-times-half-font approximations rather than shaped widths. Both tokenizer paths (engine `<Rbase|ruby>` and normalized overlay `{ruby:base|reading}`) share the implementation so translation packs inherit identical semantics. Validation: 38/38 runtime tests; 32/32 pre-choice regression captures byte-exact with 69/69 plate lines identical; FFI progression 60/64 byte-identical with the only divergences being exactly the four ruby-bearing stops (progress, not regression); both distribution branches visually confirmed (narrow reading padded over a wide base, wide reading centered over a narrow base). Evidence: `runtime/leaflegacy/evidence/host-ruby-0098/validation-summary.json`.

Honest caveats: the ruby layout constants (-13px vertical offset, 14px advance) are GPL structural values not yet calibrated against retail capture measurements; spans crossing page boundaries reprint whole-span rather than wrapping mid-span; `<S>`/`<s>` (321 uses), `<c>` (51), `<C>` (6) markup remains consumed-but-unrendered pending a dedicated reversing lane (the GPL `<S` handling contradicts retail byte shapes, so retail disassembly evidence is needed); typewriter cadence calibration, transitions, and audio remain open.

The next lanes per the roadmap below: remaining inline-markup reversing (`<S>`/`<s>`/`<c>`/`<C>`), typewriter cadence calibration against retail captures (needs retail-binary automation deep into the script — the same capability unlocks transition evidence), transitions/event-object semantics, then audio.

## 2026-12-21 scoped inline markup reversed from the retail binary (patch 0101)

The `<S>`/`<s>`/`<c>`/`<C>` markup lane is complete, and unlike earlier lanes the semantics derive from first-hand reversing of the retail Routes DVD executable itself rather than GPL cross-inference. The retail message printer's two-level jump tables (VA 0x4a2d38 outer dispatch, 0x4a2e30 tag-letter) assign C/c to type-1 color scopes, S/s to type-5 speed scopes, F/f font, R/r ruby, A/a accent, W/w wait, and D/d digit scopes, all sharing one push/pop tag stack of nesting depth 15. The 18-entry RGB color table sits byte-exact at file offset 0xd5258 of the retail executable, referenced from its live glyph-render code, and is identical to the ToHeart2 GPL FCT table — direct binary proof rather than inference. The speed digit mapping (0..10 -> 100/80/60/40/20/10/6/4/2/1/0 at 0x4a2e88) feeds a fractional-frame accumulator verbatim at 0x4a2f40: each glyph charges units/10 frames and carries units%10 tenths across glyphs, so speed scopes change glyph pacing rather than skipping or restyling text.

The central correcting finding: **the enclosed text of every scoped tag prints as ordinary glyphs** — the open tag consumes only `<`, the letter, and decimal digits (multi-digit aware), and bare `>` pops the innermost scope LIFO, restoring its backed-up speed/color/font state. This resolves the earlier noted contradiction between GPL `<S` handling and retail byte shapes: corpus constructs like `<c5<s10....>>` are nested scopes with double closes, not text-swallowing directives. Unknown tag letters — including `<N`, which retail Routes does not implement — consume only the letter byte, and tag state is per-message so unbalanced scopes never leak across jobs. Retail even implements `<A>`/`<a>` accent scopes and `<D>` digit scopes, both with zero corpus uses in Routes.

Patch 0101 (`0101-leaflegacy-markup-speed-color.patch`, SHA-256 `d76216e438e071498bd9de3f219d631537f0d1ddbcfaa3e55f7e9a2a29aae6c0`) implements the unified tag stack in both tokenizer paths — engine markup and normalized overlay `{tag:XN}`/`{/tag}` — so translation packs exercise identical scoped semantics. Validation: 49/49 runtime unit tests including scoped restoration, LIFO nesting, accumulator pacing, and pixel-level color blending; 32/32 pre-choice captures byte-exact against the 0095 anchors; 64/64 ffi-driver captures byte-identical against the 0098 evidence; deep progression into 00030.SDT now renders the `<s2` emphasis line's enclosed text that was previously silently consumed; pack-overlay regression reaches first-choice unchanged. Evidence: `runtime/leaflegacy/evidence/host-markup-0101/`.

Honest caveats: cadence calibration against retail captures is still open — the accumulator math is binary-verbatim but the base typewriter speed interaction with scoped speeds needs retail capture comparison; accent and digit scopes are structurally correct but visually inert; font-size scopes keep the advance-scaling approximation. The retail-probe automation harness progressed to automated movie-failure-dialog dismissal but remains blocked on white-screen DirectDraw capture, which is the prerequisite for cadence and transition calibration lanes.

The next lanes per the roadmap below: typewriter cadence calibration against retail captures (needs the retail-binary automation unblocked — the same capability unlocks transition evidence), transitions/event-object semantics, then audio.

## 2026-12-21 retail typewriter cadence calibration (patch 0106)

The cadence lane closed: the retail-probe harness reached full automation — staged windowed boot with native DirectDraw (the validated capture path: no compatibility shim, movie-failure dialogs auto-dismissed, hardlinked staging), registry msg_wait forced per run, and an adaptive click-through rider for the opening — and the decisive structural discovery fell out of the script corpus: **the entire opening is pre-rendered image strips** (69 op*.bmp entries: bilingual prologue text strips AND the raid montage — the montage "dialogue" appears in no script; 00000.SDT is pure choreography). Real engine-printed text begins only at the classroom scene (00010.SDT), whose lines are untagged (zero `<S` tags), making it a clean msg_wait-controlled measurement target. Ctrl-skip does nothing on a fresh playthrough (gated on already-read scenario flags per the GPL family, confirmed empirically: identical click rhythm with and without ctrl).

The sweep measurements at 80fps capture: the identical untagged 25-glyph classroom line prints in **~800ms at msg_wait=3 versus ~412ms at msg_wait=2** — ratio 1.94, exactly 2 modulo a ~24ms click-to-print latency constant, matching the reversed retail accumulator velocities (1 vs 2 units per frame). msg_wait=1 bursts multiple glyphs per capture frame (~3.7 glyphs/26ms — quarter-cadence burst emission), and msg_wait=0 prints whole lines atomically in a single capture frame — the disassembled 9999-units instant bypass confirmed behaviorally. Mid-print frames visually capture partial lines with dim tails: **typewriter printing in retail is proven**, corroborating the VNDB reviewer's "mid-line animations" observation. Absolute scale: one glyph per ~33ms at msg_wait=3, i.e. 8.3/16.7/33.3ms per glyph for msg_wait 1/2/3.

Patch 0106 (`0106-leaflegacy-retail-cadence-calibration.patch`, SHA-256 `17e7efeeb5a9be21528c640dbfae328d41d30c7d4e0be3d55764c23976c6c612`) implements the retail fractional-frame accumulator in shape — printing frames deposit tenths, glyphs withdraw their frame cost, so fast cadences burst multiple glyphs per pump frame (impossible in the former one-glyph-per-frame model) — and maps msg_wait 1/2/3 to 5/10/20 tenths of the virtual 60fps frame, sharing the `<S>` digit-table scale so registry base and scoped overrides share one accumulator. The GPL `(10-msgSpeed)*10`ms approximation (40ms/glyph at default — 2.4x slower than retail) is replaced along with the whole msg_speed config surface (now msg_wait 0..3, default 2 — the retail compiled default) across runtime, FFI, visual-proof driver, and Godot host. Validation: 51/51 runtime unit tests including exact 1:2:4 frame ratios and single-frame-instant; the first-choice regression reproduces the 0095/0101 outcome at exactly 15124 instructions with 69/69 identical plate-line sets and 32/32 byte-exact captures; 64/64 FFI captures byte-identical. Frame counts drop ~3x as the sole behavioral delta — the cadence correction itself. Evidence: `runtime/leaflegacy/evidence/retail-cadence-0001/` (raw ink/frontier series embedded, mid-print and atomic-appearance capture frames).

Honest caveats: no evidence of GPL-style kuten punctuation pauses (the measured line's one 、 is fully explained by flat pacing, but a small pause cannot be excluded at capture noise); the absolute internal engine frame rate is not separable from cadence alone (behaviorally irrelevant at the virtual-frame quantization); `<Sn>` scoped-override cadence shares the accumulator structurally — validated empirically in the tagged-cadence lane below; the harness static-detector stalls at animated click-wait indicators (fixed in the cadence harness — a changed-grid-point threshold tolerates the droplet).

The next lanes per the roadmap below: transitions/event-object frame pacing (the harness now reaches in-game content reliably), tagged-scene cadence capture, then audio.

The frame-pacing lane closed on the implementation side: patch 0107 (`0107-leaflegacy-cooperative-frame-pacing.patch`, SHA-256 `957683b3e012ba3812d809b076e20714dd02fe3d07363dcfc29be47e8924027a`) replaces zero-frame burst execution with the retail cooperative frame-sliced model, reversed opcode-by-opcode from the Routes-generation GPL mirror (`Aruruu-to-Asobo/Routes-omake-shinario` — the exact engine generation) with generation-drift traps documented against Kusari (WAITFRAME loses click-interruption there, SETSHAKE becomes wall-clock, the `_CHR_DIRECT` enum value itself drifts). Every pump is now one 1/60s virtual frame; WAIT/TWAIT/RUN end bursts per the retail pump loop, WAITFRAME blocks click-interruptibly, SETSHAKE counts param2*2 frames, character fades implement the verified type matrix (C blocks only for animating in_types, CR only for present characters in fade mode, SETCHAR never blocks and WAITCHAR polls the in-flight deadline — the corpus's 125+128-use synchronization pattern), and background transitions block param3 frames with the cast-clearing split (B/V/H clear all characters, BC/BCT preserve them). Validation: 59/59 runtime unit tests; first-choice regression byte-exact at the anchors (15124 instructions, 32/32 captures, zero plate/offset mismatches); FFI 64/64 byte-identical at the same 201 stops; frame counts rise as the sole behavioral delta — the correction itself. Evidence: `runtime/leaflegacy/evidence/frame-pacing-0001/` including the full-corpus parameter scans. The harness static-detector stall is fixed en route (animated droplet click-wait indicators perturbed the zero-change detector; a changed-grid-point threshold now tolerates them — validated stall-free through t+540).

Honest caveats for this lane: ±1-frame fenceposts in the arm-then-poll structure are documented but deliberately untuned; G_SKIP/skip-mode interruption is unimplemented (skip modes are a separate slice); transitions still do not visually interpolate — application is instant, pacing only.

The retail capture validation follow-up closed the same day (evidence: `runtime/leaflegacy/evidence/retail-transition-pacing-0001/`): a click-free blackout capture of the self-playing montage plus the classroom scene confirms all three model pillars empirically with zero implementation changes. WAITFRAME intervals cluster at exact integer multiples of the 1/60s quantum (96/415/702-frame families) and resist the pump dilation that stretches pump-driven effects in the same capture; the SETSHAKE displacement series reproduces the GPL waveform fingerprint position-by-position including the +0.3px step-19 tail blip; and the wall-clock/pump-counted differential dilation under capture load is itself the strongest confirmation of the timing architecture. Retail pumps measurably slow under CPU contention (~28ms/iteration vs 16ms nominal — the Sleep floor has no ceiling), dilating pump-counted effects (shake, typewriter) in lockstep while wall-clock deadlines hold — hardware-dependent behavior outside the faithful-emulation scope.

The tagged-scene cadence follow-up closed the same day (evidence: `runtime/leaflegacy/evidence/tagged-cadence-0001/`): the `<sn>` scoped-speed model is behaviorally exact — s2 = 60 units = 6 frames/glyph, scope replacing base cadence outright while active, base restored at the close bracket (acceleration boundary positionally exact). The lane's lasting enabler is the jump-patch harness technique: an 8-byte LOADSCRIPT overwrite at the 00000.SDT stream base skips the ~6-minute montage ride entirely (scene entry at capture t+15s), and exact-length string replacement plus uncompressed-archive rebuild injects arbitrary test content into the retail engine — `tools/leaflegacy_tagprobe_build.py` + `tools/leaflegacy_tagprobe.ps1`. All future empirical lanes (transition interpolation validation, audio timing, remaining markup questions) are now cheap to measure.

The visual transition interpolation lane closed the same day as patch 0108 (evidence: `runtime/leaflegacy/evidence/transition-blend-0001/`): background transitions now interpolate — the compositor snapshots the backing before the new image loads and blends old into new across the transition deadline on the same virtual-frame clock 0107 computes. The GPL type routing held a surprise: every non-direct type defaults to CFADE in the Routes generation, and only pattern types (>= 40) diverge — slides/zooms/diagonals (types 2-39) render as plain crossfades, which the corpus distribution corroborates (CFADE 1420 uses vs ~60 raw geometric types). Pattern fades implement the exact PtnFade per-pixel threshold sweep over the retail f00XX.bmp masks (800x600 viewport-aligned, high-mask pixels leading). Validation is pixel-exact: mid-transition frames measure (early+late)/2 within 0.13 mean absolute pixel difference in the retail boot montage, and both regression gates remain byte-exact (visual proof 65/65, FFI 64/64) because capture points sit at text stops after transitions complete — execution semantics provably unchanged. The remaining frame-pacing family items are now scoped follow-ups rather than lanes: ESC_FB color fades need retail's stateful backColorBuf accumulation modeled (a compositor architecture question), character fades await character sprite rendering, and the retail PtnFade sweep shape is cheap to capture-validate with the jump-patch harness when desired. The next lane per the roadmap is audio.

The audio lane closed on 2026-12-21 as patch 0109 (evidence: `runtime/leaflegacy/evidence/audio-semantics-0001/`): the last major engine family. The reversing settled the generation’s central opcode fact — music is driven by ESC_M (op 99, 861 corpus uses) and the sanitized ESC_PLAYBGM family has zero corpus uses — and the implementation models the full GPL soundDS semantics: intro/loop member resolution (.oggA chaining into .oggB at stream end), same-track no-op replay, the fade-then-start crossfade queue over the 825ms default (25 x 33ms fo_exec steps), MS fade/hard-stop control, MW blocking that arms the fade itself when music is playing (exact GPL EOprMW polling), SE channel occupancy across 8 channels (GPL hEvtSndMax=2 but the corpus indexes 0-5), and SEW blocking on playback completion with durations probed from the PCM WAV bytes. Hosts consume a FIFO of playback commands through drain_audio_commands or the ll_audio_drain/ll_audio_member_copy FFI exports and execute them against the wall clock — the same relationship the GPL’s asynchronous sound threads had to the interpreter loop. Validation: both regression gates byte-exact (visual proof 65/65 with all 69 stops frame-identical, FFI 64/64 at 13204 frames/201 stops), duration probes exact against ffprobe on all 9 retail samples, and a deep-drive trace measuring one in-flight crossfade exactly (fade armed frame 10752, replacement starting frame 10802 at the first frame boundary past the deadline). Scoped follow-ups: host-side audio output consuming the FFI surface (a host-integration lane), skip-mode SEW/MW interruption with the skip slice, and the corpus-absent SEVW/MP. The leaf-legacy engine slice now covers text, markup, pacing, transitions, choices, and audio — the remaining roadmap items are character sprite rendering, ESC_FB stateful fades, backlog/save/system UI, video, and host integration depth.

The host-integration follow-up closed on 2026-12-22 (evidence: `runtime/leaflegacy/evidence/host-audio-0001/`): the Godot shell now consumes the validated FFI audio surface end-to-end, so music and effects actually play instead of only being modeled engine-side. The shell addition is a single `AudioSink` node (~350 lines C#) plus a drain hook in the pump loop: after each `ll_pump_frame` the shell drains `ll_audio_drain` rows and executes them against the wall clock — OGG members decode from memory through `AudioStreamOggVorbis.LoadFromBuffer` (single-argument form in Godot 4.5) and PCM WAVs parse into `AudioStreamWav` with a minimal RIFF walk. The sink mirrors the engine semantics rather than reinventing them: intro members never loop, plain singles retire at natural end (a reversal caught against the reversing doc line 896 conclusion before revalidation), the oggB loop member chains when the intro player reports finished and loops natively, fades ramp the amplitude ratio over the command's duration then stop, and SE channel playback maps the corpus's 8-channel occupancy with the normalized 0-255 volume scale. Validation: the 200-advance deep drive reaches advance-limit at exactly the FFI driver's 13204 frames / 201 stops with **all 64 comparable captures byte-exact AND frame-number-identical** against the 0109 ffi-0109-report evidence, the full 201-capture series repeats hash- and frame-identical across host runs, command consumption reconciles 1:1 with the engine trace (6 music starts / 1 fade / 4 stops / 89 SE starts / 10 SE stops / 1 volume write — zero decode failures), and the intro-to-loop chain demonstrably fires in wall-clock (oggB members load only through the chaining path; which chains complete varies run-to-run with wall-clock exactly as the asynchronous design predicts). The retail game-data relocation surfaced in this lane: `games/routes/game-data/` now carries only SDT.PAK after the translation-workspace restructure, so validation runs point read-only at the `Routes DVD/disc1/INSTALL` game-source tree — no copies, per the artifact-retention rules. Documented spike-scope approximations: the intro-loop chain re-arms at frame granularity when the finished state polls (up to one frame of seam plus player-start latency, versus GPL chaining inside the decoder), and fades ramp linearly in amplitude ratio rather than replicating the GPL logarithmic-dB step curve. Remaining host-integration depth: character sprite rendering, backlog/save/system UI, video, skip-mode input, and the Android packaging lane per the leafavg pattern.

The character sprite lane closed on 2026-12-22 as patch 0110 (evidence: `runtime/leaflegacy/evidence/char-composition-0001/`). Characters live in a 4-slot machine in SceneState mirroring GPL charInf, drawn between the bitmap layers and the screen crop, with c_disp/c_cls/g_disp semantics (re-entrant fade handling, WAIT staging resolved at background changes) and pacing derived from scene state with expiry on the execution path. Regression gates held frame-exact (visual proof 69/69 stops, FFI 13204 frames/201 stops, audio trace identical); the only pixel divergence is the first character scene. Remaining: ESC_FB stateful fades, backlog/save/system UI, video, skip-mode input, Android packaging.

## 2026-12-20 deep-runtime audit addendum

The later binary/VM audit materially changes two assumptions in the original plan:

1. **Routes/KCAP-SDT is the recommended first VM lane**, ahead of To Heart. The older recommendation preferred To Heart because an external SDL proof-of-concept existed. Since then, the Routes retail corpus has been parsed end-to-end and the system VM, event-dispatch shape, BJR encryption, BMP metadata, EVOM/APC animation payloads, tone-table layout, save-state shape, and Ogg intro/loop pairing have all been validated against retail data or the retail executable. To Heart renewal still has the v3.00-versus-1997 behavioral uncertainty and a more complicated calendar/weather/system layer. To Heart remains the second lane and a useful compatibility reference, but it should no longer block or precede Routes.
2. **Prefer a suite-owned Rust leaf-legacy host over embedding a second VM in the WA2 Godot tree.** The Godot/leafavg tree is valuable and Apache-2.0 in its documented porting scope, but it is a large WA2-specific application, not a neutral Leaf shell. Conversely, ethornell-rs HostRuntime is not currently engine-generic: it directly constructs the BGI RuntimeEngine from system.arc:ipl._bp and couples rendering/input/audio state to BGI VM APIs. The bounded design is therefore a parallel native leaf-legacy runtime/host core that reuses the mobile session scaffolding, file policy ideas, font utilities, audio infrastructure, and simple wgpu presentation where useful, rather than either extending WA2Script or pretending the existing BGI HostRuntime is already a generic engine interface.

Newly resolved or sharpened evidence:

- Retail KCAPv2 uses KCAP + u32 count + 36-byte entries: u32 type, 24-byte CP932 NUL-padded member name, u32 offset, u32 size. Type 0 is stored; type 1 carries compressed-size/original-size u32s before the LZSS stream. The LZSS ring is 4 KiB, positions 0..4077 initialized to spaces, positions 4078..4095 initially zero, insertion at 4078. SDT.PAK has zero-length sentinel rows with garbage type fields.
- Member lookup is case-insensitive in the Leaf reference loaders. This matters because the archive-stored spelling is needed for BJR keying while lookups may use different case.
- SDT files have a 1032-byte header (bytes 4c 00 46 00, total file size, 256 block addresses). Block addresses are one-based byte positions and zero means absent. Instructions are u16 opcodes in a variable-length byte stream. System opcodes are 0..41; event opcodes begin at 64. There are 50 signed 32-bit registers and a 512-entry long stack. Branch immediates are zero-based absolute byte positions in the instruction stream. WAIT counts interpreter ticks, TWAIT is wall-clock milliseconds, RUN is a frame/yield boundary, and SLOAD replaces the script and restarts block 0.
- Routes uses a 210-entry event opcode table (opcodes 64..273). 鎖/Kusari uses a divergent 223-entry table (64..286), identical only through opcode 236 before inserting and shifting later operations. Opcode tables must therefore be keyed by game profile rather than hardcoded globally. Retail Routes uses 101 distinct opcodes in 42,195 instructions: the top 30 cover about 94.3%, top 50 about 98.4%, but full Routes support requires all 101 observed operations.
- Retail BJR key derivation is XOR (key3 ^= byte), not the OR operation in the GPL ToHeart2 source. Retail generates lowercase stems with uppercase extensions (h%05d.BJR, v%05d.BJR, c%02d%04d.bmp). For each filename byte: key1 starts at 0x10000 and subtracts the byte; key2 sums bytes; key3 XORs bytes. Rows are visited by y=(y+7)%h after initializing y=key3%h; each row stride is width*3 + width%4; at even byte column x output is (0x100ff - src - key1) & 0xff, and at odd x output is (src - key2 + 0x10000) & 0xff. This was visually/statistically validated against retail h01000.BJR.
- BMP bfReserved1 is semantic metadata, not padding. When nonzero, 8-bit images carry a second alpha plane and biXPelsPerMeter/biYPelsPerMeter embed position in their low words and backing-canvas size in their high words. Examples: c010000.bmp is 32-bit 289x596 with position 298,64 in an 800x660 backing canvas; bak0000a.bmp is an 8-bit 880x266 strip at 0,394 in an 880x660 backing canvas. Event images are composited into an 880x660 backing buffer, normally cropping/presenting an 800x600 game rectangle offset by 40,30.
- APC files are EVOM frame chains: EVOM, 8, frame count, delta flag, 0, width, height; then u32 size/key data leading into frames. Every frame begins with a 256-entry little-endian BGRA palette followed by the same family of LZSS-compressed index data. Delta mode treats palette index 0xff as transparent. Frame sizes include an 8-byte next-frame trailer; the final frame ends 8 bytes early at EOF. BIGIN/EFF01/HAMON1/OP01 montage renders were coherent, so the payload format is no longer an open blocker.
- Decoded tone files are 256, 768, or 1280 bytes. The first 256 bytes are the all-channel table; the next three 256-byte tables are per-channel tables. Most retail 1280-byte AMPs carry a fifth identity table that the GPL application path does not consume. Application is two-pass (main time-of-day, then sub-effect), with mono/sepia luma preprocessing. The main pass is subtle: backgrounds are usually pre-toned s#### image variants rather than directly recolored, while main and per-background AMP tables retint character sprites to match; indoor/night-room suppresses character retinting, and tone_backOnly suppresses character conversion. Sub-effect tones can apply to both layers. Retail has additional tone/animation strings and alpha-aware 32-bit behavior must still be compared against the retail executable before claiming exact parity.
- BGM intro/loop pairing is now explicit in the retail executable: the request formats bgm_%03d.ogg; if that name plus A exists (for example BGM_003.oggA) it is streamed first, and at EOF the engine opens that name plus B (for example BGM_003.oggB) as the loop portion. Plain .ogg files seek back to start at EOF.
- GPL-generation Leaf loaders naturally prefer loose files in a pack directory before archive members. That supports the overlay design architecturally, but retail KCAP loose-file precedence still needs a small retail behavioral probe; the product runtime should implement explicit overlay-first resolution regardless.
- The retail save stream is sequential rather than a self-describing format: raw thumbnail bytes, LSAV version header, scenario/register/script state, AVG visual/message/select/audio state, then duplicate back-select state. Suite-native versioned snapshots should come first; retail .sav import is a later compatibility feature.

Still-open or easy to underestimate:

- Implementing all opcode state machines, transitions, wait interaction, message-window behavior, system menus, backlog, config, save/load UI, skip/already-read behavior, and input is much larger than parsing the corpus.
- GPL source does not binary-match retail. BJR already provided one concrete divergence. Tone alpha handling, advanced _BAK transitions, exact effect timing, fd0/fk0 nibble edge cases, and APC playback cadence need retail-profile tests.
- The current ethornell-rs host is BGI-specific. A leaf-legacy implementation needs either an engine abstraction split or a parallel host core plus Android activity/JNI create arguments.
- LVNS3 v3.00 renewal behavior, Comic Party 1999 eve.dat, Comic Party DCE .EVS/SPT semantics, BGM.DAT track encryption/table behavior, and original-retail-save compatibility remain true reverse-engineering gaps.

## Scope

Four owner-local legacy Leaf releases are in scope:

| Game | Engine family | Script state | Full-runtime state |
|---|---|---|---|
| To Heart renewal | LVNS3 v3.00 / LEAFPACK | extraction and structural reinsertion validated | strongest existing runtime evidence |
| Comic Party 1999 | custom PAK1-v2 | text extraction and reinsertion validated | event/simulation VM unmapped |
| Comic Party DCE | AR10/EVS | text extraction and reinsertion validated | .EVS simulation/event VM unmapped |
| Routes DVD | retail KCAPv2/SDT Escript | extraction validated, branch-safe structural reinsertion proof exists | strong GPL semantic evidence, no ready retail runtime |

The immediate translation-pack design should not wait for every runtime to be complete, but mass Gemini production for the Comic Party titles should not start until at least one runtime or original-engine validation path exists. Otherwise tens of thousands of rows could be produced without a practical playback/QA target.

## Important correction: the existing Leaf AVG runtime is WA2-specific

The integrated leafavg payload is the WHITE ALBUM 2 Godot port. It is valuable, but it cannot simply be pointed at Routes or the other legacy discs.

Positive reusable pieces:

- Android launcher/activity integration, lifecycle handling, private save-root plumbing, controller/touch input, scaling, video capability, and packaging are already validated for WHITE ALBUM 2.
- The upstream porting code is Apache-2.0 within the scope documented by its LICENSE and PORTING_CODE.md. That is much more reusable than restrictively licensed fan tools.
- It already implements a later Leaf KCAP-family resource layer and many conceptually related visual, audio, text, save, backlog, and weather systems.

Hard incompatibilities found by source audit:

| Layer | WHITE ALBUM 2 leafavg | Routes DVD |
|---|---|---|
| Archive index | newer KCAP/LAC layout; KCAP entries are 44 bytes including an 8-byte reserved field | retail KCAPv2 entries are 36 bytes with no reserved field |
| Script container | .bnr files with LSCR header | .SDT files with a 1032-byte header and no LSCR container |
| Text storage | external .txt string banks beside .bnr code | CP932 text embedded directly in the variable-length instruction stream |
| Instruction model | word-oriented compiled VM stream | variable-length Escript byte stream with absolute byte-offset branch targets |
| Opcode numbering | SetMessage2 is function 0x85 in the WA2 function table | ESC_SETMESSAGE2 is opcode 0xB8 in retail/Routes_mini Escript |
| Assets | newer WA2 resource set and UI assumptions | BMP/BJR/AMP, font14 bitmap fonts, EVOM/APC animation chains, MPEG/WMV videos |
| Game logic | WA2 chapter lists, save schema, progress indexes, translation profiles, and extras UI | Routes-specific flags, script numbering, menus, save schema, and progression |

Therefore leafavg is a platform/reference reuse opportunity, not a Routes compatibility mode. Treating it as already compatible with Routes would be incorrect.

## Runtime recommendation

Build one suite-owned legacy-Leaf runtime layer with small game-specific VM profiles. Following the 2026-12-20 audit above, the preferred integration base is a parallel native Rust leaf-legacy host core, not the WA2 Godot application and not the BGI-specific HostRuntime. The Godot analysis below is retained because it explains reusable mobile-shell behavior and remains the fallback if the native-host spike exposes a blocker.

### Original Godot/leafavg shell rationale (now the fallback)

1. The suite already pays the size/build cost of the Godot/leafavg runtime for WHITE ALBUM 2.
2. Android input, lifecycle, scaling, font rendering, video playback, save separation, and launcher integration are the risky mobile-platform pieces; they are already present there.
3. The legacy games are visually simple enough that Godot is not technically necessary, but correctness and device integration matter more than engine minimalism.
4. Apache-2.0 porting code can be reused where applicable. This is safer than copying unlicensed or restrictively licensed reverse-engineering projects.

A native SDL2 runtime remains a low-level fallback if the Rust/wgpu host spike becomes too invasive. SDL2 is attractive because toheart-nx is an SDL2 proof of concept and the older games are conventional 2D titles, but a new SDL host would duplicate mobile integration work the suite has already solved elsewhere. Do not copy toheart-nx or lvns3-decomp wholesale unless their licensing situation is clarified; use them as behavioral references and private validation harnesses.

### Runtime shape

Implement these layers independently of any one game:

1. ArchiveSource
   - keyed LEAFPACK
   - PAK1 v2
   - retail KCAPv2
   - later KCAP/LAC only where already supported by leafavg
   - AR10
   - resolution order: translation-pack overlay first, owner-local original archive second

2. Resource decoders
   - LF2/LFG/KNJ and P16 for LVNS3
   - GRP/C16/MSK and WAV mu-law/PCM for Comic Party 1999
   - CZ10/cz1 RGBA, Ogg, raw PCM BGM, MPEG-1 for Comic Party DCE
   - BMP, retail-XOR BJR, AMP metadata, font14, Ogg/WAV, EVOM/APC, MPEG/WMV for Routes
   - decode to ordinary RGBA/PCM intermediates; do not make the renderer understand every legacy format directly

3. Legacy text renderer
   - Unicode font rendering with explicit control tokens and deterministic line measurement
   - original bitmap-font rendering only as an optional fidelity mode
   - do not rely on the original fonts for English: To Heart only has full-width Latin forms in its documented glyph set, while Routes has usable but fixed bitmap half-width glyphs

4. VM profiles
   - lvns3-toheart: SCN interpreter, choices, variables, calendar/weather/system effects, CD audio, saves
   - kcap-routes: retail KCAPv2 archive reader plus SDT/Escript interpreter using the GPL Routes_mini opcode semantics as evidence
   - pak1-comic99: initially resource viewer/text validator; full runtime blocked on *eve.dat semantics
   - ar10-comipa-dce: initially resource viewer/text validator; full runtime blocked on .EVS semantics and detailed SPT opcode behavior

5. Host integration
   - one launcher engine family tentatively named leaf-legacy or leafavg-legacy
   - explicit game/profile argument rather than archive-sniffing alone
   - app-private saves under files/userdata/<library-key>
   - linked originals stay read-only; overlay packs do not need write access to the original game folder

## Per-game priority

### 1. Shared extraction/resource layer first

This is low-risk and benefits all four games. The milestone was to move the proof extractors/rebuilders into maintained suite tools with synthetic unit fixtures while keeping owner-local disc payloads and full original scripts out of git.

**Implementation checkpoint (2026-12-19):** the first structural slice is now maintained in `tools/leaflegacy.py` plus `tools/leaflegacy_escript.py`, with synthetic coverage in `tests/test_leaflegacy.py`. It implements keyed LEAFPACK, PAK1-v2, AR10, retail KCAPv2, MES indexed rows, To Heart SCN containers/indexed blocks, DCE SPT structural records/entry relocation, and Routes SDT instruction parsing/branch-safe resizing. The maintainer CLI supports archive list/extract and structural validation. Owner-corpus validation passed in memory with zero parse failures: To Heart 993 entries/989 SCN containers/four placeholders/7,943 message entries; Comic Party 1999 57,505 total MES rows (57,495 nonempty) with 10/10 byte-exact MES rebuilds; Comic Party DCE 1,257/1,257 byte-exact SPT rebuilds with 75,765 text records plus 430 choice records; Routes 382 nonzero scripts with 42,195 instructions/23,561 text-bearing rows and byte-exact reassembly. Mutation proofs passed for all four families. Evidence and the reproducible owner-local validator are in `runtime/leaflegacy/evidence/format-layer-0001/`. Remaining binary-layer caveats from that structural milestone: To Heart repacking uses valid but size-inflating literal-only SCN compression, KCAP rewrite proofs emit supported uncompressed members, and original-executable rendering was still unproven at that point; see the later all-family original-engine checkpoint below.

**Implementation checkpoint (translation extraction, 2026-12-20):** `tools/leaflegacy_text.py` now generates local-only production workspaces for all four games under `games/<game>/translation/work/`. The workspaces contain stable row IDs, normalized translator-facing markup, exact raw/engine metadata in `engine-rows.jsonl`, compact logical-passage files, readable per-script context files, script inventories, batch inputs, duplicate-source metadata, initial project/style/brief documents, and a reproducibility validator. Row inventories are Routes 23,561 rows/378 text scripts/202 adaptive batches; To Heart renewal 7,893 rows/974 scripts/168 batches; Comic Party 1999 57,495 rows/10 scripts/231 batches; and Comic Party DCE 76,749 rows/1,247 scripts/307 batches. Batches are capped at 250 rows or 8,000 normalized source characters, whichever comes first. The same tool provides row/id/en Gemini batch ingestion with exact-source duplicate autofill and optional strict markup checking. The extraction audit resolved the sole DCE residual-normalization warning by exposing one unproven ASCII double-quote byte as `{ctrl:22}` while preserving its raw-byte stable row ID; validation now also rejects stale/inconsistent merged translation rows before they can reach pack construction.

**Implementation checkpoint (logical rows, 2026-12-20):** Routes physical `ESC_SETMESSAGE*`/`ESC_ADDMESSAGE*` rows are now coalesced into logical translation passages without changing runtime/overlay row identity. The corpus maps 23,561 Routes physical rows to 20,844 logical rows: 1,938 multi-row logical passages cover 4,655 physical rows, with a maximum of 12 physical rows and 337 normalized source characters per logical row. Batch inputs never split those logical passages; explicit logical metadata is emitted only for multi-row segments, while single-row passages are implicit. The durable draft/merged/CSV and overlay formats remain physical-row-keyed. Comic Party 1999, Comic Party DCE, and To Heart renewal currently validate as one-to-one logical-row corpora. Sanitized owner-corpus evidence is in `runtime/leaflegacy/evidence/logical-rows-0001/`. A follow-up semantic audit confirmed that `ESC_C` is character display control rather than a message clear and that no message-reset/window-reset opcode occurs inside any retail append chain, so ignoring non-text event opcodes while linking translation context is accepted. This completes the translation-production coalescing milestone; it does not implement or validate any runtime rendering path. The headless spike above now covers structured text substitution only, not rendering.

**Implementation checkpoint (original-engine rendering, 2026-12-20):** all four owner-local legacy Leaf families now have narrow original-Windows-executable rendering evidence in disposable staging trees. Comic Party 1999's unmodified retail executable rendered a same-length first-disclaimer CP932 mutation using a reconstructed data-only Disc 2 ISO and a documented `CDUniqueID=0` host initialization state (`original-engine-0001`); this is unmodified-PE evidence but not physical mixed-disc fidelity, and an earlier patched-executable control is retained. Comic Party DCE rendered a same-length `op_0000.SPT` mutation with unpatched PE bytes after reconstructing install filenames (`original-engine-0002`). To Heart renewal's unmodified LVNS3 v3.00 executable rendered a genuine four-byte `英訳` glyph insertion in the first `0001.SCN` message, growing the indexed message block and outer LEAFPACK offsets, using a documented data-only `TOHEART` marker disc for the retail media-presence check (`original-engine-0003`). Routes DVD's unmodified retail executable rendered a genuine four-byte ASCII `[EN]` insertion in the first `00010.SDT` `ESC_SETMESSAGE2` instruction, with subsequent instruction offsets and branch targets remapped and valid uncompressed KCAP payload members (`original-engine-0004`). These are first-message QA proofs, not playthroughs or runtime implementations. Insertion/resizing remains unproven for the two Comic Party engines, physical mixed-disc fidelity remains unproven for Comic Party 1999 and To Heart renewal, and broad script/branch coverage remains unproven for all four.

### 2. To Heart as the second runtime lane

The original plan preferred To Heart as the first end-to-end runtime milestone because early external proof tooling had already booted a mutated archive. The deeper runtime audit supersedes that ordering: Routes now has stronger retail VM evidence and should lead. To Heart remains valuable as the second lane because:

- LVNS3 archives/scripts/assets are validated;
- the unmodified retail original executable now has a narrow first-message inserted-glyph rendering proof (`runtime/leaflegacy/evidence/original-engine-0003/`);
- the game has a comparatively conventional visual-novel loop;
- the renewal v3.00 versus 1997 v1.x behavior gap is bounded and testable.

Use To Heart after the Routes parallel-host shell exists to prove profile separation, archive overlay reuse, Unicode text, image/audio decode, input, save boundaries, calendar/weather behavior, and the headless screenshot harness. Do not promise full parity until the v3.00 differences are tested.

### 3. Routes as the first translation-value runtime target

Routes has the strongest combination of translation value and evidence:

- retail scripts parse exactly;
- branch targets and message boundaries are understood;
- every used retail ESC/event opcode has a corresponding Routes_mini GPL switch case;
- no complete English translation was found in the prior survey;
- assets are old but mostly documented or structurally validated.

The first two implementation milestones are now implemented and owner-validated: the Rust headless boot/overlay spike and the host visual vertical slice (patch 0090, see the 2026-12-20 note above) that composites the first visible message with deterministic screenshot/state evidence. The next milestone is interactive input plus message-window timing/fidelity growth: retail bitmap-font metrics, typewriter cadence, advance/choice input, the bottom message window for ordinary dialogue, transitions, audio, event-object semantics (including the SetBmpParam kinds), and full opcode coverage should grow from that shell rather than from the WA2-specific Godot application.

### 4. Comic Party extraction/tools now, full runtime later

Both Comic Party variants have robust text extraction and reinsertion evidence, but neither has a mapped control/simulation VM. Do not start mass production yet.

If one variant is eventually prioritized, prefer Comic Party DCE as the runtime target unless ownership/content requirements say otherwise:

- its script corpus is larger but parses uniformly;
- voice linkage is strongly validated;
- images are already RGBA CZ10 rather than palettized/masked triplets;
- audio is Ogg rather than CD audio plus mu-law WAV;
- external patch prior art exists for the DCE Windows executable.

That does not make DCE easy: .EVS remains a hard blocker, and 115 distinct SPT opcode kinds were observed. The original 1999 release still matters as a simpler reference and for comparing shared scenario structure, but building two Comic runtimes is not a good use of effort.

### 5. Original-executable patching is a QA side path, not the product runtime

The byte-exact no-op rebuild proofs support producing private binary-patch artifacts for owner-local Windows QA. That can help translators before the mobile runtime exists, especially for DCE. It is not a substitute for a Kotohako runtime:

- original executables are Windows/DirectX-era binaries;
- the Android launcher does not execute them;
- original font/encoding constraints make English presentation poor or incomplete;
- archive resizing and compression behavior still require per-engine original-runtime testing.

Use this side path only for private validation, never as the public translation-pack distribution model.

## Translation-pack integration design

### Extraction output

Add engine-specific exporters that emit the existing suite translation tables:

- source-ja.jsonl
- draft-en.jsonl
- professional-en.jsonl
- merged-en.jsonl
- translation.csv

Keep the same merge priority as the other projects: professional override, then machine draft, then fallback behavior. Use Gemini 4 Neon for production and QA according to the project rule.

Raw extraction rows must preserve engine structure in metadata while presenting clean Unicode source text to the model. CP932 bytes, byte offsets, instruction indices, voice indices, and original control sequences belong in metadata or local-only debug files, not in the model-visible text unless they are needed as explicit markup tokens.

### Stable row IDs

Use deterministic IDs that survive re-extraction:

| Game | Recommended row ID shape | Important grouping/metadata |
|---|---|---|
| To Heart | toheart:<scn-name>:<message-index> | script name, block/instruction offsets, message-control mode |
| Comic Party 1999 | comic99:<mes-file>:<entry-index> | voice filename, trailing metadata presence, event-file pairing |
| Comic Party DCE | comipa-dce:<spt-file>:<record-sequence> | voice tuple/index, choice record linkage, script-entry marker |
| Routes | routes:<sdt-file>:<instruction-or-message-index> | SET/ADDMESSAGE2 grouping, append parameter, choice/text-extension type |

Routes row coalescing is now implemented as a translation-production layer rather than a second runtime identity scheme. `logical-rows.jsonl` contains a schema/header row plus every multi-row `ESC_SETMESSAGE*`/`ESC_ADDMESSAGE*` logical passage; single-row passages are implicit because the physical-row files already represent them. The logical ID is the stable ID of the anchor physical row. Batch inputs carry `logical_id`, role, index, size, and anchor-only `logical_source` for multi-row passages, and the batch planner treats each logical row as indivisible. Ingestion strips those batch-only fields, while durable translation rows and runtime overlays remain keyed by the individual physical instruction rows. This preserves scene/sentence context for Gemini without introducing split/merge ambiguity into reinsertion or overlay resolution.

### Markup contract

Normalize engine markup into explicit tokens before language production:

- DCE text uses a proven case-insensitive ASCII markup channel: r is a line break; l/n/s select 40/24/16 px text modes; w+digits is a wait; k/q re-arm kinsoku pull-back; b/c are dead legacy commands. These must become explicit control tokens rather than translatable letters.
- DCE percent substitutions are typed and now semantically known: %f0 family name, %f1 pen name, %f2 given name, %f3 circle name, and %f5 current-speaker vocative. Uppercase %F forms are runtime-identical to lowercase %f forms. Preserve the exact substitution index and validate count/order.
- Comic Party 1999 r, w200, and %f/%F sequences remain corpus-observed control markers until the older renderer is proven; preserve them with the same strict validator even though their semantics are not yet claimed.
- Routes backslash controls and ruby markup should become explicit control/ruby tokens rather than being flattened destructively.
- DCE private bytes f040-f044 map to exact glyphs: long-dash rule, eighth note, filled heart, wave-dash rule, and sweat drop. Represent them as explicit glyph tokens in source/translation rows, with documented Unicode or image fallbacks in the runtime.
- click/wait/page-clear controls become control tokens rather than being translated.

Validators must check placeholder counts/types, control-token ordering where order matters, maximum measured line width using the target font, and row-ID completeness. Do not use CP932 byte length as the English acceptance limit when the runtime overlay uses a Unicode font; measure rendered width instead. Original-engine compatibility exports have an additional DCE constraint: ordinary insertion consumes text strictly as two-byte CP932 units, so Latin/digit display text must be fullwidth there even when the runtime-overlay edition uses normal proportional Unicode Latin.

### Pack payload model

Prefer runtime text/image overlays over rebuilt proprietary archives. The host-side v1 format is now implemented in `tools/leaflegacy_pack.py` as a deliberate extension of the unified `kotohako-language-pack` zip format:

    {
      "format": "kotohako-language-pack",
      "format_version": 1,
      "engine": "leaf-legacy",
      "profile": "kcap-routes",
      "game": "routes-dvd-jp",
      "language": "en",
      "version": "0.1.0",
      "date": "2026-12-20",
      "source": {
        "required_files": [
          { "path": "SDT.PAK", "size": 0, "sha256": "<owner-local original hash>" }
        ]
      },
      "payload": {
        "text": "text/en.jsonl",
        "images": "images/",
        "fonts": "fonts/",
        "qa": "reports/"
      },
      "leaf_legacy": {
        "text_format": "leaflegacy-text-overlay-v1",
        "token_format": "leaflegacy-normalized-markup-v1",
        "source_archive_sha256": "<owner-local original hash>"
      },
      "files": [
        { "path": "text/en.jsonl", "size": 0, "sha256": "<payload sha256>" }
      ]
    }

The text payload is uncompressed JSONL inside the zip. Its first row is a `leaflegacy-text-overlay-v1` header; each subsequent row contains the stable row ID, kind, English target, translation status, normalized-source SHA-256, and a compact engine key (`archive`, `member`, `container`, `script`, `locator`, plus the profile-specific instruction/message/record fields). It deliberately does not carry original source prose, raw text, raw hex, voice/script payloads, or parameter literals copied from the game.

Edited image overlays use `images/index.jsonl` (`leaflegacy-image-overlay-index-v1`) with archive/member/frame/layer keys, pack-relative PNG/WebP filenames, dimensions, and hashes. Optional fonts live below `fonts/`; optional QA reports live below `reports/`.

Maintainer commands:

    python3 tools/leaflegacy_pack.py build GAME --version VERSION --images IMAGES --fonts FONTS --reports REPORTS
    python3 tools/leaflegacy_pack.py validate PACK.zip --source-root /path/to/owner-local/game-sources
    python3 tools/leaflegacy_pack.py inspect PACK.zip

The builder consumes `merged-en.jsonl` and `engine-rows.jsonl`, first rejects a merged file that is stale or inconsistent with the deterministic merge of source/draft/professional rows, requires exact row ordering plus consistent engine metadata, omits untranslated rows, rejects source-identical rows and malformed/unknown tokens, rejects duplicate engine-resolution keys, verifies the copied source archive against the extraction report, emits deterministic zip ordering/timestamps, and immediately revalidates the artifact. Validation checks zip traversal/duplicate paths, file/count/size limits, manifest schema, language-payload consistency, payload hashes, text schema, duplicate engine-resolution keys, profile-specific engine key fields, image hashes/dimensions including lossless WebP, forbidden original-text fields, and optionally the owner-local source archive hash. The implementation and owner-local four-game probe evidence are in `runtime/leaflegacy/evidence/overlay-pack-0001/`.

Current runtime consumption is deliberately narrower than the pack format. The Rust headless Routes spike can read an already-extracted `text/<language>.jsonl` with the same row shape and substitute structured UTF-8 text at a member/instruction/string key, but it does not mount or validate the complete zip manifest, enforce source hashes/language, lower normalized markup tokens, render text, consume image/font/report payloads, or support the other three profiles. Android `LanguagePack.java` does not yet accept `engine: leaf-legacy`; zip installation, rollback, runtime resolution, image overlays, and rendering remain future work.

The important architectural points are:

- packs contain translations, replacement/edited overlays, fonts, manifests, and reports;
- packs do not contain original scripts, original archives, or complete extracted game assets;
- the runtime resolves overlay rows/images by stable archive/member/instruction keys at load time;
- linked originals can remain read-only because installation writes only app-private overlay data;
- rollback means removing overlay files, not restoring mutated proprietary archives.

Archive rebuilds remain useful as a compatibility export for private original-engine QA, but they should be generated locally and should not be the normal public pack artifact.

### Required launcher pack-system delta

The current Android LanguagePack implementation is archive/loose-file replacement infrastructure, not yet a runtime-overlay system. As of the post-0057 implementation it accepts engine values nscripter, bgi, and kirikiri; treats .arc/.xp3 as archive payloads; permits image overlays; copies payload files into an app-owned game directory; and creates .orig backups before replacement. That model is correct for the existing engines but should not be reused unchanged for legacy Leaf.

A leaf-legacy implementation needs these explicit changes:

1. accept engine leaf-legacy and require a profile field such as lvns3-toheart or kcap-routes;
2. accept structured text payloads such as .jsonl or a versioned binary equivalent, plus fonts and small metadata files, rather than only archives/images;
3. treat the presence of the profile text payload as the required payload;
4. store the validated pack in app-private language-pack storage without copying it into the original or copied game directory;
5. pass the selected pack directory to the leaf-legacy runtime at launch;
6. support linked originals because no original file is modified;
7. verify required source archive names, sizes, and hashes before enabling the pack, since row/instruction keys are edition-sensitive;
8. preserve the existing staging, path-validation, zip-bomb, duplicate-path, atomic-replace, and rollback discipline.

This is a deliberate extension of the unified kotohako-language-pack manifest, not a separate one-off pack format.

### Graphics workflow

Do not bulk-export every CG or sprite for translation. Inventory only text-bearing graphics:

1. decode candidates to PNG through the validated format decoders;
2. identify text-bearing images manually or with OCR assistance;
3. create edited PNG/WebP overlays at the same canvas size unless the runtime supports safe scaling;
4. key overlays by archive, member, and frame/layer where multi-frame formats require it;
5. let the runtime substitute overlays after archive lookup and before rendering.

This avoids writing LF2/GRP/CZ10/BJR encoders for the Android runtime. Encoders are only needed for the optional original-engine binary-patch path.

### QA gates

Before mass Gemini production for a game:

- extraction must reproduce the documented row counts within an explained normalization delta;
- no-op parse/rebuild tests must pass on synthetic fixtures and owner-local data;
- a translated row must render through the intended runtime overlay path;
- at least one deterministic boot-to-dialogue screenshot/state proof must exist;
- line-width and markup validators must run on the complete merged-en.jsonl;
- a small stratified Gemini 4 Neon QA sample must pass before batch scale-up.

For Comic Party 1999/DCE, the first gate is not language quality but playability: map enough of the event/simulation VM to prove that a translated line can be reached and rendered.

## Legal and provenance boundaries

- Never commit owner-local disc images, installed game trees, original scripts, or complete extracted assets.
- The AQUAPLUS GPL source drop is useful evidence, but it warns that released source does not binary-match retail products. Retail behavior remains authoritative.
- If GPL Routes_mini/ToHeart2 code is copied rather than used as a reference, the resulting runtime work must be treated under the applicable GPL terms. Prefer a clean suite-owned implementation informed by behavior unless copyleft reuse is a deliberate decision.
- toheart-nx and lvns3-decomp are extremely useful references, but no redistribution-ready license was identified in the prior audit. Do not copy them into the product until licensing is clarified.
- xlvns contains BSD-like language but also restrictive redistribution/permission language. Treat it as a format reference, not a republishable runtime base.
- External translation patches can be compatibility references. Do not import their text into Gemini output or packs without an explicit license/permission decision.

## Recommended implementation order

1. ~~Promote the four archive/script proof scanners into tools/leaflegacy with synthetic tests and owner-local integration modes.~~ Done in the format-layer checkpoint.
2. ~~Implement normalized extraction JSONL for To Heart and Routes first; then Comic Party 1999 and DCE.~~ Done for all four games in `tools/leaflegacy_text.py`; owner-local re-extraction validation passed.
3. Implement the shared archive/resource layer and leaf-legacy profile detection in a host branch. In progress: KCAPv2/LZSS/SDT parsing exists in Rust; image resources, profile detection, and host integration remain.
4. ~~Build the Routes minimal SDT spike and overlay-text proof.~~ Done as the deterministic headless Rust boot documented above; visible rendering is not part of this milestone.
5. Use that spike to prove the parallel native host shell, then carry the same shell back to the To Heart LVNS3 profile.
6. ~~Define the leaf-legacy pack manifest/version.~~ Done for host tooling in `tools/leaflegacy_pack.py`; implement Android launcher install/rollback only after the runtime can consume packs.
7. Produce a small Routes pilot batch, validate rendering and QA, then scale.
8. Start Comic Party VM reverse engineering only after the shared extraction/resource layer is in place.

## Open technical questions

- Exact LVNS3 v3.00 renewal differences from the better-documented 1997 v1.x line.
- Exact APC playback cadence plus font/effect timing behavior; APC frame payload decoding itself is now validated.
- Whether the parallel native Rust host can reuse enough ethornell-rs mobile scaffolding without inheriting BGI coupling; this is the purpose of the first host spike.
- Comic Party 1999 *eve.dat opcode semantics, simulation variables, and message invocation.
- Comic Party DCE .EVS program semantics and the exact meaning of the 115 observed SPT opcode kinds beyond the validated text/branch subset.
- Broader original-engine acceptance beyond narrow first-message proofs. To Heart renewal accepted a four-byte inserted-glyph SCN/LEAFPACK rebuild using valid literal-only compression, and Routes accepted a four-byte inserted SDT instruction with branch retargeting in an uncompressed-member KCAP rebuild. Comic Party insertion/resizing remains unproven, and even the passing lanes lack broad playthrough/size-equivalent-compression evidence. This matters only for the optional Windows QA side path, not for the preferred runtime-overlay pack model.

The screen color fade lane closed on 2026-12-22 as patch 0111 (evidence: `runtime/leaflegacy/evidence/screen-fade-0001/`). ESC_FB now renders with retail's stateful bak/target buffers: FB(255) flashes the screen and a following FB(128) restores the exact prior scene, held fade targets persist until a background redraw, and the two-call EOprFB structure adds two loop cycles to the wait so zero-frame flashes are visible. Remaining: backlog/save/system UI, video, skip-mode input, Android packaging.

The skip-mode input lane closed on 2026-12-22 as patch 0112 (evidence: `runtime/leaflegacy/evidence/skip-mode-0001/`). Both retail skip inputs now work: held ctrl-skip fast-forwards text, timed waits, stops, WAITFRAME and SEW through the exact GPL poll expressions, while the effect families (character fades, background transitions, ESC_FB, WAITCHAR) end early on G_SKIP with interrupted fades settling at their armed deadlines -- SETSHAKE/WAIT/TWAIT/MW stay atomic because the GPL polls have no skip escape. The already-read model tracks the retail ScenarioFlag bitfield in memory (per-scenario rows, block bits set at text opcode entry); read-skip mode seeds bAlreadyRead per job, force-clears at choice presentation and click-cancels without unsetting the in-flight message. Empirical validation over the retail boot: full ctrl-skip compresses the ~9300-frame montage plus text to frame 2917 with the residue exactly in the atomic waits; read-skip on a first playthrough correctly skips nothing (cross-playthrough persistence belongs to the save lane). Regression gates byte-exact at 10508/13204 frames. Hosts feed skip input through ll_set_skip_input; the Godot shell maps Ctrl and F5. Remaining: backlog/save/system UI, video, Android packaging.

The backlog/save/system-state lane closed on 2026-12-22 as patch 0114
(evidence: `runtime/leaflegacy/evidence/save-system-0001/`). The already-read
ScenarioFlag bitfield now persists in the byte-exact retail save_99.sav shape
(1000 scenarios x 512 bits, 64,000 bytes) with the exact GPL write-point
ordering, so read-skip progress survives sessions — the 0112 dependency.
Save slots capture the full interpreter/scene/window state and restore
byte-identically at stop edges and choices; retail .sav interop is documented
impossible by format (version-locked raw struct dumps). The backlog implements
the GPL 100-page ring with exact continuation semantics plus the modal
backlog_mode viewer (suspension, 15-line walk-back, line-wise scrolling,
down-past-bottom/cancel exit). Regression gates byte-exact at 10508/13204
frames. Remaining: system-UI interactivity (strip buttons mouse + config),
video. Android packaging is substantially delivered as of 2026-12-22 (patches
0116/0117/0118, commits 0d61cb4/0ef8d22/1c329b1): the ffi cross-builds for
both Android ABIs, the Godot mono host exports as kotohako-leaflegacy.aar
through the runtime/leaflegacy/android tooling, the launcher has detection/
dispatch/process isolation/save-transfer integration, and the device proof
on VM2 boots Routes end-to-end — montage, text advance, choice selection,
app-private 64,000-byte save_99.sav persistence, and the critical
--main-pack two-project coexistence mechanism. The remaining Android leg is
the full launcher-integrated APK device pass (build-economics blocker
documented in runtime/leaflegacy/android/README.md), touch-accessible save
UI (system-UI lane), and the gamepad device checklist.
