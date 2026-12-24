//! RowVisitor.cpp: remembers which rows (and pattern-loop states) were played, so that playback can detect the
//! end of the song.

use crate::sndfile::*;
use crate::types::*;
use std::collections::BTreeMap;

const FNV1A_BASIS: u64 = 14695981039346656037;
const FNV1A_PRIME: u64 = 1099511628211;

#[derive(Clone, Default)]
pub struct RowVisitor {
    visited_rows: Vec<Vec<bool>>,
    visited_loop_states: BTreeMap<(u16, u32), Vec<u64>>,
    rows_spent_in_loops: u32,
}

impl SoundFile {
    /// `RowVisitor::LoopState(chnState, ignoreRow)`: a hash of the active pattern loop counters
    fn loop_state(&self, ignore_row: bool) -> u64 {
        let mut hash = FNV1A_BASIS;
        if ignore_row {
            hash = (hash ^ 0xFF).wrapping_mul(FNV1A_PRIME);
        }
        for chn in 0..self.m_n_channels as usize {
            let count = self.m_ps.chn[chn].n_pattern_loop_count;
            if count != 0 {
                hash = (hash ^ chn as u64).wrapping_mul(FNV1A_PRIME);
                hash = (hash ^ count as u64).wrapping_mul(FNV1A_PRIME);
            }
        }
        hash
    }

    /// `VisitedRowsVectorSize()`
    fn visited_rows_vector_size(&self, pat: u16) -> u32 {
        if self.is_valid_pat(pat) {
            self.pattern_rows(pat)
        } else {
            1
        }
    }

    /// `RowVisitor::Initialize(reset)`
    pub fn visited_initialize(&mut self, reset: bool) {
        let mut rv = std::mem::take(&mut self.visited);
        let end_order = self.order.orders.iter().rposition(|&p| p != ModSequence::INVALID).map(|i| i + 1).unwrap_or(0);
        rv.visited_rows.resize(end_order, Vec::new());
        if reset {
            rv.visited_loop_states.clear();
            rv.rows_spent_in_loops = 0;
        }
        let nch = self.m_n_channels as usize;
        let mut visited_patterns = vec![u16::MAX; self.patterns.len()];
        let mut loop_count: Vec<u8> = Vec::new();
        for ord in 0..end_order {
            let pat = self.order.get(ord);
            let num_rows = self.visited_rows_vector_size(pat) as usize;
            let vr = &mut rv.visited_rows[ord];
            if reset {
                *vr = vec![false; num_rows];
            } else {
                vr.resize(num_rows, false);
            }
            if !self.order_is_valid_pat(ord as u16) {
                continue;
            }
            let start_row = (if reset { 0 } else { vr.len() }).min(num_rows);
            if visited_patterns[pat as usize] != u16::MAX {
                let vp = visited_patterns[pat as usize];
                let keys: Vec<u32> = rv
                    .visited_loop_states
                    .range((vp, start_row as u32)..(vp, num_rows as u32))
                    .map(|(k, _)| k.1)
                    .collect();
                for row in keys {
                    rv.visited_loop_states.insert((ord as u16, row), Vec::new());
                }
                continue;
            }
            loop_count.clear();
            loop_count.resize(nch, 0);
            for row in (start_row..num_rows).rev() {
                let mut max_loop_states: u32 = 1;
                let mut chn = 0;
                while chn < nch && max_loop_states < 16 {
                    let m = self.cell(pat, row as u32, chn as u16);
                    let mut count = loop_count[chn];
                    if (m.command == CMD_S3MCMDEX && m.param & 0xF0 == 0xB0) || (m.command == CMD_MODCMDEX && m.param & 0xF0 == 0x60) {
                        loop_count[chn] = m.param & 0x0F;
                        if loop_count[chn] != 0 {
                            count = loop_count[chn];
                        }
                    }
                    if count != 0 {
                        max_loop_states *= count as u32 + 1;
                    }
                    chn += 1;
                }
                if max_loop_states > 1 {
                    rv.visited_loop_states.insert((ord as u16, row as u32), Vec::new());
                }
            }
            if start_row == 0 {
                visited_patterns[pat as usize] = ord as u16;
            }
        }
        self.visited = rv;
    }

    /// `RowVisitor::Visit()`: marks the row as visited; true if it had been visited (in this loop state) before
    pub fn visited_visit(&mut self, ord: u16, row: u32, ignore_row: bool) -> bool {
        let o = ord as usize;
        if o >= self.order.len() || row >= self.visited_rows_vector_size(self.order.get(o)) {
            return false;
        }
        if o >= self.visited.visited_rows.len() || row as usize >= self.visited.visited_rows[o].len() {
            self.visited_initialize(false);
            if o >= self.visited.visited_rows.len() {
                return false;
            }
        }
        let new_state = self.loop_state(ignore_row);
        let rv = &mut self.visited;
        let old_had_loops = rv.visited_loop_states.get(&(ord, row)).map(|v| !v.is_empty()).unwrap_or(false);
        let new_has_loops = new_state != FNV1A_BASIS;
        let was_visited = rv.visited_rows[o][row as usize];
        if !old_had_loops && !new_has_loops && was_visited {
            return true;
        }
        if old_had_loops && rv.visited_loop_states[&(ord, row)].contains(&new_state) {
            return true;
        }
        if new_has_loops {
            rv.rows_spent_in_loops += 1;
        }
        if old_had_loops || new_has_loops {
            let e = rv.visited_loop_states.entry((ord, row)).or_default();
            if !old_had_loops && was_visited {
                e.push(FNV1A_BASIS);
            }
            e.push(new_state);
        }
        rv.visited_rows[o][row as usize] = true;
        false
    }
}
