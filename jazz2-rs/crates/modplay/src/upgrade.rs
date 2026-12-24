//! UpgradeModule.cpp: corrections for modules saved with older OpenMPT / ModPlug Tracker versions.

use crate::behaviour::*;
use crate::load_it::ver;
use crate::sndfile::*;
use crate::types::*;

/// `Version::Masked(0xFFFF0000)`
const fn major(v: u32) -> u32 {
    v & 0xFFFF_0000
}

/// `InstrumentEnvelope::Convert(MOD_TYPE_XM, to)` for a non-XM target
fn envelope_xm_to_it(env: &mut InstrumentEnvelope) {
    if env.n_sustain_start > env.n_loop_end && env.has(ENV_LOOP) {
        env.set(ENV_SUSTAIN, false);
    }
    let le = env.n_loop_end as usize;
    if env.n_loop_end > env.n_loop_start && env.has(ENV_LOOP) && le < env.nodes.len() {
        if env.nodes[le].tick as i32 - 1 > env.nodes[le - 1].tick as i32 {
            let tick = env.nodes[le].tick - 1;
            let value = env.get_value_from_position(tick as i32, 64, ENVELOPE_MAX) as u8;
            env.nodes.insert(le, EnvelopeNode { tick, value });
        } else {
            env.n_loop_end -= 1;
        }
    }
}

fn upgrade_legacy_macro(s: &mut String) {
    *s = s
        .chars()
        .map(|c| match c {
            'a'..='f' => c.to_ascii_uppercase(),
            'K' | 'k' => 'c',
            'X' | 'x' | 'Y' | 'y' => 'z',
            c => c,
        })
        .collect();
}

impl SoundFile {
    /// `UpgradePatternData` over all patterns
    fn upgrade_pattern_data(&mut self) {
        let version = self.m_dw_last_saved_with_version;
        let mod_type = self.get_type();
        let compat_play = self.pb(MSF_COMPATIBLE_PLAY);
        let num_ins = self.m_n_instruments;
        let it_tremor = self.pb(kITTremor);
        let old_fx = self.song(SONG_ITOLDEFFECTS);
        let nch = self.m_n_channels as usize;
        for pat in self.patterns.iter_mut().flatten() {
            for idx in 0..pat.data.len() {
                let cur_chn = idx % nch;
                let mut m = pat.data[idx];
                if m.is_pc_note() {
                    continue;
                }
                if mod_type == MOD_TYPE_S3M {
                    if version < ver(1, 0x19, 0, 0) && m.command == CMD_GLOBALVOLUME {
                        m.param = m.param.min(64);
                    }
                } else if mod_type & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0 {
                    if version < ver(1, 0x17, 0x03, 0x02) || (!compat_play && version < ver(1, 0x20, 0, 0)) {
                        if m.command == CMD_GLOBALVOLUME {
                            m.param = m.param.min(128);
                        } else if m.command == CMD_S3MCMDEX {
                            if m.param == 0xC0 {
                                m.command = CMD_NONE;
                                m.note = NOTE_NOTECUT;
                            } else if m.param == 0xD0 {
                                m.command = CMD_NONE;
                            }
                        }
                    }
                    let note_vol_slide = (version < ver(1, 0x18, 0, 0) || (!compat_play && version < ver(1, 0x20, 0, 0)))
                        && matches!(m.command, CMD_VOLUMESLIDE | CMD_VIBRATOVOL | CMD_TONEPORTAVOL | CMD_PANNINGSLIDE);
                    let chan_vol_slide = version < ver(1, 0x20, 0, 0) && matches!(m.command, CMD_GLOBALVOLSLIDE | CMD_CHANNELVOLSLIDE);
                    if (note_vol_slide || chan_vol_slide)
                        && m.param & 0x0F != 0x00
                        && m.param & 0x0F != 0x0F
                        && m.param & 0xF0 != 0x00
                        && m.param & 0xF0 != 0xF0
                    {
                        if m.command == CMD_GLOBALVOLSLIDE {
                            m.param &= 0xF0;
                        } else {
                            m.param &= 0x0F;
                        }
                    }
                    if version < ver(1, 0x22, 0x01, 0x04) && version != ver(1, 0x22, 0, 0) && num_ins != 0 && m.instr as u16 > num_ins && !compat_play {
                        m.volcmd = VOLCMD_VOLUME;
                        m.vol = 0;
                    }
                    if m.command == CMD_TREMOR && m.param == 0x11 && version < ver(1, 0x29, 0x12, 0x02) && it_tremor && !old_fx {
                        m.param = 0;
                    }
                } else if mod_type == MOD_TYPE_XM {
                    if ((version >= ver(1, 0x17, 0x03, 0x02) && compat_play) || version >= ver(1, 0x20, 0, 0))
                        && version < ver(1, 0x24, 0x02, 0x02)
                        && m.command == CMD_GLOBALVOLUME
                        && m.param > 64
                    {
                        m.command = CMD_NONE;
                    }
                    if (version < ver(1, 0x19, 0, 0) || (!compat_play && version < ver(1, 0x20, 0, 0)))
                        && m.command == CMD_OFFSET
                        && m.volcmd == VOLCMD_TONEPORTAMENTO
                    {
                        m.command = CMD_NONE;
                    }
                    if version < ver(1, 0x20, 0x01, 0x10)
                        && m.volcmd == VOLCMD_TONEPORTAMENTO
                        && m.command == CMD_TONEPORTAMENTO
                        && (m.vol != 0 || compat_play)
                        && m.param != 0
                    {
                        m.volcmd = VOLCMD_NONE;
                        let p = m.param as u16 + ((m.vol as u16) << 4);
                        m.param = p.min(255) as u8;
                    }
                    if version < ver(1, 0x22, 0x07, 0x09) && m.command == CMD_SPEED && m.param == 0 {
                        m.command = CMD_NONE;
                    }
                }
                if version < ver(1, 0x20, 0, 0) {
                    let fix_s6x = m.command == CMD_S3MCMDEX && m.param & 0xF0 == 0x60;
                    let fix_x6x = m.command == CMD_XFINEPORTAUPDOWN
                        && m.param & 0xF0 == 0x60
                        && (!(compat_play && mod_type == MOD_TYPE_XM) || version < ver(1, 0x18, 0, 0));
                    if fix_s6x || fix_x6x {
                        for f in &mut pat.data[idx - cur_chn..idx] {
                            if (f.command == CMD_S3MCMDEX || f.command == CMD_XFINEPORTAUPDOWN) && f.param & 0xF0 == 0x60 {
                                f.command = CMD_NONE;
                            }
                        }
                    }
                    if m.command == CMD_S3MCMDEX && m.param & 0xF0 == 0xE0 {
                        for f in &mut pat.data[idx - cur_chn..idx] {
                            if f.command == CMD_S3MCMDEX && f.param & 0xF0 == 0xE0 {
                                f.command = CMD_NONE;
                            }
                        }
                    }
                }
                if m.volcmd == VOLCMD_VIBRATODEPTH && version < ver(1, 0x27, 0, 0x37) && version != ver(1, 0x27, 0, 0) {
                    if m.command == CMD_VIBRATOVOL && m.vol > 0 {
                        m.command = CMD_VOLUMESLIDE;
                    } else if (m.command == CMD_VIBRATO || m.command == CMD_FINEVIBRATO) && m.param & 0x0F == 0 {
                        m.command = CMD_VIBRATO;
                        m.param |= m.vol & 0x0F;
                        m.volcmd = VOLCMD_NONE;
                    } else if matches!(m.command, CMD_VIBRATO | CMD_VIBRATOVOL | CMD_FINEVIBRATO) {
                        m.volcmd = VOLCMD_NONE;
                    }
                }
                if mod_type != MOD_TYPE_MPT && m.volcmd == VOLCMD_OFFSET && m.command == CMD_NONE {
                    m.command = CMD_OFFSET;
                    m.param = m.vol << 3;
                    m.volcmd = VOLCMD_NONE;
                }
                if m.volcmd == VOLCMD_OFFSET && m.command == CMD_OFFSET && version < ver(1, 0x30, 0, 0x14) {
                    if m.param != 0 || m.vol == 0 {
                        m.volcmd = VOLCMD_NONE;
                    } else {
                        m.command = CMD_NONE;
                    }
                }
                pat.data[idx] = m;
            }
        }
    }

    /// `UpgradeModule()`
    pub fn upgrade_module(&mut self) {
        let v = self.m_dw_last_saved_with_version;
        let ty = self.get_type();
        let is_it = ty & (MOD_TYPE_IT | MOD_TYPE_MPT) != 0;
        if v < ver(1, 0x17, 0x02, 0x46) && v != ver(1, 0x17, 0, 0) {
            self.pb_set(MSF_COMPATIBLE_PLAY, false);
        }
        let compat_it = self.pb(MSF_COMPATIBLE_PLAY) && is_it;
        let compat_xm = self.pb(MSF_COMPATIBLE_PLAY) && ty == MOD_TYPE_XM;

        if v < ver(1, 0x20, 0, 0) {
            for i in 1..=self.m_n_instruments as usize {
                let Some(ins) = self.instruments[i].as_mut() else { continue };
                ins.n_vol_swing = (ins.n_vol_swing as u32 * 100 / 64).min(100) as u8;
                if !compat_it || v < ver(1, 0x18, 0, 0) {
                    ins.n_pps = ((ins.n_pps as i32 + if ins.n_pps >= 0 { 1 } else { -1 }) / 2) as i8;
                }
                if !compat_it || v < ver(1, 0x17, 0x03, 0x02) {
                    if ty & MOD_TYPE_XM == 0 {
                        envelope_xm_to_it(&mut ins.pitch_env);
                    }
                }
                let (mix_plug, midi_ok) = (ins.n_mix_plug, ins.has_valid_midi_channel());
                let swings = ins.n_vol_swing | ins.n_pan_swing | ins.n_cut_swing | ins.n_res_swing;
                if v >= ver(1, 0x17, 0, 0) && v < ver(1, 0x17, 0x02, 0x50) && mix_plug != 0 && midi_ok {
                    self.pb_set(kMIDICCBugEmulation, true);
                }
                if v < ver(1, 0x17, 0x02, 0x50) && swings != 0 {
                    self.pb_set(kMPTOldSwingBehaviour, true);
                    break;
                }
            }
            if is_it && (v < ver(1, 0x17, 0x03, 0x02) || !compat_it) {
                for i in 1..=self.m_n_samples as usize {
                    let s = &mut self.samples[i];
                    if s.n_vib_sweep == 0 && (s.n_vib_depth | s.n_vib_rate) != 0 {
                        s.n_vib_sweep = 255;
                    }
                }
            }
            self.m_midi_cfg.sfx.iter_mut().for_each(upgrade_legacy_macro);
            self.m_midi_cfg.zxx.iter_mut().for_each(upgrade_legacy_macro);
        }

        if v < ver(1, 0x20, 0x02, 0x10) && v != ver(1, 0x20, 0, 0) && ty & (MOD_TYPE_XM | MOD_TYPE_IT | MOD_TYPE_MPT) != 0 {
            let mut instr_plugs = false;
            for i in 1..=self.m_n_instruments as usize {
                if let Some(ins) = self.instruments[i].as_mut() {
                    if ins.n_midi_channel != 0 {
                        ins.midi_pwd = 13;
                        instr_plugs = true;
                    }
                }
            }
            if instr_plugs {
                self.pb_set(kOldMIDIPitchBends, true);
            }
        }

        if v < ver(1, 0x22, 0x03, 0x12) && v != ver(1, 0x22, 0, 0) && is_it && (self.pb(MSF_COMPATIBLE_PLAY) || self.pb(kMPTOldSwingBehaviour)) {
            for i in 1..=self.m_n_instruments as usize {
                if let Some(ins) = self.instruments[i].as_mut() {
                    if ins.n_pan_swing != 0 && ins.pan_env.has(ENV_ENABLED) {
                        ins.n_pan_swing = 0;
                    }
                }
            }
        }

        if ty == MOD_TYPE_XM && v >= ver(1, 0x22, 0x07, 0x19) && v < ver(1, 0x23, 0x01, 0x04) && self.m_n_mix_levels == MixLevels::Compatible {
            self.set_mix_levels(MixLevels::CompatibleFT2);
        }

        if v < ver(1, 0x25, 0, 0x07) && v != ver(1, 0x25, 0, 0) {
            for i in 1..=self.m_n_instruments as usize {
                if let Some(ins) = self.instruments[i].as_mut() {
                    if ins.n_vol_swing != 0 && ins.n_midi_channel != 0 && ins.keyboard.iter().all(|&s| s == 0) {
                        ins.n_vol_swing = 0;
                    }
                }
            }
        }

        if v < ver(1, 0x26, 0, 0) {
            for i in 1..=self.m_n_instruments as usize {
                if let Some(ins) = self.instruments[i].as_mut() {
                    ins.n_pps = ((ins.n_pps as i32 + if ins.n_pps >= 0 { 1 } else { -1 }) / 2) as i8;
                    if !compat_it || v < ver(1, 0x18, 0, 0) {
                        ins.n_pan_swing = ((ins.n_pan_swing as u32 + 3) / 4) as u8;
                    }
                }
            }
        }

        if v < ver(1, 0x28, 0, 0x12) {
            let any = (1..=self.m_n_instruments as usize)
                .any(|i| self.instruments[i].as_ref().map(|ins| ins.vol_env.n_release_node != ENV_RELEASE_NODE_UNSET).unwrap_or(false));
            if any {
                self.pb_set(kLegacyReleaseNode, true);
            }
        }

        if v < ver(1, 0x30, 0, 0x54) {
            let any = (1..=self.m_n_samples as usize)
                .any(|i| self.samples[i].has_sample_data() && self.samples[i].u_flags & (CHN_PINGPONGLOOP | CHN_PINGPONGSUSTAIN) != 0);
            if any {
                self.pb_set(kImprecisePingPongLoops, true);
            }
        }

        self.upgrade_pattern_data();

        if compat_it && v < ver(1, 0x26, 0, 0) {
            const B: &[(usize, u32)] = &[
                (kTempoClamp, ver(1, 0x17, 0x03, 0x02)),
                (kPerChannelGlobalVolSlide, ver(1, 0x17, 0x03, 0x02)),
                (kPanOverride, ver(1, 0x17, 0x03, 0x02)),
                (kITInstrWithoutNote, ver(1, 0x17, 0x02, 0x46)),
                (kITVolColFinePortamento, ver(1, 0x17, 0x02, 0x49)),
                (kITArpeggio, ver(1, 0x17, 0x02, 0x49)),
                (kITOutOfRangeDelay, ver(1, 0x17, 0x02, 0x49)),
                (kITPortaMemoryShare, ver(1, 0x17, 0x02, 0x49)),
                (kITPatternLoopTargetReset, ver(1, 0x17, 0x02, 0x49)),
                (kITFT2PatternLoop, ver(1, 0x17, 0x02, 0x49)),
                (kITPingPongNoReset, ver(1, 0x17, 0x02, 0x51)),
                (kITEnvelopeReset, ver(1, 0x17, 0x02, 0x51)),
                (kITClearOldNoteAfterCut, ver(1, 0x17, 0x02, 0x52)),
                (kITVibratoTremoloPanbrello, ver(1, 0x17, 0x03, 0x02)),
                (kITTremor, ver(1, 0x17, 0x03, 0x02)),
                (kITRetrigger, ver(1, 0x17, 0x03, 0x02)),
                (kITMultiSampleBehaviour, ver(1, 0x17, 0x03, 0x02)),
                (kITPortaTargetReached, ver(1, 0x17, 0x03, 0x02)),
                (kITPatternLoopBreak, ver(1, 0x17, 0x03, 0x02)),
                (kITOffset, ver(1, 0x17, 0x03, 0x02)),
                (kITSwingBehaviour, ver(1, 0x18, 0, 0)),
                (kITNNAReset, ver(1, 0x18, 0, 0)),
                (kITSCxStopsSample, ver(1, 0x18, 0, 0x01)),
                (kITEnvelopePositionHandling, ver(1, 0x18, 0x01, 0)),
                (kITPortamentoInstrument, ver(1, 0x19, 0, 0x01)),
                (kITPingPongMode, ver(1, 0x19, 0, 0x21)),
                (kITRealNoteMapping, ver(1, 0x19, 0, 0x30)),
                (kITHighOffsetNoRetrig, ver(1, 0x20, 0, 0x14)),
                (kITFilterBehaviour, ver(1, 0x20, 0, 0x35)),
                (kITNoSurroundPan, ver(1, 0x20, 0, 0x53)),
                (kITShortSampleRetrig, ver(1, 0x20, 0, 0x54)),
                (kITPortaNoNote, ver(1, 0x20, 0, 0x56)),
                (kRowDelayWithNoteDelay, ver(1, 0x20, 0, 0x76)),
                (kITFT2DontResetNoteOffOnPorta, ver(1, 0x20, 0x02, 0x06)),
                (kITVolColMemory, ver(1, 0x21, 0x01, 0x16)),
                (kITPortamentoSwapResetsPos, ver(1, 0x21, 0x01, 0x25)),
                (kITEmptyNoteMapSlot, ver(1, 0x21, 0x01, 0x25)),
                (kITFirstTickHandling, ver(1, 0x22, 0x07, 0x09)),
                (kITSampleAndHoldPanbrello, ver(1, 0x22, 0x07, 0x19)),
                (kITClearPortaTarget, ver(1, 0x23, 0x04, 0x03)),
                (kITPanbrelloHold, ver(1, 0x24, 0x01, 0x06)),
                (kITPanningReset, ver(1, 0x24, 0x01, 0x06)),
                (kITPatternLoopWithJumpsOld, ver(1, 0x25, 0, 0x19)),
            ];
            for &(b, bv) in B {
                self.pb_set(b, v >= bv || v == major(bv));
            }
        } else if compat_xm && v < ver(1, 0x26, 0, 0) {
            const B: &[(usize, u32)] = &[
                (kTempoClamp, ver(1, 0x17, 0x03, 0x02)),
                (kPerChannelGlobalVolSlide, ver(1, 0x17, 0x03, 0x02)),
                (kPanOverride, ver(1, 0x17, 0x03, 0x02)),
                (kITFT2PatternLoop, ver(1, 0x17, 0x03, 0x02)),
                (kFT2Arpeggio, ver(1, 0x17, 0x03, 0x02)),
                (kFT2Retrigger, ver(1, 0x17, 0x03, 0x02)),
                (kFT2VolColVibrato, ver(1, 0x17, 0x03, 0x02)),
                (kFT2PortaNoNote, ver(1, 0x17, 0x03, 0x02)),
                (kFT2KeyOff, ver(1, 0x17, 0x03, 0x02)),
                (kFT2PanSlide, ver(1, 0x17, 0x03, 0x02)),
                (kFT2ST3OffsetOutOfRange, ver(1, 0x17, 0x03, 0x02)),
                (kFT2RestrictXCommand, ver(1, 0x18, 0, 0)),
                (kFT2RetrigWithNoteDelay, ver(1, 0x18, 0, 0)),
                (kFT2SetPanEnvPos, ver(1, 0x18, 0, 0)),
                (kFT2PortaIgnoreInstr, ver(1, 0x18, 0, 0x01)),
                (kFT2VolColMemory, ver(1, 0x18, 0x01, 0)),
                (kFT2LoopE60Restart, ver(1, 0x18, 0x02, 0x01)),
                (kFT2ProcessSilentChannels, ver(1, 0x18, 0x02, 0x01)),
                (kFT2ReloadSampleSettings, ver(1, 0x20, 0, 0x36)),
                (kFT2PortaDelay, ver(1, 0x20, 0, 0x40)),
                (kFT2Transpose, ver(1, 0x20, 0, 0x62)),
                (kFT2PatternLoopWithJumps, ver(1, 0x20, 0, 0x69)),
                (kFT2PortaTargetNoReset, ver(1, 0x20, 0, 0x69)),
                (kFT2EnvelopeEscape, ver(1, 0x20, 0, 0x77)),
                (kFT2Tremor, ver(1, 0x20, 0x01, 0x11)),
                (kFT2OutOfRangeDelay, ver(1, 0x20, 0x02, 0x02)),
                (kFT2Periods, ver(1, 0x22, 0x03, 0x01)),
                (kFT2PanWithDelayedNoteOff, ver(1, 0x22, 0x03, 0x02)),
                (kFT2VolColDelay, ver(1, 0x22, 0x07, 0x19)),
                (kFT2FinetunePrecision, ver(1, 0x22, 0x07, 0x19)),
            ];
            for &(b, bv) in B {
                self.pb_set(b, v >= bv);
            }
        }

        if is_it {
            const B: &[(usize, u32)] = &[
                (kITInstrWithNoteOff, ver(1, 0x26, 0, 0x01)),
                (kITMultiSampleInstrumentNumber, ver(1, 0x27, 0, 0x27)),
                (kITInstrWithNoteOffOldEffects, ver(1, 0x28, 0x02, 0x06)),
                (kITDoNotOverrideChannelPan, ver(1, 0x29, 0, 0x22)),
                (kITPatternLoopWithJumps, ver(1, 0x29, 0, 0x32)),
                (kITDCTBehaviour, ver(1, 0x29, 0, 0x57)),
                (kITPitchPanSeparation, ver(1, 0x30, 0, 0x53)),
            ];
            for &(b, bv) in B {
                if v < major(bv) || (v > major(bv) && v < bv) {
                    self.pb_set(b, false);
                }
            }
        } else if ty == MOD_TYPE_XM {
            const B: &[(usize, u32)] = &[
                (kFT2NoteOffFlags, ver(1, 0x27, 0, 0x27)),
                (kRowDelayWithNoteDelay, ver(1, 0x27, 0, 0x37)),
                (kFT2MODTremoloRampWaveform, ver(1, 0x27, 0, 0x37)),
                (kFT2PortaUpDownMemory, ver(1, 0x27, 0, 0x37)),
                (kFT2PanSustainRelease, ver(1, 0x28, 0, 0x09)),
                (kFT2NoteDelayWithoutInstr, ver(1, 0x28, 0, 0x44)),
                (kITFT2DontResetNoteOffOnPorta, ver(1, 0x29, 0, 0x34)),
                (kFT2PortaResetDirection, ver(1, 0x30, 0, 0x40)),
            ];
            for &(b, bv) in B {
                if v < bv {
                    self.pb_set(b, false);
                }
            }
        } else if ty == MOD_TYPE_S3M {
            const B: &[(usize, u32)] = &[
                (kST3NoMutedChannels, ver(1, 0x18, 0, 0)),
                (kST3EffectMemory, ver(1, 0x20, 0, 0)),
                (kRowDelayWithNoteDelay, ver(1, 0x20, 0, 0)),
                (kST3PortaSampleChange, ver(1, 0x22, 0, 0)),
                (kST3VibratoMemory, ver(1, 0x26, 0, 0)),
                (kITPanbrelloHold, ver(1, 0x26, 0, 0)),
                (KST3PortaAfterArpeggio, ver(1, 0x27, 0, 0)),
                (kST3OffsetWithoutInstrument, ver(1, 0x28, 0, 0)),
                (kST3RetrigAfterNoteCut, ver(1, 0x29, 0, 0)),
                (kFT2ST3OffsetOutOfRange, ver(1, 0x29, 0, 0)),
                (kApplyUpperPeriodLimit, ver(1, 0x30, 0, 0x45)),
            ];
            for &(b, bv) in B {
                if v < bv {
                    self.pb_set(b, false);
                }
            }
        }

        if ty == MOD_TYPE_XM && v < ver(1, 0x19, 0, 0) {
            self.pb_set(kFT2NoteDelayWithoutInstr, true);
        }
        if v >= ver(1, 0x27, 0, 0x27) && v < ver(1, 0x27, 0, 0x49) {
            for i in 0..5 {
                let b = self.pb(kST3NoMutedChannels + i);
                self.pb_set(kFT2NoteOffFlags + i, b);
                self.pb_set(kST3NoMutedChannels + i, false);
            }
        }
        if v < ver(1, 0x17, 0, 0) {
            self.pb_set(kTempoClamp, true);
        } else if v <= ver(1, 0x20, 0x01, 0x03) && v != ver(1, 0x20, 0, 0) {
            self.pb_set(kSlidesAtSpeed1, true);
        }
        if self.song(SONG_LINEARSLIDES) {
            if v < ver(1, 0x24, 0, 0) {
                self.pb_set(kPeriodsAreHertz, false);
            } else if v < ver(1, 0x26, 0, 0) && is_it {
                self.pb_set(kPeriodsAreHertz, true);
            }
        } else if v < ver(1, 0x30, 0, 0x36) && v != ver(1, 0x30, 0, 0) {
            self.pb_set(kPeriodsAreHertz, false);
        }
        if self.pb(kITEnvelopePositionHandling) && v >= ver(1, 0x23, 0x01, 0x02) && v < ver(1, 0x28, 0, 0x43) {
            let any = (1..=self.m_n_instruments as usize).any(|i| {
                self.instruments[i]
                    .as_ref()
                    .map(|ins| {
                        let e = &ins.vol_env;
                        e.n_release_node != ENV_RELEASE_NODE_UNSET && e.has(ENV_SUSTAIN) && e.n_release_node > e.n_sustain_end
                    })
                    .unwrap_or(false)
            });
            if any {
                self.pb_set(kReleaseNodePastSustainBug, true);
            }
        }
    }
}
