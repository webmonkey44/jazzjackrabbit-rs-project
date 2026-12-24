//! nCine's `RandomGenerator` (nCine/Base/Random.cpp): PCG32 (XSH RR, 64-bit state), bit for bit.
//! The game's logic and its rendering-only effects draw from one global generator, so a port has to
//! call it exactly where the C++ does, in the same order, for traces to stay the same.

/// nCine `DefaultInitState`
pub const DEFAULT_INIT_STATE: u64 = 0x853c_49e6_748f_ea9b;
/// nCine `DefaultInitSequence`
pub const DEFAULT_INIT_SEQUENCE: u64 = 0xda3e_39cb_94b9_5bdb;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RandomGenerator {
    state: u64,
    increment: u64,
}

impl RandomGenerator {
    /// `RandomGenerator(initState, initSequence)`
    pub fn new(init_state: u64, init_sequence: u64) -> Self {
        let mut r = RandomGenerator { state: 0, increment: 0 };
        r.init(init_state, init_sequence);
        r
    }

    /// The default constructor with `JAZZ2_SEED=seed` (Extended): `Init(DefaultInitState ^ seed, DefaultInitSequence)`
    pub fn with_seed(seed: u64) -> Self {
        Self::new(DEFAULT_INIT_STATE ^ seed, DEFAULT_INIT_SEQUENCE)
    }

    /// `Init()`
    pub fn init(&mut self, init_state: u64, init_sequence: u64) {
        self.state = 0;
        self.increment = (init_sequence << 1) | 1;
        self.step();
        self.state = self.state.wrapping_add(init_state);
        self.step();
    }

    /// `GetState()` (Extended): the trace prints `state >> 32`
    pub fn state(&self) -> u64 {
        self.state
    }

    fn step(&mut self) -> u32 {
        let old = self.state;
        self.state = old.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(self.increment);
        let xorshifted = (((old >> 18) ^ old) >> 27) as u32;
        let rot = (old >> 59) as u32;
        xorshifted.rotate_right(rot)
    }

    fn bounded(&mut self, bound: u32) -> u32 {
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let r = self.step();
            if r >= threshold {
                return r % bound;
            }
        }
    }

    /// `Next()`
    pub fn next_u32(&mut self) -> u32 {
        self.step()
    }

    /// `Next(min, max)`: `min <= r < max`
    pub fn next_range(&mut self, min: u32, max: u32) -> u32 {
        if min == max {
            min
        } else {
            min.wrapping_add(self.bounded(max.wrapping_sub(min)))
        }
    }

    /// `Shuffle()`: Fisher-Yates from the end, `Next(0, i + 1)` for each `i > 0`
    pub fn shuffle<T>(&mut self, data: &mut [T]) {
        for i in (1..data.len()).rev() {
            let j = self.next_range(0, i as u32 + 1) as usize;
            data.swap(i, j);
        }
    }

    /// `NextFloat()`: `ldexp(r, -32)` rounded to float
    pub fn next_float(&mut self) -> f32 {
        (self.step() as f64 * (1.0 / 4_294_967_296.0)) as f32
    }

    /// `NextFloat(min, max)`
    pub fn next_float_range(&mut self, min: f32, max: f32) -> f32 {
        min + ((self.step() as f64 * (1.0 / 4_294_967_296.0)) as f32) * (max - min)
    }

    /// `NextBool()`
    pub fn next_bool(&mut self) -> bool {
        self.bounded(2) != 0
    }

    /// `Fast(min, max)`
    pub fn fast(&mut self, min: u32, max: u32) -> u32 {
        if min == max {
            min
        } else {
            min.wrapping_add(self.step() % max.wrapping_sub(min))
        }
    }

    /// `FastFloat()`
    pub fn fast_float(&mut self) -> f32 {
        self.step() as f32 / u32::MAX as f32
    }

    /// `FastFloat(min, max)`
    pub fn fast_float_range(&mut self, min: f32, max: f32) -> f32 {
        min + (self.step() as f32 / u32::MAX as f32) * (max - min)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors from the C++ code (tools/random-vectors.cpp, the functions of nCine/Base/Random.cpp)
    #[test]
    fn matches_ncine() {
        let mut r = RandomGenerator::with_seed(1);
        let got: Vec<u32> = (0..6).map(|_| r.next_u32()).collect();
        assert_eq!(got, include!("../tests/seed1_next.in"));
        let mut r = RandomGenerator::with_seed(1);
        let got: Vec<u32> = (0..6).map(|_| r.next_range(3, 17)).collect();
        assert_eq!(got, include!("../tests/seed1_range.in"));
        let mut r = RandomGenerator::with_seed(1);
        let got: Vec<u32> = (0..4).map(|_| r.next_float().to_bits()).collect();
        assert_eq!(got, include!("../tests/seed1_float.in"));
    }
}
