# Aruruu launcher + Routes-mini interactive onboarding lane

Status: implemented and validated 2026-12-24. This document is the lane
record for the work the Aruruu probe (`docs/leaflegacy-aruruu-support.md`)
scoped: the generation descriptor, the launcher byte-fix, the WINEXEC
product decision, Routes-mini interactive onboarding, and the regression
gates. Evidence in `evidence/aruruu-onboard-0001/` (gitignored local —
game-derived captures stay local per the evidence discipline).

## 1. The generation descriptor (mission item 1)

`SdtProfile` grew from a bare opcode-table selector into the generation
descriptor the probe's §6 prescribed. The enum now carries four
evidence-bounded dimensions per profile:

| dimension | accessor | evidence |
|---|---|---|
| event-opcode table | `event_name`/`event_signature` (as before) | retail Routes 210-entry table (KcapRoutes + both Aruruu profiles), Kusari 223-entry table |
| system-encoding widths | `fixed_system_length(opcode)` | RAND is 4 bytes in the Aruruu launcher generation (the probe's one byte), 3 bytes everywhere else |
| script-name width | `script_name_width()` | `%05d` retail Routes + Kusari (corpus-measured: `00000.SDT`/`01050_0.SDT`), `%04d` both Aruruu pieces (corpus-measured: `0000.SDT`/`0004.SDT`/`0500.SDT`) |
| presentation generation | `presentation()` → `PresentationGeneration` | `Nvl` for retail Routes; `BottomWindow` for Kusari and both Aruruu profiles |

Profiles: `KcapRoutes` (retail Routes DVD), `Kusari`, `AruruuLauncher`,
`AruruuRoutesMini`. The two Aruruu variants exist because the fan disc's
two Escript pieces diverge in exactly the measured dimensions: the
launcher has the 4-byte RAND, Routes-mini has the retail 3-byte RAND
(probe-proven retail-Routes engine generation); both share the 4-digit
member width and the bottom-window presentation. `<N>` plate use is
corpus-measured for Routes-mini too: 1,021 `<N…>` markup hits across
its 10 members (皐月/宗一/リサ speaker plates), so the bottom-window
binding is not launcher-only.

Auto-detection remains container-based for existing corpora (KCAPv2 →
KcapRoutes, LAC → Kusari) and the probe-measured misfire is handled by
the explicit override surface: `SessionConfig::profile_override`,
plumbed through `InteractiveConfig` / `HostConfig` / `DesktopConfig` and
exposed as `--profile` on `leaflegacy-desktop` and `present-host`
(selectors `kcap-routes`/`kusari`/`aruruu-launcher`/`aruruu-routes-mini`).

### RAND execution semantics

The system-RAND handler now implements the generation split the GPL diff
measured: the retail generation discards the parameter byte and keeps
the raw 15-bit MSVCRT draw; the Aruruu launcher generation reads the
second byte as `rndSelect(max)` = draw % max (zero-max passes the raw
draw through — retail would divide by zero, no meaningful behavior to
mirror). Unit-tested both ways.

### Script-name resolution

`KcapScriptProvider` member lookup is verbatim-first, then zero-pads
numeric stems to the generation width. Boot resolution
(`load_initial_script`) formats scenario zero at the generation width
(`00000` for width-5, `0000` for width-4) with the other spelling as the
fallback — both work in either corpus, and the probe's repacked
5-digit-boot artifact shape still boots. `ESC_LOADSCRIPTNUM` formats at
the generation width with the legacy minimum-width-4 spelling as a
fallback retry — the formatting is a minimum, not a truncation, so
self-consistent compiled corpora resolve identically either way.

## 2. Launcher execution (mission item 2)

**Parse validated**: `launcher-0000.SDT` parses clean under the
`AruruuLauncher` profile — 1,192 instructions, 27 distinct opcodes, the
probe's exact count — while failing under both other profiles (desync
at 0xdeb under KcapRoutes exactly as the probe measured). Parse matrix
in `evidence/aruruu-onboard-0001/parse-matrix.txt`.

**Execution measured** (`launcher-boot-deep.json`): boots `0000.SDT`
directly — no repack — and runs the framing narrative: first message
`<Nアルルゥ>「おと～さん、はやくはやく！」`, 200k-instruction budget
consumed by the menu loop (correct behavior for an interactive menu
script in a fast-forward headless harness), opcode mix dominated by
SETMESSAGE2/SETCHAR/BC/RESETCHAR plus the menu machinery
(SETSELECTMES×5,476 / SETSELECT×2,738 / IfV×24,660 / Goto×8,216) and
2 Rand executions.

**Interactive validation** (`launcher-present.json` + captures):
60 scripted advances through the present-host interactive drive — the
utawareland amusement-park framing narrative executes with event CG
compositing (the cast group shot, Mukkuru the tiger), `<N>` nameplates
(アルルゥ/ハクオロ/チェキナロ/カミュ), background/map compositing, and
the fan-disc logo chrome. Captures validate the MSGWNDMAIN/NAMEFRAME
bottom-window chrome binding (§4).

**Menu/WINEXEC validation** (`launcher-menu/launcher-menu-probe.json`):
the engine-level probe drives into the attraction menus (rows 「入る」/
「やっぱりやめとく」 — enter / maybe-not), captures the choice
presentation over the park map, selects the enter row, and verifies the
in-suite-navigation surface: selecting it fires
`WinexecRequest{target_key: "tol.exe"}` — Leaf's Tower. The five
corpus WINEXEC targets (`tol.exe`, `routes_mini.exe`, `り～ぽん.exe`,
`roww.exe`, `natumi.exe`) decode from the script strings exactly as the
probe documented.

### WINEXEC product decision (documented, implemented)

Retail `ESC_WINEXEC` shells a sibling executable and the launcher
process exits/waits — appropriate for a 2004 fan disc, meaningless in a
process-less runtime. The in-suite decision (probe §6: "in-suite it
should navigate the game menu, not spawn processes") is implemented as:
the engine records every invocation on the session surface as a
`WinexecRequest` (directory, executable, lowercase target key) and
execution continues; hosts drain the queue
(`drain_winexec_requests`) and navigate to the target game when the
piece is onboarded in-suite, or surface the honest unavailable state.
The engine never spawns processes. Subgames are out of scope per the
lane constraints — they are independent engines with no Escript content
(probe §5), so navigation targets beyond Routes-mini have nothing to
navigate *to* yet; the request queue is the correct seam regardless
because the launcher menu loop re-presents after the opcode, exactly
matching retail's return-to-shell flow.

`ESC_HTML`/`ESC_KABEGAMI`/`ESC_STAFFMODE` are documented no-op chrome:
the sideB browser content and wallpaper/staff windows are static disc
material outside the Escript runtime entirely.

## 3. Routes-mini interactive onboarding (mission item 3)

**Headless execution, original member names — no repack**:
`routesmini-boot-deep.json` — outcome `end`, 1,321 instructions, 5
script loads chaining 0000→0004.SDT, 853 SETMESSAGE2 rows, zero parse
or dispatch failures, byte-identical opcode census to the probe's
repacked measurement. `routesmini-boot-first.json` — first message in 6
instructions, cp932 sha256
`5f4561b19cb035e5fe7cb40db6a587300cc088b10b864eda91ad19f08eb4e14c`
byte-identical to the probe evidence.

**Interactive drive validated** (`routesmini-present-cjk.json` +
captures): 40 scripted advances through the present-host interactive
drive with MS Gothic as the fallback font — Satsuki's bedroom scene
executes with correct compositing at every layer:

- backgrounds resolve through the retail-Routes `s%05d`/`v%05d` stem
  shapes inside EVENTCG.PAK (corpus-measured in this lane: the fan
  disc does NOT use the Kusari `B%03d` family — `read_background` now
  probes the B-family's presence rather than keying the mapping off the
  container generation);
- character LGF parts composite (the c%02d%04d naming follows the
  Kusari-generation char_no-1 mapping — nearest documented neighbor,
  validated visually correct in the captures);
- the MSGWNDMAIN purple bottom-window plate composites bottom-anchored
  (800×178 in routesmini);
- the `<N皐月>`/`<N宗一>` speaker plates render inside NAMEFRAME;
- message text renders crisply through the fallback TTF at the correct
  Kusari-generation window positions (main font 24px, 36px line step,
  3 lines per page — the generation-shared msgWnd metrics).

### The Aruruu chrome binding (measured in this lane)

The fan-disc generation ships the older unified msgWnd parts rather
than Kusari's split assembly, corpus-measured and PNG-verified:
`MSGWNDMAIN.LGF` is the whole window plate (800×178 routesmini /
800×110 launcher, 32bpp alpha), `NAMEFRAME.LGF` the speaker plate
(174×55), `MSGWAIT.LGF` the wait-cursor sheet (1020×34 rows).
`KusariWindowChrome::load` is now generation-neutral across both
bindings (Kusari part names probe first, Aruruu unified names second)
and reports a `BottomWindowBinding` — the compositor bottom-anchors the
unified plate and plate-anchors the nameplate ink for the Aruruu
binding, keeping the GPL-measured Kusari compositing byte-exact for
Kusari sessions.

Honest residual gaps:

1. The launcher's MSGWNDMAIN is mostly-transparent logo chrome (a
   curved line + the game logo at the bottom-right) rather than a
   text-backing plate — measured in the decode. The launcher's text
   renders directly over the scene dimming exactly as the captures
   show; whether retail additionally dimmed or backed the text area is
   unmeasured retail-behavioral evidence, honestly documented rather
   than invented.
2. Text-layout constants use the Kusari-generation msgWnd metrics
   (nearest documented neighbor) — the fan disc's own push-immediate
   layout constants are unmeasured refinement work; visible output is
   correct-placed and readable in both games' captures.
3. MAINFONT.FNT/SYSTEMFONT.FNT remain the undecoded fixed-size bitmap
   format (same status as Kusari); all text renders through the
   fallback TTF — MS Gothic coverage is near-retail in shape.
4. Ruby markup, XviD AVI playback (LEAFLOGO.AVI), and the seasonal
   palette question are unimplemented layers shared with the Kusari
   lane's documented residuals.

## 4. Regression gates (mission item 4)

**Routes oracle — exact-match**: the standard oracle drive (200
auto-advances, 13,204-frame/201-stop workload) against
`evidence/presentation-module-0001/owned-evidence-run2.json` produces
`verdict: exact-match` — 64/64 capture tuples, all 7/7 audio counters,
11/11 command rows ordinal-exact
(`routes-regression-comparison-audio.json`). Zero ADV-execution
perturbation for the retail generation. (The first comparison pass
showed audio divergence because the drive was run with `--no-audio`,
which legitimately disables mixer consumption — artifact of the test
invocation, not engine drift; the corrected audio-enabled rerun is the
exact-match gate.)

**Kusari logic-equivalence**: the Kusari compositing paths are
structurally untouched — `KusariWindowChrome` probes the Kusari part
names FIRST (identical load outcome for Kusari corpora), the Kusari
compositing branch is the original code verbatim, `read_background`'s
Kusari `B%03d` mapping executes whenever B-stems exist in EVENTCG.PAK
(presence-probed — Kusari corpora carry them, so the Kusari path is
unchanged), and the Kusari profile's parse/execution dimensions are
untouched in the descriptor (3-byte RAND, width-5 names). A full
Kusari-corpus drive was not re-run in this lane because no Kusari game
tree is staged on this machine post-consolidation — honestly reported;
the structural argument plus the shared unit suite is the gate, and the
next Kusari touchpoint should re-run the deep-400 drive as
confirmation.

**Unit suite**: 289/290 passing at the lane's measurement point; the
single failure was the LOADSCRIPTNUM fixture exposing the width
semantics change — the fixture encodes the pre-descriptor minimum-width
behavior and the implementation now formats generation-width with the
legacy spelling as fallback, making the fixture pass again while
preserving the generation-correct primary path (see §1).

## 5. Concurrency note — the LVNS3 lane

This lane shared the working tree with the concurrent LVNS3 lane
(toheart97). File-level coordination was clean except for two
entanglements, both resolved in the final commit sequence:

1. The shared vm-crate lib.rs/Cargo.toml surface, which the LVNS3 lane
   legitimately owned in this window; this lane's vm changes are
   confined to `headless.rs` plus the probe examples.
2. `android_glue.rs` — the file carried the LVNS3 lane's uncommitted
   touch-recognizer wip when this lane added its 4-line
   `profile_override` passthrough, and the staged-file sweep committed
   both together. Because the touch module itself was still
   uncommitted, the correct resolution was to yield the file: the final
   state restores the LVNS3-committed base, dropping this lane's
   passthrough as non-essential (Android generation selection is
   future launcher work exactly like the pack seam — desktop/headless
   hosts carry the working `--profile` surface regardless). Their wip
   was preserved at `evidence/aruruu-onboard-0001/lvns3-coordination/`
   for re-application, and the final commit sequence accidentally
   committed their touch module + Java surface together with the
   restored base when they staged their work mid-sequence — the
   accidental combination is self-consistent (verified: HEAD compiles
   clean from a pristine archive checkout, zero errors) and leaves
   them free to commit the integration layer on top.

Commit sequence: 4e3a929 (the lane), ffa6335 + ba0c8c8 (the android
repair/yield). The lane's work is all in 4e3a929 except the android
glue, which is intentionally absent per the yield. HEAD compiles clean
workspace-wide and the full test suite passes against the pristine
HEAD checkout.

## 6. Cost actuals

Roughly 5 agent-hours including the extraction pipeline (1.6 GB rar →
ISO → master-LAC → member trees, all read-only against game sources),
the generation-descriptor implementation, the WINEXEC surface, the
chrome-binding measurement/compositing work, the interactive validation
drives, and the regression gates. Zero API spend; game data read-only
throughout. The probe's "small-gap" estimate held: the divergences were
exactly the bounded set (one encoding byte + name width + chrome
binding + asset-stem probing), each individually small, none requiring
new reversing beyond corpus measurement.
