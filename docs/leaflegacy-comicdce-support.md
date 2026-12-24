# Comic Party DCE AR10/SPT generation: opcode-table recovery and headless interpreter

Status: D1+D2 complete (patch 0127), phase **D3 EVS semantics recovery
complete — commit-gate verdict GO** (2026-12-23, patch
`0129-leaflegacy-comicdce-evs-semantics.patch`), and phase **D4 the visual
ADV slice complete** (2026-12-24): headless execution rendering real scene
frames at the C5 standard — backgrounds, event cels, pose bustup stacks
with correct alpha composition, text plates — hash-chained capture evidence
in `evidence/comicdce-visual-0001/`; see §8. D3 milestone: 1,620/1,620 EVS
records parse exactly, 1,620/1,620 event selections resolve through the
(row,col)->TBL binding to members existing in SCRIPT.AR1, the evs-handoff
boundary is eliminated. Earlier milestone: SPT opcode table recovery
**complete at the Kusari evidence standard**
and the D2 headless interpreter **delivered** (2026-12-23, patch
`0127-leaflegacy-comicdce-spt-execution.patch`). **1,257/1,257 scripts parse
end-to-end; 3,447/3,447 branch targets across the widened control-flow family
resolve to non-sentinel entry-table slots; zero unknown opcodes in every
executed scene.** Boot validation: retail scene scripts execute through the
recovered semantics — text display with voice/speaker linkage, entry-table
branching, choices with behaviorally-proven correct branch selection, and an
honest EVS handoff boundary. Routes regression byte-exact (first-choice
15,124 instructions, 33/33 captures hash-identical, 33/33 frame-identical
against the 0126 chain). Python suite green. EVS sim VM remains phase D3 per
the mission's commit-gate discipline.

## 1. Recovery method and evidence chain

This is the first leaf-legacy lane with **zero GPL source coverage** — the
aquaplus GPL drop contains nothing of this generation. Three independent
evidence layers agree, same standard as the Kusari/comic99 lanes.

### 1.1 Binary archaeology (COMIPART.EX_, the primary source)

`COMIPART.EX_` (958,464 bytes, SHA-256
`7727099654980b35700dc816acc94f7df785fca2b54cd6c9d57683d3ab44d5e0`) is the
installed-compressed retail executable. Ghidra analysis through the REA MCP
(~2 hours of lane time including the full interpreter decompilation — the
comic99 lane's acceleration factor held):

- **The SPT interpreter is `FUN_0044ba60`** — a compiled switch over the raw
  u32 opcode value, cases 0..139 plus the special-cased 99999. The function
  executes **exactly one opcode per call** and returns a completion flag
  (`local_95`): wait-family opcodes re-poll across pump frames rather than
  blocking. This is the console-generation execution model — fundamentally
  different from SDT's run-to-blocking-instruction loop.
- **VM state layout** (the `this` object): instruction pointer in words at
  `+0x1c`, word-stream base at `+0x10`, entry-byte-offset table at `+0x28`,
  entry count at `+0x34`, call-stack vector at `+0x38/+0x3c/+0x40`, event
  row/col indices at `+0x20/+0x24`, voice/sound channel selectors at
  `+0x44/+0x48`, execution state at `+8` (4 = native screen active,
  7 = timed wait, 8 = unlock-wait, 9 = end), skip-mode flags at
  `+0x4c/+0x54/+0x58-+0x61`.
- **Branch semantics proven at the binary level**: cases 0x0b/0x0c and the
  compare family compute `pc = (entry_table[target] >> 2) - 1`, after which
  the shared function epilogue increments pc by 1 — net effect lands exactly
  on `entry[target]/4`. Branches are **entry-table indices**, never byte
  offsets, exactly as the extraction lane inferred. `FUN_0044eb10` is the
  shared jump helper implementing the identical computation.
- **The loader `FUN_0044eb40`** reads script members from SCRIPT.AR1
  (string `"script.ar1"` at 0x4cd82c), builds the entry table by copying the
  header count (`+0x34`) and entry offsets, and resolves member names
  through the event-name memory region indexed by `(row, col)` — the
  EVENTF~1.TBL binding layer whose name-construction arithmetic is engine-
  memory-layout dependent (see §5 honest gaps).
- **The print machine** (`FUN_00405950` + `FUN_00405c50` + `FUN_00406800`):
  text is stored into the window state as **wide glyphs** (cp932 byte pairs
  assembled into u16s), printed on the **21-column × 3-row fixed grid**
  (positions 0x14/0x29 are the line-20/41 wrap boundaries, 0x3f = 63 glyphs
  per page). The markup channel is the documented printable-ASCII dialect:
  `r` line break (advance to the next multiple-of-21 row), `l/n/s` glyph
  sizes (2/1/0), `k/q` kinsoku controls, `%` substitution family with
  `%f0`–`%f7` player-name interpolation, `b/c` numeric substitution, `w`
  waits. Voice plays through the text opcode's trailing words.
- **The voice system**: opcode 51's argument selects the voice channel
  state (`+0x44`, `FUN_00407950` channel object at `this+0x7c`); the text
  record's trailing words carry the per-line voice linkage — trailing[1] is
  the sequential voice counter, and when the channel/trailing state is
  non-negative the engine builds `<scriptname>_%03d.sdt` member names
  (wsprintf format string at 0x4cd818) resolved inside VOICE.AR1 (Ogg
  Vorbis despite the extension). All-negative trailing words = unvoiced
  line. Three script names are hardcoded volume exceptions
  (EVaya099_005/EVaya099_006/EVaya008_022 — playback gain 0x5622 vs the
  default 16000).

### 1.2 Empirical corpus validation (the strongest layer)

`runtime/leaflegacy/evidence/comicdce-spt-0001/boundary-proof.json`:

- **1,257/1,257 SCRIPT.AR1 members parse end-to-end, 179,927 records, zero
  exceptions** under the recovered width table.
- **3,447/3,447 branch targets resolve to non-sentinel entry-table slots**
  across the widened control-flow family (opcodes 11/12, the 64–76
  byte-var/heroine-stat compares, 77/78 max-affection compares, 79–84 money
  compares, 85–90 item-count compares, 120/121 typing-score compares).
  One wrong width anywhere desynchronizes the word stream and branch
  operands fall on garbage — zero errors across 3.4k branches is decisive.
- 114 distinct opcodes + the 99999 pseudo-op exercised corpus-wide. Opcode
  distribution extremely top-heavy: 26 (text) 75,765 / 51 (voice channel)
  45,489 / 52 (voice stop) 13,674 — the per-line choreography triple
  dominates exactly as the print-machine model predicts.

### 1.3 Behavioral execution validation (the third layer)

The headless interpreter (§3) executing retail scripts with zeroed initial
state:

- **EVaya001_1** (the prologue phone scene): 26 instructions, 7 text lines
  correct with markup intact, voice stems resolving `EVaya001_1_000` /
  `_001` for the heroine lines and none for the protagonist, heroine-stat
  compare guards (op 74) funneling through the variant entries exactly as
  the story structure implies, scene-end at the root op-17 return.
- **mz_c0101** (first convention day scene): 137 instructions / 63 lines to
  the entry end. Importantly the corrected compare semantics produce the
  **first-play-correct path**: the `op69(500,4,1)` guard skips the
  editor-in-chief reference lines that only make sense in later playthroughs
  — strong semantic validation that the compare directions are right, since
  the inverted directions were needed to reach the nonsensical path.
- **Choice execution proven behaviorally**: EVmin018's two-row choice
  (「とっておいてあげる。」/「そんな余裕はない。」) — selecting row 0 produces
  the agreeable response branch (「２０部か…別にいいですよ」…), row 1 the
  refusal branch (「…ウチは取り置きはしてないんで」). Choice indices are
  **0-based** (corpus-proven: mz_c0101 branches `op11(0, entry3)` /
  `op11(1, entry4)` against its two rows; an early 1-based implementation
  visibly swapped the branches). EVaya023's three-row convention choice
  diverges at exactly the choice line across all rows.
- **EVS handoff honest**: EVmin001 reaches a cross-script load through the
  numeric (row,col) event-binding family and terminates with an explicit
  `evs-handoff` outcome — the documented D3 boundary, never guessed.

## 2. The opcode table

Widths are the corpus-validated ABI; names/semantics are case-by-case
readings of the retail interpreter decompilation (the full 69 KB pseudocode
is preserved in the evidence bundle). Compare-direction ordering is
binary-exact: **EQ NE GE LE GT LT** within each six-opcode family, verified
against the skip-vs-jump structure of the case bodies (the no-jump path
advances past the operands; the jump path falls into the shared
entry-resolution tail).

### System/control-flow family

| op | name | width | semantics (evidence) |
|---|---|---|---|
| 0 | SPT_END | 0 | display cleanup; terminal padding inside the stream. Execution stops |
| 10 | SPT_CHOICE | 1+N strings | N-way choice menu: count word then N length-prefixed strings, native menu object, result 0-based to the menu register read by op 11 |
| 11 | SPT_JZ_CHOICE | 2 | if choice-result == a: jump entry b |
| 12 | SPT_JMP | 1 | unconditional jump entry a |
| 13 | SPT_LOAD_COL | 1 | set event col = a-1, reload script through the EVS/TBL binding (D3 handoff) |
| 14 | SPT_LOAD_ROWCOL | 2 | set event row/col, reload script (D3 handoff) |
| 15 | SPT_CALL_COL | 1 | push frame, set col, reload script — cross-script call |
| 16 | SPT_CALL_ROWCOL | 2 | push frame, set row/col, reload script — cross-script call |
| 17 | SPT_RET | 0 | pop frame, reload caller script, restore pc/row/col; scene end at root |
| 18 | SPT_CALL_LOCAL | 1 | push frame at the post-op word, jump entry a — intra-script call sharing the op-17 return |
| 99999 | SPT_READBIT | 1 | already-read bitfield pseudo-op: bit a clear → set it and print normally; bit set → already-read skip mode engages. 4,766 corpus uses gating every text block |

### Variable/flag family

| op | name | width | semantics |
|---|---|---|---|
| 4/5 | SPT_HERO_ADD/SUB | 2 | heroine_stats[a-1] ±= b clamped 0..=99; index 0xe aliases 9 |
| 6/7 | SPT_HERO_INC/DEC1 | 1 | heroine_stats[a-1] ±= 1 clamped |
| 2/3 | SPT_AP_ADD/SUB | 1 | action points ±= a clamped [0, max] |
| 122 | SPT_AP_FILL | 0 | action points = max |
| 8/9 | SPT_MONEY_ADD/SUB | 1 | money ±= a clamped [0, 9,999,999] |
| 95 | SPT_MONEY_ADD_TYPING | 0 | money += typing multiplier (op-138 product state) |
| 57/58 | SPT_VAR_SET | 2 | vars8[a] = b (byte variable space) |
| 59 | SPT_VAR_ZERO | 1 | vars8[a] = 0 |
| 60/62 | SPT_VAR_INC | 1/2 | vars8[a] += 1 / += b, clamp 99 |
| 61/63 | SPT_VAR_DEC | 1/2 | vars8[a] -= 1 / -= b, clamp 0 |
| 103 | SPT_ITEM_ADD | 1 | first zero item slot (of 10) takes item a |
| 104–108 | SPT_STAT_ADD | 1 | stats[op-104] += a clamped 10..=99 (the five personality stats) |
| 109–112 | SPT_SKILL_ADD | 1 | stats[op-109+4] += a clamped 1..=50 (skill levels) |
| 115/116 | SPT_MODE_SET/RESTORE | 1/0 | mode-state bookkeeping (text/skip mode save-restore pairs) |
| 117/118/119 | SPT_VALUE_SET | 1/1/0 | shared value register = a / computed / 2000 |
| 124 | SPT_PAIR_SET | 2 | pair state write (sim-layer inputs) |

### Conditional-branch family (all jump entry on match)

| op | name | shape | condition |
|---|---|---|---|
| 64–69 | SPT_VAR_CMP_JMP | (var, value, entry) | vars8 compare, EQ NE GE LE GT LT |
| 70 | SPT_HERO_CMP_CALL | (hero, value, entry) | heroine-stat compare-and-call variant (frame push on match) |
| 71–76 | SPT_HERO_CMP_JMP | (hero, value, entry) | heroine affection compare, EQ NE GE LE GT LT, 1-based index, 0xe aliases 9 |
| 77/78 | SPT_MAXHERO_JMP | (hero, entry) | jump when a is / is not the max-affection heroine |
| 79–84 | SPT_MONEY_CMP_JMP | (value, entry) | money compare, EQ NE GE LE GT LT |
| 85–90 | SPT_ITEM_CMP_JMP | (value, entry) | item-count compare, EQ NE GE LE GT LT |
| 120/121 | SPT_TYPING_CMP_JMP | (value, entry) | typing-score compare GE / LT |

### Text/display family

| op | name | width | semantics |
|---|---|---|---|
| 26/29 | SPT_TEXT | 1+stride+4 | **the dominant opcode** (75,765 uses): length-prefixed cp932 string with the printable markup dialect, four trailing u32 words — trailing[0] voice-group modifier, trailing[1] per-script voice counter (≥0 = voiced), trailing[2/3] extended voice state. Text prints into the 21×3 window machine; voice resolves `<script>_%03d` in VOICE.AR1 |
| 51 | SPT_VOICE_GROUP | 1 | select voice channel a (45,489 uses — the per-line speaker/voice selector preceding voiced lines) |
| 52 | SPT_VOICE_STOP | 0 | stop voice playback, clear channel state |
| 53/54 | SPT_BGM / SPT_BGM_STOP | 1/0 | music select a (bgm track table) / stop |
| 55/56 | SPT_SE / SPT_SE_STOP | 1/0 | sound-effect playback / stop family (SE%02d members) |
| 135 | SPT_SE_SYNC | 1 | synchronized sound-effect playback variant |
| 25/27 | SPT_WINDOW family | 0 | text-window state controls |
| 28/30 | SPT_MSG_CLEAR | 0 | message-window clear + voice-stop compound forms |
| 19 | SPT_BG | 1 | background select a — retail resolves `bg%03d.cz1` with time-of-day variants and per-bg camera bookkeeping |
| 20/21/22 | SPT_BUSTUP family | 3/4/3 | bustup display with position/transition params (FUN_00403390) |
| 23/24 | SPT_BUSTUP_CTL | 2/1 | bustup pan/control |
| 31/32/33 | SPT_POSE family | 2/2/2 | character pose/expression select — pose id remap (values 0x2b–0x39 remap -0x1b, ≥0x3a → 0x14) and per-character variation state at 0x28e40 |
| 34 | SPT_POSE_VAR | 2 | pose-variation state write |
| 37/38 | SPT_WIN_TRANS | 0 | window show/hide transition (fade 0x10/0x40) |
| 39/40 | SPT_WIN_TRANS2 | 0 | window transition variant |
| 43/44 | SPT_WIN_SPEED | 1 | transition speed control (10-a frames) |
| 45/46 | SPT_SHAKE | 0 | screen shake family |
| 47 | SPT_WAIT_FRAMES | 1 | frame-counted wait (re-poll state) |
| 48 | SPT_WAIT_KEY | 0 | key wait state |
| 49/50 | SPT_BRIGHTNESS | 1 | brightness/fade parameter |
| 35/36 | SPT_VOICEGATE | 1 | voice-rescenability/skip gate bookkeeping |

### Native-screen / sim family — stubbed-with-state in the ADV slice

| op | name | semantics |
|---|---|---|
| 91 | SPT_MAPOBJ | map-movement screen object constructor family (sub-coded switch over arg: movement/shop/status variants) |
| 125 | SPT_TYPING | the typing minigame native screen |
| 131 | SPT_STATUS | status screen native object |
| 132/133 | SPT_SHOP | shop/inventory native screens |
| 129 | SPT_UNLOCK | heroine/unlock-flag screen state write + state-8 wait |
| 138 | SPT_TYPING_COMMIT | typing-result scoring commit: rank thresholds into 0x18b28, money += score × multiplier |
| 92/93/94/101/102/134 | schedule-table housekeeping | zero-write/clear families on the event scheduling rows |
| 1 | SPT_SCHED_CLEAR | schedule row clear loop |
| 123 | SPT_SCHED_STATE | schedule-state conditional write |
| 126 | SPT_BUSTUP_RESET | bustup-state reset form |
| 127/128 | SPT_SYNC / SPT_WAIT_TIMED | frame-sync / timed wait (arg × 100ms) |
| 130/136/137 | SPT_SOUND housekeeping | sound-channel stop/wait-poll family |
| 139 | SPT_SKIPMODE | skip-mode control |

## 3. What is implemented now (this lane — D2)

Runtime implementation lives in the leaflegacy crates:

- `leaflegacy-formats/src/ar10.rs`: AR10 container — index parse, per-member
  XOR decryption (u32 size + key-length byte XORed with the archive key +
  cycling key bytes), per-archive keys read from the header (SCRIPT=145,
  BG=187, BUSTUP=225, EVENT=214, CHIP=107, FRAME=219, SE=190).
- `leaflegacy-formats/src/spt.rs`: SPT parser — entry table, segments, the
  three record shapes, widened branch-target extraction/validation.
- `leaflegacy-formats/src/cz10.rs`: CZ10 image decode — row-compressed
  planar B,G,R,A with control bytes 0/1/2/3 (raw / zlib / zlib+horizontal
  reverse-delta / zlib+vertical reverse-delta), interleaved RGBA output.
  **Validated byte-exact** against the python reference decoder on retail
  members across BG/BUSTUP/EVENT archives including multi-frame bustups
  (evidence `cz10-python-reference.json` + the cross-check run).
- `leaflegacy-vm/src/sptvm.rs`: the headless execution core implementing the
  documented semantics — one-op-per-step model, entry-table branching, all
  variable spaces (byte vars, heroine affection, money, AP, items, stats),
  the compare families with binary-exact directions, text emission with
  voice/speaker linkage into plate-line JSON, choices (0-based, parking
  until answered), the 99999 read-bit machinery, timed waits as virtual
  frame budgets, native-screen opcodes stubbed-with-state.
- `leaflegacy-comicdce-probe` binary: boot harness + evidence reporter +
  CZ10 cross-validation mode.

Execution evidence in `runtime/leaflegacy/evidence/comicdce-spt-0001/`:
per-boot JSONs (instructions/pumps/lines/choices/stubs/opcode counts +
full plate lines with voice stems), boundary-proof.json, the corpus census,
the interpreter decompilation, the REA evidence bundle.

## 4. Regression gates

- **Routes byte-exact**: visual proof reproduces the 0126 evidence chain —
  first-choice at 15,124 instructions, 33/33 captures rgba-hash-identical,
  33/33 frame numbers identical (the change set is purely additive: new
  modules + new probe binary; no existing code path touched).
- **Kusari**: unchanged by construction — no shared file modified.
- Runtime lib tests 115/115; python suite green.
- comicdce extraction validation unchanged (no extraction tooling contact).

## 5. Honest gaps — what remains

1. **EVS is D3, untouched per the commit-gate discipline.** The five EVS
   programs drive the day loop and the script-binding layer. Where scripts
   hand off through numeric (row,col) event indices (ops 13–16), the ADV
   slice terminates with an explicit `evs-handoff` outcome. The
   EVENTF~1.TBL name-construction arithmetic is engine-memory dependent
   (in-memory 16-byte rows at a computed stride vs the file's 20-byte rows,
   an 0x4e8-entry offset base, plus a suffix-merge naming pattern visible in
   the TBL pairs) — solving it is part of the D3 binding work, not guessable
   from the SPT side.
2. **Initial-state sensitivity**: the ADV slice boots scripts with zeroed
   sim state. Retail enters scenes after the sim layer initializes money,
   action points, heroine stats and the progression variables — so paths
   gated on those variables follow the zero-state branch. This is correct
   for first-play-style content (validated in mz_c0101) but means deep
   scene coverage needs either EVS or a state-seeding mechanism.
3. **Text display is emission-level, not composited**: plate lines carry
   the raw markup dialect; the 21×3 grid layout, typewriter cadence, and
   the proportional rewrap question are presentation-layer work (phase D4)
   informed by the Routes NVL pilot. `%f0`–`%f5` player-name substitutions
   remain literal in the evidence — the name-entry flow is sim-layer.
4. **Visual execution state is recorded, not composited**: bg/bustup/pose
   selections are tracked (op 19/20-24/31-34) and CZ10 decode is proven,
   but the probe doesn't render frames. D4 scope.
5. **Voice playback is linkage-resolved, not decoded**: Ogg members exist
   in VOICE.AR1 (26,052 entries) but the probe doesn't decode audio — the
   evidence is the resolved member stem per line, which is the correctness-
   critical part.
6. **op-70 compare-and-call frame semantics**: treated as compare-only;
   the frame-push variant needs one more decompilation pass if the corpus
   ever exercises it (uses are rare).
7. **The sim-stat initial values** (retail boot state for stats/skills
   clamped 10..99 / 1..50) are unverified — clamps are binary-proven but
   fresh-game initial values are native-boot data.

## 6. Cost/validation summary

Lane cost: single session (~3.5 agent-hours). The REA/Ghidra lane again
compressed the table recovery — the complete interpreter decompilation
(69 KB pseudocode, all 140+ cases) was the decisive artifact, and the
corpus proof closed in minutes once widths were cross-checked. The
compare-direction inversion caught during execution validation is exactly
the class of error the three-layer evidence standard exists to catch:
binary structure said one thing, first reading inverted half the family,
and the behavioral evidence (first-play-path correctness) adjudicated.

D3 readiness assessment: the SPT side of the binding is fully mapped —
the open questions are all in the EVS packet format and the TBL memory
layout. The TBL pairs show a suffix-merge naming pattern (row pairs like
`mz_c0202`+`0203` derive successor names by tail replacement) that should
be decoded as part of the EVS lane's first week. The ADV-profile fallback
position documented in the scoping plan is now **already standing**: scene
scripts execute end-to-end with correct text/choices/voice linkage, so
even a total EVS failure leaves a translation-QA-useful runtime.

## 7. Phase D3: EVS semantics recovery — commit-gate verdict GO (2026-12-23, patch 0129)

The D3 lane closed with a **GO verdict for the full DCE runtime**. EVS is
not alien: it is a linear event-candidate table format with a small
state-machine matcher language, fully decoded from COMIPART.EX_ with zero
remaining structural unknowns. Three-layer evidence standard held:
binary archaeology through REA/Ghidra (the parallel-lane acceleration
again — full matcher decompilation in one session), corpus structural
validation, and behavioral execution.

### 7.1 The EVS format (binary-proven, corpus-exact)

Every EVS file is a sequence of length-prefixed records consuming the
stream exactly end-to-end. Record shape:

```
[len, start_month, start_day, end_month, end_day, ...matcher program...]
```



- len = total record length in u32 words including the header. End
  (0,0) = single-day record; the matcher compares month/day with the
  retail year-wrap normalization (months < 4 read as +12).
- The body is a state-machine matcher program. States are threaded by
  jump paving: every matcher op ends with the machine in state 2, which
  reads the next stream word verbatim as the next state. States:
  - **1** — date/context validator [op, param] (+1 context word in the
    movement/telephone files, scanned through nonzero slots — corpus
    proven: ALWAYS/COMIPA consume 2 words, C_MOVE/H_MOVE/H_TEL consume 3)
  - **2** — jump trampoline
  - **3** — heroine-affection compare chain (FUN_00444bc0): groups of
    [varidx, mode, value, link]; varidx -1 marks inverted (NOT) groups;
    link 8/9 = AND/OR continue, 12 = end, **-2 = end of an inversion
    section** after which a bare 12, an outer linkage word, or the next
    group follows (the last shape recovered — the detail that took the
    corpus proof to 100%)
  - **4/10** — stride-4 compare chains [varspec, mode, value, link]
  - **5-9/12** — stride-3 fixed-scalar chains [mode, value, link]
    against money/typing/state dwords
  - **11** — schedule-shape validator (FUN_00445070)
  - **13** — condition pairs [cond, link]: random rolls (5%/20%/50%),
    time-band gates, accumulator checks
  - **14/15/16** — event select [row, col], terminal success; variants
    differ in visited-marking side effects
  - **-2** — end-of-record marker
- Compare modes are binary-exact EQ NE GE LE GT LT for 0/1..5, 6/7 = !=.

**Corpus validation: 1,620/1,620 records parse exactly** (ALWAYS 437,
COMIPA 472, C_MOVE 169, H_MOVE 335, H_TEL 207) in both the analysis-time
Python proof and the independent Rust implementation.

### 7.2 The TBL binding arithmetic — solved

EVENTF~1.TBL is 3,800 fixed **16-byte** rows of NUL-terminated CP932
script stems. The (row,col) event pair is 1-based and resolves:

```
name_index = (col - 1) + (row - 1) * 200
```



The mystery constants from the D2 lane dissolve: the loader's +0x4e8
term is not file arithmetic — 0x4e8 × 16 bytes = 0x4e80 is the byte
offset within the engine state object where the table loads (the loader
indexes the in-memory copy with object-relative addressing). The 200
stride is the fixed column width of the schedule grid, matching the
visited-array indexing col + row*200 in the matcher. The suffix-merge
naming pattern noted in the D2 lane was a stride artifact — at the
correct 16-byte stride the table is densely packed whole names.

**Validation: 1,620/1,620 event selections in the EVS corpus resolve to
non-empty names, and 1,620/1,620 resolve to members that exist in
SCRIPT.AR1 — zero exceptions.** EVENTL~1.TBL (4,000 rows of u16
offset/count pairs) is the dense-packing metadata layer; the loader
never consults it — diagnostic value only.

### 7.3 The sim-loop architecture

The day loop (reversed from FUN_0043e160/FUN_00442c00/FUN_0043e340):

- The schedule is a **7-day × 20-slot grid** of event ids at +0x18b40
  (-1 = empty). The calendar lives at +0x18b3c (month) / +0x18b3d (day)
  with the time-of-day band at +0x18b3e (0-6) and the slot index at
  +0x18b3f.
- The native loop advances slots/days, and at each step scans the EVS
  tables **in stream order**: the first record whose date header and
  matcher program both pass against the current sim state wins. Scan
  filters select per-file record subsets (file slot and context params).
- The winning (row,col) event either schedules a **scene event** (an SPT
  script object, the FUN_0044ef50/0044b840 path) or a **native screen**
  (typing game, shop, status, movement — the big dispatcher switch in
  FUN_00442c00). Scene events execute through the same SPT VM validated
  in D2.
- Already-visited events are marked in the byte array at +0x28dcf
  indexed col + row*200 and skipped on later scans.

### 7.4 What is implemented now (this lane)

- leaflegacy-formats/src/evs.rs: EVS parser (the full matcher shape),
  EVENTF/EVENTL table parsing, the binding arithmetic — 6 unit tests
  including the corpus-anchored reference-record shape.
- leaflegacy-vm/src/evsvm.rs: the deterministic scan engine against an
  injectable sim state (calendar/time-band/heroine/vars/scalars/grid/
  visited inputs), seeded-xorshift32 random rolls for reproducible
  evidence.
- leaflegacy-vm/src/sptvm.rs: the cross-script load family (opcodes
  13-16) resolves through the TBL binding when bound — **the D2
  evs-handoff boundary is eliminated**. Without a table the honest
  handoff is preserved verbatim (opt-in, zero behavior change otherwise).
- leaflegacy-comicdce-probe: --bind-event-table,
  --evs-scan FILE --month M --day D, --evs-corpus-check modes.

### 7.5 Execution validation

- **Boundary elimination**: EVmin001 (the documented D2 handoff scene)
  now runs through op16(2,16) into EVmin009 — the semantically correct
  end-of-setup-day conversation — executing to entry-end across the
  member swap (114 instructions, 26 lines, 2 script loads) vs the pre-D3
  termination at instruction 89. Without the table the identical boot
  still terminates with the exact pre-D3 evs-handoff evidence.
- **Scan-to-scene**: zero-state scans at the reference date hit
  ex_f0001 (ALWAYS), su_c0001 (COMIPA), mz_t0901 (H_TEL), EVmin021
  (C_MOVE), ch_p0002 (H_MOVE); all five boot cleanly to entry-end through
  the scan-selected names.
- Evidence in untime/leaflegacy/evidence/comicdce-evs-0001/.

### 7.6 Regression

- **Routes**: visual proof byte-exact against the current-generation
  evidence chain — first-choice at 15,124 instructions / 10,508 frames /
  69 stops, 32/32 shared stop captures rgba-identical and
  frame-number-identical, final-first-choice identical to the newest-lane
  captures (the kusari/save/skip lane generation).
- **comicdce-spt**: all 0127 boots reproduce exactly.
- **comic99**: untouched by construction.
- Runtime lib tests 115/115; formats 33/33; vm 26/26.
- Pre-existing leaflegacy-ffi compile failure (AudioCommand::VoiceStart
  non-exhaustive match from a parallel in-flight lane) exists in the
  committed series before this lane — zero contact with this change set.

### 7.7 Honest gaps — what remains for D4/D5

1. **The in-game calendar counting base is unverified**: EVS headers use
   calendar months 1-12 with day-of-month; the game starts April in-story
   and the boot-time date initialization is native code. Scan evidence
   uses raw month/day inputs.
2. **Holiday/weekday constant tables** DAT_004b8610-0x4b8624 (.rdata
   constants) are unextracted; the validator ops depending on them
   (8-12/0x14/0x15 family) evaluate pass-through neutral in the headless
   scan — the documented approximation boundary. Extraction is a small
   follow-up.
3. **The schedule-grid writeback** (FUN_0043e160 slot advancement, the
   0x31 forced-event injection, month boundary crossing) and the
   **native screens** (typing/shop/status/movement/shop) are D5 scope.
   The scan proves event selection feeding scene flow — the commit-gate
   question — not the full day loop.
4. **State-13 accumulator conditions** (income/expense checks 6/7) are
   implemented but the accumulator writeback belongs to the D5 loop.
5. **Deep call-chain coverage through the TBL binding is thin**: most
   corpus cross-script uses are op14 loads; op15/16 call-return paths
   work through the existing frame machinery but are lightly exercised.

### 7.8 Cost/verdict summary

Lane cost: single session (~3 agent-hours), the REA/Ghidra lane again
delivering the complete matcher decompilation as the decisive artifact.
The corpus structural proof (1,620/1,620 exact) closed the format
recovery; the binding validation (1,620/1,620 name resolution) closed
the TBL question; the boundary elimination closed the execution proof.
**Verdict GO**: full DCE runtime is viable. The remaining cost centers
are D4 visual/audio (formats already decoded) and D5 native screens —
engineering against validated semantics, not research. The ADV-profile
fallback remains standing as a product floor regardless.

## 8. Phase D4: the visual slice (2026-12-24)

The display composition layer reversed from the same COMIPART.EX_
decompile program, implemented in the leaflegacy crates, and proven by
headless host execution rendering real scene frames — the C5-standard
evidence chain: composited PNG captures + sha256 frame hashes + the
structured visual-op/scene-event streams.

### 8.1 The reversed display architecture

- **Screen model**: 640x480 RGBA. Composition is painter-ordered through
  two blit families: FUN_004348f0 (opaque blit, background/base layer)
  and FUN_00434ac0 (the MMX alpha-blended source-over blit, used for
  everything with an alpha channel). Retail double-buffers the scene
  object and crossfades; the headless slice composites final state.
- **cz10 frame positions**: each 16-byte frame-table entry carries the
  screen-space position packed in the +4 u32 as two u16s (low = x,
  high = y) — empirically validated across BUSTUP.AR1 (body cels
  bottom-center, eye/mouth cels inside the face bounding box in every
  sampled member).
- **op-19 background** (FUN_004030a0): resolves `bg%03d.cz1` in BG.AR1.
  Ids 0x13..=0x15 use the time-of-day variant `bg%03d_%d.cz1` selected by
  the calendar month byte at 0x18b3c (0xa/0xb → variant 1, 0xc or <4 →
  variant 2 — disassembly-proven at 0x4030d4-0x4030f8); zeroed-sim
  headless boots take the variant-2 path with fallback to the plain name.
  Ids 0x34/0x35 are solid-fill specials (black / 0xffffff white —
  FUN_00432f80 fill argument).
- **op-20/21/22 event cel** (FUN_00403390): resolves
  `{stem}ev{scene:02}{suffix}.cz1` in EVENT.AR1. The stem table is NOT
  the pose table — recovered from the retail stack-copy instruction
  layout: indexed by operand0 − 1 as [miz, min, yu, eim, aya, asa, rei,
  chi, iku, kuh, ban, suz, AAA, ota, sub, onn, onb, onc, ona]. The
  suffix is the identity resolution: empty for operand2 = 0, `_{N}` for
  N ≥ 2 (the in-memory copy table reconstructs `_2`..`_19` at their
  own indices — byte-copy analysis in the lane tools). **Event cels are
  full-screen opaque 640x480 images** (alpha census: 100% opaque in
  every sampled member) — they replace the background layer entirely
  while active, matching the shared frame-buffer object model in the
  retail tail blits. op-21's 4th operand / op-23 pan state scrolls the
  cel vertically (draw at −pan); collapsed headless.
- **op-31/32/33 pose bustup** (FUN_00403990): resolves
  `{stem}{pose:02}_{variation}.cz1` in BUSTUP.AR1 where **operand0 is
  the character index** (remapped 0x2b..0x39 → −0x1b, ≥ 0x3a → 0x14),
  **operand1 is the pose number**, and the variation suffix is the
  op-34-written pose-variation table value at 0x28e40[character] — NOT
  an operand. Evidence chain: the wsprintf argument order at
  0x403aa3-0x403ac5 (stem pointer, param_2, table-derived param_3) plus
  corpus validation — op31(6,2) resolves `asa02_*` (present) not
  `asa06_*` (absent); op34(1,3)+op31(1,2) sequences resolve `miz02_3`
  exactly. The pose stem table recovered from the copy layout: [XXX,
  miz, min, yu, eim, aya, asa, rei, chi, iku, kuh, ban, suz, mak, ota,
  sub, onn, onb, onc, ona, ter]. Character 0 hides the bustup.
- **The five-frame bustup layout**: every BUSTUP.AR1 member carries
  exactly 5 frames — f0 body, f1/f2 eye-animation cels, f3/f4
  mouth-animation cels, each at absolute screen positions baked into the
  frame table. The resting composition is body + f1 (eye-open) + f3
  (mouth-closed); the f2/f4 alternates are the blink/talk animation
  frames — the documented approximation boundary.
- **Window/text machinery**: op-37/38/43/44 drive window show/hide fades
  (FUN_0043db80/3dbc0, speed-parameterized in 43/44 as (10−arg)×2
  frames); the plate renderer tracks visibility. op-45/46 screen shake,
  op-49/50 brightness — final-state modeled, animation intermediates
  collapsed.
- **Member-resolution fallbacks** (record-vs-implement): when the exact
  pose member is absent the compositor retries variation 1 (the resting
  expression) and records the substitution; zeroed-table boots otherwise
  miss every first pose since members are 1-indexed and the table boots
  to 0. Retail's native boot plausibly seeds the variation table — the
  honest open question documented in §8.4.

### 8.2 What renders (the proof)

`leaflegacy-comicdce-visual` boots heroine/scene scripts through the
sptvm executor, replays the emitted SptVisualOp stream through the
DceScene compositor against the real AR1 archive set, draws the text
plate (the DCE markup dialect stripped — `r` line breaks, `%f` name
substitutions), and captures PNG frames + hash evidence.

Evidence in `evidence/comicdce-visual-0001/`: per-boot capture sets with
the visual-op census, scene-event stream, and frame sha256 chain.
Reference frames visual-verified at the C5 standard:

- **mz_c0101** (first convention day): bg008 convention-hall background
  with Mizuki's pose-variation sequence — miz04/miz01/miz06 bodies
  compositing with correct alpha-masked edges and baked positions, the
  eye/mouth cel stacks aligned on the face (visual verification: the
  sports-outfit variation is the correct member for the script's
  op-sequence, text plate rendering clean Japanese dialogue).
- **as_d1002**: outdoor festival bg013 with the kuh character bustup
  (green-haired male — stem-table index 10 resolution correct), the
  asaev04 event-CG sequence cycling slots 0/1/2 as full-screen opaque
  replacements, then returning to background+bustup composition.
- **mi_z0001**: the ending-card sequence — bg053 solid-white fill with
  the banev02 "Thank you for playing" card and the minev25 tutorial
  text-card series compositing as full-screen event cels.
- **EVaya001_1/EVmin018/su_c0001** and the corpus spread: background +
  text-plate scenes rendering with correct plate geometry.

### 8.3 Regression gates

- Runtime lib tests 115/115; vm suite 44/44 (including the new dcescene
  unit tests: frame-position decode, background load/composite,
  pose-hide, event-cel/pose name resolution against the corrected
  semantics); formats 33/33. Workspace test totals unchanged from the
  D3 baseline — the lane is purely additive.
- comicdce-probe execution boots reproduce exactly (visual_ops is an
  additive report field; outcomes/instruction counts unchanged).
- The pre-existing leaflegacy-ffi unsafe-block warnings are the
  documented parallel-lane artifact, zero contact with this change set.

### 8.4 Honest residuals (D4 follow-ups)

1. **The pose-variation table boot state**: zeroed headless boots produce
   variation 0, which no member carries — the variation-1 fallback
   renders the resting expression. Retail's native sim boot plausibly
   seeds the table to nonzero values; the exact seeding is D5-lane
   native-boot data. Corpus-dominant paths that write op34 before the
   first pose resolve exactly regardless.
2. **op34 operand-order assumption**: treated as (character, value)
   mirroring the pose op. Corpus tuples like (2,10) would resolve
   min-variation-10 members that don't exist — either those loads miss
   in retail too (bustup silently hidden), the value indexes a deeper
   indirection, or the operand roles are inverted for some ranges.
   Flagged for the D5 behavioral lane; the variation-1 fallback keeps
   frames renderable meanwhile.
3. **Animation intermediates**: slide/pan/fade/shake/blink/talk
   animations collapse to final state — correct for frame proof, not a
   frame-timing recreation. The eye/mouth animation frame selection
   (f2/f4 alternates) is unwired.
4. **Text plate geometry**: the proof plate is a proportional-font band
   approximation. Retail's exact message-window chrome (FRAME.AR1 window
   art + the 21×3 fixed grid + typewriter cadence) is presentation-layer
   fidelity not yet implemented; the markup strip is proof-level (the
   `%` substitutions render as ○ placeholders).
5. **op-23/24 cel pan**: positional state tracked but the composite
   offset application is only partially verified — the pan family has 11
   corpus uses total.
6. **Voice/music/SE linkage** remains emission-level evidence (member
   stems per line) — Ogg decode/mixing is host presentation work outside
   the headless visual proof.
7. **CHIP.AR1/FRAME.AR1** inventories are decoded-capable but unwired —
   chip backgrounds (the map-movement screen) and window chrome are
   native-screen territory (D5).

### 8.5 Cost summary

Lane cost: single session (~3.5 agent-hours). The decisive artifacts
were the disassembly-level copy-layout recoveries (the two stem tables
differ between the pose and event-cel loaders — invisible in the
decompilation's wsprintf abstraction, recovered by register-tracking the
prologue instruction streams) and the corpus cross-validation that
caught the operand-role inversion (pose-number vs variation) before it
fossilized. The cz10 frame-position packing was empirically validated
rather than decompiled — the strongest evidence layer at lowest cost.

## 9. Phase D5: the interaction layer (2026-12-24)

The native screen/interaction layer closed at the three-layer evidence
standard: binary archaeology on COMIPART.EX_ (REA/Ghidra), corpus
structural validation, behavioral execution. Every D4 residual item is
either closed or precisely re-scoped.

### 9.1 The pose-variation seeding — reversed and implemented

The D4 fallback existed because zeroed headless boots produce variation
0, which no member carries. The reversed answer: **retail never leaves
the table zeroed.** FUN_0043e990 — the month-crossing initializer
called from the day-loop slot advance (FUN_0043e160) whenever the
calendar crosses a month boundary — seeds the 21-dword table at
sim+0x28e40:

1. fill every slot with constant 1 (the reason every one of the 74
   bustup bases in BUSTUP.AR1 carries variation 1)
2. slots 0..=10 = DAT_004b87a4[month + slot * 12] — the seasonal
   outfit table, 11 rows x 12 months, extracted byte-exact from .rdata
   at 0x4b87a4 (the heroines' uniform/casual seasonal shape)
3. slot 15 (sub) = DAT_004b89b4[month] — the second seasonal table
   at 0x4b89b4
4. conditional adjustments: voicegate byte +0x1915b < 2 uplifts slot 2
   by 6; +0x28e94 forces slot 6 = 4; months 10/11 force slot 5 = 2;
   January 1st forces slots 2/5 = 6

The seeding persists across save/load (the cpdata save copys at
FUN_00421920/00421d00 read/write the table verbatim) — it is sim-layer
state, re-seeded at every month crossing.

Implemented in seed_pose_variations (sptvm.rs) with both tables
byte-exact; the VM boots the table at the configured calendar month
(default 4 = the April new-game state) instead of zeros. Evidence
standard confirmation: the table extraction was re-verified against
the raw COMIPART.EX_ bytes in this lane (PE section mapping, dword
reads at the exact virtual addresses).

**Behavioral validation** (evidence/comicdce-visual-0002): across the
corpus boot sweep, zeroed-table boots miss nearly every pose
(variation-0 members do not exist); seeded boots resolve them — e.g.
mz_c0101 0/4 vs 4/4 pose-loads, as_d1002 3/6 vs 6/6, su_c0001 0/3 vs
3/3. Visual verification: mz_c0101's Mizuki now composites in the
seasonally-correct casual outfit variation rather than the fallback.

### 9.2 op34 edge cases — the corpus-proven answer

Mission question: what does retail do with variation values beyond the
member inventory? Binary answer (FUN_00403990 error paths): the load
failure returns early — the visibility byte is never written and the
composite tail never runs, so **the previous bustup state persists
unchanged**. There is no fallback substitution anywhere in retail.

Corpus validation (the op34 sweep): 63 distinct (character, value)
tuples across 516 scripts, values 1..11. Values 7..11 written for
character 2 (min) exceed min's inventory cap of 6 — those writes are
**dead in retail too** (silent-miss semantics; the same shape as the
documented ban-family inventory boundary). The tuples are
concentrated: min 7/8/9/10/11 = 6/27/31/56/2 uses, plus scattered
single writes for aya/rei/chi above their inventory. The
operand-order hypothesis ((character, value), never inverted) is
confirmed by the first-operand distribution — small character ids plus
the 0x2b..0x2e remap range, never pose-like large values.

The D4 variation-1 fallback is **removed** — it was the zeroed-boot
artifact, not a retail behavior. The compositor now implements exact
retail semantics: missing member = bustup unchanged, recorded as
pose-missing evidence.

### 9.3 The interaction model — clickwait and choice at execution level

Reversed from the FUN_0044ba60 prologue plus the ADV scene input loop
(FUN_0044f790 case 4 / FUN_00406960):

- **The input ring**: sim+0x2a448 is a 256-entry byte-pair ring
  scanned by stride-2 — entries are virtual-key codes (0x0d =
  Enter/confirm, 0x01 = left click, 0x02 = skip-trigger, arrow keys
  0x25/0x26/0x27/0x28 in the menu navigation loops).
- **op-48 key wait**: sets the +0x54 wait flag and returns the opcode
  incomplete. The pump prologue re-polls without executing; only when
  the scan finds 0x0d or 0x01 does the flag clear and execution
  continue. Skip mode (+0x4c) suppresses the wait entirely.
- **op-47 timed wait**: +0x50 frame countdown decremented 0x21 per
  pump; same incomplete-return re-poll shape.
- **op-10 choice**: FUN_004014a0 is a modal native menu object — it
  runs its own input loop synchronously inside the opcode (arrow-key
  navigation at fixed hit-zones, confirm posts), writes the 0-based
  result to menu+0xb0 which op-11 compares. The opcode completes in
  one interpreter step because the modality is nested inside it.

Implemented: SptVmConfig.native_keywait enables the park state;
inject_input() posts the confirm (the ring-scan equivalent);
keywait_parks counts engagements in the evidence report. Behavioral
proof: su_o0306/as_e0101b (the two corpus scripts hitting op48 in
their mainline) boot with exactly 1 park each and identical
instructions/lines with the feature on vs off — the interaction layer
is additive honest state, zero execution drift. The un() driver
auto-confirms after one honest park so evidence boots terminate;
interactive harnesses drive step/inject_input directly for real
playthrough.

### 9.4 FRAME/CHIP archives — the inventory decoded, the chrome answer

Both archives decode through the validated AR10+CZ10 path. The visual
inventory identification (members rendered and inspected):

- **FRAME.AR1 is the native-screen UI archive, not the ADV window**:
  	itle/	i_* sheets, ook01..15 doujin-book art, cg_* CG-mode
  thumbnails, map0..5 movement maps, draw/	ypemoji minigame UI,
  comipa/comipa2 convention screens, ction/ppli/param
  status/schedule art, inding/guest*, g the system-menu red
  logo wallpaper, common the shared system sprite sheet (heroine
  face icons, digits, yes/no prompts, config labels — visually
  verified).
- **CHIP.AR1** is the map-movement archive (cbg* backgrounds and
  chip sprites) plus the CPChip.exe authoring artifact.
- **The ADV message window is procedural in retail** — the negative
  finding, now evidence-backed: no FRAME/CHIP member is window chrome.
  Retail draws the text band procedurally, gated by the fade state
  machine at sim+0x2a65c/2a660/2a664 (alpha ramp 0..=0xff at
  (10-arg)*2 frame speed, FUN_0043d9f0 the per-frame driver,
  FUN_0043db80/3dbc0 the op-37/38/43/44 writers).

Implemented: DceWindowChrome models the procedural band — dark
translucent backing across the lower frame at the retail geometry
with the border line — replacing the D4 flat 2/5 darkening in the
visual proof. The native-screen consumption of the FRAME sheets
(which common.cz1 region backs which button) is native-screen work
properly scoped to the minigame lane, not D5.

### 9.5 Regression gates

- Runtime lib tests 123/123; vm suite 50/50 (6 new D5 tests: seed
  table byte-exactness spot-checks, April/January/autumn/voicegate
  seed semantics, interaction state); formats 39/39; python suite
  103/103.
- comicdce-probe execution boots byte-exact reproduction:
  EVaya001_1 scene-end/26-instructions/7-lines, mz_c0101
  entry-end/137/63 — identical to the 0127 evidence chain.
- keywait on/off comparison: identical instructions and text lines
  (the interaction layer is pure additive state).
- Routes/comic99 untouched by construction — the change set is
  comicdce-scoped files plus additive vm exports; the parallel Kusari
  presentation lane owns the present crates this session.

### 9.6 Honest residuals

1. **The new-game month/day initialization** is day-loop territory:
   the scan/day-loop writeback (FUN_0043e160 slot advancement
   integration) remains open per the D3 residual. Headless boots seed
   at month 4 April — the documented game start — but the exact
   retail boot-time calendar write is unverified (the EVS header
   month/day uses raw inputs, and no immediate-write of 4 to +0x18b3c
   was found in the binary; the initial state plausibly arrives
   through the intro event flow itself).
2. **The voicegate uplift direction**: +0x1915b boots zeroed (< 2),
   which technically satisfies the +6 clause at boot. The implemented
   default seeds without the uplift since the uplifted values exceed
   the member inventory for min (7+) while the non-uplifted seeds
   resolve — behavioral evidence favours the non-uplifted read, but
   the exact boot-time byte provenance is sim-layer data. Documented
   tension, corpus-adjudicated.
3. **Window chrome geometry is model-level**: the procedural band's
   exact alpha ratio/border presence is inferred from the fade
   machine semantics, not pixel-compared against retail capture —
   retail-screenshot comparison is host-presentation validation work.
4. **op-23/24 cel pan** and the animation intermediates remain
   collapsed per the D4 boundary; eye/mouth blink/talk frame
   selection unwired.
5. **CHIP region mapping** for the movement screen is inventory-level
   only — native-screen territory.

### 9.7 Cost summary

Lane cost: single session. The decisive artifacts were the
FUN_0043e990 seeding decompilation (the answer to the D4 fallback
question in a single function), the instruction-search cross-reference
tooling that tied the table offsets to their exact writers, and the
corpus op34 sweep that proved the beyond-inventory writes are dead in
retail itself — converting what looked like an engine gap into
documented retail behavior. The FRAME chrome negative finding
(procedural window, not bitmap) closed the archive question with
visual-inventory evidence at a fraction of the estimated cost.
