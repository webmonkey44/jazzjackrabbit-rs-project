//! `CResampler` (soundlib/Resampler.h, Tables.cpp): the interpolation tables. Only what the integer mixer of
//! libopenmpt uses: the cubic spline LUT, and the three Kaiser windowed sinc tables (SINC8LP).

pub const SINC_WIDTH: usize = 8;
pub const SINC_PHASES_BITS: u32 = 12;
pub const SINC_PHASES: usize = 1 << SINC_PHASES_BITS;
pub const SINC_MASK: u32 = (SINC_PHASES - 1) as u32;
pub const SINC_QUANTSHIFT: u32 = 15;

/// `Izero()`: Bessel function by series approximation
fn izero(y: f64) -> f64 {
    let (mut s, mut ds, mut d) = (1.0f64, 1.0f64, 0.0f64);
    loop {
        d += 2.0;
        ds = ds * (y * y) / (d * d);
        s += ds;
        if ds <= 1e-7 * s {
            return s;
        }
    }
}

/// `getsinc()`
fn getsinc(beta: f64, mut cutoff: f64) -> Vec<i16> {
    if cutoff >= 0.999 {
        cutoff = 0.999;
    }
    let izero_beta = izero(beta);
    let k_pi = 4.0 * 1.0f64.atan() * cutoff;
    let mut out = Vec::with_capacity(8 * SINC_PHASES);
    for isrc in 0..8 * SINC_PHASES as i32 {
        let ix = 7 - (isrc & 7);
        let ix = ix * SINC_PHASES as i32 + (isrc >> 3);
        let fsinc = if ix == 4 * SINC_PHASES as i32 {
            1.0
        } else {
            let x = (ix - 4 * SINC_PHASES as i32) as f64 * (1.0 / SINC_PHASES as f64);
            let x_pi = x * k_pi;
            x_pi.sin() * izero(beta * (1.0 - x * x * (1.0 / 16.0)).sqrt()) / (izero_beta * x_pi)
        };
        let coeff = fsinc * cutoff;
        out.push((coeff * (1 << SINC_QUANTSHIFT) as f64).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16);
    }
    out
}

#[derive(Clone)]
pub struct Resampler {
    pub kaiser_sinc: Vec<i16>,
    pub downsample_13x: Vec<i16>,
    pub downsample_2x: Vec<i16>,
}

impl Default for Resampler {
    fn default() -> Self {
        Resampler { kaiser_sinc: getsinc(9.6377, 0.97), downsample_13x: getsinc(8.5, 0.5), downsample_2x: getsinc(2.7625, 0.425) }
    }
}
