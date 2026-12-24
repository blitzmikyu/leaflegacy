# leaflegacy extraction — cutover runbook

Status: rehearsed dry-run complete, 2026-12-23. Every step below was executed
mechanically in a scratch copy (`~/llx-extract-dryrun`, since cleaned). Nothing
here has touched the real repo, series, or `workspace/ethornell-rs-patched`.
Companion document: `docs/leaflegacy-extraction-plan.md` (the design; this is
the executable procedure).

**Do not start this runbook until every precondition in §0 holds.**

---

## 0. Preconditions — all must hold

| # | Precondition | How to verify |
|---|---|---|
| P1 | Comic C5 lane landed and serialized as a numbered patch | `patches/ethornell-rs/series.txt` tail contains the C5 patch; no agent is mid-work in `workspace/ethornell-rs-patched/crates/leaflegacy-*` |
| P2 | No other in-flight lane touches leaf crates, `runtime/leaflegacy/`, `tools/leaflegacy*`, or `tests/test_leaflegacy*` | coordinator confirmation; `git status` clean of tracked modifications in those paths |
| P3 | Fresh-series verification green at current head | fresh `28c5294` extraction + `tools/ci/apply_patch_series.py` full series == `workspace/ethornell-rs-patched` byte-identical |
| P4 | Rust test baseline recorded at series head | in patched tree: formats 33/33, vm 26/26, runtime 115/115, ffi 0/0 (or whatever the checkpoint counts are — record actuals) |
| P5 | Routes byte-exact regression baseline captured in the pre-extraction tree (capture hashes, instruction/frame counts) | evidence dir hash inventory copied aside |
| P6 | Rebase switchover lane either landed or explicitly paused | the rebase lane regenerates the whole series; running extraction mid-rebase-switchover is a two-moving-targets scenario. If the rebase lands first, re-verify this runbook's line numbers against the rebased series before executing — the mechanics are identical but patch positions shift. |
| P7 | Piaradish-style standalone repo decision confirmed with user: repo name, public/private, license (recommended MPL-2.0 per plan §2.4) | user sign-off |

**Coordination note:** the extraction is a series-tip operation. It must be the
only lane serializing into `patches/ethornell-rs/` during steps 3–6.

---

## 1. Extraction constants (measured in the dry-run, 2026-12-23)

These are the verified facts the procedure relies on. If reality has drifted
when you execute, re-measure before proceeding.

- Crate inventory: `leaflegacy-formats` (4,510 lines), `leaflegacy-vm` (6,179),
  `leaflegacy-runtime` (13,246), `leaflegacy-ffi` (1,151). 59 files total.
- Upstream coupling: exactly `ethornell_core::Result` (5 use sites) and
  `ethornell_core::EthornellError` (26 use sites; variants used: `Parse` ×127,
  `Other` ×2). Fully-qualified `ethornell_core::EthornellError::Parse` paths
  exist in runtime sources (session.rs, backlog_ui.rs, choice_ui.rs) — a naive
  `use`-line-only rewrite misses them; rewrite both forms.
- Non-crate series touchpoints of the leaf family (0088–0130): root
  `Cargo.toml` (0088/0090/0096/0127), `Cargo.lock` (0088/0089/0090/0094/0096/0127),
  `crates/ethornell-cli/Cargo.toml` (0088), `crates/ethornell-cli/src/main.rs`
  (0088/0089 only — no other patch in the series touches cli main.rs).
- The `leaf-legacy-boot` cli surface: use-block 4 lines, `LeafLegacyBoot`
  command variant 27 lines, dispatch arm 21 lines, `run_leaf_legacy_boot` fn
  125 lines — 177 lines of a 1,973-line main.rs. Its only non-leaflegacy
  dependencies are `anyhow`, `serde_json`, `std` — trivially portable.
- Non-leaf Cargo.lock touchers: exactly one — 0036 (position 36, before all
  leaf patches; ordered correctly, no surgery needed).
- Leaf byte share of the series: 1,317 KB of 5.0 MB (26%).
- `ethornell-mobile` has zero leaflegacy dependency. `tools/suite.py` imports
  zero leaf modules. `tests/language_pack_hostcheck.py` has zero leaf references.
- Python tooling: `leaflegacy*.py` in tools/ is 8,389 lines across 8 modules;
  tests 1,781 lines across 5 files. `leaflegacy_text.py` and
  `leaflegacy_pack.py` import `translation_portable` — **shared with
  bgi/artemis/suite lanes**, see step 2.4 for the resolution.
- `leaflegacy_text.py` references `workspace/disc-images/kusari/extracted/SCRIPT.PAK`
  in a game config and uses `repo_root/games/<game>` workspace layout — the
  translation production data stays in kotohako; the tooling moves and takes
  its repo-root parameterization with it (already parameterized on repo_root).
- `runtime/leaflegacy/bin/` and `bin-android/` are committed build outputs
  (ethornell cli binary, probes, libleaflegacy_ffi.so, AAR). They do not move;
  they are regenerable. `godot-host/libleaflegacy_ffi.so` (60 MB) is likewise
  a committed build artifact — decide deliberately whether the engine repo
  carries it (recommend: no, it's a build output; the host build produces it).

---

## 2. Engine repo standup (target: `leaflegacy` standalone repo)

Execute in a scratch area first; publish only after step 5 verification.

### 2.1 Tree export

```
crates/leaflegacy-{core,formats,vm,runtime,ffi}   # core is NEW, see 2.2
host/godot/          ← runtime/leaflegacy/godot-host (C# sources + project files;
                       exclude libleaflegacy_ffi.so build artifact)
android/             ← runtime/leaflegacy/android (build_android.sh, export_android.py,
                       pck.py, package_artifact.py, project/)
tools/               ← tools/leaflegacy*.py (8 modules) + translation_portable.py (see 2.4)
tests/               ← tests/test_leaflegacy{,_images,_pack,_text}.py
                       (NOT test_leaflegacy_android.py — see 2.5)
docs/                ← copies of docs/leaflegacy-*.md, leaf-legacy-*.md, comic-party-runtime-plan.md
evidence/            ← convention + sanitized structure (historical evidence stays in kotohako)
```

### 2.2 The error-shim crate (the only true code edit in the extraction)

Create `crates/leaflegacy-core` — 20 lines, verified in the dry-run:

```rust
pub type Result<T> = std::result::Result<T, EthornellError>;

#[derive(Debug, thiserror::Error)]
pub enum EthornellError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("{0}")]
    Other(String),
}
```

Then mechanical rewrite across all four crates:
- `ethornell-core = { path = "../ethornell-core" }` → `leaflegacy-core = { path = "../leaflegacy-core" }` in the three Cargo.tomls that carry it.
- `use ethornell_core::` → `use leaflegacy_core::` AND `ethornell_core::` → `leaflegacy_core::` (fully-qualified form — 11 additional sites in runtime).
- Verify: `grep -rn ethornell crates/` returns zero.

Naming decision point: the dry-run kept the type name `EthornellError` for a
zero-diff rename. A proper rename to `LeafError` touches 157 use sites and is
cosmetic — recommend doing it as a separate follow-up commit inside the engine
repo after cutover, not as part of the extraction itself.

### 2.3 Workspace Cargo.toml + dependency pinning (the dry-run's biggest finding)

**The plan's pinning concern (R3) is real and already observed.** Fresh
resolution in the standalone workspace pulls owned_ttf_parser 0.25.3 vs the
locked 0.25.1, and ab_glyph 0.2.32 **fails to compile** against it
(`field 'face' of struct 'PreParsedSubtables' is private` — ab_glyph reaches
into ttf-parser internals that 0.25.3 changed; note 0.25.1 is yanked upstream).
37 transitive packages resolved to newer versions than the upstream lock; the
upstream closure for the leaflegacy dependency set is 108 packages.

The correct mechanics, in order of preference:

1. **Seed the initial Cargo.lock from the upstream lock subset** (108-package
   closure extraction scripted in the dry-run — `tools/_llx_locktest.sh`
   pattern), let cargo fill in only the leaflegacy member entries, commit the
   result. This reproduces the exact dependency versions of the series tree.
2. Pin exact versions in `[workspace.dependencies]` for direct deps AND add
   the transitive breakers explicitly (`owned-ttf-parser = "=0.25.1"`) —
   cargo update --precise as needed. This is the fallback if seeding proves
   fragile.
3. **The byte-exact regression gate is the real proof** (step 5.3). Lockfile
   identity is the means, not the end.

Dry-run evidence: with owned_ttf_parser pinned to 0.25.1, `cargo check
--workspace` finished green in 7.25s warm and `cargo test` reproduced the
exact baseline counts (33/26/115/0).

### 2.4 translation_portable.py — the shared-module wrinkle (new finding)

`translation_portable.py` is imported by leaflegacy_text/leaflegacy_pack AND
by bgi_translation_batch/bgilegacy_translation/openbgi_translation/suite.py
(which stay in kotohako). Options:

- **(a) Copy it into the engine repo** and leave the kotohako copy in place —
  accepted duplication, 16 KB, with a header note in both copies pointing at
  the other. Drift risk is low (the module is stable; last modified Dec 4).
  **Recommended** — the alternative is a cross-repo python dependency, which
  is exactly the coupling extraction exists to remove.
- (b) Extract it to a shared python package — rejected: premature for one
  16 KB module.

### 2.5 leaflegacy-cli crate (the boot harness relocation)

Create `crates/leaflegacy-cli` with a thin main.rs that reproduces the
`leaf-legacy-boot` command exactly as excised from ethornell-cli (the 177
lines port verbatim — deps: anyhow, serde_json, clap, leaflegacy-vm). Binary
name recommendation: `leaflegacy-boot`. The evidence harness scripts
(`run-evidence.sh` in godot-host, probe drivers) change their invocation from
`ethornell leaf-legacy-boot` to the new binary — one line each.

### 2.6 test_leaflegacy_android.py — stays split (corrected from plan)

This test exercises `runtime/leaflegacy/android/pck.py` and
`package_artifact.py` — the packaging lane shape. Since the android/ lane
moves to the engine repo, the test moves with it BUT the plan's table
(§4.3) said it stays in kotohako. **Correction: it moves** — it tests
engine-side tooling (`runtime/leaflegacy/android/*.py`), not the launcher
consume contract. What genuinely stays in kotohako: `test_ci_packaging.py`
and the package_android consume-path tests.

---

## 3. The series surgery (kotohako side)

### 3.1 The architecture decision — verified in dry-run

**Keep the leaf patches 0088–0130 in the series exactly as they are. Add one
tip patch `0132-remove-leaflegacy-crates` (or next number) that removes the
leaf content.** Do NOT rewrite history, do NOT split the series into
families, do NOT carve leaf content out of existing patches.

Rationale, now evidence-backed:

- The series is an ordered diff chain. Rewriting 0088–0130 to omit leaf
  content means regenerating every hunk and re-verifying the entire chain —
  cost multiplies, and the frozen archaeological record is destroyed.
- The leaf patches apply cleanly in order today (verified: 131/131 apply
  clean to fresh 28c5294, byte-identical reproduction). They will continue
  to apply cleanly — they are additive crate content with minimal glue.
- The deletion patch at the tip is verified mechanics: the dry-run diff of
  series-head vs post-extraction is exactly 63 file headers (59 leaf crate
  files + Cargo.lock + root Cargo.toml + cli Cargo.toml + cli main.rs),
  992 KB.
- Post-deletion, the upstream workspace compiles green: verified in dry-run
  (`cargo check -p ethornell-cli` AND `cargo check --workspace` both
  Finished, pre-existing warnings only).
- Future series patches simply never touch leaf crates again — zero context
  collision by construction. The Cargo.lock chain continues normally
  (subsequent dependency patches apply to the post-deletion lock text in
  series order, exactly as they do today).

### 3.2 Authoring the deletion patch

1. Fresh 28c5294 extraction + apply series 0001–0131 (house standard).
2. In the applied tree: delete `crates/leaflegacy-*` (4 trees), remove the
   four member lines from root Cargo.toml, remove the `leaflegacy-vm` dep
   edge from cli Cargo.toml, excise the four leaf pieces from cli main.rs
   (use block, command variant, dispatch arm, function — exact spans in §1).
3. Regenerate Cargo.lock: `cargo update --workspace` is NOT correct — instead
   delete the leaf entries and run `cargo check` once, letting cargo prune.
   Dry-run evidence: the regenerated lock loses leaf-unique packages
   (arbitrary/derive_arbitrary etc.) as pure removals.
4. Verify compile: `cargo check --workspace` green with the documented ALSA
   prefix env (`PKG_CONFIG_PATH=/tmp/alsaprefix/root/usr/lib/x86_64-linux-gnu/pkgconfig
   PKG_CONFIG_ALLOW_SYSTEM_LIBS=1`; re-run `tools/rebase/setup-host-build.sh`
   if the prefix is gone).
5. Serialize with `git diff` against the pre-deletion tree state; header per
   house rules — this is **Tier 2 patch-family artifact handling** (build
   provenance migration, zero runtime behavior change). Include in the
   header: the engine repo URL/pin, the verification evidence, and the
   rollback note.
6. Add to series.txt. Full-series verification: fresh extraction +
   0001–0132 applies clean; the resulting tree byte-differs from
   `workspace/ethornell-rs-patched` ONLY by the absence of the leaf crates
   and the glue edits — then advance the workspace tree to match (apply
   the same patch there).

### 3.3 The workspace tree transition

`workspace/ethornell-rs-patched` loses the leaf crates permanently. Any lane
script that references `crates/leaflegacy-*` paths in the patched tree must
be updated — inventory at execution time with
`grep -rn 'crates/leaflegacy\|leaflegacy-ffi\|leaflegacy-vm' tools/ runtime/ .github/ --include='*.py' --include='*.sh' --include='*.yml'`.

Known instances from the dry-run audit:
- `runtime/leaflegacy/android/build_android.sh` line 29/50/62: `ETHORNELL_PATCHED`
  env contract — becomes `LEAFLEGACY_TREE` pointing at the engine checkout.
  The check `[[ -f $PATCHED/crates/leaflegacy-ffi/src/lib.rs ]]` and the
  `cargo ndk` invocation `(cd "$PATCHED" && cargo ndk ...)` both repoint.
- `.github/workflows/engine-leaflegacy.yml` moves to the engine repo
  wholesale (see §4).

---

## 4. Build pipeline rewiring

### 4.1 engine-leaflegacy.yml moves to the engine repo

The workflow is self-contained except for: the series-application step
(delete — the repo IS the source), the manifest `--patch-dir
patches/ethornell-rs` input (replace with the self-pin: input-path the repo
root, no patch-dir — same shape inversion as the plan §4.2 describes), and
`tools/ci/write_engine_manifest.py` + `apply_patch_series.py` dependencies
(copy the needed CI scripts into the engine repo or inline the manifest
write — note `write_engine_manifest.py` may need a no-patch-dir mode; check
its interface at execution time).

Note the verified cloud-workflow fact: **mobile-builds.yml does not include
leaflegacy in its dependency graph today** — the cloud AAR lane is
effectively local-only already. The extraction loses nothing cloud-side.

### 4.2 package_android.py consume path — unchanged by design

`tools/ci/package_android.py` consumes `artifact/leaflegacy/` (AAR +
leaflegacy-producer-SHA256SUMS + licenses) with zero knowledge of provenance.
`verify_engine_artifact` binds input hashes — the `--input-path` arguments
change to the engine repo checkout paths. That is the entire consume-side
diff.

### 4.3 Local warm-tree workflow

Today's local flow: `ETHORNELL_PATCHED=workspace/ethornell-rs-patched
runtime/leaflegacy/android/build_android.sh`. Post-extraction:
`LEAFLEGACY_TREE=<engine checkout> <engine>/android/build_android.sh`.
Update AGENTS.md mobile-runtime section accordingly at cutover.

---

## 5. Verification gates — in order, all must pass

| Gate | Pass criterion | Where |
|---|---|---|
| 5.1 cargo tests, engine repo | exact baseline counts (33/26/115/0 or checkpoint actuals) | engine repo, standalone workspace |
| 5.2 cargo check, kotohako post-deletion tree | `--workspace` green | scratch series tree |
| 5.3 **Routes byte-exact regression** | identical capture hashes, instruction/frame counts vs P5 baseline — run through the relocated harness in the engine repo | engine repo |
| 5.4 Kusari boot regression | identical instruction/frame/stop counts | engine repo |
| 5.5 fresh-series verification | 0001–0132 applies clean to fresh 28c5294; tree == workspace patched tree byte-identical | kotohako scratch |
| 5.6 python suite, engine repo | leaf tests green (test counts baseline) | engine repo |
| 5.7 python suite, kotohako | 217/217 (or checkpoint count) minus moved leaf tests; consume-contract tests unchanged green | kotohako |
| 5.8 AAR build reproduces | build_android.sh against engine checkout produces a structurally valid AAR; producer SHA256SUMS verifies; per-ABI .so files present. Do not gate on byte-identical AAR (timestamps) — gate on structure + the .so contents. | engine repo / local warm tree |
| 5.9 javac compile check of launcher integration (patches 0117/0118/0119 surface) | unchanged — they never touched leaf crates | kotohako (house-standard quick check) |

---

## 6. Commit structure and order of operations

1. **Engine repo** (in scratch until gate 5.3 passes):
   - commit 1: crate trees + leaflegacy-core shim + workspace + seeded lock — "initial extraction from ethornell-rs series 0088–0131" with the frozen-series pointer in README.
   - commit 2: host/godot + android lane + tools + tests + docs copies.
   - commit 3: leaflegacy-cli crate + harness invocation updates.
   - commit 4: CI workflow (moved + reshaped).
   - Gates 5.1/5.3/5.4/5.6 run here. Only then publish.
2. **Kotohako**, single commit series `[skip ci]`:
   - the deletion patch + series.txt entry,
   - build_android.sh repoint OR removal (decide: the script moves to the
     engine repo; kotohako keeps nothing or a thin wrapper note),
   - tools/leaflegacy*.py + tests removal (mirroring the piaradish removal
     commit shape — see ae12a79),
   - AGENTS.md + TODO.md updates,
   - runtime/leaflegacy evidence archive stays frozen in place.
3. Verification gates 5.2/5.5/5.7–5.9.
4. First post-extraction engine work: the next comic lane (D4/C6) in the new
   repo — the extraction validates itself by hosting real work immediately.

---

## 7. Rollback plan

Rollback is non-destructive by construction and costs minutes:

1. Remove the deletion patch from series.txt + delete the file.
2. Restore leaf crate trees to `workspace/ethornell-rs-patched` — they are
   byte-present in the frozen patches 0088–0130; simplest correct restore is
   a fresh series application of 0001–0131 (house-standard, ~minutes).
3. Restore tools/tests: `git checkout` the removal commit's parent for those
   paths (they're committed history, never lost).
4. The engine repo's existence never endangers kotohako — worst case it
   becomes a frozen experiment.

Rollback drill is step 6.0 of the execution: rehearse it in scratch before
committing the real deletion patch.

---

## 8. Known friction points (all discovered in the dry-run, with evidence)

1. **owned_ttf_parser 0.25.3 breaks ab_glyph 0.2.32 compilation** — fresh
   resolution picks it; 0.25.1 is yanked-but-required. Mitigation: lockfile
   seeding per §2.3. Evidence: E0616 private-field errors in ab_glyph/ttfp.rs
   lines 160/177.
2. **Fully-qualified `ethornell_core::` paths hide in runtime sources** —
   11 sites beyond the use-lines. A use-line-only rewrite leaves the tree
   broken. Mitigation: rewrite both forms, verify zero grep hits.
3. **ALSA pkg-config dependency** — the ethornell workspace check requires
   the documented /tmp/alsaprefix env even though leaf crates themselves are
   audio-free; the host-side verification inherits it. The engine repo does
   NOT have this dependency (pure leaf workspace compiles without it).
4. **DrvFs copies of the vendor tree corrupt file modes/line endings** —
   `cp -a` of `workspace/vendor/ethornell-rs` produced a tree where patch
   0001 fails (mode 100755 drift + context mismatch). Correct extraction is
   `git archive <pin> | tar -x` from the vendor repo, using the local git
   2.49 build. This applies to the real cutover's fresh-series verification.
5. **rustup/cargo not on the default ssh-interop PATH in WSL** — export
   PATH="$HOME/.cargo/bin:$PATH" in every verification script.
6. **committed build artifacts inside source dirs** —
   `runtime/leaflegacy/bin*/`, `godot-host/libleaflegacy_ffi.so`. Decide
   deliberately; recommendation: engine repo gitignores them, fresh builds
   regenerate. The kotohako-side historical copies stay frozen as evidence.
7. **test_leaflegacy_android.py uses importlib path loading keyed on
   `runtime/leaflegacy/android/`** — moves to the engine repo with the path
   constants updated (they're `Path(__file__).parents[1]`-relative, so the
   move is nearly mechanical).
8. **P6 rebase interplay** — if the upstream rebase switchover lands first,
   the series positions/patch numbers in this runbook shift but the mechanics
   are invariant (the deletion patch is always a tip operation). Re-verify §1
   constants against the rebased series before executing.
