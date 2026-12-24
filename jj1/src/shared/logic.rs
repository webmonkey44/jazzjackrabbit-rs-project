//! Game-logic state hashing at per-frame checkpoints.
//!
//! The simulation is tick-locked and independent of CPU speed (verified by
//! running at 20/30/45/90 ns per instruction). A few DGROUP bytes are written
//! by interrupt handlers or are stack residue and therefore depend on timing;
//! those are masked (list derived empirically with --logic-dump at several
//! CPU speeds, see tools/logicmask.py).

/// DGROUP byte ranges excluded from the logic hash (inclusive).
pub const VOLATILE: &[(usize, usize)] = &[
    (0x167a, 0x167b), // last seen tick (menu wait)
    (0x3e40, 0x3e5f), // timer ISR counters / chained vector state
];

pub fn volatile_mask() -> Vec<bool> {
    let mut m = vec![false; 0x10000];
    for &(a, b) in VOLATILE {
        for i in a..=b {
            m[i] = true;
        }
    }
    // tests/logic_mask.txt always; JAZZ_MASK_EXTRA adds a run-specific file
    // (bonus stages: tests/bonus_mask.txt). Lines: `a`, `a-b` or `a-b/step`
    // (hex, inclusive).
    let mut files = vec!["tests/logic_mask.txt".to_string()];
    if let Ok(p) = std::env::var("JAZZ_MASK_EXTRA") {
        if !p.is_empty() {
            files.push(p);
        }
    }
    for f in files {
        let Ok(extra) = std::fs::read_to_string(&f) else { continue };
        for line in extra.lines() {
            let line = line.split('#').next().unwrap().trim();
            if line.is_empty() {
                continue;
            }
            let (range, step) = line.split_once('/').unwrap_or((line, "1"));
            let (a, b) = range.split_once('-').unwrap_or((range, range));
            let a = usize::from_str_radix(a.trim(), 16).unwrap();
            let b = usize::from_str_radix(b.trim(), 16).unwrap();
            let step = usize::from_str_radix(step.trim(), 16).unwrap().max(1);
            for i in (a..=b).step_by(step) {
                m[i] = true;
            }
        }
    }
    m
}

pub fn hash_masked(d: &[u8], mask: &[bool]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for (i, &b) in d.iter().enumerate() {
        let b = if mask[i] { 0 } else { b };
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    h
}
