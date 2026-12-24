# leaflegacy extraction boundary — standalone-repo design

Status: design only, 2026-12-23. No implementation, no tree contact, read-only
analysis of the current patch series, workspace tree, build scripts, and CI.
Local-only document.

Scope: design the split of leaflegacy out of the ethornell-rs patch series into
a standalone engine project following the diesel/nscripter/kirikiri
embedded-engine pattern, the way piaradish is being extracted in parallel.

---

## 0. Verdict summary

| Question | Answer |
|---|---|
| Is extraction feasible? | **Yes — cleaner than it looks.** The leaf crates have a shockingly small coupling surface: they import exactly two symbols from ethornell-core (`Result`, `EthornellError::Parse`) and nothing else from upstream. `ethornell-mobile` has zero leaflegacy dependency. The only genuine upstream-coupled file is `ethornell-cli/src/main.rs` (the `leaf-legacy-boot` validation command). |
| Should we extract? | **Yes, but not yet.** The architecture is right, the timing is wrong. Comic Party lanes C5/D3+ are mid-flight and every lane serializes into the same crates. Extracting now forces either a lane freeze or a double-patching tax on the most active development surface in the project. |
| Go/no-go | **Conditional GO — after the Comic Party lanes reach a serialization checkpoint** (est. 1–2 weeks of lane flow, see §6). The design is implementable the day lanes settle; doing it mid-flight re-creates the comic99/comicdce fuzz-collision problem at 10× scale. |
| Honest cost | **3–5 focused agent-days** spread over ~1 week wall: ~1 day inventory/split design execution, 1–2 days series surgery + validation, 1 day build-pipeline rewiring, 0.5–1 day regression proof. This is surgery on a working system with a byte-exact regression gate that makes mistakes loud — the risk is bounded but real. |
| Meaningful history extraction? | **No — fresh-start is the honest answer.** The crate content exists only as diffs-on-diffs; reconstructing authorship-meaningful history would require replaying 29 patches against moving upstream context and produces a synthetic narrative anyway. Freeze the patch series as historical reference; the new repo's first commit is the current byte-exact tree state. |

---

## 1. The crate/FFI boundary — what is actually inside

### 1.1 Crate inventory (in `workspace/ethornell-rs-patched/crates/`)

| Crate | Contents | Size | Nature |
|---|---|---|---|
| `leaflegacy-formats` | Archive/format parsers: ar10, bmp, cz10, escript (Routes SDT), escript_kusari, eve (comic99), kcap, lac, lgf, mes, pak1, sdt, spt | ~120 KB src | **Pure engine** — zero host contact |
| `leaflegacy-vm` | Script VMs: headless SDT driver, mesvm (comic99), sptvm (comicdce), expression eval, markup, overlay resolution, pack mounting, software render | ~200 KB src | **Pure engine** — the headless proof harness lives here |
| `leaflegacy-runtime` | Session engine: boot, assets, audio semantics, backlog, choice/message/system UI, frame pacing, resources, savestate, scene compositing, the 141 KB `session.rs` core, font shaping; plus 11 probe binaries (visual-proof, skip/save/char/transition/fb/audio/comic probes) | ~470 KB src | **Pure engine** — the interactive runtime core |
| `leaflegacy-ffi` | C ABI surface (`ll_session_create`, frame pumps, audio drain, save/backlog exports), `ffi-driver` + `bench-composite` binaries | ~40 KB src | **Boundary artifact** — engine-owned, host-consumed |

### 1.2 Coupling surface measured (not guessed)

The entire upstream dependency of all four crates:

```
ethornell_core::Result            (5 use sites)
ethornell_core::EthornellError::Parse   (11 use sites)
```

That is the complete list. `GameRoot`, `ResourcePath`, `Encoding`,
`NativeBlendPath`, `composite_native_rgba`, clock, tracing — none of it is
used by the leaf crates. `ethornell-core` is a 7.4 KB lib.rs plus a 1 KB
clock.rs; the leaflegacy need is a 20-line error type.

**Dependency direction check:**
- `ethornell-mobile` (the Android JNI crate): **zero leaflegacy dependency** —
  confirmed by grep over Cargo.toml and src. The Android app consumes
  leaflegacy exclusively through the separate Godot AAR artifact path, never
  through the Rust JNI layer. This is the cleanest possible integration shape.
- `ethornell-cli` (the `ethornell` host binary): depends on `leaflegacy-vm`
  for the `leaf-legacy-boot` validation command — the headless host-side
  proof harness (~150 lines in main.rs). This is the **only launcher-side
  entanglement in the Rust layer**, and it is validation tooling, not
  launcher runtime.
- Workspace glue: root `Cargo.toml` members list, `Cargo.lock`, workspace
  dependency inheritance (`serde`, `image`, `ab_glyph`, `zip`, etc.).

### 1.3 Host-integration material outside the crates

| Artifact | Location | Nature |
|---|---|---|
| Godot host shell (C#) | `runtime/leaflegacy/godot-host/` — Main.cs (25 KB), GamepadInput, AudioSink, GamepadSelftest, project files | **Engine-owned host** — the reference consumer of the FFI boundary. Not launcher-coupled: it is leaflegacy's own platform shell. |
| Android packaging lane | `runtime/leaflegacy/android/` — build_android.sh, export_android.py, pck.py, package_artifact.py, project/ export presets | **Engine-owned build system** — produces `kotohako-leaflegacy.aar`. Mirrors the leafavg lane exactly. |
| Launcher integration (Java) | patches 0117/0118/0119 inside ethornell-rs series — LeaflegacyActivity, detection, dispatch, gradle wiring | **Launcher-owned** — stays in the ethornell-rs series. Already correctly separated: zero Rust content, consumes only the AAR + `--main-pack` contract. |
| Translation/pack tooling | `tools/leaflegacy*.py` (11 tools), `tests/test_leaflegacy*.py` (5+1 test files) | **Split ownership** — extraction tools are corpus-authoring-side, pack build is engine-format-side, all are engine-conceptual. Belong with the engine repo. |
| Evidence convention | `runtime/leaflegacy/evidence/*` (39 evidence dirs) | Engine-owned validation record. The evidence convention (hash/log/screenshot proofs, no game bytes) is already house-standard. |

### 1.4 Engine-pure vs launcher-coupled verdict

```
ENGINE-PURE (moves out):          LAUNCHER-COUPLED (stays):
  leaflegacy-formats                ethornell-cli leaf-legacy-boot glue (validation only)
  leaflegacy-vm                     patches 0117/0118/0119 (Java/gradle integration)
  leaflegacy-runtime                package_android.py leaflegacy artifact consumption
  leaflegacy-ffi                    (nothing else — nothing else exists)
  godot-host C#
  android packaging lane
  python extraction/pack tooling + tests
```

The design conclusion: **leaflegacy is already architecturally an embedded
engine wearing patch-series clothing.** The integration surface the launcher
actually consumes is: (a) one AAR artifact with a producer SHA256SUMS, (b) the
`--main-pack` + save-dir FFI contract, (c) per-ABI `.so` files inside the AAR.
Everything else is internal.

---

## 2. The extraction shape

### 2.1 The standalone repo: `leaflegacy` (working name — e.g. `kotohako-leaflegacy` or follow piaradish naming once that lane lands)

```
leaflegacy/
├── crates/
│   ├── leaflegacy-formats/     # as-is
│   ├── leaflegacy-vm/          # as-is
│   ├── leaflegacy-runtime/     # as-is, including probe binaries
│   └── leaflegacy-ffi/         # as-is — cdylib + rlib, the host boundary
├── host/
│   └── godot/                  # the C# shell, from runtime/leaflegacy/godot-host
├── android/                    # build_android.sh, export_android.py, pck.py,
│                               # package_artifact.py, project/ — the AAR lane
├── tools/                      # python extraction/pack/probe tooling
│   ├── leaflegacy.py, leaflegacy_escript.py, leaflegacy_kusari_escript.py,
│   ├── leaflegacy_lac.py, leaflegacy_images.py, leaflegacy_text.py,
│   ├── leaflegacy_pack.py, leaflegacy_tagprobe*.ps1/py, retailprobe/cadenceprobe
├── tests/                      # rust unit tests in-crate (unchanged) + python test suite
├── evidence/                   # evidence convention + sanitized proof records
├── docs/                       # format-analysis excerpts, runtime plan,
│                               # kusari/comicdce/comic99 support docs, reversing notes
├── validation/                 # regression harness scripts — the Routes byte-exact
│                               # gate, Kusari boot regression, corpus sweeps
├── .github/workflows/          # own CI: rust tests, host build, android AAR build
├── Cargo.toml                  # own workspace, own [workspace.dependencies]
└── README.md + LICENSE decision (see 2.4)
```

### 2.2 What it builds and publishes

| Artifact | Producer | Consumer |
|---|---|---|
| `kotohako-leaflegacy.aar` (+ `-release.aar`) per variant, with `leaflegacy-producer-SHA256SUMS` | `android/build_android.sh` — cargo-ndk cross-build + Godot mono export repack | kotohako ethornell-rs packaging lane (unchanged consumption path) |
| Host validation binaries: `leaflegacy-visual-proof`, `ffi-driver`, probe family, `libleaflegacy_ffi.so` (linux host) | `cargo build` in the repo | The regression gates — evidence harnesses |
| Artifact manifest (same `write_engine_manifest.py` shape) | repo CI | kotohako `verify_engine_artifact.py` — provenance-complete contract unchanged |
| Versioned release tags: `leaflegacy-v<N>` with AAR + SHA256SUMS + manifest | repo releases | kotohako pins a version, exactly how it pins ONScripter-Yuri/FFmpeg upstreams |

The versioning model: **artifact-versioned consume**, matching the diesel/
nscripter pattern — kotohako's `package_android.py` already treats leaflegacy
as an external artifact directory; nothing in the consume step cares whether
the bytes came from a patch-series build or a standalone repo build, as long
as the manifest provenance fields are complete. That is the seam we exploit:
the extraction is invisible to the packaging lane by design.

### 2.3 History handling — honest assessment

The crate content exists only inside 29 patch diffs applied to moving upstream
context. Options:

1. **Replay extraction** — apply 0088..0128 in order to a scratch upstream
   tree, extract the leaflegacy-crate subtree after each patch, commit each
   state into the new repo. Produces 29 synthetic commits.
   - Cost: high (series surgery tooling, per-patch Cargo.lock resolution
     because the standalone workspace differs from the upstream workspace —
     the diffs won't apply as-is to a standalone tree).
   - Value: low. The commit narrative would be false precision: each "commit"
     is a lane boundary, not authored development. The actual development
     happened across dozens of unrecorded iterations inside lanes. The patch
     series already IS the historical record, and it stays frozen in kotohako.
2. **Fresh-start (recommended)** — first commit is the byte-exact current
   tree state with a README pointing at `patches/ethornell-rs/` 0088–0128 in
   kotohako as the frozen historical reference, plus the evidence dirs and
   per-patch README sections that narrate the actual development. The
   evidence chain is the real history; the diffs are just its serialization.

**Decision: fresh-start.** The series stays in kotohako forever as the
archaeological record (it must anyway — see §3 rollback).

### 2.4 Licensing

The crates are original kotohako-authored work reversed from GPL reference
behavior with no copied code (per every patch header). ethornell-rs upstream
is MPL-2.0; the leaf crates inherited the workspace license header by habit,
not necessity. Since the crates no longer live in the MPL upstream tree, the
standalone repo is free to choose. Options: keep MPL-2.0 (consistent with
family, no friction) — recommended, zero analysis needed. The GPL-licensing
question that actually matters (FFmpeg/media payload, ONScripter) does not
touch leaflegacy: no GPL/LGPL payload linked — the Godot mono runtime is MIT.

---

## 3. The series transformation

### 3.1 Patch classification — the full inventory

Measured over the actual series (script-inventoried, not estimated):

**Engine-internal patches (move out — leaflegacy-crate-only content):**

| Patch | Files | leaf-crate files | other |
|---|---|---|---|
| 0088 routes-headless-vm | 14 | 10 | Cargo.lock/toml, ethornell-cli |
| 0089 pack-render-proof | 9 | 7 | Cargo.lock, ethornell-cli |
| 0090 visual-proof-runtime | 16 | 14 | Cargo.lock/toml |
| 0094 retail-bitmap-fonts | 5 | 4 | Cargo.lock |
| 0095 interactive-message-engine | 6 | 6 | — |
| 0096 session-ffi-host-boundary | 9 | 7 | Cargo.lock/toml |
| 0097 choice-selection | 11 | 11 | — |
| 0098 ruby-text | 3 | 3 | — |
| 0101 markup-speed-color | 2 | 2 | — |
| 0106 retail-cadence-calibration | 6 | 6 | — |
| 0107 cooperative-frame-pacing | 3 | 3 | — |
| 0108 background-transition-interpolation | 3 | 3 | — |
| 0109 audio-engine-semantics | 7 | 7 | — |
| 0110 character-sprite-composition | 4 | 4 | — |
| 0111 screen-color-fades | 3 | 3 | — |
| 0112 skip-mode-input | 5 | 5 | — |
| 0114 backlog-save-system-state | 17 | 17 | — |
| 0116 ffi-save-directory | 3 | 3 | — |
| 0122 kusari-opcode-profile | 3 | 3 | — |
| 0124 overlay-wordwrap | 2 | 2 | — |
| 0126 kusari-execution-support | 11 | 11 | — |
| 0127 comicdce-spt-execution | 10 | 8 | Cargo.lock/toml |
| 0128 comic99-mes-execution | 7 | 7 | — |

**Launcher-integration patches (stay in ethornell-rs series):**

| Patch | Content | Shape after extraction |
|---|---|---|
| 0074 android-leaf-release-artifact-selection | leafMode debug/release selection | stays as-is |
| 0075 android-leaf-gamepad-input-compat | leafavg LeafActivity shim | **NOT leaflegacy — this is leafavg (WA2)**. Misleading grep hit; untouched by extraction |
| 0117 android-leaflegacy-launcher-integration | LeaflegacyActivity, detection, dispatch, SaveTransfer | stays as-is — already pure Java/manifest |
| 0118 android-leaflegacy-gamepad-input-compat | gamepad shim | stays as-is |
| 0119 android-leaflegacy-gradle-dependency | AAR dependency wiring | stays as-is — already the consume-step shape |
| 0050 leafavg-godot-runtime | leafavg host | unrelated engine, untouched |

Key insight: **the Android integration patches (0117/0118/0119) need zero
reshaping.** They already consume leaflegacy as an artifact — the AAR in
`app/libs`, the producer SHA256SUMS, the manifest. They were designed to the
embedded-engine contract from day one. The extraction changes nothing they
touch. This is the strongest evidence that the architecture was already
right and the extraction is a build-provenance change, not a re-integration.

### 3.2 The interleaving problem — the risky part

The problem is real but narrow. Only four engine patches touch non-crate
files, and the non-crate content is exactly three things:

1. **`Cargo.toml` / `Cargo.lock` workspace glue** (0088/0089/0090/0094/0096/0127).
   After extraction this content is meaningless in the ethornell-rs series —
   the members list shrinks by four crates and the lockfile loses the leaf
   subgraph. Handling: the series-side patches become a single new patch
   `0NNN-remove-leaflegacy-crates` that (a) deletes the four crate trees,
   (b) drops them from members, (c) regenerates the lockfile hunk, (d) drops
   the ethornell-cli `leaflegacy-vm` dep + `leaf-legacy-boot` command.
   The engine repo handles its own workspace glue natively.

2. **`ethornell-cli` leaf-legacy-boot command** (0088/0089, ~150 lines of
   main.rs + the dep). This is the one genuine loss: the host-side headless
   proof currently runs as `ethornell leaf-legacy-boot` out of the
   ethornell-cli binary. Resolution options:
   - **(a) Move the command into the engine repo as its own thin CLI crate**
     (`leaflegacy-cli` bin target wrapping leaflegacy-vm). The boot harness is
     pure leaflegacy API consumption — the cli glue is trivially portable.
     The evidence scripts (`run-evidence.sh`, the visual-proof harnesses)
     change their invocation from `ethornell leaf-legacy-boot` to
     `leaflegacy-boot` or `cargo run -p leaflegacy-cli`. **Recommended** —
     the harness is validation tooling for the engine, it belongs with it.
   - (b) Keep a vestigial copy in ethornell-cli — rejected: double
     maintenance of a validation surface, exactly the rot the extraction
     exists to prevent.

3. **`crates/ethornell-cli/Cargo.toml` dep edge** — trivial, removed in the
   same series patch.

What does **not** interleave (verified): no leaf patch touches
`ethornell-mobile`, `platform/android` java (except the pure-integration
0117/0118/0119), `ethornell-vm/script/render/audio` upstream crates, or any
BGI/kirikiri/nscripter content. The comic99/comicdce lib.rs registration
fuzz-collision noted in the C4/D2 lane reports is internal to leaf crates —
it moves into the engine repo wholesale and disappears as a series-level
problem.

### 3.3 The mechanical transformation sequence

1. Freeze series at a lane checkpoint (§6).
2. Export the four crate trees byte-exact from `workspace/ethornell-rs-patched`
   → new repo initial commit. Export godot-host, android lane, python tools,
   tests, sanitized evidence structure.
3. Author ONE new ethornell-rs series patch (`0129-remove-leaflegacy-crates`
   or similar) that removes the crates, workspace glue, and the cli command —
   verified: fresh series application 0001–0129 + the deletion patch produces
   a tree with zero leaflegacy Rust content, `cargo check` green on the
   upstream workspace (compile proof: nothing upstream references the crates).
4. Simultaneously the engine repo stands up: own workspace Cargo.toml with
   the needed subset of workspace deps (serde/serde_json/byteorder/
   encoding_rs/ab_glyph/image/anyhow/clap/sha2/zip/flate2 — measured from the
   four Cargo.tomls, no wgpu/winit/kira needed — leaflegacy has no GPU/audio
   backend deps of its own), error type inlined replacing the two
   ethornell-core symbols (a 20-line `error.rs` — the only true code edit in
   the entire extraction).
5. Repoint `runtime/leaflegacy/android/build_android.sh` in kotohako: the
   `ETHORNELL_PATCHED` env contract changes to `LEAFLEGACY_TREE` pointing at
   the engine checkout. The workflow `engine-leaflegacy.yml` moves to the
   engine repo; kotohako's packaging lane gains a leaflegacy-artifact fetch
   step pinned to a release version (or for local builds, a local path —
   same as today's warm-tree workflow).

---

## 4. Build pipeline redesign

### 4.1 Current flow

```
kotohako CI: clone upstream ethornell-rs → apply full series (incl. 23 leaf patches)
  → build_android.sh reads crates from the patched tree → kotohako-leaflegacy.aar
  → manifest binds provenance to patches/ethornell-rs + runtime/leaflegacy inputs
```

### 4.2 Target flow

```
leaflegacy repo CI:  cargo test (rust unit gates)
                   → host validation build (visual-proof, ffi-driver, probes)
                   → android AAR build (own engine-leaflegacy workflow)
                   → publish versioned artifact + manifest + SHA256SUMS
                        (provenance inputs: leaflegacy repo tree — self-contained)

kotohako CI (unchanged shape): package_android.py consumes artifact/leaflegacy
  → verify_engine_artifact binds input hashes — now to the engine repo
    checkout/release instead of patch-series paths
  → patches 0117/0118/0119 integration unchanged
```

The `write_engine_manifest.py` input paths change from
`runtime/leaflegacy/android`, `runtime/leaflegacy/godot-host`,
`patches/ethornell-rs` to the engine repo equivalents. The manifest format
itself is unchanged — `verify_engine_artifact` needs no format surgery, only
the provenance path inputs differ. This is the same shape nscripter uses
today (`--patch-dir patches/nscripter-yuri` + `--upstream` pins); leaflegacy
inverts it — it IS the upstream, so no patch-dir at all, just a self-pin.

### 4.3 Validation gate placement

| Gate | Moves where | Why |
|---|---|---|
| Rust unit tests (106 runtime / 26 vm / 27 formats) | engine repo CI + local | pure engine |
| **Routes byte-exact regression** (15,124 instructions, 69/69 stop frames, 33/33 capture hashes) | engine repo — the evidence harness moves with the engine | engine behavioral gate; must run on every engine change |
| Kusari boot regression (126 instructions/2,948 frames/65 stops) | engine repo | same |
| Corpus sweeps (913/914 comic99 entries, 1,257/1,257 DCE scripts) | engine repo | same |
| Python suite (leaflegacy tests) | engine repo (tests move with tools) | extraction/pack tooling correctness |
| Launcher integration tests (`test_leaflegacy_android.py` packaging shape, `test_ci_packaging.py`) | **stays in kotohako** | tests the consume contract, not the engine |
| Host javac compile of LeaflegacyActivity etc. | **stays in kotohako** | launcher-side |
| Device boot smoke / VM0 validation | stays in kotohako device lanes | end-to-end consume proof |

The split rule: **behavioral gates move, contract gates stay.** The byte-exact
regression chain is the critical one — it must run inside the engine repo's
own validation on every lane, exactly as it does today inside the patch lanes.
The evidence convention (`evidence/<lane>-<NNNN>/` with hashes/logs/structured
proofs, no game bytes) moves to the engine repo unchanged.

### 4.4 The host-side boot harness wrinkle

Today the Routes regression gate runs through `ethornell leaf-legacy-boot`
(the ethornell-cli command) AND through `leaflegacy-visual-proof` /
`ffi-driver` (crate-native binaries). Post-extraction the cli command becomes
`leaflegacy-cli`'s binary in the engine repo. The `run-evidence.sh` and
probe harness scripts in `runtime/leaflegacy/` move with it and get a
one-line invocation edit each. This is the only evidence-harness churn and
it is mechanical.

---

## 5. Risk register

| # | Risk | Likelihood | Impact | Mitigation |
|---|---|---|---|---|
| R1 | **Series surgery corrupts the byte-exact chain** — the deletion patch or reshaped workspace glue breaks reproducibility of `workspace/ethornell-rs-patched` | Medium | High | The regression proof IS the mitigation: fresh series application + byte-compare against the patched tree is house-standard. The deletion patch is verified the same way. Rollback: the series is frozen pre-extraction; worst case is deleting the new patch and reverting series.txt. |
| R2 | **Comic lanes land mid-extraction** — C5/D3+ produce new leaf patches against the old series shape while surgery is in flight | High if mistimed | High | Sequencing (§6) — extract only at a lane checkpoint. The lanes are agent-driven; the coordinator controls timing absolutely. |
| R3 | **Regression gate drift** — the Routes byte-exact chain subtly changes behavior because the error-type inlining or workspace-dep pinning alters a dependency version | Low | Medium | Pin every workspace dep to the exact versions in the current Cargo.lock. The byte-exact gate catches any drift instantly — it is the loudest possible alarm. |
| R4 | **Artifact provenance break** — package_android.py's verify step rejects the new manifest shape, blocking full-suite local builds further (they are already artifact-starved per the 0117 README) | Medium | Low | The full-suite local build is already blocked on diesel/nscripter/npa warm trees; leaflegacy extraction does not regress a working state because there isn't one. Manifest shape is unchanged; dry-run verification before committing. |
| R5 | **Piaradish extraction pattern mismatch** — the parallel piaradish lane establishes conventions (repo layout, naming, CI shape) that leaflegacy then diverges from, creating two different "embedded engine" shapes | Medium | Low | Coordinate: read the piaradish extraction result before finalizing layout. The piaradish lane is extracting the *simpler* case (python tooling, no patch-series entanglement); leaflegacy is the harder one. Converge on piaradish's conventions where they exist. |
| R6 | **Godot/mono toolchain drift in the engine repo CI** — the AAR build depends on pinned Godot 4.5.1 mono + .NET 9 + NDK 28.1; moving the workflow means re-establishing those pins | Low | Low | The workflow YAML moves verbatim with sha pins already embedded. Zero redesign. |
| R7 | **Evidence continuity loss** — evidence dirs reference `runtime/leaflegacy/evidence/` paths in hundreds of TODO.md entries and docs | Low | Low (cosmetic) | Keep the kotohako-side evidence archive in place as the frozen historical record; new evidence lands in the engine repo. Paths in historical docs stay valid because nothing moves in kotohako history. |
| R8 | **The $0 CI budget blocks validation** — engine repo CI never runs cloud-side; validation is local-only | Certain (budget is $0) | Low | Same as today: all validation is already local. Cloud workflows exist but are never triggered. No regression. |

### Rollback strategy

The extraction is **non-destructive by construction**:
- The frozen patch series 0088–0128 remains in `patches/ethornell-rs/` as
  read-only history regardless.
- Rollback = remove the deletion patch from series.txt + delete it, restore
  the crate trees (they're still byte-present in the frozen patches or the
  canonical workspace), point build_android.sh back at ETHORNELL_PATCHED.
  Total rollback cost: minutes.
- The engine repo is additive; its existence never endangers kotohako.

### Validation plan for the extraction itself

1. Byte-exact series reproduction: fresh 0001–0129(++) application ==
   workspace patched tree minus leaf crates.
2. Engine repo: `cargo test` all four crates green — same test counts as the
   series-tree baseline (106/26/27 or whatever the checkpoint state is).
3. **The crown jewel: Routes byte-exact regression reproduces identical
   capture hashes in the standalone repo** — same inputs, same 33/33 hashes,
   same instruction/frame counts. This single check proves the extraction is
   behaviorally null.
4. Kusari boot regression identical.
5. AAR build reproduces: same ABI .so files; pck contents may differ in
   timestamps but the producer SHA256SUMS structure validates; ideally a
   byte-identical AAR if the build is reproducible (investigate but don't
   gate on it).
6. Python suite: leaf tests green in the engine repo's copy; kotohako-side
   remaining suite green with the consume-contract tests unchanged.

---

## 6. Interim coordination — timing vs the Comic Party lanes

### Current lane state (from TODO.md, 2026-12-23)

- C4 (comic99 MES execution) — **RESOLVED**, serialized as 0128.
- D1+D2 (comicdce SPT execution) — **RESOLVED**, serialized as 0127.
- C5 next: grp/c16/msk compositing fed by the op-61/62/66 scene-load stub
  census, mu-law voice, text geometry.
- D3 next: EVS structure + sim-program semantics — flagged as **the critical
  unknown** (zero plaintext, no anchor, high risk).
- D4+: visual/audio slice.
- Parallel: piaradish extraction happening now in its own lane.

### The collision math

Every comic lane serializes as a leaflegacy patch touching leaf crates.
Extraction mid-flight means either:
- lanes freeze (unacceptable — highest-value active work), or
- lanes continue in the old shape and their patches need double-application
  (once into the frozen series for continuity, once transplanted into the
  engine repo) — the exact double-patching tax extraction is supposed to end,
  or
- lanes pivot mid-flight to the new repo — maximum disruption at maximum
  velocity.

### Recommended sequencing

```
NOW:        piaradish extraction completes → conventions established
NOW:        C5 lane starts/completes in the current series shape (it's additive
            crate content, serializes exactly like 0126-0128)
GATE:       D3 EVS lane reaches its decision point (per the plan doc, D3 is
            the go/no-go gate for the whole DCE deep runtime). Whether it
            succeeds or documents a dead-end, it's a natural checkpoint.
EXTRACT:    at that checkpoint — all in-flight leaf work is serialized,
            no lane is mid-surgery. Est: 1–2 weeks of lane flow.
THEN:       subsequent comic lanes (D4/C6+) are the FIRST work in the new
            repo — they validate the extraction by doing real work in it.
```

Alternative considered — extract now, before C5: rejected. C5 is scoped
(2–4h class), already has its census inputs ready, and would immediately
re-entangle. The extraction gains nothing by preempting it.

Alternative — extract after ALL comic work: rejected. D3 is explicitly
high-risk open-ended reversing; waiting for "comic done" could mean months.
The D3 checkpoint is the right granularity: either outcome (success or
documented dead-end) is a serialization point.

### What if a lane MUST land mid-extraction anyway?

Emergency protocol: serialize the lane patch against the pre-extraction
series exactly as today, commit it into the frozen series as a historical
patch, then transplant its content into the engine repo as a normal commit.
The cost is bounded (~30 min of mechanical transplant) and the protocol is
documented, not improvised.

---

## 7. What else belongs with leaflegacy logically?

Assessed candidates beyond the obvious crates/host/tools:

| Candidate | Verdict | Reasoning |
|---|---|---|
| `ethornell leaf-legacy-boot` cli command | **YES — moves** | Covered in §3.2. It is the engine's own validation harness wearing cli clothing. |
| Headless-proof harness scripts (`run-evidence.sh`, probe drivers) | **YES — moves** | Engine validation. |
| `tools/leaflegacy_text.py` / `leaflegacy_pack.py` + extraction tooling | **YES — moves** | These define the pack format the engine consumes; the format and its producer/consumer must version together. Keeping them in kotohako while the engine moves out would create exactly the cross-repo format drift the extraction prevents. |
| `tools/suite.py` leaf-related bits, save_transfer, walkthrough tooling | **NO — stays** | Launcher/suite-side artifact handling; engine-agnostic by design. |
| `tests/language_pack_hostcheck.py` leaf portions | **stays in kotohako** | Tests the launcher LanguagePack.java contract. |
| Parts of the headless-proof harness patches — specifically: is any of the *BGI* headless infrastructure leaf-coupled? | **NO — verified separate** | The BGI host headless boots (Daitoshokan/Sen regression gates) run through ethornell-vm/script/render — the upstream engine path — with zero leaflegacy contact. Nothing to move. |
| `docs/leaf-legacy-*.md`, `docs/leaflegacy-*.md`, comic support docs | **copy to engine repo, keep originals** | The reversing knowledge base is engine documentation. Copy (not move) because kotohako docs cross-reference them and historical links matter. Cheap. |
| The translation workspaces (`games/*/translation/`) | **stay local-only in kotohako** | Production data, not engine. The pack tooling moves; the data it operates on stays where translation production lives. |
| `runtime/leaflegacy/evidence/` historical archive | **frozen copy stays in kotohako; new evidence in engine repo** | R7. |
| The Godot 4.5.1 mono runtime pin (shared with leafavg) | **stays in kotohako** | The shared runtime is a launcher-level concern — both leafavg and leaflegacy AARs reference it. The engine repo only needs it as a build-time input, pinned identically. Watch: if the runtime pin ever bumps, both engine repos must move together — this is the one cross-engine coupling the extraction does not dissolve. Document it in both repos. |
| MPEG-1 video decode (needed for DCE .V files per the comic plan) | future engine content | not yet existent; lands in the engine repo when it comes. |

---

## 8. Cost estimate — honest

| Phase | Work | Estimate |
|---|---|---|
| P1 | Read piaradish extraction results, converge conventions, finalize layout | 0.5 day (mostly reading) |
| P2 | Engine repo standup: tree export, workspace Cargo.toml, error-type inlining, cli crate split, first green `cargo test` | 1 day |
| P3 | Validation harness migration + **byte-exact regression proof** (the gate that makes everything else trustworthy) | 0.5–1 day |
| P4 | Series surgery: deletion patch authoring, fresh-series verification, workspace sync | 0.5–1 day |
| P5 | Build pipeline: workflow move, manifest repoint, package_android verification, local warm-tree consume proof | 0.5–1 day |
| P6 | Documentation, AGENTS.md updates, evidence relocation, rollback drill | 0.5 day |
| — | Contingency for the interleaving surprises §3.2 doesn't know about | +30% |
| **Total** | | **3–5 focused agent-days** |

Compare: piaradish extraction is cheaper (no series surgery at all — its
content was never patches-on-upstream), which is why it's going first. The
leaflegacy cost is dominated by the series surgery and the regression-proof
discipline, both of which are non-optional in this house.

### What would make it cost MORE (honest risks to the estimate)

- The comic lane checkpoint slips (D3 is high-risk reversing — could be days
  or weeks). Cost of waiting is zero though — the extraction is not blocking
  anything. The $0 CI budget means nothing is cloud-blocked either way.
- AAR reproducibility investigation ballooning — mitigated by not gating on
  byte-identical AARs.
- Workspace dependency pinning drift (R3) surfacing subtle behavioral change —
  the byte-exact gate catches it, but diagnosis could eat a day.

### What would make it cost LESS

- Piaradish extraction establishes turnkey conventions/tooling that transfer
  directly (repo template, CI shape, evidence layout, version-pinning scheme).
  This is likely — same house, same patterns, deliberately.

---

## 9. Go/no-go recommendation

**GO — sequenced after the Comic Party C5/D3 checkpoint (est. 1–2 weeks out),
informed by the piaradish extraction completing first.**

The architecture verdict is unambiguous: leaflegacy is already an embedded
engine in everything but repo citizenship — artifact-shaped consume contract,
zero launcher coupling in the Rust layer, launcher integration already
artifact-based. The extraction is a formality that removes the patch-series
serialization tax from the project's most active engine development surface.

The timing verdict is equally unambiguous: extracting mid-lane-flow converts
a clean surgery into a moving-target mess. The lanes are serializing cleanly
today (0126/0127/0128 in three days); let them reach their checkpoint.

The non-obvious risks in priority order: R1 (series surgery, mitigated by the
house byte-exact discipline), R3 (dependency pinning drift, caught by the
loudest regression gate in the project), R5 (convention mismatch with
piaradish — solved by simply doing piaradish first, which is already the
plan).

The single most important design decision: **fresh-start history** (§2.3) —
do not attempt synthetic history reconstruction. The frozen patch series in
kotohako is the permanent archaeological record; the new repo begins at the
byte-exact current state and its first real work is the post-D3 comic lanes,
which immediately validate it by doing the exact kind of work it exists to
host.
