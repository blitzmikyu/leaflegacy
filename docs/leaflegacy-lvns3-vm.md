# To Heart LVNS3 scene VM: execution-core implementation and validation

Status: execution lane **implemented and validated** (2026-12-24). Evidence:
`evidence/lvns3-vm-0001/` (gitignored, local-only). Game data read-only
throughout; the 1997 disc was extracted to `D:\tmp\lvns3-lane\scratch` for
validation. Zero API spend.

This is the LVNS3 VM implementation lane the ToHeart97 probe (2026-12-24,
`docs/leaflegacy-toheart97-support.md`) scoped as the entire remaining
onboarding cost for both To Heart editions. One VM serves both editions —
the probe proved the v1.00/v3.00 script vocabulary is identical and the
asset archive is byte-identical.

## 1. Reversing: the LVNS3 execution model

All semantics below derive from first-hand reversing of the retail 1997
executable `LVNS3.EX` (sha256
`8342e05a8457363345f36ef4c5256d4aef80bbd1eeaa7ca8e107fbe55ac8f48e`, Ghidra
decompilation through REA). The interpreter is **not** the register/stack
machine of the KCAP-SDT generation — it is a byte-stream threaded
interpreter with a unified opcode vocabulary shared across both SCN
blocks.

### Execution architecture

- **SCN members hold exactly two indexed blocks** (u16 count + u16 offset
  table entries). Block 0 is the *event layer*, block 1 the *message
  layer*. `993/993` scripts parse into exactly two blocks corpus-wide
  (Rust-port validation: `lvns3_corpus` example — 3,668 event entries,
  8,022 message entries, zero failures).
- **The event interpreter** (`FUN_0040ca90`) executes block-0 bytecode
  linearly from an entry offset. Cold boot (`FUN_00406490`) loads script
  `0000.SCN` and starts at **entry 1** — entry 0 is a one-byte `0x20`
  end-stub in 976/993 scripts.
- **The message interpreter** (`FUN_004121a0`) executes one block-1 entry
  invoked by the `j`/`i` event opcodes. Message streams interleave glyph
  pairs (bytes < 0x20 are the high byte of a big-endian u16 glyph-table
  code) with the SAME control-opcode vocabulary the event layer uses,
  plus the text-flow opcodes b0/b1/b2/b3/b4-b9.
- **Script linkage**: `(` jumps to script `u16(arg0<<8|arg1)` at entry
  arg2 — script numbers format as `%04x.SCN` hex names; `)` jumps to an
  entry in the current script; `*` jumps to the calendar-date script
  (0x30 + DAT_00434e0b + 1); `-`/`/` push script-return states and `.`/`0`
  return-jump through them — the daily-schedule loop's call structure.
- **Variables**: the byte array `DAT_00434d60` — `a`/`b` write/add,
  `4`/`5` saturating add/sub at 0xff/0, `c` bit set/clear, `V`–`[` are the
  six compare-and-relatively-skip forms (eq/ne/gt/lt/ge/le), `^`/`_` bit
  tests, `U` unconditional relative skip.
- **Choices**: `$` prints a prompt message then a count-prefixed menu of
  (message-index, signed skip-offset) rows, resuming the event stream at
  end-of-operands + the selected row's offset. `+` is the timed multi-page
  variant driven by the `DAT_00434e11`/`DAT_00434e1d` slot tables.
- **Already-read tracking**: opcode 0x90 marks bits in the scene-bit
  array; `FUN_0040e620` appends (script, message-index) pairs to a
  2000-entry ring — the skip-mode input state.
- **Text flow inside messages**: b0 line break (y += 0x1e), b1 x-reset
  variant, b2 keywait, b3 page end (position resets to 0x10,10), b4/b5
  color selects, b6 speed, b7 timed wait, b9 x offset, ba y position,
  the d1-f2 protagonist-name substitution tokens (5 forms × 7 positions).
- **CD audio**: the 0x80/0x88 family programs MCI CD-DA tracks (the discs
  are mixed-mode with 30+ audio tracks); 0x87 writes the pending-track
  state byte.
- **Scene/visual machinery**: `<` (`FUN_00405930`) is the scene/event-CG
  load machine, `A`/`B` load `H%02x.LF2`/`V%02x.LF2` visual members, `C`
  writes portrait slots, `bd`–`c6` are the composite in-message
  portrait/scene-change families with embedded transition choreography.

## 2. Implementation

- `crates/leaflegacy-formats/src/leafpack.rs` — keyed LEAFPACK parse/
  extract (11-byte key, position-dependent subtraction — the retail
  `% 0xb` loop), the inverted-bit SCN LZSS container (exact port of the
  Python-validated decompressor: ring init 0xff at 0xFEE, MSB-first
  flags, literals raw, pair bytes ^0xff, output ^0xff), indexed-block
  splitting. Unit-tested; corpus validation 993/993.
- `crates/leaflegacy-vm/src/lvnsvm.rs` — the `LvnsVm` execution core:
  event/messager interpreters with exact control flow, the variable
  spaces, choice parking/selection, script linkage, the already-read
  ring, text emission through the font-table decoder (EUC-JP → Unicode
  with strict-JIS vendor corrections for the wave dash U+301C, minus
  sign U+2212, double vertical line U+2016 — the Python euc_jp oracle is
  strict JIS X 0208, the WHATWG shift-jis table is vendor-mapped).
- Visual/audio opcodes emit `LvnsVisualOp` semantic records — the
  compositor-lane contract — rather than being dropped: scene loads,
  background/visual LF2 references, portrait writes, transitions, the
  CD-audio program stream, waits, and the native-system-screen
  invocations (save/load 0x94, movies 0x95) recorded as stubs.
- `examples/lvns3_boot.rs` — boot harness; `lvns3_corpus` — corpus parse
  validation; `lvns3_decode_audit` — corpus decode audit.

## 3. Validation evidence

### Byte-exact text validation (the headline)

Cold-boot execution of the real 1997 `LVNS3SCN.PAK` with auto-advanced
choices: 9,108 event steps, 67,142 message steps, 463 script loads across
146 distinct scripts, 676 text lines emitted before the boot reaches the
first native-layer handoff (script `0070.SCN` end-of-day, where retail
opens the schedule/save system screens — opcode 0x94). **All 676 emitted
lines match the extraction pipeline's decode byte-exactly** (676/676 raw
sha256 matches, 676/676 visible-text equality against
`leaflegacy_text.decode_toheart_message` on the same bytes).

Progression content validation: the boot plays the calendar correctly —
school days, the March 14–19 test week, weekends, heroine encounters
(Kurusugawa senpai events in the 028x scripts, Remi, Shiho, Aoi's club
in 0582), date scripts advancing (3月4日 → 3月19日), into April
school-trip planning (0070: 「よっしゃ！　修学旅行、一緒に楽しもうぜ！」).
Branch sensitivity: choice-index-0 and choice-index-1/2 boots diverge
(676 vs 479 lines, 146 vs 113 scripts visited) — the choice machinery
routes execution, not just records it.

### Regression

- `leaflegacy-formats` lib tests: 43/43 pass.
- `lvnsvm` unit tests: 10/10 pass (synthetic in-memory archives through
  the full pack/decompress/execute pipeline: boot+text, conditional
  branches, unconditional skip, choice row-offset resumption, script
  jumps, extraction-shape decode, name-token collapse, EUC-JP oracle
  vectors, saturating arithmetic, bit tests).
- The workspace tree carries another lane's in-flight modifications
  (`headless.rs`, present-desktop/android) that do not compile/pass in
  the dirty state; those failures are foreign — every failure trace is
  in files this lane never touched.

## 4. What the visual/native layers inherit

The execution core is done. Remaining lanes, in dependency order:

1. **The compositor**: consume `LvnsVisualOp` — LF2 image decode already
   validated corpus-wide in the probe (522/522); the scene machine's
   operand semantics (`<` scene-id resolution, `=` display modes,
   portrait slots, the bd-c6 composite transitions) need per-function
   reversing of `FUN_00405930`/`FUN_00405c40`/`FUN_00418xxx` — bounded,
   the decompilations are already in hand. Honest caveat carried in the
   implementation: several visual helper functions are documented by
   their dispatch shape, not yet by their pixel semantics.
2. **KNJ font renderer**: `KNJ_ALL.KNJ` (199,368 bytes) is the bitmap
   glyph plane the message interpreter's u16 glyph codes index. **Format
   reversed and implemented** in this lane (`leaflegacy-formats knj.rs`):
   72-byte fixed glyph records — 24×24 1bpp row-major MSB-first, zero
   bits are ink — indexed exactly like the thfont.tbl glyph table
   (199,368 / 72 = exactly 2,769 glyphs against the 2,771-entry table;
   visual verification renders the 「 corner bracket shape cleanly).
   The remaining work is the blit/color composition in the compositor
   lane, not the format.
3. **CD-audio layer**: the discs are mixed-mode with 30+ CD-DA tracks.
   Retail programs MCI track playback (0x80/0x88 with lead-in offset
   arithmetic in `FUN_00401230` — the minute/second frame adjustment is
   decompiled). A host implementation needs a CD-image audio backend;
   the command stream is already emitted exactly (`CdAudioPlay` ops).
   Scope: host-integration, not engine semantics.
4. **The native system screens** (save/load 0x94, calendar/schedule,
   config): the retail generation implements these as native Win32 UI,
   not script. They need either host reimplementation or the
   retail-screen reversing lane. The 0x94 invocation is the exact
   handoff point — execution currently terminates there with the
   `event-end` outcome, which is the documented correct boundary.
5. **Documented approximations** (corpus-impact assessed as small):
   - The 0x22 in-script call is implemented with a depth-guarded inline
     activation; deeply nested control flow inside callees is a known
     simplification.
   - `\`/`]` (0x5c/0x5d) test a helper (`FUN_00410240`) whose input
     state is not yet reversed — neutral-false assumption recorded in
     the op stream when encountered.
   - 0x60 backquote tests live input — never taken headless.
   - The `+` timed multi-choice uses the slot tables with the documented
     neutral enable state (zero rows enabled at boot = immediate
     continuation, matching retail's no-rows behavior).
   - The RNG (0x93) uses the MSVC LCG shape; bit-exactness against the
     retail generator was not validated (low corpus impact: 46 uses).

## 5. Renewal-edition inheritance

Per the probe, the renewal edition shares the asset archive byte-exactly
and uses the identical 59-opcode message vocabulary. This VM reads the
renewal `LVNS3SCN.PAK` as-is — no adaptation. The renewal's four
placeholder scripts (`00E0`–`00E3` two-byte stubs) already parse as
zero-block placeholders in the implementation (`parse_scn_container`
returns empty; `LvnsScript.placeholder` set). The v1/v3 behavioral delta
is confined to the native-executable layer (system screens, CD-audio
handling), which is lane-4 scope for both editions equally.
