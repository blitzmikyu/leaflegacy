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
3. **mes metadata pairs** narrowed but unproven: FUN_004163f0 shows rows
   are copied by an explicit byte length read from a third u32 table —
   the retail row-extraction does NOT use the 8-byte metadata pairs as
   copy lengths. Empirically both fields are small odd-dominant values in
   1..120 with no correlation to string lengths, character counts, or row
   spans across 57k rows; they are plausibly voice-group/voice-index or
   display-timing pairs. Uninterpreted — C8 scope.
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
| C8. mes metadata + voice linkage | the 8-byte row metadata | 0.5–1 h | narrowed in C4: not copy-lengths; voice-group/index or display-timing hypothesis |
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
