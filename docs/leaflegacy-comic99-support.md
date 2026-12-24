# Comic Party PAK1-v2/MES generation: eve.dat VM recovery and parse-level support

Status: eve.dat VM table recovery **complete** (2026-12-22) with the
Kusari-standard corpus proof: **915/916 entries parse end-to-end and
2,947/2,947 branch targets land exactly on instruction boundaries** across
all ten heroine programs. Implemented in `tools/leaflegacy.py`
(`parse_eve`, `parse_eve_entry`, `eve_branch_targets`, `EVE_OPCODE_WIDTHS`,
`EVE_BRANCH_OPERAND`). Python suite green; comic-party-1999 extraction
validation unchanged (57,495 rows). Runtime-crate integration is NOT in this
lane — parse-level tooling and documentation are the deliverable, per the
mission scope.

## 0. The Renewal-edition correction (read first)

The premise that `D:\Devin\game-sources\Comic Party Renewal` is the
1999-generation adult re-edition is **wrong about the media content** —
that folder contains the DCE edition:

1. The ISO volume label is literally `COMIPA_DCE`.
2. `disc1/SETUP.INI` brands `ComiPaDCE` by AQUAPLUS installing `ComiPaRT.exe`
   plus `*.ar1` archives, the five `*.EVS` programs, `EventFile.TBL`/
   `EventLable.TBL`, `JIS.TBL`, `TYPING.TXT`, and the `.V` MPEG videos.
3. `COMIPART.EX_` string-references only `.ar1`/`.evs`/`.tbl` names. A scan
   of the first 40 MiB of the ISO finds **zero** `.MES`/`.PAK` member names
   and 1,257 `.SPT` names — the DCE script corpus.
4. The existing `games/comic-party-dce/` extraction workspace already sources
   its inputs from `Comic Party Renewal/disc1/BIN/` — correct inputs all
   along; only the folder *name* is misleading.

Consequences:

- **The true Renewal Package edition (2003-06-19, 18+, PAK1-v2/MES) is not in
  the source library as a distinct artifact.** What we physically own for the
  MES generation is the 1999 original (`Comic Party/installed-voice` —
  Comic.exe 510,976 bytes, sha256 prefix `078ca1c5`). The Renewal Package
  edition is documented as a content-identical reissue of the 1999 game with
  a 32-bit installer; even if acquired, the event.pak payload is expected
  byte-identical.
- **The PAK1-v2/MES runtime campaign is correctly the "1999" campaign**, and
  the existing `games/comic-party-1999` extraction workspace is the complete
  extraction scope. No new workspace needed; no Renewal-MES delta exists
  because no distinct Renewal-MES media exists in the library.
- The user's mission ordering (MES generation before DCE) stands; only the
  edition label changes.

## 1. Recovery method and evidence chain

Two independent evidence layers, then the corpus proof — same standard as
the Kusari lane.

### 1.1 Binary archaeology (Comic.exe)

Jump-table scanning of the retail binary found the usual MSVC jump-table
candidates, including a byte-indexed dispatch at file 0x132e8 (byte table
VA 0x415940, 114 slots indexed 0..113, byte 0x40 = invalid, feeding a
65-entry handler jump table at VA 0x41583c). **Initial analysis wrongly
attributed this to the eve.dat VM.** Ghidra decompilation of the actual
interpreter `FUN_00413e40` (recovered through the REA MCP in-session) proved
otherwise:

- The eve.dat interpreter is a **compiled switch over the raw u32 opcode
  value** with cases up to 701 — not a table dispatch. Ghidra's own listing
  confirms `JMP dword ptr [EDX*0x4 + 0x41583c]` at 0x413ee5 belongs to the
  switch lowering for the *dense* opcode region; the sparse cases
  (300/315/500/600/700…) compare-and-branch individually.
- The VM state object layout is visible in the decompilation:
  instruction pointer at `param_1 + 0x9f218` (u32* into the entry),
  entry base at `param_1 + 0x9f21c`, script variables at
  `param_1 + idx*4 + 0x97518`, global flags at `DAT_0051ec28`,
  choice result at `param_1 + 0x94ea0`, text-mode state at `param_1 + 0x94d98`.
- Branches write `pc = base + target*4` — **branch operands are word indices
  inside the current entry**, which is exactly what the corpus proof
  validates.
- `case 0x143` (opcode 323) loads heroine event files through
  `event.pak`/`%seve.dat` (`wsprintfA` with `PTR_s__seve_dat_0046c7b0` and
  the heroine-name table `PTR_DAT_0046c7b8`) — **the cross-file event system
  is bytecode-visible**, the binding layer between heroine programs.
- The second byte-indexed dispatch family (file 0x143ab / VA 0x415ae0 /
  39 dense entries) remains unattributed — plausibly the sim-side or
  system-screen VM. Future work (phase C7).

### 1.2 Empirical corpus validation (the strongest layer)

Parsing all 916 entries in the ten heroine eve.dat files with the recovered
width table (`runtime/leaflegacy/evidence/comic99-eve-0001/corpus-proof.json`):

- **915/916 entries parse end-to-end with zero unknown opcodes.**
- **2,947/2,947 branch targets land exactly on instruction boundaries** —
  the signature-level proof. One wrong width anywhere desynchronizes the
  stream and branch targets fall mid-instruction; perfect alignment across
  ~3k branches in 915 entries is statistically decisive.
- The single failure (comeve.dat entry 10) is **unreferenced** — no call
  opcode in the corpus targets entry 10, its stream uniquely violates the
  opcode-101 zero-width shape exactly once in 12,908 corpus uses (`101,1236`
  where 1236 is a mes row), and it is the only entry in the corpus opening
  with opcode 71. Documented as a game-data anomaly (dead or mis-compiled
  original content), not a table defect.
- Text-display correlation: opcode 51 (EV_MSG) carries 56,562 immediate
  operands; 50,672 are large values of which **45,912 are valid row indices
  of the paired heroine .mes file** and the rest are small numeric constants
  (the opcode doubles as push-immediate for arithmetic contexts — both uses
  share the same encoding because the print system consumes the value
  contextually).
- 90 distinct opcodes exercised of the ~93 the table covers.

## 2. The opcode table

Widths counted case-by-case from the decompilation's pc-advance pattern.
Names are semantic assignments from handler behavior; confidence is marked
per row. Unknown-but-mapped FUN_ helpers are named by their observable
effect in the decompilation. The full pseudocode is preserved in
`runtime/leaflegacy/evidence/comic99-eve-0001/rea-evidence-bundle.zip`.

### System/control-flow family

| op | name | width | semantics (evidence) |
|---|---|---|---|
| 0 | EV_END | 0 | full display cleanup, return from interpreter |
| 20 | EV_CHOICE | 1+N | N-way choice: reads count then N string-row ids, menu display, result to +0x94ea0 |
| 21 | EV_JZ_CHOICE | 2 | if choice-result == a: jump word b |
| 30 | EV_JMP | 1 | unconditional jump word a |
| 31 | EV_CALL | 1 | call entry a in current heroine file (pushes frame) |
| 32 | EV_CALL2 | 2 | call with argument |
| 33 | EV_LOOPCALL | 1 | frame-manipulating call variant (loop control) |
| 34 | EV_CALL3 | 2 | frame-pushing call variant |
| 35 | EV_RET | 0 | pop frame, return |
| 36 | EV_PUSHRET_JMP | 1 | store continuation then jump a |
| 323 | EV_EVENTJMP | 3 | if vars[a]==b: load heroine eve file by index and call entry c — cross-file event binding |
| 71 | EV_WAIT_END / frame-end | 0 | entry-terminator family (paired with trailing 0) |
| 111 | EV_END2 | 0 | entry-terminator variant |
| 500 | EV_1F4 | 0 | sets +0x94cc8 flag (92 uses) |
| 501 | EV_1F5 | 0 | sets +0x94ccc flag (31 uses) |

### Variable/flag family

| op | name | width | semantics |
|---|---|---|---|
| 16 | EV_SETGLOBAL | 2 | global[a] = b (DAT_0051ec28 shared flags) |
| 4 | EV_FLAG_INC | 2 | global[a] += b clamp 100 |
| 5 | EV_FLAG_DEC | 2 | global[a] -= b clamp 0 |
| 6 | EV_FLAG_INC1 | 1 | global[a] += 1 clamp 100 |
| 7 | EV_FLAG_DEC1 | 1 | global[a] -= 1 clamp 0 |
| 300 | EV_SETVAR | 2 | vars[a] = b |
| 301 | EV_SETVAR2 | 2 | vars[a] = b (shares case-300 tail; possible alias/sim-side distinction) |
| 302 | EV_VAR_ZERO | 1 | vars[a] = 0 |
| 303 | EV_VAR_INC1 | 1 | vars[a] += 1 clamp 100 |
| 304 | EV_VAR_DEC1 | 1 | vars[a] -= 1 clamp 0 |
| 305 | EV_VAR_INC | 2 | vars[a] += b clamp 100 |
| 306 | EV_VAR_DEC | 2 | vars[a] -= b clamp 0 |
| 63 | EV_3F | 2 | param+0x94cd4[a] = b (persistent/save-slot-ish var space) |
| 64/65 | EV_40/EV_41 | 1 | write engine state dwords |

### Conditional-branch family (all width 3: var, value, target-word)

| op | name | jump condition |
|---|---|---|
| 315 | EV_CMP_EQ_JMP | vars[a] == b |
| 316 | EV_CMP_NE_JMP | vars[a] != b |
| 317 | EV_CMP_LE_JMP | vars[a] <= b |
| 318 | EV_CMP_GE_JMP | vars[a] >= b |
| 319 | EV_CMP_GT_JMP | vars[a] > b |
| 320 | EV_CMP_LT_JMP | vars[a] < b |
| 451–469 | object-compare family | comparisons against the FUN_00441960 object/stat system (DAT_0051ea38); subencoded by exact opcode |
| 470–475 | object-compare 2-operand family | width 2 variants |
| 480–485 | counter-compare family | compare FUN_004405e0 counter against a, jump b |

### Text/display family

| op | name | width | semantics |
|---|---|---|---|
| 51 | EV_MSG | 1 | display/push mes row a — 56,562 uses, the dominant opcode |
| 54 | EV_MSG_VAR | 1 | display mes row vars[a] |
| 55 | EV_MSG_WAIT | 1 | message with wait flag variant |
| 100 | EV_TEXTMODE | 1 | +0x94d98 = a; text display mode control — 34,226 uses |
| 101 | EV_TEXTCLEAR | 0 | clear text window state — 12,882 uses |
| 102 | EV_66 | 0 | text system op (2 uses) |
| 40 | EV_SCENE_BEGIN | 1 | scene setup, loads scene/background a (FUN_0041a8a0) — 1,752 uses, the standard entry prologue |
| 41 | EV_SCENE2 | 3 | scene display with params |
| 42 | EV_SCENE3 | 4 | scene display variant |
| 43/44 | EV_2B/EV_2C | 0 | scene system ops |
| 45 | EV_2D | 3 | scene op with params |
| 46 | EV_2E | 2 | scene op with flag |
| 47 | EV_2F | 1 | sets interpreter-local flag |
| 50 | EV_32 | 0 | message-window system op |
| 52/53 | EV_34/EV_35 | 0 | text-window ops (78/460 uses) |
| 60 | EV_3C | 0 | cleanup + screen refresh — 2,323 uses |
| 61 | EV_LOADSCENE | 2 | scene load + transition — 2,373 uses |
| 62 | EV_3E | 2 | scene load variant + fade — 1,689 uses |
| 66 | EV_42 | 2 | same body as 0x3e |
| 70 | EV_46 | 0 | graphics op (FUN_00433f00) |
| 72/73 | EV_48/EV_49 | 0 | graphics ops |
| 76 | EV_4C | 0 | sim-mode dispatch on engine state (296 uses) — the mode-switch machinery |
| 77 | EV_4D | 0 | cleanup + sim-mode reinit — 296 uses |
| 78/79 | EV_4E/EV_4F | 1 | graphics ops with parameter |
| 80 | EV_50 | 1 | conditional graphics op |
| 81 | EV_51 | 0 | graphics op |
| 90 | EV_5A | 1 | timed wait/frame control (FUN_004460f0) |
| 91 | EV_5B | 1 | same with variable operand |
| 110 | EV_6E | 1 | display-system op (FUN_00421300) — 1,794 uses |
| 112 | EV_70 | 1 | display-system op — 1,169 uses |
| 113 | EV_71 | 0 | terminal cleanup — 1,087 uses |
| 600 | EV_258 | 1 | FUN_00416910(param, a) — display/event op |
| 601 | EV_259 | 0 | FUN_00442e40 system op |
| 700 | EV_2BC | 0 | scene/counter arithmetic |
| 701 | EV_2BD | 1 | +0x94d98 = a (text-mode variant) |

### Low-numbered system ops (1-15)

Small counts; sound/music and counter machinery: op 1 FUN_00422570
(sound?), 2/3 counter inc/dec on DAT_0051eaa0, 8-11/14/15 object-system
ops on DAT_0051ea38. Rarely used (3-16 uses each).

## 3. Semantic reading of the stream shape

The recovered table makes the dense small-integer motifs readable:

- `40,scene / 70 / 101` — standard scene-open prologue: load scene, graphics
  op, clear text window.
- `51,row / 100,mode` — print message row, set text mode (the pairs dominate
  the stream — choreography alternating with text).
- `61,6,3` — scene-load with transition params.
- `300,var,val` + `315,var,val,target` — the sim-state variable machinery:
  affection/flag variables written then tested for route branching.
- `21,choice,target` triplets after a `20` choice menu — branch-per-option.
- `71/111 + trailing 0` — entry terminators.

## 4. What remains (honest gaps) — updated after the C4 execution lane (2026-12-23)

1. ~~Execution semantics are mapped but not proven behaviorally.~~ **CLOSED
   in phase C4** — the headless execution lane ran the full corpus:
   913/914 runnable entries execute end-to-end (92,448 instructions,
   13,861 emitted text lines) with zero unknown opcodes, zero
   pc-misaligned, and zero jump-out-of-range across all ten heroine
   programs. 79 distinct opcodes exercised behaviorally. Evidence:
   `runtime/leaflegacy/evidence/comic99-exec-0001/`.
2. ~~The object-compare family (451-485) subencoding~~ **CLOSED** — one
   FUN_00441960 decompile pass resolved the three-way result mapping
   (`0` equal / `1` object greater / `2` object smaller — `2 - (param <
   obj)`), and the per-opcode jump conditions are now implemented and
   behaviorally exercised in-corpus (452/453/458/459/460/461 plus the
   470/480 families). 451/470/16/54/91/323 have zero corpus uses and
   remain decompilation-mapped only (implemented but not behaviorally
   exercised — no corpus input reaches them).
3. ~~mes metadata pairs~~ **CLOSED in phase C8 (2026-12-24)** — the
   "8-byte metadata pairs" reading was a misparse. FUN_004163f0's three
   u32 tables are per-row: offsets, **text byte lengths** (the retail
   copy length, NUL terminator included), and **voice-string byte
   lengths**. The row data region span is exactly text+voice contiguous
   (corpus proof: 57,505/57,505 rows exact, zero exceptions), and the
   voice bytes are a NUL-terminated ASCII voice.pak member name embedded
   in the row itself (`asa05001.wav`) — the lone-NUL empty string for
   unvoiced rows. 7,548/57,505 rows are voiced; 7,548/7,548 names
   resolve byte-exactly against the retail voice.pak inventory (100%,
   zero misses). Retail copies the voice string into the interpreter
   object at +0x14 and plays it through the waveOut voice channel
   (FUN_00421e10 → voice.pak) when the voice-enable config flag
   DAT_00520874 is set. Evidence: `evidence/comic99-voice-0001/`.
4. **The second dispatch family** (VA 0x415ae0/0x415a44) attribution.
5. **The sim systems** — calendar/schedule/stats/shop — are native in
   Comic.exe; the bytecode only choreographs events. **C4 boundary
   discipline**: opcodes 76/77 (sim-mode dispatch/reinit), 490
   (FUN_00416630 native-screen master dispatch: save/load/config/backlog/
   cgmode/schedule-edit/stat-screens), the object-system mutations 8-15,
   and the scene/graphics/audio choreography opcodes are stubbed-with-
   state per the pia-radish policy — invocation recorded, execution
   continues with the neutral outcome. Native sim screens remain C6 scope.
6. **comeve.dat entry 10** — behaviorally confirmed dead data: it is the
   only entry in the corpus that fails to parse, and nothing in the
   corpus calls it. Booting it directly fails visibly with the documented
   opcode-1236 anomaly.
7. **Heroine file-index table** — **CLOSED (new finding)**: the
   COMIC99_HEROINE_STEMS order is positionally solved and corpus-validated
   as the reverse of the binary's string-block address order: com0/miz1/
   min2/yu3/eim4/aya5/asa6/rei7/chi8/iku9/kuh10/ban11. Evidence: op-32/34
   cross-file calls are near-exclusively self-calls; the entry-count lower
   bound at each constrained index admits exactly one assignment (file5
   needs ≥121 entries — only aya at 123 fits; file2 ≥107 — only min at
   111; file1 ≥105 — only miz at 109; file7 ≥69 — only rei at 70; file8
   ≥76 — only chi at 81). Indices 3/4/6/9/10/11 are never targeted
   in-corpus; their filling follows the same structural order. kuh/ban
   have no event.pak members and are unreachable.
8. **Boot model honesty**: retail boots heroine programs from the native
   sim loop with sim state (date/schedule/flags) live; the headless lane
   boots entries directly with zeroed sim state. Two entries (miz56,
   rei10) hit instruction budgets because their loop exits depend on sim
   state the native loop would have written — the documented sim-handoff
   boundary, not an execution defect. Frame-end at the root frame is the
   correct ADV-slice termination: retail would return to the sim loop.

## 5. Container/image/audio assessment (unchanged from scoping)

- PAK1-v2 container: parse/write byte-exact in tooling; runtime needs the
  Rust streaming reader. Multiple independent .pak files with per-subsystem
  routing.
- Images: palettized .grp/.c16/.msk triplets — extraction-decoded, runtime
  port needed.
- Audio: 22,050 Hz mono 8-bit mu-law WAV voice (trivial LUT decoder);
  sound.pak mixed mu-law/PCM16.
- Text: GDI MS Gothic + private bitmap glyphs f040-f044; proportional pack
  font path from Routes applies.
- Video: book.ani/yoshi.ani unexamined (tiny — plausibly animation scripts).

## 6. Execution roadmap (updated with actuals)

This lane ran ~4.5 agent-hours including the binary archaeology. The REA
MCP turned phase C1+C3 (table + semantics) from an estimated 5-9 h into
~1.5 h — the decompilation did in one query what manual stub disassembly
could not.

| Phase | Deliverable | Est. time | Status |
|---|---|---|---|
| C1+C2+C3. VM recovery | opcode widths + semantics + corpus proof | — | **DONE** |
| C4. Headless eve interpreter | execute heroine programs driving mes row keys; scene/choice/branch execution with stubbed display | 2–3 h | **DONE (2026-12-23, ~2 h actual)** — patch 0128, full-corpus behavioral sweep green |
| C5. Visual/audio slice | grp/c16/msk compositing, mu-law voice, text geometry | 2–4 h | **DONE (2026-12-23, ~3.5 h actual incl. rebase-switchover rework)** — patch 0134, real scene frames rendering green; see §8 |
| C6. Sim systems | calendar/stats/schedule/shop native reversing | 4–6 h | highest risk — stub log gives exact invocation census (76/77 ×296, 490 ×116 in-corpus) |
| C7. Second-dispatch attribution | the 0x415ae0-family VM | 1–3 h | |
| C8. mes metadata + voice linkage | the 8-byte row metadata | 0.5–1 h | **DONE (2026-12-24, ~1 h actual)** — row-embedded voice member names; corpus proof 7,548/7,548 hits, zero misses; VM emits VoiceStart semantic ops |
| **Total to playable** | | **~8–14 h remaining** | |

ADV-only fallback caps at C4+C5 (~4–7 h). The scoping plan's original
4.5–8.5 h estimate for the whole 1999 lane was optimistic; corrected
expectation is 14–21 h total (4.5 spent), dominated by the native sim
screens.

## 7. Regression evidence

- Python suite: green including the eve tests (`tests/test_leaflegacy.py`
  EveTests — structural parse, width-table shape, choice variable length,
  branch extraction, corruption rejection).
- `python3 tools/leaflegacy_text.py validate comic-party-1999`: ok,
  rows=57,495 scripts=10 batches=231 — unchanged.
- Kusari/Routes: untouched (no runtime-crate contact, no patch series
  contact — leaflegacy.py addition is additive-only).
- Evidence bundle: `runtime/leaflegacy/evidence/comic99-eve-0001/` —
  corpus-proof.json + rea-evidence-bundle.zip (the full Ghidra session
  including the 44 KB interpreter decompilation).


## 8. Phase C5 — the visual/audio ADV slice (2026-12-23, patch 0134)

The display composition layer reversed from the same Comic.exe decompile
program, implemented in the leaflegacy crates and proven by headless host
execution rendering real scene frames.

### 8.1 The reversed display architecture

- The screen is 640x480 palettized. Images load through three object
  constructors: FUN_004100f0 (background/event base layer at object
  +0x150), FUN_004462a0 (the +0x10c slide-in cel), FUN_00448720 (bustups —
  the same loader plus the .msk companion into object +0x68). Member names
  are wsprintfA-formatted against the character stem table at
  PTR_DAT_0046c7b8 — byte-verified as the heroine table extended with NPC
  rows: com/miz/min/yu/eim/aya/asa/rei/chi/iku/kuh/ban/suz/mak/ota/onn
  (indices 0-15; the remainder repeats the DAT_00518a74 sentinel).
- op-40 EV_SCENE_BEGIN (FUN_0041a8a0) loads Back.pak bgNN.grp; the
  0x13-0x15 family resolves bgNN_M.grp time-of-day variants against
  DAT_0051d260 (zeroed headless → variant 0). Special-case remaps require
  DAT_00512164==1 && DAT_00512140==3 — sim state, never true headless.
- op-41 EV_SCENE2 (FUN_0041aa70) / op-42 EV_SCENE3 (FUN_0041bc00) load
  EventCG.pak stemNN_M.grp — character/scene/variant operands direct.
  The character-2 && DAT_0051ef34!=0 variant remap family is implemented
  (case 5→1, 7→+4, 9→2, 0xb/0xd/0x13→+2).
- op-61/62/66 bustup loads (FUN_00416070) resolve (character, scene) into
  the bustup variant: the op-63 persistent space +0x94cd4[character] wins
  when nonzero, otherwise the per-character sim-state switch — case 1
  FUN_00420a50, case 3 FUN_00420ab0, case 4 FUN_00420ad0, case 10
  FUN_00420aa0 time-of-day resolutions, cases 2/5-8 the location-scan
  table logic. Zeroed-sim headless paths documented per case in
  comic99scene.rs. Transitions FUN_00415be0 (slide-in for op-61) /
  FUN_00415d80 (crossfade for 62/66) collapse to final composited state
  headless — composition content faithful, animation intermediates the
  documented approximation boundary.
- op-600 (FUN_00416910) ending-CG pairs: stem20_0/20_1 general,
  min20_0-3 split on DAT_0051ef34, rei12_0/1, iku03_0/1 — every name
  byte-verified present in the retail EventCG.pak.
- op-70/72/73/78/79 palette effects (FUN_00433f00/00433f40/00434020):
  retail interpolates the 8-bit hardware palette toward black/white/
  natural (FUN_0043b600/0043b6a0 per-entry stepping); the compositor
  models the equivalent framebuffer-level effect.
- op-1 FUN_00422570 is a sequence-position stepper (music/sequence state,
  not direct playback); op-112 queues sound.pak pcm_NN.wav through the
  waveOut chain; op-110 is the MCI music command channel.

### 8.2 What renders (the proof)

- leaflegacy-formats grp.rs: positional-v2 GRP + C16 palette + inverted
  MSK alpha decode — the extraction-reference port, cross-checked against
  the retail loader chain. mu-law G.711 decode byte-exact against python
  audioop.ulaw2lin across all 256 inputs. RIFF/WAV inspection for the
  sound/voice corpora.
- leaflegacy-vm comic99scene.rs: the compositor — layer model, resolution
  logic, ending-CG pairs, screen effects; 640x480 RGBA composite output.
- leaflegacy-vm mesvm.rs: the EveVisualOp contract — visual/audio opcodes
  emit semantic operations instead of stubbing (the C4 stub surface is
  the exact work list closed).
- leaflegacy-comic99-visual proof binary: boots heroine entries, replays
  the op stream against the real Group1 pak set, captures PNG frames +
  hash evidence. Evidence runtime/leaflegacy/evidence/comic99-visual-0001/
  — 39 runs, 91 hashed captures: asaeve entry0 renders the bg08
  convention-hall background with asa01_1/02_1/03_1 bustup cels
  compositing positionally with correct alpha-masked edges (visual-verified
  coherent artwork; horizontal-neighbor mean luminance delta 7.6 vs the
  ~85 noise baseline); the ending-CG probe renders heroine pairs for
  indices 2/6/7/9 with both layers composited.
- Voice: decode-layer proven (mu-law members at 22,050 Hz mono format-7,
  correct durations); playback mixing is the FFI host contract (not in the
  headless proof scope). The row-metadata voice linkage stays C8 —
  presence/decode is proven, linkage is not asserted.

### 8.3 Honest residuals (C5 follow-ups)

1. **op-63 persistent-override input**: the visual op stream does not
   carry variable-space writes, so bustup resolution always sees
   persistent_override=0. Corpus-dominant path is correct; entries where
   op-63 matters resolve to a different (also-valid) variant — recorded in
   bustup_resolution.path. Fix is a small mesvm plumbing addition.
2. **Deep-entry visual coverage**: op-41/42/45/46/600 sit behind sim-state
   branches the zeroed-sim headless boot does not reach in-corpus. The
   composition paths are proven through direct probes + unit tests +
   byte-verified naming, not through corpus-boot captures. Behavioral
   corpus coverage of those ops arrives naturally with the C6 sim state.
3. **Animation intermediates**: slide/crossfade/brightness steps are
   final-state-collapsed — correct for frame proof, not a frame-timing
   recreation.
4. **Text plate geometry**: the proof renders text in a proof-level
   plate approximation (proportional font path reused); retail's exact
   message-window chrome (frame.pak message window art + text-mode
   layout state machine) is presentation fidelity not yet implemented.
5. The a/b/c/d bustup animation sub-frame family (asa01_1a-d.msk triplets)
   is inventory-known but unwired — lip/eye animation cels.

## 9. Phase C6 — the sim-state execution layer (2026-12-24)

The raising-sim reversing and the execution-coherent state model. The
headless lane now carries the sim state the bytecode choreography reads
and writes, the op-8-15 object mutations execute with exact retail clamp
semantics, and sim state feeds the FUN_00416070 bustup resolution —
closing the documented C5 deep-entry residual at the resolution layer.

### 9.1 Reversing method

Full-program Ghidra decompilation export of the retail Comic.exe
(sha256 078ca1c5…) through the REA MCP — 1,914 functions to local disk
(decompile_all), then systematic reading of the sim-side function
families. The export-first workflow replaced the per-function query
round-trips of the C1/C5 lanes and is the method recommendation for
future native reversing lanes.

### 9.2 The central architectural finding: op-76/77 are NOT sim screens

The C4/C5 documentation characterized op-76/77 as 

## 9. Phase C6 — the sim-state execution layer (2026-12-24)

The raising-sim reversing and the execution-coherent state model. The
headless lane now carries the sim state the bytecode choreography reads
and writes, the op-8-15 object mutations execute with exact retail clamp
semantics, and sim state feeds the FUN_00416070 bustup resolution —
closing the documented C5 deep-entry residual at the resolution layer.

### 9.1 Reversing method

Full-program Ghidra decompilation export of the retail Comic.exe
(sha256 078ca1c5…) through the REA MCP — 1,914 functions to local disk
(`decompile_all`), then systematic reading of the sim-side function
families. The export-first workflow replaced the per-function query
round-trips of the C1/C5 lanes and is the method recommendation for
future native reversing lanes.

### 9.2 The central architectural finding: op-76/77 are NOT sim screens

The C4/C5 documentation characterized op-76/77 as "sim-mode dispatch /
native sim screen drivers." The decompilation proves this wrong in a
load-bearing way:

- **op-76 (EV_4C)** dispatches one of seven directional **wipe-out
  transition animations** (FUN_0044fd20/0044fc40/0044fda0/0044fee0/
  00450020/004500b0/0044fbb0) selected by the engine mode byte at
  interpreter+8. Each is a 9-step directional wipe (horizontal/
  vertical/blinds variants) animating the screen toward the mode
  boundary — pure presentation choreography, no gameplay logic.
- **op-77 (EV_4D)** resets the bustup/cel layer state (interpreter
  +0x11c/+0x120 zeroed, the +0x94cd0 double-buffer flip), then
  **re-randomizes the wipe selector** through the retail LCG
  (FUN_004511c0: state = state*0x343fd + 0x269ec3, result (state>>16)
  & 0x7fff; the mode byte becomes rng % 6) and plays the wipe-in
  animation family.

The actual sim gameplay screens are the **op-490 sub-dispatch** tree:
FUN_00416630 switches sub-case 0..0x31 into ~50 screen-class constructors
(save/load/config/backlog/cgmode/schedule-edit/stat-screens/shop/
parttime). Those are the interactive native screens, and they remain
recorded-never-implemented per the record-vs-implement discipline.

### 9.3 The sim is scripted choreography, not a schedule table

The day loop FUN_00408e00 is a hardcoded event-choreography tree
switching on DAT_0051d260 (the date/period index, 0..~11) with
hand-coded FUN_00416600 event-viewed checks (`obj + (entry + heroine*200)
*4 + 0x955d8 == 0` — the per-entry viewed bitfield) and FUN_00413830
event triggers. Event binding is scripted into the binary, not data-
driven. The player-facing schedule editor exists as artwork/screen
classes but its outcomes feed the same hardcoded tree. This is the
opposite of the DCE generation's EVS table-driven model.

### 9.4 The sim-state inventory

Recovered state, all byte-verified against the retail binary:

- **DAT_0051ea38 object block** — the raising-sim state object. The
  compare array at +0x1f0 is a 15-slot dword array (FUN_00441580 scan
  bound) of heroine-affection/story-progress stats — the op-451..485
  compare inputs. FUN_00441960 three-way compare: 0 equal / 1 object
  greater / 2 object smaller (`2 - (value < obj)`).
- **Stat training dwords** +0x44/+0x48/+0x4c/+0x54 — incremented by
  op 8/9/11/10 through FUN_00432c60 with cap 99. Retail clamp shape:
  `if cap - amount < *slot { *slot = cap } else { *slot += amount }`
  — exact-boundary hits add without clamping.
- **Money** +0x70 — op 14 (FUN_00440610) adds with cap 9,000,000;
  op 15 (FUN_00440630) pre-caps the operand at current money then
  subtracts floor 0 through FUN_00432c90.
- **DAT_00470010 counter thresholds** — byte-exact [0, 30, 500, 1000,
  2000, 4000, 8000]; FUN_004405e0 returns the highest index whose
  threshold is below the object count (the op-480..485 input).
- **DAT_0046c248 location scan table** — byte-exact 21 entries
  [2,3,4,5,6,7,8,44,46,50,51,54,55,56,57,58,61,62,97,98,102]; the
  bustup resolution scans +0x94e9c against it.
- **DAT_004727c0 schedule-pay table** — byte-exact 16 money amounts
  (19500..184400); op-700 adds table[schedule_slot + daytype*8] to
  money. The selection indices are native-screen state.
- **DAT_00470030 init table** — object slot 0 initialized to 10, the
  rest zero (the retail cold-start state).
- **DAT_0051d260 date/period + DAT_0051d264 secondary** — seeded into
  script variables 0/1 at event entry (FUN_00413b60: +0x97518/+0x9751c).

### 9.5 Time-of-day bustup resolution — the full FUN_00416070 switch

The C5 zeroed-sim resolution is now the zero-input special case of the
full per-character switch, driven by live sim state:

| char | resolution | zero-input result |
|---|---|---|
| 1 | FUN_00420a50: date in {0,1,5,6,7}→1, {8..11}→3, else 2 | 1 |
| 2 | special-location scan→4; else date≤6→7; else 3-locflag | 7 |
| 3 | FUN_00420ab0: date in [2,5]→1 else 2 | 2 |
| 4 | FUN_00420ad0: (6<date)+1 | 1 |
| 5 | loc==9: date≤5→4 else 5; else date≤5→1; date>6→3-locflag; else 2 | 1 |
| 6 | op65 flag→4; special-loc→5; date<7→1 else 2 | 1 |
| 7 | date≤6→1 else 2 | 1 |
| 8 | loc==0x2f/special/0xf→1 else 5 | 5 |
| 10 | FUN_00420aa0: 2-(date<6) | 1 |
| others | 1 | 1 |

Plus the post-switch adjustment: character 2 with variant < 5 and the
op-64 mirror nonzero → variant += 6.

### 9.6 What is implemented vs recorded

Implemented (execution-coherent, feeds control flow or resolution):
- `Comic99SimState` — the object compare array, stat/money dwords,
  date/period, location, with exact retail clamp/compare semantics
  (crates/leaflegacy-vm/src/comic99sim.rs). Unit-tested against the
  reversed clamp shapes.
- op 8/9/10/11/14/15 object mutations execute in the VM, emitting
  `SimStatMutation` visual-stream events with post-write values.
- op-700 money-write with the byte-exact schedule-pay table (zero-index
  selection modeled; the selection is native-screen state).
- Sim-state injection: `EveVmConfig.sim_state` seeds script variables
  0/1 and the object compare array at boot; the proof binary exposes
  `--sim-date/--sim-location/--sim-date-secondary/--sim-object`.
- FUN_00416070 bustup resolution reads the live sim state in the
  compositor; the zeroed-sim C5 paths are byte-exact preserved as the
  zero-input special case (regression-proven).
- op-76/77 corrected to the wipe-transition model with the retail LCG
  re-randomization; emitted as `SimModeWipeOut/In` events.

Recorded, never implemented (native interactive screens):
- The op-490 sub-dispatch tree (~50 screen classes: save/load/config/
  backlog/cgmode/schedule-edit/stat/shop/parttime). These are interactive
  native UI with cursor/animation state — the record-vs-implement
  boundary. Their construction/dispatch is documented; their pixel-level
  reimplementation is future interactive-host scope, not headless scope.
- The hardcoded day-loop event-choreography tree (FUN_00408e00) — native
  master orchestration, not bytecode. Documented; not reimplemented.

### 9.7 Evidence and regression

Evidence `evidence/comic99-sim-0001/` (gitignored, local-only):
- **Regression gate**: zeroed-sim asa-entry0 no-font captures hash-match
  the frozen C5 evidence byte-exact (`9b9a3af8…`/`0d0d1ed0…`/`f7621baf…`
  series) — the refactor preserves the zero-input resolution exactly.
- **Sim-driven rendering**: `--sim-date 8` switches the bustup resolution
  to `sim-case-6-date8-loc0` variant 2, rendering asa01_2/02_2/03_2
  (the autumn/winter outfit family) with distinct frame hashes — coherent
  artwork visually verified. This is the C5 deep-entry residual closed
  at the resolution layer.
- **Behavioral op-8-15**: yu-e38 fires op-11 (stat_d += 2) in-corpus.
  Most static occurrences sit behind sim-state branches (the documented
  zeroed-sim handoff boundary); the fired cases prove the execution path.
- **Corpus static census** (byte-verified against the C4 census): op-76
  ×296, op-77 ×296, op-490 ×116 — matching the documented counts exactly;
  op 8-15 ×132 total static occurrences across the heroine programs.

### 9.8 Honest residuals (C6 follow-ups)

1. **The op-490 interactive screens are not reimplemented** — they are
   the true remaining cost center (the roadmap's estimate holds). They
   are interactive native UI requiring the host input/presentation loop,
   not headless execution. Recorded at the dispatch level.
2. **op-700 schedule-slot selection** is native-screen state; the
   zero-index pay is modeled. Full fidelity requires the schedule-editor
   state machine.
3. **The day-loop tree** (FUN_00408e00) is documented but not executed —
   it is the native master loop the host would drive, sequencing days
   and triggering events. A headless day-loop skeleton is future scope.
4. **Object-write opcodes beyond 8-15**: the object compare array
   (+0x1f0) is written by native sim systems (affection progression),
   not by any eve opcode — the array is read-only from the bytecode's
   perspective. Injecting values through `--sim-object` is the correct
   model of "the native loop wrote these between events."
5. The item/skill record tables (DAT_00472b00 family — doujinshi item
   inventory with stride 0x68) are inventoried but their gameplay
   semantics (which items affect which stats) are not fully mapped.

## 10. Phase C8 — the voice linkage (2026-12-24)

The last open question of the mes generation: how script text rows tie to
the voice.pak mu-law members. The answer turned out simpler than every
hypothesis the earlier lanes carried — and it simultaneously corrected a
structural misreading of the MES container itself.

### 10.1 The mechanism — rows literally embed voice filenames

FUN_004163f0 (the retail row-read, re-decompiled in the C6 export) copies
row bytes using THREE parallel u32 tables indexed by row: offsets at
`piVar2[1+row]`, **text byte lengths** at `piVar2[count+1+row]`, and a
third value at `piVar2[2*count+1+row]`. The C4 lane read tables 2+3 as
opaque "8-byte metadata pairs" and concluded they were NOT copy lengths
because neither field correlates with the string length. That conclusion
was wrong in a subtle way: the second table IS the text copy length —
including the NUL terminator — and the third table is the byte length of
a SECOND NUL-terminated string embedded in the row data immediately
after the text: the voice.pak member filename (`asa05001.wav`), or the
lone-NUL empty string (length 1) when the row is unvoiced.

The retail runtime path: FUN_004163f0 copies the voice string into the
interpreter object at +0x14 and sets +0x118 when it is nonempty;
FUN_00415eb0 (the EV_MSG print path) then calls FUN_00421e10(+0x14) when
the voice-enable config flag DAT_00520874 is set — the waveOut voice
channel open against voice.pak with the embedded member name. Voice
playback is gated on the user's voice-enable config; the LINKAGE is
unconditional row data.

### 10.2 The corpus proof (signature-level, same standard as the eve lane)

`evidence/comic99-voice-0001/comic99-voice-corpus-proof.json`:

- **57,505/57,505 rows** across the ten heroine .mes files have row data
  spans EXACTLY equal to text-length + voice-length, contiguous, zero
  exceptions — the structural signature proof. One wrong assumption
  about the layout desynchronizes every row; perfect contiguity across
  57k rows is statistically decisive.
- **7,548 rows carry a voice member name; 7,548/7,548 resolve
  byte-exactly against the retail voice.pak member inventory — a 100%
  hit rate with zero misses.** 49,957 rows carry the empty voice string
  (correctly silent).
- Member naming is heroine-stem prefixed: asa/aya/chi/com/rei/miz/yu
  direct, eim→`ei` (with one `e07` family), iku→`ik`, min→`mn` — the
  same compression the bustup stem table shows.

### 10.3 Implementation

- `leaflegacy-formats mes.rs`: corrected parser — three parallel tables,
  span-exactness validation (a corrupt length table now fails parse
  rather than silently misreading), `row_voice()` exposing the embedded
  member name. The old metadata-pair view is retained as deprecated
  (text_length, voice_length) for evidence-chain source compatibility.
- `leaflegacy-vm mesvm.rs`: `EveTextLine.voice_member` records the
  linkage per emitted line; the VM emits `EveVisualOp::VoiceStart {
  member, row }` at the print of every voiced row — the semantic
  operation the host audio layer consumes, mirroring the retail
  waveOut-channel choreography. The voice-enable config gate is host
  presentation policy, not execution semantics.
- `leaflegacy-comic99-visual` proof: voice evidence now records the
  PROVEN linkage — voiced/unvoiced row census, resolution misses (zero),
  and mu-law decode probes of the emitted members.

### 10.4 Behavioral evidence and regression

`evidence/comic99-voice-0001/`: zeroed-sim asa-entry0 boot emits
VoiceStart for rows 1/20 (`asa05001.wav` 905 ms, `asa05002.wav` 812 ms —
22,050 Hz mono mu-law format-7, pcm hashes recorded), 29 unvoiced rows
correctly silent, zero resolution misses. The capture hashes byte-exact
match the frozen C5/C6 regression series (`9b9a3af8…`/`0d0d1ed0…`/
`f7621baf…`) — the voice wiring is additive-only against the visual
slice. Rust suite green (39+39), python suite green (100 tests).

### 10.5 Honest residuals

1. The voice-enable config gate (DAT_00520874) and the waveOut mixing
   are host presentation — the headless slice records the linkage, the
   FFI host contract owns playback policy.
2. Voice playback ducking/stop choreography (FUN_004220b0 close,
   FUN_00422490 — e.g. on text-mode transitions) is documented at the
   function level but not modeled in the semantic op stream; the ADV
   slice's VoiceStart-only stream is the linkage assertion, per-line
   exclusivity matches retail's single voice channel.
3. The python extraction tooling treats rows as opaque spans — text+voice
   travel together, so roundtrip byte-exactness is preserved unchanged.
   A future translation reinsertion lane must rebuild the row span as
   translated-text + original-voice-bytes (the voice tail is invariant
   under translation).
