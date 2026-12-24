# To Heart 1997 (LVNS3 v1.00) probe: generation identification and support verdict

Status: probe **complete** (2026-12-24). Zero implementation — measurement
only, per mission scope. Evidence: `evidence/toheart97-probe-0001/`
(gitignored, local-only): probe scripts + `probe-summary.json`. Game data
read-only throughout; disc extraction to `D:\tmp\th97-probe` scratch.

## 1. Generation identification — the headline correction

**To Heart 1997 is not a distinct engine generation. It is the same LVNS3
engine generation as the 2003 renewal edition, at format level identical in
every measured dimension.** The family tree position the runtime plan
assumed ("LVNS3 v3.00 renewal versus the better-documented 1997 v1.x line,"
with a "bounded and testable behavior gap") is confirmed at the version-string
level but the gap turns out to be smaller than documented anywhere:

| artifact | 1997-05-23 original | 2003-06-19 renewal |
|---|---|---|
| engine executable | `LVNS3.EX` 206,336 b — "**Leaf Visual Novel Series Vol.3 @ Version 1.00**" | `LVNS3.EX_` 229,376 b — "**Version 3.00**" |
| script archive | `LVNS3SCN.PAK` 1,175,106 b sha256 `d8bf18ad2f963f56…` | 1,167,498 b sha256 `2a008072181c170b…` |
| asset archive | `LVNS3DAT.PAK` 39,229,935 b sha256 `875687ab156d095e…` | **byte-identical same sha256** |
| container format | keyed LEAFPACK, **same 12-byte key** `D1586A569A13A5F77C3E74` | same |
| registry/ID | `SoftWare\Leaf\ToHeart`, same file family (`LVNS3_*`, `LEAF.LFG`, `LEAF256`, `LEAFCODE`, `LEAF_MAX3`) | same |

Both discs are mixed-mode (MODE1 data track + CD-DA audio tracks — 1997: 30+
audio tracks starting at 04:27, renewal the same shape). The renewal disc is
a raw 2352-sector bin needing the 16-byte offset conversion; the 1997 bin is
already 2048-sector MODE1.

The v1.00/v3.00 delta at the data level:

- **Assets: zero delta.** All 584 DAT members byte-identical — every LF2
  image, the KNJ font, P16 PCM audio, LFG palette effects, CHR_PAL.DAT.
- **Scripts: 808/990 common members byte-identical; 182 differ.** Of the
  182, **7 differ only in compressed bytes with identical decoded text**
  (compression-level drift), and 175 carry real text edits. The edits are
  content revision, not format drift: sampled diffs are all-ages/renewal
  rewrites (鞄→カバン orthography, 生徒→学生 school-to-college censorship,
  裂かれ→割かれ wording). 1997 row count 7,970 vs renewal 7,893.
- **Membership delta:** 1997 carries `00F1/00F2/00F3.SCN` — pre-release
  demo/preview content (Akari's promotion monologue, heroine introduction
  scenes). The renewal deletes them and instead carries `00E0/00E1/00E2.SCN`
  which are **2-byte `\x01\x00` empty placeholders** — the same placeholder
  shape the renewal corpus documents for its other four system entries.
  Correspondingly the 1997 corpus has **zero placeholder scripts** (993/993
  populated) where the renewal has four.

## 2. Format compatibility matrix (measured, corpus-wide)

Everything below ran against the real 1997 disc content with the existing
unmodified tooling — **no code changes were needed anywhere**.

| layer | tool/parser | result |
|---|---|---|
| keyed LEAFPACK container | `leaflegacy.py parse_leafpack` (renewal key) | **993/993 SCN + 584/584 DAT entries parse**, offsets/sizes coherent |
| SCN LZSS container | `parse_scn_container` (inverted-bit LZSS + xor-0xff) | **993/993 parse, all exactly two blocks**, zero trailing-garbage rejections |
| indexed blocks | `split_indexed_block` on both blocks of every script | **993/993/993/993 ok** — 8,022 total message entries |
| LVNS message decode | `leaflegacy_text.decode_toheart_message` + renewal `toheart-thfont.tbl` glyph table | **7,970 production rows, 8,022/8,022 end-clean, 0 truncated, 0 missing glyphs** |
| control-opcode census | extractor `control_counts` | **59 distinct opcodes — the exact same 59 as the renewal corpus, zero exclusive opcodes in either direction**, near-identical usage counts (b2 keywait 37,053 vs 36,862; c1 3,843 vs 3,787; …) |
| LF2 images | `leaflegacy_images.decode_lf2` | **522/522 decode**; visual coherence verified (horizontal-neighbor mean luminance delta 13.1 vs ~85 noise baseline — real artwork) |
| LFG palette effects | `decode_lfg` | 2/2 decode |
| P16 audio | inventory only | 58 members present, format not probed (PCM per prior documentation) |
| KNJ font | inventory only | `KNJ_ALL.KNJ` 199,368 b present (glyph rendering is runtime scope) |
| production extraction | `extract_toheart()` end-to-end | runs clean: 993/993 scripts parsed, 7,970 rows / 1,332,578 chars, 52 empty-message skips, zero errors |

## 3. Execution probe — honest negative result

**No LVNS3 execution layer exists in the leaflegacy crates, so there is
nothing to measure a boot against.** The Rust `leaflegacy-vm` implements the
comic99 eve/mes VM, the DCE EVS/SPT VMs, and the Routes/Kusari SDT Escript
VM — the LVNS3 SCN scene-opcode layer has no VM in any crate. The mission's
"how far does mesvm/eve execution get" answer is: those VMs target a
different engine family (PAK1-v2/eve.dat) and are structurally inapplicable
to LVNS3 — SCN scripts are not eve programs, and there is no mes/eve content
in the ToHeart archives to feed them.

What exists instead is the message-level execution evidence: the 1997 scene
scripts use the **identical control-opcode vocabulary** as the renewal
(same 59 opcodes, same distributions), and the renewal opcode semantics are
the documented "v3.00" line that external references (xlvns, lvns3-decomp,
toheart-nx — licensing caveats per the runtime plan) describe. The block-0
event-layer structure also parses corpus-wide: 927/993 scripts carry exactly
3 event entries (the standard `20 … ff` shape), with the remainder carrying
4-25 entries.

The runtime-plan's open question — "exact LVNS3 v3.00 renewal differences
from the better-documented 1997 v1.x line" — is now bounded precisely: at
the script-data level the two are the same opcode vocabulary with content
edits, so the v1.x/v3.00 behavioral question reduces to the native
executable layer (system screens, save layout version tolerance, CD-audio
handling), not the script VM. Save files are byte-size identical
(`LVNS3_NN.SAV` 9,028 bytes on both discs).

## 4. Verdict

**To Heart 1997 is supported-by-construction at the parse/extraction/image
layer, and its onboarding cost is exactly the LVNS3 runtime lane — no more,
no less.** Specifically:

1. **No new format work is needed.** Any future `lvns3-toheart` VM profile
  developed against the renewal corpus reads the 1997 corpus as-is. The two
  editions can even share one profile with a per-edition source-hash key,
  since the container, script, message, image, and key layers are identical.
2. **The translation-extraction lane works today unchanged** — pointing
  `extract_toheart` at the 1997 `LVNS3SCN.PAK` produces a complete
  production workspace (7,970 rows) with zero adaptation. The only delta a
  production lane would need is cosmetic: the hardcoded game slug
  `toheart-renewal` and the archive-name metadata.
3. **The remaining cost is the LVNS3 VM itself** — the scene-opcode
  execution semantics (the 59-opcode vocabulary: b0/b2/b3 text flow, 80-87
  scene/portrait/music choreography, a0-a8/c0-c9/f5-f8 system and branching
  families), the KNJ bitmap font renderer, CD-audio emulation, and the
  calendar/system layer. That cost is shared 1:1 with the renewal lane —
  it is the documented "To Heart as the second runtime lane" item in the
  runtime plan, unchanged in shape but now de-risked: the v1.x/v3.00
  uncertainty is measured down to a native-executable-level question only.
4. **Bonus correction to the family tree:** because the renewal is a
  content-edited reissue sharing the 1997 assets byte-exactly, an LVNS3
  runtime that boots one edition boots both, and translation overlays keyed
  by member+message-index would need row-level reconciliation only for the
  175 text-edited scripts.

## 5. Probe artifacts and reproducibility

- Evidence scripts: `evidence/toheart97-probe-0001/probe_*.py` + `probe-summary.json`.
- Scratch extraction `D:\tmp\th97-probe` is regenerable: 7z-extract either
  rar in `D:\Devin\game-sources\[970523][Leaf]ToHeart\` (the bin+cue and
  mdf+mds containers hold the same disc; bin+cue was used), pycdlib-walk the
  ISO for the 1997 disc; for the renewal rar, convert MODE1/2352 track 1
  (strip 16-byte sector headers through index01 of track 2 at 04:31:36) then
  pycdlib-walk. Per the retention policy both rar containers are duplicate
  rip formats of the same discs; the disc images themselves are extraction
  intermediates, and the scratch tree should be deleted after evidence
  review.
- mdf+mds rar was not extracted — the bin+cue already answered everything;
  per the container-redundancy rule the mdf copy is a deletion candidate
  once content preservation is settled.
