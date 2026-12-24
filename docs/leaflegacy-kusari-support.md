# Kusari leaf-legacy support: opcode-table recovery, parse-level runtime support, text extraction

Status: opcode-table recovery complete and empirically exact (2026-12-22, patch
0122 `0122-leaflegacy-kusari-opcode-profile.patch`, SHA-256
`8a5cc1a94f418e54acc86fc63f9cde74642b45be23d47ce8831f7ca5a44293ac`). Kusari
parses 560/560 scripts with full block/branch alignment; text extraction is in
production shape (34,612 rows / 518 scripts validated with exact re-extraction).
Runtime execution of Kusari is explicitly NOT this lane — the gaps are
documented honestly below. Aruruu Routes-mini regression control remains 10/10
under the unchanged Routes profile, and the retail Routes regression gates are
byte-exact after the change.

## 1. Recovery method and evidence chain

Three independent evidence layers agree. Confidence in the table is therefore
much higher than any single source could give.

### 1.1 GPL mirror extraction (primary structural source)

Kusari is one of the four Leaf GPL source-release games. The mirror at
`aquaplus_gpl/鎖/source/Escr.h` carries the complete opcode enum (ESC_B=64
through ESC_SETROOM=286 plus ESC_OPR_MAX=287) and the `EScroptOpr[]`
parameter-type table — 223 entries with per-parameter kinds (NUM/STR/STR2/
REG/ADD/ASC/CNT/VCNT/CMP), blocking-ness (ESC_WAIT/ESC_NOWAIT), and default
parameter counts. Machine-extracted to `tools/leaflegacy_kusari_escript.py`
(python) and `crates/leaflegacy-formats/src/escript_kusari.rs` (Rust). The GPL
drop warns GPL ≠ retail binary behavior — which is exactly why the other two
layers matter.

### 1.2 Retail binary cross-validation (kusari.exe)

`kusari.exe` is byte-identical to the documented reversing specimen (SHA-256
prefix `7b1e030f5df5a38b`). Static analysis of the opcode dispatcher:

- The event-opcode jump table sits at file offset **0x7770** (VA 0x407770) and
  contains exactly **223 entries** — matching ESC_OPR_MAX-64 = 223.
- The consuming dispatch code at file offset 0x6f04 disassembles to:
  `xor ecx,ecx; cmp esi,0xb8; mov […],eax; je …; mov […],ecx;
   lea edi,[esi-0x40]; cmp edi,0xde; ja +out-of-range; jmp [edi*4+0x407770]`
  — subtract 64, bounds-check index ≤ 222 (i.e. 223 slots), jump through the
  table. Table *size* is therefore proven in the retail binary, not just GPL.
- Opcode **0xb8 (SETMESSAGE2) is special-cased before the jump** — exactly the
  GPL `if(opr!=ESC_SETMESSAGE2) saveInf.RestartVoice[0]=0` ordering, confirming
  the table *ordering* at the generation's anchor opcode.
- The voice filename format `%05d_%03d_%03d` is present at file 0x91374,
  corroborating the V-family voice machinery the table extension encodes.

Opcode-name strings are NOT embedded in the binary (the OPRLIST name table is
dev-only machinery), so per-index name assignment rests on the GPL enum plus
the corpus semantics below. This is the same evidence standard the Routes
table itself was built on.

### 1.3 Empirical corpus validation (the strongest layer)

Parsing all 560 SCRIPT.PAK members under the recovered table:

- **560/560 scripts parse cleanly — 66,815 instructions, zero exceptions.**
  Under the retail-Routes table only 8/60 sampled scripts parsed (the lane
  baseline).
- **560/560 nonzero block-table entries land exactly on instruction
  boundaries, and 480/480 branch immediates (IfR/IfV/IfElse/Loop/Goto
  targets) do too.** This is a signature-level proof: the SDT stream is
  self-synchronizing only when every parameter shape is exactly right — one
  wrong width desynchronizes everything downstream and branch targets fall
  mid-instruction.
- Semantic spot-checks: ESC_SETMESSAGE2 (0xb8, 34,435 uses) decodes coherent
  CP932 narrative text with `<N` speaker plates; ESC_SETSELECTMES (0xc0, 160
  uses) decodes choice strings; ESC_SETCHAPTER (0x11d) decodes the game's 16
  chapter titles (バシリスク号, 惨劇の幕開け, …).
- Corpus coverage: 72 distinct opcodes exercised; usage inventory in
  `runtime/leaflegacy/evidence/kusari-opcode-table-0001/opcode-use.json`.
  ESC_VV dominates the extension opcodes at 15,317 uses — the per-line voice
  playback system.

### 1.4 Regression controls

- Aruruu Routes-mini: **10/10 members still parse under the unchanged Routes
  profile** — the cross-generation control.
- Retail Routes regression gates byte-exact after the change: visual proof
  reproduces the 0114 evidence chain — first-choice at 15,124 instructions /
  10,508 frames, 69/69 stops frame-identical, all 32 comparable stop captures
  plus the final-first-choice capture hash-identical (capture rgba SHA-256
  `b45038b76aed17c9…` at frame 10508). Evidence:
  `runtime/leaflegacy/evidence/kusari-opcode-table-0001/`.

## 2. The table divergence shape

Exactly as `docs/leaf-legacy-retail-reversing.md` predicted: identical to
retail Routes through opcode 236, then divergent. The structural diff:

1. **ESC_SETBMPANIMEPLAY inserted at 237** — everything after shifts one slot
   vs Routes (Routes has no such opcode; its 237 is SETDEMOFLAG).
2. **ESC_STANDBYTIME inserted at 247** — a second one-slot insertion
   (wall-clock absolute-time wait; `timeGetTime() >= param` poll).
3. **ESC_VC dropped** at the position Routes has it (0x10c); Kusari's VC is a
   different opcode — a voice variant aliasing VV — at 0x116.
4. **Table extends through 286** with the Kusari-only machinery: the voice
   family VV/VA/VB/VC/VX/VW/VS/VI (0x113-0x11a), SETNOISESCREEN (0x11b),
   GETITEM (0x11c), SETCHAPTER (0x11d), SETROOM (0x11e).
5. **Same-named opcodes are widened** in this generation (corpus-validated):
   ESC_C and ESC_SETCHAR carry 10 numeric parameters (Routes: 8), WAITFRAME
   carries 2 (Routes: 1 — the second is the click-interruptibility control
   that the reversing docs flagged as generation-drift), SETBMPANIME carries
   7, and SETAVI is reshaped to NsN.

The failing opcodes from the lane baseline decode as: 0x11d = ESC_SETCHAPTER,
0x113 = ESC_VV, 0xff01 = not an opcode at all — it was a desynchronized
mid-parameter read cascade from misparsing earlier instructions under the
wrong table.

## 3. Per-opcode mapping table

Corpus uses counted across all 560 scripts. "identical" = same name and same
parameter signature as retail Routes.

| opcode | Kusari name | Routes name at same number | corpus uses | mapping |
|---|---|---|---|---|
| 0x40 | ESC_B | ESC_B | 1809 | identical |
| 0x41 | ESC_BT | ESC_BT | 0 | identical |
| 0x42 | ESC_BC | ESC_BC | 350 | identical |
| 0x43 | ESC_BCT | ESC_BCT | 0 | identical |
| 0x44 | ESC_BD | ESC_BD | 0 | identical |
| 0x45 | ESC_BR | ESC_BR | 0 | identical |
| 0x46 | ESC_BF | ESC_BF | 0 | identical |
| 0x47 | ESC_V | ESC_V | 55 | identical |
| 0x48 | ESC_H | ESC_H | 382 | identical |
| 0x49 | ESC_S | ESC_S | 6 | identical |
| 0x4a | ESC_Z | ESC_Z | 0 | identical |
| 0x4b | ESC_FI | ESC_FI | 0 | identical |
| 0x4c | ESC_FIF | ESC_FIF | 0 | identical |
| 0x4d | ESC_FO | ESC_FO | 0 | identical |
| 0x4e | ESC_FOF | ESC_FOF | 0 | identical |
| 0x4f | ESC_FB | ESC_FB | 132 | identical |
| 0x50 | ESC_PFI | ESC_PFI | 0 | identical |
| 0x51 | ESC_PFO | ESC_PFO | 0 | identical |
| 0x52 | ESC_PWI | ESC_PWI | 0 | identical |
| 0x53 | ESC_PWO | ESC_PWO | 0 | identical |
| 0x54 | ESC_Q | ESC_Q | 0 | identical |
| 0x55 | ESC_F | ESC_F | 63 | identical |
| 0x56 | ESC_C | ESC_C | 3056 | same name, widened signature (`NNNNNNNNNN` vs Routes `NNNNNNNN`) |
| 0x57 | ESC_CR | ESC_CR | 774 | identical |
| 0x58 | ESC_CP | ESC_CP | 0 | identical |
| 0x59 | ESC_CL | ESC_CL | 0 | identical |
| 0x5a | ESC_CY | ESC_CY | 0 | identical |
| 0x5b | ESC_CB | ESC_CB | 0 | identical |
| 0x5c | ESC_CA | ESC_CA | 0 | identical |
| 0x5d | ESC_CW | ESC_CW | 121 | identical |
| 0x5e | ESC_CRW | ESC_CRW | 10 | identical |
| 0x5f | ESC_W | ESC_W | 1 | identical |
| 0x60 | ESC_WR | ESC_WR | 246 | identical |
| 0x61 | ESC_KW | ESC_KW | 0 | identical |
| 0x62 | ESC_K | ESC_K | 0 | identical |
| 0x63 | ESC_M | ESC_M | 858 | identical |
| 0x64 | ESC_MS | ESC_MS | 406 | identical |
| 0x65 | ESC_MP | ESC_MP | 0 | identical |
| 0x66 | ESC_MV | ESC_MV | 9 | identical |
| 0x67 | ESC_MW | ESC_MW | 0 | identical |
| 0x68 | ESC_SE | ESC_SE | 140 | identical |
| 0x69 | ESC_SEP | ESC_SEP | 1019 | identical |
| 0x6a | ESC_SES | ESC_SES | 123 | identical |
| 0x6b | ESC_SEW | ESC_SEW | 152 | identical |
| 0x6c | ESC_SEV | ESC_SEV | 2 | identical |
| 0x6d | ESC_SEVW | ESC_SEVW | 0 | identical |
| 0x6e | ESC_R | ESC_R | 0 | identical |
| 0x6f | ESC_RC | ESC_RC | 0 | identical |
| 0x70 | ESC_RR | ESC_RR | 0 | identical |
| 0x71 | ESC_LF | ESC_LF | 0 | identical |
| 0x72 | ESC_WE | ESC_WE | 1 | identical |
| 0x73 | ESC_WER | ESC_WER | 1 | identical |
| 0x74 | ESC_SETFLAG | ESC_SETFLAG | 487 | identical |
| 0x75 | ESC_GETFLAG | ESC_GETFLAG | 169 | identical |
| 0x76 | ESC_SETGAMEFLAG | ESC_SETGAMEFLAG | 61 | identical |
| 0x77 | ESC_GETGAMEFLAG | ESC_GETGAMEFLAG | 13 | identical |
| 0x78 | ESC_LOADSCRIPT | ESC_LOADSCRIPT | 736 | identical |
| 0x79 | ESC_GAMEEND | ESC_GAMEEND | 0 | identical |
| 0x7a | ESC_CALLFUNC | ESC_CALLFUNC | 0 | identical |
| 0x7b | ESC_SETTIMEMODE | ESC_SETTIMEMODE | 811 | identical |
| 0x7c | ESC_SETTIMEBACK | ESC_SETTIMEBACK | 0 | identical |
| 0x7d | ESC_SETTIMECHAR | ESC_SETTIMECHAR | 0 | identical |
| 0x7e | ESC_SETMATRIX | ESC_SETMATRIX | 0 | identical |
| 0x7f | ESC_SHOWCHIPBACK | ESC_SHOWCHIPBACK | 0 | identical |
| 0x80 | ESC_POSECHIPBACK | ESC_POSECHIPBACK | 0 | identical |
| 0x81 | ESC_PLAYCHIPBACK | ESC_PLAYCHIPBACK | 0 | identical |
| 0x82 | ESC_SETCHIPBACK | ESC_SETCHIPBACK | 0 | identical |
| 0x83 | ESC_SETCHIPPARTS | ESC_SETCHIPPARTS | 0 | identical |
| 0x84 | ESC_SETCHIPSCROLL | ESC_SETCHIPSCROLL | 0 | identical |
| 0x85 | ESC_SETCHIPSCROLL2 | ESC_SETCHIPSCROLL2 | 0 | identical |
| 0x86 | ESC_SETCHIPSCROLLSPEED | ESC_SETCHIPSCROLLSPEED | 0 | identical |
| 0x87 | ESC_WAITCHIPSCROLL | ESC_WAITCHIPSCROLL | 0 | identical |
| 0x88 | ESC_WAITCHIPSCROLLSPEED | ESC_WAITCHIPSCROLLSPEED | 0 | identical |
| 0x89 | ESC_SETCHIPCHARCASH | ESC_SETCHIPCHARCASH | 0 | identical |
| 0x8a | ESC_RESETCHIPCHARCASH | ESC_RESETCHIPCHARCASH | 0 | identical |
| 0x8b | ESC_SETCHIPCHAR | ESC_SETCHIPCHAR | 0 | identical |
| 0x8c | ESC_SETCHIPCHARANI | ESC_SETCHIPCHARANI | 0 | identical |
| 0x8d | ESC_RESETCHIPCHAR | ESC_RESETCHIPCHAR | 0 | identical |
| 0x8e | ESC_SETCHIPCHARPARAM | ESC_SETCHIPCHARPARAM | 0 | identical |
| 0x8f | ESC_SETCHIPCHARBRIGHT | ESC_SETCHIPCHARBRIGHT | 0 | identical |
| 0x90 | ESC_SETCHIPCHARMOVE | ESC_SETCHIPCHARMOVE | 0 | identical |
| 0x91 | ESC_SETCHIPCHARMOVE2 | ESC_SETCHIPCHARMOVE2 | 0 | identical |
| 0x92 | ESC_SETCHIPCHARMOVESPEED | ESC_SETCHIPCHARMOVESPEED | 0 | identical |
| 0x93 | ESC_GETCHIPCHARMOVE | ESC_GETCHIPCHARMOVE | 0 | identical |
| 0x94 | ESC_GETCHIPCHARMOVESPEED | ESC_GETCHIPCHARMOVESPEED | 0 | identical |
| 0x95 | ESC_COPYCHIPCHARPOS | ESC_COPYCHIPCHARPOS | 0 | identical |
| 0x96 | ESC_SETCHIPCHARREV | ESC_SETCHIPCHARREV | 0 | identical |
| 0x97 | ESC_THROUGHCHIPCHARANI | ESC_THROUGHCHIPCHARANI | 0 | identical |
| 0x98 | ESC_WAITCHIPCHARREPEAT | ESC_WAITCHIPCHARREPEAT | 0 | identical |
| 0x99 | ESC_WAITCHIPCHARANI | ESC_WAITCHIPCHARANI | 0 | identical |
| 0x9a | ESC_WAITCHIPCHARANILOOP | ESC_WAITCHIPCHARANILOOP | 0 | identical |
| 0x9b | ESC_WAITCHIPCHARAMOVE | ESC_WAITCHIPCHARAMOVE | 0 | identical |
| 0x9c | ESC_GETBACK | ESC_GETBACK | 0 | identical |
| 0x9d | ESC_SETBACK | ESC_SETBACK | 0 | identical |
| 0x9e | ESC_SETBACK2 | ESC_SETBACK2 | 0 | identical |
| 0x9f | ESC_SETCG | ESC_SETCG | 0 | identical |
| 0xa0 | ESC_SETCG2 | ESC_SETCG2 | 0 | identical |
| 0xa1 | ESC_SETBACKPOS | ESC_SETBACKPOS | 0 | identical |
| 0xa2 | ESC_SETBACKPOSZ | ESC_SETBACKPOSZ | 0 | identical |
| 0xa3 | ESC_SETBACKSCROLL | ESC_SETBACKSCROLL | 0 | identical |
| 0xa4 | ESC_SETBACKSCROLLZ | ESC_SETBACKSCROLLZ | 0 | identical |
| 0xa5 | ESC_SETBACKCSCOPE | ESC_SETBACKCSCOPE | 0 | identical |
| 0xa6 | ESC_WAITBACKCSCOPE | ESC_WAITBACKCSCOPE | 0 | identical |
| 0xa7 | ESC_LOCKBACKCSCOPE | ESC_LOCKBACKCSCOPE | 0 | identical |
| 0xa8 | ESC_SETBACKFADEIN | ESC_SETBACKFADEIN | 0 | identical |
| 0xa9 | ESC_SETBACKFADEOUT | ESC_SETBACKFADEOUT | 0 | identical |
| 0xaa | ESC_SETBACKFADERGB | ESC_SETBACKFADERGB | 0 | identical |
| 0xab | ESC_SETSHAKE | ESC_SETSHAKE | 228 | identical |
| 0xac | ESC_STOPSHAKE | ESC_STOPSHAKE | 3 | identical |
| 0xad | ESC_SETFLASH | ESC_SETFLASH | 0 | identical |
| 0xae | ESC_SETCHAR | ESC_SETCHAR | 1 | same name, widened signature (`NNNNNNNNNN` vs Routes `NNNNNNNN`) |
| 0xaf | ESC_RESETCHAR | ESC_RESETCHAR | 1 | identical |
| 0xb0 | ESC_SETCHARPOSE | ESC_SETCHARPOSE | 0 | identical |
| 0xb1 | ESC_SETCHARLOCATE | ESC_SETCHARLOCATE | 0 | identical |
| 0xb2 | ESC_SETCHARLAYER | ESC_SETCHARLAYER | 0 | identical |
| 0xb3 | ESC_WAITCHAR | ESC_WAITCHAR | 0 | identical |
| 0xb4 | ESC_SETBLOCK | ESC_SETBLOCK | 0 | identical |
| 0xb5 | ESC_SETWINDOW | ESC_SETWINDOW | 0 | identical |
| 0xb6 | ESC_RESETWINDOW | ESC_RESETWINDOW | 0 | identical |
| 0xb7 | ESC_SETMESSAGE | ESC_SETMESSAGE | 0 | identical |
| 0xb8 | ESC_SETMESSAGE2 | ESC_SETMESSAGE2 | 34435 | identical |
| 0xb9 | ESC_SETMESSAGEEX | ESC_SETMESSAGEEX | 0 | identical |
| 0xba | ESC_SETCHIPMESSAGE | ESC_SETCHIPMESSAGE | 0 | identical |
| 0xbb | ESC_ADDMESSAGE | ESC_ADDMESSAGE | 0 | identical |
| 0xbc | ESC_ADDMESSAGE2 | ESC_ADDMESSAGE2 | 17 | identical |
| 0xbd | ESC_SETMESSAGEWAIT | ESC_SETMESSAGEWAIT | 0 | identical |
| 0xbe | ESC_RESETMESSAGE | ESC_RESETMESSAGE | 0 | identical |
| 0xbf | ESC_WAITKEY | ESC_WAITKEY | 0 | identical |
| 0xc0 | ESC_SETSELECTMES | ESC_SETSELECTMES | 160 | identical |
| 0xc1 | ESC_SETSELECTMESEX | ESC_SETSELECTMESEX | 0 | identical |
| 0xc2 | ESC_SETSELECT | ESC_SETSELECT | 68 | identical |
| 0xc3 | ESC_SETSELECTEX | ESC_SETSELECTEX | 0 | identical |
| 0xc4 | ESC_PLAYBGM | ESC_PLAYBGM | 0 | identical |
| 0xc5 | ESC_PLAYBGMEX | ESC_PLAYBGMEX | 0 | identical |
| 0xc6 | ESC_STOPBGM | ESC_STOPBGM | 0 | identical |
| 0xc7 | ESC_STOPBGMEX | ESC_STOPBGMEX | 0 | identical |
| 0xc8 | ESC_SETVOLUMEBGM | ESC_SETVOLUMEBGM | 0 | identical |
| 0xc9 | ESC_SETVOLUMEBGMEX | ESC_SETVOLUMEBGMEX | 0 | identical |
| 0xca | ESC_PLAYSE | ESC_PLAYSE | 0 | identical |
| 0xcb | ESC_PLAYSEEX | ESC_PLAYSEEX | 0 | identical |
| 0xcc | ESC_STOPSEEX | ESC_STOPSEEX | 0 | identical |
| 0xcd | ESC_SETVOLUMESE | ESC_SETVOLUMESE | 0 | identical |
| 0xce | ESC_SETWEATHER | ESC_SETWEATHER | 0 | identical |
| 0xcf | ESC_CHANGEWEATHER | ESC_CHANGEWEATHER | 0 | identical |
| 0xd0 | ESC_RESETWEATHER | ESC_RESETWEATHER | 0 | identical |
| 0xd1 | ESC_SETLENSFREA | ESC_SETLENSFREA | 0 | identical |
| 0xd2 | ESC_SETWAVEFFECT | ESC_SETWAVEFFECT | 0 | identical |
| 0xd3 | ESC_RESETWAVEFFECT | ESC_RESETWAVEFFECT | 0 | identical |
| 0xd4 | ESC_WAITFRAME | ESC_WAITFRAME | 825 | same name, widened signature (`NN` vs Routes `N`) |
| 0xd5 | ESC_SETBMP | ESC_SETBMP | 36 | identical |
| 0xd6 | ESC_SETBMP4BMP | ESC_SETBMP4BMP | 0 | identical |
| 0xd7 | ESC_SETBMPPRIM | ESC_SETBMPPRIM | 0 | identical |
| 0xd8 | ESC_RESETBMP | ESC_RESETBMP | 177 | identical |
| 0xd9 | ESC_RESETBMPALL | ESC_RESETBMPALL | 1 | identical |
| 0xda | ESC_SETBMPANIME | ESC_SETBMPANIME | 152 | same name, widened signature (`NsNNNNN` vs Routes `NsNNN`) |
| 0xdb | ESC_RESETBMPANIME | ESC_RESETBMPANIME | 0 | identical |
| 0xdc | ESC_WAITBMPANIME | ESC_WAITBMPANIME | 147 | identical |
| 0xdd | ESC_SETTITLE | ESC_SETTITLE | 49 | identical |
| 0xde | ESC_SETENDING | ESC_SETENDING | 0 | identical |
| 0xdf | ESC_SETAVI | ESC_SETAVI | 0 | same name, widened signature (`NsN` vs Routes `NNNNs`) |
| 0xe0 | ESC_RESETAVI | ESC_RESETAVI | 1 | identical |
| 0xe1 | ESC_WAITAVI | ESC_WAITAVI | 1 | identical |
| 0xe2 | ESC_SETAVIFULL | ESC_SETAVIFULL | 0 | identical |
| 0xe3 | ESC_WAITAVIFULL | ESC_WAITAVIFULL | 0 | identical |
| 0xe4 | ESC_SETBMPDISP | ESC_SETBMPDISP | 0 | identical |
| 0xe5 | ESC_SETBMPLAYER | ESC_SETBMPLAYER | 0 | identical |
| 0xe6 | ESC_SETBMPPARAM | ESC_SETBMPPARAM | 279 | identical |
| 0xe7 | ESC_SETBMPREVPARAM | ESC_SETBMPREVPARAM | 0 | identical |
| 0xe8 | ESC_SETBMPBRIGHT | ESC_SETBMPBRIGHT | 1 | identical |
| 0xe9 | ESC_SETBMPMOVE | ESC_SETBMPMOVE | 18 | identical |
| 0xea | ESC_SETBMPPOS | ESC_SETBMPPOS | 0 | identical |
| 0xeb | ESC_SETBMPZOOM | ESC_SETBMPZOOM | 132 | identical |
| 0xec | ESC_SETBMPZOOM2 | ESC_SETBMPZOOM2 | 27 | identical |
| 0xed | ESC_SETBMPANIMEPLAY | ESC_SETDEMOFLAG | 7 | shifted: Routes `ESC_SETDEMOFLAG` sits at this number |
| 0xee | ESC_SETDEMOFLAG | ESC_SETSCENENO | 67 | shifted: Routes `ESC_SETSCENENO` sits at this number |
| 0xef | ESC_SETSCENENO | ESC_SETENDINGNO | 0 | shifted: Routes `ESC_SETENDINGNO` sits at this number |
| 0xf0 | ESC_SETENDINGNO | ESC_SETREPLAYNO | 0 | shifted: Routes `ESC_SETREPLAYNO` sits at this number |
| 0xf1 | ESC_SETREPLAYNO | ESC_SETSOUNDEVENT | 0 | shifted: Routes `ESC_SETSOUNDEVENT` sits at this number |
| 0xf2 | ESC_SETSOUNDEVENT | ESC_SETSOUNDEVENTVOLUME | 0 | shifted: Routes `ESC_SETSOUNDEVENTVOLUME` sits at this number |
| 0xf3 | ESC_SETSOUNDEVENTVOLUME | ESC_SETPOTAPOTA | 0 | shifted: Routes `ESC_SETPOTAPOTA` sits at this number |
| 0xf4 | ESC_SETPOTAPOTA | ESC_GETTIME | 0 | shifted: Routes `ESC_GETTIME` sits at this number |
| 0xf5 | ESC_GETTIME | ESC_WAITTIME | 0 | shifted: Routes `ESC_WAITTIME` sits at this number |
| 0xf6 | ESC_WAITTIME | ESC_SETTEXTFORMAT | 0 | shifted: Routes `ESC_SETTEXTFORMAT` sits at this number |
| 0xf7 | ESC_STANDBYTIME | ESC_SETTEXTSYNC | 0 | shifted: Routes `ESC_SETTEXTSYNC` sits at this number |
| 0xf8 | ESC_SETTEXTFORMAT | ESC_SETTEXT | 0 | shifted: Routes `ESC_SETTEXT` sits at this number |
| 0xf9 | ESC_SETTEXTSYNC | ESC_SETTEXTEX | 0 | shifted: Routes `ESC_SETTEXTEX` sits at this number |
| 0xfa | ESC_SETTEXT | ESC_RESETTEXT | 0 | shifted: Routes `ESC_RESETTEXT` sits at this number |
| 0xfb | ESC_SETTEXTEX | ESC_WAITTEXT | 0 | shifted: Routes `ESC_WAITTEXT` sits at this number |
| 0xfc | ESC_RESETTEXT | ESC_RESETTEXTALL | 0 | shifted: Routes `ESC_RESETTEXTALL` sits at this number |
| 0xfd | ESC_WAITTEXT | ESC_SETDEMOFADEFLAG | 0 | shifted: Routes `ESC_SETDEMOFADEFLAG` sits at this number |
| 0xfe | ESC_RESETTEXTALL | ESC_MOV2 | 0 | shifted: Routes `ESC_MOV2` sits at this number |
| 0xff | ESC_SETDEMOFADEFLAG | ESC_SETCUTCUT | 0 | shifted: Routes `ESC_SETCUTCUT` sits at this number |
| 0x100 | ESC_MOV2 | ESC_SETNOISE | 345 | shifted: Routes `ESC_SETNOISE` sits at this number |
| 0x101 | ESC_SETCUTCUT | ESC_T | 0 | shifted: Routes `ESC_T` sits at this number |
| 0x102 | ESC_SETNOISE | ESC_SETUSOERR | 0 | shifted: Routes `ESC_SETUSOERR` sits at this number |
| 0x103 | ESC_T | ESC_LOADSCRIPTNUM | 0 | shifted: Routes `ESC_LOADSCRIPTNUM` sits at this number |
| 0x104 | ESC_SETUSOERR | ESC_SETRIPPLE | 0 | shifted: Routes `ESC_SETRIPPLE` sits at this number |
| 0x105 | ESC_LOADSCRIPTNUM | ESC_SETRIPPLESET | 0 | shifted: Routes `ESC_SETRIPPLESET` sits at this number |
| 0x106 | ESC_SETRIPPLE | ESC_WAITRIPPLE | 0 | shifted: Routes `ESC_WAITRIPPLE` sits at this number |
| 0x107 | ESC_SETRIPPLESET | ESC_SETRIPPLELOST | 0 | shifted: Routes `ESC_SETRIPPLELOST` sits at this number |
| 0x108 | ESC_WAITRIPPLE | ESC_MLW | 0 | shifted: Routes `ESC_MLW` sits at this number |
| 0x109 | ESC_SETRIPPLELOST | ESC_VT | 0 | shifted: Routes `ESC_VT` sits at this number |
| 0x10a | ESC_MLW | ESC_HT | 0 | shifted: Routes `ESC_HT` sits at this number |
| 0x10b | ESC_VT | ESC_SETMOVIE | 0 | shifted: Routes `ESC_SETMOVIE` sits at this number |
| 0x10c | ESC_HT | ESC_VC | 0 | shifted: Routes `ESC_VC` sits at this number |
| 0x10d | ESC_SETMOVIE | ESC_HTML | 28 | shifted: Routes `ESC_HTML` sits at this number |
| 0x10e | ESC_HTML | ESC_WINEXEC | 0 | shifted: Routes `ESC_WINEXEC` sits at this number |
| 0x10f | ESC_WINEXEC | ESC_KABEGAMI | 0 | shifted: Routes `ESC_KABEGAMI` sits at this number |
| 0x110 | ESC_KABEGAMI | ESC_STAFFMODE | 0 | shifted: Routes `ESC_STAFFMODE` sits at this number |
| 0x111 | ESC_STAFFMODE | ESC_STAFFROLL | 0 | shifted: Routes `ESC_STAFFROLL` sits at this number |
| 0x112 | ESC_STAFFROLL | — | 0 | Kusari-only (table extension) |
| 0x113 | ESC_VV | — | 15317 | Kusari-only (table extension) |
| 0x114 | ESC_VA | — | 0 | Kusari-only (table extension) |
| 0x115 | ESC_VB | — | 0 | Kusari-only (table extension) |
| 0x116 | ESC_VC | — | 0 | Kusari-only (table extension) |
| 0x117 | ESC_VX | — | 14 | Kusari-only (table extension) |
| 0x118 | ESC_VW | — | 0 | Kusari-only (table extension) |
| 0x119 | ESC_VS | — | 2 | Kusari-only (table extension) |
| 0x11a | ESC_VI | — | 251 | Kusari-only (table extension) |
| 0x11b | ESC_SETNOISESCREEN | — | 131 | Kusari-only (table extension) |
| 0x11c | ESC_GETITEM | — | 39 | Kusari-only (table extension) |
| 0x11d | ESC_SETCHAPTER | — | 16 | Kusari-only (table extension) |
| 0x11e | ESC_SETROOM | — | 106 | Kusari-only (table extension) |
## 4. Semantics of the Kusari-only opcodes (from the GPL mirror)

These are the generation-specific behaviors a future runtime lane must implement.
GPL handler evidence, not yet retail-validated behaviorally:

- **ESC_VV(voice_no, volume, positional, count_override)** (0x113, NOWAIT, 15,317
  uses): the per-line voice system. Resolves the character channel through
  `checkPlayVoice` (per-character voice-enable bitfield plus the protagonist/
  heroine fallback logic), plays `%05d_%03d_%03d.ogg` (script number, voice
  counter, character), records the backlog voice link and the restart-voice
  save state, and increments the voice counter when param3 is -1. Skipped
  entirely under data_skip/read-skip. VA/VB/VC are aliases of VV.
- **ESC_VX** (0x117): explicit-file voice variant — builds the voice filename
  from parameters rather than the counter.
- **ESC_VW** (0x118, WAIT): re-entrant block until the voice channel reports
  PCM_STOP. Zero corpus uses — the scripts never wait on voice.
- **ESC_VS** (0x119): voice stop/fadeout control.
- **ESC_VI** (0x11a, 251 uses): voice counter control (`SetVoiceNo`) — resets/
  repositions the `%05d_%03d` counter pair, typically at scene boundaries.
- **ESC_SETNOISESCREEN** (0x11b, 131 uses): the horror-noise overlay system —
  arms a randomized noise type (1-7) with min/max frame windows into saveInf;
  visual noise effects trigger on that state. No Routes analog.
- **ESC_GETITEM** (0x11c, 39 uses, WAIT): opens the item-selection menu and
  blocks until the player picks — Kusari's adventure-game inventory layer.
  Runtime implementation needs the item menu UI, a significant system.
- **ESC_SETCHAPTER(string)** (0x11d, 16 uses): chapter-title bookkeeping for
  the save/loads UI (`saveChapterTitle`).
- **ESC_SETROOM** (0x11e, 106 uses): room/location tracking (`SetRoomNo`) —
  drives which item/investigation interactions are available.
- **ESC_SETBMPANIMEPLAY** (0xed, 7 uses): bitmap-animation play control with
  loop/direction parameters.
- **ESC_STANDBYTIME** (0xf7, zero uses): absolute wall-clock wait.

## 5. Generation drift inside shared opcodes

Beyond the widened signatures (§2 item 5), the reversing docs already flagged
behavioral drift relevant to a future execution lane:

- WAITFRAME click-interruption exists in Routes but NOT in Kusari (GPL
  Kusari's end condition lacks `keyState.push_action`) — and Kusari's
  WAITFRAME carries a second parameter the Routes generation doesn't have.
- SETSHAKE is pump-frame-counted in Routes but wall-clock in Kusari.
- The `_CHR_DIRECT` enum value itself drifts: -1 in Routes, -2 in Kusari.
- Kusari uses the `<N` speaker-plate markup pervasively (15,309 of 34,452
  message instructions) that retail Routes does not implement at all; the
  message printer consumes the enclosed text into a separate name plate.

## 6. What is implemented now (this lane)

- `leaflegacy-formats`: `escript_kusari` table module + `SdtProfile` enum
  (`KcapRoutes` default / `Kusari`) with `parse_sdt_with_profile` /
  `parse_sdt_instructions_with_profile`. The pre-existing entry points keep
  the Routes profile — all current consumers are unchanged by construction.
- `tools/leaflegacy.py`: profile-aware `parse_sdt`/`parse_sdt_instructions`/
  `sdt_text_rows` plus the LAC-inner container layer (`parse_lac_inner`,
  `lac_lzss_decompress`, `extract_lac_member`) the Kusari/Aruruu generation
  ships scripts in.
- `tools/leaflegacy_kusari_escript.py`: the python mirror of the table.
- `tools/leaflegacy_text.py`: `extract kusari` production workspace —
  34,612 rows across 518 text scripts in 151 batches. Kusari-specific
  normalization: `<Nname>` speaker plates lift to structured `{speaker:...}`
  row-prefix tokens (they are plate metadata, not inline prose), ruby/wait/
  scoped tags share the Routes token contract, and SETMESSAGE/ADDMESSAGE
  chains coalesce into logical rows exactly like Routes. Validation passes
  with exact re-extraction (`python3 tools/leaflegacy_text.py validate
  kusari --reextract`), zero residual-markup warnings, and the
  routes/toheart/comic99/comicdce validations are unchanged.

## 7. Honest gaps — what blocks full Kusari runtime execution

Updated 2026-12-24 by the presentation-gap closure lane: items 2, 4, and 7
are now CLOSED (evidence below); the residual list follows. Original lane-
baseline list preserved in git history.

**Closed in the gap-closure lane:**

- **Bottom-window ADV presentation** (was the documented execution-lane
  gap): implemented per the GPL 鎖 msgWnd.cpp geometry with every constant
  cross-verified against retail kusari.exe push immediates — the plate is
  624x109 at viewport (36,478) [push 624 at file 0x161d2/0x175f2, push imm8
  109 at 0x175e4, the imm32 340 offset at 0x17609 inside the init function,
  plate-local (36,138)], 24px font cells [createColorBuf push imm8 24 at
  0x17637], nameplate 144x24 at y444/448 [push 444 at 0x16110, push 448 at
  0x16138, push 144 at 0x1763b — each exactly one hit in the binary], screen
  800x600. Line tops 13/49/85 with the third line's ink bottom landing
  exactly on msgWndHeight 109. Chrome composites from the real GPARTS.PAK
  members: TEXTWINDOW.LGF 678x140 at (10,456), MSGWNDBASE01/02/03 at
  (0,340)/(686,340)/(0,582), NAMEWINDOW.LGF 192x32 at (0,444) gated on the
  GPL bName armed state, MSGCURSOR row-0 wait arrow at (624,546) while
  stopped.
- **V-family voice consumption end-to-end** (was gap 2): the host-side
  wiring is complete — voice_start/voice_stop drain rows consume through
  leaflegacy-present's mixer voice channel with generation-aware archive
  resolution (VOICE.PAK for the `%05d_%03d_%03d.ogg` naming, BGMFILE/SOUNDDS
  for music/SE). The lane also fixed a real 0126-series execution defect:
  the voice counter reset unconditionally at every burst-loop instruction
  rather than per script load, so every voice in every scene replayed
  member `NNNNN_000_*`. Boot validation: 37/37 VV opcodes in the first
  64 advances produce correctly-sequenced members 01010_000..036 with the
  alternating character channels 006/008, zero decode failures.
- **`<N` plate rendering** (was gap 7): the name prints into the plate at
  main font size in forced white with the black outline, x-centered by the
  GPL byte-count approximation `(12 - cp932_bytes) * font/4` at viewport
  (0,448). GPL NameCLS semantics implemented: the plate clears on empty
  `<N>` tags and on every MsgCLS (page overflow/message clear), and the
  frame hides for narration lines.
- **Noise-screen visuals** (was gap 4): graphic.cpp NoiseBlt implemented —
  virtual-time state machine (arm at SETNOISESCREEN with min/max frame
  windows, 200ms bursts, randomized re-arming), all three raster layers
  (bit-2 vertical roll 700*step px, bit-4 horizontal wave bands with the
  powf offset curve, the noisePattern.LGF 20-frame overlay), MSVCRT-shape
  deterministic LCG replacing the irreproducible retail CRT rand stream.

**Residual gaps (honest):**

1. **The adventure-game layer**: GETITEM item menu UI absent — the opcode
   falls through rather than blocking (the always-cancel path); item/room
   investigation progression will diverge in the room-exploration scenes.
   SETROOM/SETCHAPTER state bookkeeping exists.
2. **XviD AVI playback** — 28 SETMOVIE uses plus the documented XviD
   fourcc; no video support exists in the leaf-legacy runtime at all yet.
3. **Generation-drift semantics** in shared opcodes (§5) — WAITFRAME
   click-interruption drift not yet profile-gated, SETSHAKE pump-vs-wall
   drift washes out in virtual-frame quantization, ESC_C/SETCHAR widened
   params 8/9 parsed-not-applied.
4. **Retail bitmap fonts absent in Kusari** — no FNT.PAK; SYSTEMFONT.FNT/
   MAINFONT.FNT in GPARTS.PAK are a different fixed-size bitmap format
   (the GPL fontMain/fontSystem layout — glyph cells at exact pixel size
   behind the CP932 lead/trail indexing) not yet decoded. All text renders
   through the fallback TTF at correct positions; glyph shapes differ from
   retail.
5. Polish layers documented but not implemented: the window alpha fade-in/
   out animation, the wait-cursor row animation (row-0 resting frame only),
   the msgBtn system buttons (save/load/config/autoskip/skip/backlog —
   their input surface is the host interactive layer's, and the Godot-host
   button chrome never existed in the Routes generation either), the
   noise-wave powf curve uses f32 math where retail uses libm powf (bit
   differences invisible at the effect's amplitude).
6. Unknown: whether retail Kusari binary behavior diverges from the GPL
   mirror anywhere else — the table is proven, handler semantics are GPL-
   informed and would need retail behavioral validation per the usual tier
   discipline.

Not blockers: system opcodes are generation-invariant (proven by the corpus
parse), the expression/register VM is shared, text opcode signatures are
identical in shape to Routes, and the extraction/translation pipeline is
production-ready today.

## 8. Validation evidence index

`runtime/leaflegacy/evidence/kusari-opcode-table-0001/`:

- `parse-evidence.json` — 560/560 corpus parse results + opcode usage inventory
- `deepcheck.json` — block/branch alignment proof
- `binary-evidence.md` — kusari.exe jump-table analysis notes
- `visual-proof-report.json` — the post-change Routes regression gate run
- `regression-comparison.json` — byte-exact comparison against the 0114 chain
- `extraction-validation.txt` — leaflegacy_text validate output
- `controls.txt` — Aruruu 10/10 control + python suite results

## Appendix: full per-opcode mapping
