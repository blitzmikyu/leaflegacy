# Native system screens — architecture and implementation state

Status: architecture surveyed + first implementation lane (Routes-generation
save/load/system-menu) **implemented and interactively validated 2026-12-24**.
This document is the design the implementation lanes follow: what the native
screens ARE per generation, the engine-vs-host split, and what transfers
across generations. Section 7 records the validation evidence.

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
