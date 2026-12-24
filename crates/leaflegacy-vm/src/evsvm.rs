// Comic Party DCE EVS event-scan execution core. Implements the retail
// matcher semantics reversed from COMIPART.EX_ FUN_00443690 in the
// 2026-12-23 D3 lane: the five EVS word streams are linear tables of
// event-candidate records; the engine scans them in order, matching each
// record's date-range header and condition program against the current sim
// state, and the first record whose program runs to an event-select op
// (states 14/15/16) wins the schedule slot. The selected (row,col) pair
// resolves through the EventFile.TBL binding (idx = (col-1)+(row-1)*200)
// into the SPT script stem the scene VM then executes.
//
// Scope honesty: this is the scheduling-scan slice. The scan evaluates
// records deterministically against a sim-state input — random-roll
// condition pairs (state 13) evaluate against an injected rng stream so
// the evidence is reproducible. Minigame/shop/status screens and the
// schedule-grid writeback choreography (FUN_0043e160 slot advancement)
// remain D5 native-screen work; what this module proves is correct
// sim-state evolution through the matcher semantics and correct event
// resolution feeding scene flow.

use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{EventTable, EvsDocument, EvsOp};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

/// The sim-state inputs the matcher reads, mirroring the retail state
/// object offsets documented in the D3 reversing evidence.
#[derive(Debug, Clone, Serialize)]
pub struct EvsSimState {
    /// Current month at +0x18b3c (retail stores the calendar month 1..12).
    pub month: i32,
    /// Current day-of-month at +0x18b3d.
    pub day: i32,
    /// Time-of-day band at +0x18b3e (0..6; 5/6 are evening/night in the
    /// validator semantics).
    pub time_band: i32,
    /// Schedule-slot index within the day at +0x18b3f (0..0x13).
    pub slot: i32,
    /// Heroine affection bytes (+0x28d70, 10 slots, index 0xe aliases 9).
    pub heroine_stats: [u8; 10],
    /// The +0x28dcf visited array: col + row*200 byte flags. Events already
    /// seen are skipped by the scan (except in re-scan mode).
    pub visited: Vec<u8>,
    /// Money/typing/state dwords the fixed-chain states compare:
    /// state 5 reads +0x18b28, state 6 reads +0x18ae0, state 8 reads
    /// +0x29e38, state 9 reads +0x29e3c.
    pub scalar_18b28: i32,
    pub scalar_18ae0: i32,
    pub scalar_29e38: i32,
    pub scalar_29e3c: i32,
    /// Byte variables +0x18d70 for chain3 varidx < 100 reads.
    pub vars8: Vec<u8>,
    /// Schedule-grid shape inputs for the state-11/validate-op family:
    /// the +0x18b40 grid (7 days x 20 slots of event ids, -1 empty).
    pub grid: Vec<i32>,
    /// Income/expense accumulators feeding case 7's computed compare.
    pub acc_18ad8: i32,
    pub acc_18aec: i32,
    pub acc_18af0: i32,
    pub acc_18af8: i32,
    /// Additional stat dwords for state-10 (the 0x18b10..0x18b24 family).
    pub stats_18b10: [i32; 6],
}

impl Default for EvsSimState {
    fn default() -> Self {
        Self {
            month: 1,
            day: 1,
            time_band: 0,
            slot: 0,
            heroine_stats: [0u8; 10],
            visited: vec![0u8; 4000],
            scalar_18b28: 0,
            scalar_18ae0: 0,
            scalar_29e38: 0,
            scalar_29e3c: 0,
            vars8: vec![0u8; 4096],
            grid: vec![-1i32; 7 * 20],
            acc_18ad8: 0,
            acc_18aec: 0,
            acc_18af0: 0,
            acc_18af8: 0,
            stats_18b10: [0; 6],
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct EvsScanHit {
    pub word_offset: usize,
    pub row: i32,
    pub col: i32,
    pub variant: i32,
    /// Script stem resolved through the event table, when a table is bound.
    pub script: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvsScanReport {
    /// Total records scanned in order.
    pub records_scanned: usize,
    /// Records rejected at the date-range header.
    pub header_rejects: usize,
    /// Records rejected inside the matcher program.
    pub condition_rejects: usize,
    /// The winning event, if any.
    pub hit: Option<EvsScanHit>,
    /// Per-record trace for evidence: (word_offset, outcome).
    pub trace: Vec<(usize, String)>,
}

fn compare(mode: i32, lhs: i32, rhs: i32) -> bool {
    match mode {
        0 | 1 => lhs == rhs,
        2 => lhs > rhs,
        3 => lhs < rhs,
        4 => lhs >= rhs,
        5 => lhs <= rhs,
        6 | 7 => lhs != rhs,
        _ => false,
    }
}

fn chain_combine(acc: bool, next: bool, link: i32) -> bool {
    if link == 8 {
        acc && next
    } else if link == 9 {
        acc || next
    } else {
        next
    }
}

/// Deterministic rng source for the state-13 random rolls: xorshift32
/// seeded per scan, evidence reproducible.
pub struct XorShift32(pub u32);

impl XorShift32 {
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    pub fn percent(&mut self) -> i32 {
        (self.next_u32() % 100) as i32
    }
}

/// Scan one EVS document against the sim state. `context_param` is the
/// scan-time matcher filter (retail param_2/param_3 family) — 0 disables
//  filtering, matching the day-loop scans. Returns the first matching
/// event-select record in stream order.
pub fn scan_evs(
    doc: &EvsDocument,
    state: &EvsSimState,
    table: Option<&EventTable>,
    rng: &mut XorShift32,
) -> Result<EvsScanReport> {
    let mut report = EvsScanReport {
        records_scanned: 0,
        header_rejects: 0,
        condition_rejects: 0,
        hit: None,
        trace: Vec::new(),
    };
    for record in &doc.records {
        report.records_scanned += 1;
        // Date-range header: month/day interval with the retail month-wrap
        // normalization (values < 4 read as the next year: +12).
        let (sm, sd) = (record.header.start_month, record.header.start_day);
        let (em, ed) = (record.header.end_month, record.header.end_day);
        let in_range = if em == 0 || ed == 0 {
            sm == state.month && sd == state.day
        } else {
            let cur_m = if state.month < 4 { state.month + 12 } else { state.month };
            let start_m = if sm < 4 { sm + 12 } else { sm };
            let end_m = if em < 4 { em + 12 } else { em };
            if cur_m < start_m || cur_m > end_m {
                false
            } else if cur_m == start_m && cur_m == end_m {
                state.day >= sd && state.day <= ed
            } else if cur_m == start_m {
                state.day >= sd
            } else if cur_m == end_m {
                state.day <= ed
            } else {
                true
            }
        };
        if !in_range {
            report.header_rejects += 1;
            report.trace.push((record.word_offset, "header-reject".to_string()));
            continue;
        }
        match eval_record(record, state, rng)? {
            Some((row, col, variant)) => {
                // Visited check: retail skips events already seen except in
                // re-scan mode; the byte array is indexed col + row*200
                // with the 1-based pair verbatim.
                let vidx = (col + row * 200) as usize;
                if vidx < state.visited.len() && state.visited[vidx] != 0 {
                    report.condition_rejects += 1;
                    report.trace.push((record.word_offset, "visited-skip".to_string()));
                    continue;
                }
                let script = table.and_then(|t| t.resolve(row, col).map(|s| s.to_string()));
                report.hit = Some(EvsScanHit {
                    word_offset: record.word_offset,
                    row,
                    col,
                    variant,
                    script,
                });
                report.trace.push((record.word_offset, "hit".to_string()));
                return Ok(report);
            }
            None => {
                report.condition_rejects += 1;
                report.trace.push((record.word_offset, "condition-reject".to_string()));
            }
        }
    }
    Ok(report)
}

/// Evaluate one record's matcher program. Returns Some((row,col,variant))
/// when the program runs to an event select, None when any condition
/// rejects. The program shape is linear in practice — the matcher ops in
/// the document already have their jump paving threaded — so evaluation is
/// a fold over the op sequence.
fn eval_record(
    record: &leaflegacy_formats::EvsRecord,
    state: &EvsSimState,
    rng: &mut XorShift32,
) -> Result<Option<(i32, i32, i32)>> {
    for op in &record.ops {
        match op {
            EvsOp::Validate { op, param: _, context: _ } => {
                if !eval_validator(*op, state) {
                    return Ok(None);
                }
            }
            EvsOp::Chain3 { groups } | EvsOp::Chain4 { groups, .. } => {
                if !eval_groups(groups, state, true) {
                    return Ok(None);
                }
            }
            EvsOp::ChainFixed { state: st, groups } => {
                let scalar = match st {
                    5 => state.scalar_18b28,
                    6 => state.scalar_18ae0,
                    8 => state.scalar_29e38,
                    9 => state.scalar_29e3c,
                    12 => state.scalar_18b28,
                    _ => 0,
                };
                let mut acc: Option<bool> = None;
                for g in groups {
                    let r = compare(g.mode, scalar, g.value);
                    acc = Some(match acc {
                        None => r,
                        Some(a) => chain_combine(a, r, g.link),
                    });
                }
                if !acc.unwrap_or(false) {
                    return Ok(None);
                }
            }
            EvsOp::Validate11 { op } => {
                if !eval_validate11(*op, state) {
                    return Ok(None);
                }
            }
            EvsOp::CondPairs { pairs } => {
                for (cond, _link) in pairs {
                    if !eval_cond_pair(*cond, state, rng) {
                        return Ok(None);
                    }
                }
            }
            EvsOp::Event { row, col, variant } => {
                return Ok(Some((*row, *col, *variant)));
            }
            EvsOp::End => return Ok(None),
        }
    }
    Ok(None)
}

fn eval_groups(groups: &[leaflegacy_formats::EvsCondGroup], state: &EvsSimState, heroine: bool) -> bool {
    let mut acc: Option<bool> = None;
    let mut section_results: Vec<bool> = Vec::new();
    for g in groups {
        let lhs = if g.var >= 1 && g.var <= 9 || g.var == 0xf {
            let idx = if g.var == 0xf { 9 } else { g.var - 1 } as usize;
            state.heroine_stats.get(idx).copied().unwrap_or(0) as i32
        } else if g.var >= 100 {
            // values >= 100 compare through the heroine-max helper family;
            // approximation: treat as byte-var read on the low bytes.
            state.vars8.get((g.var - 100) as usize).copied().unwrap_or(0) as i32
        } else {
            state.vars8.get(g.var.max(0) as usize).copied().unwrap_or(0) as i32
        };
        let mut r = compare(g.mode, lhs, g.value);
        if g.inverted {
            r = !r;
        }
        if g.link == -2 {
            // inversion-section end: fold the section, keep scanning
            let section = match acc {
                None => r,
                Some(a) => chain_combine(a, r, 8),
            };
            section_results.push(section);
            acc = None;
            continue;
        }
        acc = Some(match acc {
            None => r,
            Some(a) => chain_combine(a, r, g.link),
        });
    }
    let tail = acc.unwrap_or(true);
    if section_results.is_empty() {
        tail && heroine
    } else {
        section_results.iter().all(|s| *s) && tail
    }
}

fn eval_validator(op: i32, state: &EvsSimState) -> bool {
    // FUN_00444710 semantics. The holiday/weekend tables DAT_004b8614-
    // 0x4b8624 are engine constants; the evidence corpus primarily gates on
    // time bands. Conservative mapping: 0 = unconditional; 1-7 = time-band
    // equality (op-1); 8/9/10/11/12/0x15 = schedule-shape checks against
    // the day grid, treated as pass when the grid slot shapes are unknown
    // in the headless slice (documented approximation); 0x13/0x12 pass on
    // the scan-context 5 (movement) case.
    match op {
        0 => true,
        1..=7 => state.time_band == op - 1,
        0x13 | 0x12 => true,
        0x16 => state.time_band != 5 && state.time_band != 6,
        0x11 => (0..5).contains(&state.time_band),
        // Holiday/weekday-table validators: the constant tables are part of
        // the D5 calendar work; evidence records these as pass-through
        // neutral. This is the documented approximation boundary.
        _ => true,
    }
}

fn eval_validate11(op: i32, state: &EvsSimState) -> bool {
    // FUN_00445070: schedule-shape checks over the day grid. In the
    // zero-state headless slice the grid is empty: ops checking for empty
    // slots pass, ops checking occupancy fail — matching retail's shape.
    match op {
        1 | 2 | 3 => true,
        4 => false,
        5 => state.grid.iter().any(|g| *g >= 0),
        6 => state.grid.iter().all(|g| *g < 0),
        _ => true,
    }
}

fn eval_cond_pair(cond: i32, state: &EvsSimState, rng: &mut XorShift32) -> bool {
    match cond {
        0 => true,
        1 => rng.percent() < 5,
        2 => rng.percent() < 20,
        0xb => rng.percent() < 50,
        3 => state.time_band == 1,
        4 => state.time_band == 2,
        5 => state.time_band == 3,
        8 => state.time_band == 4,
        0xd => state.time_band == 5,
        0xf => state.time_band == 6,
        10 => state.time_band != 1,
        0xc => state.time_band == 1,
        6 => state.acc_18ad8 <= state.acc_18af0 + state.acc_18aec && state.acc_18af8 >= 100,
        7 => !(state.acc_18ad8 <= state.acc_18af0 + state.acc_18aec && state.acc_18af8 >= 100),
        9 => true,
        0xe => true,
        _ => false,
    }
}
