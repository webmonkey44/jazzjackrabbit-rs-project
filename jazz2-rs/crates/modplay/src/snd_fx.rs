//! Snd_fx.cpp and Snd_flt.cpp: note, instrument and effect handling.
#![allow(clippy::collapsible_if, clippy::collapsible_else_if)]

use crate::behaviour::*;
use crate::sndfile::*;
use crate::tables::*;
use crate::types::*;

macro_rules! ch {
    ($s:ident, $n:expr) => {
        $s.m_ps.chn[$n as usize]
    };
}
pub(crate) use ch;

impl SoundFile {
    fn ins_index(&self, instr: u32) -> Option<u16> {
        if instr <= self.m_n_instruments as u32 && self.instruments[instr as usize].is_some() {
            Some(instr as u16)
        } else {
            None
        }
    }

    /// `ModChannel::HasMIDIOutput()`
    pub fn has_midi_output(&self, n: usize) -> bool {
        self.ins(ch!(self, n).p_mod_instrument).map(|i| i.has_valid_midi_channel()).unwrap_or(false)
    }

    /// `ModChannel::UpdateInstrumentVolume()`
    fn update_instrument_volume(&mut self, n: usize, smp: Option<u16>, ins: Option<u16>) {
        let mut v = 64;
        if let Some(s) = smp {
            v = self.samples[s as usize].n_global_vol as i32;
        }
        if let Some(i) = self.ins(ins) {
            v = (v * i.n_global_vol as i32) / 64;
        }
        ch!(self, n).n_ins_vol = v;
    }

    /// `ModChannel::SetInstrumentPan()`
    pub fn set_instrument_pan(&mut self, n: usize, pan: i32) {
        let it = self.pb(kITDoNotOverrideChannelPan);
        let c = &mut ch!(self, n);
        if it {
            c.n_restore_pan_on_new_note = (c.n_pan + 1) as u16;
            if c.has(CHN_SURROUND) {
                c.n_restore_pan_on_new_note |= 0x8000;
            }
        }
        c.n_pan = pan;
    }

    /// `ModChannel::RestorePanAndFilter()`
    pub fn restore_pan_and_filter(&mut self, n: usize) {
        let c = &mut ch!(self, n);
        if c.n_restore_pan_on_new_note > 0 {
            c.n_pan = ((c.n_restore_pan_on_new_note & 0x7FFF) as i32) - 1;
            if c.n_restore_pan_on_new_note & 0x8000 != 0 {
                c.dw_flags |= CHN_SURROUND;
            }
            c.n_restore_pan_on_new_note = 0;
        }
        if c.n_restore_resonance_on_new_note > 0 {
            c.n_resonance = c.n_restore_resonance_on_new_note - 1;
            c.n_restore_resonance_on_new_note = 0;
        }
        if c.n_restore_cutoff_on_new_note > 0 {
            c.n_cut_off = c.n_restore_cutoff_on_new_note - 1;
            c.n_restore_cutoff_on_new_note = 0;
        }
    }

    /// `InstrumentChange()`
    pub fn instrument_change(&mut self, n: usize, instr: u32, b_porta: bool, b_upd_vol: bool, b_reset_env: bool) {
        let mut p_ins = self.ins_index(instr);
        let mut p_smp: Option<u16> = if (instr as usize) < MAX_SAMPLES { Some(instr as u16) } else { None };
        let old_ins_vol = ch!(self, n).n_ins_vol;
        let note = ch!(self, n).n_new_note;

        if note == NOTE_NONE && self.pb(kITInstrWithoutNote) {
            return;
        }

        if let (Some(pi), true) = (p_ins, is_note(note)) {
            let ins = self.instruments[pi as usize].as_ref().unwrap();
            if ins.keyboard[(note - NOTE_MIN) as usize] == 0 && self.pb(kITEmptyNoteMapSlot) && !ins.has_valid_midi_channel() {
                ch!(self, n).p_mod_instrument = p_ins;
                return;
            }
            if ins.note_map[(note - NOTE_MIN) as usize] > NOTE_MAX {
                return;
            }
            let k = ins.keyboard[(note - NOTE_MIN) as usize] as usize;
            p_smp = if k != 0 && k < MAX_SAMPLES { Some(k as u16) } else { None };
        } else if self.m_n_instruments != 0 {
            if note >= NOTE_MIN_SPECIAL {
                return;
            }
            if self.pb(kITEmptyNoteMapSlot) && self.ins(p_ins).map(|i| !i.has_valid_midi_channel()).unwrap_or(true) {
                ch!(self, n).p_mod_instrument = None;
                ch!(self, n).n_new_ins = 0;
                return;
            }
            p_smp = None;
        }

        let mut return_after_volume_adjust = false;
        let mut instrument_changed = p_ins != ch!(self, n).p_mod_instrument;
        let sample_changed = ch!(self, n).p_mod_sample.is_some() && p_smp != ch!(self, n).p_mod_sample;
        let new_tuning = false;

        if !b_porta || instrument_changed || sample_changed {
            ch!(self, n).micro_tuning = 0;
        }
        let _ = new_tuning;

        if sample_changed && b_porta {
            if self.pb(kITPortamentoInstrument) && self.song(SONG_ITCOMPATGXX) && !ch!(self, n).increment.is_zero() {
                p_smp = ch!(self, n).p_mod_sample;
            }
            let ty = self.get_type();
            if (!instrument_changed && (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 && p_ins.is_some())
                || ty == MOD_TYPE_PLM
                || (ty == MOD_TYPE_MOD && ch!(self, n).is_sample_playing())
                || (self.pb(kST3PortaSampleChange) && ch!(self, n).is_sample_playing())
            {
                return_after_volume_adjust = true;
            }
        }

        if self.m_n_instruments != 0
            && !instrument_changed
            && sample_changed
            && ch!(self, n).p_current_sample.is_some()
            && self.pb(kITMultiSampleInstrumentNumber)
            && !ch!(self, n).row_command.is_note()
        {
            return_after_volume_adjust = true;
        }

        if !ch!(self, n).is_sample_playing()
            && (self.get_type() & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0
            && self.ins(p_ins).map(|i| !i.has_valid_midi_channel()).unwrap_or(true)
        {
            instrument_changed = true;
        }

        if (instrument_changed || sample_changed)
            && b_porta
            && self.pb(kFT2PortaIgnoreInstr)
            && (ch!(self, n).p_mod_instrument.is_some() || ch!(self, n).p_mod_sample.is_some())
        {
            p_ins = ch!(self, n).p_mod_instrument;
            p_smp = ch!(self, n).p_mod_sample;
            instrument_changed = false;
        } else {
            ch!(self, n).p_mod_instrument = p_ins;
        }

        if b_upd_vol
            && ((self.get_type() & (MOD_TYPE_MOD | MOD_TYPE_S3M)) == 0
                || p_smp.map(|s| self.samples[s as usize].has_sample_data()).unwrap_or(false)
                || self.has_midi_output(n))
        {
            if let Some(s) = p_smp {
                if self.samples[s as usize].u_flags & SMP_NODEFAULTVOLUME == 0 {
                    ch!(self, n).n_volume = self.samples[s as usize].n_volume as i32;
                }
            } else {
                ch!(self, n).n_volume = 0;
            }
        }

        if return_after_volume_adjust && sample_changed {
            if let Some(s) = p_smp {
                if self.pb(kMODSampleSwap) {
                    ch!(self, n).n_fine_tune = self.samples[s as usize].n_fine_tune as i16;
                }
                if self.get_type() == MOD_TYPE_S3M && self.samples[s as usize].has_sample_data() {
                    ch!(self, n).n_c5_speed = self.samples[s as usize].n_c5_speed as i32;
                }
            }
        }
        if return_after_volume_adjust {
            return;
        }

        ch!(self, n).n_new_ins = 0;

        if let Some(ins) = self.ins(p_ins) {
            if (!self.pb(kITNNAReset) && p_smp.is_some()) || ins.n_mix_plug != 0 || instrument_changed {
                ch!(self, n).n_nna = ins.n_nna;
            }
        }

        self.update_instrument_volume(n, p_smp, p_ins);

        if (b_upd_vol || (self.get_type() & (MOD_TYPE_XM | MOD_TYPE_MT2)) == 0) && !self.pb(kITPanningReset) {
            self.apply_instrument_panning(n, p_ins, p_smp);
        }

        if b_reset_env {
            let (reset, reset_always);
            let c = &ch!(self, n);
            if self.pb(kITEnvelopeReset) {
                let ins_number = instr != 0;
                reset = c.n_length == 0
                    || (ins_number && b_porta && self.song(SONG_ITCOMPATGXX))
                    || (ins_number && !b_porta && c.has(CHN_NOTEFADE | CHN_KEYOFF) && self.song(SONG_ITOLDEFFECTS));
                reset_always = c.n_fade_out_vol == 0 || instrument_changed || c.has(CHN_KEYOFF);
            } else {
                let it = (self.get_type() & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_DBM)) != 0;
                reset = !b_porta || !it || self.song(SONG_ITCOMPATGXX) || c.n_length == 0 || (c.has(CHN_NOTEFADE) && c.n_fade_out_vol == 0);
                reset_always = !it || instrument_changed || p_ins.is_none() || c.has(CHN_KEYOFF | CHN_NOTEFADE);
            }
            if reset {
                ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
                if let Some(pi) = p_ins {
                    if reset_always {
                        ch!(self, n).reset_envelopes();
                    } else {
                        let ins = self.instruments[pi as usize].as_ref().unwrap();
                        let (v, p, t) = (ins.vol_env.has(ENV_CARRY), ins.pan_env.has(ENV_CARRY), ins.pitch_env.has(ENV_CARRY));
                        let c = &mut ch!(self, n);
                        if !v {
                            c.vol_env.reset();
                        }
                        if !p {
                            c.pan_env.reset();
                        }
                        if !t {
                            c.pitch_env.reset();
                        }
                    }
                }
                if !self.pb(kITVibratoTremoloPanbrello) {
                    ch!(self, n).n_auto_vib_depth = 0;
                    ch!(self, n).n_auto_vib_pos = 0;
                }
            } else if let Some(ins) = self.ins(p_ins) {
                if !ins.vol_env.has(ENV_ENABLED) {
                    if self.pb(kITPortamentoInstrument) {
                        ch!(self, n).vol_env.reset();
                    } else {
                        ch!(self, n).reset_envelopes();
                    }
                }
            }
        }

        if p_smp.is_none() && self.ins(p_ins).map(|i| !i.has_valid_midi_channel()).unwrap_or(true) {
            ch!(self, n).p_mod_sample = None;
            ch!(self, n).n_ins_vol = 0;
            return;
        }

        if b_porta && p_smp == ch!(self, n).p_mod_sample && p_smp.is_some() {
            if (self.get_type() & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 && ch!(self, n).n_length != 0 {
                return;
            }
            if self.get_type() != MOD_TYPE_XM || !self.pb(kITFT2DontResetNoteOffOnPorta) || ch!(self, n).row_command.instr != 0 {
                ch!(self, n).dw_flags &= !(CHN_KEYOFF | CHN_NOTEFADE);
            }
            ch!(self, n).dw_flags &= CHN_CHANNELFLAGS | CHN_PINGPONGFLAG;
        } else {
            ch!(self, n).dw_flags &= !(CHN_KEYOFF | CHN_NOTEFADE);
            if (self.pb(kITPingPongNoReset) || (self.get_type() & (MOD_TYPE_IT | MOD_TYPE_MPT)) == 0)
                && p_smp == ch!(self, n).p_mod_sample
                && !instrument_changed
            {
                ch!(self, n).dw_flags &= CHN_CHANNELFLAGS | CHN_PINGPONGFLAG;
            } else {
                ch!(self, n).dw_flags &= CHN_CHANNELFLAGS;
            }
            if let Some(pi) = p_ins {
                let ins = self.instruments[pi as usize].as_ref().unwrap();
                let (vf, pf, tf) = (ins.vol_env.dw_flags, ins.pan_env.dw_flags, ins.pitch_env.dw_flags);
                let (ce, cut, re, res) = (ins.is_cutoff_enabled(), ins.cutoff(), ins.is_resonance_enabled(), ins.resonance());
                let it_filter = self.pb(kITFilterBehaviour);
                let c = &mut ch!(self, n);
                c.vol_env.flags = vf;
                c.pan_env.flags = pf;
                c.pitch_env.flags = tf;
                if (tf & (ENV_ENABLED | ENV_FILTER)) == (ENV_ENABLED | ENV_FILTER) && !it_filter {
                    if c.n_cut_off == 0 {
                        c.n_cut_off = 0x7F;
                    }
                }
                if ce {
                    c.n_cut_off = cut;
                }
                if re {
                    c.n_resonance = res;
                }
            }
        }

        let Some(ps) = p_smp else {
            ch!(self, n).p_mod_sample = None;
            ch!(self, n).n_length = 0;
            return;
        };

        if b_porta && ch!(self, n).n_length == 0 && (self.pb(kFT2PortaNoNote) || self.pb(kITPortaNoNote)) {
            ch!(self, n).increment = SamplePosition(0);
        }

        if ch!(self, n).row_command.note == NOTE_KEYOFF && self.pb(kITInstrWithNoteOffOldEffects) && self.song(SONG_ITOLDEFFECTS) && sample_changed {
            if let Some(cs) = ch!(self, n).p_mod_sample {
                let f = self.samples[cs as usize].u_flags & CHN_SAMPLEFLAGS;
                ch!(self, n).dw_flags |= f;
            }
            ch!(self, n).n_ins_vol = old_ins_vol;
            ch!(self, n).n_volume = self.samples[ps as usize].n_volume as i32;
            if self.samples[ps as usize].u_flags & CHN_PANNING != 0 {
                let p = self.samples[ps as usize].n_pan as i32;
                self.set_instrument_pan(n, p);
            }
            return;
        }

        let one_shot = self.pb(kMODOneShotLoops);
        let it_vib = self.pb(kITVibratoTremoloPanbrello);
        let ty = self.get_type();
        let use_ft = self.use_finetune_and_transpose();
        let porta_target_no_reset = self.pb(kFT2PortaTargetNoReset);
        let smp = &self.samples[ps as usize];
        let c = &mut self.m_ps.chn[n];
        c.p_mod_sample = Some(ps);
        c.n_length = smp.n_length;
        c.n_loop_start = smp.n_loop_start;
        c.n_loop_end = smp.n_loop_end;
        if one_shot && c.n_loop_start == 0 {
            c.n_loop_end = smp.n_length;
        }
        c.dw_flags |= smp.u_flags & CHN_SAMPLEFLAGS;

        if it_vib {
            c.n_auto_vib_depth = 0;
            c.n_auto_vib_pos = 0;
        }

        if !b_porta || sample_changed || (ty & (MOD_TYPE_MOD | MOD_TYPE_XM)) == 0 {
            c.n_c5_speed = smp.n_c5_speed as i32;
            c.n_fine_tune = smp.n_fine_tune as i16;
        }

        c.n_transpose = if use_ft { smp.relative_tone as i16 } else { 0 };

        if !porta_target_no_reset && ty != MOD_TYPE_MOD {
            c.n_portamento_dest = 0;
        }
        c.m_portamento_fine_steps = 0;

        if c.has(CHN_SUSTAINLOOP) {
            c.n_loop_start = smp.n_sustain_start;
            c.n_loop_end = smp.n_sustain_end;
            if c.has(CHN_PINGPONGSUSTAIN) {
                c.dw_flags |= CHN_PINGPONGLOOP;
            }
            c.dw_flags |= CHN_LOOP;
        }
        if c.has(CHN_LOOP) && c.n_loop_end < c.n_length {
            c.n_length = c.n_loop_end;
        }

        if c.position.uint() >= c.n_length && (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
            c.position = SamplePosition(0);
        }
    }

    /// `NoteChange()`
    pub fn note_change(&mut self, n: usize, mut note: i32, mut b_porta: bool, b_reset_env: bool, b_manual: bool) {
        if note < NOTE_MIN as i32 {
            return;
        }
        let orig_note = note;
        let mut p_smp = ch!(self, n).p_mod_sample;
        let p_ins = ch!(self, n).p_mod_instrument;
        let realnote = note;

        if let Some(pi) = p_ins {
            if note - (NOTE_MIN as i32) < 128 {
                let ins = self.instruments[pi as usize].as_ref().unwrap();
                let k = ins.keyboard[(note - NOTE_MIN as i32) as usize] as usize;
                let mapped = ins.note_map[(note - NOTE_MIN as i32) as usize];
                if k != 0 && k < MAX_SAMPLES {
                    p_smp = Some(k as u16);
                } else if self.pb(kITEmptyNoteMapSlot) && !self.has_midi_output(n) {
                    return;
                }
                note = mapped as i32;
            }
        }
        // Key Off
        if note > NOTE_MAX as i32 {
            let ty = self.get_type();
            if note == NOTE_KEYOFF as i32 || (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) == 0 {
                self.key_off(n);
                if !b_porta && self.pb(kITInstrWithNoteOffOldEffects) && self.song(SONG_ITOLDEFFECTS) && ch!(self, n).row_command.instr != 0 {
                    ch!(self, n).dw_flags &= !(CHN_NOTEFADE | CHN_KEYOFF);
                }
            } else if self.m_n_instruments != 0 {
                ch!(self, n).dw_flags |= CHN_NOTEFADE;
            }
            if note == NOTE_NOTECUT as i32 {
                if ch!(self, n).has(CHN_ADLIB) && ty == MOD_TYPE_S3M {
                    ch!(self, n).dw_flags |= CHN_KEYOFF;
                } else {
                    let it_off = self.pb(kITInstrWithNoteOff);
                    let ninst = self.m_n_instruments;
                    let c = &mut ch!(self, n);
                    c.dw_flags |= CHN_NOTEFADE | CHN_FASTVOLRAMP;
                    if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) == 0 || (ninst != 0 && !it_off) {
                        c.n_volume = 0;
                    }
                    if it_off {
                        c.increment = SamplePosition(0);
                    }
                    c.n_fade_out_vol = 0;
                }
            }
            if self.pb(kITClearOldNoteAfterCut) {
                ch!(self, n).n_note = NOTE_NONE;
                ch!(self, n).n_new_note = NOTE_NONE;
            }
            return;
        }

        let ty = self.get_type();
        if !b_porta && (ty & (MOD_TYPE_XM | MOD_TYPE_MED | MOD_TYPE_MT2)) != 0 {
            if let Some(s) = p_smp {
                ch!(self, n).n_transpose = self.samples[s as usize].relative_tone as i16;
                ch!(self, n).n_fine_tune = self.samples[s as usize].n_fine_tune as i16;
            }
        }
        if !b_porta && self.pb(kITMultiSampleBehaviour) {
            if let Some(s) = p_smp {
                ch!(self, n).n_c5_speed = self.samples[s as usize].n_c5_speed as i32;
            }
        }

        if b_porta && !ch!(self, n).is_sample_playing() {
            if self.pb(kFT2PortaNoNote) {
                ch!(self, n).n_period = 0;
                return;
            } else if self.pb(kITPortaNoNote) {
                b_porta = false;
            }
        }

        if self.use_finetune_and_transpose() {
            note += ch!(self, n).n_transpose as i32;
            note = note.clamp(NOTE_MIN as i32 + 11, NOTE_MIN as i32 + 130);
        } else {
            note = note.clamp(NOTE_MIN as i32, NOTE_MAX as i32);
        }
        if self.pb(kITRealNoteMapping) {
            ch!(self, n).n_note = realnote.clamp(NOTE_MIN as i32, NOTE_MAX as i32) as u8;
        } else {
            ch!(self, n).n_note = note as u8;
        }
        ch!(self, n).m_calculate_freq = true;
        ch!(self, n).is_paused = false;

        if !b_porta || (ty & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
            ch!(self, n).n_new_ins = 0;
        }

        let period = self.get_period_from_note(note as u32, ch!(self, n).n_fine_tune as i32, ch!(self, n).n_c5_speed as u32);
        ch!(self, n).n_panbrello_offset = 0;

        if self.pb(kITPanningReset) {
            self.apply_instrument_panning(n, p_ins, p_smp);
        }

        if self.pb(kITPitchPanSeparation) {
            if let Some(ins) = self.ins(p_ins) {
                if ins.n_pps != 0 {
                    let (pps, ppc) = (ins.n_pps, ins.n_ppc);
                    let c = &mut ch!(self, n);
                    if c.n_restore_pan_on_new_note == 0 {
                        c.n_restore_pan_on_new_note = (c.n_pan + 1) as u16;
                    }
                    process_pitch_pan_separation(&mut c.n_pan, orig_note, pps, ppc);
                }
            }
        }

        if b_reset_env && !b_porta {
            {
                let c = &mut ch!(self, n);
                c.n_vol_swing = 0;
                c.n_pan_swing = 0;
                c.n_res_swing = 0;
                c.n_cut_swing = 0;
            }
            if let Some(pi) = p_ins {
                let ins = self.instruments[pi as usize].as_ref().unwrap();
                let (nna, vc, pc, tc) = (ins.n_nna, ins.vol_env.has(ENV_CARRY), ins.pan_env.has(ENV_CARRY), ins.pitch_env.has(ENV_CARRY));
                let (vs, ps, cs, rs) = (ins.n_vol_swing, ins.n_pan_swing, ins.n_cut_swing, ins.n_res_swing);
                if self.pb(kITNNAReset) {
                    ch!(self, n).n_nna = nna;
                }
                if !vc {
                    ch!(self, n).vol_env.reset();
                }
                if !pc {
                    ch!(self, n).pan_env.reset();
                }
                if !tc {
                    ch!(self, n).pitch_env.reset();
                }
                let it_swing = self.pb(kITSwingBehaviour);
                if vs != 0 {
                    let r = self.m_prng.random_i8() as i32;
                    let c = &mut ch!(self, n);
                    let base = if it_swing { c.n_ins_vol } else { (c.n_volume + 1) / 2 };
                    c.n_vol_swing = (((r * vs as i32) / 64 + 1) * base / 199) as i16;
                }
                if ps != 0 {
                    let r = self.m_prng.random_i8() as i32;
                    let c = &mut ch!(self, n);
                    c.n_pan_swing = ((r * ps as i32 * 4) / 128) as i16;
                    if !it_swing && c.n_restore_pan_on_new_note == 0 {
                        c.n_restore_pan_on_new_note = (c.n_pan + 1) as u16;
                    }
                }
                if cs != 0 {
                    let r = self.m_prng.random_i8() as i32;
                    let c = &mut ch!(self, n);
                    let d = (cs as i32 * (r + 1)) / 128;
                    c.n_cut_swing = ((d * c.n_cut_off as i32 + 1) / 128) as i16;
                    c.n_restore_cutoff_on_new_note = c.n_cut_off.wrapping_add(1);
                }
                if rs != 0 {
                    let r = self.m_prng.random_i8() as i32;
                    let c = &mut ch!(self, n);
                    let d = (rs as i32 * (r + 1)) / 128;
                    c.n_res_swing = ((d * c.n_resonance as i32 + 1) / 128) as i16;
                    c.n_restore_resonance_on_new_note = c.n_resonance.wrapping_add(1);
                }
            }
        }

        let Some(ps) = p_smp else {
            return;
        };
        if period != 0 {
            let porta_target_no_reset = self.pb(kFT2PortaTargetNoReset) || self.pb(kITClearPortaTarget) || ty == MOD_TYPE_MOD;
            let st3_offset = self.song(SONG_PT_MODE) || self.pb(kST3OffsetWithoutInstrument);
            let one_shot = self.pb(kMODOneShotLoops);
            let it_vib = self.pb(kITVibratoTremoloPanbrello);
            let old_fx = self.song(SONG_ITOLDEFFECTS);
            let smp = &self.samples[ps as usize];
            let c = &mut self.m_ps.chn[n];
            if !b_porta || c.n_period == 0 {
                c.n_period = period as i32;
            }
            if b_porta || !porta_target_no_reset {
                c.n_portamento_dest = period as i32;
                c.porta_target_reached = false;
            }
            if !b_porta || (c.n_length == 0 && (ty & MOD_TYPE_S3M) == 0) {
                c.p_mod_sample = Some(ps);
                c.n_length = smp.n_length;
                c.n_loop_end = smp.n_length;
                c.n_loop_start = 0;
                c.position = SamplePosition(0);
                if st3_offset && c.row_command.instr == 0 {
                    c.position.set_int(c.prev_note_offset.min(c.n_length.wrapping_sub(1)) as i32);
                } else {
                    c.prev_note_offset = 0;
                }
                c.dw_flags = (c.dw_flags & CHN_CHANNELFLAGS) | (smp.u_flags & CHN_SAMPLEFLAGS);
                c.dw_flags &= !CHN_PORTAMENTO;
                if c.has(CHN_SUSTAINLOOP) {
                    c.n_loop_start = smp.n_sustain_start;
                    c.n_loop_end = smp.n_sustain_end;
                    let pp = c.has(CHN_PINGPONGSUSTAIN);
                    c.set(CHN_PINGPONGLOOP, pp);
                    c.dw_flags |= CHN_LOOP;
                    if c.n_length > c.n_loop_end {
                        c.n_length = c.n_loop_end;
                    }
                } else if c.has(CHN_LOOP) {
                    c.n_loop_start = smp.n_loop_start;
                    c.n_loop_end = smp.n_loop_end;
                    if c.n_length > c.n_loop_end {
                        c.n_length = c.n_loop_end;
                    }
                }
                if one_shot && c.n_loop_start == 0 {
                    c.n_loop_end = smp.n_length;
                    c.n_length = smp.n_length;
                }
                if c.has(CHN_REVERSE) && c.n_length > 0 {
                    c.dw_flags |= CHN_PINGPONGFLAG;
                    c.position.set_int((c.n_length - 1) as i32);
                }
                if c.n_vibrato_type < 4 {
                    if !it_vib && (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 && !old_fx {
                        c.n_vibrato_pos = 0x10;
                    } else if ty == MOD_TYPE_MTM {
                        c.n_vibrato_pos = 0x20;
                    } else if (ty & (MOD_TYPE_DIGI | MOD_TYPE_DBM)) == 0 {
                        c.n_vibrato_pos = 0;
                    }
                }
                if !it_vib && c.n_tremolo_type < 4 {
                    c.n_tremolo_pos = 0;
                }
            }
            if c.position.uint() >= c.n_length {
                c.position.set_int(c.n_loop_start as i32);
            }
        } else {
            b_porta = false;
        }

        let it_like = (ty & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_DBM)) != 0;
        let gxx = self.song(SONG_ITCOMPATGXX);
        let it_vib = self.pb(kITVibratoTremoloPanbrello);
        {
            let c = &mut self.m_ps.chn[n];
            if !b_porta || !it_like || (c.has(CHN_NOTEFADE) && c.n_fade_out_vol == 0) || (gxx && c.row_command.instr != 0) {
                if it_like && c.has(CHN_NOTEFADE) && c.n_fade_out_vol == 0 {
                    c.reset_envelopes();
                    if !it_vib {
                        c.n_auto_vib_depth = 0;
                        c.n_auto_vib_pos = 0;
                    }
                    c.dw_flags &= !CHN_NOTEFADE;
                    c.n_fade_out_vol = 65536;
                }
                if (!b_porta || !gxx || c.row_command.instr != 0) && ((ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) == 0 || c.row_command.instr != 0) {
                    c.dw_flags &= !CHN_NOTEFADE;
                    c.n_fade_out_vol = 65536;
                }
            }
        }

        if self.pb(kITFT2DontResetNoteOffOnPorta) && b_porta && (!gxx || ch!(self, n).row_command.instr == 0) {
            ch!(self, n).dw_flags &= !CHN_EXTRALOUD;
        } else {
            ch!(self, n).dw_flags &= !(CHN_EXTRALOUD | CHN_KEYOFF);
        }

        if !b_porta {
            let keep_counts = self.pb(kITRetrigger) || self.pb(kITTremor) || self.pb(kFT2Retrigger) || self.pb(kFT2Tremor);
            {
                let c = &mut ch!(self, n);
                c.n_left_vu = 0xFF;
                c.n_right_vu = 0xFF;
                c.dw_flags &= !CHN_FILTER;
                c.dw_flags |= CHN_FASTVOLRAMP;
                if !keep_counts {
                    c.n_retrig_count = 0;
                    c.n_tremor_count = 0;
                }
                if b_reset_env {
                    c.n_auto_vib_depth = 0;
                    c.n_auto_vib_pos = 0;
                }
                c.right_vol = 0;
                c.left_vol = 0;
            }
            let mut use_filter = !self.song(SONG_MPTFILTERMODE);
            if let Some(ins) = self.ins(p_ins) {
                let (re, res, ce, cut, fm) = (ins.is_resonance_enabled(), ins.resonance(), ins.is_cutoff_enabled(), ins.cutoff(), ins.filter_mode);
                let c = &mut ch!(self, n);
                if re {
                    c.n_resonance = res;
                    use_filter = true;
                }
                if ce {
                    c.n_cut_off = cut;
                    use_filter = true;
                }
                if use_filter && fm != FilterMode::Unchanged {
                    c.n_filter_mode = fm;
                }
            } else {
                let c = &mut ch!(self, n);
                c.n_vol_swing = 0;
                c.n_pan_swing = 0;
                c.n_cut_swing = 0;
                c.n_res_swing = 0;
            }
            if (ch!(self, n).n_cut_off < 0x7F || self.pb(kITFilterBehaviour)) && use_filter {
                self.setup_channel_filter(n, true, 256);
            }
        }
        if b_manual {
            ch!(self, n).dw_flags &= !CHN_MUTE;
        }
        let smp_mute = ch!(self, n).p_mod_sample.map(|s| self.samples[s as usize].u_flags & CHN_MUTE != 0).unwrap_or(false);
        let ins_mute = self.ins(ch!(self, n).p_mod_instrument).map(|i| i.dw_flags & INS_MUTE != 0).unwrap_or(false);
        if (smp_mute || ins_mute) && !b_manual {
            ch!(self, n).n_period = 0;
        }
    }

    /// `ApplyInstrumentPanning()`
    pub fn apply_instrument_panning(&mut self, n: usize, instr: Option<u16>, smp: Option<u16>) {
        let mut new_pan = i32::MIN;
        if let Some(ins) = self.ins(instr) {
            if ins.dw_flags & INS_SETPANNING != 0 {
                new_pan = ins.n_pan as i32;
            }
        }
        if let Some(s) = smp {
            if self.samples[s as usize].u_flags & CHN_PANNING != 0 {
                new_pan = self.samples[s as usize].n_pan as i32;
            }
        }
        if new_pan != i32::MIN {
            self.set_instrument_pan(n, new_pan);
            if self.pb(kPanOverride) && !self.song(SONG_SURROUNDPAN) {
                ch!(self, n).dw_flags &= !CHN_SURROUND;
            }
        }
    }

    /// `GetNNAChannel()`
    pub fn get_nna_channel(&self, n: usize) -> Option<usize> {
        for i in self.m_n_channels as usize..MAX_CHANNELS {
            let c = &self.m_ps.chn[i];
            if c.n_length == 0 && !self.has_midi_output(i) {
                return Some(i);
            }
            if c.n_length == 0 && c.has(CHN_KEYOFF | CHN_NOTEFADE) {
                return Some(i);
            }
            if c.has(CHN_ADLIB) {
                return Some(i);
            }
        }
        let mut vol: u32 = 0x800000;
        if n < MAX_CHANNELS {
            let src = &self.m_ps.chn[n];
            if src.n_fade_out_vol == 0 && src.n_length != 0 {
                return None;
            }
            vol = ((src.n_real_volume << 9) | src.n_volume) as u32;
        }
        let mut result = None;
        let mut envpos = 0u32;
        for i in self.m_n_channels as usize..MAX_CHANNELS {
            let c = &self.m_ps.chn[i];
            if c.n_length != 0 && c.n_fade_out_vol == 0 {
                return Some(i);
            }
            let mut v = ((c.n_real_volume << 9) | c.n_volume) as u32;
            if c.has(CHN_LOOP) {
                v /= 2;
            }
            if v < vol || (v == vol && c.vol_env.n_env_position > envpos) {
                envpos = c.vol_env.n_env_position;
                vol = v;
                result = Some(i);
            }
        }
        result
    }

    /// `CutOffToFrequency()`
    pub fn cutoff_to_frequency(&self, cutoff: u32, env_modifier: i32) -> u32 {
        let computed = (cutoff as i32 * (env_modifier + 256)) as f32;
        let fc = if self.get_type() != MOD_TYPE_IMF {
            let div = if self.song(SONG_EXFILTERRANGE) { 20.0f32 * 512.0 } else { 24.0f32 * 512.0 };
            110.0f32 * 2.0f32.powf(0.25f32 + computed / div)
        } else {
            125.0f32 * 2.0f32.powf(computed * 6.0 / (127.0 * 512.0))
        };
        let mut freq = fc.round().clamp(i32::MIN as f32, i32::MAX as f32) as i32;
        freq = freq.clamp(120, 20000);
        if freq * 2 > self.m_mixer_settings.mixing_freq as i32 {
            freq = (self.m_mixer_settings.mixing_freq / 2) as i32;
        }
        freq as u32
    }

    /// `SetupChannelFilter()`
    pub fn setup_channel_filter(&mut self, n: usize, b_reset: bool, env_modifier: i32) -> i32 {
        let c = &ch!(self, n);
        let mut cutoff = c.n_cut_off as i32 + c.n_cut_swing as i32;
        let mut resonance = (c.n_resonance & 0x7F) as i32 + c.n_res_swing as i32;
        cutoff = cutoff.clamp(0, 127);
        resonance = resonance.clamp(0, 127);
        if !self.pb(kMPTOldSwingBehaviour) {
            let c = &mut ch!(self, n);
            c.n_cut_off = cutoff as u8;
            c.n_cut_swing = 0;
            c.n_resonance = resonance as u8;
            c.n_res_swing = 0;
        }
        let computed_cutoff = cutoff * (env_modifier + 256) / 256;
        if self.pb(kITFilterBehaviour) && resonance == 0 && computed_cutoff >= 254 {
            let c = &ch!(self, n);
            if c.row_command.is_note() && !c.row_command.is_portamento() && c.n_master_chn == 0 && c.trigger_note {
                ch!(self, n).dw_flags &= !CHN_FILTER;
            }
            return -1;
        }
        ch!(self, n).dw_flags |= CHN_FILTER;

        let dmpfac = 10.0f32.powf((-resonance) as f32 * ((24.0f32 / 128.0f32) / 20.0f32));
        let fc = self.cutoff_to_frequency(cutoff as u32, env_modifier) as f32 * (2.0f32 * std::f32::consts::PI);
        let (d, e);
        let freq = self.m_mixer_settings.mixing_freq as f32;
        if self.pb(kITFilterBehaviour) && !self.song(SONG_EXFILTERRANGE) {
            let r = freq / fc;
            d = dmpfac * r + dmpfac - 1.0f32;
            e = r * r;
        } else {
            let r = fc / freq;
            let mut dd = (1.0f32 - 2.0f32 * dmpfac) * r;
            if dd > 2.0 {
                dd = 2.0;
            }
            d = (2.0f32 * dmpfac - dd) / r;
            e = 1.0f32 / (r * r);
        }
        let fg = 1.0f32 / (1.0f32 + d + e);
        let fb0 = (d + e + e) / (1.0f32 + d + e);
        let fb1 = -e / (1.0f32 + d + e);
        let conv = |x: f32| -> i32 { (x * (1 << MIXING_FILTER_PRECISION) as f32).round().clamp(i32::MIN as f32, i32::MAX as f32) as i32 };
        let c = &mut ch!(self, n);
        match c.n_filter_mode {
            FilterMode::HighPass => {
                c.n_filter_a0 = conv(1.0f32 - fg);
                c.n_filter_b0 = conv(fb0);
                c.n_filter_b1 = conv(fb1);
                c.n_filter_hp = -1;
            }
            _ => {
                c.n_filter_a0 = conv(fg);
                c.n_filter_b0 = conv(fb0);
                c.n_filter_b1 = conv(fb1);
                if c.n_filter_a0 == 0 {
                    c.n_filter_a0 = 1;
                }
                c.n_filter_hp = 0;
            }
        }
        if b_reset {
            c.n_filter_y = [[0; 2]; 2];
        }
        computed_cutoff
    }
}

/// `ProcessPitchPanSeparation()`
pub fn process_pitch_pan_separation(pan: &mut i32, note: i32, pps: i8, ppc: u8) {
    if pps == 0 || note == NOTE_NONE as i32 {
        return;
    }
    let delta = (note - ppc as i32 - NOTE_MIN as i32) * pps as i32 / 2;
    *pan = (*pan + delta).clamp(0, 256);
}


const GLOBALVOL_7BIT_FORMATS: u32 =
    MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_IMF | MOD_TYPE_J2B | MOD_TYPE_MID | MOD_TYPE_AMS | MOD_TYPE_DBM | MOD_TYPE_PTM | MOD_TYPE_MDL | MOD_TYPE_DTM;

/// `PanningType`
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PanningType {
    Pan4bit = 4,
    Pan6bit = 6,
    Pan8bit = 8,
}

impl SoundFile {
    /// `GetModSpecifications().GetTempoMin()/GetTempoMax()`
    pub fn spec_tempo_range(&self) -> (u32, u32) {
        match self.get_best_save_format() {
            MOD_TYPE_MPT => (32, 1000),
            MOD_TYPE_IT => (32, 512),
            MOD_TYPE_XM => (32, 1000),
            MOD_TYPE_S3M => (33, 255),
            _ => (32, 255),
        }
    }

    /// `CheckNNA()`
    pub fn check_nna(&mut self, n: usize, mut instr: u32, note: i32, force_cut: bool) -> Option<usize> {
        if !is_note(note as u8) || note > 255 {
            return None;
        }
        let ty = self.get_type();
        if ((ty & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_MT2)) == 0 || self.m_n_instruments == 0 || force_cut) && !self.has_midi_output(n) {
            let src = &ch!(self, n);
            if src.n_length == 0 || src.has(CHN_MUTE) || (src.right_vol | src.left_vol) == 0 {
                return None;
            }
            let nna = self.get_nna_channel(n)?;
            let mut c = self.m_ps.chn[n].clone();
            c.dw_flags &= !(CHN_VIBRATO | CHN_TREMOLO | CHN_MUTE | CHN_PORTAMENTO);
            c.n_panbrello_offset = 0;
            c.n_master_chn = (n + 1) as u16;
            c.n_command = CMD_NONE;
            c.row_command = ModCommand::default();
            c.n_fade_out_vol = 0;
            c.dw_flags |= CHN_NOTEFADE | CHN_FASTVOLRAMP;
            self.m_ps.chn[nna] = c;
            let src = &mut ch!(self, n);
            src.n_length = 0;
            src.position = SamplePosition(0);
            src.n_r_ofs = 0;
            src.n_l_ofs = 0;
            src.right_vol = 0;
            src.left_vol = 0;
            return Some(nna);
        }
        if instr > self.m_n_instruments as u32 {
            instr = 0;
        }
        let mut p_sample = ch!(self, n).p_mod_sample;
        let p_ins = if instr > 0 { self.ins_index(instr) } else { ch!(self, n).p_mod_instrument };
        let mut dna_note = note;
        if let Some(ins) = self.ins(p_ins) {
            let smp = ins.keyboard[(note - NOTE_MIN as i32) as usize] as usize;
            if !self.pb(kITDCTBehaviour) || !self.pb(kITRealNoteMapping) {
                dna_note = ins.note_map[(note - NOTE_MIN as i32) as usize] as i32;
            }
            if smp > 0 && smp < MAX_SAMPLES {
                p_sample = Some(smp as u16);
            } else if self.pb(kITEmptyNoteMapSlot) && !ins.has_valid_midi_channel() {
                return None;
            }
        }
        if ch!(self, n).has(CHN_MUTE) {
            return None;
        }

        for i in n..MAX_CHANNELS {
            if i < self.m_n_channels as usize && i != n {
                continue;
            }
            let c = &self.m_ps.chn[i];
            if (c.n_master_chn as usize == n + 1 || i == n) && c.p_mod_instrument.is_some() {
                let cins = self.instruments[c.p_mod_instrument.unwrap() as usize].as_ref().unwrap();
                let mut apply_dna = false;
                match cins.n_dct {
                    DuplicateCheckType::None => {}
                    DuplicateCheckType::Note => {
                        if dna_note != NOTE_NONE as i32 && c.n_note as i32 == dna_note && p_ins == c.p_mod_instrument {
                            apply_dna = true;
                        }
                    }
                    DuplicateCheckType::Sample => {
                        if p_sample.is_some() && p_sample == c.p_mod_sample && (p_ins == c.p_mod_instrument || !self.pb(kITDCTBehaviour)) {
                            apply_dna = true;
                        }
                    }
                    DuplicateCheckType::Instrument => {
                        if p_ins == c.p_mod_instrument {
                            apply_dna = true;
                        }
                    }
                    DuplicateCheckType::Plugin => {}
                }
                if apply_dna {
                    match cins.n_dna {
                        DuplicateNoteAction::NoteCut => {
                            self.key_off(i);
                            self.m_ps.chn[i].n_volume = 0;
                        }
                        DuplicateNoteAction::NoteOff => {
                            self.key_off(i);
                        }
                        DuplicateNoteAction::NoteFade => {
                            self.m_ps.chn[i].dw_flags |= CHN_NOTEFADE;
                        }
                    }
                    let c = &mut self.m_ps.chn[i];
                    if c.n_volume == 0 {
                        c.n_fade_out_vol = 0;
                        c.dw_flags |= CHN_NOTEFADE | CHN_FASTVOLRAMP;
                    }
                }
            }
        }

        if !ch!(self, n).is_sample_playing() {
            return None;
        }
        let nna = self.get_nna_channel(n)?;
        let mut c = self.m_ps.chn[n].clone();
        c.dw_flags &= !(CHN_VIBRATO | CHN_TREMOLO | CHN_PORTAMENTO);
        c.n_panbrello_offset = 0;
        c.n_master_chn = if n < self.m_n_channels as usize { (n + 1) as u16 } else { 0 };
        c.n_command = CMD_NONE;
        let src_nna = c.n_nna;
        self.m_ps.chn[nna] = c;
        match src_nna {
            NewNoteAction::NoteOff => self.key_off(nna),
            NewNoteAction::NoteCut => {
                let c = &mut self.m_ps.chn[nna];
                c.n_fade_out_vol = 0;
                c.dw_flags |= CHN_NOTEFADE;
            }
            NewNoteAction::NoteFade => self.m_ps.chn[nna].dw_flags |= CHN_NOTEFADE,
            NewNoteAction::Continue => {}
        }
        let c = &mut self.m_ps.chn[nna];
        if c.n_volume == 0 {
            c.n_fade_out_vol = 0;
            c.dw_flags |= CHN_NOTEFADE | CHN_FASTVOLRAMP;
        }
        let src = &mut ch!(self, n);
        src.n_length = 0;
        src.position = SamplePosition(0);
        src.n_r_ofs = 0;
        src.n_l_ofs = 0;
        Some(nna)
    }

    /// `NoteCut()`
    pub fn note_cut(&mut self, n: usize, n_tick: u32, cut_sample: bool) {
        if self.m_ps.m_n_tick_count == n_tick {
            let c = &mut ch!(self, n);
            if cut_sample {
                c.increment = SamplePosition(0);
                c.n_fade_out_vol = 0;
                c.dw_flags |= CHN_NOTEFADE;
            } else {
                c.n_volume = 0;
            }
            c.dw_flags |= CHN_FASTVOLRAMP;
        }
    }

    /// `KeyOff()`
    pub fn key_off(&mut self, n: usize) {
        let ty = self.get_type();
        let ins_info = self.ins(ch!(self, n).p_mod_instrument).map(|i| {
            (i.vol_env.has(ENV_LOOP), i.n_fade_out, i.vol_env.n_release_node, i.vol_env.clone())
        });
        let smp_info = ch!(self, n).p_mod_sample.map(|s| {
            let s = &self.samples[s as usize];
            (s.u_flags, s.n_length, s.n_loop_start, s.n_loop_end)
        });
        let c = &mut ch!(self, n);
        let key_is_on = !c.has(CHN_KEYOFF);
        c.dw_flags |= CHN_KEYOFF;
        if ins_info.is_some() && c.vol_env.flags & ENV_ENABLED == 0 {
            c.dw_flags |= CHN_NOTEFADE;
        }
        if c.n_length == 0 {
            return;
        }
        if c.has(CHN_SUSTAINLOOP) && key_is_on {
            if let Some((uf, len, ls, le)) = smp_info {
                if uf & CHN_LOOP != 0 {
                    if uf & CHN_PINGPONGLOOP != 0 {
                        c.dw_flags |= CHN_PINGPONGLOOP;
                    } else {
                        c.dw_flags &= !(CHN_PINGPONGLOOP | CHN_PINGPONGFLAG);
                    }
                    c.dw_flags |= CHN_LOOP;
                    c.n_length = len;
                    c.n_loop_start = ls;
                    c.n_loop_end = le;
                    if c.n_length > c.n_loop_end {
                        c.n_length = c.n_loop_end;
                    }
                    if c.position.uint() > c.n_length {
                        let p = c.n_loop_start as i64 + ((c.position.int() as i64 - c.n_loop_start as i64) % (c.n_loop_end as i64 - c.n_loop_start as i64));
                        c.position = SamplePosition::new(p as i32, 0);
                    }
                } else {
                    c.dw_flags &= !(CHN_LOOP | CHN_PINGPONGLOOP | CHN_PINGPONGFLAG);
                    c.n_length = len;
                }
            }
        }
        if let Some((env_loop, fade_out, release_node, env)) = ins_info {
            if (env_loop || (ty & (MOD_TYPE_XM | MOD_TYPE_MT2 | MOD_TYPE_MDL)) != 0) && fade_out != 0 {
                c.dw_flags |= CHN_NOTEFADE;
            }
            if release_node != ENV_RELEASE_NODE_UNSET && c.vol_env.n_env_value_at_release_jump == NOT_YET_RELEASED {
                let v = env.get_value_from_position(c.vol_env.n_env_position as i32, 256, ENVELOPE_MAX);
                c.vol_env.n_env_value_at_release_jump = v.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                c.vol_env.n_env_position = env.nodes[release_node as usize].tick as u32;
            }
        }
    }

    /// `SetSpeed()`
    pub fn set_speed(&mut self, param: u32) {
        if param > 0 {
            self.m_ps.m_n_music_speed = param;
        }
    }

    /// `SetTempo(param, setFromUI = false)`
    pub fn set_tempo(&mut self, param: Tempo) {
        let (spec_min, spec_max) = self.spec_tempo_range();
        let min_tempo = if self.get_type() & (MOD_TYPE_MDL | MOD_TYPE_MED | MOD_TYPE_MOD) != 0 { Tempo::new(1, 0) } else { Tempo::new(32, 0) };
        if param >= min_tempo && self.song(SONG_FIRSTTICK) == !self.pb(kMODTempoOnSecondTick) {
            self.m_ps.m_n_music_tempo = param.min(Tempo::new(spec_max, 0));
        } else if param < min_tempo && !self.song(SONG_FIRSTTICK) {
            let diff = Tempo::new(param.int() & 0x0F, 0);
            let tmin = Tempo::new(spec_min, 0);
            let mut tmax = Tempo::new(spec_max, 0);
            if self.pb(kTempoClamp) {
                tmax = Tempo::new(255, 0);
            }
            let t = &mut self.m_ps.m_n_music_tempo;
            if (param.int() & 0xF0) == 0x10 {
                t.0 = t.0.wrapping_add(diff.0);
            } else {
                t.0 = t.0.wrapping_sub(diff.0);
            }
            // Limit() on the unsigned raw value (a wrapped subtraction clamps to the maximum, as in C++)
            if t.0 < tmin.0 {
                *t = tmin;
            } else if t.0 > tmax.0 {
                *t = tmax;
            }
        }
    }

    /// `CalculateXParam()`
    pub fn calculate_x_param(&self, pat: u16, row: u32, chn: u16) -> u32 {
        if !self.is_valid_pat(pat) {
            return 0;
        }
        let m = self.cell(pat, row, chn);
        let start_cmd = m.command;
        let mut val = m.param as u32;
        let max_commands: u32 = match m.command {
            CMD_OFFSET => 2,
            CMD_TEMPO | CMD_PATTERNBREAK | CMD_POSITIONJUMP | CMD_FINETUNE | CMD_FINETUNE_SMOOTH => 1,
            _ => return val,
        };
        let xm_tempo_fix = m.command == CMD_TEMPO && self.get_type() == MOD_TYPE_XM;
        let mut num_rows = (self.pattern_rows(pat) - row - 1).min(max_commands);
        let mut ext_rows = 0;
        let mut r = row;
        while num_rows > 0 {
            r += 1;
            let m = self.cell(pat, r, chn);
            if m.command != CMD_XPARAM {
                break;
            }
            if xm_tempo_fix && val < 256 {
                val = val.wrapping_sub(0x20);
            }
            val = (val << 8) | m.param as u32;
            num_rows -= 1;
            ext_rows += 1;
        }
        if (start_cmd == CMD_FINETUNE || start_cmd == CMD_FINETUNE_SMOOTH) && ext_rows == 0 {
            val <<= 8;
        }
        val
    }

    /// `HandleNextRow()`
    pub fn handle_next_row(&mut self, honor_pattern_loop: bool) -> bool {
        let ty = self.get_type();
        let it_loop_break = self.pb(kITPatternLoopBreak);
        let ft2_jumps = self.pb(kFT2PatternLoopWithJumps);
        let it_jumps = self.pb(kITPatternLoopWithJumps) || self.pb(kITPatternLoopWithJumpsOld);
        let pattern_loop = self.song(SONG_PATTERNLOOP);
        let nch = self.m_n_channels as usize;
        let order_len = self.order.len();
        let restart = self.order.restart_pos;
        let pat_rows = if self.is_valid_pat(self.m_ps.m_n_pattern) { self.pattern_rows(self.m_ps.m_n_pattern) } else { 0 };
        let st = &mut self.m_ps;
        let do_pattern_loop = st.m_pat_loop_row != ROWINDEX_INVALID;
        let do_break_row = st.m_break_row != ROWINDEX_INVALID;
        let do_pos_jump = st.m_pos_jump != ORDERINDEX_INVALID;
        let mut break_to_row = false;
        if (do_break_row || do_pos_jump) && (!do_pattern_loop || ft2_jumps || (it_jumps && do_pos_jump)) {
            if !do_pos_jump {
                st.m_pos_jump = st.m_n_current_order.wrapping_add(1);
            }
            if !do_break_row {
                st.m_break_row = 0;
            }
            break_to_row = true;
            if st.m_pos_jump as usize >= order_len {
                st.m_pos_jump = restart;
            }
            if st.m_pos_jump != st.m_n_current_order && !it_loop_break && !ft2_jumps && ty != MOD_TYPE_MOD {
                for c in st.chn.iter_mut().take(nch) {
                    c.n_pattern_loop_count = 0;
                }
            }
            st.m_n_next_row = st.m_break_row;
            if !honor_pattern_loop || !pattern_loop {
                st.m_n_next_order = st.m_pos_jump;
            }
        } else if do_pattern_loop {
            st.m_n_next_order = st.m_n_current_order;
            st.m_n_next_row = st.m_pat_loop_row;
            if st.m_n_pattern_delay != 0 && (ty != MOD_TYPE_IT || !it_jumps) && ty != MOD_TYPE_S3M {
                st.m_n_next_row += 1;
            }
            if st.m_pat_loop_row >= pat_rows {
                st.m_n_next_order = st.m_n_next_order.wrapping_add(1);
                st.m_n_next_row = 0;
            }
        }
        break_to_row
    }

    /// `UpdateS3MEffectMemory()`
    fn update_s3m_effect_memory(&mut self, n: usize, param: u8) {
        let c = &mut ch!(self, n);
        c.n_old_volume_slide = param;
        c.n_old_porta_up = param;
        c.n_old_porta_down = param;
        c.n_tremor_param = param;
        c.n_arpeggio = param;
        c.n_retrig_param = param;
        c.n_tremolo_depth = (param & 0x0F) << 2;
        c.n_tremolo_speed = (param >> 4) & 0x0F;
        c.n_old_cmd_ex = param;
    }

    /// `PositionJump()`
    fn position_jump(&mut self, n: usize) {
        self.m_ps.m_next_pat_start_row = 0;
        self.m_ps.m_pos_jump = self.calculate_x_param(self.m_ps.m_n_pattern, self.m_ps.m_n_row, n as u16) as u16;
        if (self.get_type() & (MOD_TYPE_MOD | MOD_TYPE_XM)) != 0 && self.m_ps.m_break_row != ROWINDEX_INVALID {
            self.m_ps.m_break_row = 0;
        }
    }

    /// `PatternBreak()`
    fn pattern_break(&mut self, n: usize, param: u8) -> u32 {
        if param >= 64 && (self.get_type() & MOD_TYPE_S3M) != 0 {
            return ROWINDEX_INVALID;
        }
        self.m_ps.m_next_pat_start_row = 0;
        self.calculate_x_param(self.m_ps.m_n_pattern, self.m_ps.m_n_row, n as u16)
    }

    /// `ProcessEffects()`
    pub fn process_effects(&mut self) -> bool {
        self.m_ps.m_break_row = ROWINDEX_INVALID;
        self.m_ps.m_pat_loop_row = ROWINDEX_INVALID;
        self.m_ps.m_pos_jump = ORDERINDEX_INVALID;
        let ty = self.get_type();

        for n in 0..self.m_n_channels as usize {
            let tick_count = self.m_ps.m_n_tick_count % (self.m_ps.m_n_music_speed + self.m_ps.m_n_frame_delay);
            let rc = ch!(self, n).row_command;
            let mut instr = rc.instr as u32;
            let mut volcmd = rc.volcmd;
            let mut vol = rc.vol as u32;
            let mut cmd = rc.command;
            let mut param = rc.param as u32;
            let mut b_porta = rc.is_portamento();
            let mut n_start_tick = 0u32;
            ch!(self, n).is_first_tick = self.song(SONG_FIRSTTICK);

            if rc.is_pc_note() {
                ch!(self, n).clear_row_cmd();
                instr = 0;
                volcmd = VOLCMD_NONE;
                vol = 0;
                cmd = CMD_NONE;
                param = 0;
                b_porta = false;
            }

            if !self.song(SONG_FIRSTTICK) {
                self.invert_loop(n);
            } else if instr != 0 {
                ch!(self, n).n_efx_offset = 0;
            }

            if cmd == CMD_DELAYCUT {
                n_start_tick = (param & 0xF0) >> 4;
                let cut_at = n_start_tick + (param & 0x0F);
                let stops = self.pb(kITSCxStopsSample);
                self.note_cut(n, cut_at, stops);
            } else if cmd == CMD_MODCMDEX || cmd == CMD_S3MCMDEX {
                if param == 0 && (ty & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
                    param = ch!(self, n).n_old_cmd_ex as u32;
                } else {
                    ch!(self, n).n_old_cmd_ex = param as u8;
                }
                if (param & 0xF0) == 0xD0 {
                    n_start_tick = param & 0x0F;
                    if n_start_tick == 0 {
                        if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
                            n_start_tick = 1;
                        } else if ty == MOD_TYPE_S3M {
                            continue;
                        }
                    } else if n_start_tick >= (self.m_ps.m_n_music_speed + self.m_ps.m_n_frame_delay) && self.pb(kITOutOfRangeDelay) {
                        if instr != 0 {
                            ch!(self, n).n_new_ins = instr as u8;
                        }
                        continue;
                    }
                } else if self.song(SONG_FIRSTTICK) {
                    if (param & 0xF0) == 0xE0 {
                        if (ty & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) == 0 || self.m_ps.m_n_pattern_delay == 0 {
                            if (ty & MOD_TYPE_S3M) == 0 || (param & 0x0F) != 0 {
                                self.m_ps.m_n_pattern_delay = 1 + (param & 0x0F);
                            }
                        }
                    }
                }
            }

            if n_start_tick != 0 && rc.note == NOTE_KEYOFF && rc.volcmd == VOLCMD_PANNING && self.pb(kFT2PanWithDelayedNoteOff) {
                ch!(self, n).row_command.volcmd = VOLCMD_NONE;
            }

            let mut trigger_note = self.m_ps.m_n_tick_count == n_start_tick;
            if self.pb(kFT2OutOfRangeDelay) && n_start_tick >= self.m_ps.m_n_music_speed {
                trigger_note = false;
            } else if self.pb(kRowDelayWithNoteDelay) && n_start_tick > 0 && tick_count == n_start_tick {
                trigger_note = true;
            }
            if self.pb(kITFirstTickHandling) {
                ch!(self, n).is_first_tick = tick_count == n_start_tick;
            }
            ch!(self, n).trigger_note = trigger_note;

            if self.pb(kFT2PortaDelay) && n_start_tick != 0 {
                b_porta = false;
            }

            if self.song(SONG_PT_MODE) && instr != 0 && self.m_ps.m_n_tick_count == 0 {
                ch!(self, n).prev_note_offset = 0;
                if !trigger_note && ch!(self, n).is_sample_playing() {
                    ch!(self, n).n_new_ins = instr as u8;
                    if instr <= self.m_n_samples as u32 {
                        ch!(self, n).n_volume = self.samples[instr as usize].n_volume as i32;
                        ch!(self, n).n_fine_tune = self.samples[instr as usize].n_fine_tune as i16;
                    }
                }
            }

            if trigger_note {
                let mut note = ch!(self, n).row_command.note;
                if instr != 0 {
                    ch!(self, n).n_new_ins = instr as u8;
                }
                if is_note(note) && self.pb(kFT2Transpose) {
                    let mut transpose = ch!(self, n).n_transpose as i32;
                    if instr != 0 && !b_porta {
                        let sample = self.get_sample_index(note, instr);
                        if sample > 0 {
                            transpose = self.samples[sample as usize].relative_tone as i32;
                        }
                    }
                    let computed = note as i32 + transpose;
                    if computed < NOTE_MIN as i32 + 11 || computed > NOTE_MIN as i32 + 130 {
                        note = NOTE_NONE;
                    }
                } else if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_J2B)) != 0 && self.m_n_instruments != 0 && (note == NOTE_NONE || is_note(note)) {
                    let to_check = if instr != 0 { instr } else { ch!(self, n).n_old_ins as u32 };
                    if to_check != 0 && (to_check > self.m_n_instruments as u32 || self.instruments[to_check as usize].is_none()) {
                        note = NOTE_NONE;
                        instr = 0;
                    }
                }

                if cmd == CMD_KEYOFF && param == 0 && self.pb(kFT2KeyOff) {
                    note = NOTE_NONE;
                    instr = 0;
                }

                let mut retrig_env = note == NOTE_NONE && instr != 0;
                let mut reload_sample_settings = self.pb(kFT2ReloadSampleSettings) && instr != 0;
                let mut keep_instr = (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0
                    || self.pb(kST3SampleSwap)
                    || (self.pb(kMODSampleSwap)
                        && !ch!(self, n).is_sample_playing()
                        && ch!(self, n).p_mod_sample.map(|s| !self.samples[s as usize].has_sample_data()).unwrap_or(true));

                if (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                    let env_enabled = self.ins(ch!(self, n).p_mod_instrument).map(|i| i.vol_env.has(ENV_ENABLED)).unwrap_or(false);
                    if note == NOTE_KEYOFF && ((instr == 0 && volcmd != VOLCMD_VOLUME && cmd != CMD_VOLUME) || !self.pb(kFT2KeyOff)) && !env_enabled {
                        ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
                        ch!(self, n).n_volume = 0;
                        note = NOTE_NONE;
                        instr = 0;
                        retrig_env = false;
                        if self.song(SONG_FIRSTTICK) && self.pb(kFT2NoteOffFlags) {
                            ch!(self, n).dw_flags |= CHN_NOTEFADE;
                        }
                    } else if self.pb(kFT2RetrigWithNoteDelay) && !self.song(SONG_FIRSTTICK) {
                        retrig_env = true;
                        b_porta = false;
                        if note == NOTE_NONE {
                            note = (ch!(self, n).n_note as i32 - ch!(self, n).n_transpose as i32) as u8;
                        } else if note >= NOTE_MIN_SPECIAL {
                            note = NOTE_NONE;
                            keep_instr = false;
                            reload_sample_settings = true;
                        } else if instr != 0 || !self.pb(kFT2NoteDelayWithoutInstr) {
                            keep_instr = true;
                            reload_sample_settings = true;
                        }
                    }
                }

                if (retrig_env && !self.pb(kFT2ReloadSampleSettings)) || reload_sample_settings {
                    let old_sample = if self.m_n_instruments != 0 {
                        ch!(self, n).p_mod_sample
                    } else if instr <= self.m_n_samples as u32 {
                        Some(instr as u16)
                    } else {
                        None
                    };
                    if let Some(os) = old_sample {
                        let s = &self.samples[os as usize];
                        let (nodef, hsd, svol, span) = (s.u_flags & SMP_NODEFAULTVOLUME != 0, s.has_sample_data(), s.n_volume, s.n_pan);
                        if !nodef && (ty != MOD_TYPE_S3M || hsd) {
                            ch!(self, n).n_volume = svol as i32;
                        }
                        if reload_sample_settings {
                            self.set_instrument_pan(n, span as i32);
                        }
                    }
                }

                if self.pb(kFT2Tremor) && instr != 0 {
                    ch!(self, n).n_tremor_count = 0x20;
                }

                if self.m_n_instruments != 0 && self.pb(kITInstrWithNoteOffOldEffects) && instr != 0 && !is_note(note) {
                    if (b_porta && self.song(SONG_ITCOMPATGXX)) || (!b_porta && self.song(SONG_ITOLDEFFECTS)) {
                        let c = &mut ch!(self, n);
                        c.reset_envelopes();
                        c.dw_flags |= CHN_FASTVOLRAMP;
                        c.n_fade_out_vol = 65536;
                    }
                }

                if retrig_env {
                    if self.pb(kITInstrWithoutNote) || ty == MOD_TYPE_PLM {
                        let trigger_after_smp_end = self.pb(kITMultiSampleInstrumentNumber) && !ch!(self, n).is_sample_playing();
                        if self.m_n_instruments != 0 {
                            if instr <= self.m_n_instruments as u32 && (ch!(self, n).p_mod_instrument != self.ins_index(instr) || trigger_after_smp_end) {
                                note = ch!(self, n).n_note;
                            }
                        } else if (instr as usize) < MAX_SAMPLES && (ch!(self, n).p_mod_sample != Some(instr as u16) || trigger_after_smp_end) {
                            note = ch!(self, n).n_note;
                        }
                    }
                    if self.m_n_instruments != 0 && (ty & (MOD_TYPE_XM | MOD_TYPE_MT2 | MOD_TYPE_MED)) != 0 {
                        let ft2_off = self.pb(kFT2NoteOffFlags);
                        let c = &mut ch!(self, n);
                        c.reset_envelopes();
                        c.dw_flags |= CHN_FASTVOLRAMP;
                        c.dw_flags &= !CHN_NOTEFADE;
                        c.n_auto_vib_depth = 0;
                        c.n_auto_vib_pos = 0;
                        c.n_fade_out_vol = 65536;
                        if ft2_off {
                            c.dw_flags &= !CHN_KEYOFF;
                        }
                    }
                    if !keep_instr {
                        instr = 0;
                    }
                }

                if note >= NOTE_MIN_SPECIAL {
                    if self.pb(kITInstrWithNoteOff) && instr != 0 {
                        let smp = self.get_sample_index(ch!(self, n).n_last_note, instr);
                        if smp > 0 && self.samples[smp as usize].u_flags & SMP_NODEFAULTVOLUME == 0 {
                            ch!(self, n).n_volume = self.samples[smp as usize].n_volume as i32;
                        }
                    }
                    if !self.pb(kITInstrWithNoteOffOldEffects) || !self.song(SONG_ITOLDEFFECTS) {
                        instr = 0;
                    }
                }

                if is_note(note) {
                    ch!(self, n).n_new_note = note;
                    ch!(self, n).n_last_note = note;
                    if !b_porta {
                        self.check_nna(n, instr, note as i32, false);
                    }
                    self.restore_pan_and_filter(n);
                }

                if instr != 0 {
                    let old_sample = ch!(self, n).p_mod_sample;
                    self.instrument_change(n, instr, b_porta, true, true);
                    if ty == MOD_TYPE_MOD {
                        if !b_porta || !self.pb(kMODSampleSwap) {
                            ch!(self, n).n_new_ins = 0;
                        }
                    } else if !self.pb(kITInstrWithNoteOff) || is_note(note) {
                        ch!(self, n).n_new_ins = 0;
                    }
                    let c_smp = ch!(self, n).p_mod_sample;
                    if self.pb(kITPortamentoSwapResetsPos) {
                        if is_note(note) && old_sample != c_smp {
                            ch!(self, n).position = SamplePosition(0);
                        }
                    } else if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 && old_sample != c_smp && is_note(note) {
                        b_porta = false;
                    } else if self.pb(kST3SampleSwap) && old_sample != c_smp && (b_porta || !is_note(note)) && ch!(self, n).position.uint() > ch!(self, n).n_length {
                        ch!(self, n).n_length = 0;
                    } else if self.pb(kMODSampleSwap) && !ch!(self, n).is_sample_playing() {
                        ch!(self, n).position = SamplePosition(0);
                    }
                }

                if note != NOTE_NONE {
                    let instr_change = instr == 0 && ch!(self, n).n_new_ins != 0 && is_note(note);
                    if instr_change {
                        let ni = ch!(self, n).n_new_ins as u32;
                        let upd = ch!(self, n).p_mod_sample.is_none() && ch!(self, n).p_mod_instrument.is_none();
                        self.instrument_change(n, ni, b_porta, upd, (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) == 0);
                        ch!(self, n).n_new_ins = 0;
                    }
                    self.note_change(n, note as i32, b_porta, (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) == 0, false);
                    if b_porta && (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 && instr != 0 {
                        let c = &mut ch!(self, n);
                        c.dw_flags |= CHN_FASTVOLRAMP;
                        c.reset_envelopes();
                        c.n_auto_vib_depth = 0;
                        c.n_auto_vib_pos = 0;
                    }
                }

                if volcmd == VOLCMD_VOLUME {
                    if vol > 64 {
                        vol = 64;
                    }
                    ch!(self, n).n_volume = (vol << 2) as i32;
                    ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
                } else if volcmd == VOLCMD_PANNING {
                    self.panning(n, vol, PanningType::Pan6bit);
                }
            }

            if self.pb(kST3NoMutedChannels) && self.chn_settings[n].dw_flags & CHN_MUTE != 0 {
                continue;
            }

            let mut do_volume_column = self.m_ps.m_n_tick_count >= n_start_tick;
            if self.pb(kFT2VolColDelay) && n_start_tick != 0 {
                do_volume_column = self.m_ps.m_n_tick_count != 0
                    && (self.m_ps.m_n_tick_count != n_start_tick || (ch!(self, n).row_command.instr == 0 && volcmd != VOLCMD_TONEPORTAMENTO));
            }
            if volcmd > VOLCMD_PANNING && do_volume_column {
                if volcmd == VOLCMD_TONEPORTAMENTO {
                    let (porta, clear) = self.get_vol_cmd_tone_porta(&ch!(self, n).row_command.clone(), n_start_tick);
                    if clear {
                        cmd = CMD_NONE;
                    }
                    self.tone_portamento(n, porta);
                } else {
                    if self.pb(kFT2VolColMemory) && vol == 0 {
                        match volcmd {
                            VOLCMD_VOLUME | VOLCMD_PANNING | VOLCMD_VIBRATODEPTH => {}
                            VOLCMD_PANSLIDELEFT => {
                                if !self.song(SONG_FIRSTTICK) {
                                    ch!(self, n).n_pan = 0;
                                }
                                volcmd = VOLCMD_NONE;
                            }
                            _ => volcmd = VOLCMD_NONE,
                        }
                    } else if !self.pb(kITVolColMemory) {
                        if vol != 0 {
                            ch!(self, n).n_old_vol_param = vol as u8;
                        } else {
                            vol = ch!(self, n).n_old_vol_param as u32;
                        }
                    }
                    match volcmd {
                        VOLCMD_VOLSLIDEUP | VOLCMD_VOLSLIDEDOWN => {
                            let mut skip = false;
                            if vol == 0 && self.pb(kITVolColMemory) {
                                vol = ch!(self, n).n_old_vol_param as u32;
                                if vol == 0 {
                                    skip = true;
                                }
                            } else {
                                ch!(self, n).n_old_vol_param = vol as u8;
                            }
                            if !skip {
                                let p = if volcmd == VOLCMD_VOLSLIDEUP { (vol << 4) as u8 } else { vol as u8 };
                                self.volume_slide(n, p);
                            }
                        }
                        VOLCMD_FINEVOLUP => {
                            if self.m_ps.m_n_tick_count == n_start_tick || !self.pb(kITVolColMemory) {
                                let m = self.pb(kITVolColMemory);
                                self.fine_volume_up(n, vol as u8, m);
                            }
                        }
                        VOLCMD_FINEVOLDOWN => {
                            if self.m_ps.m_n_tick_count == n_start_tick || !self.pb(kITVolColMemory) {
                                let m = self.pb(kITVolColMemory);
                                self.fine_volume_down(n, vol as u8, m);
                            }
                        }
                        VOLCMD_VIBRATOSPEED => {
                            if self.pb(kFT2VolColVibrato) {
                                ch!(self, n).n_vibrato_speed = (vol & 0x0F) as u8;
                            } else {
                                self.vibrato(n, vol << 4);
                            }
                        }
                        VOLCMD_VIBRATODEPTH => self.vibrato(n, vol),
                        VOLCMD_PANSLIDELEFT => {
                            let m = !self.pb(kFT2VolColMemory);
                            self.panning_slide(n, vol as u8, m);
                        }
                        VOLCMD_PANSLIDERIGHT => {
                            let m = !self.pb(kFT2VolColMemory);
                            self.panning_slide(n, (vol << 4) as u8, m);
                        }
                        VOLCMD_PORTAUP => {
                            let f = self.pb(kITVolColFinePortamento);
                            self.portamento_up(n, (vol << 2) as u8, f);
                        }
                        VOLCMD_PORTADOWN => {
                            let f = self.pb(kITVolColFinePortamento);
                            self.portamento_down(n, (vol << 2) as u8, f);
                        }
                        VOLCMD_OFFSET => {
                            // sample cues are an MPTM feature: no cues here
                            if trigger_note && ch!(self, n).p_mod_sample.is_some() && vol == 0 {
                                let off = ch!(self, n).old_offset;
                                self.sample_offset(n, off);
                            }
                        }
                        VOLCMD_PLAYCONTROL => {
                            if vol <= 1 {
                                ch!(self, n).is_paused = vol == 0;
                            }
                        }
                        _ => {}
                    }
                }
            }

            match cmd {
                CMD_VOLUME => {
                    if self.song(SONG_FIRSTTICK) {
                        ch!(self, n).n_volume = if param < 64 { (param * 4) as i32 } else { 256 };
                        ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
                    }
                }
                CMD_PORTAMENTOUP => {
                    if !(param == 0 && (ty & MOD_TYPE_MOD) != 0) {
                        self.portamento_up(n, param as u8, false);
                    }
                }
                CMD_PORTAMENTODOWN => {
                    if !(param == 0 && (ty & MOD_TYPE_MOD) != 0) {
                        self.portamento_down(n, param as u8, false);
                    }
                }
                CMD_VOLUMESLIDE => {
                    if param != 0 || ty != MOD_TYPE_MOD {
                        self.volume_slide(n, param as u8);
                    }
                }
                CMD_TONEPORTAMENTO => self.tone_portamento(n, param as u16),
                CMD_TONEPORTAVOL => {
                    if param != 0 || ty != MOD_TYPE_MOD {
                        self.volume_slide(n, param as u8);
                    }
                    self.tone_portamento(n, 0);
                }
                CMD_VIBRATO => self.vibrato(n, param),
                CMD_VIBRATOVOL => {
                    if param != 0 || ty != MOD_TYPE_MOD {
                        self.volume_slide(n, param as u8);
                    }
                    self.vibrato(n, 0);
                }
                CMD_SPEED => {
                    if self.song(SONG_FIRSTTICK) {
                        self.set_speed(param);
                    }
                }
                CMD_TEMPO => {
                    if self.pb(kMODVBlankTiming) {
                        if self.song(SONG_FIRSTTICK) && param != 0 {
                            self.set_speed(param);
                        }
                    } else {
                        param = self.calculate_x_param(self.m_ps.m_n_pattern, self.m_ps.m_n_row, n as u16);
                        if (ty & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
                            if param != 0 {
                                ch!(self, n).n_old_tempo = param as u8;
                            } else {
                                param = ch!(self, n).n_old_tempo as u32;
                            }
                        }
                        let (_, tmax) = self.spec_tempo_range();
                        let t = Tempo::new(param, 0).min(Tempo::new(tmax, 0));
                        self.set_tempo(t);
                    }
                }
                CMD_OFFSET => {
                    if trigger_note && !(b_porta && ty == MOD_TYPE_XM) {
                        self.process_sample_offset(n);
                    }
                }
                CMD_OFFSETPERCENTAGE => {
                    if trigger_note {
                        let off = muldiv_unsigned(ch!(self, n).n_length, param, 256);
                        self.sample_offset(n, off);
                    }
                }
                CMD_ARPEGGIO => {
                    if self.m_ps.m_n_tick_count == 0 {
                        let c = &ch!(self, n);
                        let skip1 = (c.n_period == 0 || c.n_note == 0)
                            && self.ins(c.p_mod_instrument).map(|i| !i.has_valid_midi_channel()).unwrap_or(true)
                            && !self.pb(kITArpeggio)
                            && (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0;
                        let skip2 = param == 0 && (ty & (MOD_TYPE_XM | MOD_TYPE_MOD)) != 0;
                        if !skip1 && !skip2 {
                            ch!(self, n).n_command = CMD_ARPEGGIO;
                            if param != 0 {
                                ch!(self, n).n_arpeggio = param as u8;
                            }
                        }
                    }
                }
                CMD_RETRIG => {
                    if (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                        if param & 0xF0 == 0 {
                            param |= (ch!(self, n).n_retrig_param & 0xF0) as u32;
                        }
                        if param & 0x0F == 0 {
                            param |= (ch!(self, n).n_retrig_param & 0x0F) as u32;
                        }
                        param |= 0x100;
                    }
                    let off = if volcmd == VOLCMD_OFFSET { vol as i32 + 1 } else { 0 };
                    if self.pb(kITRetrigger) {
                        if param != 0 {
                            ch!(self, n).n_retrig_param = (param & 0xFF) as u8;
                        }
                        let rp = ch!(self, n).n_retrig_param as i32;
                        self.retrig_note(n, rp, off);
                    } else {
                        if param != 0 {
                            ch!(self, n).n_retrig_param = (param & 0xFF) as u8;
                        } else {
                            param = ch!(self, n).n_retrig_param as u32;
                        }
                        self.retrig_note(n, param as i32, off);
                    }
                }
                CMD_TREMOR => {
                    if self.song(SONG_FIRSTTICK) {
                        if self.pb(kITTremor) {
                            if param != 0 && !self.song(SONG_ITOLDEFFECTS) {
                                if param & 0xF0 != 0 {
                                    param -= 0x10;
                                }
                                if param & 0x0F != 0 {
                                    param -= 0x01;
                                }
                                ch!(self, n).n_tremor_param = param as u8;
                            }
                            ch!(self, n).n_tremor_count |= 0x80;
                        } else if self.pb(kFT2Tremor) {
                            ch!(self, n).n_tremor_count |= 0x80;
                        }
                        ch!(self, n).n_command = CMD_TREMOR;
                        if param != 0 {
                            ch!(self, n).n_tremor_param = param as u8;
                        }
                    }
                }
                CMD_GLOBALVOLUME => {
                    if self.song(SONG_FIRSTTICK) {
                        if (ty & GLOBALVOL_7BIT_FORMATS) == 0 {
                            param *= 2;
                        }
                        if param <= 128 {
                            self.m_ps.m_n_global_volume = (param * 2) as i32;
                        } else if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_S3M)) == 0 {
                            self.m_ps.m_n_global_volume = 256;
                        }
                    }
                }
                CMD_GLOBALVOLSLIDE => {
                    let src = if self.pb(kPerChannelGlobalVolSlide) { n } else { 0 };
                    self.global_vol_slide(param as u8, src);
                }
                CMD_PANNING8 => {
                    if self.song(SONG_FIRSTTICK) {
                        self.panning(n, param, PanningType::Pan8bit);
                    }
                }
                CMD_PANNINGSLIDE => self.panning_slide(n, param as u8, true),
                CMD_TREMOLO => self.tremolo(n, param),
                CMD_FINEVIBRATO => self.fine_vibrato(n, param),
                CMD_MODCMDEX => self.extended_mod_commands(n, param as u8),
                CMD_S3MCMDEX => self.extended_s3m_commands(n, param as u8),
                CMD_KEYOFF => {
                    if self.pb(kFT2KeyOff) {
                        if self.m_ps.m_n_tick_count == param {
                            let env_enabled = self.ins(ch!(self, n).p_mod_instrument).map(|i| i.vol_env.has(ENV_ENABLED)).unwrap_or(false);
                            if !env_enabled {
                                let rc = ch!(self, n).row_command;
                                if param == 0 && (rc.instr != 0 || rc.volcmd != VOLCMD_NONE) {
                                    ch!(self, n).dw_flags |= CHN_NOTEFADE;
                                } else {
                                    ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
                                    ch!(self, n).n_volume = 0;
                                }
                            }
                            self.key_off(n);
                        }
                    } else if self.song(SONG_FIRSTTICK) {
                        self.key_off(n);
                    }
                }
                CMD_XFINEPORTAUPDOWN => match param & 0xF0 {
                    0x10 => self.extra_fine_portamento_up(n, (param & 0x0F) as u8),
                    0x20 => self.extra_fine_portamento_down(n, (param & 0x0F) as u8),
                    0x50 | 0x60 | 0x70 | 0x90 | 0xA0 => {
                        if !self.pb(kFT2RestrictXCommand) {
                            self.extended_s3m_commands(n, param as u8);
                        }
                    }
                    _ => {}
                },
                CMD_FINETUNE | CMD_FINETUNE_SMOOTH => {
                    if self.song(SONG_FIRSTTICK) || cmd == CMD_FINETUNE_SMOOTH {
                        self.set_finetune(n, cmd == CMD_FINETUNE_SMOOTH);
                    }
                }
                CMD_CHANNELVOLUME => {
                    if self.song(SONG_FIRSTTICK) && param <= 64 {
                        ch!(self, n).n_global_vol = param as i32;
                        ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
                    }
                }
                CMD_CHANNELVOLSLIDE => self.channel_vol_slide(n, param as u8),
                CMD_PANBRELLO => self.panbrello(n, param),
                CMD_SETENVPOSITION => {
                    if self.song(SONG_FIRSTTICK) {
                        let ft2 = self.pb(kFT2SetPanEnvPos);
                        let c = &mut ch!(self, n);
                        c.vol_env.n_env_position = param;
                        if !ft2 || c.vol_env.flags & ENV_SUSTAIN != 0 {
                            c.pan_env.n_env_position = param;
                            c.pitch_env.n_env_position = param;
                        }
                    }
                }
                CMD_POSITIONJUMP => self.position_jump(n),
                CMD_PATTERNBREAK => {
                    let row = self.pattern_break(n, param as u8);
                    if row != ROWINDEX_INVALID {
                        self.m_ps.m_break_row = row;
                        if self.song(SONG_PATTERNLOOP) {
                            self.m_ps.m_pos_jump = self.m_ps.m_n_current_order;
                        }
                    }
                }
                CMD_NOTESLIDEUP | CMD_NOTESLIDEDOWN | CMD_NOTESLIDEUPRETRIG | CMD_NOTESLIDEDOWNRETRIG => {
                    self.note_slide(
                        n,
                        param,
                        cmd == CMD_NOTESLIDEUP || cmd == CMD_NOTESLIDEUPRETRIG,
                        cmd == CMD_NOTESLIDEUPRETRIG || cmd == CMD_NOTESLIDEDOWNRETRIG,
                    );
                }
                CMD_REVERSEOFFSET => self.reverse_sample_offset(n, param as u8),
                _ => {}
            }

            if self.pb(kST3EffectMemory) && param != 0 {
                self.update_s3m_effect_memory(n, param as u8);
            }
            if ch!(self, n).row_command.instr != 0 {
                ch!(self, n).n_old_ins = ch!(self, n).row_command.instr;
            }
        }

        if self.song(SONG_FIRSTTICK) && self.handle_next_row(true) {
            self.m_song_flags |= SONG_BREAKTOROW;
        }
        true
    }
}

impl SoundFile {
    fn lin_down(&self, i: usize) -> u32 {
        if self.pb(kPeriodsAreHertz) { LinearSlideDownTable[i] } else { LinearSlideUpTable[i] }
    }
    fn lin_up(&self, i: usize) -> u32 {
        if self.pb(kPeriodsAreHertz) { LinearSlideUpTable[i] } else { LinearSlideDownTable[i] }
    }
    fn fine_lin_down(&self, i: usize) -> u32 {
        if self.pb(kPeriodsAreHertz) { FineLinearSlideDownTable[i] } else { FineLinearSlideUpTable[i] }
    }
    fn fine_lin_up(&self, i: usize) -> u32 {
        if self.pb(kPeriodsAreHertz) { FineLinearSlideUpTable[i] } else { FineLinearSlideDownTable[i] }
    }

    /// `DoFreqSlide(chn, period, amount, isTonePorta)`: `period` may be the channel's own `nPeriod`
    /// (see [`SoundFile::do_freq_slide_chn`])
    pub fn do_freq_slide(&mut self, n: usize, period: &mut i32, amount: i32, is_tone_porta: bool) {
        if *period == 0 || amount == 0 {
            return;
        }
        let ty = self.get_type();
        if ty == MOD_TYPE_669 {
            *period += amount * 20;
        } else if ty == MOD_TYPE_FAR {
            *period += amount * 36318 / 1024;
        } else if self.song(SONG_LINEARSLIDES) && ty != MOD_TYPE_XM {
            let old = *period;
            let nn = (amount.unsigned_abs()).min(255 * 4) as usize;
            if amount > 0 {
                let t = if nn < 16 { self.fine_lin_up(nn) } else { self.lin_up(nn / 4) };
                *period = muldivr(*period, t as i32, 65536);
            } else {
                let t = if nn < 16 { self.fine_lin_down(nn) } else { self.lin_down(nn / 4) };
                *period = muldivr(*period, t as i32, 65536);
            }
            if *period == old {
                let inc = self.pb(kPeriodsAreHertz) == (amount > 0);
                if inc && *period < i32::MAX {
                    *period += 1;
                } else if !inc && *period > 1 {
                    *period -= 1;
                }
            }
        } else if !self.song(SONG_LINEARSLIDES) && self.pb(kPeriodsAreHertz) {
            if amount < 0 {
                let num = (1712u64 * 8363) * (*period as u32 as u64);
                let den = (*period as u32 as u64) * ((-amount) as u32 as u64) + 1712 * 8363;
                *period = (num / den).min(i32::MAX as u64) as i32;
            } else if amount > 0 {
                let period_div = 1712i64 * 8363 - (*period as i64) * (amount as i64);
                if period_div <= 0 {
                    if is_tone_porta {
                        *period = i32::MAX;
                        return;
                    } else {
                        *period = 0;
                        let c = &mut ch!(self, n);
                        c.n_fade_out_vol = 0;
                        c.dw_flags |= CHN_NOTEFADE | CHN_FASTVOLRAMP;
                    }
                    return;
                }
                let num = (1712u64 * 8363) * (*period as u32 as u64);
                *period = (num / period_div as u64).min(i32::MAX as u64) as i32;
            }
        } else {
            *period -= amount;
        }
        if *period < 1 {
            *period = 1;
            if ty == MOD_TYPE_S3M && !is_tone_porta {
                let c = &mut ch!(self, n);
                c.n_fade_out_vol = 0;
                c.dw_flags |= CHN_NOTEFADE | CHN_FASTVOLRAMP;
            }
        }
    }

    /// `DoFreqSlide(chn, chn.nPeriod, ...)`
    pub fn do_freq_slide_chn(&mut self, n: usize, amount: i32, is_tone_porta: bool) {
        let mut p = ch!(self, n).n_period;
        self.do_freq_slide(n, &mut p, amount, is_tone_porta);
        // DoFreqSlide may have zeroed the period through the reference in the C++ too
        ch!(self, n).n_period = p;
    }

    fn porta_fine_slides_allowed(&self, do_fine_as_regular: bool) -> bool {
        !do_fine_as_regular
            && (self.get_type() & (MOD_TYPE_MOD | MOD_TYPE_XM | MOD_TYPE_MT2 | MOD_TYPE_MED | MOD_TYPE_AMF0 | MOD_TYPE_DIGI | MOD_TYPE_STP | MOD_TYPE_DTM)) == 0
    }

    fn slide_now(&self, n: usize) -> bool {
        let ty = self.get_type();
        !ch!(self, n).is_first_tick
            || (self.m_ps.m_n_music_speed == 1 && self.pb(kSlidesAtSpeed1))
            || (ty & (MOD_TYPE_669 | MOD_TYPE_OKT)) != 0
            || (ty == MOD_TYPE_MED && self.song(SONG_FASTVOLSLIDES))
    }

    /// `PortamentoUp()`
    pub fn portamento_up(&mut self, n: usize, mut param: u8, do_fine_as_regular: bool) {
        if param != 0 {
            if !self.pb(kFT2PortaUpDownMemory) {
                ch!(self, n).n_old_porta_down = param;
            }
            ch!(self, n).n_old_porta_up = param;
        } else {
            param = ch!(self, n).n_old_porta_up;
        }
        let do_fine = self.porta_fine_slides_allowed(do_fine_as_regular);
        if self.get_type() == MOD_TYPE_PLM {
            ch!(self, n).n_portamento_dest = 1;
        }
        if do_fine && param >= 0xE0 {
            if param & 0x0F != 0 {
                if (param & 0xF0) == 0xF0 {
                    self.fine_portamento_up(n, param & 0x0F);
                    return;
                } else if (param & 0xF0) == 0xE0 && self.get_type() != MOD_TYPE_DBM {
                    self.extra_fine_portamento_up(n, param & 0x0F);
                    return;
                }
            }
            if self.get_type() != MOD_TYPE_DBM {
                return;
            }
        }
        if self.slide_now(n) {
            self.do_freq_slide_chn(n, param as i32 * 4, false);
        }
    }

    /// `PortamentoDown()`
    pub fn portamento_down(&mut self, n: usize, mut param: u8, do_fine_as_regular: bool) {
        if param != 0 {
            if !self.pb(kFT2PortaUpDownMemory) {
                ch!(self, n).n_old_porta_up = param;
            }
            ch!(self, n).n_old_porta_down = param;
        } else {
            param = ch!(self, n).n_old_porta_down;
        }
        let do_fine = self.porta_fine_slides_allowed(do_fine_as_regular);
        if self.get_type() == MOD_TYPE_PLM {
            ch!(self, n).n_portamento_dest = 65535;
        }
        if do_fine && param >= 0xE0 {
            if param & 0x0F != 0 {
                if (param & 0xF0) == 0xF0 {
                    self.fine_portamento_down(n, param & 0x0F);
                    return;
                } else if (param & 0xF0) == 0xE0 && self.get_type() != MOD_TYPE_DBM {
                    self.extra_fine_portamento_down(n, param & 0x0F);
                    return;
                }
            }
            if self.get_type() != MOD_TYPE_DBM {
                return;
            }
        }
        if self.slide_now(n) {
            self.do_freq_slide_chn(n, param as i32 * -4, false);
        }
    }

    fn period_clamp_after_fine_down(&mut self, n: usize) {
        if ch!(self, n).n_period > 0xFFFF && !self.pb(kPeriodsAreHertz) && (!self.song(SONG_LINEARSLIDES) || self.get_type() == MOD_TYPE_XM) {
            ch!(self, n).n_period = 0xFFFF;
        }
    }

    /// `FinePortamentoUp()`
    pub fn fine_portamento_up(&mut self, n: usize, mut param: u8) {
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if ty == MOD_TYPE_XM {
            if param != 0 {
                c.n_old_fine_porta_up_down = (c.n_old_fine_porta_up_down & 0x0F) | (param << 4);
            } else {
                param = c.n_old_fine_porta_up_down >> 4;
            }
        } else if ty == MOD_TYPE_MT2 {
            if param != 0 {
                c.n_old_fine_porta_up_down = param;
            } else {
                param = c.n_old_fine_porta_up_down;
            }
        }
        if c.is_first_tick && c.n_period != 0 && param != 0 {
            self.do_freq_slide_chn(n, param as i32 * 4, false);
        }
    }

    /// `FinePortamentoDown()`
    pub fn fine_portamento_down(&mut self, n: usize, mut param: u8) {
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if ty == MOD_TYPE_XM {
            if param != 0 {
                c.n_old_fine_porta_up_down = (c.n_old_fine_porta_up_down & 0xF0) | (param & 0x0F);
            } else {
                param = c.n_old_fine_porta_up_down & 0x0F;
            }
        } else if ty == MOD_TYPE_MT2 {
            if param != 0 {
                c.n_old_fine_porta_up_down = param;
            } else {
                param = c.n_old_fine_porta_up_down;
            }
        }
        if c.is_first_tick && c.n_period != 0 && param != 0 {
            self.do_freq_slide_chn(n, param as i32 * -4, false);
            self.period_clamp_after_fine_down(n);
        }
    }

    /// `ExtraFinePortamentoUp()`
    pub fn extra_fine_portamento_up(&mut self, n: usize, mut param: u8) {
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if ty == MOD_TYPE_XM {
            if param != 0 {
                c.n_old_extra_fine_porta_up_down = (c.n_old_extra_fine_porta_up_down & 0x0F) | (param << 4);
            } else {
                param = c.n_old_extra_fine_porta_up_down >> 4;
            }
        } else if ty == MOD_TYPE_MT2 {
            if param != 0 {
                c.n_old_fine_porta_up_down = param;
            } else {
                param = c.n_old_fine_porta_up_down;
            }
        }
        if c.is_first_tick && c.n_period != 0 && param != 0 {
            self.do_freq_slide_chn(n, param as i32, false);
        }
    }

    /// `ExtraFinePortamentoDown()`
    pub fn extra_fine_portamento_down(&mut self, n: usize, mut param: u8) {
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if ty == MOD_TYPE_XM {
            if param != 0 {
                c.n_old_extra_fine_porta_up_down = (c.n_old_extra_fine_porta_up_down & 0xF0) | (param & 0x0F);
            } else {
                param = c.n_old_extra_fine_porta_up_down & 0x0F;
            }
        } else if ty == MOD_TYPE_MT2 {
            if param != 0 {
                c.n_old_fine_porta_up_down = param;
            } else {
                param = c.n_old_fine_porta_up_down;
            }
        }
        if c.is_first_tick && c.n_period != 0 && param != 0 {
            self.do_freq_slide_chn(n, -(param as i32), false);
            self.period_clamp_after_fine_down(n);
        }
    }

    /// `SetFinetune()`
    pub fn set_finetune(&mut self, n: usize, is_smooth: bool) {
        let x = self.calculate_x_param(self.m_ps.m_n_pattern, self.m_ps.m_n_row, n as u16) as i32 - 0x8000;
        let mut new_tuning = x.clamp(i16::MIN as i32, i16::MAX as i32) as i16;
        if is_smooth {
            let ticks_left = self.m_ps.ticks_on_row() as i32 - self.m_ps.m_n_tick_count as i32;
            if ticks_left > 1 {
                let step = (new_tuning as i32 - ch!(self, n).micro_tuning as i32) / ticks_left;
                new_tuning = (ch!(self, n).micro_tuning as i32 + step).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            }
        }
        ch!(self, n).micro_tuning = new_tuning;
    }

    /// `NoteSlide()`
    pub fn note_slide(&mut self, n: usize, param: u32, slide_up: bool, retrig: bool) {
        let first = self.song(SONG_FIRSTTICK);
        {
            let c = &mut ch!(self, n);
            if first {
                if param & 0xF0 != 0 {
                    c.note_slide_param = (param & 0xF0) as u8 | (c.note_slide_param & 0x0F);
                }
                if param & 0x0F != 0 {
                    c.note_slide_param = (c.note_slide_param & 0xF0) | (param & 0x0F) as u8;
                }
                c.note_slide_counter = c.note_slide_param >> 4;
            }
        }
        let do_trigger = if self.get_type() == MOD_TYPE_OKT {
            (ch!(self, n).note_slide_param & 0xF0) == 0x10 || first
        } else if !first {
            ch!(self, n).note_slide_counter = ch!(self, n).note_slide_counter.wrapping_sub(1);
            ch!(self, n).note_slide_counter == 0
        } else {
            false
        };
        if do_trigger {
            let c = &ch!(self, n);
            let speed = c.note_slide_param >> 4;
            let steps = (c.note_slide_param & 0x0F) as i32;
            let delta = if slide_up { steps } else { -steps };
            let (ft, c5, per) = (c.n_fine_tune as i32, c.n_c5_speed as u32, c.n_period as u32);
            let note = (delta + self.get_note_from_period(per, ft, c5) as i32) as u32;
            let p = self.get_period_from_note(note, ft, c5);
            let c = &mut ch!(self, n);
            c.note_slide_counter = speed;
            c.n_period = p as i32;
            if retrig {
                c.position = SamplePosition(0);
            }
        }
    }

    /// `GetVolCmdTonePorta()`
    pub fn get_vol_cmd_tone_porta(&self, m: &ModCommand, start_tick: u32) -> (u16, bool) {
        let ty = self.get_type();
        if ty
            & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_AMS | MOD_TYPE_DMF | MOD_TYPE_DBM | MOD_TYPE_IMF | MOD_TYPE_PSM | MOD_TYPE_J2B | MOD_TYPE_ULT | MOD_TYPE_OKT | MOD_TYPE_MT2 | MOD_TYPE_MDL)
            != 0
        {
            (ImpulseTrackerPortaVolCmd[(m.vol & 0x0F) as usize] as u16, false)
        } else {
            let mut clear = false;
            let mut vol = m.vol as u16;
            if m.command == CMD_TONEPORTAMENTO && ty == MOD_TYPE_XM {
                clear = true;
                vol *= 2;
            }
            if self.pb(kFT2PortaDelay) && start_tick != 0 {
                (0, clear)
            } else {
                (vol * 16, clear)
            }
        }
    }

    /// `TonePortamento()`
    pub fn tone_portamento(&mut self, n: usize, mut param: u16) {
        ch!(self, n).dw_flags |= CHN_PORTAMENTO;
        if (!self.song(SONG_ITCOMPATGXX) && self.pb(kITPortaMemoryShare)) || self.get_type() == MOD_TYPE_PLM {
            if param == 0 {
                param = ch!(self, n).n_old_porta_up as u16;
            }
            ch!(self, n).n_old_porta_up = param as u8;
            ch!(self, n).n_old_porta_down = param as u8;
        }
        if param != 0 {
            ch!(self, n).portamento_slide = param;
        }
        let ty = self.get_type();
        let mut do_porta = !ch!(self, n).is_first_tick
            || (ty & (MOD_TYPE_DBM | MOD_TYPE_669)) != 0
            || (self.m_ps.m_n_music_speed == 1 && self.pb(kSlidesAtSpeed1))
            || (ty == MOD_TYPE_MED && self.song(SONG_FASTVOLSLIDES));
        let mut delta = ch!(self, n).portamento_slide as i32;
        if ty == MOD_TYPE_PLM && delta >= 0xF0 {
            delta -= 0xF0;
            do_porta = ch!(self, n).is_first_tick;
        }
        let c = &ch!(self, n);
        if c.n_period != 0 && c.n_portamento_dest != 0 && do_porta {
            delta *= if ty == MOD_TYPE_669 { 2 } else { 4 };
            if !self.periods_are_frequencies() {
                delta = -delta;
            }
            if c.n_period < c.n_portamento_dest || c.porta_target_reached {
                self.do_freq_slide_chn(n, delta, true);
                let c = &mut ch!(self, n);
                if c.n_period > c.n_portamento_dest {
                    c.n_period = c.n_portamento_dest;
                }
            } else if c.n_period > c.n_portamento_dest {
                self.do_freq_slide_chn(n, -delta, true);
                let reset_dir = self.pb(kFT2PortaResetDirection);
                let c = &mut ch!(self, n);
                if c.n_period < c.n_portamento_dest {
                    c.n_period = c.n_portamento_dest;
                }
                if c.n_period == c.n_portamento_dest && reset_dir {
                    c.porta_target_reached = true;
                }
            }
        }
        if ch!(self, n).n_period == ch!(self, n).n_portamento_dest && (self.pb(kITPortaTargetReached) || ty == MOD_TYPE_MOD) {
            ch!(self, n).n_portamento_dest = 0;
        }
    }

    /// `Vibrato()`
    pub fn vibrato(&mut self, n: usize, param: u32) {
        let c = &mut ch!(self, n);
        if param & 0x0F != 0 {
            c.n_vibrato_depth = ((param & 0x0F) * 4) as u8;
        }
        if param & 0xF0 != 0 {
            c.n_vibrato_speed = ((param >> 4) & 0x0F) as u8;
        }
        c.dw_flags |= CHN_VIBRATO;
    }

    /// `FineVibrato()`
    pub fn fine_vibrato(&mut self, n: usize, param: u32) {
        let mem = self.pb(kST3VibratoMemory);
        let c = &mut ch!(self, n);
        if param & 0x0F != 0 {
            c.n_vibrato_depth = (param & 0x0F) as u8;
        }
        if param & 0xF0 != 0 {
            c.n_vibrato_speed = ((param >> 4) & 0x0F) as u8;
        }
        c.dw_flags |= CHN_VIBRATO;
        if mem && (param & 0x0F) != 0 {
            c.n_vibrato_depth = c.n_vibrato_depth.wrapping_mul(4);
        }
    }

    /// `Panbrello()`
    pub fn panbrello(&mut self, n: usize, param: u32) {
        let c = &mut ch!(self, n);
        if param & 0x0F != 0 {
            c.n_panbrello_depth = (param & 0x0F) as u8;
        }
        if param & 0xF0 != 0 {
            c.n_panbrello_speed = ((param >> 4) & 0x0F) as u8;
        }
    }

    /// `Panning()`
    pub fn panning(&mut self, n: usize, mut param: u32, pan_bits: PanningType) {
        if self.pb(kMODIgnorePanning) {
            return;
        }
        let pan_override = self.pb(kPanOverride);
        let surround_pan = self.song(SONG_SURROUNDPAN);
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if !surround_pan && (pan_bits == PanningType::Pan8bit || pan_override) {
            c.dw_flags &= !CHN_SURROUND;
        }
        match pan_bits {
            PanningType::Pan4bit => c.n_pan = ((param * 256 + 8) / 15) as i32,
            PanningType::Pan6bit => {
                if param > 64 {
                    param = 64;
                }
                c.n_pan = (param * 4) as i32;
            }
            PanningType::Pan8bit => {
                if (ty & (MOD_TYPE_S3M | MOD_TYPE_DSM | MOD_TYPE_AMF0 | MOD_TYPE_AMF | MOD_TYPE_MTM)) == 0 {
                    c.n_pan = param as i32;
                } else if param <= 0x80 {
                    c.n_pan = (param << 1) as i32;
                } else if param == 0xA4 {
                    c.dw_flags |= CHN_SURROUND;
                    c.n_pan = 0x80;
                }
            }
        }
        c.dw_flags |= CHN_FASTVOLRAMP;
        c.n_restore_pan_on_new_note = 0;
        if pan_override {
            c.n_pan_swing = 0;
            c.n_panbrello_offset = 0;
        }
    }

    /// `VolumeSlide()`
    pub fn volume_slide(&mut self, n: usize, mut param: u8) {
        if param != 0 {
            ch!(self, n).n_old_volume_slide = param;
        } else {
            param = ch!(self, n).n_old_volume_slide;
        }
        let ty = self.get_type();
        if (ty & (MOD_TYPE_MOD | MOD_TYPE_XM | MOD_TYPE_MT2 | MOD_TYPE_MED | MOD_TYPE_DIGI | MOD_TYPE_STP | MOD_TYPE_DTM)) != 0 {
            if param & 0xF0 != 0 {
                param &= 0xF0;
            } else {
                param &= 0x0F;
            }
        }
        let mut new_volume = ch!(self, n).n_volume;
        let first = ch!(self, n).is_first_tick;
        let fast = self.song(SONG_FASTVOLSLIDES);
        if (ty & (MOD_TYPE_MOD | MOD_TYPE_XM | MOD_TYPE_AMF0 | MOD_TYPE_MED | MOD_TYPE_DIGI)) == 0 {
            if (param & 0x0F) == 0x0F {
                if param & 0xF0 != 0 {
                    self.fine_volume_up(n, param >> 4, false);
                    return;
                } else if first && !fast {
                    new_volume -= 0x0F * 4;
                }
            } else if (param & 0xF0) == 0xF0 {
                if param & 0x0F != 0 {
                    self.fine_volume_down(n, param & 0x0F, false);
                    return;
                } else if first && !fast {
                    new_volume += 0x0F * 4;
                }
            }
        }
        if !first || fast || (self.m_ps.m_n_music_speed == 1 && ty == MOD_TYPE_DBM) {
            if param & 0x0F != 0 {
                if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) == 0 || (param & 0xF0) == 0 {
                    new_volume -= ((param & 0x0F) as i32) * 4;
                }
            } else {
                new_volume += ((param & 0xF0) >> 2) as i32;
            }
            if ty == MOD_TYPE_MOD {
                ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
            }
        }
        ch!(self, n).n_volume = new_volume.clamp(0, 256);
    }

    /// `PanningSlide()`
    pub fn panning_slide(&mut self, n: usize, mut param: u8, memory: bool) {
        if memory {
            if param != 0 {
                ch!(self, n).n_old_pan_slide = param;
            } else {
                param = ch!(self, n).n_old_pan_slide;
            }
        }
        let ty = self.get_type();
        let xm = (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0;
        if xm {
            if param & 0xF0 != 0 {
                param &= 0xF0;
            } else {
                param &= 0x0F;
            }
        }
        let first = self.song(SONG_FIRSTTICK);
        let mut slide: i32 = 0;
        if !xm {
            if (param & 0x0F) == 0x0F && (param & 0xF0) != 0 {
                if first {
                    slide = -(((param & 0xF0) / 4) as i32);
                }
            } else if (param & 0xF0) == 0xF0 && (param & 0x0F) != 0 {
                if first {
                    slide = (param & 0x0F) as i32 * 4;
                }
            } else if !first {
                if param & 0x0F != 0 {
                    if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) == 0 || (param & 0xF0) == 0 {
                        slide = (param & 0x0F) as i32 * 4;
                    }
                } else {
                    slide = -(((param & 0xF0) / 4) as i32);
                }
            }
        } else if !first {
            if param & 0xF0 != 0 {
                slide = ((param & 0xF0) / 4) as i32;
            } else {
                slide = -((param & 0x0F) as i32 * 4);
            }
            if self.pb(kFT2PanSlide) {
                slide /= 4;
            }
        }
        if slide != 0 {
            let c = &mut ch!(self, n);
            c.n_pan = (slide + c.n_pan).clamp(0, 256);
            c.n_restore_pan_on_new_note = 0;
        }
    }

    /// `FineVolumeUp()`
    pub fn fine_volume_up(&mut self, n: usize, mut param: u8, vol_col: bool) {
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if ty == MOD_TYPE_XM {
            if param != 0 {
                c.n_old_fine_vol_up_down = (param << 4) | (c.n_old_fine_vol_up_down & 0x0F);
            } else {
                param = c.n_old_fine_vol_up_down >> 4;
            }
        } else if vol_col {
            if param != 0 {
                c.n_old_vol_param = param;
            } else {
                param = c.n_old_vol_param;
            }
        } else if param != 0 {
            c.n_old_fine_vol_up_down = param;
        } else {
            param = c.n_old_fine_vol_up_down;
        }
        if c.is_first_tick {
            c.n_volume += param as i32 * 4;
            if c.n_volume > 256 {
                c.n_volume = 256;
            }
            if ty & MOD_TYPE_MOD != 0 {
                c.dw_flags |= CHN_FASTVOLRAMP;
            }
        }
    }

    /// `FineVolumeDown()`
    pub fn fine_volume_down(&mut self, n: usize, mut param: u8, vol_col: bool) {
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        if ty == MOD_TYPE_XM {
            if param != 0 {
                c.n_old_fine_vol_up_down = param | (c.n_old_fine_vol_up_down & 0xF0);
            } else {
                param = c.n_old_fine_vol_up_down & 0x0F;
            }
        } else if vol_col {
            if param != 0 {
                c.n_old_vol_param = param;
            } else {
                param = c.n_old_vol_param;
            }
        } else if param != 0 {
            c.n_old_fine_vol_up_down = param;
        } else {
            param = c.n_old_fine_vol_up_down;
        }
        if c.is_first_tick {
            c.n_volume -= param as i32 * 4;
            if c.n_volume < 0 {
                c.n_volume = 0;
            }
            if ty & MOD_TYPE_MOD != 0 {
                c.dw_flags |= CHN_FASTVOLRAMP;
            }
        }
    }

    /// `Tremolo()`
    pub fn tremolo(&mut self, n: usize, param: u32) {
        let c = &mut ch!(self, n);
        if param & 0x0F != 0 {
            c.n_tremolo_depth = ((param & 0x0F) << 2) as u8;
        }
        if param & 0xF0 != 0 {
            c.n_tremolo_speed = ((param >> 4) & 0x0F) as u8;
        }
        c.dw_flags |= CHN_TREMOLO;
    }

    /// `ChannelVolSlide()`
    pub fn channel_vol_slide(&mut self, n: usize, mut param: u8) {
        let first = self.song(SONG_FIRSTTICK);
        let ty = self.get_type();
        let c = &mut ch!(self, n);
        let mut slide: i32 = 0;
        if param != 0 {
            c.n_old_chn_vol_slide = param;
        } else {
            param = c.n_old_chn_vol_slide;
        }
        if (param & 0x0F) == 0x0F && (param & 0xF0) != 0 {
            if first {
                slide = (param >> 4) as i32;
            }
        } else if (param & 0xF0) == 0xF0 && (param & 0x0F) != 0 {
            if first {
                slide = -((param & 0x0F) as i32);
            }
        } else if !first {
            if param & 0x0F != 0 {
                if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_J2B | MOD_TYPE_DBM)) == 0 || (param & 0xF0) == 0 {
                    slide = -((param & 0x0F) as i32);
                }
            } else {
                slide = ((param & 0xF0) >> 4) as i32;
            }
        }
        if slide != 0 {
            c.n_global_vol = (slide + c.n_global_vol).clamp(0, 64);
        }
    }
}

/// `MOD2XMFineTune()`
pub fn mod2xm_fine_tune(v: i32) -> i8 {
    ((v as u8) << 4) as i8
}
/// `XM2MODFineTune()`
pub fn xm2mod_fine_tune(v: i32) -> i8 {
    ((v as u8) >> 4) as i8
}

/// `MIDIEvents::GetEventLength()`
fn midi_event_length(status: u8) -> u32 {
    match status & 0xF0 {
        0xC0 | 0xD0 => 2,
        0xF0 => match status {
            0xF1 | 0xF3 => 2,
            0xF2 => 3,
            _ => 1,
        },
        _ => 3,
    }
}

impl SoundFile {
    /// `ExtendedMODCommands()`
    pub fn extended_mod_commands(&mut self, n: usize, param: u8) {
        let command = param & 0xF0;
        let param = param & 0x0F;
        let ty = self.get_type();
        let first = self.song(SONG_FIRSTTICK);
        match command {
            0x00 => {
                for c in 0..self.m_n_channels as usize {
                    self.m_ps.chn[c].set(CHN_AMIGAFILTER, param & 1 == 0);
                }
            }
            0x10 => {
                if param != 0 || (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                    self.fine_portamento_up(n, param);
                }
            }
            0x20 => {
                if param != 0 || (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                    self.fine_portamento_down(n, param);
                }
            }
            0x30 => ch!(self, n).set(CHN_GLISSANDO, param != 0),
            0x40 => ch!(self, n).n_vibrato_type = param & 0x07,
            0x50 => {
                if !first {
                    return;
                }
                let is_note_row = ch!(self, n).row_command.is_note();
                if (ty & (MOD_TYPE_MOD | MOD_TYPE_DIGI | MOD_TYPE_AMF0 | MOD_TYPE_MED)) != 0 {
                    ch!(self, n).n_fine_tune = mod2xm_fine_tune(param as i32) as i16;
                    if ch!(self, n).n_period != 0 && is_note_row {
                        self.refresh_period_from_note(n);
                    }
                } else if ty == MOD_TYPE_MTM {
                    if is_note_row {
                        if let Some(s) = ch!(self, n).p_mod_sample {
                            self.samples[s as usize].n_fine_tune = param as i8;
                            ch!(self, n).n_fine_tune = param as i16;
                            if ch!(self, n).n_period != 0 {
                                self.refresh_period_from_note(n);
                            }
                        }
                    }
                } else if is_note_row {
                    ch!(self, n).n_fine_tune = mod2xm_fine_tune(param as i32 - 8) as i16;
                    if ch!(self, n).n_period != 0 {
                        self.refresh_period_from_note(n);
                    }
                }
            }
            0x60 => {
                if first {
                    self.pattern_loop(n, param & 0x0F);
                }
            }
            0x70 => ch!(self, n).n_tremolo_type = param & 0x07,
            0x80 => {
                if first {
                    self.panning(n, param as u32, PanningType::Pan4bit);
                }
            }
            0x90 => self.retrig_note(n, param as i32, 0),
            0xA0 => {
                if param != 0 || (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                    self.fine_volume_up(n, param, false);
                }
            }
            0xB0 => {
                if param != 0 || (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                    self.fine_volume_down(n, param, false);
                }
            }
            0xC0 => self.note_cut(n, param as u32, false),
            0xF0 => {
                if ty == MOD_TYPE_MOD {
                    ch!(self, n).n_efx_speed = param;
                    if first {
                        self.invert_loop(n);
                    }
                } else {
                    ch!(self, n).n_active_macro = param;
                }
            }
            _ => {}
        }
    }

    fn refresh_period_from_note(&mut self, n: usize) {
        let c = &ch!(self, n);
        let p = self.get_period_from_note(c.n_note as u32, c.n_fine_tune as i32, c.n_c5_speed as u32);
        ch!(self, n).n_period = p as i32;
    }

    /// `ExtendedS3MCommands()`
    pub fn extended_s3m_commands(&mut self, n: usize, param: u8) {
        let command = param & 0xF0;
        let mut param = param & 0x0F;
        let ty = self.get_type();
        let first = self.song(SONG_FIRSTTICK);
        let it_vib = self.pb(kITVibratoTremoloPanbrello);
        match command {
            0x10 => ch!(self, n).set(CHN_GLISSANDO, param != 0),
            0x20 => {
                if !first {
                    return;
                }
                if ty != MOD_TYPE_669 {
                    ch!(self, n).n_c5_speed = S3MFineTuneTable[param as usize] as i32;
                    ch!(self, n).n_fine_tune = mod2xm_fine_tune(param as i32) as i16;
                    if ch!(self, n).n_period != 0 {
                        self.refresh_period_from_note(n);
                    }
                } else if let Some(s) = ch!(self, n).p_mod_sample {
                    ch!(self, n).n_c5_speed = self.samples[s as usize].n_c5_speed as i32 + param as i32 * 80;
                }
            }
            0x30 => {
                ch!(self, n).n_vibrato_type = if ty == MOD_TYPE_S3M {
                    param & 0x03
                } else if it_vib {
                    if param < 0x04 { param } else { 0 }
                } else {
                    param & 0x07
                };
            }
            0x40 => {
                ch!(self, n).n_tremolo_type = if ty == MOD_TYPE_S3M {
                    param & 0x03
                } else if it_vib {
                    if param < 0x04 { param } else { 0 }
                } else {
                    param & 0x07
                };
            }
            0x50 => {
                if it_vib {
                    ch!(self, n).n_panbrello_type = if param < 0x04 { param } else { 0 };
                    ch!(self, n).n_panbrello_pos = 0;
                } else {
                    ch!(self, n).n_panbrello_type = param & 0x07;
                }
            }
            0x60 => {
                if first && self.m_ps.m_n_tick_count == 0 {
                    self.m_ps.m_n_frame_delay += param as u32;
                }
            }
            0x70 => {
                if !first {
                    return;
                }
                match param {
                    0..=2 => {
                        for i in self.m_n_channels as usize..MAX_CHANNELS {
                            if self.m_ps.chn[i].n_master_chn as usize == n + 1 {
                                if param == 1 {
                                    self.key_off(i);
                                } else if param == 2 {
                                    self.m_ps.chn[i].dw_flags |= CHN_NOTEFADE;
                                } else {
                                    self.m_ps.chn[i].dw_flags |= CHN_NOTEFADE;
                                    self.m_ps.chn[i].n_fade_out_vol = 0;
                                }
                            }
                        }
                    }
                    _ => {
                        let ty = self.get_type();
                        let c = &mut ch!(self, n);
                        match param {
                            0x3 => c.n_nna = NewNoteAction::NoteCut,
                            0x4 => c.n_nna = NewNoteAction::Continue,
                            0x5 => c.n_nna = NewNoteAction::NoteOff,
                            0x6 => c.n_nna = NewNoteAction::NoteFade,
                            0x7 => c.vol_env.flags &= !ENV_ENABLED,
                            0x8 => c.vol_env.flags |= ENV_ENABLED,
                            0x9 => c.pan_env.flags &= !ENV_ENABLED,
                            0xA => c.pan_env.flags |= ENV_ENABLED,
                            0xB => c.pitch_env.flags &= !ENV_ENABLED,
                            0xC => c.pitch_env.flags |= ENV_ENABLED,
                            0xD | 0xE => {
                                if ty == MOD_TYPE_MPT {
                                    c.pitch_env.flags |= ENV_ENABLED;
                                    if param != 0xD {
                                        c.pitch_env.flags |= ENV_FILTER;
                                    } else {
                                        c.pitch_env.flags &= !ENV_FILTER;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            0x80 => {
                if first {
                    self.panning(n, param as u32, PanningType::Pan4bit);
                }
            }
            0x90 => self.extended_channel_effect(n, param as u32),
            0xA0 => {
                if first {
                    ch!(self, n).n_old_hi_offset = param;
                    if !self.pb(kITHighOffsetNoRetrig) && ch!(self, n).row_command.is_note() {
                        let pos = (param as u32) << 16;
                        if pos < ch!(self, n).n_length {
                            ch!(self, n).position.set_int(pos as i32);
                        }
                    }
                }
            }
            0xB0 => {
                if first {
                    self.pattern_loop(n, param & 0x0F);
                }
            }
            0xC0 => {
                if param == 0 {
                    if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
                        param = 1;
                    } else if ty == MOD_TYPE_S3M {
                        return;
                    }
                }
                let stops = self.pb(kITSCxStopsSample) || ty == MOD_TYPE_S3M;
                self.note_cut(n, param as u32, stops);
            }
            0xF0 => {
                if ty != MOD_TYPE_S3M {
                    ch!(self, n).n_active_macro = param;
                }
            }
            _ => {}
        }
    }

    /// `ExtendedChannelEffect()`
    pub fn extended_channel_effect(&mut self, n: usize, param: u32) {
        if !self.song(SONG_FIRSTTICK) {
            return;
        }
        match param & 0x0F {
            0x00 => ch!(self, n).dw_flags &= !CHN_SURROUND,
            0x01 => {
                ch!(self, n).dw_flags |= CHN_SURROUND;
                ch!(self, n).n_pan = 128;
            }
            0x08 => {
                ch!(self, n).dw_flags &= !CHN_REVERB;
                ch!(self, n).dw_flags |= CHN_NOREVERB;
            }
            0x09 => {
                ch!(self, n).dw_flags &= !CHN_NOREVERB;
                ch!(self, n).dw_flags |= CHN_REVERB;
            }
            0x0A => self.m_song_flags &= !SONG_SURROUNDPAN,
            0x0B => self.m_song_flags |= SONG_SURROUNDPAN,
            0x0C => self.m_song_flags &= !SONG_MPTFILTERMODE,
            0x0D => self.m_song_flags |= SONG_MPTFILTERMODE,
            0x0E => ch!(self, n).dw_flags &= !CHN_PINGPONGFLAG,
            0x0F => {
                let c = &mut ch!(self, n);
                if c.position.is_zero() && c.n_length != 0 && (c.row_command.is_note() || !c.has(CHN_LOOP)) {
                    c.position = SamplePosition::new((c.n_length - 1) as i32, u32::MAX);
                }
                c.dw_flags |= CHN_PINGPONGFLAG;
            }
            _ => {}
        }
    }

    /// `InvertLoop()` (MOD EFx)
    pub fn invert_loop(&mut self, n: usize) {
        if self.get_type() != MOD_TYPE_MOD || ch!(self, n).n_efx_speed == 0 {
            return;
        }
        let Some(s) = ch!(self, n).p_mod_sample else { return };
        let smp = &self.samples[s as usize];
        if !smp.has_sample_data() || smp.u_flags & (CHN_LOOP | CHN_SUSTAINLOOP) == 0 {
            return;
        }
        let c = &mut ch!(self, n);
        c.n_efx_delay = c.n_efx_delay.wrapping_add(ModEFxTable[(c.n_efx_speed & 0x0F) as usize]);
        if c.n_efx_delay < 128 {
            return;
        }
        c.n_efx_delay = 0;
        let smp = &self.samples[s as usize];
        let (ls, le) = if smp.u_flags & CHN_LOOP != 0 { (smp.n_loop_start, smp.n_loop_end) } else { (smp.n_sustain_start, smp.n_sustain_end) };
        let c = &mut self.m_ps.chn[n];
        c.n_efx_offset += 1;
        if c.n_efx_offset >= le - ls {
            c.n_efx_offset = 0;
        }
        let off = c.n_efx_offset;
        let it_pp = self.pb(kITPingPongMode);
        let smp = &mut self.samples[s as usize];
        let bps = smp.bytes_per_sample() as usize;
        let at = smp.base + (ls + off) as usize * bps;
        for b in &mut smp.data[at..at + bps] {
            *b = !*b;
        }
        smp.precompute_loops(it_pp);
    }

    /// `ProcessMIDIMacro()`: only the internal (filter) macros and the MIDI reset messages have an effect
    /// without plugins
    pub fn process_midi_macro(&mut self, n: usize, is_smooth: bool, macro_text: &str, param: u8) {
        let mut out = self.parse_midi_macro(n, is_smooth, macro_text, param);
        let mut out_size = out.len();
        let mut send_pos = 0usize;
        let mut running_status = 0u8;
        while send_pos < out_size {
            let mut send_len = 0usize;
            if out[send_pos] == 0xF0 {
                if out_size - send_pos >= 4 && (out[send_pos + 1] == 0xF0 || out[send_pos + 1] == 0xF1) {
                    send_len = 4;
                } else {
                    for i in send_pos + 1..out_size {
                        if out[i] == 0xF7 {
                            send_len = i - send_pos + 1;
                            break;
                        }
                    }
                    if send_len == 0 {
                        out.push(0xF7);
                        out_size += 1;
                        send_len = out_size - send_pos;
                    }
                }
            } else if out[send_pos] & 0x80 == 0 {
                if running_status != 0 {
                    send_pos -= 1;
                    out[send_pos] = running_status;
                } else {
                    send_pos += 1;
                }
                continue;
            } else {
                send_len = (midi_event_length(out[send_pos]) as usize).min(out_size - send_pos);
            }
            if send_len == 0 {
                break;
            }
            if out[send_pos] < 0xF0 {
                running_status = out[send_pos];
            }
            let msg: Vec<u8> = out[send_pos..send_pos + send_len].to_vec();
            self.send_midi_data(n, is_smooth, &msg);
            send_pos += send_len;
        }
    }

    /// `ParseMIDIMacro()`
    fn parse_midi_macro(&mut self, n: usize, is_smooth: bool, macro_text: &str, param: u8) -> Vec<u8> {
        let cap = macro_text.len() + 1;
        let mut out = vec![0u8; cap];
        let last_zxx = ch!(self, n).last_zxx_param;
        let mut update_zxx: u8 = 0xFF;
        let mut first_nibble = true;
        let mut out_pos = 0usize;
        for &mc in macro_text.as_bytes() {
            if out_pos >= out.len() {
                break;
            }
            let mut is_nibble = false;
            let mut data: u8 = 0;
            let c = &ch!(self, n);
            match mc {
                b'0'..=b'9' => {
                    is_nibble = true;
                    data = mc - b'0';
                }
                b'A'..=b'F' => {
                    is_nibble = true;
                    data = mc - b'A' + 0x0A;
                }
                b'c' => {
                    is_nibble = true;
                    data = 0;
                }
                b'n' => {
                    if is_note(c.n_last_note) {
                        data = c.n_last_note - NOTE_MIN;
                    }
                }
                b'v' => {
                    let swing = if self.pb(kITSwingBehaviour) || self.pb(kMPTOldSwingBehaviour) { c.n_vol_swing as i32 } else { 0 };
                    let vol = muldiv((c.n_volume + swing) * self.m_ps.m_n_global_volume, c.n_global_vol * c.n_ins_vol, 1 << 20);
                    data = (vol / 2).clamp(1, 127) as u8;
                }
                b'u' => {
                    let vol = muldiv(c.n_calc_volume * self.m_ps.m_n_global_volume, c.n_global_vol * c.n_ins_vol, 1 << 26);
                    data = (vol / 2).clamp(1, 127) as u8;
                }
                b'x' => data = (c.n_pan / 2).min(127) as u8,
                b'y' => data = (c.n_real_pan / 2).min(127) as u8,
                b'a' | b'b' | b'p' => {}
                b'o' => data = ((c.old_offset >> 8) & 0xFF) as u8,
                b'h' => {
                    let h = if n >= self.m_n_channels as usize { c.n_master_chn as usize - 1 } else { n };
                    data = (h & 0x7F) as u8;
                }
                b'm' => data = if c.has(CHN_PINGPONGFLAG) { 1 } else { 0 },
                b'z' => {
                    data = param;
                    if is_smooth && c.last_zxx_param < 0x80 && (out_pos < 3 || out[out_pos - 3] != 0xF0 || out[out_pos - 2] < 0xF0) {
                        data = self.calculate_smooth_param_change(last_zxx as f32, data as f32) as u8;
                        ch!(self, n).last_zxx_param = data;
                        update_zxx = 0x80;
                    } else if update_zxx == 0xFF {
                        update_zxx = data;
                    }
                }
                b's' => {
                    let mut start = out_pos;
                    loop {
                        if start == 0 {
                            break;
                        }
                        start -= 1;
                        if out[start] == 0xF0 {
                            break;
                        }
                    }
                    if out_pos - start < 5 || out[start] != 0xF0 {
                        continue;
                    }
                    for p in start + 5..out_pos {
                        data = data.wrapping_add(out[p]);
                    }
                    data = (!data).wrapping_add(1) & 0x7F;
                }
                _ => continue,
            }
            if is_nibble {
                if first_nibble {
                    out[out_pos] = data;
                } else {
                    out[out_pos] = (out[out_pos] << 4) | data;
                    out_pos += 1;
                }
                first_nibble = !first_nibble;
            } else {
                if !first_nibble {
                    out_pos += 1;
                }
                if out_pos < out.len() {
                    out[out_pos] = data;
                }
                out_pos += 1;
                first_nibble = true;
            }
        }
        if !first_nibble {
            out_pos += 1;
        }
        if update_zxx < 0x80 {
            ch!(self, n).last_zxx_param = update_zxx;
        }
        out.truncate(out_pos.min(cap));
        out
    }

    /// `CalculateSmoothParamChange()`
    fn calculate_smooth_param_change(&self, current: f32, param: f32) -> f32 {
        let ticks_left = self.m_ps.ticks_on_row().wrapping_sub(self.m_ps.m_n_tick_count);
        if ticks_left > 1 {
            let step = (param - current) / ticks_left as f32;
            current + step
        } else {
            param
        }
    }

    /// `SendMIDIData()` (internal messages only)
    fn send_midi_data(&mut self, n: usize, is_smooth: bool, m: &[u8]) {
        if m.is_empty() {
            return;
        }
        if m[0] == 0xFA || m[0] == 0xFC || m[0] == 0xFF {
            for c in 0..self.m_n_channels as usize {
                self.m_ps.chn[c].n_cut_off = 0x7F;
                self.m_ps.chn[c].n_resonance = 0;
            }
        }
        if m.len() == 4 && m[0] == 0xF0 && (m[1] == 0xF0 || m[1] == 0xF1) {
            let is_ext = m[1] == 0xF1;
            let code = m[2];
            let param = m[3];
            let sat_round = |v: f32| -> u8 { v.round().clamp(0.0, 255.0) as u8 };
            if code == 0x00 && !is_ext && param < 0x80 {
                let v = if !is_smooth { param } else { sat_round(self.calculate_smooth_param_change(ch!(self, n).n_cut_off as f32, param as f32)) };
                ch!(self, n).n_cut_off = v;
                ch!(self, n).n_restore_cutoff_on_new_note = 0;
                let reset = !ch!(self, n).has(CHN_FILTER);
                self.setup_channel_filter(n, reset, 256);
            } else if code == 0x01 && !is_ext && param < 0x80 {
                let v = if !is_smooth { param } else { sat_round(self.calculate_smooth_param_change(ch!(self, n).n_resonance as f32, param as f32)) };
                ch!(self, n).n_resonance = v;
                ch!(self, n).n_restore_resonance_on_new_note = 0;
                let reset = !ch!(self, n).has(CHN_FILTER);
                self.setup_channel_filter(n, reset, 256);
            } else if code == 0x02 && !is_ext && param < 0x20 {
                ch!(self, n).n_filter_mode = if param >> 4 == 0 { FilterMode::LowPass } else { FilterMode::HighPass };
                let reset = !ch!(self, n).has(CHN_FILTER);
                self.setup_channel_filter(n, reset, 256);
            }
        }
    }

    /// `ProcessSampleOffset()`
    pub fn process_sample_offset(&mut self, n: usize) {
        let m = ch!(self, n).row_command;
        let pat = self.m_ps.m_n_pattern;
        let row = self.m_ps.m_n_row;
        // CalculateXParam with extendedRows
        let (mut offset, extended_rows) = {
            let mut val = self.cell(pat, row, n as u16).param as u32;
            let mut ext = 0u32;
            let mut num_rows = (self.pattern_rows(pat) - row - 1).min(2);
            let mut r = row;
            while num_rows > 0 {
                r += 1;
                let mm = self.cell(pat, r, n as u16);
                if mm.command != CMD_XPARAM {
                    break;
                }
                val = (val << 8) | mm.param as u32;
                num_rows -= 1;
                ext += 1;
            }
            (val, ext)
        };
        let mut high_offset = 0u32;
        if extended_rows == 0 {
            let is_percentage = m.volcmd == VOLCMD_OFFSET && m.vol == 0;
            offset <<= 8;
            if offset != 0 {
                ch!(self, n).old_offset = offset;
            } else if m.volcmd != VOLCMD_OFFSET {
                offset = ch!(self, n).old_offset;
            }
            if !is_percentage {
                high_offset = (ch!(self, n).n_old_hi_offset as u32) << 16;
            }
        }
        if m.volcmd == VOLCMD_OFFSET && m.vol == 0 {
            offset = muldivr_unsigned(ch!(self, n).n_length, offset, 256u32 << (8 * extended_rows.max(1)));
            ch!(self, n).old_offset = offset;
        }
        self.sample_offset(n, offset.wrapping_add(high_offset));
    }

    /// `SampleOffset()`
    pub fn sample_offset(&mut self, n: usize, mut param: u32) {
        if self.pb(kST3OffsetWithoutInstrument) {
            ch!(self, n).prev_note_offset = 0;
        }
        ch!(self, n).prev_note_offset = ch!(self, n).prev_note_offset.wrapping_add(param);
        let ty = self.get_type();
        {
            let c = &ch!(self, n);
            if param >= c.n_loop_end && (ty & (MOD_TYPE_S3M | MOD_TYPE_MTM)) != 0 && c.has(CHN_LOOP) && c.n_loop_end > 0 {
                param = (param - c.n_loop_start) % (c.n_loop_end - c.n_loop_start) + c.n_loop_start;
            }
        }
        if ty == MOD_TYPE_MDL && ch!(self, n).has(CHN_16BIT) {
            param /= 2;
        }
        if ch!(self, n).row_command.is_note() || self.pb(kApplyOffsetWithoutNote) {
            if let Some(ins) = self.ins(ch!(self, n).p_mod_instrument) {
                if ch!(self, n).row_command.is_note() {
                    let smp = ins.keyboard[(ch!(self, n).row_command.note - NOTE_MIN) as usize];
                    if smp == 0 || smp > self.m_n_samples {
                        return;
                    }
                }
            }
            let pt = self.song(SONG_PT_MODE);
            let ft2st3 = self.pb(kFT2ST3OffsetOutOfRange);
            let it_offset = self.pb(kITOffset);
            let old_fx = self.song(SONG_ITOLDEFFECTS);
            let c = &mut ch!(self, n);
            if pt {
                c.position = SamplePosition::new(c.prev_note_offset as i32, 0);
                c.prev_note_offset = c.prev_note_offset.wrapping_add(param);
            } else {
                c.position = SamplePosition::new(param as i32, 0);
            }
            if c.position.uint() >= c.n_length || (c.has(CHN_LOOP) && c.position.uint() >= c.n_loop_end) {
                if ft2st3 || ty == MOD_TYPE_MTM {
                    c.dw_flags |= CHN_FASTVOLRAMP;
                    c.n_period = 0;
                } else if (ty & (MOD_TYPE_XM | MOD_TYPE_MT2 | MOD_TYPE_MOD)) == 0 {
                    if it_offset {
                        if old_fx {
                            c.position = SamplePosition::new(c.n_length as i32, 0);
                        } else {
                            c.position = SamplePosition(0);
                        }
                    } else {
                        c.position = SamplePosition::new(c.n_loop_start as i32, 0);
                        if old_fx && c.n_length > 4 {
                            c.position = SamplePosition::new((c.n_length - 2) as i32, 0);
                        }
                    }
                } else if ty == MOD_TYPE_MOD && c.has(CHN_LOOP) {
                    c.position = SamplePosition::new(c.n_loop_start as i32, 0);
                }
            }
        } else if param < ch!(self, n).n_length && (ty & (MOD_TYPE_MTM | MOD_TYPE_DMF | MOD_TYPE_MDL | MOD_TYPE_PLM)) != 0 {
            ch!(self, n).position = SamplePosition::new(param as i32, 0);
        }
    }

    /// `ReverseSampleOffset()`
    pub fn reverse_sample_offset(&mut self, n: usize, param: u8) {
        let Some(s) = ch!(self, n).p_mod_sample else { return };
        let len = self.samples[s as usize].n_length;
        if len > 0 {
            let c = &mut ch!(self, n);
            c.dw_flags |= CHN_PINGPONGFLAG;
            c.dw_flags &= !CHN_LOOP;
            c.n_length = len;
            c.position = SamplePosition::new(((c.n_length - 1) - ((param as u32) << 8).min(c.n_length - 1)) as i32, 0);
        }
    }

    /// `RetrigNote()`
    pub fn retrig_note(&mut self, n: usize, param: i32, mut offset: i32) {
        let ty = self.get_type();
        let mut retrig_speed = param & 0x0F;
        let mut retrig_count = ch!(self, n).n_retrig_count;
        let mut do_retrig = false;
        let tick = self.m_ps.m_n_tick_count;
        let first = self.song(SONG_FIRSTTICK);

        if self.pb(kITRetrigger) {
            let c = &mut ch!(self, n);
            if tick == 0 && c.row_command.note != 0 {
                c.n_retrig_count = (param & 0x0F) as u8;
            } else if c.n_retrig_count == 0 || {
                c.n_retrig_count -= 1;
                c.n_retrig_count == 0
            } {
                c.n_retrig_count = (param & 0x0F) as u8;
                do_retrig = true;
            }
        } else if self.pb(kFT2Retrigger) && (param & 0x100) != 0 {
            let rc = ch!(self, n).row_command;
            if first {
                if rc.instr > 0 && (rc.note == NOTE_NONE || rc.is_note()) {
                    retrig_count = 1;
                }
                if rc.volcmd == VOLCMD_VOLUME && rc.vol != 0 {
                    ch!(self, n).n_retrig_count = retrig_count;
                    return;
                }
            }
            if retrig_count as i32 >= retrig_speed && (!first || !rc.is_note()) {
                do_retrig = true;
                retrig_count = 0;
            }
        } else if (ty & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 {
            if retrig_speed == 0 {
                retrig_speed = 1;
            }
            if retrig_count != 0 && (retrig_count as i32 % retrig_speed) == 0 {
                do_retrig = true;
            }
            retrig_count = retrig_count.wrapping_add(1);
        } else if ty == MOD_TYPE_MOD {
            let t = tick % self.m_ps.m_n_music_speed;
            if t == 0 && ch!(self, n).row_command.is_note() {
                return;
            }
            if retrig_speed != 0 && (t % retrig_speed as u32) == 0 {
                do_retrig = true;
            }
        } else if ty == MOD_TYPE_MTM {
            do_retrig = tick == (param & 0x0F) as u32 && retrig_speed != 0;
        } else {
            let rc = ch!(self, n).row_command;
            let mut realspeed = retrig_speed;
            if (param & 0x100) != 0 && rc.volcmd == VOLCMD_VOLUME && (rc.param & 0xF0) != 0 {
                realspeed += 1;
            }
            if !first || (param & 0x100) != 0 {
                if realspeed == 0 {
                    realspeed = 1;
                }
                if (param & 0x100) == 0 && self.m_ps.m_n_music_speed != 0 && (tick % realspeed as u32) == 0 {
                    do_retrig = true;
                }
                retrig_count = retrig_count.wrapping_add(1);
            } else if (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                retrig_count = 0;
            }
            if retrig_count as i32 >= realspeed && (tick != 0 || ((param & 0x100) != 0 && rc.note == 0)) {
                do_retrig = true;
            }
            if self.pb(kFT2Retrigger) && param == 0 {
                do_retrig = tick == 0;
            }
        }

        if ch!(self, n).n_length == 0 && self.pb(kITShortSampleRetrig) && !self.has_midi_output(n) {
            return;
        }
        if self.pb(kST3RetrigAfterNoteCut) && ch!(self, n).n_fade_out_vol == 0 {
            return;
        }

        if do_retrig {
            let dv = ((param >> 4) & 0x0F) as usize;
            let mut vol = ch!(self, n).n_volume;
            if dv != 0 {
                if !self.pb(kFT2Retrigger) || ch!(self, n).row_command.volcmd != VOLCMD_VOLUME {
                    if retrigTable1[dv] != 0 {
                        vol = (vol * retrigTable1[dv] as i32) / 16;
                    } else {
                        vol += retrigTable2[dv] as i32 * 4;
                    }
                }
                vol = vol.clamp(0, 256);
                ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
            }
            let note = ch!(self, n).n_new_note as u32;
            let old_period = ch!(self, n).n_period;
            if note >= NOTE_MIN as u32 && note <= NOTE_MAX as u32 && ch!(self, n).n_length != 0 && ty != MOD_TYPE_S3M {
                self.check_nna(n, 0, note as i32, true);
            }
            let mut reset_env = false;
            if (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
                let ri = ch!(self, n).row_command.instr;
                if ri != 0 && param < 0x100 {
                    self.instrument_change(n, ri as u32, false, false, true);
                    reset_env = true;
                }
                if param < 0x100 {
                    reset_env = true;
                }
            }
            let fading = ch!(self, n).has(CHN_NOTEFADE);
            let old_prev = ch!(self, n).prev_note_offset;
            ch!(self, n).prev_note_offset = 0;
            let it_s3m_style = self.pb(kITRetrigger) || (ty == MOD_TYPE_S3M && ch!(self, n).n_length != 0);
            self.note_change(n, note as i32, it_s3m_style, reset_env, false);
            if ch!(self, n).row_command.instr == 0 {
                ch!(self, n).prev_note_offset = old_prev;
            }
            if fading && ty == MOD_TYPE_XM {
                ch!(self, n).dw_flags |= CHN_NOTEFADE;
            }
            ch!(self, n).n_volume = vol;
            if self.m_n_instruments != 0 {
                ch!(self, n).row_command.note = note as u8;
            }
            if (ty & (MOD_TYPE_IT | MOD_TYPE_MPT)) != 0 && ch!(self, n).row_command.note == NOTE_NONE && old_period != 0 {
                ch!(self, n).n_period = old_period;
            }
            if (ty & (MOD_TYPE_S3M | MOD_TYPE_IT | MOD_TYPE_MPT)) == 0 {
                retrig_count = 0;
            }
            if it_s3m_style {
                ch!(self, n).position = SamplePosition(0);
            }
            offset -= 1;
            if ch!(self, n).p_mod_sample.is_some() && offset == 0 {
                let off = ch!(self, n).old_offset;
                self.sample_offset(n, off);
            }
        }
        if self.pb(kFT2Retrigger) && (param & 0x100) != 0 {
            retrig_count = retrig_count.wrapping_add(1);
        }
        if !self.pb(kITRetrigger) {
            ch!(self, n).n_retrig_count = retrig_count;
        }
    }

    /// `PatternLoop()`
    pub fn pattern_loop(&mut self, n: usize, param: u8) {
        if self.pb(kST3NoMutedChannels) && ch!(self, n).has(CHN_MUTE | CHN_SYNCMUTE) {
            return;
        }
        let row = self.m_ps.m_n_row;
        if param == 0 {
            ch!(self, n).n_pattern_loop = row;
            return;
        }
        let ty = self.get_type();
        if ch!(self, n).n_pattern_loop_count != 0 {
            ch!(self, n).n_pattern_loop_count -= 1;
            if ch!(self, n).n_pattern_loop_count == 0 {
                if self.pb(kITPatternLoopTargetReset) || ty == MOD_TYPE_S3M {
                    ch!(self, n).n_pattern_loop = row + 1;
                }
                return;
            }
        } else {
            if !self.pb(kITFT2PatternLoop) && (ty & (MOD_TYPE_MOD | MOD_TYPE_S3M)) == 0 {
                for i in 0..self.m_n_channels as usize {
                    if i != n && self.m_ps.chn[i].n_pattern_loop_count != 0 {
                        return;
                    }
                }
            }
            ch!(self, n).n_pattern_loop_count = param;
        }
        self.m_ps.m_next_pat_start_row = ch!(self, n).n_pattern_loop;
        let target = ch!(self, n).n_pattern_loop;
        if target != ROWINDEX_INVALID {
            if self.m_ps.m_break_row != ROWINDEX_INVALID && self.pb(kFT2PatternLoopWithJumps) {
                self.m_ps.m_break_row = target;
            }
            self.m_ps.m_pat_loop_row = target;
            if self.pb(kITPatternLoopWithJumps) {
                self.m_ps.m_pos_jump = ORDERINDEX_INVALID;
            }
        }
        if ty == MOD_TYPE_S3M {
            let (pl, plc) = (ch!(self, n).n_pattern_loop, ch!(self, n).n_pattern_loop_count);
            for i in 0..self.m_n_channels as usize {
                self.m_ps.chn[i].n_pattern_loop = pl;
                self.m_ps.chn[i].n_pattern_loop_count = plc;
            }
        }
    }

    /// `GlobalVolSlide()` with the memory of channel `mem`
    pub fn global_vol_slide(&mut self, mut param: u8, mem: usize) {
        let mut slide: i32 = 0;
        if param != 0 {
            self.m_ps.chn[mem].n_old_global_vol_slide = param;
        } else {
            param = self.m_ps.chn[mem].n_old_global_vol_slide;
        }
        let ty = self.get_type();
        if (ty & (MOD_TYPE_XM | MOD_TYPE_MT2)) != 0 {
            if param & 0xF0 != 0 {
                param &= 0xF0;
            } else {
                param &= 0x0F;
            }
        }
        let first = self.song(SONG_FIRSTTICK);
        let itlike = (ty & (MOD_TYPE_IT | MOD_TYPE_MPT | MOD_TYPE_IMF | MOD_TYPE_J2B | MOD_TYPE_MID | MOD_TYPE_AMS | MOD_TYPE_DBM)) != 0;
        if (param & 0x0F) == 0x0F && (param & 0xF0) != 0 {
            if first {
                slide = (param >> 4) as i32 * 2;
            }
        } else if (param & 0xF0) == 0xF0 && (param & 0x0F) != 0 {
            if first {
                slide = -((param & 0x0F) as i32 * 2);
            }
        } else if !first {
            if param & 0xF0 != 0 {
                if !itlike || (param & 0x0F) == 0 {
                    slide = ((param & 0xF0) >> 4) as i32 * 2;
                }
            } else {
                slide = -((param & 0x0F) as i32 * 2);
            }
        }
        if slide != 0 {
            if !itlike {
                slide *= 2;
            }
            slide += self.m_ps.m_n_global_volume;
            self.m_ps.m_n_global_volume = slide.clamp(0, 256);
        }
    }

    /// `GetNoteFromPeriod()`
    pub fn get_note_from_period(&self, period: u32, mut fine_tune: i32, c5: u32) -> u32 {
        if period == 0 {
            return 0;
        }
        if self.pb(kFT2Periods) {
            fine_tune += 64;
        }
        let mut min_note = NOTE_MIN as u32;
        let mut count = (NOTE_MAX - NOTE_MIN + 1) as u32;
        let freq = self.periods_are_frequencies();
        while count > 0 {
            let step = count / 2;
            let mid = min_note + step;
            let nn = self.get_period_from_note(mid, fine_tune, c5);
            if (nn > period && !freq) || (nn < period && freq) || nn == 0 {
                min_note = mid + 1;
                count -= step + 1;
            } else {
                count = step;
            }
        }
        min_note
    }

    /// `GetPeriodFromNote()`
    pub fn get_period_from_note(&self, note: u32, mut fine_tune: i32, mut c5: u32) -> u32 {
        if note == NOTE_NONE as u32 || note >= NOTE_MIN_SPECIAL as u32 {
            return 0;
        }
        let note = note - NOTE_MIN as u32;
        let ty = self.get_type();
        if !self.use_finetune_and_transpose() {
            if ty & (MOD_TYPE_MDL | MOD_TYPE_DTM) != 0 {
                return ((FreqS3MTable[(note % 12) as usize] as u32) << 4) >> (note / 12);
            }
            if c5 == 0 {
                c5 = 8363;
            }
            if self.periods_are_frequencies() {
                let f = muldiv_unsigned(c5, LinearSlideUpTable[((note % 12) * 16) as usize].wrapping_shl(note / 12), 65536 << 5);
                f.min(i32::MAX as u32)
            } else if self.song(SONG_LINEARSLIDES) {
                ((FreqS3MTable[(note % 12) as usize] as u32) << 5) >> (note / 12)
            } else {
                c5 = c5.min(u32::MAX >> (note / 12));
                muldiv_unsigned(8363, (FreqS3MTable[(note % 12) as usize] as u32) << 5, c5 << (note / 12))
            }
        } else if ty & (MOD_TYPE_XM | MOD_TYPE_MTM) != 0 {
            let mut note = note;
            if note < 12 {
                note = 12;
            }
            note -= 12;
            if ty == MOD_TYPE_MTM {
                fine_tune *= 16;
            } else if self.pb(kFT2FinetunePrecision) {
                fine_tune &= !7;
            }
            if self.song(SONG_LINEARSLIDES) {
                let mut l = ((NOTE_MAX as i32 - note as i32) << 6) - (fine_tune / 2);
                if l < 1 {
                    l = 1;
                }
                l as u32
            } else {
                let mut finetune = fine_tune;
                let rnote = ((note % 12) << 3) as i32;
                let roct = note / 12;
                let mut rfine = finetune / 16;
                let i = (rnote + rfine + 8).clamp(0, 103);
                let mut per1 = XMPeriodTable[i as usize] as u32;
                if finetune < 0 {
                    rfine -= 1;
                    finetune = -finetune;
                } else {
                    rfine += 1;
                }
                let i = (rnote + rfine + 8).clamp(0, 103);
                let mut per2 = XMPeriodTable[i as usize] as u32;
                let rfine = (finetune & 0x0F) as u32;
                per1 = per1.wrapping_mul(16 - rfine);
                per2 = per2.wrapping_mul(rfine);
                ((per1 + per2) << 1) >> roct
            }
        } else {
            let ft = xm2mod_fine_tune(fine_tune) as i32;
            if ft != 0 || note < 24 || note >= 24 + ProTrackerPeriodTable.len() as u32 {
                let idx = (ft as u32).wrapping_mul(12).wrapping_add(note % 12) as usize;
                ((ProTrackerTunedPeriods[idx] as u32) << 5) >> (note / 12)
            } else {
                (ProTrackerPeriodTable[(note - 24) as usize] as u32) << 2
            }
        }
    }

    /// `GetFreqFromPeriod()`
    pub fn get_freq_from_period(&self, mut period: u32, mut c5: u32, period_frac: i32) -> u32 {
        if period == 0 {
            return 0;
        }
        let ty = self.get_type();
        if ty & (MOD_TYPE_XM | MOD_TYPE_MTM) != 0 {
            if self.pb(kFT2Periods) {
                period &= 0xFFFF;
            }
            if self.song(SONG_LINEARSLIDES) {
                let octave = if self.pb(kFT2Periods) {
                    let div = (9216u32 + 767).wrapping_sub(period) / 768;
                    14u32.wrapping_sub(div) & 0x1F
                } else {
                    (period / 768) + 2
                };
                (XMLinearTable[(period % 768) as usize] << (FREQ_FRACBITS + 2)).wrapping_shr(octave)
            } else {
                if period == 0 {
                    period = 1;
                }
                (((8363u64 * 1712) << FREQ_FRACBITS) / period as u64) as u32
            }
        } else if self.use_finetune_and_transpose() {
            (((3546895u64 * 4) << FREQ_FRACBITS) / period as u64) as u32
        } else if ty == MOD_TYPE_669 {
            (period.wrapping_add(c5).wrapping_sub(8363)) << FREQ_FRACBITS
        } else {
            period = period.min(u32::MAX >> 8);
            let denom = (period << 8).wrapping_add(period_frac as u32);
            if ty & (MOD_TYPE_MDL | MOD_TYPE_DTM) != 0 {
                if c5 == 0 {
                    c5 = 8363;
                }
                return muldiv_unsigned(c5, (1712u32 << 7) << FREQ_FRACBITS, denom);
            }
            if self.periods_are_frequencies() {
                ((((period as u64) << 8) + period_frac as i64 as u64) >> (8 - FREQ_FRACBITS)) as u32
            } else if self.song(SONG_LINEARSLIDES) {
                if c5 == 0 {
                    c5 = 8363;
                }
                muldiv_unsigned(c5, (1712u32 << 8) << FREQ_FRACBITS, denom)
            } else {
                muldiv_unsigned(8363, (1712u32 << 8) << FREQ_FRACBITS, denom)
            }
        }
    }
}
