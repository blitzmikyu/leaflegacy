# Legacy Leaf image-overlay extraction/edit workflow

This document proposes the maintainer workflow for bulk image-overlay production in the four legacy Leaf games. It is a new image-pipeline plan; `docs/leaf-legacy-runtime-plan.md` remains the authoritative runtime/pack architecture and `docs/format-analysis.md` remains the authoritative corpus/container analysis.

The implemented first slice is `tools/leaflegacy_images.py`: an owner-local, in-memory inventory scanner. Owner-corpus hash-only evidence lives in `runtime/leaflegacy/evidence/image-inventory-0001/`. The export/reindex commands shown as **proposed** below are deliberately separated so the inventory contract can be reviewed before a bulk extractor writes thousands of regenerable images.

## Scope and ownership rules

Games in scope:

| Game key | Archive/profile family | Image forms inventoried |
|---|---|---|
| `routes` | retail KCAPv2 / `kcap-routes` | Leaf BMP and filename-keyed BJR |
| `toheart-renewal` | keyed LEAFPACK / `lvns3-toheart` | LF2; header/decoded LFG where present |
| `comic-party-1999` | PAK1-v2 / `pak1-comic99` | palettized GRP plus C16/MSK companions |
| `comic-party-dce` | AR10 / `ar10-comipa-dce` | multi-frame CZ10 |

Owner game data remains outside git. Inventory scans read archives in place and may write only metadata/hashes to the repository. Extracted PNG/WebP working files are regenerable copyrighted game data and must live in an explicitly chosen local work root outside the repository, or in another operator-approved ignored location. They are never evidence artifacts. Evidence consists of counts, keys, dimensions, hashes, validation logs, and small structural reports.

Out of scope for the first overlay-production slice:

- APC/AMP/EVOM animation timing/application metadata. Inventory may identify affected members, but animation semantics remain runtime work.
- Video/audio streams and script-only archives. This is a still-image overlay pipeline even when those resources share the same outer archive format.
- Bitmap-font replacement as image editing. `bitmap-font` rows are inventory evidence for a separate font pipeline, not default image-overlay candidates.
- Original-archive reinsertion as a production path. Archive rebuilds remain private original-engine QA only; production packs are runtime overlays.
- Semantic slicing of sprite sheets into runtime `layer` values. The current pack contract accepts a layer string, but no leaf-legacy runtime consumer defines layer compositing yet. Inventory therefore emits an empty layer for ordinary composite frames.

## Inventory identity contract

Inventory rows use the same key shape consumed by `tools/leaflegacy_pack.py`:

```json
{
  "archive": "GRP.PAK",
  "member": "sys0102.bmp",
  "frame": 0,
  "layer": ""
}
```

Rules:

1. `archive` is the archive filename as scanned, not an absolute owner-local path.
2. `member` is the exact CP932-decoded archive member spelling. Case is significant. This is especially important for Routes BJR because the retail row-permutation key derives from the exact archive-stored filename casing.
3. `frame` is the zero-based CZ10 frame index. Single-image formats use frame zero.
4. `layer` is empty in inventory v1. Companion masks/alpha planes are part of the decoded composite and metadata, not independent overlay keys.
5. Duplicate member names inside one archive cannot be represented uniquely by this key. Inventory preserves `archive_member_index` and sets `duplicate_member_name`, but those rows are not eligible for overlay production unless the pack contract is deliberately extended with an ordinal. The current example is Comic Party 1999 `font.pak`; those entries are bitmap-font data and outside the default image workflow.
6. `position` and `backing_size` are read-only composition metadata. An overlay replacement represents the encoded image rectangle, not the full backing canvas. A runtime must continue to apply the original composition metadata.

Every detailed inventory row carries `format: leaflegacy-image-inventory-v1`; the aggregate evidence object uses `leaflegacy-image-inventory-summary-v1`. Rows additionally carry archive/member stored and plaintext SHA-256 values, decoded RGBA SHA-256, dimensions, bit depth/channel layout, compression/encryption, alpha mode, companion-member hashes, category, likelihood score, reasons, and OCR-free texture features. Detailed rows are local maintainer data. The committed evidence summary retains aggregate counts, archive hashes, row digests, and a bounded review list only.

## Inventory categories

The scanner is not an OCR engine. It combines naming evidence with deterministic pixel statistics and should be read as a review triage system:

- `system-ui` — system chrome, save/load/config/menu artwork, schedule/status UI, text-entry UI.
- `title-menu` — title/opening/logo/menu artwork.
- `message-window` — message-window backing and closely related dialogue chrome.
- `name-plate` — speaker/name plate artwork.
- `choice-button` — choice/button labels and states.
- `embedded-event-text-review` — non-system event/background/simulation artwork whose pixel statistics suggest embedded prose, signs, captions, or text cards.
- `bitmap-font` — digit/kana/font glyph resources; tracked but excluded from default image-overlay candidacy.
- `character-or-sprite` / `non-candidate-art` — normally excluded even when texture statistics are high.
- `event-or-background` / `simulation-or-event` / `unknown` — low-confidence scan population; elevated examples become `embedded-event-text-review`.

`medium` means plausible and reviewable, not proven text-bearing. `high` generally means strong naming evidence or very strong text-card-like statistics. Manual review remains mandatory before editing or assigning translation work.

## Format normalization for extraction

The future exporter should normalize every selected frame to one lossless RGBA PNG reference image. PNG is the default edit format; lossless WebP is acceptable at pack-input time, but the reindexer must verify the VP8L/lossless bitstream itself because the current pack builder validates only container shape and dimensions.

Format-specific composition rules:

- **Routes BMP**: decode the color plane using the BMP row order. For dual-plane 8bpp images, read the second alpha plane in top-down row order even when the color plane is bottom-up. Palette index zero remains transparent. Preserve raw `bfReserved1`/pixels-per-meter fields in metadata and interpret them as position/backing metadata only when the retail semantic marker is present.
- **Routes BJR**: decrypt with the exact archive-stored member casing and the retail XOR-derived key3 behavior, then decode as BMP. Never normalize member casing in the key.
- **To Heart LF2**: decode the inverted-input custom LZSS plane, interpret rows as bottom-up, apply the BGR palette, and use the header transparency byte as a palette color key unless it is `0xff`. Preserve the x/y composition offsets; the format evidence does not provide a backing-canvas size, so `backing_size` is null. One or two compressed-payload trailing bytes observed in retail character art are outside the consumed bitstream needed to decode the image; their exact writer semantics remain unresolved, so inventory records them as metadata/warnings rather than decode failures.
- **To Heart LFG**: decode as palettized 4bpp using the LEAFCODE traversal where validated. Alpha/composition semantics remain unresolved; rows carry a warning and should not be exported automatically without manual review.
- **Comic Party 1999 GRP**: combine the declared `width x height` indexed rectangle with the companion C16 palette and inverted MSK alpha plane. The v2 positional header carries x/y composition metadata. Many plaintext GRP payloads have trailing bytes after the declared rectangle. In the owner corpus every such member ends at a decimal fixed-buffer-like size (`len % 1000 == 4`, equivalently a four-byte x/y prefix plus a resource block whose length is a multiple of 1000) while companion MSK planes remain exact `width x height`. The tail is not unused zero padding: rendered at the same width it often contains coherent pixel-like continuation or residual image data. Inventory therefore classifies it only as round-capacity non-visible payload (`grp_trailing_fixed_capacity`), outside the declared overlay rectangle; it remains part of the member plaintext hash and must be preserved for original-engine experiments. Whether it is intentional overscan source data or packing-tool residue is unresolved. Any trailing pattern outside that shape is a format warning and review blocker. Missing masks do not imply palette-index-zero transparency in this engine.
- **Comic Party DCE CZ10**: decode each frame independently. Rows may be raw, zlib-compressed, horizontally inverse-differenced, or vertically inverse-differenced. Channel data is planar B,G,R,A within each row and is normalized to interleaved RGBA. Every frame becomes a distinct `frame` key. The frame-table field previously treated as unknown packs unsigned 16-bit screen composition offsets as low bits x and high bits y; compositing multi-frame bustup facial parts at those offsets realigns them exactly in the owner corpus. The format does not carry an explicit backing-canvas size, so `backing_size` remains null.

Extraction must not flatten an image onto its backing canvas. Doing so would change dimensions and make runtime position reuse impossible.

## Regenerable local workspace layout

The operator chooses a work root outside the repository, for example:

```sh
LEAF_IMAGE_WORK=/mnt/d/Devin/work/leaflegacy-images
```

Proposed layout per game:

```text
$LEAF_IMAGE_WORK/
  inventory/
    inventory.rows.jsonl          # detailed all-game local scan rows; metadata only
    inventory.summary.json        # local summary; safe to copy into evidence after pruning
  <game>/
    original/
      extraction-index.jsonl      # original key -> local PNG mapping and decode metadata
      <archive>__<member>__f000000__<keyhash>.png
    review/
      contact-sheets/             # local visual QA sheets; never committed
      review-report.json
    edits/
      README.md                   # maintainer instructions/conventions
      <maintainer-chosen PNG/WebP files>
    edit-manifest.jsonl           # maintainer review/edit decisions
    pack-input/
      index.jsonl                 # generated pack-builder input
      <copied or hardlinked accepted edit files>
    reports/
      image-qa.json
      reindex-report.json
```

Filenames are sanitized but lossy display conveniences. Identity always comes from the JSON key plus a short digest of its canonical serialization. This avoids CP932 filename portability problems, duplicate stems, case-insensitive filesystem collisions, and accidental path traversal. Japanese member names remain exact inside JSON.

The whole tree is regenerable from owner-local archives except `edits/`, `edit-manifest.jsonl`, and maintainer-authored review notes. Those files are the only portions that need backup or migration when re-extracting after a scanner fix.

## Edit manifest

Proposed row format (`leaflegacy-image-edit-manifest-v1` in a header row):

```json
{
  "id": "image:routes:7f4f8f0a",
  "key": {"archive": "GRP.PAK", "member": "sys0102.bmp", "frame": 0, "layer": ""},
  "status": "accepted",
  "replacement": "routes/sys0102-en.png",
  "replacement_sha256": "...",
  "source_decoded_sha256": "...",
  "width": 800,
  "height": 600,
  "review": {
    "category": "system-ui",
    "likelihood": "high",
    "assigned_to": "",
    "notes": "system-menu labels redrawn"
  },
  "readonly_source": {
    "position": {"x": 0, "y": 0},
    "backing_size": {"width": 800, "height": 600},
    "alpha": "alpha-plane+color-key0"
  }
}
```

Recommended statuses:

- `unreviewed` — extracted because the heuristic made it a candidate.
- `rejected` — reviewed and determined not to need replacement.
- `needs-text` — confirmed text-bearing but not yet edited/translated.
- `edit-in-progress` — replacement artwork is being prepared.
- `accepted` — replacement artwork is approved for pack emission.
- `blocked-format` — confirmed candidate blocked by unexplained trailing-data, duplicate-key, layer, or runtime-composition semantics.

The manifest is maintainer-authored state. Re-extraction must merge it by canonical key and decoded-source hash. If a source hash changes because the scanner fixed a decoder, the row becomes `needs-review` rather than silently keeping the old approval.

## Edit and review flow

1. Run the maintained inventory scan and write local detailed rows:

   ```sh
   python3 tools/leaflegacy_images.py --source-root /mnt/d/Devin/game-sources \
     inventory routes toheart-renewal comic-party-1999 comic-party-dce \
     --jobs 4 \
     --rows-out "$LEAF_IMAGE_WORK/inventory/inventory.rows.jsonl" \
     --summary-out "$LEAF_IMAGE_WORK/inventory/inventory.summary.json"
   ```

2. **Proposed** export candidate reference images:

   ```sh
   python3 tools/leaflegacy_images.py export-overlays GAME \
     --work-root "$LEAF_IMAGE_WORK/GAME" \
     --candidates-only
   ```

   The exporter writes normalized original PNGs plus `original/extraction-index.jsonl`; it does not write into the repository.

3. Generate contact sheets grouped by category/archive. Each tile must label the canonical key or a short key digest. Reviewers mark rows in `edit-manifest.jsonl` rather than renaming image files.

4. Edit confirmed images as complete frame rectangles:

   - keep the exact width and height in v1;
   - preserve transparent regions and partial alpha unless the runtime proof explicitly permits flattening;
   - do not bake in the original x/y composition offset;
   - do not trim animation or sprite-sheet whitespace;
   - redraw text in place where possible because v1 has no layout/repositioning contract;
   - prefer PNG during editing; use lossless WebP only when pack size matters.

5. Record translation/source-string notes in the manifest when the embedded text is not obvious from the image. Image text still needs normal language QA; the image pipeline does not replace the script/text QA lane.

6. **Proposed** validate and reindex accepted edits:

   ```sh
   python3 tools/leaflegacy_images.py reindex-overlays GAME \
     --work-root "$LEAF_IMAGE_WORK/GAME" \
     --out "$LEAF_IMAGE_WORK/GAME/pack-input"
   ```

   Reindexing must reject missing files, duplicate canonical keys, path traversal, lossy WebP, dimension mismatches, zero-byte files, and rows whose status is not `accepted`. It copies or hardlinks only accepted edit files into `pack-input` and writes `index.jsonl` rows shaped as `{key,file}` plus optional dimensions. The existing pack builder independently recalculates dimensions and hashes.

7. Build and validate the language pack through the existing maintained pack layer:

   ```sh
   python3 tools/translation_portable.py merge games/GAME/translation/work
   python3 tools/leaflegacy_pack.py build GAME --version VERSION \
     --images "$LEAF_IMAGE_WORK/GAME/pack-input" \
     --fonts FONT_DIR --reports QA_REPORT_DIR
   python3 tools/leaflegacy_pack.py validate games/GAME/dist/kotohako-GAME-en-VERSION.zip \
     --source-root /mnt/d/Devin/game-sources
   ```

8. Runtime visual QA must compare at least one unmodified control and one pack-applied frame for each affected composition family. Hash-only headless evidence is acceptable until a runtime image consumer exists, but the pack workflow should not be called runtime-validated before that consumer exists.

## Reinsertion semantics

Production reinsertion is runtime overlay substitution, not mutation of owner archives. The runtime should resolve the original archive/member/frame key, validate edition-sensitive source hashes, substitute the approved PNG/WebP pixels at decode or composition time, and then apply the original position/backing/alpha semantics. This preserves the no-encoder advantage described in `docs/leaf-legacy-runtime-plan.md`.

Original-archive rebuilds remain optional private QA for format research. They require format-specific encoders and preservation of non-visible payload bytes such as Comic Party 1999 round-capacity tails; they are not the production image-overlay path and must never write back to the owner-local corpus.

## Validation invariants

Inventory validation:

- zero unexpected decode errors for configured retail corpora;
- archive hashes match the owner-local editions recorded in evidence;
- row ordering and per-game `inventory_rows_sha256` are deterministic across repeated scans;
- no absolute owner-local paths appear in committed evidence;
- duplicate-key rows are counted and excluded rather than silently overlaid;
- CZ10 frame counts account for multi-frame bustups/animations.

Export/reindex validation:

- every exported reference PNG has the dimensions and decoded RGBA hash promised by inventory;
- every accepted replacement has exactly the same dimensions as the original frame in v1;
- every pack-input key canonicalizes under `leaflegacy-image-overlay-index-v1` rules;
- pack input contains no original game images, only maintainer-approved replacements;
- pack validation passes before any runtime/device test.

## Operational cautions

- Do not use OCR confidence as acceptance. The scanner is a triage heuristic; embedded prose cards can be obvious while small signs and stylized logos remain ambiguous.
- Do not edit bitmap-font strips through this pipeline unless a future font-overlay design explicitly reuses the image key contract.
- Do not treat a `.msk` companion as optional. For Comic Party 1999 it is part of the composite alpha.
- Do not treat Comic Party 1999 round-capacity tails as editable image rectangles in v1, but do not discard their evidence either; if runtime research later proves overscan use, the export contract must be extended before editing those regions.
- Do not assume transparent palette index zero outside formats where retail evidence proves that behavior.
- Do not normalize archive member casing for convenience; BJR decoding depends on it.
- Do not commit contact sheets, extracted originals, or edited working files as validation evidence.

## Near-term implementation order

1. Finish owner-corpus inventory evidence and review the category/likelihood distribution.
2. Implement `export-overlays` behind an explicit local work root, with a dry-run mode and hash verification.
3. Implement manifest merge plus `reindex-overlays`.
4. Extend the existing synthetic image-overlay pack fixture with scanner-shaped multi-frame keys, exact-dimension checks, and duplicate/rejected-manifest cases.
5. Only then implement runtime image-overlay consumption; scanner/export correctness should not be blocked on runtime compositing.
