# Native system screens — architecture and implementation state

Status: architecture surveyed + first implementation lane (Routes-generation
save/load/system-menu) implemented and interactively validated 2026-12-24;
**increment 2 (font14 UI text, overwrite-confirm validation, TEXT OFF
behavioral completion, sidebar-type panel behavior, hover-highlight art,
Kusari art survey) implemented and validated the same day; increment 3
(the Kusari art binding + MAINFONT/SYSTEMFONT decode) implemented and
validated 2026-12-25 — §9**. This document
is the design the implementation lanes follow: what the native screens ARE
per generation, the engine-vs-host split, and what transfers across
generations. Sections 7/8/9 record the validation evidence.

## 1. The user-facing gap

Interactive hosts (desktop shell, Android) reach gameplay with working
text advance, choices, backlog display, and quicksave/quickload hotkeys —
but none of the retail *system screens* exist: the save slot grid the
player navigates visually, the load grid, the system menu that opens them,
the config screen. The quicksave F2/F3 path exercises the engine's
savestate machinery but writes slot 1 blindly with no UI; the side-panel
buttons (save/load/config glyphs the compositor already draws) are dead
pixels — nothing hit-tests them.

## 2. What the native screens are — generation survey

### Routes generation (KcapRoutes profile) — the reference implementation

Decoding retail GRP.PAK's sys-family inventory (50 members, evidence
`evidence/system-screens-0001/sysart-manifest.json` plus the decoded PNGs)
produces the decisive architectural fact: **the retail system screens are
pre-rendered composite bitmaps plus dynamic text overlays.**

- `sys0101.bmp` (800×600): the SYSTEM MENU screen — title strip, five
  menu buttons (DATA SAVE / DATA LOAD / TEXT OFF / SIDEBAR OPTION /
  EXIT MENU) as pre-rendered art at fixed positions, over the sky backdrop.
- `sys0102.bmp` / `sys0103.bmp` (800×600): the DATA SAVE / DATA LOAD
  screens — the same screen with the title-lit variant, embedding a
  2-column × 5-row slot grid (10 slots per page), PREV/NEXT page buttons,
  a page indicator, and a RETURN button. Each slot cell carries three
  dynamic text fields pre-labeled in the art: `No.` (slot number),
  `SENTENCE` (message preview), `DATE` (save timestamp).
- `sys0104.bmp` (800×600): the SIDEBAR OPTION screen — four TYPE rows
  (sidebar visibility modes), SELECT TYPE label, RETURN.
- `sys0130.bmp` (702×404): the bare slot-grid plate (the same grid as a
  standalone compositing part).
- `sys0136.bmp` / `sys0137.bmp` (800×149): the overwrite-confirm and
  load-confirm dialog strips (「データを上書き保存します。よろしいですか？」
  はい/いいえ buttons pre-rendered).
- `sys0131.bmp` (110×42): digit sheet for the page indicator.
- `sys0133/0134/0135/0138`: small parts (checkbox/slider/radio art).
- `sys0140.bmp` (544×282): the sidebar-type select panel.
- `sys0121.bmp` (212×330): the music-mode track list — CG/music mode
  belongs to the extras family, not the core ADV loop.
- `sys1100`-series: identical screens in a dark/autumn palette — seasonal
  palette theming, same geometry. (Routes' palette is a time-of-year
  variant; the implementation keys off the 0100 series which the corpus
  evidence validates, with the variant selection a documented follow-up.)

The menu ACTIVATION path in retail: right-click (or the sidebar save/load
buttons) opens the system menu as a modal exec mode — same GPL
changeExecMode discipline as backlog_mode, which the engine already
implements. The menu screens are therefore **in-engine modal surfaces
composited in-framebuffer**, exactly like the backlog viewer: engine-owned
modal state, host produces input only.

### Kusari generation (LAC generation) — transfers with different art

GPL 鎖 (Kusari) is the same engine family one generation later. Its
saveWnd.cpp/backLog.cpp share the Routes-generation architecture (the
savestate/backlog implementations derive from that mirror), so the modal
architecture transfers directly. What differs: the chrome art family
(GPARTS.PAK LGFs instead of GRP.PAK BMPs) and layout constants. The
implementation is structured so the modal logic (slot grid state machine,
page navigation, confirm dialogs) is generation-neutral and the art
binding is a per-generation asset table — the same pattern the window
chrome already uses (SystemImages vs KusariWindowChrome).

### comic99 / comicdce generations — genuinely different scope

The comic99 op-490 sub-dispatch tree (FUN_00416630, ~50 screen classes:
save/load/config/backlog/cgmode/schedule-edit/stat-screens/shop/parttime)
and the DCE SPT native screens (typing minigame, shop, status, movement)
are **independent native UI implementations** inside the retail binaries —
not the shared saveWnd.cpp family. They remain recorded-never-implemented
per the record-vs-implement boundary, and correctly so: those screens are
game-specific raising-sim interfaces, not the core ADV surfaces. Their
implementation is per-generation reversing work consuming the documented
dispatch inventories; nothing in the Routes-generation lane blocks or
pre-shapes them beyond establishing the modal-host input contract.

## 3. The engine-vs-host split (decided)

Following the established backlog precedent exactly:

**Engine-side (leaflegacy-runtime) owns:**
- The modal state machine: closed → system-menu → save-grid / load-grid /
  sidebar-option → confirm-dialog, with cancel unwinding one level
  (retail RETURN semantics).
- Screen compositing: backdrop bitmap + dynamic text overlays (slot
  number, 30-byte message preview, date) + page indicator + hover/
  highlight state, drawn over the dimmed game snapshot exactly like the
  backlog's alpha-0.4 discipline.
- Input semantics: slot-cell hit-test rectangles in viewport coordinates,
  page prev/next, return, confirm yes/no — exposed as engine modal input
  methods the host feeds, mirroring `backlog_input`.
- The save/load operations themselves (already implemented:
  write_save_slot/load_save_slot/save_slot_info); the UI lane wires the
  grid to them, plus the save_point_available gate retail applies.

**Host-side (leaflegacy-present InteractiveHost) owns:**
- Producing input: right-click/escape opens the menu (the InputFrame
  contract extension below), pointer position/click hit-testing fed into
  the engine's modal input, keyboard navigation.
- Nothing else — modal authority never leaves the engine.

**Input contract extension** (the coordination surface with the
desktop-shell lane): `InputFrame` gains `menu_edge` (right-click / pad
menu button / long-press binding per platform). `SemanticInput::resolve`
gains the system-menu modal branch mirroring the backlog branch: while
the system menu is open, advance clicks are swallowed and input routes
to the menu. The engine additionally exposes `system_menu_open()` as the
modal authority probe, exactly parallel to `backlog_open()`. Platform
producers (desktop input_map.rs, Android glue) bind right-click to
`menu_edge` — the desktop-shell lane's input.rs contract is extended,
never re-invented.

## 4. Implementation shape (the Routes reference)

New module `crates/leaflegacy-runtime/src/system_menu.rs`:

```
SystemMenuState      — the modal state machine (screen enum + page +
                       hover + pending-slot confirm state)
SystemMenuImages     — decoded sys0101/0102/0103/0104/0136/0137 + digit
                       sheet, loaded optional-degrading like SystemImages
draw_system_menu()   — composite the active screen over the dimmed frame
```

Session surface:

```
open_system_menu() / system_menu_open() / system_menu_screen()
system_menu_input(menu_input) — pointer move/click, cancel, up/down
```

Screen geometry reverse-checked against the bitmap art: the slot grid in
sys0102/0103 spans x≈50..750, y≈95..500, two columns of five rows each
≈350×78 per cell with ~9px gutters; PREV at (450,65), NEXT at (652,65),
page indicator between them, RETURN at (650,513). The confirmation strip
sys0136/0137 centers vertically with yes/no buttons side by side. These
constants are measured off the decoded art and recorded in the module
with the measurement provenance — the same honesty discipline as the
choice-ui geometry documentation.

Dynamic text: slot number in the No. cell, the 30-byte message preview
(save_message_preview surface already exists), the save timestamp
formatted retail-style. Empty slots render their labels with no content
— matching the art's pre-labeled empty state.

## 5. Validation posture

- Driven sessions through the desktop-shell scripted-interaction lane:
  open menu → navigate to save grid → save into a slot → confirm dialog →
  return → play forward → reopen → load grid → load the slot → verify
  state restoration (the save-probe's resume contract, now exercised
  through the UI path rather than the F2/F3 hotkey).
- Frame captures at each screen state, byte-exact across reruns.
- Regression: uninvoked execution byte-exact (the screens only composite
  when the modal is open — the closed state must not perturb any existing
  capture; structurally guaranteed by the modal composite ordering plus
  verified by the standard gates).
- Unit tests: the state machine transitions, hit-test rectangles, page
  navigation wrap, confirm flows, the save_point gate (save into a slot
  while mid-effect refuses exactly like retail).

## 7. Validation evidence — the Routes reference implementation

Evidence in `evidence/system-screens-0001/` (gitignored local):

**Regression gate — uninvoked execution byte-exact.** The present-host
oracle drive (200 auto-advances, the standard 13,204-frame/201-stop
workload) run against the modified engine produces `verdict: exact-match`
against `evidence/presentation-module-0001/owned-evidence-run2.json` —
all 64/64 capture tuples, all 7/7 audio counters, 11/11 command rows
ordinal-exact. The system screens introduce zero ADV-execution
perturbation when uninvoked, as structurally predicted (the modal only
composites/suspends while open; closed-state execution paths are
untouched).

**Interactive validation — the full save/load loop through the retail UI.**
The scripted drive `menu-drive.script` (preserved in the evidence
directory) boots through the self-timed opening montage (first text stop
~frame 9,329 per the desktop-shell lane's measurement — clicks before
that are useless, the montage is choreography not keywait text), advances
three stops into real gameplay, then exercises the retail UI path:

- right-click (`key MENU`) opens the system menu — capture `menu-02-root`
  shows sys0101 composited correctly;
- DATA SAVE navigates to the save grid (`menu-03-savegrid`) — the
  `save_point_available()` gate passes because the game is parked at a
  stop edge;
- clicking slot 1 writes `save_01.sav` (preserved in evidence) — no
  confirm dialog for an empty slot, correct retail semantics;
- `menu-04-after-save` shows the occupied slot with the 30-byte preview
  and the formatted date;
- PREV/NEXT paging navigates the 5-page grid (`menu-05-page2` shows page
  2/5 with slots 11-20);
- RETURN unwinds to the root menu; DATA LOAD opens the load grid;
- clicking the occupied slot 1 raises the load-confirm strip
  (`menu-08-load-confirm` — sys0137 composited vertically centered with
  the はい/いいえ buttons);
- YES restores: the menu closes back to gameplay and the session resumes
  at the restored position — `menu-09-after-load`/`menu-10-resumed` show
  real engine text rendering post-restore, the savestate reconstruction
  contract exercised through the UI path rather than the F2/F3 hotkey.

**Honest residual gaps in this first increment:**

1. UI text (slot numbers, previews, dates, pager) renders through the
   fallback TTF at the size-14 metrics, not the retail font14 bitmap
   glyphs — documented in draw_one_glyph; the font14 lane is plumbing
   follow-up, not reversing. Japanese previews render as boxes under
   DejaVuSans (no CJK coverage) — the overlay/translation-pack preview
   text lane is unaffected.
2. Hit rectangles are functional rectangles measured off the art, not
   pixel-exact border scans — the same documented approximation grade as
   choice_ui.
3. Hover-state highlight art (the sheet's alternate state columns) is
   not composited — resting state only, matching the side-panel chrome
   discipline.
4. TEXT OFF is implemented as the momentary-hide latch but validated
   only through unit-level reasoning, not a dedicated capture drive;
   sidebar-option selection updates engine state but the four sidebar
   visibility types do not yet change compositing behavior (the type
   selection is state-only in this increment — the panel alpha/hide
   behaviors are the follow-up).
5. The overwrite-confirm path (sys0136) shares the load-confirm code
   path and art family but was not separately driven in this lane's
   validation time budget.
6. Keyboard navigation inside the grids is unimplemented (pointer-first,
   like the retail screens' primary modality).

**Cost actuals**: ~3.5 agent-hours for the lane including the art
inventory reversal, implementation, three validation iterations (two
timing-artifact false starts — the montage-is-choreography finding cost
one iteration, the capture-fold scripting artifact another), and the
oracle regression. Zero API spend; game data read-only throughout.

## 8. Increment 2 — the scoped residuals closed (2026-12-24)

Evidence in `evidence/system-screens-0002/` (gitignored local). Six items
in the §6 priority order; five closed outright, one surveyed with the
transfer boundary measured.

### 8.1 font14 UI-text plumbing — closed

The menu draw surface now takes the session's decoded font14 `RetailFont`
(the same surface ruby annotations already consumed) and shapes UI text
through the retail bitmap glyphs: slot numbers, message previews, save
dates, the page indicator. The hybrid discipline mirrors the plate exactly
one size down — CP932-shaped characters draw the 14px bitmap fill+outline
with retail advances; characters outside the font (overlay-lane Unicode)
fall through to the fallback TTF at the size-14 metrics. Pen measurement
switches to the same hybrid oracle (`hybrid_ui_advance`), closing the
measure/paint lockstep gap the first increment documented. Visual payoff:
the Japanese preview text renders in retail glyphs rather than DejaVuSans
boxes — the size-14 bitmap font covers the full CP932 corpus.

### 8.2 Overwrite-confirm independent validation — closed

The increment-2 drive pre-seeds the save directory with an occupied slot
and exercises the sys0136 path end-to-end: save grid → click occupied
slot → overwrite-confirm strip composites → NO cancels back to the grid
without writing → re-click → YES overwrites. The cancel-vs-confirm
asymmetry is the behavioral content (the load-confirm increment-1 drive
only exercised YES). Validated twice over: the headless engine-level
probe (`leaflegacy-menu-probe`, evidence `menu-probe/`) asserts the
confirm kind/slot, the no-write semantics of NO, and the refreshed
timestamp after YES; the desktop scripted drive captures the same path
through the full host input stack (`i2-04/05/06/07`).

### 8.2b Increment-1 geometry defects the probe caught

Validating the residuals surfaced two real defects in increment 1's
measured constants, both fixed with probe-capture-verified geometry:

1. **SIDEBAR_ROWS were doubly wrong** — wrong row positions AND written
   as corner pairs `[x1, y1, x2, y2]` where the hit-test reads the
   module-wide `[x, y, w, h]` convention, so the four rows overlapped
   massively and any click in the upper rows selected the wrong type
   (the probe caught TYPE D latching index 1). Re-measured off the
   sys0104 art: rows at y 152/228/304/380, 75px tall, x 124 w 552.
2. **The cell/pager text layout mismatched the art** — slot digits
   overlapped the No. label, date ink overlapped the DATE strikethrough
   label, and the pager walked `n/5` across the art's own pre-rendered
   separator. Re-measured off the brightness structure: the number
   centers in the wide box right of the No. black box (x+52), sentence/
   date content right of their labels (x+100, rows +12/+44), the pager
   right-aligns the page number left of the separator at x≈634 and the
   count just right of it. PREV/NEXT hit rectangles corrected to the
   measured button spans (x 452..556 / 660..760).

A third defect is architectural and worth its own note: **the composite
cache key did not carry pointer/sidebar state**, so TYPE C rest-vs-hover
frames cached-identical even though the compositor would draw them
differently — the first composite-frequency-adjacent bug found through
behavioral validation rather than the oracle. The cache key now carries
the sidebar type plus the composite-visible pointer position (none while
any modal is open — the menu composites its own backdrop regardless),
which re-composites on pointer motion exactly as an interactive host
expects. The oracle is unaffected (no pointer in evidence drives) and
re-verified exact-match after the change.

A fourth defect is host-side and the most behaviorally significant:
**the modal click-consumption test read post-input state**, so a click
that closed the system menu — EXIT MENU or TEXT OFF — fell through as a
text advance on the same frame. For TEXT OFF specifically the leak was
fatal: the latch hid the window and the same click instantly unhid and
advanced it, making the feature a no-op through the real host input
path (the engine-level probe, which feeds menu input without the host
reassembly, could not see it — the two validation layers are exactly
complementary). The host now keys consumption on modal state at frame
start. The desktop drive captures the correct behavior end-to-end:
i2-13 fully clean gameplay, i2-14 restored after the deliberate unhide
click.

### 8.3 TEXT OFF behavioral completion — closed

Dedicated capture drive: menu → TEXT OFF closes the menu and hides the
message window (captures show clean gameplay with no plate — the sidebar
chrome alone remaining, exactly the retail layering where text-off
hides the window, not the system strip) → the next advance click
un-hides (retail's momentary latch — the click is consumed as the
restore, text does not advance behind the hidden window) → the window
restores. Validated in both the headless probe (probe-13/14) and the
desktop drive (i2-13/14).

### 8.4 Sidebar-type panel behavior — implemented

The sys0104 art is self-labeling (measured off the decoded bitmap — the
rows carry their own semantics text):
- TYPE A [USUALLY TRANSLUCENT]: rests at the INI transparent alpha (the
  63/255 resting value), brightens to opaque while the cursor is over
  the panel strip;
- TYPE B [ALWAYS APPEARS]: always fully opaque;
- TYPE C [USUALLY TRANSPARENT]: invisible at rest, fades in opaque while
  the cursor is over the strip;
- TYPE D [ALWAYS HIDES]: the sidebar never draws.

Implementation: `SidebarVisibility` in system_ui.rs selects the panel
alpha discipline per frame; the host feeds the engine pointer position
every frame (`set_pointer_position` on the session, plumbed through
InteractiveHost), and hover is measured against the panel strip
rectangle (x ≥ width−29). The keywait cursor is plate-side ink and
renders regardless of panel visibility — the sidebar types govern the
panel chrome, not the message surface. The retail fade animation between
states is unmodeled polish (state selection is the validated behavior);
whether the retail panel hit-test is the strip rectangle or a wider
proximity margin is not reversing-verified — the strip matches the
"カーソルが近づくと" label closely enough for the visible behavior.

### 8.5 Hover-highlight art states — implemented

The sys0001 button sheet's state columns are measured distinct: the
21px lower buttons repeat at x strides 0/21/42/63 and the 15px arrows
at 0/15/30/45, with per-column ink variants (resting dark-blue,
highlight gold, yellow-ink). Resting compositing already sourced column
1 (the spec's recorded source_x); the hover composite now sources one
cell right when the pointer sits inside the button's destination rect.
Honest uncertainty documented in `hover_source_x`: which of columns 2/3
is retail's hover versus pressed state is NOT reversing-verified — the
composite selects the gold-highlight column for hover because its ink
matches the panel-brightening grade TYPE A implies. The scroll and
brightness knobs are drag controls outside the state family and stay
resting-only. System-menu screen buttons (the sys010x backdrops) carry
their highlight states inside the seasonal 1100-family variants or not
at all — the menu screens' own hover art is a separate uninvestigated
surface, honestly out of scope.

### 8.6 Kusari art-inventory survey — completed, transfer boundary measured

Survey evidence: `kusari-gparts-survey.json` (513 members enumerated
from the retail GPARTS.PAK inside DISC1DAT.LAC) plus
`kusari-system-parts-geometry.json` (dimensions/offsets/bpp of the
system-screen family, decoded through the validated LAC/LZSS extractor).
The answer to §6.3's open question: **yes, the LAC generation ships the
same composited-screen idiom with per-part assets rather than Routes'
monolithic pre-rendered screens.** The inventory:

- `SAVEBG.LGF` / `LOADBG.LGF` — 800×600×32 fullscreen backdrops (the
  save/load screens, separate art per mode exactly like sys0102/0103).
- `SAVEPAGENOBTN1/2.LGF` — 400×280×32 slot-plate pairs (the grid cells,
  two variants — occupied/empty or odd/even page-side, uninvestigated).
- `SAVEPAGEBTN.LGF` 80×200, `SAVENEW.LGF` 40×44, `SAVEFONT.LGF` 200×76 —
  pager buttons, the new-slot marker, and the slot-label digit/label
  sheet.
- `SAVECONFIRM.LGF` 532×160×24 — the confirm dialog strip (yes/no art
  separate in `SAVEYESNO.LGF` 172×125).
- `OPTIONBG.LGF` 800×600 + `OPTIONBASE.LGF` 686×554 + `OPTIONCHECK/
  OPTIONMETER/OPTIONSCREEN` — the config screen is a real in-game menu
  in this generation (text speed/sound/voice meters), a genuine
  superset of Routes' sidebar-only config.
- `MSGSAV/MSGLOAD/MSGCONFIG/MSGSKIP/MSGAUTOSKIP/MSGBACKLOG` 86×125-ish —
  the msgBtn in-window system buttons (already evidenced in the
  presentation lane as the dead-button chrome family).
- `BACKLOGBASE.LGF` 800×600 — the backlog screen backdrop, same idiom.
- `RETURNBTN.LGF` — shared return chrome.
- `SYSTEMFONT.FNT`/`MAINFONT.FNT` — the generation's fixed-size bitmap
  fonts (the undecoded format the presentation lane documents).

Transfer assessment: the modal machine is generation-neutral as designed
and the composite architecture is the same idiom, but the Kusari binding
is per-part assembly rather than monolithic backdrops — the save grid is
a plate-per-cell composite (SAVEPAGENOBTN pairs) over the fullscreen
backdrop, where Routes pre-renders the whole grid into sys0102. Layout
constants, hit rectangles, and the confirm-strip geometry are all
per-generation measurement off these parts, and the config screen is a
larger surface than Routes exposes. Implementation is a real lane
(roughly the increment-1 effort), not a trivial transfer — the machine
reuses, the art binding and geometry layer is new work. The generation
also lacks the FNT.PAK fd0/fk0 font format entirely, so the font14
plumbing does not transfer — Kusari UI text needs its own FNT decode
(the documented MAINFONT/SYSTEMFONT format) or stays fallback-rendered.

### Increment-2 residual notes

- Seasonal palette variant selection (sys1100 family) remains open.
- Keyboard navigation inside the grids remains unimplemented.
- The sidebar save/load buttons remain dead pixels (hit-testing them
  into the menu surface is interactive-polish follow-up; their hover
  art now renders, which makes the gap visible — honest documentation
  over silent omission).
- sys0131 digit-sheet pager compositing: the pager renders through the
  font14 surface after 8.1, which is glyph-faithful; the retail digit
  sheet would be pixel-exact art. Cosmetic-grade residual.
- Pressed-state column selection (columns 2/3 identity) and the retail
  panel-proximity hit margin are the two documented measurement
  uncertainties — neither is visible in normal play.
- The font14 bitmap glyph ink at 14px renders with the retail outline
  spread, which reads heavier than the art's pre-rendered label text at
  small sizes — glyph-faithful (the same fill+outline discipline the
  plate uses), cosmetic grade.
- The retail fade animations on sidebar hover/type transitions are
  unmodeled polish; state selection is the validated behavior.
- Kusari implementation is a real follow-up lane, not a trivial
  transfer: per-part composite binding (vs Routes' monolithic screens),
  per-generation layout re-measurement, the larger config screen, and
  the undecoded MAINFONT/SYSTEMFONT format. The modal machine reuses
  generation-neutrally as designed.

## 9. Increment 3 — the Kusari art binding + the font question closed (2026-12-25)

Evidence in `evidence/system-screens-0003/` (gitignored local). The §8.6
transfer boundary — "implementation is a real lane, not a trivial transfer"
— closed in roughly the predicted effort, with the font question resolving
COMPLETE rather than bounded-hard as feared.

### 9.1 The architecture divergence the survey could not see

The GPL 鎖 mirror (cloned fresh to scratch; saveWnd.cpp/systemWnd.cpp read
in full) settles the generation's shape decisively: **there is no root
system menu in the LAC generation**. Routes' sys0101 menu tree simply does
not exist — save/load are independent exec modes entered directly from the
in-window msgBtn chrome or the native menu bar (system.cpp ID_SAVEEXEC/
ID_LOADEXEC/ID_CONFIG construct `new SaveWnd(mode)` / `new OptionMode`
against the event/select exec modes; msgWnd.cpp CheckButton does the same
for the msgBtn row). The modal machine implemented for Routes therefore
does NOT transfer as a navigation tree — what transfers is the modal
discipline (suspend-while-open, cancel unwinds, confirm strips consume
first, dim-the-snapshot compositing). The implementation reflects this
honestly: `kusari_menu.rs` is a generation-specific state machine
(SaveGrid/LoadGrid/Option screens, no Menu screen), and the host
`menu_edge` in bottom-window sessions opens the LOAD grid directly — the
closest retail affordance to the Routes right-click.

### 9.2 The data window (GPL SaveWnd) — implemented complete

Single-column five-row layout (not the Routes 2×5 grid), paging by fives
through prev/next arrows plus a ten-position page-shortcut digit row,
50 slots total. Every constant GPL-source-measured: rows at (20, 18+100i)
686×96, hit rect x 20..706, arrows (22/190, 528), shortcut row x 286+42j,
RETURN (709,565). Cell content: the constructor-snapshot thumbnail
(GPL saveBmp — implemented as a savestate extension: the frame captured
when the window opens, downscaled 120×90, persisted in the save file as
an optional backward-compatible field), slot digits/SAVENEW/timestamps
out of the SAVEFONT digit sheet (exact sheet-row layout measured off the
decoded art), the 30-byte preview and the SETCHAPTER chapter line (the
chapter title extended into the save format the same way). Confirm flow
is in-place at the row — yes/no buttons plus the SAVECONFIRM strip at
GPL-measured positions, with the maskWnd dim covering everything except
the row being confirmed. Empty slots write direct; load clicks on empty
rows are inert; the overwrite/load confirm cancel/confirm asymmetry is
probe-validated exactly like the Routes increment-2 lane.

### 9.3 The OPTION screen — implemented as far as a hosted runtime honestly can

The full GPL OptionMode surface: five meters (text speed/auto/bgm/voice/se)
with the exact GPL click quantization `((x−326)/13+1)/2` clamped 10;
16 checkboxes at the GPL checkBtnOffset positions with the voice-bit
side effects (character-bit edits force the radio to 個別/custom);
voice-set radio applying the exact GPL bit patterns; screen-mode radio
state-only (cosmetic in a hosted runtime); the INIT button raising its
own yes/no confirm with YES resetting to the measured GPL defaults
(msg_speed 5, auto 5, bgm 7, voice 8, se 8, msg_wnd_cls/g_effect_skip on,
back_stop/all_skip off, voice bits 0..9 on) and NO preserving edits.
Honest scope boundary: the edited state is engine state — the typewriter
cadence/mixer scaling consumption is follow-up wiring documented in the
module, because the 24px generation's cadence evidence is unmeasured and
inventing the mapping would be fabrication.

### 9.4 MAINFONT/SYSTEMFONT decode — the font question RESOLVED

The blocking unknown from §8.6 fell completely. GPL msgWnd.cpp
LoadFontData copies the members verbatim into byte arrays and
OutputOutlineFont indexes them directly — the file IS the memory layout:
8bpp fixed-grid cells, no header, CP932 lead/trail indexing (189 trails
per lead, compaction 0xE0→−0x40/0xF0→−0x45), half-width glyphs in
full-size cells at (c−0x20)+189×43 ASCII / (c−0x40)+189×43 kana. Values
1..64 are fill intensity, 65..128 baked outline coverage — fill and
outline in ONE plane, architecturally simpler than the Routes fd0/fk0
split. Byte-exact validation: MAINFONT 4,790,016 = 8,316×24² exactly,
SYSTEMFONT 1,197,504 = 8,316×12² exactly (the system font is 12px, not
the 14px the reversing notes guessed — divisibility proof); hiragana あ
and ASCII-A render pixel-perfect at the hypothesized offsets. The Rust
decoder (`text/fnt.rs`) infers cell size from the payload length, so the
same code consumes the Aruruu members whenever that lane wires them —
the font question is no longer shared-open.

Consequence beyond the menus: plate text, the nameplate, and menu cell
text all shape through the retail bitmap glyphs now — the k-00-ingame
capture shows crisp bitmap-rendered Japanese with the baked outline
replacing every previous lane's fallback-TTF shapes. The width oracle
carries the FNT advances so measure/paint stay in lockstep.

### 9.4b GPL compositing corrections (the review pass)

Reading the GPL Blt pipeline end-to-end surfaced two divergences from
the Routes-idiom defaults the first implementation pass carried, both
corrected before commit:

1. **No global modal dim in this generation.** The Routes modal dims the
   game snapshot ×2/5; GPL SaveWnd alpha-blends the backdrop art over
   the scene composite (backColorBuf = background+characters, never the
   plate) at full brightness — the backdrop's own scanline texture is
   the darkening, visible in the final captures.
2. **The message window is exec-mode-suppressed.** Retail never blits
   the msgWnd while save/load/option own the frame — plate ink is
   absent even inside the translucent scanlines, not composited-then-
   covered. The composite suppresses plate/chrome while the Kusari
   modal is open (same suppression discipline as TEXT OFF).
3. **The confirm mask is a half-alpha black surface** (maskWnd.alpha
   0.5) covering everything except the confirmed row — halved
   brightness exactly, not the modal's ×2/5 factor.

### 9.5 Validation

- `leaflegacy-kusari-menu-probe` (headless engine-level): 15 captures,
  hard assertions on every behavior above, capture-distinctness pairs.
  Verdict: pass.
- Routes regression oracle: exact-match after the full implementation —
  64/64 captures byte-identical, 7/7 audio counters, 11/11 command rows.
  The bottom-window dispatch keys on the presentation generation, so
  Routes sessions structurally never touch the Kusari paths.
- Unit tests: 144 runtime lib (was 121 at the kusari-presentation lane),
  workspace green.

### 9.6 Residuals (honest)

Fade animations unmodeled (state selection is the validated behavior);
button hover-state art rows resting-only (the cursor-flash row panel
does composite); msgBtn in-window chrome non-interactive (host bindings
open the screens); keyboard navigation unimplemented; OPTION behavioral
consumption (cadence/volume) is state-only pending the generation's
cadence evidence; pre-lane saves lack thumbnails/chapter (degrade to
NO PICTURE exactly like retail); thumbnail downscale nearest-neighbor;
Aruruu part-family identity unmeasured (the binding loads but is
validated only against Kusari); the load grid opening on newest-save
page matches GPL constructor semantics including the cursor initial
position (hover stays host-driven).

## 6. What the next increments inherit

1. **This lane**: Routes-generation menu + save/load grids + sidebar
   option screen + confirm dialogs, validated.
2. **Follow-ups in scope order**: TEXT OFF (implemented here as the
   momentary window-hide latch — validated lightly through the menu
   navigation path, not yet through a dedicated capture lane); the
   font14 UI-text lane — slot/preview/date/pager text currently renders
   through the fallback TTF at the size-14 metrics because the session's
   retail-font surface is the size-28 message font; the ruby-font loader
   already decodes font14, so wiring it into the menu draw is plumbing,
   not reversing, and would restore retail-exact UI glyph shapes;
   seasonal palette variant selection (sys1100 family); hover-state
   highlight rendering (the art ships button-state columns; the first
   increment renders resting state only, exactly like the side-panel
   chrome discipline); keyboard navigation inside the grids (retail
   supports it; the first increment is pointer-first like the retail
   screens' primary modality); config items beyond sidebar type (text
   speed / sound — retail Routes exposes most config through the sidebar
   option screen and the INI rather than an in-game menu; the reversing
   record should be consulted before inventing UI retail does not have).
3. **Kusari transfer**: same modal machine, GPARTS art binding, layout
   re-measurement. The machine is generation-neutral by construction.
   Honest boundary: the Kusari-generation screen art inventory is
   unsurveyed — whether the LAC generation even ships pre-rendered
   composite screens in the Routes idiom is open evidence work (the GPL
   mirror's saveWnd.cpp suggests yes architecturally, but the art
   members and geometry are per-generation measurement).
4. **comic99/DCE**: separate per-generation lanes consuming the documented
   op-490/SPT inventories; the modal input contract (InputFrame.menu_edge
   + engine modal authority) is the shared surface they plug into.
5. **Android**: inherits everything through the shared InteractiveHost —
   the lane only needs the platform binding for menu_edge (long-press or
   pad menu button per the Godot host's precedent). The pad Start binding
   is already live in the shared pad translation layer.
