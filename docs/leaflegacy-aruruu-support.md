# Aruruu to Asobo!! (2004) boot probe: generation identification, compatibility matrix, onboarding verdict

Status: probe complete 2026-12-24. Measurement only — no implementation. The
probe answered the lane question concretely: the fan disc is **not one board
game but a seven-piece anthology**, and its two Escript pieces (the launcher
shell and the embedded Routes mini-scenario) measure as **supported-by-
construction for parse + small-gap for generation-variant runtime details**.
The five game pieces are separate engines sharing only asset-format lineage;
the board/game systems do not live in the Escript core at all — they are
self-contained per-game executables the launcher shells out to.

Evidence: `evidence/aruruu-probe-0001/`. Probe staging (regenerable, not
preserved): extracted ISO -> master `disc1Data.LAC` -> member trees under the
temp probe directory. Game data remained read-only throughout; the sole
derived artifact is a measurement-only repacked copy of the Routes-mini
SCRIPT.PAK with the initial member renamed (see §4).

## 1. What Aruruu to Asobo!! actually is

Leaf's 2004 fan disc (`[040428][Leaf]アルルゥとあそぼ!!`, ISO built
2004-04-29). Master installer archive `disc1Data.LAC` (1.6 GB, master-LAC
format documented in `docs/leaf-legacy-retail-reversing.md` §8 — the parser
read all 505 entries without surprises). The inventory:

| piece | executable | engine generation | content |
|---|---|---|---|
| launcher (うたわれらんど shell) | FanDisc4.exe (741,376 bytes, sha256-prefix `ac605cdbe9da9d03`) | Aruruu-generation Escript SDT | ADV framing story (Utawarerumono cast) + menu, launches subgames |
| Routesミニシナリオ | Routes_mini.exe (655,360 bytes, sha256-prefix `f6855c7be08901cd`) | retail-Routes Escript generation | pure ADV side-story |
| り～ぽん | り～ぽん.exe (491,520 bytes) | console-generation ar10/cz2 | mahjong (Leaf character teams) |
| リーフの塔 | TOL.exe (835,584 bytes) | KCAPv2 container + plaintext-markup scripts | "LeafFight2004 / Leaf Battle Characters" tower battler |
| ウィツァルネミテア戦記 | roww.exe + roww.dll | custom `.a` archives (magic `1e af`) | SLG (wars/simulation) |
| グエンディーナの魔女 | natumi.exe (520,192 bytes) | keyed LEAFPACK (older generation) | RPG |
| wallpaper/html/sideB | — | — | static content, out of scope |

The premise correction matters for scope: the task framing called Aruruu
"Leaf's chess/board-game title … interactive gameplay systems beyond pure
ADV." The reality is more interesting for engine coverage: the board-game
systems are **per-game engines** that have nothing to do with the Escript VM
— the launcher literally `ESC_WINEXEC`s the subgame executables (`.\り～ぽん`
`り～ぽん.exe`, `.\リーフの塔` `TOL.exe`, `.\Routesミニシナリオ`
`Routes_mini.exe`, `.\ウィツァルネミテア戦記` `roww.exe`, `.\グエンディーナの魔女`
`natumi.exe` — five WINEXEC rows decoded from the launcher script corpus).
The ADV core and the game systems are **fully separate processes**, not a
shared engine with a game-specific layer. Onboarding implications in §6.

## 2. Generation identification: the Escript pieces

### 2.1 Routesミニシナリオ — retail Routes generation, exactly [proven]

Already established by the 2026-12-21 reversing lane (all 10 SCRIPT.PAK
members parse under the retail Routes table); re-confirmed by measurement
here. The GPL mirror `アルルゥとあそぼっ/Routesおまけシナリオ` is this game's
own engine source.

### 2.2 The launcher — its own generation variant, one byte wide [proven]

The launcher's GPL mirror (`アルルゥとあそぼっ/ランチャ`) carries its complete
`Escr.h`. Machine extraction and comparison against the leaflegacy-formats
retail Routes table:

- **The event-opcode table is byte-identical to retail Routes**: same 210
  entries, opcodes 64..273, identical names AND identical parameter-type
  signatures at every index — zero diffs across the full table
  (`evidence/aruruu-probe-0001/launcher-table.txt`). Unlike Kusari there is
  no insertion/shift/extension at all.
- **The system-instruction encoding diverges in exactly one instruction**:
  RAND (system op 5) is 4 bytes in the launcher generation versus 3 in
  retail Routes/Routes-mini. The launcher `EXEC_OprRand` reads a second byte
  parameter and calls `rndSelect(param2)` — a ranged random (`rand() % max`)
  rather than the retail raw `rand() % 65535` — because the menu uses it for
  randomization. Everything else in the system encoding is shared.
- Behavioral differences visible in the GPL diff but irrelevant to parse:
  4-digit script filenames (`%04d.sdt` vs retail `%05d.sdt`), plus
  launcher-specific event-opcode semantics in the shared numbering
  (ESC_WINEXEC shells subgame processes, ESC_HTML opens the sideB browser
  content, ESC_KABEGAMI/ESC_STAFFMODE run the wallpaper/staff windows).

Empirical proof of the one-byte-width theory: scalar-parsing the launcher's
0000.SDT under the retail table desynchronizes at the first RAND (stream
0xdeb); re-parsing with RAND width 4 consumes the **entire** 42,232-byte
instruction stream cleanly — 1,192 instructions, zero residual divergence.
The corpus: 27 distinct opcodes, dominated by the ADV core (420
ESC_SETMESSAGE2, 189 SETCHAR, 183 BC, choice machinery, 5 WINEXEC, 1 each of
HTML/KABEGAMI/STAFFMODE/STAFFROLL). Speaker-plate markup `<N…>` is pervasive
— the launcher's msgWnd implements the `<N` name-plate handler (the
bottom-window generation, like Kusari, unlike retail Routes).

### 2.3 Generation placement

```
ToHeart97 (1997)      encrypted LEAFPACK, install-time fonts        oldest
Comic Party (1999)    PAK1v2 / MES / eve.dat
Comic Party DCE       AR10 / SPT / EVS / cz10                       console line
Routes DVD (2003)     KCAPv2 / SDT retail table (210 ops)           ─┐
Aruruu launcher(2004) LAC-inner / same table, RAND+1 byte, <N>      ─┤ one family,
Aruruu Routes-mini    LAC-inner / retail table verbatim             ─┤ diverging
Kusari (2005)         LAC-inner / divergent 223-entry table         ─┘
```

The launcher is the same-family evolution: the generation branch point
between Routes DVD and Kusari. Profiles must therefore key **container
codec + opcode table + system-encoding width + script-name width**, not
just the opcode table — corroborating the reversing doc's §9 conclusion.

## 3. Format compatibility matrix (measured)

| artifact | format | existing parser result |
|---|---|---|
| disc1Data.LAC | master LAC | parses, 505 entries (extract_lac / leaflegacy_lac) |
| launcher SCRIPT.PAK | LAC-inner, zero-ring LZSS | parses; member extraction validated |
| launcher 0000.SDT | SDT, retail table + RAND-width-4 | FAILS stock parse (desync at first RAND); full clean parse with the one-byte width accommodation (1,192 instructions) |
| routesmini SCRIPT.PAK | LAC-inner | parses; 10/10 members parse under retail Routes table |
| routesmini *.SDT | SDT retail table | full clean parse, block/branch aligned |
| BGMFILE.PAK | LAC-inner, stored OGG (+ intro/loop _A/_B pairs) | parses; pairs confirm the generation's music convention |
| EVENTCG.PAK/GPARTS.PAK | LAC-inner, LGF images + AMP tone tables | parses |
| LGF images | `lgf` 24bpp 880x660 backing-canvas generation | **decode_lgf (Kusari-generation decoder) decodes cleanly** — 880x660x24 validated |
| tower scr/grp/fnt.pak | KCAPv2 (Routes retail container!) | parses with the existing KCAPv2 layer, fd0/fk0 bitmap fonts present (font14/18/26) |
| tower s*.txt scripts | plaintext markup scripting (`#M/#A/#C` commands, `<C7name>` speaker tags, `#p`, `@end`) | no parser exists — completely different script paradigm |
| riipon *.ar1 | AR10 archives (ar10 magic, XOR members) | **existing parse_ar10_archive/extract_ar10_member extract cleanly** (text.ar1 36/36 members) |
| riipon *.cz2 | `cz20` magic, cz10-family frame table | structurally cz10-kin (u32 frame count, 16-byte rows, w/h/channels same positions) but row compression diverges — decode-as-cz10 fails at row control 255. Small real format gap. |
| riipon *.sd | plain Ogg Vorbis | plays through the existing audio path |
| riipon aru*.bin scripts | compiled dialogue structure (u16 op + speaker-name CP932 + text rows, visible plaintext) | no parser exists; structurally simple, format undocumented |
| witsarunemitea *.a | custom container magic `1e af` + u16 count + fixed records | no parser; undocumented |
| guendina scn/sys.pak | keyed LEAFPACK | fails the ToHeart renewal key — different keying or generation (regression-irrelevant: `SoftWare\Leaf\` registry confirms Leaf-published) |

## 4. Execution probe (measured)

Tooling: `crates/leaflegacy-vm/examples/aruruu_boot_probe.rs` /
`aruruu_boot_deep.rs` — measurement harnesses driving the stock headless VM
through `KcapScriptProvider::open_with_profile` (existing public interface;
no engine changes). The boot CLI's hardcoded initial-script lookup `00000`
(5-digit retail-Routes convention) does not match the Aruruu generation's
4-digit member names, so the measurement used a repacked copy of the
Routes-mini SCRIPT.PAK with member `0000.SDT` renamed `00000.SDT`
(index-only rewrite, payloads byte-verbatim) — a probe artifact, not game
data modification.

**First-message boot** (`evidence/aruruu-probe-0001/boot-first-message.json`):
outcome `first-message` in 6 instructions — the opening line 「　フーーーーッ……
俺は小さくため息をついた。」 decoded byte-exactly (cp932 sha256 recorded),
opcode sequence B/BC/M/SETTIMEMODE/SETMESSAGE2 exactly as the retail
generation choreographs.

**Deep boot** (`evidence/aruruu-probe-0001/boot-deep.json`):
outcome **`end`** — the *entire* main scenario executes headlessly to
completion: 1,321 instructions, 5 script loads chaining 00000 through
0004.SDT, 853 ESC_SETMESSAGE2 rows, 20 distinct event opcodes exercised
(ADDMESSAGE2, B, BC, C, CR, CW, LOADSCRIPT, M, MS, S, SE, SETCHAR, SETSHAKE,
SETTIMEBACK, SETTIMEMODE, SETTITLE, STAFFROLL, V, WAITFRAME). Zero parse or
dispatch failures. This is the ADV narrative core of the Aruruu generation
executing end-to-end with the existing engine, fast-forwarded as the
headless model always does.

The launcher boot itself does not execute today — blocked exactly at the
parse layer by the RAND width (§2.2), which makes it a precise measurement
of the gap rather than an unknown.

**Auto-detection gap measured**: the LAC container default profile is
Kusari (`open_with_profile(None)` → Kusari for LAC). For Aruruu-generation
LAC archives that default is wrong — the routesmini corpus needs the Routes
table — so profile detection cannot key on container magic alone. Any real
onboarding needs explicit per-game profile selection, corroborating the
runtime plan's "explicit game/profile argument rather than
archive-sniffing" design.

## 5. What the board-game systems imply for engine scope

The probe's central architectural finding: **there is no shared board-game
layer inside the Escript engine at all.** The game systems are five separate
executables in five separate technology stacks; the launcher communicates
with them by process execution (WINEXEC) and they exit back to the shell.
Whatever shared lineage exists is asset-format level (LGF images,
fd0/fk0 fonts in the tower, the cz family in riipon, LEAFPACK lineage in
guendina), not VM level.

Consequence for leaflegacy scope: "supporting Aruruu" decomposes into
independent sub-questions rather than one engine port:

1. **The launcher shell + Routes-mini** — Escript generation-variant work,
   small (see §6). These carry the disc's framing narrative and the one
   full ADV scenario — the translation-value core.
2. **り～ぽん (mahjong)** — needs the aru*.bin dialogue format mapped
   (structurally simple), cz2 row-compression reverse engineering (small
   format gap), plus the entire mahjong game logic itself, which is a
   game-specific engine with zero Escript content. Real work; the ADV-adjacent
   text is extractable early but a runtime means reimplementing mahjong.
3. **リーフの塔** — plaintext-markup scripts (extraction-friendly!) but a
   fighting/battler game engine underneath. KCAPv2 containers and fd0/fk0
   fonts are already supported formats; the game logic is not.
4. **ウィツァルネミテア戦記** — full custom SLG stack; hardest case,
   nothing shared except lineage.
5. **グエンディーナの魔女** — older keyed-LEAFPACK generation (key recovery
   needed), RPG engine.

## 6. Onboarding verdict

**Routesミニシナリオ: supported-by-construction at the parse/headless level
today; small-gap for the interactive runtime.** Parse is proven 10/10; deep
execution reaches `end` through the entire scenario. The remaining gaps are
generation-variant mechanics, each individually small and now precisely
bounded: (a) 4-digit script-name resolution in the VM boot/LOADSCRIPT path;
(b) the `<N>` name-plate markup in presentation (already implemented for
the Kusari profile — the same msgWnd generation — so mostly composition
work); (c) bottom-window ADV presentation rather than retail Routes' NVL
(again already built for Kusari); (d) LGF event-CG/character imagery
(decoder already validates against the Kusari generation); (e) XviD AVI
playback for LEAFLOGO.AVI/movies (universally absent in leaflegacy).

**The launcher shell: small-gap.** Exactly one encoding byte (RAND width 4)
plus generation-mechanics already enumerated for routesmini, plus the
launcher-specific opcode semantics (WINEXEC semantics in a process-less
runtime is a product decision — in-suite it should navigate the game menu,
not spawn processes; HTML/KABEGAMI are optional chrome). The parse-level
proof is complete; execution measurement is blocked only at that one byte.

**The game pieces (mahjong/tower/SLG/RPG): real work, each a separate
engine onboarding.** Not Escript scope; each is its own reversing +
reimplementation program. Nothing about them blocks or complicates the
Escript pieces — they are independent executables and can be onboarded or
deferred independently. For translation-value prioritization: the launcher
narrative + Routes-mini is the complete ADV corpus (421 + ~850 message
rows measured); the subgames carry their own smaller text corpora in
formats that are extraction-amenable today (tower plaintext scripts
especially) but have no runtime story until their engines exist.

**Profile architecture consequence**: the SdtProfile enum needs to grow
beyond opcode-table selection into a generation descriptor — table +
system-encoding widths + script-name width + presentation generation
(NVL vs bottom-window). The probe measured exactly which bits diverge for
this generation, so the descriptor is evidence-bounded rather than
speculative. Auto-detection by container magic is proven insufficient.

## 7. Probe artifacts

- `crates/leaflegacy-formats/examples/aruruu_probe.rs` — SDT parse-matrix
  harness (both profiles, block alignment, opcode usage).
- `crates/leaflegacy-formats/examples/aruruu_formats.rs` — ar10/LGF/cz2
  format-probe harness.
- `crates/leaflegacy-vm/examples/aruruu_boot_probe.rs` /
  `aruruu_boot_deep.rs` — execution-probe harnesses (first-message and
  deep-boot). All four are measurement harnesses using existing public
  interfaces; they change no engine behavior.
- `evidence/aruruu-probe-0001/launcher-table.txt` — machine-extracted
  launcher opcode table (identical to retail Routes, kept as evidence).
- `evidence/aruruu-probe-0001/boot-first-message.json`,
  `boot-deep.json` — execution-probe reports.
- GPL mirror sources for the launcher/Routes-mini engines were fetched to
  the probe staging area for diffing (GPL-2.0 reference use per the plan's
  provenance rules; not committed).
