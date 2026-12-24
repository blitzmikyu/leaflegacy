// Comic Party 1999 raising-sim state model — phase C6. The native sim
// systems reversed from Comic.exe (retail sha256 078ca1c5…) through the
// full-program Ghidra decompilation export (1,914 functions). This module
// is the execution-coherent state layer: it models the sim state the
// bytecode choreography reads and writes, at the record-vs-implement
// boundary documented in docs/leaflegacy-comic99-support.md §9.
//
// Architectural ground truth from the decompilation:
//
// - The sim is NOT a data-driven schedule-table system at the day level.
//   The day loop FUN_00408e00 is a hardcoded event-choreography tree
//   switching on DAT_0051d260 (the date/period index 0..~11) with
//   hand-coded FUN_00416600 event-viewed checks and FUN_00413830 event
//   triggers. The player-facing schedule editor exists (schedule.pak
//   artwork) but the event binding is scripted, not table-driven.
//
// - The player-visible stats live in the object block DAT_0051ea38.
//   FUN_00441960 reads DAT_0051ea38+index*4+0x1f0 — a 15+ slot dword
//   array of the raising-sim parameters (the op-451..485 compare inputs).
//   op 8/9/10/11 increment the stat dwords at +0x44/+0x48/+0x54/+0x4c
//   (clamped to 99 through FUN_00432c60); op 14/15 adjust money at +0x70
//   (clamped to 9,000,000 / 0 through FUN_00432c60/00432c90).
//
// - DAT_0051d260 is the date/period index. FUN_00420a50/00420ab0/
//   00420ad0/00420aa0 resolve it into time-of-day/season variants for
//   the bustup system; the event-choreography tree compares it against
//   hardcoded day constants. It seeds script variable 0 at event entry
//   (FUN_00413b60: +0x97518 = DAT_0051d260, +0x9751c = DAT_0051d264).
//
// - op-76/77 (EV_4C/EV_4D) are NOT sim gameplay screens. They are the
//   ADV↔sim mode-transition wipe machinery: op-76 dispatches one of
//   seven directional wipe-out animations (FUN_0044fbb0..004500b0
//   selected by the engine mode byte at interpreter+8), op-77 resets
//   the bustup/cel layer state, re-randomizes the wipe selector
//   (rng % 6), and plays the wipe-in animation. The gameplay screens
//   proper are the op-490 sub-dispatch family.
//
// Record-vs-implement discipline: the interactive native screens
// (schedule editor, status, shop, parttime — the op-490 sub-dispatch
// tree of ~50 screen classes) are recorded as invocation events, never
// reimplemented inside the VM. What IS implemented is the sim-state
// model itself: the stat/money/date state the bytecode reads through
// the compare opcodes and writes through op 8-15, because that state is
// execution-coherent — it feeds control flow.

use serde::Serialize;

/// The retail money clamp ceiling (FUN_00440610: FUN_00432c60 cap 9,000,000).
pub const COMIC99_MONEY_CAP: u32 = 9_000_000;
/// The retail stat clamp ceiling (FUN_00432c60 cap 99 for the stat family).
pub const COMIC99_STAT_CAP: u32 = 99;
/// Number of object/stat dword slots proven by FUN_00441580's scan bound.
pub const COMIC99_OBJECT_SLOTS: usize = 15;

/// The DAT_00470010 counter threshold table (7 u32s), byte-exact from the
/// retail binary: the FUN_004405e0 counter compares the object count at
/// DAT_0051ea38+0x40 against these and returns the index of the first
/// threshold strictly below it. Values: 0, 30, 500, 1000, 2000, 4000, 8000.
pub const COMIC99_COUNTER_THRESHOLDS: [u32; 7] = [0, 30, 500, 1000, 2000, 4000, 8000];

/// The DAT_0046c248 location scan table (21 entries) — the "special
/// location" set the bustup resolution scans +0x94e9c against. Byte-exact
/// from the retail binary.
pub const COMIC99_LOCATION_TABLE: [u32; 21] = [
    2, 3, 4, 5, 6, 7, 8, 44, 46, 50, 51, 54, 55, 56, 57, 58, 61, 62, 97, 98, 102,
];

/// The DAT_004727c0 schedule-pay table (16 u32s) — the op-700 money-write
/// input. Retail indexes it as `table[(schedule_slot + daytype*8) * 1]`
/// where schedule_slot is DAT_0051ebe8 (the weekend-schedule selection)
/// and daytype derives from DAT_0051eacc. Byte-exact from the retail
/// binary. The values are the parttime-job/activity pay amounts in yen.
pub const COMIC99_SCHEDULE_PAY_TABLE: [u32; 16] = [
    19500, 24300, 32500, 34800, 44600, 52000, 67600, 122900, 29200, 36500, 48700, 52200, 66900,
    78100, 101400, 184400,
];

/// Retail stat-clamp addition — FUN_00432c60. `*slot += amount`, but when
/// the result would exceed `cap`, the slot is set exactly to `cap`
/// (NOT saturated addition: the retail shape is `if cap - amount < *slot
/// { *slot = cap } else { *slot += amount }`). Returns whether the clamp
/// fired (the cap was hit).
pub fn stat_clamp_inc(slot: &mut u32, amount: u32, cap: u32) -> bool {
    if cap.saturating_sub(amount) < *slot {
        *slot = cap;
        true
    } else {
        *slot = slot.saturating_add(amount);
        false
    }
}

/// Retail stat-clamp subtraction — FUN_00432c90. `*slot -= amount`, but
/// when the result would fall below `floor`, the slot is set exactly to
/// `floor` (`if floor + amount < *slot { *slot -= amount } else {
/// *slot = floor }`). Returns whether the clamp fired.
pub fn stat_clamp_dec(slot: &mut u32, amount: u32, floor: u32) -> bool {
    if floor.saturating_add(amount) < *slot {
        *slot = slot.saturating_sub(amount);
        false
    } else {
        *slot = floor;
        true
    }
}

/// The raising-sim state the bytecode choreography interacts with. This
/// is the execution-coherent subset of the native sim: the state that
/// crosses the bytecode/native boundary through the compare opcodes
/// (reads) and op 8-15 (writes). Interactive-screen-internal state
/// (cursor positions, menu selections, animation frames) is not modeled.
#[derive(Debug, Clone, Serialize)]
pub struct Comic99SimState {
    /// DAT_0051ea38+0x1f0 object/stat dwords — the 15 raising-sim
    /// parameters the op-451..485 compare family reads. These are the
    /// heroine-affection and story-progress stats. Retail initial values
    /// come from the DAT_00470030 table (first slot 10, rest 0).
    pub objects: [u32; COMIC99_OBJECT_SLOTS],
    /// DAT_0051ea38+0x44/+0x48/+0x4c/+0x54 — the four primary stat dwords
    /// incremented by op 8/9/11/10 respectively (clamped to 99). These are
    /// the player-trained raising-sim parameters distinct from the
    /// compare-object array.
    pub stat_a: u32,
    pub stat_b: u32,
    pub stat_c: u32,
    pub stat_d: u32,
    /// DAT_0051ea38+0x70 — money, clamped to 9,000,000/0 by op 14/15.
    pub money: u32,
    /// DAT_0051ea38+0x40 — the object count input to the FUN_004405e0
    /// counter (op 480-485 compare family).
    pub object_count: u32,
    /// DAT_0051d260 — the date/period index (0..~11). Seeded into script
    /// variable 0 at event entry and compared by the event-choreography
    /// tree. Drives time-of-day/season bustup variants.
    pub date_period: u32,
    /// DAT_0051d264 — the secondary date value seeded into script var 1.
    pub date_secondary: u32,
    /// +0x94e9c — the location index the bustup resolution scans against
    /// COMIC99_LOCATION_TABLE.
    pub location: u32,
    /// DAT_0051eaa8 — the single global compare value the op 470-475
    /// family tests.
    pub compare_value: u32,
}

impl Default for Comic99SimState {
    fn default() -> Self {
        // Retail cold-start state: the DAT_00470030 init table gives
        // object slot 0 = 10 and all others 0; stats/money/date zeroed.
        let mut objects = [0u32; COMIC99_OBJECT_SLOTS];
        objects[0] = 10;
        Self {
            objects,
            stat_a: 0,
            stat_b: 0,
            stat_c: 0,
            stat_d: 0,
            money: 0,
            object_count: 0,
            date_period: 0,
            date_secondary: 0,
            location: 0,
            compare_value: 0,
        }
    }
}

impl Comic99SimState {
    /// The zeroed-sim state the C4/C5 headless lane booted with — every
    /// field zero including object slot 0 (the retail init table is NOT
    /// applied, matching the documented zeroed-sim boot model).
    pub fn zeroed() -> Self {
        Self {
            objects: [0u32; COMIC99_OBJECT_SLOTS],
            stat_a: 0,
            stat_b: 0,
            stat_c: 0,
            stat_d: 0,
            money: 0,
            object_count: 0,
            date_period: 0,
            date_secondary: 0,
            location: 0,
            compare_value: 0,
        }
    }

    /// FUN_00441960 three-way object compare: returns 0 when equal,
    /// 1 when value < object, 2 when value > object (2 - (value < obj)).
    pub fn object_compare(&self, index: u32, value: u32) -> u32 {
        let obj = self.objects.get(index as usize).copied().unwrap_or(0);
        if value == obj {
            0
        } else {
            2 - u32::from(value < obj)
        }
    }

    /// FUN_00441580 all-slots monotone scan: returns 1 when every one of
    /// the first 15 object slots is <= slot[index]'s value.
    pub fn object_scan_max(&self, index: u32) -> u32 {
        let reference = self.objects.get(index as usize).copied().unwrap_or(0);
        for slot in 0..COMIC99_OBJECT_SLOTS {
            if self.objects[slot] > reference {
                return 0;
            }
        }
        1
    }

    /// FUN_004405e0 counter: index of the first threshold-table entry
    /// strictly below the object count. Retail scans the 7-entry
    /// DAT_00470010 table; the result is the highest index whose
    /// threshold is < object_count.
    pub fn counter_value(&self) -> u32 {
        let mut result = 0u32;
        for (i, threshold) in COMIC99_COUNTER_THRESHOLDS.iter().enumerate() {
            if *threshold < self.object_count {
                result = i as u32;
            }
        }
        result
    }

    /// op-8 object mutation — FUN_00440da0: stat_a += amount clamp 99.
    /// Returns whether the clamp fired.
    pub fn op8_stat_a_inc(&mut self, amount: u32) -> bool {
        stat_clamp_inc(&mut self.stat_a, amount, COMIC99_STAT_CAP)
    }

    /// op-9 object mutation — FUN_00440e20: stat_b += amount clamp 99.
    pub fn op9_stat_b_inc(&mut self, amount: u32) -> bool {
        stat_clamp_inc(&mut self.stat_b, amount, COMIC99_STAT_CAP)
    }

    /// op-10 object mutation — FUN_00440d00: stat_c += amount clamp 99.
    pub fn op10_stat_c_inc(&mut self, amount: u32) -> bool {
        stat_clamp_inc(&mut self.stat_c, amount, COMIC99_STAT_CAP)
    }

    /// op-11 object mutation — FUN_00440e90: stat_d += amount clamp 99.
    pub fn op11_stat_d_inc(&mut self, amount: u32) -> bool {
        stat_clamp_inc(&mut self.stat_d, amount, COMIC99_STAT_CAP)
    }

    /// op-14 money increment — FUN_00440610: money += amount clamp
    /// 9,000,000.
    pub fn op14_money_inc(&mut self, amount: u32) -> bool {
        stat_clamp_inc(&mut self.money, amount, COMIC99_MONEY_CAP)
    }

    /// op-15 money decrement — FUN_00440630: money -= amount clamp 0
    /// (the retail pre-clamp: amount is first capped at the current money,
    /// then subtracted with floor 0).
    pub fn op15_money_dec(&mut self, amount: u32) -> bool {
        // FUN_00440630 first caps param at the current money value, then
        // FUN_00432c90 subtracts with floor 0.
        let capped = amount.min(self.money);
        stat_clamp_dec(&mut self.money, capped, 0)
    }

    /// Time-of-day resolution for bustup variant selection —
    /// FUN_00420a50 (character 1). Maps the date/period index to the
    /// variant: periods {0,1,5,6,7} → 1, {8,9,10,11} → 3, else 2.
    pub fn time_of_day_variant_case1(&self) -> u32 {
        match self.date_period {
            0 | 1 | 5 | 6 | 7 => 1,
            8 | 9 | 10 | 11 => 3,
            _ => 2,
        }
    }

    /// FUN_00420ab0 (character 3): date in [2,5] → 1 else 2.
    pub fn time_of_day_variant_case3(&self) -> u32 {
        if (2..=5).contains(&self.date_period) {
            1
        } else {
            2
        }
    }

    /// FUN_00420ad0 (character 4): (6 < date) + 1.
    pub fn time_of_day_variant_case4(&self) -> u32 {
        u32::from(6 < self.date_period) + 1
    }

    /// FUN_00420aa0 (character 10): 2 - (date < 6).
    pub fn time_of_day_variant_case10(&self) -> u32 {
        2 - u32::from(self.date_period < 6)
    }

    /// Whether the location is in the special-location scan table
    /// (DAT_0046c248) — the bustup-resolution scan input.
    pub fn location_is_special(&self) -> bool {
        COMIC99_LOCATION_TABLE.contains(&self.location)
    }

    /// The locflag table lookup (DAT_0046cd9c) indexed by location —
    /// byte-exact 24-entry table. Returns the flag for the location,
    /// 0 when out of range.
    pub fn location_flag(&self) -> u32 {
        const LOCFLAG: [u32; 24] = [
            0, 1, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 1, 0,
        ];
        LOCFLAG.get(self.location as usize).copied().unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_clamp_inc_exact_retail_shape() {
        // FUN_00432c60: if cap - amount < *slot → cap, else += amount.
        let mut slot = 95u32;
        assert!(!stat_clamp_inc(&mut slot, 3, 99)); // 95+3=98, no clamp
        assert_eq!(slot, 98);
        assert!(stat_clamp_inc(&mut slot, 3, 99)); // 99-3=96 < 98 → cap
        assert_eq!(slot, 99);
        // Exact boundary: cap - amount == slot → += amount (not clamp).
        let mut s2 = 90u32;
        assert!(!stat_clamp_inc(&mut s2, 9, 99)); // 99-9=90 == 90 → += 9
        assert_eq!(s2, 99);
    }

    #[test]
    fn stat_clamp_dec_exact_retail_shape() {
        let mut slot = 5u32;
        assert!(stat_clamp_dec(&mut slot, 10, 0)); // 0+10 < 5 false → floor
        assert_eq!(slot, 0);
        let mut s2 = 50u32;
        assert!(!stat_clamp_dec(&mut s2, 10, 0));
        assert_eq!(s2, 40);
    }

    #[test]
    fn money_cap_is_9m() {
        let mut sim = Comic99SimState::default();
        sim.money = 8_999_999;
        assert!(sim.op14_money_inc(5));
        assert_eq!(sim.money, 9_000_000);
    }

    #[test]
    fn money_dec_caps_at_current() {
        let mut sim = Comic99SimState::default();
        sim.money = 100;
        sim.op15_money_dec(250);
        assert_eq!(sim.money, 0);
    }

    #[test]
    fn object_compare_three_way() {
        let mut sim = Comic99SimState::zeroed();
        sim.objects[3] = 50;
        assert_eq!(sim.object_compare(3, 50), 0); // equal
        assert_eq!(sim.object_compare(3, 30), 1); // value < obj
        assert_eq!(sim.object_compare(3, 70), 2); // value > obj
    }

    #[test]
    fn counter_thresholds_exact() {
        let mut sim = Comic99SimState::zeroed();
        assert_eq!(sim.counter_value(), 0);
        sim.object_count = 31;
        assert_eq!(sim.counter_value(), 1); // 30 < 31, 500 not
        sim.object_count = 8001;
        assert_eq!(sim.counter_value(), 6); // all below
    }

    #[test]
    fn default_applies_init_table() {
        let sim = Comic99SimState::default();
        assert_eq!(sim.objects[0], 10);
        assert_eq!(sim.objects[1], 0);
        let z = Comic99SimState::zeroed();
        assert_eq!(z.objects[0], 0);
    }

    #[test]
    fn time_of_day_variants() {
        let mut sim = Comic99SimState::zeroed();
        sim.date_period = 0;
        assert_eq!(sim.time_of_day_variant_case1(), 1);
        sim.date_period = 8;
        assert_eq!(sim.time_of_day_variant_case1(), 3);
        sim.date_period = 3;
        assert_eq!(sim.time_of_day_variant_case1(), 2);
        assert_eq!(sim.time_of_day_variant_case3(), 1); // 3 in [2,5]
        sim.date_period = 7;
        assert_eq!(sim.time_of_day_variant_case4(), 2); // 6 < 7
        assert_eq!(sim.time_of_day_variant_case10(), 2); // 2 - (7<6)=2-0=2
        sim.date_period = 3;
        assert_eq!(sim.time_of_day_variant_case10(), 1); // 2 - (3<6)=2-1=1
    }

    #[test]
    fn location_special_scan() {
        let mut sim = Comic99SimState::zeroed();
        sim.location = 2;
        assert!(sim.location_is_special());
        sim.location = 9;
        assert!(!sim.location_is_special());
    }
}
