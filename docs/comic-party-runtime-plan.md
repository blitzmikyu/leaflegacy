# Comic Party runtime support plan — dual-edition scoping

Status: scoping complete 2026-12-22. Assessment and recovery-lane design only —
no implementation, no runtime/leaflegacy contact (Kusari lane ownership), no
spend. Local-only document.

Scope: both target editions — Comic Party (1999 original, PAK1-v2/MES) and
Comic Party DCE/Renewal (2003, AR10/SPT+EVS) — against the leaf-legacy runtime
whose Routes profile is now deep (patches 0088–0122, engine semantics through
character composition and screen fades, Android device-proven). Informs the
runtime lane(s) and the merge/alignment tooling for the union-translation
production strategy.

## 0. Verdict summary

| Question | Answer |
|---|---|
| Are the two editions the same engine? | **No.** Two genuinely different engine generations sharing only the scenario lineage and the author-facing markup dialect. Containers, script bytecode, images, audio, and the simulation VM are all different. Not "one engine wearing two skins" — but also not unrelated: DCE reads like a console-generation rewrite of the same lead programmer's architecture. |
| One runtime lane or two? | **Two profiles, one shared host.** Same relationship as Kusari-to-Routes: shared suite-owned leaf-legacy shell (archive layer, FFI host, Android packaging, text/markup machinery), per-profile parsers/VMs. DCE first, 1999 second — DCE is the richer target and structurally closer to the validated generation. |
| Is the text overlap high enough for union translation? | **Yes, decisively.** 25,899 exact loose-normalized shared unique strings; ~32k of a 94.7k naive unique corpus align exactly; fuzzy alignment of edition-edited lines projects the real union translation volume to ~62.5k uniques — about **47% of the combined 134,244 production rows** need bespoke translation, the rest is reuse. |
| Can the merge be row-level? | **Yes with tooling.** Exact-match rows key trivially by normalized source text. The edited-line population is large (29% of unmatched sample at ≥0.9 similarity, 25% at 0.7–0.9) but mechanically alignable with high precision because edits are minimal (particle insertion, dialect leveling). Human or model adjudication needed only for the 0.7–0.9 band. |
| Where is the VM-semantics risk? | Concentrated in the **simulation layer**, not the script VMs. DCE SPT is parsed end-to-end today (114 distinct opcodes, arg-count ABI validated); 1999 MES rows are extracted but eve.dat control programs are structurally probed only. Neither VM's opcode *semantics* are mapped, and there is **no GPL source coverage for either edition** — this is the first leaf-legacy lane with zero reference source. |
| Raising-sim machinery lives where? | Unlike pia3 (everything in compiled native scene functions), both Comic Party editions have genuine bytecode VMs with the sim state machine split between script opcodes and engine-side systems (schedule editor, map movement, stat screens). The .EVS/eve.dat programs are the sim-event choreography; the *rules* (stat math, scheduling outcomes) are native — meaning even perfect VM execution requires reimplementing native sim screens, exactly the pia-radish phase-4 cost center. |

## 1. Format-generation mapping

Chronological positions in the Leaf lineage as now evidenced:

```
1997 ToHeart v1.0 (LEAFPACK encrypted) ── 1999 Comic Party (PAK1-v2/MES)
        │                                        │
1999-2003 LVNS3 v3.00 renewal line        2001 Dreamcast Comic Party
        │                                        │
2003 Routes (KCAPv2/SDT Escript) ◄── 2003 DCE reverse-port (AR10/SPT+EVS)
        │
2004 Aruruu / 2005 Kusari (LAC generation, SDT tables diverge)
```

### What carries from the leaf-legacy machinery

| Layer | 1999 (PAK1-v2) | DCE (AR10) | Routes runtime carry-over |
|---|---|---|---|
| Container | PAK1 v2, fixed 28-byte index, custom LZSS — parsed/written by tools today, byte-exact rebuilds | AR10 + XOR-encrypted members (key 145), parsed/written byte-exact today | Archive layer is new per profile but small; the member-streaming/overlay-resolution architecture carries |
| Script container | MES indexed row table (u32 count + u32 offsets + 8 bytes/row metadata + CP932 NUL strings) — no code at all | SPT word-aligned u32 record stream, entry-point table, validated fixed-arg-count ABI for 114+1 opcodes, strings inline | Both differ completely from SDT; no instruction-level carry. The *row overlay key* concept carries |
| Text markup | Printable-ASCII control channel: r break, l/n/s sizes, w waits, k/q kinsoku, %f substitution family, private glyphs f040-f044 — **identical dialect in both editions** (token sets already unified in `normalize_comic_markup`) | Same dialect, adds `{ctrl:22}` anomaly | The normalized token contract is comic-shared, not Routes-shared — a third markup family in the pack layer, but the pack format itself is markup-family-agnostic by design |
| Images | Palettized .grp/.c16/.msk triplets, inventory-decoded (3,513 sheets) | CZ10/cz1 RGBA, inventory-decoded (1,077 members/3,021 frames) | Nothing from Routes BMP/BJR; but both formats already decode in `leaflegacy_images.py` — decode lane is port-to-Rust, not research |
| Audio | 22,050 Hz mono 8-bit **mu-law** WAV voice (7,298 clips), sound.pak mixed mu-law/PCM16 | Ogg Vorbis voice (26,052 entries, .sdt extension misnomer), raw PCM16 BGM.DAT with external track table | DCE audio is trivially consumable (same Ogg infra as Routes); 1999 needs a mu-law decoder (small, well-understood) |
| Video | .ani (book.ani/yoshi.ani, unexamined) | MPEG-1 .V files | MPEG decode needed for DCE regardless; shared with Routes' MPEG-1 requirement |
| Text rendering | GDI MS Gothic at runtime + private bitmap glyphs; font.pak has 69 image-like font/system sheets | GDI MS Gothic; private glyphs are cut from common.cz1 | No bitmap-font pipeline needed for English — proportional pack font path already validated by Routes; the comic layout problem is the 21-stride × 3-line fixed-grid geometry (see §5) |

### Cross-generation kinship verdict

- **DCE ↔ Routes/Kusari**: the SPT/EVS architecture is a *sibling*, not a parent,
  of SDT Escript. No shared opcode numbering, no shared system VM shape (SDT is
  a u16-opcode byte stream with 50 registers + long stack; SPT is a u32-word
  record stream with entry-point tables). The kinship is architectural
  (choreography scripts + event programs + entry tables), which means the
  *conceptual* reversing methods transfer but almost no code does.
- **1999 ↔ anything**: PAK1-v2/MES is the most primitive generation in the
  family — indexed string table plus separate control programs, the Shizuku/
  Kizuato-era pattern. Structurally simplest, semantically least documented.
- **DCE ↔ 1999**: the link is the *scenario content* and the markup dialect,
  not the engine. DCE is documented in the extraction evidence as the
  "Dreamcast Edition reverse port" — console-generation rework back-ported to
  Windows, exactly why it's architecturally alien to the 1999 original.

## 2. The VM-semantics problem, per edition

### 2.1 DCE: SPT + EVS

**SPT (scene scripts)** — strong structural position:

- 1,257/1,257 members parse end-to-end; no-op rebuilds byte-exact; enlarged
  rebuilds reparse with valid branch targets. Branch semantics proven: opcodes
  0x0B/0x0C and 0x40–0x45 carry **entry-table indices** (not byte offsets), so
  resize relocation only rewrites the entry table.
- Fresh census (this lane, all 1,257 scripts): 179,927 records, **114 distinct
  opcodes + the 99999 voice-link pseudo-record**. Distribution is extremely
  top-heavy: opcode 26 (text, 75,765) and 51 (45,489) and 52 (13,674) dominate;
  30/31/32/33/34 (~11.6k combined) are the next tier; everything else is
  long-tail. Text ops are 0x1A/0x1D; choice is 0x0A.
- Text records carry four trailing u32 words with strong voice linkage
  (25,992/26,023 simple references resolve to VOICE.AR1 entries).
- `99999` with 4,766 uses is the extraction-visible voice/system pseudo-op —
  semantics unmapped but structurally regular.

**What opcodes 51/52 plausibly are** (inference, not proven): the two dominant
non-text opcodes in a 60:40 ratio pattern against text records smell like
speaker/portrait control and per-line choreography — the working hypothesis for
the reversing lane is that opcodes in the 30–57 range are the visual/audio
event family (bustup display, background, voice/wait control), 1–25 the system
control flow family (branches, flags, calls), and 60+ the sim/minigame family.
This is testable cheaply: correlation of argument patterns against corpus
statistics and the known event naming (EVaya/EVmin/as_/su_/yu_/un_/xx_ script
stem taxonomy).

**EVS (simulation/event programs)** — the real blocker:

- Five files: ALWAYS.EVS (40.5 KB), COMIPA.EVS (44.7 KB), C_MOVE.EVS (14 KB),
  H_MOVE.EVS (33 KB), H_TEL.EVS (20 KB) — probed this lane: **pure u32 word
  streams, zero ASCII strings, zero CP932 runs, ~74% NUL bytes**. They are
  compiled bytecode with no embedded text (all display text lives in SPT).
- The first words of ALWAYS.EVS decode as plausible record headers:
  `(15, 1, 1, 0, 0, 9, 1, 3, 520, 1, 1, 12, 14, 1, 48, 15, ...)` — repeating
  16-word-ish packet shapes with small-integer fields. COMIPA.EVS starts
  differently `(28, 2, 24, 0, 0, 12, ...)`. No entry-table magic is evident;
  structure is unmapped beyond "word-stream packets".
- Names are semantic gold: ALWAYS/COMIPA are the core sim loops; C_MOVE/H_MOVE
  are convention/movement choreography; H_TEL is the telephone-event system.
- EVENTF~1.TBL/EVENTL~1.TBL (EventFile.TBL/EventLable.TBL) are the script-name
  tables: `mzrm_s`, `mz_c0101`… fixed 20-byte stride CP932 names — the binding
  layer between EVS programs and SPT scripts. EVENTL is a u16-pair table
  (no strings) — plausibly label/entry indices.

**Exe archaeology (COMIPART.EX_)**: 958 KB uncompressed PE32, carries only 776
ASCII strings — minimal embedded machinery. Key evidence: archive name strings
(`event.ar1`, `bustup.ar1`, `script.ar1`, `VOICE.ar1`), the five EVS names,
both TBL names, `ComiPaRT` window class, `Version `, `incompatible version`,
and zlib inflate error strings (CZ10 decode is zlib-inflate per row —
consistent with the image inventory findings). **No Leaf/AQUAPLUS/Dreamcast
banner strings** — the executable is stripped of identity beyond filenames.
Import surface includes mixerGetNumDevs (waveOut audio generation, not
DirectSound — an *older-generation audio stack* than Routes). The reversing
lane target is the SPT/EVS interpreter loop inside this 958 KB binary — small
enough for full-table recovery in the Kusari style, but with zero GPL anchor:
every opcode name/semantic must be inferred from behavior, unlike Kusari where
the GPL enum gave the skeleton.

### 2.2 1999: MES + eve.dat

**MES** — string tables, fully extracted (57,495 rows across ten heroine-keyed
files: asa/aya/chi/com/eim/iku/min/miz/rei/yu +mes pairs). The 8-byte-per-row
metadata is two u32s per row — sample values (0x59, 0xb), (0x9, 0x17),
(0x9, 0xb) — plausibly (voice-group/flags, row-length or voice-index) pairs.
The metadata lane is quick reversing but currently uninterpreted.

**eve.dat** — the control programs, probed this lane:

- u32 count + u32 offset table, region-relative — parse shape already known,
  but now with concrete numbers: asaeve.dat is **124,164 bytes for 74 entries**,
  offsets dense and ordered (first diffs 490/1071/605/1029/105/10/189…).
- Records are **u32 word streams of small integers**: first record opens
  `(40,8,70,101,51,0,61,6,1,100,29,701,6,51,1,100,0,51,2,60,101,51,3,101…)` —
  no strings, no floats, values in 0–1000 range with repeating motifs (the
  `51,x,1,100` / `51,x,n,101` recurrence looks like an instruction family with
  small operand). This is a real bytecode, denser than SPT, and the
  instruction width is probably fixed-small or nibble-packed — 1,678 bytes/entry
  average across 74 entries per heroine.
- The ten eve.dat files pair 1:1 with the .mes files by heroine prefix —
  **scenario events are per-heroine program+text pairs**, with the
  cross-cutting sim logic (calendar, stats, schedule resolution) necessarily
  native in Comic.exe (511 KB — small binary, MSVC-era, the whole sim engine
  plus VM interpreter plus UI in half a megabyte).

**No GPL coverage for either edition**: the aquaplus_gpl tree contains only
ToHeart2, TtT, 鎖, and アルルゥとあそぼっ — nothing Comic Party, nothing MES/
SPT-era. The internal engine class name documented in the Kusari source is
"ADV System YMZ" (AVGYMZ.h). The Comic Party lead (Toru/Yuuji Minami — "YMZ"
plausibly) lineage means opcode *concepts* may rhyme with the SDT family, but
there is no textual evidence to mine. **All semantics must come from retail
binary disassembly plus behavioral probing.** This is the cost driver, and it
is exactly what the Kusari lane just priced: table recovery there was
GPL-anchored and still took a dedicated lane; here the same work is
anchor-free.

## 3. Raising-sim machinery: script vs engine split

Comic Party is genre-class raising-sim like Pia Carrot 3, but architecturally
opposite:

| | Pia Carrot 3 | Comic Party (both editions) |
|---|---|---|
| Scene content | Compiled x86 in scenario.dll | Genuine bytecode scripts (SPT / mes+eve) |
| Sim rules | Native helpers + scene branches | Native in main exe (stat math, schedule resolution, money) |
| Sim screens | Native (schedule editor 6.7 KB of x86) | Native (schedule, status, shop, convention movement) |
| Minigames | Native (cards) | Native (typing game — TYPING.TXT corpus excluded from translation scope by design, needs adaptation decision) |

Implication per edition:

- **Script VM execution alone does not make the game playable.** Even a perfect
  SPT/eve interpreter reaches only the event scenes; the daily loop (schedule
  assignment → stat resolution → week advance → convention events) is native
  code that must be reimplemented as host systems. This is the pia-radish
  phase-4 lesson arriving inside a VM lane.
- **But the events/text are cleanly separated** — unlike pia3, where text was
  entangled in compiled control flow, Comic Party's entire narrative corpus is
  already extracted and keyed. The runtime lane can therefore stage: ADV-event
  playback first (the bulk of user-facing content), sim-loop interstitial
  systems second.
- DCE's five-file EVS separation (ALWAYS/COMIPA/movement/tel) suggests the
  console generation *factored* the sim choreography into bytecode — more of
  the sim is script-visible in DCE than in 1999, where only per-heroine event
  programs exist as bytecode and everything else is native. **DCE is the more
  script-driven edition**, consistent with the console port needing
  deterministic scripting.

## 4. The dual-edition engine verdict (detailed)

Two different engines, one authorial lineage:

1. **Everything below the content layer differs.** Container (PAK1-v2 vs AR10),
   script bytecode (indexed string tables + separate u32 control streams vs
   word-aligned record streams with inline strings), images (palettized
   triplets vs RGBA CZ10), audio (mu-law WAV vs Ogg), video (unknown .ani vs
   MPEG-1), text rendering (GDI throughout vs GDI+custom glyph bitmaps),
   resolution assumptions.
2. **What is shared**: the printable-ASCII markup dialect (r/l/n/s/w/k/q + %f
   substitutions + the five private glyphs — token-for-token the same
   language), the %f0–%f5 player-name substitution family with the same
   meanings, the heroine-prefixed scenario organization, and the broad
   two-stream architecture (scene text separate from control programs).
3. **DCE is not a port of the 1999 engine** — it's the Dreamcast-generation
   rewrite. The shared markup dialect tells the real story: the scenario
   *authors* wrote in the same markup language for both editions, and the
   content was re-set edition by edition (hence the particle-level textual
   drift measured in §5), but the engines interpreting that markup are
   independent implementations.

**Consequence for lanes**: two VM profiles (`pak1-comic99`, `ar10-comipa-dce`)
in one leaf-legacy family, sharing host/pack/overlay/markup-lower machinery.
No opportunity to implement one and inherit the other — but full opportunity
to share everything except the profile-specific parse/execute/resource layers.
The existing runtime plan already names exactly these two profiles as
"initially resource viewer/text validator"; nothing in this assessment
contradicts that staging.

## 5. Content alignment measurement (merge-tooling ground truth)

Method: full-corpus comparison of the two production extractions
(57,495 + 76,749 rows), exact and loose-normalized (control tokens stripped,
whitespace removed), plus a 400-sample difflib near-match study of unmatched
rows. Numbers:

| Measure | Value |
|---|---|
| 1999 unique normalized source strings | 41,738 |
| DCE unique normalized source strings | 53,773 |
| Exact raw-string overlap | 20,235 |
| **Loose-normalized shared uniques** | **25,899** (62.1% of 1999 uniques, 48.2% of DCE uniques) |
| 1999-only uniques / DCE-only uniques | 15,280 / 27,646 |
| Row-level loose coverage | 58.0% of 1999 production rows exist in DCE; 50.8% of DCE rows exist in 1999 |
| Character-volume coverage | 41.1% of 1999 chars / 35.0% of DCE chars exact-matched |
| Naive independent unique total | 94,724 |
| **Aligned union (exact only)** | **68,825 uniques — 27.3% saving** |
| Near-match sample of 400 unmatched-99 rows vs DCE pool | ≥0.9 ratio: **29%**; 0.7–0.9: 25%; <0.7: 46% |
| **Projected union translation volume** | **~62,500 uniques — ~34% total saving vs independent production** |
| As fraction of combined 134,244 production rows | 47% bespoke, 53% reuse/autofill |

Key qualitative findings:

1. **The ~5,700-row exact-to-loose delta is almost entirely `{br}` placement
   drift** — the editions re-broke lines within otherwise identical text (DCE
   re-set text for its 21-stride layout). For translation alignment this means
   break positions must *not* be part of alignment keys, and — critically —
   **the pack pipeline must treat break placement as per-edition layout data,
   not translation content**. The same English line needs different `{br}`
   placement per edition anyway (and ideally neither, if the pack renderer
   re-wraps proportionally).
2. **The near-match population is dominated by trivial edits**: particle
   insertion/dropping (は/が/を/の), dialect leveling (Kansai や/わ forms
   standardized in DCE — visible in the samples), comma insertion. These are
   mechanical enough for high-precision automated alignment; the translations
   are almost always identical in meaning, so one translation serves both with
   at most trivial rephrasing.
3. **The <0.7 band (~46% of unmatched) is genuine edition-unique content** —
   DCE-only is the larger pool (27.6k vs 15.3k uniques), consistent with DCE
   being the expanded edition (new heroine routes/content — the console
   edition added substantial material).
4. Row-level duplication inside each corpus (15,757 / 22,976 extra duplicate
   copies) is already handled by exact-autofill in the ingestion pipeline and
   is orthogonal to cross-edition alignment.

### What the merge tooling needs to do

1. **Build the cross-edition alignment index** once, offline:
   exact-loose matches keyed automatically; fuzzy candidates (≥0.7) emitted as
   adjudication pairs with ratios; <0.7 rows flagged edition-unique. Output: a
   durable `comic-party-alignment.json` mapping edition-row-id ↔
   edition-row-id + confidence + class (exact/fuzzy/unique). This is cheap
   tooling (one day-scale task, mostly the difflib harness above productionized
   with length-bucketing).
2. **Union production units**: translate the union once — exact-matched rows
   translated once and applied to both editions' rows; fuzzy-aligned rows
   translated once with per-edition adaptation notes only where meaning
   actually diverges; edition-unique rows translated normally. Batch planning
   must interleave both corpora so shared rows are produced once, in shared
   context (scene context differs per edition — the script-context files must
   carry both editions' placement metadata for aligned rows).
3. **Per-edition pack assembly**: rows keyed back into each edition's physical
   row IDs. The existing physical-keyed overlay contract already supports this
   — the alignment layer only affects *production*, never runtime identity.
4. **Break/layout separation**: production rows should translate the
   loose-normalized text (breaks as markup tokens preserved in place for
   engine reference, but translators instructed the breaks are advisory).
   Long-term the right answer is proportional re-wrapping in the renderer with
   authored-break override — the same NVL wrap question the Routes pilot is
   answering right now. Do not commit to fixed-grid English layout before the
   Routes pilot GO/NO-GO result exists.
5. **Speaker/heroine context alignment**: script organization is heroine-keyed
   in both editions; the alignment index should exploit heroine/file stems as
   a blocking key for fuzzy matching (huge precision win — a line in asames.mes
   can only align with as_/aya-family SPT scripts).

## 6. Cost/phasing estimate

Calibration: Routes generation lanes ran roughly one patch per engine-semantics
family with GPL anchor source available (0088–0122 = 35 patches over 3 days of
agent time, but much of that is host/packaging/Android machinery that Comic
Party inherits free). Kusari table recovery with GPL anchor + binary
cross-validation + corpus proof was a single focused lane (~1 patch + analysis
day). Pia-radish estimates native-screen-heavy raising-sim support at 18–27
patches / 4.5–11.5 agent-hours *with exported symbol names*, which Comic Party
lacks.

Comic Party differences: no GPL anchor at all (worst case in the family), but
small executables (958 KB / 511 KB, MSVC 6-era unobfuscated x86), validated
parse-level formats, uniform corpora, and the leaflegacy host/pack/Android
machinery already built. The sim-screen cost is real but the ADV slice is
independently valuable.

### Per-edition phased plan

**DCE first** (recommended) — richer content, modern-ish assets (RGBA/Ogg),
exe probe infrastructure already proven through original-engine-0002:

| Phase | Deliverable | Est. patches | Agent time | Risk |
|---|---|---|---|---|
| D1. SPT opcode semantics recovery | Full 114-opcode table names/signatures/semantics from COMIPART.EX_ disassembly + corpus statistics; jump-table recovery in the Kusari style; system family (1–25) control flow proven by branch-target alignment already | 1–2 | 1–2 h | Medium — no GPL anchor; mitigated by tiny exe and validated corpus self-synchronization |
| D2. Headless SPT interpreter | System control flow, flags/registers, text/choice execution driving the extracted row keys; boot through a heroine event script headless | 2–3 | 1–1.5 h | Medium |
| D3. EVS structure + sim-program semantics | EVS packet/instruction format, the ALWAYS/COMIPA sim loop, TBL binding semantics; headless day-loop skeleton | 2–4 | 1.5–3 h | **High** — the true unknown; zero plaintext, no anchor |
| D4. DCE visual/audio slice | CZ10 compositing, bustups/backgrounds, Ogg voice linkage through the trailing-word voice metadata, MPEG-1 video, message window with the 21-stride geometry or proportional rewrap decision | 3–5 | 1–2 h | Medium — formats decoded, but layout/fidelity reversing is exe-driven |
| D5. Sim systems | Schedule/status/shop/convention movement screens, stat model, save state | 4–6 | 1.5–3 h | **High** — native reversing, no symbols |
| D6. Minigames + extras | Typing game adaptation decision (excluded from translation already), omake content | 2–4 | 0.5–1.5 h | Medium |
| **DCE total** | playable DCE | **14–24** | **~6.5–12 h** | |

**1999 second** — simpler formats but the most opaque sim and oldest asset
generation; benefits from DCE reversing method transfer (same author lineage —
opcode families may rhyme once DCE's are named):

| Phase | Deliverable | Est. patches | Agent time | Risk |
|---|---|---|---|---|
| N1. eve.dat VM recovery | Instruction format + semantics from Comic.exe disassembly; mes metadata interpretation; heroine event programs decoded | 2–3 | 1.5–2.5 h | High — densest/most alien bytecode, smallest exe helps |
| N2. Headless 1999 interpreter | event program execution driving mes row keys | 1–2 | 0.5–1 h | Medium |
| N3. 1999 visual/audio slice | grp/c16/msk palettized compositing, mu-law voice, GDI-generation text geometry | 3–4 | 1–2 h | Medium |
| N4. 1999 sim systems | Calendar/stats/schedule/screens from Comic.exe native reversing | 4–6 | 1.5–3 h | **High** |
| **1999 total** | playable 1999 | **10–15** | **~4.5–8.5 h** | |

**Shared/merge tooling** (independent of runtime lanes, unblocks production):

| Phase | Deliverable | Agent time |
|---|---|---|
| M1. Alignment index build | `comic-party-alignment.json` with exact/fuzzy/unique classes, heroine-stem blocking, adjudication export | 0.5–1 h |
| M2. Union batch planning | cross-edition production units in batch-input generation, per-edition pack assembly keys | 0.5–1 h |
| M3. Adjudication pass on the 0.7–0.9 band | model-assisted review, human sign-off on borderline | 1–2 h spread across production |

### Honest risk notes

- **The D3/N1 EVS-eve.dat lanes are the critical unknowns** — everything else
  is engineering against validated formats. If the sim VMs prove intractable
  (possible: they may encode substantial native-callback logic), the fallback
  that preserves most user value is an **ADV-only profile**: play the event
  scripts as a linear/scene-select experience with the sim loop stubbed —
  useful for translation QA even in the worst case, and the extraction already
  supports it.
- **Original-engine QA side-path exists for both editions NOW**: same-length
  mutations proven on both retail executables. Same-length constraint makes it
  useless for real English text, but insertion/resizing original-engine probes
  are a cheap parallel validation lane while the runtime is built (DCE:
  SPT resize is structurally validated, original-engine insertion untested;
  1999: MES resize validated structurally, the documented empty-text-box hang
  when resizing is an open original-engine defect worth one probe round).
- Audio generation note: COMIPART uses waveOut (mixerGetNumDevs import) — an
  older stack than Routes' DirectSound, behaviorally irrelevant to the suite
  runtime but relevant to fidelity claims.

## 7. Recommended sequencing

1. **Immediately: merge tooling M1/M2** — independent of all runtime work,
   unblocks union-translation production planning, cheap. Production itself
   should still hold per the existing rule (no mass Gemini production until at
   least one runtime or original-engine validation path exists — and note the
   original-engine path technically exists for both editions in narrow
   same-length form; the user may judge whether that satisfies the gate for
   starting batch production of shared rows, since worst-case QA can cycle
   through the Windows executables).
2. **Kusari lane completes first** — it's in flight and its execution-layer
   gaps (LAC runtime, LGF, voice family, profile-aware execution) are the
   direct dress rehearsal for multi-profile leaf-legacy execution. Comic Party
   profiles should not start until the profile-execution architecture exists;
   otherwise D1/D2 would have to invent it and collide with Kusari lane
   remediation.
3. **Routes production pilot concludes** — its NVL wrap GO/NO-GO directly
   decides the Comic Party layout strategy (fixed-grid replication vs
   proportional rewrap), which is the biggest layout-design input to D4/N3.
4. **Then D1–D2** (DCE table recovery + headless interpreter) as the first
   Comic Party runtime lane — one focused lane, before committing to the full
   D3–D6 build. Phase D3 is the decision gate: if EVS recovery succeeds, the
   full DCE build is justified; if not, fall back to ADV-profile and reassess
   whether 1999's eve.dat looks more tractable (doubtful — it's denser).
5. **1999 lane strictly after DCE** — the editions share the markup dialect
   and content, so DCE-developed markup lowering, voice-linkage handling, and
   glyph handling transfer; the reverse order would spend the harder reversing
   effort on the less valuable target.
6. **Translation production start**: after M1/M2 *and* D1 (or the
   original-engine insertion widening probe) — the union corpus is large
   (~62.5k unique rows, roughly 3× the Routes corpus), so production lead time
   is long and starting it in parallel with runtime lanes D2–D5 is the
   efficient overlap, exactly the Routes pattern.

Total estimate if both editions go to playable: **24–39 patches, ~11–20.5
agent-hours of runtime lane work plus ~2–4 h merge tooling** — comparable to
the whole Routes-generation build to date, dominated by anchor-free reversing
and native sim screens. The ADV-only fallback caps it at roughly half that.

## 8. Open questions for the reversing lanes

1. Does the SPT argument ABI validated for parsing match the exe's actual
   operand widths for all 114 opcodes, or are any fixed-arg-count entries
   over/under-counted in families the corpus doesn't exercise? (Parse
   self-synchronization already proves the exercised ones.)
2. Is 99999 a real opcode or a container-level pseudo-record? (4,766 uses,
   arg count 1.)
3. Do the EVS programs share instruction encoding with SPT (u32 word stream,
   similar record shape) or are they a third bytecode? First-words inspection
   suggests similar-but-distinct.
4. mes metadata pair meaning (voice linkage? length/flags?) — cheap,
   reverse from Comic.exe mes reader.
5. The DCE `%f5` vocative and cpdata save layout — needed for the name-entry
   flow and already documented as persisted in cpdata.000–009.
6. TYPING.TXT adaptation design — the one content piece with no literal-
   translation answer; product decision, not reversing.

## 9. Addendum: the "true Renewal Package" acquisition probe (2026-12-23)

The acquisition probe of `D:\Devin\game-sources\[Leaf] Comic Party (2003)
(Renewal Package).zip` (1.66 GB, arrived 2026-12-21) is complete and the
result is **negative**: the archive is another copy of the DCE media, not the
1999-generation Renewal Package reissue.

### Evidence chain

1. The outer zip contains exactly one payload member: the inner rar
   `[030619][Leaf]こみっくパーティー　リニューアルパッケージ版.rar`
   (1,662,736,275 bytes, stored uncompressed). Its SHA-256
   `f8c475f58831496bd7356b47894fcc8f499d518cf0479da6f3408c801a71e20e` is
   **byte-identical to the standalone rar already sitting in the game-sources
   root since 2026-12-19** — same object, duplicated acquisition, not new
   media.
2. The rar itself (despite the filename claiming "Renewal Package edition")
   contains only three payload files: `COMIPA_DCE.ISO` (1,587,494,912 bytes),
   `COMIPA_DCE.MDS` (4,323 bytes), and a Chinese fan-translation patch bundle
   (`汉化补丁/ComiPaDCE汉化补丁v1.01.7z`, 27 MB).
3. **The ISO is bit-identical to the DCE disc image already extracted** at
   `Comic Party Renewal/disc-image/COMIPA_DCE.ISO`: both hash to SHA-256
   `1479b41ee95ab213049e2f7402b1d43f12985db70ad6092c092238aa1e23566a` — full
   streaming comparison, not sampling. The .MDS sidecar also matches
   (`e58d411d…`). This is the same rip, byte for byte: the DCE (Dreamcast
   reverse-port) edition already exhaustively inventoried in
   `games/comic-party-dce/`.
4. The Chinese patch's own README (CK-GAL/SumiSora group, v1.01, 2008-05-16)
   confirms the edition taxonomy independently, listing exactly four Comic
   Party releases: PC 1999-05-28 ("the only non-all-ages version"), Dreamcast
   2001-08-09, **DCE 2003-05-30 (PC reverse-port of the DC version)**, PSP
   2005-12-29. The patch targets DCE only. Notably the README documents a
   2003-05-30 DCE date and makes **no mention of any 2003-06-19 Renewal
   Package edition at all**.

### Interpretation — the true Renewal Package exists but remains unacquired

External bibliography (vndb r3635, ja.wikipedia, moegirl, prop.gr.jp retail
listing) confirms the true Renewal Package is a **real, distinct edition**:
released 2003-06-19 by Leaf (not AQUAPLUS), Windows, **2 CDs** (not DVD),
**18+ with erotic content**, 640×480, partially voiced, JAN 4996802030627 —
explicitly documented as a reissue of the original 1999 game whose only
changes are XP support, a 32-bit installer replacing the 16-bit one, and
renewed hard-case packaging. Retail specs (Pentium 200 / 64 MB / 120–650 MB
HDD / 256 colors) match the 1999 generation exactly — nothing like DCE's
DVD/1.5 GB/full-color profile. This is the MES-generation adult reissue the
scoping plan postulated, and it is **not** the media inside this rar: the
scene group mislabeled a DCE rip with the Renewal filename (or grabbed the
wrong disc), exactly the same mislabeling already documented for the
`Comic Party Renewal` library folder.

Content expectations if it is ever acquired: per vndb the edition is the
1999 game unchanged apart from the installer — so the event.pak/mes/eve
payload should be **byte-identical or near-identical to the owned 1999
original**, and zero new translation content would result. The acquisition
value is therefore archival completeness and installer-convenience only,
**not** content. Note the bibliographies disagree by one day on the release
(2003-06-19 vndb/prop vs 2003-06-20 ja.wikipedia) — irrelevant noise.

### Consequences for the program (all consistent with current plans — nothing changes)

- **No extraction needed and none performed**: the byte-identical ISO is
  already extracted and inventoried. The redundant rar/zip pair stays in
  game-sources as the user's acquisition; no workspace created (the empty
  `extracted/comic-party-renewal/` probe dir was removed).
- **The dual-edition scoping stands exactly as written**: 1999 MES original
  (the adult edition, owned) vs DCE (console-generation expanded edition,
  owned and fully extracted).
- **The true Renewal Package remains unacquired** — it is genuine MES-
  generation media (2 CDs, 18+) that no rip in the library or in the
  scene-labeling chain actually contains; both "Renewal"-named acquisitions
  are the DCE disc. If a true copy ever surfaces, expected value is
  archival/installer-only: bibliographic evidence says the game payload is
  the unchanged 1999 original, so the union corpus would not grow. No active
  hunt is recommended — the MES-generation corpus we own (1999 original) is
  already the complete adult-edition content.
- The M1/M2 merge tooling corpus (1999 vs DCE) is confirmed as the complete
  production scope — a third edition would at most duplicate the 1999 rows.
- **Adult-content note for production**: since 1999 is the only 18+ edition,
  the 1999-unique content tail (8,538 distinct uniques in the alignment
  index) contains the adult material; DCE replaced it with the expanded
  console content (20,885 distinct uniques). This was already reflected in
  the alignment structure; the edition-identity verdict just confirms it is
  permanent.
- Minor bonus artifact: the rar carries the CK-GAL Chinese fan translation
  patch installer for DCE (`ComiPaDCE_chspatch_ver1.01.exe`). It is not
  relevant to the English union program, but it is proof-of-existence that
  DCE's SPT text layer was successfully machine-translated by a fan group
  through original-engine patching — weak corroboration that the DCE
  original-engine mutation side-path (§6 honest risk notes) is viable.

No runtime work, no spend, no game-data changes; probe intermediates
(`D:\tmp\comic-rar-probe`) cleaned.
