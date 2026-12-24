//! Sndmix.cpp: the per-tick player (row sequencing, envelopes, vibrato, volume/panning, channel setup for the
//! mixer) and the render loop.
#![allow(clippy::collapsible_if, clippy::collapsible_else_if)]

use crate::behaviour::*;
use crate::snd_fx::ch;
use crate::sndfile::*;
use crate::tables::*;
use crate::types::*;

#[inline]
fn env_node(env: &InstrumentEnvelope, i: u8) -> EnvelopeNode {
    env.nodes.get(i as usize).copied().unwrap_or_default()
}

impl SoundFile {
    /// `ProcessRow()`
    pub fn process_row(&mut self) -> bool {
        loop {
            self.m_ps.m_n_tick_count = self.m_ps.m_n_tick_count.wrapping_add(1);
            if self.m_ps.m_n_tick_count < self.m_ps.ticks_on_row() {
                break;
            }
            let (ignore_row, _) = self.next_row(self.song(SONG_BREAKTOROW));

            if !self.song(SONG_PATTERNLOOP) {
                let ord = self.m_ps.m_n_current_order as usize;
                self.m_ps.m_n_pattern = if ord < self.order.len() { self.order.get(ord) } else { ModSequence::INVALID };
                if (self.m_ps.m_n_pattern as usize) < self.patterns.len() && !self.is_valid_pat(self.m_ps.m_n_pattern) {
                    self.m_ps.m_n_pattern = ModSequence::IGNORE;
                }
                while self.m_ps.m_n_pattern as usize >= self.patterns.len() {
                    if self.m_ps.m_n_pattern == ModSequence::INVALID
                        || self.m_ps.m_n_current_order as usize >= self.order.len()
                    {
                        let mut restart_pos_override = self.order.restart_pos;
                        let cur = self.m_ps.m_n_current_order;
                        if restart_pos_override == 0 && cur as usize <= self.order.len() && cur > 0 {
                            let mut ord = cur - 1;
                            while ord > 0 {
                                if self.order.get(ord as usize) == ModSequence::INVALID {
                                    restart_pos_override = ord + 1;
                                    break;
                                }
                                ord -= 1;
                            }
                        }
                        // libopenmpt sets SONG_BREAKTOROW here, so the C++ reset of speed/tempo/channels that
                        // follows (when the flag is clear) never runs
                        self.song_set(SONG_BREAKTOROW, true);
                        self.m_ps.m_n_current_order = restart_pos_override;
                        self.song_set(SONG_BREAKTOROW, false);
                        while (self.m_ps.m_n_current_order as usize) < self.order.len()
                            && self.order.get(self.m_ps.m_n_current_order as usize) == ModSequence::IGNORE
                        {
                            self.m_ps.m_n_current_order += 1;
                        }
                        if self.m_ps.m_n_current_order as usize >= self.order.len()
                            || !self.order_is_valid_pat(self.m_ps.m_n_current_order)
                        {
                            self.visited_initialize(true);
                            return false;
                        }
                    } else {
                        self.m_ps.m_n_current_order += 1;
                    }
                    let ord = self.m_ps.m_n_current_order as usize;
                    self.m_ps.m_n_pattern = if ord < self.order.len() { self.order.get(ord) } else { ModSequence::INVALID };
                    if (self.m_ps.m_n_pattern as usize) < self.patterns.len() && !self.is_valid_pat(self.m_ps.m_n_pattern)
                    {
                        self.m_ps.m_n_pattern = ModSequence::IGNORE;
                    }
                }
                self.m_ps.m_n_next_order = self.m_ps.m_n_current_order;
            }

            if !self.is_valid_pat(self.m_ps.m_n_pattern) {
                return false;
            }
            if self.m_ps.m_n_row >= self.pattern_rows(self.m_ps.m_n_pattern) {
                self.m_ps.m_n_row = 0;
            }

            // m_visitedRows: has this row been visited before? Then the song may have to end now.
            let override_loop_check = self.m_n_repeat_count != -1 && self.song(SONG_PATTERNLOOP);
            if !override_loop_check && self.visited_visit(self.m_ps.m_n_current_order, self.m_ps.m_n_row, ignore_row) {
                if self.m_n_repeat_count != 0 {
                    if self.m_n_repeat_count > 0 {
                        self.m_n_repeat_count -= 1;
                    }
                    self.visited_initialize(true);
                    self.visited_visit(self.m_ps.m_n_current_order, self.m_ps.m_n_row, ignore_row);
                } else {
                    self.visited_initialize(true);
                    return false;
                }
            }

            self.setup_next_row(self.song(SONG_PATTERNLOOP));

            let pat = self.m_ps.m_n_pattern;
            let row = self.m_ps.m_n_row;
            let st3_porta_arp = self.pb(KST3PortaAfterArpeggio);
            let mod_oor_delay = self.pb(kMODOutOfRangeNoteDelay);
            let mod_tempo_2nd = self.pb(kMODTempoOnSecondTick) && !self.pb(kMODVBlankTiming);
            let it_vib = self.pb(kITVibratoTremoloPanbrello);
            for n in 0..self.m_n_channels as usize {
                let m = self.cell(pat, row, n as u16);
                if st3_porta_arp
                    && ch!(self, n).n_command == CMD_ARPEGGIO
                    && (m.command == CMD_PORTAMENTOUP || m.command == CMD_PORTAMENTODOWN)
                {
                    let c = &ch!(self, n);
                    let p = self.get_period_from_note(c.n_arpeggio_last_note as u32, c.n_fine_tune as i32, c.n_c5_speed as u32);
                    ch!(self, n).n_period = p as i32;
                }
                {
                    let c = &ch!(self, n);
                    if mod_oor_delay
                        && !m.is_note()
                        && c.row_command.is_note()
                        && c.row_command.command == CMD_MODCMDEX
                        && (c.row_command.param & 0xF0) == 0xD0
                        && (c.row_command.param & 0x0F) as u32 >= self.m_ps.m_n_music_speed
                    {
                        let p = self.get_period_from_note(c.row_command.note as u32, c.n_fine_tune as i32, 0);
                        ch!(self, n).n_period = p as i32;
                    }
                }
                if mod_tempo_2nd && self.m_ps.m_n_music_speed == 1 && ch!(self, n).row_command.command == CMD_TEMPO {
                    self.m_ps.m_n_music_tempo = Tempo::new(ch!(self, n).row_command.param as u32, 0);
                }
                let c = &mut ch!(self, n);
                c.row_command = m;
                c.right_vol = c.new_right_vol;
                c.left_vol = c.new_left_vol;
                c.dw_flags &= !(CHN_VIBRATO | CHN_TREMOLO);
                if !it_vib {
                    c.n_panbrello_offset = 0;
                }
                c.n_command = CMD_NONE;
            }

            if ignore_row {
                self.m_ps.m_n_tick_count = self.m_ps.m_n_music_speed;
                continue;
            }
            break;
        }

        if self.m_ps.m_n_music_speed == 0 {
            self.m_ps.m_n_music_speed = 1;
        }

        if self.m_ps.m_n_tick_count != 0 {
            self.song_set(SONG_FIRSTTICK, false);
            if self.get_type() & (MOD_TYPE_XM | MOD_TYPE_MT2) == 0
                && (self.get_type() != MOD_TYPE_MOD || self.song(SONG_PT_MODE))
                && self.m_ps.m_n_tick_count < self.m_ps.ticks_on_row()
            {
                if self.m_ps.m_n_tick_count % (self.m_ps.m_n_music_speed + self.m_ps.m_n_frame_delay) == 0 {
                    self.song_set(SONG_FIRSTTICK, true);
                }
            }
        } else {
            self.song_set(SONG_FIRSTTICK, true);
            self.song_set(SONG_BREAKTOROW, false);
        }

        self.process_effects()
    }

    /// `NextRow()`
    pub fn next_row(&mut self, break_row: bool) -> (bool, bool) {
        let ps = &mut self.m_ps;
        let ignore_row = ps.m_n_pattern_delay > 1 && break_row && self.m_n_type == MOD_TYPE_MOD;
        let pattern_transition = ps.m_n_next_row == 0 || break_row;
        if pattern_transition && self.m_n_type == MOD_TYPE_S3M {
            for i in 0..self.m_n_channels as usize {
                ps.chn[i].n_pattern_loop = 0;
            }
        }
        ps.m_n_pattern_delay = 0;
        ps.m_n_frame_delay = 0;
        ps.m_n_tick_count = 0;
        ps.m_n_row = ps.m_n_next_row;
        ps.m_n_current_order = ps.m_n_next_order;
        (ignore_row, pattern_transition)
    }

    /// `SetupNextRow()`
    pub fn setup_next_row(&mut self, pattern_loop: bool) {
        self.m_ps.m_n_next_row = self.m_ps.m_n_row + 1;
        if self.m_ps.m_n_next_row >= self.pattern_rows(self.m_ps.m_n_pattern) {
            if !pattern_loop {
                self.m_ps.m_n_next_order = self.m_ps.m_n_current_order.wrapping_add(1);
            }
            self.m_ps.m_n_next_row = 0;
            if self.pb(kFT2LoopE60Restart) {
                self.m_ps.m_n_next_row = self.m_ps.m_next_pat_start_row;
                self.m_ps.m_next_pat_start_row = 0;
            }
        }
    }

    /// `GetVibratoDelta()`
    pub fn get_vibrato_delta(&mut self, ty: i32, position: i32) -> i32 {
        if self.pb(kITVibratoTremoloPanbrello) {
            let position = (position & 0xFF) as usize;
            match ty & 0x03 {
                1 => 64 - (position as i32 + 1) / 2,
                2 => {
                    if position < 128 {
                        64
                    } else {
                        0
                    }
                }
                3 => self.m_prng.random_bits7() - 0x40,
                _ => ITSinusTable[position] as i32,
            }
        } else if self.get_type() & (MOD_TYPE_DIGI | MOD_TYPE_DBM) != 0 {
            const DBM_SINUS: [i8; 32] = [
                33, 52, 69, 84, 96, 107, 116, 122, 125, 127, 125, 122, 116, 107, 96, 84, 69, 52, 33, 13, -8, -31, -54,
                -79, -104, -128, -104, -79, -54, -31, -8, 13,
            ];
            DBM_SINUS[((position as u32 / 2) & 0x1F) as usize] as i32
        } else {
            let position = position & 0x3F;
            match ty & 0x03 {
                1 => (if position < 32 { 0 } else { 255 }) - position * 4,
                2 => {
                    if position < 32 {
                        127
                    } else {
                        -127
                    }
                }
                3 => ModRandomTable[position as usize] as i32,
                _ => ModSinusTable[position as usize] as i32,
            }
        }
    }

    /// `ProcessVolumeSwing()`
    fn process_volume_swing(&mut self, n: usize, vol: &mut i32) {
        if self.pb(kITSwingBehaviour) {
            *vol += ch!(self, n).n_vol_swing as i32;
            *vol = (*vol).clamp(0, 64);
        } else if self.pb(kMPTOldSwingBehaviour) {
            *vol += ch!(self, n).n_vol_swing as i32;
            *vol = (*vol).clamp(0, 256);
        } else {
            let c = &mut ch!(self, n);
            c.n_volume += c.n_vol_swing as i32;
            c.n_volume = c.n_volume.clamp(0, 256);
            *vol = c.n_volume;
            c.n_vol_swing = 0;
        }
    }

    /// `ProcessPanningSwing()`
    fn process_panning_swing(&mut self, n: usize) {
        let it = self.pb(kITSwingBehaviour) || self.pb(kMPTOldSwingBehaviour);
        let c = &mut ch!(self, n);
        if it {
            c.n_real_pan = (c.n_pan + c.n_pan_swing as i32).clamp(0, 256);
        } else {
            c.n_pan += c.n_pan_swing as i32;
            c.n_pan = c.n_pan.clamp(0, 256);
            c.n_pan_swing = 0;
            c.n_real_pan = c.n_pan;
        }
    }

    /// `ProcessTremolo()`
    fn process_tremolo(&mut self, n: usize, vol: &mut i32) {
        if ch!(self, n).dw_flags & CHN_TREMOLO == 0 {
            return;
        }
        if self.song(SONG_FIRSTTICK) && self.song(SONG_PT_MODE) {
            return;
        }
        let it_vib = self.pb(kITVibratoTremoloPanbrello);
        if *vol > 0 || it_vib {
            let attenuation = if self.get_type() & (MOD_TYPE_XM | MOD_TYPE_MOD) != 0 || it_vib { 5 } else { 6 };
            let (ty, pos) = (ch!(self, n).n_tremolo_type, ch!(self, n).n_tremolo_pos);
            let mut delta = self.get_vibrato_delta(ty as i32, pos as i32);
            if (ty & 0x03) == 1 && self.pb(kFT2MODTremoloRampWaveform) {
                let c = &ch!(self, n);
                let mut ramp = (c.n_tremolo_pos as u32 * 4) as u8 & 0x7F;
                let mut vib_pos = c.n_vibrato_pos as u32;
                if !self.song(SONG_FIRSTTICK) && c.dw_flags & CHN_VIBRATO != 0 {
                    vib_pos += c.n_vibrato_speed as u32;
                }
                if (vib_pos & 0x3F) >= 32 {
                    ramp ^= 0x7F;
                }
                delta = if (c.n_tremolo_pos & 0x3F) >= 32 { -(ramp as i32) } else { ramp as i32 };
            }
            let depth = ch!(self, n).n_tremolo_depth as i32;
            if self.get_type() != MOD_TYPE_DMF {
                *vol += (delta * depth) / (1 << attenuation);
            } else {
                *vol -= (*vol * depth * (64 - delta)) / (128 * 64);
            }
        }
        if !self.song(SONG_FIRSTTICK)
            || (self.get_type() & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 && !self.song(SONG_ITOLDEFFECTS))
        {
            let c = &mut ch!(self, n);
            if it_vib {
                c.n_tremolo_pos = c.n_tremolo_pos.wrapping_add(4u8.wrapping_mul(c.n_tremolo_speed));
            } else {
                c.n_tremolo_pos = c.n_tremolo_pos.wrapping_add(c.n_tremolo_speed);
            }
        }
    }

    /// `ProcessTremor()`
    fn process_tremor(&mut self, n: usize, vol: &mut i32) {
        let first_tick = self.song(SONG_FIRSTTICK);
        if self.pb(kFT2Tremor) {
            let c = &mut ch!(self, n);
            if c.n_tremor_count & 0x80 != 0 {
                if !first_tick && c.n_command == CMD_TREMOR {
                    c.n_tremor_count &= !0x20;
                    if c.n_tremor_count == 0x80 {
                        c.n_tremor_count = (c.n_tremor_param >> 4) | 0xC0;
                    } else if c.n_tremor_count == 0xC0 {
                        c.n_tremor_count = (c.n_tremor_param & 0x0F) | 0x80;
                    } else {
                        c.n_tremor_count = c.n_tremor_count.wrapping_sub(1);
                    }
                    c.dw_flags |= CHN_FASTVOLRAMP;
                }
                if (c.n_tremor_count & 0xE0) == 0x80 {
                    *vol = 0;
                }
            }
        } else if ch!(self, n).n_command == CMD_TREMOR {
            if self.pb(kITTremor) {
                let c = &mut ch!(self, n);
                if (c.n_tremor_count & 0x80) != 0 && c.n_length != 0 {
                    if c.n_tremor_count == 0x80 {
                        c.n_tremor_count = (c.n_tremor_param >> 4) | 0xC0;
                    } else if c.n_tremor_count == 0xC0 {
                        c.n_tremor_count = (c.n_tremor_param & 0x0F) | 0x80;
                    } else {
                        c.n_tremor_count = c.n_tremor_count.wrapping_sub(1);
                    }
                }
                if (c.n_tremor_count & 0xC0) == 0x80 {
                    *vol = 0;
                }
            } else {
                let ty = self.get_type();
                let old_fx = self.song(SONG_ITOLDEFFECTS);
                let c = &mut ch!(self, n);
                let mut ontime = c.n_tremor_param >> 4;
                let mut tn = ontime.wrapping_add(c.n_tremor_param & 0x0F);
                if ty & (MOD_TYPE_IT | MOD_TYPE_MPT) == 0 || old_fx {
                    tn = tn.wrapping_add(2);
                    ontime = ontime.wrapping_add(1);
                }
                let mut tremcount = c.n_tremor_count;
                if ty & MOD_TYPE_XM == 0 {
                    if tremcount >= tn {
                        tremcount = 0;
                    }
                    if tremcount >= ontime {
                        *vol = 0;
                    }
                    c.n_tremor_count = tremcount.wrapping_add(1);
                } else {
                    if first_tick {
                        if tremcount > 0 {
                            tremcount -= 1;
                        }
                    } else {
                        c.n_tremor_count = tremcount.wrapping_add(1);
                    }
                    if tn != 0 && tremcount % tn >= ontime {
                        *vol = 0;
                    }
                }
            }
            ch!(self, n).dw_flags |= CHN_FASTVOLRAMP;
        }
    }

    /// `IsEnvelopeProcessed()`
    fn is_envelope_processed(&self, n: usize, env: EnvelopeType) -> bool {
        let c = &self.m_ps.chn[n];
        let Some(ins) = self.ins(c.p_mod_instrument) else { return false };
        let ins_env = ins.envelope(env);
        let play_if_paused = self.pb(kITEnvelopePositionHandling) || self.pb(kFT2PanSustainRelease);
        (c.envelope(env).flags & ENV_ENABLED != 0 || (ins_env.has(ENV_ENABLED) && play_if_paused)) && !ins_env.is_empty()
    }

    /// `ProcessVolumeEnvelope()`
    fn process_volume_envelope(&self, n: usize, vol: &mut i32) {
        if !self.is_envelope_processed(n, EnvelopeType::Volume) {
            return;
        }
        let c = &self.m_ps.chn[n];
        let ins = self.ins(c.p_mod_instrument).unwrap();
        let it_env = self.pb(kITEnvelopePositionHandling);
        if it_env && c.vol_env.n_env_position == 0 {
            return;
        }
        let envpos = c.vol_env.n_env_position as i32 - if it_env { 1 } else { 0 };
        let mut envval = ins.vol_env.get_value_from_position(envpos, 256, ENVELOPE_MAX);
        if ins.vol_env.n_release_node != ENV_RELEASE_NODE_UNSET && c.vol_env.n_env_value_at_release_jump != NOT_YET_RELEASED {
            let at_jump = c.vol_env.n_env_value_at_release_jump as i32;
            let rn = env_node(&ins.vol_env, ins.vol_env.n_release_node);
            let at_node = rn.value as i32 * 4;
            if envpos == rn.tick as i32 {
                envval = at_node;
            }
            if self.pb(kLegacyReleaseNode) {
                let rel = (envval - at_node) * 2;
                envval = at_jump + rel;
            } else if at_node > 0 {
                envval = at_jump * envval / at_node;
            } else {
                envval = 0;
            }
        }
        *vol = (*vol * envval.clamp(0, 512)) / 256;
    }

    /// `ProcessPanningEnvelope()`
    fn process_panning_envelope(&mut self, n: usize) {
        if !self.is_envelope_processed(n, EnvelopeType::Panning) {
            return;
        }
        let it_env = self.pb(kITEnvelopePositionHandling);
        let c = &self.m_ps.chn[n];
        if it_env && c.pan_env.n_env_position == 0 {
            return;
        }
        let ins = self.ins(c.p_mod_instrument).unwrap();
        let envpos = c.pan_env.n_env_position as i32 - if it_env { 1 } else { 0 };
        let envval = ins.pan_env.get_value_from_position(envpos, 64, ENVELOPE_MAX) - 32;
        let mut pan = c.n_real_pan;
        if pan >= 128 {
            pan += (envval * (256 - pan)) / 32;
        } else {
            pan += (envval * pan) / 32;
        }
        self.m_ps.chn[n].n_real_pan = pan.clamp(0, 256);
    }

    /// `ProcessPitchFilterEnvelope()`
    fn process_pitch_filter_envelope(&mut self, n: usize, period: &mut i32) -> i32 {
        if !self.is_envelope_processed(n, EnvelopeType::Pitch) {
            return -1;
        }
        let it_env = self.pb(kITEnvelopePositionHandling);
        let c = &self.m_ps.chn[n];
        if it_env && c.pitch_env.n_env_position == 0 {
            return -1;
        }
        let ins = self.ins(c.p_mod_instrument).unwrap();
        let envpos = c.pitch_env.n_env_position as i32 - if it_env { 1 } else { 0 };
        let range = if self.get_type() == MOD_TYPE_AMS { 255 } else { ENVELOPE_MAX };
        let amp = match self.get_type() {
            MOD_TYPE_AMS => 64,
            MOD_TYPE_MDL => 192,
            _ => 512,
        };
        let envval = ins.pitch_env.get_value_from_position(envpos, amp, range) - amp / 2;
        if c.pitch_env.flags & ENV_FILTER != 0 {
            let reset = c.dw_flags & CHN_FILTER == 0;
            return self.setup_channel_filter(n, reset, envval);
        }
        let use_freq = self.periods_are_frequencies();
        let (up, down) = if use_freq {
            (&LinearSlideUpTable, &LinearSlideDownTable)
        } else {
            (&LinearSlideDownTable, &LinearSlideUpTable)
        };
        let mut l = envval;
        if l < 0 {
            l = (-l).min(255);
            *period = muldiv(*period, down[l as usize] as i32, 65536);
        } else {
            l = l.min(255);
            *period = muldiv(*period, up[l as usize] as i32, 65536);
        }
        -1
    }

    /// `IncrementEnvelopePosition()`
    fn increment_envelope_position(&mut self, n: usize, env_type: EnvelopeType) {
        let it_env = self.pb(kITEnvelopePositionHandling);
        let ft2_escape = self.pb(kFT2EnvelopeEscape);
        let ft2_pan_sus = self.pb(kFT2PanSustainRelease);
        let rel_bug = self.pb(kReleaseNodePastSustainBug);
        let ty = self.get_type();
        let SoundFile { m_ps, instruments, .. } = self;
        let chn = &mut m_ps.chn[n];
        let Some(ins) = chn.p_mod_instrument.and_then(|i| instruments.get(i as usize)).and_then(|o| o.as_deref()) else {
            return;
        };
        if chn.envelope(env_type).flags & ENV_ENABLED == 0 {
            return;
        }
        let mut position = chn.envelope(env_type).n_env_position + if it_env { 0 } else { 1 };
        let ins_env = ins.envelope(env_type);
        if ins_env.is_empty() {
            return;
        }
        let mut end_reached = false;
        if !it_env {
            if ins_env.has(ENV_LOOP) {
                let mut end = env_node(ins_env, ins_env.n_loop_end).tick as u32;
                if ty & (MOD_TYPE_XM | MOD_TYPE_MT2) == 0 {
                    end += 1;
                }
                let escape_loop = ins_env.n_loop_end == ins_env.n_sustain_end
                    && ins_env.has(ENV_SUSTAIN)
                    && chn.dw_flags & CHN_KEYOFF != 0
                    && ft2_escape;
                if position == end && !escape_loop {
                    position = env_node(ins_env, ins_env.n_loop_start).tick as u32;
                }
            }
            if ins_env.has(ENV_SUSTAIN) && chn.dw_flags & CHN_KEYOFF == 0 {
                if position == env_node(ins_env, ins_env.n_sustain_end).tick as u32 + 1 {
                    position = env_node(ins_env, ins_env.n_sustain_start).tick as u32;
                    if ft2_pan_sus && env_type == EnvelopeType::Panning && chn.dw_flags & CHN_KEYOFF == 0 {
                        chn.envelope_mut(env_type).flags &= !ENV_ENABLED;
                    }
                }
            } else if position > ins_env.back().tick as u32 {
                position = ins_env.back().tick as u32;
                end_reached = true;
            }
        } else {
            let (start, end);
            if ins_env.has(ENV_SUSTAIN)
                && chn.dw_old_flags & CHN_KEYOFF == 0
                && (chn.envelope(env_type).n_env_value_at_release_jump == NOT_YET_RELEASED || rel_bug)
            {
                start = env_node(ins_env, ins_env.n_sustain_start).tick as u32;
                end = env_node(ins_env, ins_env.n_sustain_end).tick as u32 + 1;
            } else if ins_env.has(ENV_LOOP) {
                start = env_node(ins_env, ins_env.n_loop_start).tick as u32;
                end = env_node(ins_env, ins_env.n_loop_end).tick as u32 + 1;
            } else {
                start = ins_env.back().tick as u32;
                end = start;
                if position > end {
                    end_reached = true;
                }
            }
            if position >= end {
                position = start;
            }
        }

        if env_type == EnvelopeType::Volume && end_reached {
            if ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 || (chn.dw_flags & CHN_KEYOFF != 0 && ty != MOD_TYPE_MDL) {
                chn.dw_flags |= CHN_NOTEFADE;
            }
            if ins_env.back().value == 0 && (chn.n_master_chn > 0 || ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0) {
                chn.dw_flags |= CHN_NOTEFADE;
                chn.n_fade_out_vol = 0;
                chn.n_real_volume = 0;
                chn.n_calc_volume = 0;
            }
        }
        chn.envelope_mut(env_type).n_env_position = position + if it_env { 1 } else { 0 };
    }

    /// `IncrementEnvelopePositions()`
    fn increment_envelope_positions(&mut self, n: usize) {
        if ch!(self, n).is_first_tick && self.get_type() == MOD_TYPE_MED {
            return;
        }
        self.increment_envelope_position(n, EnvelopeType::Volume);
        self.increment_envelope_position(n, EnvelopeType::Panning);
        self.increment_envelope_position(n, EnvelopeType::Pitch);
    }

    /// `ProcessInstrumentFade()`
    fn process_instrument_fade(&mut self, n: usize, vol: &mut i32) {
        let c = &self.m_ps.chn[n];
        if c.dw_flags & CHN_NOTEFADE == 0 {
            return;
        }
        let Some(ins) = self.ins(c.p_mod_instrument) else { return };
        let fadeout = ins.n_fade_out;
        let c = &mut self.m_ps.chn[n];
        if fadeout != 0 {
            c.n_fade_out_vol -= (fadeout * 2) as i32;
            if c.n_fade_out_vol <= 0 {
                c.n_fade_out_vol = 0;
            }
            *vol = ((*vol as i64 * c.n_fade_out_vol as i64) / 65536) as i32;
        } else if c.n_fade_out_vol == 0 {
            *vol = 0;
        }
    }

    /// `ProcessPanbrello()`
    fn process_panbrello(&mut self, n: usize) {
        let mut pdelta = ch!(self, n).n_panbrello_offset as i32;
        if ch!(self, n).row_command.command == CMD_PANBRELLO {
            let panpos = if self.pb(kITVibratoTremoloPanbrello) {
                ch!(self, n).n_panbrello_pos as u32
            } else {
                (ch!(self, n).n_panbrello_pos as u32 + 0x10) >> 2
            };
            pdelta = self.get_vibrato_delta(ch!(self, n).n_panbrello_type as i32, panpos as i32);
            let sah = self.pb(kITSampleAndHoldPanbrello);
            let hold = self.pb(kITPanbrelloHold);
            let c = &mut ch!(self, n);
            if sah && c.n_panbrello_type == 3 {
                if c.n_panbrello_pos == 0 || c.n_panbrello_pos >= c.n_panbrello_speed {
                    c.n_panbrello_pos = 0;
                    c.n_panbrello_random_memory = pdelta as i8;
                }
                c.n_panbrello_pos = c.n_panbrello_pos.wrapping_add(1);
                pdelta = c.n_panbrello_random_memory as i32;
            } else {
                c.n_panbrello_pos = c.n_panbrello_pos.wrapping_add(c.n_panbrello_speed);
            }
            if hold {
                c.n_panbrello_offset = pdelta as i8;
            }
        }
        if pdelta != 0 {
            let c = &mut ch!(self, n);
            pdelta = ((pdelta * c.n_panbrello_depth as i32) + 2) / 8;
            pdelta += c.n_real_pan;
            c.n_real_pan = pdelta.clamp(0, 256);
        }
    }

    /// `ProcessArpeggio()` (no plugins, no custom tunings)
    fn process_arpeggio(&mut self, n: usize, period: &mut i32) {
        if ch!(self, n).n_command != CMD_ARPEGGIO {
            return;
        }
        let ty = self.get_type();
        if ty == MOD_TYPE_MT2 && self.song(SONG_FIRSTTICK) {
            let c = &ch!(self, n);
            *period = self.get_period_from_note(c.n_note as u32, c.n_fine_tune as i32, c.n_c5_speed as u32) as i32;
            ch!(self, n).n_period = *period;
        }
        let arp = ch!(self, n).n_arpeggio;
        if self.pb(kITArpeggio) {
            let tick = self.m_ps.m_n_tick_count % (self.m_ps.m_n_music_speed + self.m_ps.m_n_frame_delay);
            if arp != 0 {
                let arp_ratio = match tick % 3 {
                    1 => LinearSlideUpTable[(arp >> 4) as usize * 16],
                    2 => LinearSlideUpTable[(arp & 0x0F) as usize * 16],
                    _ => 65536,
                };
                if self.periods_are_frequencies() {
                    *period = muldivr(*period, arp_ratio as i32, 65536);
                } else {
                    *period = muldivr(*period, 65536, arp_ratio as i32);
                }
            }
        } else if self.pb(kFT2Arpeggio) {
            if !self.song(SONG_FIRSTTICK) {
                let speed = self.m_ps.m_n_music_speed;
                let mut arp_pos = (speed - (self.m_ps.m_n_tick_count % speed)) as i32;
                if arp_pos > 16 {
                    arp_pos = 2;
                } else if arp_pos == 16 {
                    arp_pos = 0;
                } else {
                    arp_pos %= 3;
                }
                let mut note: u32 = match arp_pos {
                    1 => (arp >> 4) as u32,
                    2 => (arp & 0x0F) as u32,
                    _ => 0,
                };
                if arp_pos != 0 {
                    let c = &ch!(self, n);
                    let (ft, c5) = (c.n_fine_tune as i32, c.n_c5_speed as u32);
                    note += self.get_note_from_period(*period as u32, ft, c5);
                    *period = self.get_period_from_note(note, ft, c5) as i32;
                    if note >= 108 + NOTE_MIN as u32 {
                        *period = (*period as u32).max(self.get_period_from_note(108 + NOTE_MIN as u32, 0, c5)) as i32;
                    }
                }
            }
        } else {
            let mut tick = self.m_ps.m_n_tick_count;
            let c = &ch!(self, n);
            let (ft, c5) = (c.n_fine_tune as i32, c.n_c5_speed as u32);
            let mut note: u8 =
                if ty != MOD_TYPE_MOD { c.n_note } else { self.get_note_from_period(*period as u32, ft, c5) as u8 };
            if ty & (MOD_TYPE_DBM | MOD_TYPE_DIGI) != 0 {
                tick += 2;
            }
            match tick % 3 {
                1 => note = note.wrapping_add(arp >> 4),
                2 => note = note.wrapping_add(arp & 0x0F),
                _ => {}
            }
            let st3 = self.pb(KST3PortaAfterArpeggio);
            if note != ch!(self, n).n_note || ty & (MOD_TYPE_DBM | MOD_TYPE_DIGI | MOD_TYPE_STM) != 0 || st3 {
                if self.song(SONG_PT_MODE) {
                    if note == NOTE_MIDDLEC + 24 {
                        *period = i32::MAX;
                        return;
                    } else if note > NOTE_MIDDLEC + 24 {
                        note -= 37;
                    }
                }
                *period = self.get_period_from_note(note as u32, ft, c5) as i32;
                if ty & (MOD_TYPE_DBM | MOD_TYPE_DIGI | MOD_TYPE_PSM | MOD_TYPE_STM | MOD_TYPE_OKT) != 0 {
                    ch!(self, n).n_period = *period;
                } else if st3 {
                    ch!(self, n).n_arpeggio_last_note = note;
                }
            }
        }
    }

    /// `ProcessVibrato()` (no plugins, no custom tunings)
    fn process_vibrato(&mut self, n: usize, period: &mut i32) {
        if ch!(self, n).dw_flags & CHN_VIBRATO == 0 {
            return;
        }
        let ty = self.get_type();
        let it_vib = self.pb(kITVibratoTremoloPanbrello);
        let advance_position =
            !self.song(SONG_FIRSTTICK) || (ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 && !self.song(SONG_ITOLDEFFECTS));
        if ty == MOD_TYPE_669 {
            let c = &mut ch!(self, n);
            if c.n_vibrato_pos % 2 != 0 {
                *period += c.n_vibrato_depth as i32 * 167;
            }
            c.n_vibrato_pos = c.n_vibrato_pos.wrapping_add(1);
            return;
        }
        if advance_position && it_vib {
            let c = &mut ch!(self, n);
            c.n_vibrato_pos = c.n_vibrato_pos.wrapping_add(4u8.wrapping_mul(c.n_vibrato_speed));
        }
        let (vt, vp) = (ch!(self, n).n_vibrato_type, ch!(self, n).n_vibrato_pos);
        let mut vdelta = self.get_vibrato_delta(vt as i32, vp as i32);

        if (self.song(SONG_FIRSTTICK) && self.song(SONG_PT_MODE))
            || (ty & (MOD_TYPE_DIGI | MOD_TYPE_DBM) != 0 && self.song(SONG_FIRSTTICK))
        {
            return;
        } else if ty & (MOD_TYPE_XM | MOD_TYPE_MOD) != 0 && (vt & 0x03) == 1 {
            vdelta = -vdelta;
        }
        let mut vdepth: u32;
        if it_vib {
            if self.song(SONG_ITOLDEFFECTS) {
                vdepth = 5;
            } else {
                vdepth = 6;
                vdelta = -vdelta;
            }
        } else {
            vdepth = if self.song(SONG_S3MOLDVIBRATO) {
                5
            } else if ty == MOD_TYPE_DTM {
                8
            } else if ty & (MOD_TYPE_DBM | MOD_TYPE_MTM) != 0 {
                7
            } else if ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 && !self.song(SONG_ITOLDEFFECTS) {
                7
            } else {
                6
            };
            if self.pb(kST3VibratoMemory) && ch!(self, n).row_command.command == CMD_FINEVIBRATO {
                vdepth += 2;
            }
        }
        vdelta = (-vdelta * ch!(self, n).n_vibrato_depth as i32) / (1 << vdepth);
        self.do_freq_slide(n, period, vdelta, false);

        if advance_position && !it_vib {
            let c = &mut ch!(self, n);
            c.n_vibrato_pos = c.n_vibrato_pos.wrapping_add(c.n_vibrato_speed);
        }
    }

    /// `ProcessSampleAutoVibrato()` (no custom tunings)
    fn process_sample_auto_vibrato(&mut self, n: usize, period: &mut i32, n_period_frac: &mut i32) {
        let Some(si) = ch!(self, n).p_mod_sample else { return };
        let (vib_depth, vib_sweep, vib_rate, vib_type) = {
            let s = &self.samples[si as usize];
            (s.n_vib_depth as i32, s.n_vib_sweep as i32, s.n_vib_rate, s.n_vib_type)
        };
        if vib_depth == 0 {
            return;
        }
        let ty = self.get_type();
        let use_freq = self.periods_are_frequencies();
        let (up, down) = if use_freq {
            (&LinearSlideUpTable, &LinearSlideDownTable)
        } else {
            (&LinearSlideDownTable, &LinearSlideUpTable)
        };
        let (fine_up, fine_down) = if use_freq {
            (&FineLinearSlideUpTable, &FineLinearSlideDownTable)
        } else {
            (&FineLinearSlideDownTable, &FineLinearSlideUpTable)
        };

        if self.pb(kITVibratoTremoloPanbrello) && ty != MOD_TYPE_MT2 {
            if vib_rate == 0 {
                return;
            }
            let vibpos = (ch!(self, n).n_auto_vib_pos & 0xFF) as i32;
            let mut adepth = ch!(self, n).n_auto_vib_depth;
            adepth += vib_sweep;
            adepth = adepth.min(vib_depth * 256);
            ch!(self, n).n_auto_vib_depth = adepth;
            adepth /= 256;
            {
                let c = &mut ch!(self, n);
                c.n_auto_vib_pos = c.n_auto_vib_pos.wrapping_add(vib_rate);
            }
            let mut vdelta = match vib_type {
                VIB_RANDOM => self.m_prng.random_bits7() - 0x40,
                VIB_RAMP_DOWN => 64 - (vibpos + 1) / 2,
                VIB_RAMP_UP => ((vibpos + 1) / 2) - 64,
                VIB_SQUARE => {
                    if vibpos < 128 {
                        64
                    } else {
                        0
                    }
                }
                _ => ITSinusTable[vibpos as usize] as i32,
            };
            vdelta = (vdelta * adepth) / 64;
            let l = vdelta.unsigned_abs() as usize;
            *period = (*period).min(i32::MAX / 256);
            *period *= 256;
            if vdelta < 0 {
                vdelta = muldiv(*period, down[l / 4] as i32, 0x10000) - *period;
                if l & 0x03 != 0 {
                    vdelta += muldiv(*period, fine_down[l & 0x03] as i32, 0x10000) - *period;
                }
            } else {
                vdelta = muldiv(*period, up[l / 4] as i32, 0x10000) - *period;
                if l & 0x03 != 0 {
                    vdelta += muldiv(*period, fine_up[l & 0x03] as i32, 0x10000) - *period;
                }
            }
            *period = (*period + vdelta) / 256;
            *n_period_frac = vdelta & 0xFF;
        } else {
            {
                let c = &mut ch!(self, n);
                if vib_sweep == 0 && ty & (MOD_TYPE_IT | MOD_TYPE_MPT) == 0 {
                    c.n_auto_vib_depth = vib_depth * 256;
                } else {
                    if ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 {
                        c.n_auto_vib_depth += vib_sweep * 2;
                    } else if c.dw_flags & CHN_KEYOFF == 0 {
                        c.n_auto_vib_depth += (vib_depth * 256) / vib_sweep;
                    }
                    c.n_auto_vib_depth = c.n_auto_vib_depth.min(vib_depth * 256);
                }
                c.n_auto_vib_pos = c.n_auto_vib_pos.wrapping_add(vib_rate);
            }
            let c = &mut ch!(self, n);
            let vdelta: i32 = match vib_type {
                VIB_RANDOM => {
                    let v = ModRandomTable[(c.n_auto_vib_pos & 0x3F) as usize] as i32;
                    c.n_auto_vib_pos = c.n_auto_vib_pos.wrapping_add(1);
                    v
                }
                VIB_RAMP_DOWN => ((0x40 - (c.n_auto_vib_pos as i32 / 2)) & 0x7F) - 0x40,
                VIB_RAMP_UP => ((0x40 + (c.n_auto_vib_pos as i32 / 2)) & 0x7F) - 0x40,
                VIB_SQUARE => {
                    if c.n_auto_vib_pos & 128 != 0 {
                        64
                    } else {
                        -64
                    }
                }
                _ => {
                    if ty != MOD_TYPE_MT2 {
                        -(ITSinusTable[c.n_auto_vib_pos as usize] as i32)
                    } else {
                        (-(ITSinusTable[c.n_auto_vib_pos.wrapping_add(192) as usize] as i32) + 64) / 2
                    }
                }
            };
            let mut nn = (vdelta * c.n_auto_vib_depth) / 256;
            if ty != MOD_TYPE_XM {
                let (df1, df2);
                if nn < 0 {
                    nn = -nn;
                    let n1 = (nn / 256) as usize;
                    df1 = down[n1.min(255)] as i32;
                    df2 = down[(n1 + 1).min(255)] as i32;
                } else {
                    let n1 = (nn / 256) as usize;
                    df1 = up[n1.min(255)] as i32;
                    df2 = up[(n1 + 1).min(255)] as i32;
                }
                nn /= 4;
                *period = muldiv(*period, df1 + ((df2 - df1) * (nn & 0x3F) / 64), 256);
                *n_period_frac = *period & 0xFF;
                *period /= 256;
            } else {
                *period += nn / 64;
            }
        }
    }

    /// `ProcessRamping()`
    fn process_ramping(&mut self, n: usize) {
        let ramp_up_samples = self.m_mixer_settings.volume_ramp_up_samples();
        let ramp_down_samples = self.m_mixer_settings.volume_ramp_down_samples();
        let ft2_ramp = self.pb(kFT2VolumeRamping) && self.get_type() & MOD_TYPE_XM != 0;
        let freq = self.m_mixer_settings.mixing_freq;
        let ins_ramp_up = self.ins(ch!(self, n).p_mod_instrument).map(|i| i.n_vol_ramp_up as i32);
        let buffer_count = self.m_ps.m_n_buffer_count as i32;
        let c = &mut ch!(self, n);
        c.left_ramp = 0;
        c.right_ramp = 0;
        c.new_left_vol = c.new_left_vol.min(i32::MAX >> VOLUMERAMPPRECISION);
        c.new_right_vol = c.new_right_vol.min(i32::MAX >> VOLUMERAMPPRECISION);

        if c.dw_flags & CHN_VOLUMERAMP != 0 && (c.left_vol != c.new_left_vol || c.right_vol != c.new_right_vol) {
            let ramp_up = c.new_left_vol > c.left_vol || c.new_right_vol > c.right_vol;
            let mut global_ramp_length = if ramp_up { ramp_up_samples } else { ramp_down_samples };
            if ft2_ramp {
                global_ramp_length = muldivr(5, freq as i32, 1000);
            }
            let mut ramp_length = global_ramp_length;
            let mut instr_ramp_length = 0;
            if let Some(ir) = ins_ramp_up {
                if ramp_up {
                    instr_ramp_length = ir;
                    ramp_length = if ir != 0 { (freq as i64 * ir as i64 / 100000) as i32 } else { global_ramp_length };
                }
            }
            let enable_custom_ramp = instr_ramp_length > 0;
            if ramp_length == 0 {
                ramp_length = 1;
            }
            let left_delta = (c.new_left_vol - c.left_vol).wrapping_mul(1 << VOLUMERAMPPRECISION);
            let right_delta = (c.new_right_vol - c.right_vol).wrapping_mul(1 << VOLUMERAMPPRECISION);
            if !enable_custom_ramp
                && (c.left_vol | c.right_vol) != 0
                && (c.new_left_vol | c.new_right_vol) != 0
                && c.dw_flags & CHN_FASTVOLRAMP == 0
            {
                ramp_length = buffer_count;
                ramp_length = ramp_length.max(global_ramp_length).min(1 << (VOLUMERAMPPRECISION - 1));
            }
            c.left_ramp = left_delta / ramp_length;
            c.right_ramp = right_delta / ramp_length;
            c.left_vol = c.new_left_vol - ((c.left_ramp * ramp_length) / (1 << VOLUMERAMPPRECISION));
            c.right_vol = c.new_right_vol - ((c.right_ramp * ramp_length) / (1 << VOLUMERAMPPRECISION));
            if (c.left_ramp | c.right_ramp) != 0 {
                c.n_ramp_length = ramp_length as u32;
            } else {
                c.dw_flags &= !CHN_VOLUMERAMP;
                c.left_vol = c.new_left_vol;
                c.right_vol = c.new_right_vol;
            }
        } else {
            c.dw_flags &= !CHN_VOLUMERAMP;
            c.left_vol = c.new_left_vol;
            c.right_vol = c.new_right_vol;
        }
        c.ramp_left_vol = c.left_vol.wrapping_mul(1 << VOLUMERAMPPRECISION);
        c.ramp_right_vol = c.right_vol.wrapping_mul(1 << VOLUMERAMPPRECISION);
        c.dw_flags &= !CHN_FASTVOLRAMP;
    }

    /// `GetChannelIncrement()`
    fn get_channel_increment(&self, n: usize, period: u32, period_frac: i32) -> (SamplePosition, u32) {
        let c = &self.m_ps.chn[n];
        let mut freq = self.get_freq_from_period(period, c.n_c5_speed as u32, period_frac);
        let ins = self.ins(c.p_mod_instrument);
        let mut finetune = c.micro_tuning as i32;
        if finetune != 0 {
            if let Some(ins) = ins {
                finetune *= ins.midi_pwd as i32;
            }
            if finetune != 0 {
                freq = (freq as f64 * 2.0f64.powf(finetune as f64 / (12.0 * 256.0 * 128.0))).round().clamp(0.0, u32::MAX as f64)
                    as u32;
            }
        }
        if let Some(ins) = ins {
            if ins.pitch_to_tempo_lock.0 != 0 {
                freq = muldivr_unsigned(freq, self.m_ps.m_n_music_tempo.0, ins.pitch_to_tempo_lock.0);
            }
        }
        freq = freq.min(i32::MAX as u32);
        (SamplePosition::ratio(freq, self.m_mixer_settings.mixing_freq << FREQ_FRACBITS), freq)
    }

    /// `ReadNote()`
    pub fn read_note(&mut self) -> bool {
        if !self.process_row() {
            return false;
        }
        if self.m_ps.m_n_music_tempo.0 == 0 {
            return false;
        }
        self.m_ps.m_n_samples_per_tick = self.get_tick_duration();
        self.m_ps.m_n_buffer_count = self.m_ps.m_n_samples_per_tick;

        const PRE_AMP_TABLE: [u32; 16] =
            [0x60, 0x60, 0x60, 0x70, 0x80, 0x88, 0x90, 0x98, 0xA0, 0xA4, 0xA8, 0xAC, 0xB0, 0xB4, 0xB8, 0xBC];
        let use_global_pre_amp = self.m_play_config.use_global_pre_amp;
        let n_master_vol: u32 = {
            let nchn32 = (self.m_n_channels as u32).clamp(1, 31);
            let mastervol = if use_global_pre_amp {
                let mut realmastervol = self.m_mixer_settings.pre_amp as i32;
                if realmastervol > 0x80 {
                    realmastervol = 0x80 + ((realmastervol - 0x80) * (nchn32 as i32 + 4)) / 16;
                }
                (realmastervol as u32 * self.m_n_sample_pre_amp) / 64
            } else {
                self.m_n_sample_pre_amp
            };
            if use_global_pre_amp {
                let attenuation = PRE_AMP_TABLE[(nchn32 / 2) as usize].max(1);
                (mastervol << 7) / attenuation
            } else {
                mastervol
            }
        };

        let ty = self.get_type();
        self.m_n_mix_channels = 0;
        for n in 0..MAX_CHANNELS {
            {
                let ft2_silent = self.pb(kFT2ProcessSilentChannels);
                let c = &mut ch!(self, n);
                if c.dw_flags & CHN_NOTEFADE != 0 && (c.n_fade_out_vol | c.left_vol | c.right_vol) == 0 && !ft2_silent {
                    c.n_length = 0;
                    c.n_r_ofs = 0;
                    c.n_l_ofs = 0;
                }
            }
            if ch!(self, n).dw_flags & CHN_MUTE != 0 || (n >= self.m_n_channels as usize && ch!(self, n).n_length == 0) {
                if n < self.m_n_channels as usize {
                    self.process_macro_on_channel(n);
                }
                ch!(self, n).n_left_vu = 0;
                ch!(self, n).n_right_vu = 0;
                continue;
            }
            {
                let c = &mut ch!(self, n);
                c.increment = SamplePosition(0);
                c.n_real_volume = 0;
                c.n_calc_volume = 0;
                c.n_ramp_length = 0;
            }
            let has_ins = ch!(self, n).p_mod_instrument.is_some();
            let mut period: i32 = 0;
            let sample_playing = ch!(self, n).n_period != 0 && ch!(self, n).n_length != 0;
            let plug_assigned = false;

            if sample_playing || plug_assigned {
                let mut vol = ch!(self, n).n_volume;
                let mut ins_vol = ch!(self, n).n_ins_vol;
                if self.pb(kITSwingBehaviour) {
                    self.process_volume_swing(n, &mut ins_vol);
                } else {
                    self.process_volume_swing(n, &mut vol);
                }
                self.process_panning_swing(n);
                self.process_tremolo(n, &mut vol);
                self.process_tremor(n, &mut vol);

                vol = vol.clamp(0, 256);
                vol <<= 6;

                if has_ins {
                    if self.pb(kITEnvelopePositionHandling) {
                        self.increment_envelope_positions(n);
                    }
                    self.process_volume_envelope(n, &mut vol);
                    self.process_instrument_fade(n, &mut vol);
                    self.process_panning_envelope(n);
                    if !self.pb(kITPitchPanSeparation) && ch!(self, n).n_note != NOTE_NONE {
                        if let Some(ins) = self.ins(ch!(self, n).p_mod_instrument) {
                            if ins.n_pps != 0 {
                                let (pps, ppc) = (ins.n_pps, ins.n_ppc);
                                let note = ch!(self, n).n_note as i32;
                                crate::snd_fx::process_pitch_pan_separation(&mut ch!(self, n).n_real_pan, note, pps, ppc);
                            }
                        }
                    }
                } else if ch!(self, n).dw_flags & CHN_NOTEFADE != 0 {
                    ch!(self, n).n_fade_out_vol = 0;
                    vol = 0;
                }

                if ch!(self, n).is_paused {
                    vol = 0;
                }

                if vol != 0 {
                    let gv_master = self.m_play_config.global_volume_applies_to_master;
                    let global = self.m_ps.m_n_global_volume;
                    let c = &mut ch!(self, n);
                    if c.dw_flags & CHN_SYNCMUTE != 0 {
                        c.n_real_volume = 0;
                    } else if gv_master {
                        c.n_real_volume = muldiv(vol * MAX_GLOBAL_VOLUME as i32, c.n_global_vol * ins_vol, 1 << 20);
                    } else {
                        c.n_real_volume = muldiv(vol * global, c.n_global_vol * ins_vol, 1 << 20);
                    }
                }
                ch!(self, n).n_calc_volume = vol;

                let pf = self.periods_are_frequencies();
                {
                    let (minp, maxp) = (self.m_n_min_period as i32, self.m_n_max_period as i32);
                    let upper = self.pb(kApplyUpperPeriodLimit);
                    let c = &mut ch!(self, n);
                    if c.n_period < minp && ty != MOD_TYPE_S3M && !pf {
                        c.n_period = minp;
                    } else if c.n_period >= maxp && upper && !pf {
                        c.n_period = maxp;
                    }
                }
                period = ch!(self, n).n_period;

                {
                    let c = &ch!(self, n);
                    if (c.dw_flags & (CHN_GLISSANDO | CHN_PORTAMENTO)) == (CHN_GLISSANDO | CHN_PORTAMENTO)
                        && (!self.song(SONG_PT_MODE) || (c.row_command.is_portamento() && !self.song(SONG_FIRSTTICK)))
                    {
                        if period != c.cached_period {
                            let (ft, c5) = (c.n_fine_tune as i32, c.n_c5_speed as u32);
                            let note = self.get_note_from_period(period as u32, ft, c5);
                            let gp = self.get_period_from_note(note, ft, c5) as i32;
                            let c = &mut ch!(self, n);
                            c.cached_period = period;
                            c.glissando_period = gp;
                        }
                        period = ch!(self, n).glissando_period;
                    }
                }

                self.process_arpeggio(n, &mut period);

                if (self.song(SONG_AMIGALIMITS) || self.song(SONG_PT_MODE)) && period != i32::MAX {
                    let (mut limit_low, mut limit_high) = (113 * 4, 856 * 4);
                    if ty != MOD_TYPE_S3M {
                        let table_offset = crate::snd_fx::xm2mod_fine_tune(ch!(self, n).n_fine_tune as i32) as i32 * 12;
                        limit_low = ProTrackerTunedPeriods[(table_offset + 11) as usize] as i32 / 2;
                        limit_high = ProTrackerTunedPeriods[table_offset as usize] as i32 * 2;
                        if limit_low < 113 * 4 {
                            limit_low = 113 * 4;
                        }
                    }
                    period = period.clamp(limit_low, limit_high);
                    let c = &mut ch!(self, n);
                    c.n_period = c.n_period.clamp(limit_low, limit_high);
                }

                self.process_panbrello(n);
            }

            if ch!(self, n).dw_flags & CHN_SURROUND != 0 && !self.song(SONG_SURROUNDPAN) && self.pb(kITNoSurroundPan) {
                ch!(self, n).n_real_pan = 128;
            }

            self.process_macro_on_channel(n);

            if sample_playing {
                self.process_pitch_filter_envelope(n, &mut period);
            }

            {
                let rc = ch!(self, n).row_command;
                if rc.volcmd == VOLCMD_VIBRATODEPTH
                    && (rc.command == CMD_VIBRATO || rc.command == CMD_VIBRATOVOL || rc.command == CMD_FINEVIBRATO)
                {
                    if ty == MOD_TYPE_XM {
                        if !self.song(SONG_FIRSTTICK) {
                            let c = &mut ch!(self, n);
                            c.n_vibrato_pos = c.n_vibrato_pos.wrapping_add(c.n_vibrato_speed);
                        }
                    } else if ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 {
                        self.vibrato(n, rc.vol as u32);
                        self.process_vibrato(n, &mut period);
                    }
                }
            }

            self.process_vibrato(n, &mut period);

            if sample_playing {
                let mut n_period_frac = 0;
                self.process_sample_auto_vibrato(n, &mut period, &mut n_period_frac);

                if period <= self.m_n_min_period as i32 {
                    if self.pb(kST3LimitPeriod) {
                        ch!(self, n).n_length = 0;
                    }
                    period = self.m_n_min_period as i32;
                }

                let (mut ninc, _freq) = self.get_channel_increment(n, period as u32, n_period_frac);
                ninc.mul_div(self.m_n_freq_factor, 65536);
                if ninc.is_zero() {
                    ninc.set(0, 1);
                }
                ch!(self, n).increment = ninc;
            }

            if has_ins && !self.pb(kITEnvelopePositionHandling) {
                self.increment_envelope_positions(n);
            }

            let has_midi_out = self.has_midi_output(n);
            let has_data = ch!(self, n).p_mod_sample.map(|s| self.samples[s as usize].has_sample_data()).unwrap_or(false);
            {
                let c = &mut ch!(self, n);
                let on = (c.n_real_volume | c.right_vol | c.left_vol) != 0 && c.dw_flags & CHN_ADLIB == 0;
                c.set(CHN_VOLUMERAMP, on);
                const VUMETER_DECAY: u8 = 4;
                c.n_left_vu = c.n_left_vu.saturating_sub(VUMETER_DECAY);
                c.n_right_vu = c.n_right_vu.saturating_sub(VUMETER_DECAY);
                c.new_left_vol = 0;
                c.new_right_vol = 0;
                c.p_current_sample = if has_data && c.n_length != 0 && c.is_sample_playing() {
                    Some(SamplePtr { sample: c.p_mod_sample.unwrap(), offset: 0 })
                } else {
                    None
                };
                if c.p_current_sample.is_some() || (has_midi_out && c.dw_flags & (CHN_KEYOFF | CHN_NOTEFADE) == 0) {
                    let mut vul = ((c.n_real_volume * (256 - c.n_real_pan)) / (1 << 14)) as u32;
                    if vul > 127 {
                        vul = 127;
                    }
                    if c.n_left_vu > 127 {
                        c.n_left_vu = vul as u8;
                    }
                    vul /= 2;
                    if (c.n_left_vu as u32) < vul {
                        c.n_left_vu = vul as u8;
                    }
                    let mut vur = ((c.n_real_volume * c.n_real_pan) / (1 << 14)) as u32;
                    if vur > 127 {
                        vur = 127;
                    }
                    if c.n_right_vu > 127 {
                        c.n_right_vu = vur as u8;
                    }
                    vur /= 2;
                    if (c.n_right_vu as u32) < vur {
                        c.n_right_vu = vur as u8;
                    }
                } else {
                    if c.n_left_vu > 128 {
                        c.n_left_vu = 0;
                    }
                    if c.n_right_vu > 128 {
                        c.n_right_vu = 0;
                    }
                }
            }

            if ch!(self, n).p_current_sample.is_some() {
                let k_chn_master_vol = n_master_vol as i32;
                let stereo_out = self.m_mixer_settings.channels >= 2;
                let panning_mode = self.m_play_config.panning_mode;
                let ins_resampling = self.ins(ch!(self, n).p_mod_instrument).map(|i| i.resampling);
                let song_resampling = self.m_n_resampling;
                let src_mode = self.m_src_mode;
                let extra_att = self.m_play_config.extra_sample_attenuation;
                let surround_2ch = self.m_mixer_settings.channels == 2;
                {
                    let c = &mut ch!(self, n);
                    let mut pan = if stereo_out { c.n_real_pan.clamp(0, 256) } else { 128 };
                    let realvol = if use_global_pre_amp {
                        (c.n_real_volume * k_chn_master_vol) / 128
                    } else {
                        (c.n_real_volume * k_chn_master_vol) / 256
                    };
                    match panning_mode {
                        PanningMode::SoftPanning => {
                            if pan < 128 {
                                c.new_left_vol = (realvol * 128) / 256;
                                c.new_right_vol = (realvol * pan) / 256;
                            } else {
                                c.new_left_vol = (realvol * (256 - pan)) / 256;
                                c.new_right_vol = (realvol * 128) / 256;
                            }
                        }
                        PanningMode::FT2Panning => {
                            pan = pan.min(255);
                            let pan_l = if pan > 0 { XMPanningTable[(256 - pan) as usize] as i32 } else { 65536 };
                            let pan_r = XMPanningTable[pan as usize] as i32;
                            c.new_left_vol = ((realvol as i64 * pan_l as i64) / 65536) as i32;
                            c.new_right_vol = ((realvol as i64 * pan_r as i64) / 65536) as i32;
                        }
                        _ => {
                            c.new_left_vol = (realvol * (256 - pan)) / 256;
                            c.new_right_vol = (realvol * pan) / 256;
                        }
                    }

                    let known = |m: u8| m < SRCMODE_DEFAULT;
                    c.resampling_mode = match ins_resampling {
                        Some(r) if known(r) => r,
                        _ => {
                            if known(song_resampling) {
                                song_resampling
                            } else {
                                src_mode
                            }
                        }
                    };
                    if c.increment.is_unity()
                        && !(c.dw_flags & CHN_VIBRATO != 0 || c.n_auto_vib_depth != 0 || c.resampling_mode == SRCMODE_AMIGA)
                    {
                        c.resampling_mode = SRCMODE_NEAREST;
                    }

                    c.new_left_vol /= 1 << extra_att;
                    c.new_right_vol /= 1 << extra_att;

                    if c.dw_flags & CHN_SURROUND != 0 && surround_2ch {
                        c.new_right_vol = -c.new_right_vol;
                    }
                    if c.dw_flags & CHN_PINGPONGFLAG != 0 {
                        c.increment.negate();
                    }
                }
                self.process_ramping(n);
                if ch!(self, n).dw_flags & CHN_ADLIB == 0 {
                    let i = self.m_n_mix_channels as usize;
                    self.m_ps.chn_mix[i] = n as u16;
                    self.m_n_mix_channels += 1;
                }
            } else {
                let c = &mut ch!(self, n);
                c.right_vol = 0;
                c.left_vol = 0;
                c.n_length = 0;
                if c.n_l_ofs != 0 || c.n_r_ofs != 0 {
                    let i = self.m_n_mix_channels as usize;
                    self.m_ps.chn_mix[i] = n as u16;
                    self.m_n_mix_channels += 1;
                }
            }
            let c = &mut ch!(self, n);
            c.dw_old_flags = c.dw_flags;
        }

        let max_mix = self.m_mixer_settings.max_mix_channels as usize;
        let nmix = self.m_n_mix_channels as usize;
        if nmix >= max_mix {
            let SoundFile { m_ps, .. } = self;
            let PlayState { chn_mix, chn, .. } = m_ps;
            chn_mix[..nmix].sort_by(|&i, &j| chn[j as usize].n_real_volume.cmp(&chn[i as usize].n_real_volume));
        }
        true
    }

    /// `ProcessMacroOnChannel()`
    fn process_macro_on_channel(&mut self, n: usize) {
        if n >= self.m_n_channels as usize {
            return;
        }
        let rc = ch!(self, n).row_command;
        if (rc.command == CMD_MIDI && self.song(SONG_FIRSTTICK)) || rc.command == CMD_SMOOTHMIDI {
            let smooth = rc.command == CMD_SMOOTHMIDI;
            let text = if rc.param < 0x80 {
                self.m_midi_cfg.sfx[(ch!(self, n).n_active_macro & 0x0F) as usize].clone()
            } else {
                self.m_midi_cfg.zxx[(rc.param & 0x7F) as usize].clone()
            };
            self.process_midi_macro(n, smooth, &text, rc.param);
        }
    }

    /// `FadeSong()`
    pub fn fade_song(&mut self, msec: u32) -> bool {
        let mut nsamples = muldiv_unsigned(msec, self.m_mixer_settings.mixing_freq, 1000);
        if nsamples == 0 {
            return false;
        }
        if nsamples > 0x100000 {
            nsamples = 0x100000;
        }
        self.m_ps.m_n_buffer_count = nsamples;
        let ramp_length = nsamples as i32;
        for noff in 0..self.m_n_mix_channels as usize {
            let ci = self.m_ps.chn_mix[noff] as usize;
            let p = &mut self.m_ps.chn[ci];
            p.new_right_vol = 0;
            p.new_left_vol = 0;
            p.left_ramp = -p.left_vol * (1 << VOLUMERAMPPRECISION) / ramp_length;
            p.right_ramp = -p.right_vol * (1 << VOLUMERAMPPRECISION) / ramp_length;
            p.ramp_left_vol = p.left_vol * (1 << VOLUMERAMPPRECISION);
            p.ramp_right_vol = p.right_vol * (1 << VOLUMERAMPPRECISION);
            p.n_ramp_length = ramp_length as u32;
            p.dw_flags |= CHN_VOLUMERAMP;
        }
        true
    }

    /// `ProcessGlobalVolume()` (stereo output)
    fn process_global_volume(&mut self, count: usize) {
        let ps = &mut self.m_ps;
        if ps.m_l_total_sample_count == 0 {
            // IsGlobalVolumeUnset()
            ps.m_n_global_volume_destination = ps.m_n_global_volume;
            ps.m_n_samples_to_global_vol_ramp_dest = 0;
            ps.m_n_global_volume_ramp_amount = 0;
        } else if ps.m_n_global_volume_destination != ps.m_n_global_volume {
            let ramp_up = ps.m_n_global_volume > ps.m_n_global_volume_destination;
            ps.m_n_global_volume_destination = ps.m_n_global_volume;
            let amount = if ramp_up {
                self.m_mixer_settings.volume_ramp_up_samples()
            } else {
                self.m_mixer_settings.volume_ramp_down_samples()
            };
            ps.m_n_samples_to_global_vol_ramp_dest = amount;
            ps.m_n_global_volume_ramp_amount = amount;
        }
        let mut step = 0i32;
        if ps.m_n_samples_to_global_vol_ramp_dest > 0 {
            let dest = ps.m_n_global_volume_destination << VOLUMERAMPPRECISION;
            let delta = dest - ps.m_l_high_res_ramping_global_volume;
            step = delta / ps.m_n_samples_to_global_vol_ramp_dest;
            if self.m_n_mix_levels == MixLevels::V1_17RC2 {
                let max_step = 50i32.max(10000 / (ps.m_n_global_volume_ramp_amount + 1));
                while step.abs() > max_step {
                    ps.m_n_samples_to_global_vol_ramp_dest += ps.m_n_global_volume_ramp_amount;
                    step = delta / ps.m_n_samples_to_global_vol_ramp_dest;
                }
            }
        }
        let gv = ps.m_n_global_volume;
        let buf = &mut self.mix_sound_buffer;
        for pos in 0..count {
            if ps.m_n_samples_to_global_vol_ramp_dest > 0 {
                ps.m_l_high_res_ramping_global_volume += step;
                let v = ps.m_l_high_res_ramping_global_volume;
                let d = (MAX_GLOBAL_VOLUME as i32) << VOLUMERAMPPRECISION;
                buf[pos * 2] = muldiv(buf[pos * 2], v, d);
                buf[pos * 2 + 1] = muldiv(buf[pos * 2 + 1], v, d);
                ps.m_n_samples_to_global_vol_ramp_dest -= 1;
            } else {
                buf[pos * 2] = muldiv(buf[pos * 2], gv, MAX_GLOBAL_VOLUME as i32);
                buf[pos * 2 + 1] = muldiv(buf[pos * 2 + 1], gv, MAX_GLOBAL_VOLUME as i32);
                ps.m_l_high_res_ramping_global_volume = gv << VOLUMERAMPPRECISION;
            }
        }
    }

    /// `Read()`: renders up to `count` stereo frames, handing each mixed chunk (interleaved, 2^27 = full
    /// scale) to `sink`. Returns the frames rendered; fewer means the song ended.
    pub fn read(&mut self, count: usize, sink: &mut dyn FnMut(&[i32])) -> usize {
        let mut rendered = 0usize;
        let mut to_render = count;
        while !self.song(SONG_ENDREACHED) && to_render > 0 {
            if self.m_ps.m_n_buffer_count == 0 {
                if self.song(SONG_FADINGSONG) {
                    self.song_set(SONG_ENDREACHED, true);
                } else if self.read_note() {
                    // m_nBufferCount set by ReadNote
                } else if self.fade_song(FADESONGDELAY) {
                    self.song_set(SONG_FADINGSONG, true);
                } else {
                    self.song_set(SONG_ENDREACHED, true);
                }
            }
            if self.song(SONG_ENDREACHED) {
                self.m_ps.m_n_tick_count = self.m_ps.ticks_on_row();
                break;
            }
            let chunk = MIXBUFFERSIZE.min(self.m_ps.m_n_buffer_count as usize).min(to_render);
            self.create_stereo_mix(chunk);
            if self.trace {
                let mut h: i64 = 0;
                for &v in &self.mix_sound_buffer[..chunk * 2] {
                    h = h.wrapping_mul(31).wrapping_add(v as i64);
                }
                eprintln!("S {:x}", h);
            }
            if self.m_play_config.global_volume_applies_to_master {
                self.process_global_volume(chunk);
            }
            sink(&self.mix_sound_buffer[..chunk * 2]);
            rendered += chunk;
            to_render -= chunk;
            self.m_ps.m_n_buffer_count -= chunk as u32;
            self.m_ps.m_l_total_sample_count += chunk as u64;
        }
        rendered
    }

    /// `Read()` into interleaved float (libopenmpt's `read_interleaved_float_stereo`: mix value / 2^27)
    pub fn read_f32(&mut self, out: &mut [f32]) -> usize {
        const SCALE: f32 = 1.0 / (1u32 << MIXING_FRACTIONAL_BITS) as f32;
        let mut pos = 0usize;
        self.read(out.len() / 2, &mut |buf| {
            for (o, &v) in out[pos..pos + buf.len()].iter_mut().zip(buf) {
                *o = v as f32 * SCALE;
            }
            pos += buf.len();
        })
    }
}
