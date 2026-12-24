//! `PlayBehaviour` (soundlib/Snd_defs.h), generated from the OpenMPT 0.6.3 header: the numbering is the header's.
#![allow(non_upper_case_globals, dead_code)]

/// No-op - only used during loading (Old general compatibility flag for IT/MPT/XM)
pub const MSF_COMPATIBLE_PLAY: usize = 0;
/// MPT 1.16 swing behaviour (IT/MPT, deprecated)
pub const kMPTOldSwingBehaviour: usize = 1;
/// Emulate broken volume MIDI CC behaviour (IT/MPT/XM, deprecated)
pub const kMIDICCBugEmulation: usize = 2;
/// Old VST MIDI pitch bend behaviour (IT/MPT/XM, deprecated)
pub const kOldMIDIPitchBends: usize = 3;
/// Smooth volume ramping like in FT2 (XM)
pub const kFT2VolumeRamping: usize = 4;
/// F21 and above set speed instead of tempo
pub const kMODVBlankTiming: usize = 5;
/// Execute normal slides at speed 1 as if they were fine slides
pub const kSlidesAtSpeed1: usize = 6;
/// Compute note frequency in Hertz rather than periods
pub const kPeriodsAreHertz: usize = 7;
/// Clamp tempo to 32-255 range.
pub const kTempoClamp: usize = 8;
/// Global volume slide memory is per-channel
pub const kPerChannelGlobalVolSlide: usize = 9;
/// Panning commands override surround and random pan variation
pub const kPanOverride: usize = 10;
/// Avoid instrument handling if there is no note
pub const kITInstrWithoutNote: usize = 11;
/// Volume column portamento never does fine portamento
pub const kITVolColFinePortamento: usize = 12;
/// IT arpeggio algorithm
pub const kITArpeggio: usize = 13;
/// Out-of-range delay command behaviour in IT
pub const kITOutOfRangeDelay: usize = 14;
/// Gxx shares memory with Exx and Fxx
pub const kITPortaMemoryShare: usize = 15;
/// After finishing a pattern loop, set the pattern loop target to the next row
pub const kITPatternLoopTargetReset: usize = 16;
/// Nested pattern loop behaviour
pub const kITFT2PatternLoop: usize = 17;
/// Don't reset ping pong direction with instrument numbers
pub const kITPingPongNoReset: usize = 18;
/// IT envelope reset behaviour
pub const kITEnvelopeReset: usize = 19;
/// Forget the previous note after cutting it
pub const kITClearOldNoteAfterCut: usize = 20;
/// More IT-like Hxx / hx, Rxx, Yxx and autovibrato handling, including more precise LUTs
pub const kITVibratoTremoloPanbrello: usize = 21;
/// Ixx behaves like in IT
pub const kITTremor: usize = 22;
/// Qxx behaves like in IT
pub const kITRetrigger: usize = 23;
/// Properly update C-5 frequency when changing in multisampled instrument
pub const kITMultiSampleBehaviour: usize = 24;
/// Clear portamento target after it has been reached
pub const kITPortaTargetReached: usize = 25;
/// Don't reset loop count on pattern break.
pub const kITPatternLoopBreak: usize = 26;
/// IT-style Oxx edge case handling
pub const kITOffset: usize = 27;
/// IT's swing behaviour
pub const kITSwingBehaviour: usize = 28;
/// NNA is reset on every note change, not every instrument change
pub const kITNNAReset: usize = 29;
/// SCx really stops the sample and does not just mute it
pub const kITSCxStopsSample: usize = 30;
/// IT-style envelope position advance + enable/disable behaviour
pub const kITEnvelopePositionHandling: usize = 31;
/// No sample changes during portamento with Compatible Gxx enabled, instrument envelope reset with portamento
pub const kITPortamentoInstrument: usize = 32;
/// Don't repeat last sample point in ping pong loop, like IT's software mixer
pub const kITPingPongMode: usize = 33;
/// Use triggered note rather than translated note for PPS and other effects
pub const kITRealNoteMapping: usize = 34;
/// SAx should not apply an offset effect to a note next to it
pub const kITHighOffsetNoRetrig: usize = 35;
/// User IT's filter coefficients (unless extended filter range is used)
pub const kITFilterBehaviour: usize = 36;
/// Panning and surround are mutually exclusive
pub const kITNoSurroundPan: usize = 37;
/// Don't retrigger already stopped channels
pub const kITShortSampleRetrig: usize = 38;
/// Don't apply any portamento if no previous note is playing
pub const kITPortaNoNote: usize = 39;
/// Only reset note-off status on portamento in IT Compatible Gxx mode
pub const kITFT2DontResetNoteOffOnPorta: usize = 40;
/// IT volume column effects share their memory with the effect column
pub const kITVolColMemory: usize = 41;
/// Portamento with sample swap plays the new sample from the beginning
pub const kITPortamentoSwapResetsPos: usize = 42;
/// IT ignores instrument note map entries with no note completely
pub const kITEmptyNoteMapSlot: usize = 43;
/// IT-style first tick handling
pub const kITFirstTickHandling: usize = 44;
/// IT-style sample&hold panbrello waveform
pub const kITSampleAndHoldPanbrello: usize = 45;
/// New notes reset portamento target in IT
pub const kITClearPortaTarget: usize = 46;
/// Don't reset panbrello effect until next note or panning effect
pub const kITPanbrelloHold: usize = 47;
/// Sample and instrument panning is only applied on note change, not instrument change
pub const kITPanningReset: usize = 48;
/// Bxx on the same row as SBx terminates the loop in IT (old implementation of kITPatternLoopWithJumps)
pub const kITPatternLoopWithJumpsOld: usize = 49;
/// Instrument number with note-off recalls default volume
pub const kITInstrWithNoteOff: usize = 50;
/// FT2 arpeggio algorithm
pub const kFT2Arpeggio: usize = 51;
/// Rxx behaves like in FT2
pub const kFT2Retrigger: usize = 52;
/// Vibrato depth in volume column does not actually execute the vibrato effect
pub const kFT2VolColVibrato: usize = 53;
/// Don't play portamento-ed note if no previous note is playing
pub const kFT2PortaNoNote: usize = 54;
/// FT2-style Kxx handling
pub const kFT2KeyOff: usize = 55;
/// Volume-column pan slides should be handled like fine slides
pub const kFT2PanSlide: usize = 56;
/// Offset past sample end stops the note
pub const kFT2ST3OffsetOutOfRange: usize = 57;
/// Don't allow MPT extensions to Xxx command in XM
pub const kFT2RestrictXCommand: usize = 58;
/// Retrigger envelopes if there is a note delay with no note
pub const kFT2RetrigWithNoteDelay: usize = 59;
/// Lxx only sets the pan env position if the volume envelope's sustain flag is set
pub const kFT2SetPanEnvPos: usize = 60;
/// Portamento plus instrument number applies the volume settings of the new sample, but not the new sample itself.
pub const kFT2PortaIgnoreInstr: usize = 61;
/// No volume column memory in FT2
pub const kFT2VolColMemory: usize = 62;
/// Next pattern starts on the same row as the last E60 command
pub const kFT2LoopE60Restart: usize = 63;
/// Keep processing silent channels for later 3xx pickup
pub const kFT2ProcessSilentChannels: usize = 64;
/// Reload sample settings even if a note-off is placed next to an instrument number
pub const kFT2ReloadSampleSettings: usize = 65;
/// Portamento with note delay next to it is ignored in FT2
pub const kFT2PortaDelay: usize = 66;
/// Out-of-range transposed notes in FT2
pub const kFT2Transpose: usize = 67;
/// Bxx or Dxx on the same row as E6x terminates the loop in FT2
pub const kFT2PatternLoopWithJumps: usize = 68;
/// Portamento target is not reset with new notes in FT2
pub const kFT2PortaTargetNoReset: usize = 69;
/// FT2 sustain point at end of envelope
pub const kFT2EnvelopeEscape: usize = 70;
/// Txx behaves like in FT2
pub const kFT2Tremor: usize = 71;
/// Out-of-range delay command behaviour in FT2
pub const kFT2OutOfRangeDelay: usize = 72;
/// Use FT2's broken period handling
pub const kFT2Periods: usize = 73;
/// Pan command with delayed note-off
pub const kFT2PanWithDelayedNoteOff: usize = 74;
/// FT2-style volume column handling if there is a note delay
pub const kFT2VolColDelay: usize = 75;
/// Only take the upper 4 bits of sample finetune.
pub const kFT2FinetunePrecision: usize = 76;
/// Don't process any effects on muted S3M channels
pub const kST3NoMutedChannels: usize = 77;
/// Most effects share the same memory in ST3
pub const kST3EffectMemory: usize = 78;
/// Portamento plus instrument number applies the volume settings of the new sample, but not the new sample itself (GUS behaviour).
pub const kST3PortaSampleChange: usize = 79;
/// Do not remember vibrato type in effect memory
pub const kST3VibratoMemory: usize = 80;
/// Cut note instead of limiting  final period (ModPlug Tracker style)
pub const kST3LimitPeriod: usize = 81;
/// Portamento after arpeggio continues at the note where the arpeggio left off
pub const KST3PortaAfterArpeggio: usize = 82;
/// Allow ProTracker-like oneshot loops
pub const kMODOneShotLoops: usize = 83;
/// Do not process any panning commands
pub const kMODIgnorePanning: usize = 84;
/// On-the-fly sample swapping
pub const kMODSampleSwap: usize = 85;
/// Set and reset the correct fade/key-off flags with note-off and instrument number after note-off
pub const kFT2NoteOffFlags: usize = 86;
/// After portamento to different sample within multi-sampled instrument, lone instrument numbers in patterns always recall the new sample's default settings
pub const kITMultiSampleInstrumentNumber: usize = 87;
/// Retrigger note delays on every reptition of a row
pub const kRowDelayWithNoteDelay: usize = 88;
/// FT2-/ProTracker-compatible tremolo ramp down / triangle waveform
pub const kFT2MODTremoloRampWaveform: usize = 89;
/// Portamento up and down have separate memory
pub const kFT2PortaUpDownMemory: usize = 90;
/// ProTracker behaviour for out-of-range note delays
pub const kMODOutOfRangeNoteDelay: usize = 91;
/// ProTracker sets tempo after the first tick
pub const kMODTempoOnSecondTick: usize = 92;
/// If the sustain point of a panning envelope is reached before key-off, FT2 does not escape it anymore
pub const kFT2PanSustainRelease: usize = 93;
/// Legacy release node volume processing
pub const kLegacyReleaseNode: usize = 94;
/// Emulate beating FM oscillators from CDFM / Composer 670
pub const kOPLBeatingOscillators: usize = 95;
/// Note without instrument uses same offset as previous note
pub const kST3OffsetWithoutInstrument: usize = 96;
/// OpenMPT 1.23.01.02 / r4009 broke release nodes past the sustain point, fixed in OpenMPT 1.28
pub const kReleaseNodePastSustainBug: usize = 97;
/// Sometime between OpenMPT 1.18.03.00 and 1.19.01.00, delayed instrument-less notes in XM started recalling the default sample volume and panning
pub const kFT2NoteDelayWithoutInstr: usize = 98;
/// Full control after note-off over OPL voices, ^^^ sends note cut instead of just note-off
pub const kOPLFlexibleNoteOff: usize = 99;
/// Instrument number with note-off recalls default volume - special cases with Old Effects enabled
pub const kITInstrWithNoteOffOldEffects: usize = 100;
/// Update MIDI channel volume on note-off (legacy bug emulation)
pub const kMIDIVolumeOnNoteOffBug: usize = 101;
/// Sample / instrument pan does not override channel pan for following samples / instruments that are not panned
pub const kITDoNotOverrideChannelPan: usize = 102;
/// Bxx right of SBx terminates the loop in IT
pub const kITPatternLoopWithJumps: usize = 103;
/// DCT="Sample" requires sample instrument, DCT="Note" checks old pattern note against new pattern note (previously was checking old pattern note against new translated note)
pub const kITDCTBehaviour: usize = 104;
/// NNA note-off / fade are applied to OPL channels
pub const kOPLwithNNA: usize = 105;
/// Qxy does not retrigger note after it has been cut with ^^^ or SCx
pub const kST3RetrigAfterNoteCut: usize = 106;
/// On-the-fly sample swapping (SoundBlaster behaviour)
pub const kST3SampleSwap: usize = 107;
/// Retrigger effect (Qxy) restarts OPL notes
pub const kOPLRealRetrig: usize = 108;
/// Do not reset OPL channel status at end of envelope (OpenMPT 1.28 inconsistency with samples)
pub const kOPLNoResetAtEnvelopeEnd: usize = 109;
/// Set note frequency to 0 Hz to "stop" OPL notes
pub const kOPLNoteStopWith0Hz: usize = 110;
/// Send note-off events for old note on every note change
pub const kOPLNoteOffOnNoteChange: usize = 111;
/// Reset portamento direction when reaching portamento target from below
pub const kFT2PortaResetDirection: usize = 112;
/// Enforce m_nMaxPeriod
pub const kApplyUpperPeriodLimit: usize = 113;
/// Offset commands even work when there's no note next to them (e.g. DMF, MDL, PLM formats)
pub const kApplyOffsetWithoutNote: usize = 114;
/// Pitch/Pan Separation can be overridden by panning commands (this also fixes a bug where any "special" notes affect PPS)
pub const kITPitchPanSeparation: usize = 115;
/// Use old (less precise) ping-pong overshoot calculation
pub const kImprecisePingPongLoops: usize = 116;
pub const kMaxPlayBehaviours: usize = 117;
