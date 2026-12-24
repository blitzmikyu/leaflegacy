# Retail Routes rendering semantics — reverse-engineering findings

Research-lane output for the leaf-legacy runtime. All evidence comes from the
retail DVD binary `ROUTES~2.EX_` (PE32, image base 0x400000, .text 0x401000,
.rdata 0x4c5000, .data 0x4ce000), the retail archives (`GRP.PAK`, `FNT.PAK`,
`SDT.PAK`), retail script usage statistics across all SDT scripts, and — where
marked — the GPL mirrors (`Routesおまけシナリオ`, `鎖`) which document the same
engine generation but do **not** binary-match retail.

Confidence tags: **[proven]** = directly observed in retail disassembly/data;
**[strong]** = consistent retail evidence, minor inference; **[inference]** =
best current interpretation, implementation should be tolerant of revision.

---

## 1. ESC_SETBMPPARAM (event opcode 230) and the bitmap-slot pipeline

### 1.1 Packing and storage [proven]

The opcode handler at 0x478a10 performs no kind dispatch at all:

```
param = EscParam[2];  if (param == -1) param = 0;     // exact -1 -> 0 normalization, same as GPL 鎖
kind  = EscParam[1];
slot  = EscParam[0] + 0x1fa;                          // every bitmap opcode adds +506 to the script slot
write_dword(bitmap_slot[slot] + 0x1c, (param << 16) | kind);
```

- `40cc90` (the write worker) computes the 104-byte slot in the per-bitmap
  table at 0x6ba020 (stride 104: `n*13*8`) and stores the packed dword at
  slot+0x1c. Nothing else.
- **kind = low 16 bits, param = high 16 bits** of the packed dword. Confirmed
  again inside every consumer blitter (`and eax,0xffff` / `shr esi,0x10`).
- Script-visible bitmap slots are biased by +506; slots used by scripts are
  0..2 plus internal system slots (0x48..0x51 = window parts / feather). The
  low 506 entries are system-reserved (system images, UI, text plates).

### 1.2 The two-table architecture [proven]

- **Table A** at 0x6b4518: 88-byte entries (stride `n*11*8`), constructed at
  0x40a8d0. Each holds four embedded sub-objects at +0x1c/+0x28/+0x34/+0x44
  selected by the type field (+0x04, values 0..3) through jump tables at
  0x40c860/0x40c898. These represent the decoded image in one of four pixel
  formats; the render dispatch at 0x40fc95 keys on format ids 0x10/0x18/0x20
  (16/24/32-bit).
- **Table B** at 0x6ba020: 104-byte entries — the script-facing bitmap state.
  Important offsets (relative to slot base):

  | off | size | meaning |
  |-----|------|---------|
  | +0x00 | byte | active/valid flag |
  | +0x01 | byte | display flag (SETBMPDISP); consumed into +0x5e each frame |
  | +0x02 | byte | layer (SETBMPLAYER; dead opcode in retail scripts) |
  | +0x03 | byte | engine mode/state (0 normal, 5 pending, link-follow test at 0x40c8bf) |
  | +0x05 | byte | index of backing Table-A object |
  | +0x0a | word | bitmap number +1 (movsx, dec before use) |
  | +0x0c..+0x17 | 12 bytes | four RGB brightness banks (bank 0 = SETBMPBRIGHT target) |
  | +0x18 | byte | if 0, bank-0 bytes are multiplied by the global bright (ds:0x4ce88c/90/94); if nonzero, used raw |
  | +0x1c | dword | **SETBMPPARAM packed (param<<16)\|kind** |
  | +0x20 | dword | SETBMPREVPARAM value (flip flags; see 1.6) |
  | +0x24 | dword | extra blit parameter (passed to blitter) |
  | +0x28 | dword | extra blit parameter (two duplicate writers 0x40cc70/0x40cd70) |
  | +0x2c/+0x2e | word | x,y position |
  | +0x3c..+0x42 | words | src rect / strip-window fields |
  | +0x50/+0x52 | word | presentation width/height |
  | +0x54/+0x56 | word | source image width/height |
  | +0x58..+0x5e | words | position-interpolation state (MOVE animation) |
  | +0x60 | dword | srcRect-override pointer; if null the default rect (0,0,screenW,screenH) is used |

### 1.3 Opcode write semantics [proven]

- **SETBMPDISP(slot, flag)** — handler 0x4789c0 region: writes byte +0x01 and
  zeroes word +0x5e. Retail scripts use it 174 times, almost always slot 2,
  flag 1/0 (show/hide the textback strip window).
- **SETBMPLAYER** — 0 uses in all retail scripts (dead opcode).
- **SETBMPBRIGHT(slot,r,g,b)** — handler 0x478a90: r is clamped to 0..0xff
  (negative → 0); `-1` for g or b copies r (exactly GPL behavior). Writes
  bank-0 bytes +0x0c/0x0d/0x0e through the clamp writer 0x40cd90 (via thunk
  0x40cd30). Script usage: `(0,1,-1,-1)`�--57 writes (1,1,1) — effectively
  black, used on slots being hidden/reloaded — while `(0,128,128,128)` is
  the neutral reset. See 1.7 for the exact bright math.
- **SETBMPMOVE/POS/ZOOM/ZOOM2** — handlers 0x478b00-0x478c12 call the
  interpolation wrappers 0x486020/0x486090/0x486110/0x486190, **not** plain
  writers: geometry changes are animated through the interpolation state at
  slot+0x58..+0x5e (the renderer at 0x40eba6-0x40ec1f lerps positions with an
  8.8-fixed factor `(movsx(+0x58)+0x100)>>8` when word +0x58 != 0).
- **SETBMPPOS(slot,dx,dy,sx,sy,w,h)** — writes words +0x2c/+0x2e (dst origin)
  and +0x3c..+0x42/+0x50 (src window and size), sets byte +0x04=1. Dominant
  script use: `(2,35,496,0,52*N,730,52)` — the 730�--52 textback strip at
  x35,y496 with vertical strip-frame selection `sy=52*N`; and
  `(0,0,78,0,SY,800,444)` — the 800�--444 content region at y-offset 78.
- **SETBMPZOOM(slot,x,y,w,h)** — identity reset `(0,0,78,800,444)`�--6; zoom
  pulses center on (-40,-30,880,660) i.e. 110% of 800�--600 centered. GPL
  `SetBmpZoom` clipping math applies verbatim (proportional srcRect scaling,
  clip to WIN_SIZEX/Y).

### 1.4 Kind interpretation in the low-level blitters [proven]

Every final blitter family (32bpp scaled blitter 0x418760; the 16/24bpp
families 0x46e1e0/0x46e610/0x46ea90/0x46eee0; the palettized fill/draw family
0x467af0/0x46d9f0) unpacks the dword the same way and shares the same
dispatch shape:

```
kind  = packed & 0xffff
param = packed >> 16          // alpha or strength, engine scale 0..0x100
if ((kind==11 || kind==13) && param==0)      -> draw nothing
if ((kind==11 || kind==13) && param==0x100)  -> treat as kind 0 (plain copy)
```

Jump tables (byte-index tables at 0x418950/0x46dbe4/0x467d20/0x46e5f4/0x46ea70,
decoded in full) map kinds 1..13:

| kind | meaning |
|------|---------|
| 1 | composition with per-channel addition (saturating paddusb path when MMX present; LUT at 0x620b90 otherwise) |
| 3 | composition with per-channel subtraction |
| 5 | composition through per-channel 256-byte LUTs (static tables at 0x5a0b90/0x620b90 + channel<<8) |
| 9, 12 | explicit no-op |
| 11 | alpha blend, strength = param (0..0x100); the 32bpp path uses per-pixel source alpha scaled by param, quantized to 5-bit alpha steps in the 16bpp loop |
| 13 | ordered-dither (stipple) composition: worker 0x46d8f0 selects one of 16 threshold matrices (table 0x4cf144) by `param>>4` and tests a 4�--4 Bayer-style matrix at 0x4c5390 per pixel — a checkerboard dissolve whose density the param controls (same 0/0x100 edge rules as kind 11) |
| 0,2,4,6,7,8,10 and **all kinds ≥ 14 (incl. 17)** | plain copy with color key |

### 1.5 Script-level kind usage and the kind-17 fade [strong/inference]

Observed retail usage across every SDT script (only kinds 1, 7, 11, 17 occur):

- `(slot,17,'256-[16*reg0]')` �--54, plus �--4 with `256-[32*reg0]` — always inside
  a per-frame loop immediately after loading an opening/event bitmap, driven
  down from 256 to 0 over 16 (or 32) frames, then followed by
  `(slot,1,-1)` �--79 — the loop-exit state.
- `(slot,7,-1)` �--24 — set when (re)establishing normal bitmap display,
  e.g. after the strip-window or character setup.
- `(slot,11,'2*reg0')`, `(slot,11,64)`, `(slot,11,'64+[reg0*192/72]')` —
  ramps of the high16 param, i.e. alpha 0→256 or 64→256 over 72 units.

Facts that must be reconciled:

1. In the final blitters kind 17 falls into the plain-copy default (it is
   outside the 1..13 jump-table range) and kind 7 is plain copy too.
2. At the script level kind 17 with a descending param unambiguously drives a
   fade-in (nothing else in the loop touches the bitmap).
3. Kind 1 is the state scripts settle into after the fade completes and keep
   for the remaining 45-120 frames the image stays up — so at the script level
   kind 1 must render as a normal full-strength bitmap, even though the
   low-level kind-1 row function is additive composition.

**[inference]** The coherent reading is that the low16 kind is a bitfield-ish
composite: bit 0x10 selects a param-driven brightness/alpha ramp applied in
the mid-level pipeline (the animation/draw-command layer that consumes the
0xd8-byte command records built by 0x417070 — this layer also reads the words
at record +0xce/+0xd0/+0xd2, i.e. the high16 param words), while the low
nibble selects the composition mode. Under that reading:

- kind 1 = normal composition, full strength — the "settled" state.
- kind 7 = normal composition alternative used interchangeably in practice;
  treat as copy.
- kind 17 = 0x10|1 = same composition as kind 1 but with the high16 param
  applied as a brightness/opacity ramp: param 256 → fully dark/hidden,
  param 0 → full strength (the fade-in direction scripts use).
- kind 11 = uniform alpha blend, param 0..256 (0=invisible, 256=opaque),
  exactly as implemented in the blitters.

For implementation: approximate kind-17 as `opacity = 1 - param/256` (or
equivalently a multiply-brightness ramp toward black, which is visually what
the opening shows), kind 1/7 as opaque copy honoring color key, kind 11 as
`alpha = param/256`. This reproduces every observed script sequence. The exact
mid-level consumer of the kind-17 ramp is the one genuinely open sub-question
left in this lane; the blitter-level evidence in §1.4 is exact and should be
used for kinds 11/13 regardless.

### 1.6 SETBMPREVPARAM and flip flags [proven]

Only 2 script uses, both `(0,32)`. The draw-command record byte at +0xd4 is
bit-tested in the blitters: bit 0x10 = horizontal mirror, bit 0x20 = vertical
flip (proven by the direction-inverting pointer math at 0x417400-0x417531 and
0x418d25-0x418d4d). So REVPARAM 32 = vertical flip, 16 = horizontal flip;
the value is stored raw (not packed) and bits combine.

### 1.7 SETBMPBRIGHT pipeline math [proven]

Renderer 0x40ea40 computes, when slot byte +0x18==0, per channel c (bank-0
byte) and global bright g (ds:0x4ce88c/90/94, written by 0x40cd10):

```
if g <= 0x80:  out = c*g/128            // rounded division via sar-7
else:          out = c + (255-c)*(g-128)/128
```

and the bitmap-precise recoloring matches GPL `SetBmpInf::SetBmpBright`:
input r/g/b ≤ 0x80 darken (`r*2`, or 0xff at exactly 0x80) through the
multiply LUT `AlphaTable[src][v]`; values > 0x80 lighten toward white as
`src + (255-src)*((v-0x80)*2)/255`. Neutral is therefore (128,128,128);
script reset `(0,1,-1,-1)` writes (1,1,1) — effectively black — used only on
slots about to be hidden or reloaded.

---

## 2. Keywait feather: sheet indexing, visibility, timing

Evidence: state machine 0x48f7c5-0x4902c7 (jump table 0x4902dc, state byte
0xd6e711), counter word 0xd6e714, target word 0xd6e72e, frame timer 0x47dec0.

### 2.1 Assets [proven]

- `sys0010.bmp` and `sys0011.bmp` in GRP.PAK are each **1020�--34, 8bpp** —
  horizontal strips of **34 frames at 30px pitch** (frame size 30�--34).
  The two bitmap slots 0x50/0x51 (80/81) are loaded with system images
  0x9e/0x9f (158/159) of group 0x1b — the two feather variants (the strip
  pair sys0010/sys0011 are the only 1020�--34 sheets and match the pitch math
  exactly).
- Static window parts additionally use system image 0x96 (150): groups
  0x19/0x1a/0x1b.

### 2.2 Frame selection [proven]

Per tick of the animation state (0x48f8b9-0x48fa92):

```
counter = clamp(counter, 0, 89)           // 0x59; two independent counters at
                                          // ds:0xdafb88 (slot 80) and ds:0x4d2e58 (slot 81)
sx = ((counter / 3) % 40) * 30            // 30px pitch, counter ticks ÷3 per frame
SETBMPPOS-ish write (slot, x_endpos-2, y_endpos-2, sx, 0, 30, 30)
```

- Each frame is held 3 counter ticks. In practice the counter never exceeds
  89, so frames 0..29 of the 34-frame sheet are the working cycle (the % 40
  wrap never engages before the clamp/restart logic does).
- When a counter reaches 90 (0x5a) the corresponding slot is released
  (`40c5a0`) — end of one bob cycle; the restart threshold is randomized:
  `restart = 75 + rand()%120` (0x4b + x%0x78 at 0x48f9c5/0x48fa76), and the
  two slots alternate so the feather bobs with a pseudo-random cadence.
- The feather is positioned relative to the end-of-text position read from
  slot 4 through `40dbe0` (the text-layout cursor), minus 2px on both axes.

### 2.3 Visibility timing [proven]

- While text is printing, word 0xd6e714 accumulates `0x47dec0()`'s per-frame
  elapsed tick count (clamped at the target word 0xd6e72e). Only when the
  counter reaches the target — i.e. the typewriter text has finished — does
  the machine arm the feather states; word 0xd6e716 (-1) and slot-4 params
  are written through `40de00`/`40de20` to finalize the text plate, state
  byte 0xd6e711 is set to 4, and the feather strip slots become visible.
- State 4 (0x48f81e) performs the one-time setup: loads image 150 into slot
  80 with kind 1 (`40cc90(0x50,1)` — note the packed dword 1 = kind1/param0,
  consistent with §1.5's "kind 1 = normal settled state"), positions it from
  the config dwords 0x4d2e40-0x4d2e54 with a modulo-4 positional jitter.
- Slots 5..8 are hidden (`40dd00`) during the transition — those are the
  text-line plates, so the feather only appears after the text is fully
  committed.

---

## 3. Coordinate space: hit rects, bitmap space, output space

### 3.1 Bitmap coordinates are unscaled output-space pixels [proven]

Script-level geometry is written directly in final output pixels; there is no
scaling transform anywhere in the bitmap pipeline:

- content region `(0,0,78,800,444)` — 800�--444 at y-offset 78 (78+444=522);
- zoom pulses `(-40,-30,880,660)` — exactly 110% of 800�--600 centered;
- textback strips `(35,496,730�--52)` — x35..765 within an 800-wide frame;
- the backing store is 880�--660 with the 800�--600 game rect at offset (+40,+30);
  the renderer adds those offsets and crops, so script coordinates map 1:1.

### 3.2 The x636/y471 hit-rect maximum is the message-window footprint, not scaling [strong]

The layout rect table 0x4d2d50-0x4d2e20 (8 rows �-- 6 dwords, stride 24) is fed
row-by-row to the position writer 0x40d0e0 for system slots 0x48..0x4f
(72-79) — the message-window frame parts, all sourced from the same system
sheet (image 150). Decoded rows as (dx,dy,sx,sy,w,h):

| slot | dx | dy | sx | sy | w | h | part |
|------|----|----|----|----|---|---|------|
| 0x48 | 50 | 360 | 50 | 0 | 540 | 120 | main plate body |
| 0x49 | 5 | 360 | 5 | 0 | 45 | 120 | left edge |
| 0x4a | 588 | 360 | 588 | 0 | 48 | 120 | right edge |
| 0x4b | 14 | 370 | 1 | 122 | 31 | 76 | left side ornament/buttons |
| 0x4c | 14 | 446 | 1 | 198 | 31 | 24 | left bottom ornament |
| 0x4d | 604 | 370 | 33 | 122 | 22 | 50 | right ornament upper |
| 0x4e | 604 | 420 | 33 | 172 | 22 | 50 | right ornament lower |
| 0x4f | 592 | 451 | 192 | 120 | 10 | 20 | plate corner detail |

The window therefore spans **x5..636, y360..480** in the same unscaled
800�--600 space: the retail Routes bottom window is a 631�--120 plate anchored to
the left-of-center region, and hit rects (max ≈ x636/y471) simply cover that
window and its buttons. **No 640�--480→800�--600 scaling exists** — the rects are
small because the UI they hit-test is small. The y471 ceiling corresponds to
the window's inner interactive area bottom (the plate spans to y480).

---

## 4. Message-window versus top-of-screen monologue layout

### 4.1 Bottom window [proven/strong]

- GPL documents y422 for this engine generation; retail places the plate at
  **y360..480** per the table in §3.2 (generation divergence — retail is
  authoritative). Text prints inside the plate body region starting near
  (50+pad, 360+pad); the font is cell-based (see §5) with the GPL-documented
  cell advance of font-size px full-width / half-size px half-width and
  3-line pages.
- The strip window on slot 2 (`35,496,730�--52`) is the *choice/selection*
  strip series (frame selected by `sy=52*N`), a separate element below the
  plate.

### 4.2 Top-of-screen monologue [strong/inference]

The retail opening renders narration at the top without the plate. The
selection mechanism is visibility state, not a distinct layout table: the
window parts (slots 72-79) and text plates are hidden while the monologue
text plate prints at the top region inside the 800�--444 content area
(y78..522). Evidence: the keywait/visibility machinery drives slot-4 text
plates independently of the window parts, `SETBMPDISP` slot-2 usage toggles
the strip window separately, and the opening scripts never load the window
parts before the first monologue. Exact text origin/cell metrics in each mode
remain the one soft spot here: the text renderer keys origins off the slot-4
plate positions, which the runtime should reproduce as:

- bottom mode: text origin ≈ (50+26, 360+26) in output pixels, 28px cells
  (font28), line height = font size, 3 lines/page (GPL metrics).
- monologue mode: same cell metrics, plate origin moved to the top content
  band (y≈78+pad).

**[inference]** Treat the mode choice as "window parts visible ⇒ bottom
layout, otherwise monologue layout"; the script controls it entirely through
bitmap visibility, so no separate layout flag needs to be reverse-engineered
for correct rendering.

---

## 5. Retail font loading and format

### 5.1 Names [proven]

- Retail builds font member names with the printf formats
  **`font%02d.fd%d`** (rdata 0x4d2028) and **`font%02d.fk%d`** (0x4d2018):
  first arg = font pixel size, second = index (0 in practice).
- FNT.PAK contains exactly: `font14.fd0` (557995 compressed), `font20.fd0`,
  `font28.fd0`, `font14.fk0`, `font28.fk0` — sizes 14/20/28.
- There are **no** `mainFont.fnt`/`systemFont.fnt`/`.fnt` strings anywhere in
  the binary, and no bare `fd0`/`fk0` names — the GPL-era simpler names do
  not apply to retail. `msg_font` (rdata 0x4d2540) is the config key.
- Font state table: 8 slots �-- 20 bytes at 0xcb1978-0xcb1a18, indexed by font
  size; fd file loaded by 0x409f70, fk file by 0x409ed0 (both from the pack
  at ds:0xcb1a18). A `CreateFontA` import exists but is for system-GDI text
  (config/backlog UI), not the message pipeline.

### 5.2 Format cross-check [strong]

- Decompressed sizes scale exactly with glyph area: font28.fd0 is precisely
  4.000�-- font14.fd0 (2783788 vs 695947 bytes = (28/14)²), font20.fd0 is
  2.04�-- ((20/14)²) — the glyph bitmaps are stored uncompressed at exact pixel
  size behind a shared index structure, consistent with the GPL-documented
  nibble (4bpp) format.
- fk0 files are uniformly ~1.31�-- the fd0 size at both sizes — consistent with
  a second glyph plane/variant of the same font (the outline weight used by
  the engine's black-outline text rendering; GPL `OutputOutlineFont`).
- The file begins with a sparse small-value index region (font14.fd0: first
  nonzero byte at 0x3f, entries consistent with a lead/trail coverage table;
  most leading entries zero). Nothing observed contradicts the GPL
  documentation (8034 glyphs, 189 trails per lead, ASCII block at lead 42).
  The subsequent patch-0094 implementation does not reproduce that sparse
  table verbatim; it treats the payloads as compact contiguous glyph records
  indexed by the CP932 coverage ranges, validates the exact retail fd0/fk0
  lengths and nibble/row alignment, and passed first-message visual validation
  against retail Routes. Edge glyphs outside that covered first-message sample
  still need broader visual validation before claiming exhaustive parity.

### 5.3 Rendering [strong]

Text is rendered as nibble-antialiased bitmap glyphs with black outline
(GPL `OutputOutlineFont` semantics), cell-advanced: full-width glyph advance
= font size, half-width = font size / 2 (GPL `msgWnd.cpp` width logic,
line-wrap at `widthOffset + FontSize*2 > msgWndWidth`). Font size selection
is per context: 28 for message text, 14/20 for UI/backlog/rubi.

---

## 6. Supporting machinery worth reusing

- 0x4a0450 builds five heap LUTs at init: ds:0xde2700 (64KiB), ds:0xde2704
  (2MiB), ds:0xde2708/0c/10 (64KiB each) — the alpha/multiply blend tables
  (GPL `AlphaTable` equivalents); ds:0xde2708 is indexed as a 2D byte LUT
  `[a+b]` for saturating-add composition.
- The blitter record builder 0x417070/0x4171f0 packs ~50 parameters into a
  0xd8-byte command record; words at record +0xcc..+0xd3 carry
  (kind, param, revparam, aux) as 16-bit pairs — this is where low/high 16-bit
  packing lands before the pixel loops.
- Global bright adjust ds:0x4ce88c/90/94 (writer 0x40cd10) applies to every
  slot whose byte +0x18==0 — this is the scene-wide dim/brighten channel,
  independent of per-slot SETBMPBRIGHT.
- Frame timing: 0x47dec0 returns elapsed frame ticks consumed by the keywait
  machine; 0x47df20 is the frame boundary. WAIT counts interpreter ticks,
  TWAIT wall-clock ms, RUN a frame yield (as already documented in the
  runtime plan).

## 7. Interactive message-engine semantics [proven against GPL behavior, structurally validated against retail scripts]

Validated 2026-12-21 during the patch-0095 interactive-slice implementation;
the behavioral source is the archived GPL Aquaplus fan-disc engine
(`github.com/autch/aquaplus_gpl`, reference only — no code copied), cross-checked
against retail Routes script structure. Implementation detail lives in
`docs/leaf-legacy-runtime-plan.md` (2026-12-21 section); the durable semantics:

1. Text opcodes are re-entrant blocking operations. The interpreter re-invokes
   the opcode every frame; the PC only advances when print + waits complete.
   Scripts carry no explicit wait opcodes around dialogue.
2. There is no implicit end-of-text wait. `\k` inline controls are hard stops;
   param1==2 messages additionally stop at end-of-text unless the final action
   was already a consumed stop (e.g. trailing `\k`). param1==1 messages flow
   continuously — retail scripts exploit this by placing a leading `\k` at the
   start of the *following* string.
3. param1==2 completion sets clear-before-next; the next message opcode clears
   the window at entry before printing.
4. Pages hold 3 lines. Overflow (newline or glyph wrapping/typing onto line 4)
   stops; the advancing click clears the page. Overflow directly after a
   consumed stop clears immediately without an extra stop.
5. Clicking while printing sets at-once: the burst (including `<W>` timed
   waits) completes instantly, but `\k` stops still hold.
6. Typewriter: at most one glyph per frame, plus a per-glyph delay of
   `(10-msgSpeed)*10` ms (default msgSpeed 6). msgSpeed 10 disables pacing
   entirely.
7. Wrap uses the font-cell metric: wrap when pen+2*fontSize exceeds the text
   width, except kinsoku forbidden-head glyphs (`、。，．…・？！゛゜ヽヾゝゞ々ー）］｝」』♂♀`)
   which only wrap at pen+1*fontSize (they overhang the line end instead of
   starting a new line).
8. `^`/`~` in engine text print as space/comma; `<W>` units are 1/30 second;
   `<Fnn>`/bare `>` set/reset font size; `<Rbase|reading>` consumes base-text
   width with the reading rendered in a 14px system font above the line.
9. GPL geometry constants (bottom window): plate at window offset (20,26) of
   (0,422) in 800x600, msgWndWidth 728, height 120, font 28, rubi allowance 12.
   Retail Routes monologue uses the empirically matched top-of-screen constants
   instead; retail wrap-width/cadence calibration against later-state captures
   is still open.

## 8. Fan-disc archive formats (Aruruu to Asobo 2004 / Kusari 2005) [proven]

Decoded 2026-12-21 from the owner-local retail discs; extractor tooling is
`tools/leaflegacy_lac.py`.

1. Both discs ship a single master installer archive `disc1Data.LAC` inside
   the ISO. Master format: `LAC\0` + u32 count, entries at stride 120 from
   offset 8 — plaintext null-padded CP932 name (backslash subdirs allowed),
   u32 size at +0x4c, u32 duplicate size at +0x50, u32 absolute data offset at
   +0x58. Members are stored uncompressed.
2. The inner per-game `.PAK` archives (this generation uses `LAC\0`, not the
   Routes `KCAP` v2 container): u32 count, then 40-byte entries — 31-byte
   bitwise-NOT-obfuscated CP932 name, u8 compress flag at +31, u32 pack size
   at +32, u32 seek point at +36. Compressed members carry a u32 output-size
   prefix followed by the GPL LZSS variant (4 KiB ring zero-initialized,
   insertion at 4078, flags LSB-first) — note the ring is zero-filled, unlike
   the retail KCAPv2 variant which space-fills.
3. Aruruu (`FanDisc4.exe` launcher plus embedded `Routesミニシナリオ`): all 10
   Routes-mini SCRIPT.PAK members parse end-to-end with the retail-Routes SDT
   parser using identical opcode families (2,478 instructions) — GPL-generation
   SDT is binary-compatible with retail Routes. The launcher game's own
   0000.SDT does not (extended/divergent opcode generation).
4. Kusari (`kusari.exe` SHA-256 prefix `7b1e030f5df5a38b`, SCRIPT.PAK sha256
   prefix `6cf5a26c92a7d42a`): same SDT container (`4c 00 46 00` magic), but
   160/188 members fail parsing with the retail-Routes opcode table — the
   documented divergent opcode-table generation is confirmed empirically.
   Kusari opcode-table recovery (from kusari.exe disassembly) is a separate
   reversing task and the natural second-profile driver.

## 9. To Heart 1997 original (LVNS Vol.3 v1.0) [proven]

Triage 2026-12-21 from the owner-local 1997-05-23 retail disc (extracted
inputs preserved in `workspace/disc-images/toheart97-extracted/`):

1. The disc volume `TO_HEART` is a MODE1/2048 data track plus CD-DA audio
   tracks. Root files: `LVNS3.EX` (main executable, extension truncated),
   `LVNS3.ALB`, `LVNS3.ID`, `LVNS3DAT.PAK` (39 MiB), `LVNS3SCN.PAK` (1.1 MiB),
   `MKFONT.EX`, factory `LVNS3_*.SAV` slots.
2. `LVNS3.ID` identifies the game as "Leaf Visual Novel Series Vol.3 —
   ToHeart, for Windows95 Version 1.0". LVNS3 is the series-volume name
   (Shizuku/Kizuato/ToHeart lineage), not an engine v3; the renewal's v3.00
   is the engine version of the same volume line, so the documented
   original-versus-renewal gap is v1.0-vs-v3.00 within one series volume.
3. Both pack files start with a `LEAFPACK` magic followed by obfuscated/
   encrypted index data — a distinct encrypted-container generation unlike
   both Routes KCAPv2 and the later `LAC\0` generation. xlvns-family tooling
   targets this generation.
4. `MKFONT.TXT` documents install-time font generation: the game renders its
   bitmap fonts from seven Windows system typefaces at install time rather
   than shipping fd0/fk0-style font archives — an earlier text-rendering
   generation than Routes.
5. Cross-generation container summary as now evidenced: ToHeart97 = encrypted
   LEAFPACK; retail Routes = KCAPv2 with space-filled LZSS ring;
   Aruruu/Kusari generation = `LAC\0` master + inner packs with zero-filled
   LZSS ring. Profiles must therefore key container codec AND opcode table,
   not just opcode table.

## 10. Scoped inline markup: speed/color/font/accent tags and the push/pop stack [proven]

Decoded 2026-12-21 from the retail DVD binary itself (static disassembly of
the message printer), cross-checked against the GPL family (`Routesおまけ`
msgWnd.cpp, `鎖` msgWnd.cpp, ToHeart2 text.cpp) and validated against retail
script corpus usage. Implemented in patch 0101; validation evidence in
`runtime/leaflegacy/evidence/host-markup-0101/validation-summary.json`.

### 10.1 Tag dispatch structure [proven]

1. The retail message printer dispatches markup through two-level jump
   tables: an outer character dispatch at VA 0x4a2d38 and a tag-letter
   dispatch at VA 0x4a2e30. Tag letters map to typed scope frames:
   type 1 = C/c color, type 2 = F/f font size, type 3 = R/r ruby,
   type 4 = A/a accent, type 5 = S/s speed, type 6 = W/w wait,
   type 0 = D/d digit.
2. All scoped tags share one push/pop stack with nesting depth limit 15
   (matching ToHeart2 `tag_cnt >= 15`). Each frame records the tag type plus
   the backed-up prior state for that type.
3. The bare `>` close handler at VA 0x4a27c5 pops the innermost frame and
   restores state per type: color index, font size, accent flag, speed state.
   This is LIFO — nested `<c5<s10....>>` closes speed first, then color.
4. The open tag consumes only `<`, the letter, and following decimal digits
   (digit parser at 0x4a2ed0, multi-digit aware). **The enclosed text prints
   as ordinary glyphs** — this is the central correcting finding over earlier
   GPL cross-inference, which had `<S` swallowing or skipping content.
5. Unknown tag letters — including N/n, which retail Routes does not implement
   as a name-plate directive — consume only the letter byte; the remainder is
   ordinary text.

### 10.2 Speed scopes `<Sn` / `<sn` [proven]

1. The digit indexes a jump table at VA 0x4a2e88:
   0->100, 1->80, 2->60, 3->40, 4->20, 5->10, 6->6, 7->4, 8->2, 9->1, 10->0,
   in fractional-frame units. Identical to the ToHeart2 text.cpp switch.
   Digits above 10 are ignored (the scope still pushes).
2. The units feed a fractional-frame accumulator at VA 0x4a2f40 (verbatim the
   ToHeart2 TXT_GetMsgSpeed): per glyph, frames charged = units/10 plus
   carry/10, with carry = (carry + units%10) % 10 in tenths. Speed therefore
   changes glyph pacing smoothly — e.g. units 6 (digit 6) charges a frame
   every ~1.67 glyphs rather than stuttering.
3. Corpus usage: 178 `<S` + 143 `<s` across the scripts. Uppercase/lowercase
   are the same scope type in the tables; the case difference is not semantic
   in retail. The narrative/debug split observed in corpus content is
   authorship convention, not engine behavior.
4. **Empirical validation (2026-12-21, evidence
   `runtime/leaflegacy/evidence/tagged-cadence-0001/`)**: a test line patched
   into staged 00010.SDT — `<s2` + 15-glyph span + close + 14 control glyphs —
   printed click-free at msg_wait 2 shows the tagged span at a constant
   ~144ms/glyph (all 15 glyphs resolved individually, alternating narrow
   interpunct / wide kana frontier steps in exact structural order) versus
   ~22ms/glyph for the untagged control after the scope close — ratio ~6.5
   against the exactly-6 prediction at capture quantization noise, and the
   absolute pump-rate cross-checks agree (144/6 = 24ms pump iteration matches
   the control's ~22-24ms at 1 frame/glyph). The acceleration boundary sits
   exactly at the `>` close position. The scope therefore replaces the base
   cadence outright while active — not additive, not multiplicative — and
   s2 = 60 units = 6 frames/glyph is behaviorally exact. Generation note:
   the fan-disc GPL msgWnd.cpp (`Routesおまけ`) has INERT `<s` handling
   (`msgBuf += 3` skip) — the live accumulator exists only in the newer
   retail generation, so this validation could only come from the retail
   binary itself.
5. Harness enabler behind the capture: an 8-byte LOADSCRIPT overwrite at the
   00000.SDT instruction-stream base jumps directly into any target script
   (the ~6-minute montage ride becomes a ~15s boot-to-scene), and
   exact-length string replacement plus `write_kcapv2_uncompressed` rebuild
   patches arbitrary test content into print instructions — retail executes
   type-0 uncompressed members natively (the `bCompress` loader branch).
   Tooling: `tools/leaflegacy_tagprobe_build.py`,
   `tools/leaflegacy_tagprobe.ps1` (`-PatchedSdt`, `-BlackoutSeconds`).

### 10.3 Color scopes `<Cn` / `<cn` [proven]

1. The digit is a direct index into an 18-entry RGB table at file offset
   0xd5258 (VA 0x4d5258) of the retail executable, byte-exact identical to
   the ToHeart2 GPL FCT table, and referenced from live glyph-render code at
   0x4a21b7/0x4a26bc. Index 0 is white (the default).
2. Glyphs stamp the active color index at print time; the fill layer
   modulates the glyph bitmap toward the table color. Scoped color restores
   to the backed-up index at the closing `>`.
3. Corpus usage: 51 `<c` + 6 `<C`. Same type in the tables — case is not
   semantic.

### 10.4 Font, accent, digit scopes [proven structurally / inert in corpus]

1. `<Fnn` pushes a font-size scope (type 2) with the multi-digit size value.
   Corpus: 4 uses. Retail rasterization of non-28 sizes is unresearched; the
   implementation keeps the advance-scaling approximation.
2. `<A>`/`<a>` pushes an accent scope (type 4). Zero corpus uses in Routes;
   implemented for pop accounting only, visually inert.
3. `<D>`/`<d>` digit scopes (type 0) exist in the dispatch tables but their
   retail purpose is unknown and unused by the corpus; inert.
4. `<W>`/`<w>` wait scopes (type 6) and `<R` ruby (type 3) are handled by
   their own lanes; ruby is implemented per patch 0098.

### 10.5 State lifetime [strong]

Tag state is per-message: the retail print state (including the stack) is
local to one message-print invocation, so unbalanced scopes never leak across
jobs. The implementation resets tag state at job boundaries.

### 10.6 Corpus fit evidence [proven]

178 `<S` + 143 `<s` + 51 `<c` + 6 `<C` + 4 `<F`/`<f` uses across all retail
SDT scripts, including nested `<c5<s10....>>` double-close shapes that require
the stack model (a flat toggle model cannot represent them). Zero `<A` and
zero `<D` uses.

## 11. Typewriter cadence: msg_wait sweep calibration [proven empirically]

Evidence: retail captures of the classroom scene at each registry msg_wait
value (tools/leaflegacy_cadenceprobe.ps1 harness — staged windowed boot,
native DirectDraw, gdigrab full-rate capture), measurements embedded in
runtime/leaflegacy/evidence/retail-cadence-0001/cadence-measurements.json.
Implemented in patch 0106.

### 11.1 Where engine-printed text begins [proven]

1. The entire opening — bilingual prologue AND the raid montage — is
   pre-rendered image strips (69 `op*.bmp` entries in GRP.PAK: text strips
   composited over backgrounds). The montage "dialogue" appears in no script;
   00000.SDT (19KB) is pure choreography. This is why early probes measured
   instant printing everywhere: none of that text is engine-printed.
2. Real engine text starts at the classroom scene (00010.SDT). The first
   prints are automatic on scene entry (the chime lines with `\k\n`
   click-waits). Classroom lines are untagged — zero `<S` tags in 00010.sdt —
   so their pacing is controlled purely by the registry msg_wait state.

### 11.2 The sweep measurements [proven]

The identical 25-glyph line 「てめえ、何の恨みがあって人の爆睡を邪魔するんだ！」
prints after a click-advance in every run:

| msg_wait | print duration | per glyph | structure |
|---|---|---|---|
| 3 | ~800ms | ~32ms | one glyph per ~33ms tick |
| 2 | ~412ms | ~16.5ms | half the mw3 cadence, ratio 1.94 ≈ exactly 2 |
| 1 | unresolved-fast | ~7ms avg | multiple glyphs per capture frame (~3.7/26ms) — burst emission |
| 0 | atomic | 0 | whole lines appear in a single capture frame |

1. The mw3:mw2 ratio of exactly 2 matches the reversed accumulator
   velocities (1 vs 2 units per frame); mw1 bursts are consistent with 4
   units/frame quartering the mw3 cadence. Absolute scale: one glyph per
   ~33ms at msg_wait=3.
2. msg_wait=0 atomic appearance confirms the disassembled 9999-units
   instant-print bypass behaviorally.
3. The registry msg_wait demonstrably drives cadence — the same line prints
   at measurably different rates across runs, and absent keys keep the
   compiled default 2 (binary loader validated).
4. No evidence of a GPL-style kuten punctuation pause: the measured line
   carries one 、 and its duration is fully explained by flat per-glyph
   pacing. A small pause cannot be excluded at capture noise but is not
   required; documented as an open question.

### 11.3 Implementation model (patch 0106)

The typewriter is the retail fractional-frame accumulator in shape:
printing frames deposit 10 tenths of a virtual frame each and every glyph
withdraws its cost — sub-frame costs emit multiple glyphs per pump frame
(the retail msg_wait=1 burst structure) and fractional costs pace smoothly.
msg_wait 1/2/3 map to 5/10/20 tenths of the virtual 60fps frame per glyph
(8.3/16.7/33.3ms), sharing the `<S>` digit-table scale so the config base
and scoped `<Sn>` overrides share one accumulator. The GPL
`(10-msgSpeed)*10`ms approximation (40ms/glyph at default, 2.4x slower
than retail) is replaced across runtime/FFI/host config surfaces.

## 12. Cooperative frame pacing: effect/transition timing [proven against the Routes-generation GPL source and empirically against retail captures]

Evidence: semantics verified opcode-by-opcode against the aquaplus_gpl
`Aruruu-to-Asobo/Routes-omake-shinario` mirror — the exact retail Routes
engine generation (same EscParam interpreter, same c_disp/g_disp/c_cls
graphic layer, same enum values) — with generation drift cross-checked
against the Kusari mirror. Implemented in patch 0107; validation in
runtime/leaflegacy/evidence/frame-pacing-0001/.

### 12.1 The engine heart [proven]

1. `EXEC_ControlTask` is the frame pump: WAIT/TWAIT states tick once per
   pump, then `while(EXEC_CallOprControl(mode))` bursts opcodes until one
   returns FALSE. The main loop cycles at FPS_CYCLE=16ms — the 62.5fps
   nominal frame rate, quantized as 1/60s virtual frames in the
   implementation.
2. Burst-ending handlers: WAIT(37)/TWAIT(38)/RUN(39)/SLOAD(40) all
   `ret = FALSE` — RUN is a frame boundary purely through the burst loop,
   no timer. WAIT counts param interpreter pumps (WaitCounter/WaitEnd);
   TWAIT is wall-clock `timeGetTime() + param` ms.
3. Re-entrant blocking events: opcodes like ESC_C/B/BC park the PC
   (EOprFlag arm-then-poll) until their effect resolves — the script
   cannot advance while a fade runs. This is the architectural heart of
   retail choreography: text never prints ahead of its scene.

### 12.2 Effect timing matrix [proven]

| opcode | blocking rule | duration | interruption |
|---|---|---|---|
| WAITFRAME(212) | always | param0/60s wall-clock, zero -> 30 | click (push_action), data_skip, bAlreadyRead |
| SETSHAKE(171) | param2 > 0 | param2*2 interpreter frames (counted per pump) | none |
| C(86) | in_type in {0,1,2} after normalization | param7 frames wall-clock, default 30 | G_SKIP only |
| CR(87) | out_type == 0 AND char present | param2 frames, default 30 | G_SKIP only |
| SETCHAR(174) | never — return ignored | (fade still animates visually) | — |
| WAITCHAR(179) | while the char's fade-in deadline is in flight | (deadline inherited) | G_SKIP only |
| B/BC/BT/BCT/V/H | chg_type != _BAK_DIRECT(-1) | param3 frames wall-clock, default 30 | G_SKIP only |
| FB(79) | always | param3 frames wall-clock | G_SKIP only |
| CW(93)/CRW(94) | never | — | — |

Generation-drift traps documented because the mirrors disagree:

1. WAITFRAME click-interruption exists in the Routes generation
   (`keyState.push_action` in the end condition) but NOT in Kusari
   (G_SKIP only) — the Routes mirror is authoritative here.
2. SETSHAKE is frame-counted (param2*2 per-pump ticks) in Routes but
   wall-clock in Kusari.
3. The `_CHR_DIRECT` enum value itself drifts: -1 in Routes, -2 in
   Kusari. EOprC's normalization `-1 -> 0` then `-2 -> -1` is live code
   in Routes (script -2 means direct) but dead in Kusari.
4. in_type blocking covers the slides 1/2 as well as FADE(0) — c_disp's
   switch default branch arms the deadline for everything except
   DIRECT/WAIT(3)/WAVE(4).

### 12.3 Character state interaction [proven]

1. c_cls falls through its slot loop and returns TRUE for characters not
   present in any slot — CR on an absent character never blocks. Corpus
   scan: at most 6/347 fade-type CRs even plausibly target absent
   characters (static scan artifacts; runtime tracking is exact).
2. ESC_SETCHAR ignores the c_disp return — the fire-and-forget variant.
   SETCHAR+WAITCHAR is the corpus's real synchronization pattern (125 +
   128 uses): display with a fade, continue choreography, block later
   until the fade completes.
3. g_disp clears every character slot when bak_clear=TRUE — passed
   explicitly by B/V/H (and BT) but NOT by BC/BCT (default FALSE) —
   so hard background changes reset the cast while crossfades preserve it.
4. During any blocking background transition the message window is
   force-hidden (msgWnd.ForceHide in the arming branch).

### 12.4 Corpus grounding (all 384 retail scripts)

ESC_C 4162 uses (90% absent in_type = blocking 30-frame fades), WAITFRAME
1158 (values 1-120, 30 dominant), SETSHAKE 558 across 103 scripts,
B-family ~2900 non-direct transitions (CFADE dominant; durations -1/15/60/
30/10), CW/CRW 507/190 non-blocking. The classroom scene alone exercises
CFZOOM4 transitions, shake impacts, and wait-type entrances.

### 12.5 Implementation notes (patch 0107)

Every pump is one 1/60s virtual frame; the session parks execution at
virtual-time deadlines instead of retail's re-entrant polling (visual
application is instant in this slice, so the park is semantically
equivalent — the interpreter cannot reach the next instruction until the
effect's deadline passes). Plus-or-minus-one-frame fenceposts in the
arm-then-poll structure are documented but deliberately not tuned: they
sit below capture measurement noise.

### 12.6 Retail capture validation [proven empirically 2026-12-21]

Evidence: `runtime/leaflegacy/evidence/retail-transition-pacing-0001/`.
Method: 80fps gdigrab capture of retail Routes with a click-free blackout
window (t+15..480s), covering the self-playing prologue strips + raid
montage and the click-driven classroom scene. The montage self-plays with
zero input (00000.SDT contains only WAITFRAME/WAITTIME/WAITCHAR waits —
no input-blocking opcodes).

**WAITFRAME wall-clock — CONFIRMED exact.** Prologue/montage shot-change
intervals cluster tightly at integer multiples of the 1/60s quantum:
1.605s mean (n=15, spread 0.02s) ≈ 96 frames, 6.914s (n=7) ≈ 415 frames,
11.700s (n=3) = exactly 702 frames. The irregular values (415/702) are
consistent with music-synced absolute-time anchors; either way wall-clock.
Critically these intervals are NOT dilated even though pump-driven effects
in the same capture ARE (below) — the differential is the validation.

**SETSHAKE pump-counted — CONFIRMED with the GPL waveform fingerprint.**
The classroom `SETSHAKE [3,16,10,4]` (TXT_SHAKE, amp 16, param2 10 →
look_max 20) displacement series matches `16*(20-step)/20*sin(20°*step)`
position by position: up-peak +12px observed vs +12.6 model at step 4,
down-peak −5..−6 vs −5.5 at step 13, and the distinctive +0.3px positive
tail blip at step 19. Duration measured ~560ms vs 333ms nominal — dilated
�--1.7 — but the typewriter cadence in the same capture is dilated by the
same factor (chime-line print 18-31ms/glyph vs 16.5 nominal). Both are
pump-driven; the retail pump loop slowed to ~28ms/iteration under capture
CPU load (the Sleep floor throttles minimum iteration time only; heavy
DirectDraw-emulated rendering plus gdigrab/x264 contention stretches the
loop body). Wall-clock deadlines do not dilate — hence the differential.

**Render-skip architecture corroborated.** Screen content holds 4-6
capture frames (50-75ms plateaus) then jumps in multi-step increments —
consistent with the GPL frame-skip path (pumps continue at iteration rate,
draws skip under load, shake positions sampled at draw completions).

Implementation impact: none — patch 0107's nominal GPL semantics are the
faithful model. Retail pump dilation is hardware/load-dependent behavior,
not engine semantics. The ±1-frame arm-then-poll fenceposts remain open
but bounded below capture quantization (~65ms).

## 13. Background transition interpolation [proven against the Routes-generation GPL source; host-validated pixel-exact]

The second half of the transition model (the first half being 0107's
pacing): how `g_disp`-armed background transitions actually render.

### 13.1 Type routing — the CFADE fallback surprise [proven]

`g_disp` (`Routesおまけシナリオ/source/graphic.cpp`) arms transitions
with a non-obvious routing: `in_type` is initialized to `_BAK_CFADE`
for **every** non-direct type, and only `chg_type >= _BAK_PATTERN0`
(40) overrides it with the script-passed type and loads the
`f00%02d.bmp` mask (`chg_type & 0x7f`) from GRP.PAK. Consequences:

* Types 0/1 (`_BAK_FADE`/`_BAK_CFADE`) render as linear crossfades.
* **Types 2-39 — slides U/D/R/L, zooms CFZOOM1-4, diagonals DIA1-3 —
  render as plain crossfades in this engine generation.** No mask is
  ever loaded for them and `in_type` stays CFADE. (Generation caveat:
  other Leaf generations may route them geometrically; retail Routes
  is this generation.)
* Pattern types carry high bits in practice: corpus values like
  128/138/158/205 mask with `0x7f` into `f0000`-`f0077` mask indices.
  59 `f00XX.bmp` masks exist in retail GRP.PAK; they are 800x600 8bpp
  viewport-sized grayscale bitmaps.

Corpus grounding across all retail scripts (param0 is the type, param3
the duration in frames defaulting to 30): CFADE dominates with 1420
B-family uses, pattern types ~290, raw slide/zoom types ~60 combined.

### 13.2 The two blend families [proven]

`drawBack` renders armed transitions through exactly two blend paths:

* **BltFast2** (types 0/1 and everything non-pattern): linear
  crossfade, `alpha = 0xff * elapsed/duration` clamped to 255,
  output `old*(255-alpha)/255 + new*alpha/255` per channel via the
  integer AlphaTable.
* **PtnFade** (pattern types): per-pixel threshold sweep,
  `add = 0x1fe * elapsed/duration`, per-pixel
  `alpha = clamp(add + mask[x,y] - 0xff, 0, 0xff)`, same alpha blend.
  **High-mask pixels lead the sweep** — a pixel at mask value 0xff
  reaches full alpha at the midpoint, while 0x00 pixels only begin
  transitioning past it. The mask lookup is viewport-aligned (masks
  are exactly 800x600).

The snapshot (`bak_backColorBuf`) is a copy of the display composite
taken at arm time *before* the new background loads; the blend target
is the live composite. `sysInf.bShowMsgwin = off` for the whole
blocking poll — the message window vanishes while a background
transition runs (the snapshot technically contains the last drawn
text, which therefore dissolves with the old scene).

### 13.3 Implementation notes (patch 0108)

* The compositor snapshots the backing composite at arm time and
  recomputes the blend per virtual frame while in flight; the two-tier
  composite cache cannot apply to time-varying output and is bypassed
  for the duration.
* Expiry restores direct compositing exactly at the pacing deadline,
  mirroring retail's `in_type` reset to `_BAK_DIRECT`.
* The blend shares the deadline 0107's pacing already computes — one
  virtual-frame clock drives both execution suspension and visual
  interpolation.
* Validation: unit tests pin exact BltFast2 midpoint and PtnFade
  sweep-ordering math; the `leaflegacy-transition-probe` harness
  captured three CFADE episodes in the retail boot montage spanning
  ~31 frames each (30-frame default plus the documented arm/poll
  fencepost) with mid-transition frames pixel-exact at
  `(early+late)/2` within 0.13 mean absolute pixel difference;
  regression gates byte-exact (visual proof 65/65, FFI 64/64) since
  capture points sit at text stops after transitions complete.
  Evidence in `runtime/leaflegacy/evidence/transition-blend-0001/`.

### 13.4 Open follow-ups

* **ESC_FB color fades** (176 corpus uses) keep 0107 pacing but no
  interpolation: faithful FB requires modeling retail's stateful
  `backColorBuf` accumulation — the brightness-adjusted composite
  persists until the next background event, which the current
  stateless recompositing architecture does not represent.
* **Character fades** keep pacing only — sprites do not render yet.
* The snapshot excludes window text (minor dissolve-vs-vanish delta).
* Retail capture validation of the PtnFade sweep shape/direction is
  planned with the jump-patch harness; CFADE math is exact GPL.

## 14. Audio engine semantics: the ESC_M/SE families [proven against the Routes-generation GPL source; host-validated byte-exact]

Reversed from `Routesおまけシナリオ/source/soundDS.h`,
`soundDS.cpp`, and the surviving `Escript.cpp` handlers; validated
through the host regression gates and a deep-drive command trace in
`runtime/leaflegacy/evidence/audio-semantics-0001/`.

### 14.1 The music opcode is ESC_M, not the PlayBgm family [proven]

The GPL opcode table carries a full ESC_PLAYBGM/PLAYBGMEX/STOPBGM
family, but every one of those handlers is sanitized in all mirrors
— and the retail corpus explains why: **zero uses**. Music is driven
by `ESC_M` (op 99, 861 corpus uses) with `ESC_MS` (100, 625 uses),
`ESC_MW` (103, 290), `ESC_MV` (102, 26) control, plus `ESC_MLW`
(40 uses) which is a plain no-op advance in this generation. Typical
M params are `(track, 0|-1, -1, -1)`; only param0 is consumed.

`ESC_EOprM` calls `ChangeMusic(bgmHandle, pack_bgmfile, param0,
TRUE, 0)`. `ChangeMusic` (`soundDS.cpp`) semantics:

* Member search order: `BGM_%03d.ogg` first, then the intro/loop
  pair. Retail archives name the pair `BGM_NNN.oggA`/`.oggB`; the
  filename ending in `_A` triggers the `_B` variant as `nextStream`,
  and when the intro stream hits OGG_DEC_END the loop member opens
  seamlessly and repeats. Plain singles retire at natural end.
* Same-track replay while playing is a no-op
  (`orgMusicNum == num && status != PCM_FADEOUT` → return). The same
  number during an in-flight fadeout is NOT a no-op — it re-queues.
* Every change routes through the fade-then-start queue (bFade=TRUE):
  the outgoing track fades and the replacement chains behind the fade
  completion — there is no simultaneous crossfade mix.
* Volume = `sysInf.bgmVolume * 0xff / 10` (user scale 0..10).

### 14.2 Fade mechanics: the fo_exec thread [proven]

`FadeOut` arms `fo_frame` iterations (default 25) of a thread that
sleeps `fo_fps = 33ms` per step; each step sets the logarithmic dB
volume `log10((bgmVolume/10.0) * fo_step/fo_frame) * 20 * 100`. On
completion the thread stops the buffer, resets position, and chains
the queued next music. The implementation models this as virtual-ms
deadlines: `fadeout_until = now + frames * 33`, completion processed
per pump frame — the same asynchronous relationship without threads.

`ESC_MS`: param0 is the fade in frames, -1 normalizes to 25; fade>0
arms the ramp, otherwise hard stop. `ESC_MW` (`EOprMW`) polls
`FadeOut(bgmHandle)` re-entrantly — critically, **when music is still
playing normally the MW call itself arms the default fade** and then
waits on it; when the buffer is stopped it passes instantly. Blocking
pacing in the implementation reads the armed deadline: exact because
the interpreter is suspended and nothing can interrupt the fade.

### 14.3 Sound effects: the SE family [proven]

`PlayEffectNum` formats `SE_%04d.wav` in UEB.PAK — plain PCM WAV
(22050 mono / 44100 stereo/mono mix). `ESC_SE` plays on fixed channel
0 with param1 volume, **-1 normalized to 0xff** (`EOprSE` exactly);
`ESC_SEP` parameterizes channel(param0)/number(param1)/loop(param3)/
volume(param4, passed raw); `ESC_SES` stops a channel; `ESC_SEV`
writes volume. Volume formula: `vol * sysInf.seVolume / 10`.

`ESC_SEW` (107, 16 corpus uses) blocks while the channel status is
not PCM_STOP — skip key / bAlreadyRead interruption belongs to the
unimplemented skip slice. Non-looping effects end at start+duration
probed from the WAV bytes; **looping channels block indefinitely**,
matching retail's hard wait. `ESC_SEVW`/`ESC_MP` have zero corpus
uses; SEVW passes trivially since SE fadeout is never armed here.

Channel count divergence: GPL `hEvtSndMax = 2` but the corpus indexes
channels 0-5 (SEP usage ch0:207, ch1:33, ch2:9, ch3:7, ch4:2, ch5:10)
— the retail generation carries more event-sound handles. The
implementation sizes 8.

### 14.4 Retail asset formats [proven byte-exact]

* BGM.PAK (60 members, 91MB): 31 plain `BGM_NNN.ogg` singles + 14
  `.oggA`/`.oggB` intro/loop pairs + one zero-byte extensionless
  member literally named `wav`. Standard OggS containers.
* UEB.PAK (385 members, 189MB): `SE_NNNN.wav` plain PCM WAV with
  mixed-case member names (case-insensitive lookup handles both).

Duration probes — Ogg granule-position scan over the final 64KB plus
the vorbis id-packet sample rate, WAV data-chunk bytes over byte rate
— validate **exactly** against ffprobe ground truth on all 9 sampled
retail members (Ogg to 0.1ms, WAV exact).

### 14.5 Host playback surface [implemented]

The engine is the timing authority and emits a FIFO of playback
commands (`MusicStart`/`MusicFadeOut`/`MusicStop`/`MusicVolume`,
`SeStart`/`SeStop`/`SeVolume`) drained through the session API or
the FFI `ll_audio_drain`/`ll_audio_member_copy` exports. Hosts
execute rows against the wall clock with exact retail bytes — the
same relationship the GPL's asynchronous sound threads had to the
interpreter loop. BGM.PAK/UEB.PAK open opportunistically; absence
degrades audio opcodes to no-ops per retail's not-found early
returns.

Deep-drive evidence (200-advance drive through choice row 0,
13204 frames): intro/loop resolution correct across BGM_026/027/004/
014 pairs and the BGM_020 single; one in-flight crossfade measured
exactly — `MusicFadeOut(825ms)` armed at frame 10752 in 00011.SDT,
the queued BGM_014 starting at frame 10802, the first frame boundary
past the deadline. Both regression gates remain byte-exact (visual
proof 65/65 with all 69 stops frame-identical; FFI 64/64) — the
montage's MS uses are hard stops, so MW/SEW pacing never alters
execution in the validated drive, and the command stream adds no
frames of its own.

### 14.6 Open follow-ups

* Actual host-side audio output: the FFI surface is the deliverable;
  Godot/mobile hosts consume it in a host-integration lane.
* G_SKIP / bAlreadyRead SEW/MW interruption ships with skip mode.
* Positional SE volume/pan parameters beyond the corpus envelope.

## 15. Skip-mode input semantics (patch 0112, 2026-12-22)

Reversed from the Routes-generation GPL mirror (keyInput.cpp, Escript.cpp,
msgWnd.cpp, graphic.cpp, system.cpp, select.cpp, soundDS.cpp). Two
orthogonal skip inputs collapse into one message-skip authority
`keyState.data_skip || sysInf.bAlreadyRead`:

* **Ctrl-skip** (held): INPUT_SKIP maps to LCONTROL/RCONTROL; data_skip is
  the held state gated on sysInf.bAllSkip (config default 1). Requires no
  already-read condition � this is the raw fast-forward.
* **Read-skip** (toggle): the ID_READSKIP menu item flips
  sysInf.bReadSkip; while on, every text opcode entry seeds
  sysInf.bAlreadyRead from AVG_CheckScenarioFlag() � the bit of the
  message's block index (third numeric param) in the current scenario's
  512-bit row of the ScenarioFlag bitfield (1000 rows, persisted in
  save_99.sav). The bit SETS when the text first executes
  (AVG_SetScenarioFlag), so read-skip is inherently cross-playthrough.
  Scenario rows key on atoi of the script member name at LoadScript.
  Corpus scan: 23,323 messages across 378 scripts, 20,606 block-carrying,
  max block 504, zero repeated blocks within any script.
* **Consumers**: msgWnd.cpp � glyph typewriter delay and the <W> timed
  wait arm only when neither data_skip nor bAlreadyRead nor bMsgAtOnce;
  msgStopCheck consumes stops on the same authority. EOprWaitFrame polls
  `deadline || data_skip || bAlreadyRead || push_action`. EOprSEW passes
  on PCM_STOP or the skip authority � looping channels block indefinitely
  only absent skip. playVoice early-returns under skip.
* **G_SKIP** (ClCommon.h): `bGEffectSkip && (data_skip || bAlreadyRead)`
  � the graphic.cpp effect polls (c_disp/c_cls/g_disp/SetBackFade/
  waitChar/SetWavEffect) end early with the visual FINALIZED in the same
  re-entry, never abandoned mid-blend. bGEffectSkip config defaults 1.
* **Never skipped**: SETSHAKE (its pulse countdown has no skip escape),
  WAIT/TWAIT system counts, EOprMW (polls FadeOut completion only).
* **Mode lifecycle**: SelectStart force-clears bReadSkip AND bAlreadyRead
  at choice presentation; any push_action click cancels bReadSkip
  (lookPadState) but never clears the in-flight bAlreadyRead � it
  recomputes at the next text opcode entry.

Empirical validation (host engine over the retail boot, leaflegacy-skip-probe):
full ctrl-skip compresses the ~9300-frame montage + text to frame 2917 with
the residual frames exactly in the atomic SETSHAKE/WAIT waits; classroom
ctrl-skip prints 12 stops in 50 frames with zero clicks vs ~270 control;
read-skip engaged mid-first-playthrough correctly skips nothing.

## 16. Open items (explicitly not closed here)

1. The exact mid-level consumer that applies the kind-17 high16 ramp
   (§1.5). Workaround documented there reproduces all retail script visuals.
2. Broader fd0/fk0 edge-glyph visual validation (§5.2) — the compact-record implementation is first-message-validated, but sparse/edge coverage and rubi/system font sizes still need corpus-wide or targeted retail comparisons.
3. Exact text-plate origins per mode within a few pixels of padding (§4.2).
4. Whether MOVE/POS/ZOOM interpolation (wrappers 0x486020-0x486190) uses
   fixed per-frame steps or time-based interpolation for non-zero durations;
   the lerp factor math at 0x40eba6 is proven, the step scheduling is not.


## 17. Backlog, save/load, and scenario-flag persistence (patch 0114, 2026-12-22)

Reversed from the Routes-generation GPL mirror (saveWnd.cpp, backLog.cpp,
Escript.cpp, ClCommon.h, systemWnd.cpp, msgWnd.cpp). Key retail facts:

* **save_99.sav is a pure bitfield, byte-exactly sharable.** 1000 scenario
  rows x 512 bits packed one block per bit (byte block/8, mask 1<<(block%8)),
  64,000 bytes, no header and no struct padding — the one retail save
  artifact whose shape survives reimplementation. Rows key on atoi of the
  script member stem; row 998 (SCRIPT_MAX-2) doubles as the CG-viewed flags,
  row 997 the staffroll markers. Flush ordering is the subtle part:
  AVG_SetScenarioFlag writes the PREVIOUS BlockNo's bit BEFORE moving the
  cursor, so a block counts as read only once the player advances into the
  next message — but the write also precedes the AVG_CheckScenarioFlag read
  at the same entry, so a repeated block reads as already-read, and the
  first message after every LoadScript writes the phantom bit 0 because
  AVG_SetScenarioNo resets BlockNo to zero. Boot state ScenarioNo=-1 skips
  the flush until the first script loads.
* **Numbered retail .sav files are version-locked raw memory dumps.**
  SAVE_STRUCT is the memcpy image of EXEC_DATA (50 registers, 512-deep
  operand stack, pc, wait counters, the script buffer POINTER), the
  ESC_FlagBuf stores, the AVG_SAVE_DATA window/selection/music state, the
  SaveInfo scene inputs, and the backSelect snapshot — all MSVC-layout
  structs with process pointers inside. No reimplementation can consume
  them and retail cannot consume a foreign one; even retail itself rejects
  version mismatches (the LSAV header check). Interop is documented
  impossible by format.
* **SaveInfo reconstruction is display-state-only.** Retail does not resume
  mid-effect — it re-displays background (g_disp DIRECT) and characters
  (c_disp DIRECT) from bak_no/cg_type plus CharSave (char_no/pose/locate/
  layer), restarts music from saveInf.musicNum, clears all SE channels,
  and re-presents the choice rows from the backSelect snapshot when the
  save parked at one. Bitmap-layer state is NOT covered (the struct has no
  SETBMP fields) — a genuine retail fidelity gap mirrored here.
* **The backlog is a 100-page continuation ring.** bPage != 2 rows strcat
  onto the open page adding line-1 lines, trailing \n trims and counts
  down one line, the ring drops the oldest page once full. The line counts
  come from msgWnd.logMsgLine — a per-message tally starting at 1 and
  incrementing per committed newline — NOT the plate's line count (the
  first lane iteration made that mistake; continuation rows share the
  plate with earlier rows). The viewer is a modal exec mode: backlog_mode
  suspends EXEC_ControlLang entirely, opens through the 15-line walk-back
  from the newest content, scrolls one visual line per up/down edge,
  exits on down-past-bottom or cancel, and renders over the game snapshot
  dimmed to alpha 0.4 with rows re-tokenized at the plate metrics.
* **The corpus has no voice opcode in this generation.** The backlog voice
  stem surface (GPL SetVoice) exists in the ring but stays empty for
  retail Routes — voice playback is a no-op surface until the Android
  packaging lane decides otherwise.
