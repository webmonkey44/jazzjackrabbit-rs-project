//! `Fastmix.cpp`, `MixerLoops.cpp` (StereoFill / EndChannelOfs), `IntMixer.h` / `MixerInterface.h`: the integer
//! mixer. Only the mix functions libopenmpt's default settings can reach are ported in full (nearest, linear,
//! polyphase SINC8LP; mono/stereo; 8/16 bit; resonant filter; volume ramping). Cubic, FIR and Amiga BLEP
//! fall back to the polyphase resampler. Reverb, rear channels and plugins are not supported (all off by
//! default in libopenmpt).

use crate::behaviour::*;
use crate::resampler::*;
use crate::sndfile::*;
use crate::types::*;

const OFSDECAYSHIFT: u32 = 8;
const OFSDECAYMASK: i32 = 0xFF;
const MIXING_FILTER_PREAMP: i32 = 256;

#[inline(always)]
fn ofs_decay(ofs: i32) -> i32 {
    // Equivalent to int x = (ofs + (ofs > 0 ? 255 : -255)) / 256;
    (ofs.wrapping_add(ofs.wrapping_neg() >> 31 & OFSDECAYMASK)) >> OFSDECAYSHIFT
}

/// `StereoFill()`
pub fn stereo_fill(buf: &mut [i32], n: usize, rofs: &mut i32, lofs: &mut i32) {
    if *rofs == 0 && *lofs == 0 {
        buf[..n * 2].fill(0);
        return;
    }
    for i in 0..n {
        let x_r = ofs_decay(*rofs);
        let x_l = ofs_decay(*lofs);
        *rofs -= x_r;
        *lofs -= x_l;
        buf[i * 2] = *rofs;
        buf[i * 2 + 1] = *lofs;
    }
}

/// `EndChannelOfs()`
pub fn end_channel_ofs(chn: &mut ModChannel, buf: &mut [i32], n: usize) {
    let mut rofs = chn.n_r_ofs;
    let mut lofs = chn.n_l_ofs;
    if rofs == 0 && lofs == 0 {
        return;
    }
    for i in 0..n {
        let x_r = ofs_decay(rofs);
        let x_l = ofs_decay(lofs);
        rofs -= x_r;
        lofs -= x_l;
        buf[i * 2] = buf[i * 2].wrapping_add(rofs);
        buf[i * 2 + 1] = buf[i * 2 + 1].wrapping_add(lofs);
    }
    chn.n_r_ofs = rofs;
    chn.n_l_ofs = lofs;
}

/// `DistanceToBufferLength()`
#[inline]
fn distance_to_buffer_length(from: SamplePosition, to: SamplePosition, inc: SamplePosition) -> u32 {
    ((to.0 - from.0 - 1) / inc.0) as u32 + 1
}

/// `MixLoopState`
struct MixLoopState {
    sample_pointer: Option<SamplePtr>,
    lookahead_pointer: Option<SamplePtr>,
    lookahead_start: u32,
    max_samples: u32,
    it_ping_pong_diff: u32,
    precise_ping_pong_loops: bool,
}

impl MixLoopState {
    fn new(it_ping_pong: bool, imprecise: bool, chn: &ModChannel, smp: Option<&ModSample>) -> Self {
        let mut s = MixLoopState {
            sample_pointer: None,
            lookahead_pointer: None,
            lookahead_start: 0,
            max_samples: 0,
            it_ping_pong_diff: if it_ping_pong { 1 } else { 0 },
            precise_ping_pong_loops: !imprecise,
        };
        if chn.p_current_sample.is_none() {
            return s;
        }
        s.update_lookahead_pointers(chn, smp);
        let mut increment = chn.increment;
        if increment.is_negative() {
            increment.negate();
        }
        s.max_samples = 16384u32 / increment.uint().wrapping_add(1);
        if s.max_samples < 2 {
            s.max_samples = 2;
        }
        s
    }

    fn update_lookahead_pointers(&mut self, chn: &ModChannel, smp: Option<&ModSample>) {
        self.sample_pointer = chn.p_current_sample;
        self.lookahead_pointer = None;
        let Some(sp) = self.sample_pointer else { return };
        let ilbs = INTERPOLATION_LOOKAHEAD_BUFFER_SIZE;
        if chn.n_loop_end < ilbs {
            self.lookahead_start = chn.n_loop_start;
        } else {
            self.lookahead_start = chn.n_loop_start.max(chn.n_loop_end - ilbs);
        }
        let Some(smp) = smp else { return };
        if chn.dw_flags & CHN_LOOP != 0 && chn.resampling_mode != SRCMODE_NEAREST {
            let in_sustain = (chn.dw_flags & (CHN_LOOP | CHN_KEYOFF)) == CHN_LOOP
                && smp.u_flags & CHN_SUSTAINLOOP != 0
                && chn.n_loop_start == smp.n_sustain_start
                && chn.n_loop_end == smp.n_sustain_end;
            if in_sustain || chn.n_loop_end == smp.n_loop_end {
                let mut ofs = (3 * ilbs).wrapping_add(smp.n_length).wrapping_sub(chn.n_loop_end);
                if in_sustain {
                    ofs = ofs.wrapping_add(4 * ilbs);
                }
                self.lookahead_pointer =
                    Some(SamplePtr { sample: sp.sample, offset: sp.offset + ofs as isize * smp.bytes_per_sample() as isize });
            }
        }
    }

    fn get_sample_count(&self, chn: &mut ModChannel, mut n_samples: u32, bps: u32) -> u32 {
        let n_loop_start: i32 = if chn.dw_flags & CHN_LOOP != 0 { chn.n_loop_start as i32 } else { 0 };
        let mut n_inc = chn.increment;
        if n_samples == 0 || n_inc.is_zero() || chn.n_length == 0 || self.sample_pointer.is_none() {
            return 0;
        }
        chn.p_current_sample = self.sample_pointer;
        let len = chn.n_length;

        if chn.position.int() < n_loop_start {
            if n_inc.is_negative() {
                chn.position = SamplePosition::new(n_loop_start.wrapping_add(n_loop_start), 0) - chn.position;
                if chn.position.int() < n_loop_start
                    || chn.position.uint() >= (n_loop_start as u32).wrapping_add(len) / 2
                {
                    chn.position.set(n_loop_start, 0);
                }
                if chn.dw_flags & CHN_PINGPONGLOOP != 0 {
                    chn.dw_flags &= !CHN_PINGPONGFLAG;
                    n_inc.negate();
                    chn.increment = n_inc;
                } else {
                    chn.position.set_int(len as i32 - 1);
                }
                if chn.dw_flags & CHN_LOOP == 0 || chn.position.uint() >= len {
                    chn.position.set(len as i32, 0);
                    return 0;
                }
            } else if chn.position.int() < 0 {
                chn.position.set_int(0);
            }
        } else if chn.position.uint() >= len {
            if chn.dw_flags & CHN_LOOP == 0 {
                return 0;
            }
            if chn.dw_flags & CHN_PINGPONGLOOP != 0 {
                if n_inc.is_positive() {
                    n_inc.negate();
                    chn.increment = n_inc;
                }
                chn.dw_flags |= CHN_PINGPONGFLAG;
                if self.precise_ping_pong_loops {
                    let overshoot = chn.position - SamplePosition::new(len as i32, 0);
                    let loop_length =
                        chn.n_loop_end.wrapping_sub(chn.n_loop_start).wrapping_sub(self.it_ping_pong_diff);
                    if overshoot.uint() < loop_length {
                        chn.position = SamplePosition::new(len.wrapping_sub(self.it_ping_pong_diff) as i32, 0) - overshoot;
                    } else {
                        chn.position = SamplePosition::new(chn.n_loop_start as i32, 0);
                    }
                } else {
                    let inv_fract = chn.position.inverted_fract();
                    chn.position = SamplePosition::new(
                        (len as i32)
                            .wrapping_sub(chn.position.int().wrapping_sub(len as i32))
                            .wrapping_sub(inv_fract.int()),
                        inv_fract.fract(),
                    );
                    if chn.position.uint() <= chn.n_loop_start || chn.position.uint() >= len {
                        chn.position.set_int(len.wrapping_sub(len.min(self.it_ping_pong_diff + 1)) as i32);
                    }
                }
            } else {
                if n_inc.is_negative() {
                    n_inc.negate();
                    chn.increment = n_inc;
                }
                chn.position = chn.position + SamplePosition::new((n_loop_start as u32).wrapping_sub(len) as i32, 0);
                chn.dw_flags |= CHN_WRAPPED_LOOP;
            }
        }

        let n_pos = chn.position;
        if n_pos.int() < n_loop_start && (n_pos.is_negative() || n_inc.is_negative()) {
            return 0;
        }
        if n_pos.is_negative() || n_pos.uint() >= len {
            return 0;
        }
        let mut n_smp_count = n_samples;
        let mut n_inv = n_inc;
        if n_inc.is_negative() {
            n_inv.negate();
        }
        n_samples = n_samples.min(self.max_samples);
        let inc_samples = SamplePosition(n_inc.0.wrapping_mul(n_samples as i64 - 1));
        let n_pos_dest = (n_pos + inc_samples).int();
        let n_pos_int = n_pos.uint();
        let is_at_loop_start = n_pos_int >= chn.n_loop_start
            && n_pos_int < chn.n_loop_start.wrapping_add(INTERPOLATION_LOOKAHEAD_BUFFER_SIZE);
        if !is_at_loop_start {
            chn.dw_flags &= !CHN_WRAPPED_LOOP;
        }

        let mut check_dest = true;
        if let Some(la) = self.lookahead_pointer {
            if n_pos.uint() >= self.lookahead_start {
                if n_inc.is_negative() {
                    n_smp_count = distance_to_buffer_length(SamplePosition::new(self.lookahead_start as i32, 0), n_pos, n_inv);
                } else {
                    n_smp_count = distance_to_buffer_length(n_pos, SamplePosition::new(chn.n_loop_end as i32, 0), n_inv);
                }
                chn.p_current_sample = Some(la);
                check_dest = false;
            } else if chn.dw_flags & CHN_WRAPPED_LOOP != 0 && is_at_loop_start {
                n_smp_count = distance_to_buffer_length(
                    n_pos,
                    SamplePosition::new(n_loop_start + INTERPOLATION_LOOKAHEAD_BUFFER_SIZE as i32, 0),
                    n_inv,
                );
                let off = chn.n_loop_end.wrapping_sub(n_loop_start as u32) as isize * bps as isize;
                chn.p_current_sample = Some(SamplePtr { sample: la.sample, offset: la.offset + off });
                check_dest = false;
            } else if n_inc.is_positive() && (n_pos_dest as u32) >= self.lookahead_start && n_smp_count > 1 {
                n_smp_count = distance_to_buffer_length(n_pos, SamplePosition::new(self.lookahead_start as i32, 0), n_inv);
                check_dest = false;
            }
        }

        if check_dest {
            if n_inc.is_negative() {
                if n_pos_dest < n_loop_start {
                    n_smp_count = distance_to_buffer_length(SamplePosition::new(n_loop_start, 0), n_pos, n_inv);
                }
            } else if n_pos_dest >= len as i32 {
                n_smp_count = distance_to_buffer_length(n_pos, SamplePosition::new(len as i32, 0), n_inv);
            }
        }

        n_smp_count.clamp(1, n_samples.max(1))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Interp {
    Nearest,
    Linear,
    Polyphase,
}

/// Reads sampling points relative to the channel's current sample pointer
struct Source<'a> {
    data: &'a [u8],
    /// byte index in `data` of the sampling point at position 0
    start: isize,
    b16: bool,
}

impl Source<'_> {
    /// `Traits::Convert(inBuffer[elem])`: element `elem` scaled to 16 bit mix precision
    #[inline(always)]
    fn get(&self, elem: isize) -> i32 {
        if self.b16 {
            let at = self.start + elem * 2;
            if at < 0 {
                return 0;
            }
            let at = at as usize;
            match self.data.get(at..at + 2) {
                Some(b) => i16::from_le_bytes([b[0], b[1]]) as i32,
                None => 0,
            }
        } else {
            let at = self.start + elem;
            if at < 0 {
                return 0;
            }
            match self.data.get(at as usize) {
                Some(&b) => (b as i8 as i32) * 256,
                None => 0,
            }
        }
    }
}

#[inline(always)]
fn clip_filter(x: i32) -> i32 {
    x.clamp(i16::MIN as i32 * 2 * MIXING_FILTER_PREAMP, i16::MAX as i32 * 2 * MIXING_FILTER_PREAMP)
}

/// `SampleLoop<Traits, Interpolation, Filter, Mix>`
#[allow(clippy::too_many_arguments)]
fn sample_loop(
    chn: &mut ModChannel,
    src: &Source,
    stereo: bool,
    interp: Interp,
    filter: bool,
    ramp: bool,
    resampler: &Resampler,
    out: &mut [i32],
    num_samples: usize,
) {
    let nc: isize = if stereo { 2 } else { 1 };
    let sinc: &[i16] = if chn.increment.0 > 0x1_3000_0000 || chn.increment.0 < -0x1_3000_0000 {
        if chn.increment.0 > 0x1_8000_0000 || chn.increment.0 < -0x1_8000_0000 {
            &resampler.downsample_2x
        } else {
            &resampler.downsample_13x
        }
    } else {
        &resampler.kaiser_sinc
    };
    let mut fy = chn.n_filter_y;
    let (a0, b0, b1, hp) = (chn.n_filter_a0 as i64, chn.n_filter_b0 as i64, chn.n_filter_b1 as i64, chn.n_filter_hp);
    let (l_vol, r_vol) = (chn.left_vol, chn.right_vol);
    let (mut l_ramp, mut r_ramp) = (chn.ramp_left_vol, chn.ramp_right_vol);
    let (l_ramp_inc, r_ramp_inc) = (chn.left_ramp, chn.right_ramp);
    let mut smp_pos = chn.position;
    let increment = chn.increment;

    for o in 0..num_samples {
        let base = smp_pos.int() as isize * nc;
        let pos_lo = smp_pos.fract();
        let mut s = [0i32; 2];
        for (i, sv) in s.iter_mut().enumerate().take(nc as usize) {
            let p = base + i as isize;
            *sv = match interp {
                Interp::Nearest => src.get(p),
                Interp::Linear => {
                    let fract = (pos_lo >> 18) as i32;
                    let a = src.get(p);
                    let b = src.get(p + nc);
                    a + (fract * (b - a)) / 16384
                }
                Interp::Polyphase => {
                    let lut = &sinc[((pos_lo >> (32 - SINC_PHASES_BITS)) & SINC_MASK) as usize * SINC_WIDTH..];
                    let mut acc = 0i32;
                    for (k, &c) in lut[..8].iter().enumerate() {
                        acc = acc.wrapping_add((c as i32).wrapping_mul(src.get(p + (k as isize - 3) * nc)));
                    }
                    acc / (1 << SINC_QUANTSHIFT)
                }
            };
        }
        if filter {
            for i in 0..nc as usize {
                let input_amp = s[i].wrapping_mul(MIXING_FILTER_PREAMP);
                let v = (input_amp as i64 * a0
                    + clip_filter(fy[i][0]) as i64 * b0
                    + clip_filter(fy[i][1]) as i64 * b1
                    + (1i64 << (MIXING_FILTER_PRECISION - 1)))
                    >> MIXING_FILTER_PRECISION;
                let v = v as i32;
                fy[i][1] = fy[i][0];
                fy[i][0] = v.wrapping_sub(input_amp & hp);
                s[i] = v / MIXING_FILTER_PREAMP;
            }
        }
        let (lv, rv) = if ramp {
            l_ramp = l_ramp.wrapping_add(l_ramp_inc);
            r_ramp = r_ramp.wrapping_add(r_ramp_inc);
            (l_ramp >> VOLUMERAMPPRECISION, r_ramp >> VOLUMERAMPPRECISION)
        } else {
            (l_vol, r_vol)
        };
        let r = if stereo { s[1] } else { s[0] };
        out[o * 2] = out[o * 2].wrapping_add(s[0].wrapping_mul(lv));
        out[o * 2 + 1] = out[o * 2 + 1].wrapping_add(r.wrapping_mul(rv));
        smp_pos = smp_pos + increment;
    }

    chn.position = smp_pos;
    if filter {
        chn.n_filter_y = fy;
    }
    if ramp {
        chn.ramp_left_vol = l_ramp;
        chn.left_vol = l_ramp >> VOLUMERAMPPRECISION;
        chn.ramp_right_vol = r_ramp;
        chn.right_vol = r_ramp >> VOLUMERAMPPRECISION;
    }
}

impl SoundFile {
    /// `CreateStereoMix()`
    pub fn create_stereo_mix(&mut self, count: usize) {
        if count == 0 {
            return;
        }
        let it_ping_pong = self.pb(kITPingPongMode);
        let imprecise = self.pb(kImprecisePingPongLoops);
        let sample_swap = self.pb(kMODSampleSwap);
        let one_shot_loops = self.pb(kMODOneShotLoops);
        let num_samples = self.m_n_samples as u32;
        let max_mix = self.m_mixer_settings.max_mix_channels;
        let n_mix_channels = self.m_n_mix_channels as usize;
        let trace = self.trace;
        if trace {
            eprintln!("C {}", count);
        }

        let SoundFile { m_ps, samples, m_resampler, mix_sound_buffer, m_dry_l_ofs_vol, m_dry_r_ofs_vol, .. } = self;
        stereo_fill(mix_sound_buffer, count, m_dry_r_ofs_vol, m_dry_l_ofs_vol);

        let mut nchmixed = 0u32;
        for n_chn in 0..n_mix_channels {
            let ci = m_ps.chn_mix[n_chn] as usize;
            let chn = &mut m_ps.chn[ci];
            if chn.p_current_sample.is_none() && chn.n_l_ofs == 0 && chn.n_r_ofs == 0 {
                continue;
            }
            if trace {
                eprintln!(
                    "M {} pos {:x} inc {:x} vol {} {} new {} {} ramp {} fl {:x} len {} {} {} rm {} per {} rv {}",
                    ci, chn.position.0 as u64, chn.increment.0 as u64, chn.left_vol, chn.right_vol, chn.new_left_vol, chn.new_right_vol, chn.n_ramp_length,
                    chn.dw_flags, chn.n_length, chn.n_loop_start, chn.n_loop_end, chn.resampling_mode, chn.n_period, chn.n_real_volume
                );
            }
            let interp = match chn.resampling_mode {
                SRCMODE_NEAREST => Interp::Nearest,
                SRCMODE_LINEAR => Interp::Linear,
                _ => Interp::Polyphase,
            };
            // C++ picks the mix function once per channel (functionNdx), so a mid-buffer
            // sample swap keeps the previous sample's format flags.
            let fn_b16 = chn.dw_flags & CHN_16BIT != 0;
            let fn_stereo = chn.dw_flags & CHN_STEREO != 0;
            let fn_filter = chn.dw_flags & CHN_FILTER != 0;
            let mut pbuf = 0usize;

            if chn.is_paused {
                end_channel_ofs(chn, &mut mix_sound_buffer[..], count);
                *m_dry_r_ofs_vol += chn.n_r_ofs;
                *m_dry_l_ofs_vol += chn.n_l_ofs;
                chn.n_r_ofs = 0;
                chn.n_l_ofs = 0;
                continue;
            }

            let mut state =
                MixLoopState::new(it_ping_pong, imprecise, chn, chn.p_mod_sample.map(|i| &samples[i as usize]));
            let mut naddmix = 0u32;
            let mut nsamples = count as i32;
            loop {
                let mut nrampsamples = nsamples as u32;
                if chn.n_ramp_length > 0 && nrampsamples > chn.n_ramp_length {
                    nrampsamples = chn.n_ramp_length;
                }
                let bps = chn.p_mod_sample.map(|i| samples[i as usize].bytes_per_sample()).unwrap_or(1);
                let n_smp_count = state.get_sample_count(chn, nrampsamples, bps);
                if n_smp_count == 0 {
                    chn.p_current_sample = None;
                    chn.n_length = 0;
                    chn.position = SamplePosition(0);
                    chn.n_ramp_length = 0;
                    end_channel_ofs(chn, &mut mix_sound_buffer[pbuf..], nsamples as usize);
                    *m_dry_r_ofs_vol += chn.n_r_ofs;
                    *m_dry_l_ofs_vol += chn.n_l_ofs;
                    chn.n_r_ofs = 0;
                    chn.n_l_ofs = 0;
                    chn.dw_flags &= !CHN_PINGPONGFLAG;
                    break;
                }
                let cnt = n_smp_count as usize;
                if nchmixed >= max_mix || (chn.n_ramp_length == 0 && (chn.left_vol | chn.right_vol) == 0) {
                    chn.position = SamplePosition(chn.position.0.wrapping_add(chn.increment.0.wrapping_mul(cnt as i64)));
                    chn.n_r_ofs = 0;
                    chn.n_l_ofs = 0;
                    if trace {
                        eprintln!("Z {} pos {:x}", cnt, chn.position.0 as u64);
                    }
                    pbuf += cnt * 2;
                    naddmix = 0;
                } else {
                    let end = pbuf + cnt * 2;
                    chn.n_r_ofs = mix_sound_buffer[end - 2].wrapping_neg();
                    chn.n_l_ofs = mix_sound_buffer[end - 1].wrapping_neg();
                    let ptr = chn.p_current_sample.unwrap();
                    let smp = &samples[ptr.sample as usize];
                    let src = Source {
                        data: &smp.data,
                        start: smp.base as isize + ptr.offset,
                        b16: fn_b16,
                    };
                    let stereo = fn_stereo;
                    let filter = fn_filter;
                    let ramp = chn.n_ramp_length != 0;
                    sample_loop(chn, &src, stereo, interp, filter, ramp, m_resampler, &mut mix_sound_buffer[pbuf..end], cnt);
                    chn.n_r_ofs = chn.n_r_ofs.wrapping_add(mix_sound_buffer[end - 2]);
                    chn.n_l_ofs = chn.n_l_ofs.wrapping_add(mix_sound_buffer[end - 1]);
                    if trace {
                        let mut h = 0u64;
                        for &v in &mix_sound_buffer[pbuf..end] {
                            h = h.wrapping_mul(31).wrapping_add(v as i64 as u64);
                        }
                        eprintln!("H {:x}", h);
                    }
                    if trace {
                        eprintln!("X {} pos {:x} fl {:x} ofs {} {}", cnt, chn.position.0 as u64, chn.dw_flags, chn.n_r_ofs, chn.n_l_ofs);
                    }
                    pbuf = end;
                    naddmix = 1;
                }
                nsamples -= n_smp_count as i32;
                if chn.n_ramp_length != 0 {
                    if chn.n_ramp_length <= n_smp_count {
                        chn.n_ramp_length = 0;
                        chn.left_vol = chn.new_left_vol;
                        chn.right_vol = chn.new_right_vol;
                        chn.right_ramp = 0;
                        chn.left_ramp = 0;
                        if chn.dw_flags & CHN_NOTEFADE != 0 && chn.n_fade_out_vol == 0 {
                            chn.n_length = 0;
                            chn.p_current_sample = None;
                        }
                    } else {
                        chn.n_ramp_length -= n_smp_count;
                    }
                }

                let past_loop_end = chn.position.uint() >= chn.n_loop_end && chn.dw_flags & CHN_LOOP != 0;
                let past_sample_end = chn.position.uint() >= chn.n_length
                    && chn.dw_flags & CHN_LOOP == 0
                    && chn.n_length != 0
                    && chn.n_master_chn == 0;
                let do_sample_swap = sample_swap
                    && chn.n_new_ins != 0
                    && (chn.n_new_ins as u32) <= num_samples
                    && chn.p_mod_sample != Some(chn.n_new_ins as u16);
                if (past_loop_end || past_sample_end) && do_sample_swap {
                    let si = chn.n_new_ins as u16;
                    let smp = &samples[si as usize];
                    chn.p_mod_sample = Some(si);
                    chn.p_current_sample =
                        if smp.has_sample_data() { Some(SamplePtr { sample: si, offset: 0 }) } else { None };
                    chn.dw_flags = (chn.dw_flags & CHN_CHANNELFLAGS) | smp.u_flags;
                    chn.n_length = if smp.u_flags & CHN_LOOP != 0 { smp.n_loop_end } else { 0 };
                    chn.n_loop_start = smp.n_loop_start;
                    chn.n_loop_end = smp.n_loop_end;
                    chn.position.set_int(chn.n_loop_start as i32);
                    state.update_lookahead_pointers(chn, Some(smp));
                    if chn.p_current_sample.is_none() {
                        break;
                    }
                } else if past_loop_end && !do_sample_swap && one_shot_loops && chn.n_loop_start == 0 {
                    chn.position.set_int(0);
                    let le = chn.p_mod_sample.map(|i| samples[i as usize].n_loop_end).unwrap_or(0);
                    chn.n_loop_end = le;
                    chn.n_length = le;
                }
                if nsamples <= 0 {
                    break;
                }
            }
            chn.p_current_sample = state.sample_pointer;
            nchmixed += naddmix;
        }
    }
}
