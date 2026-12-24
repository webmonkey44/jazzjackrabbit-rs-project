//! Simple first-fit allocator over a linear address range.

#[derive(Clone, Debug)]
pub struct Allocator {
    free: Vec<(u32, u32)>, // (base, size), sorted
    pub used: std::collections::BTreeMap<u32, u32>,
    align: u32,
}

impl Allocator {
    pub fn new(base: u32, size: u32, align: u32) -> Self {
        Allocator { free: vec![(base, size)], used: Default::default(), align }
    }
    pub fn alloc(&mut self, size: u32) -> Option<u32> {
        let size = (size.max(1) + self.align - 1) & !(self.align - 1);
        for i in 0..self.free.len() {
            let (b, s) = self.free[i];
            if s >= size {
                if s == size {
                    self.free.remove(i);
                } else {
                    self.free[i] = (b + size, s - size);
                }
                self.used.insert(b, size);
                return Some(b);
            }
        }
        None
    }
    pub fn free(&mut self, base: u32) -> bool {
        let Some(size) = self.used.remove(&base) else { return false };
        let pos = self.free.partition_point(|&(b, _)| b < base);
        self.free.insert(pos, (base, size));
        // coalesce
        let mut i = pos.saturating_sub(1);
        while i + 1 < self.free.len() {
            let (b0, s0) = self.free[i];
            let (b1, s1) = self.free[i + 1];
            if b0 + s0 == b1 {
                self.free[i] = (b0, s0 + s1);
                self.free.remove(i + 1);
            } else if i > pos {
                break;
            } else {
                i += 1;
            }
        }
        true
    }
    /// Try to resize in place (shrink always works, grow if next block free).
    pub fn resize(&mut self, base: u32, new_size: u32) -> bool {
        let new_size = (new_size.max(1) + self.align - 1) & !(self.align - 1);
        let Some(&old) = self.used.get(&base) else { return false };
        if new_size <= old {
            if new_size < old {
                self.used.insert(base, new_size);
                let pos = self.free.partition_point(|&(b, _)| b < base);
                self.free.insert(pos, (base + new_size, old - new_size));
                self.coalesce_all();
            }
            return true;
        }
        let end = base + old;
        if let Some(i) = self.free.iter().position(|&(b, _)| b == end) {
            let (b, s) = self.free[i];
            let need = new_size - old;
            if s >= need {
                if s == need { self.free.remove(i); } else { self.free[i] = (b + need, s - need); }
                self.used.insert(base, new_size);
                return true;
            }
        }
        false
    }
    fn coalesce_all(&mut self) {
        let mut i = 0;
        while i + 1 < self.free.len() {
            if self.free[i].0 + self.free[i].1 == self.free[i + 1].0 {
                self.free[i].1 += self.free[i + 1].1;
                self.free.remove(i + 1);
            } else {
                i += 1;
            }
        }
    }
    pub fn size_of(&self, base: u32) -> Option<u32> {
        self.used.get(&base).copied()
    }
    pub fn largest_free(&self) -> u32 {
        self.free.iter().map(|f| f.1).max().unwrap_or(0)
    }
    pub fn total_free(&self) -> u32 {
        self.free.iter().map(|f| f.1).sum()
    }
}
