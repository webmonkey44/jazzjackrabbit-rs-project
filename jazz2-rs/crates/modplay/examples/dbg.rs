use modplay::sndfile::SoundFile;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&a[1]).unwrap();
    let mut sf = Box::<SoundFile>::default();
    sf.m_mixer_settings.mixing_freq = 44100;
    assert!(sf.read_j2b(&data) && sf.finish_create());
    sf.init_player();
    println!("chn {} smp {} ins {} speed {} tempo {:?} gv {} flags {:x} pb {:x}", sf.m_n_channels, sf.m_n_samples, sf.m_n_instruments, sf.m_n_default_speed, sf.m_n_default_tempo, sf.m_n_default_global_volume, sf.m_song_flags, sf.m_play_behaviour);
    let ticks: usize = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(1);
    for t in 0..ticks {
        sf.read_note();
        println!("tick {t}: row {} order {} spt {} mixch {}", sf.m_ps.m_n_row, sf.m_ps.m_n_current_order, sf.m_ps.m_n_samples_per_tick, sf.m_n_mix_channels);
        for i in 0..sf.m_n_mix_channels as usize {
            let n = sf.m_ps.chn_mix[i] as usize;
            let c = &sf.m_ps.chn[n];
            println!("  ch{n} smp {:?} flags {:x} per {} inc {:x} vol {} ins {} gv {} rv {} pan {} new {}/{} lv {}/{} ramp {} rs {} cut {} res {} filt {:x}/{:x}/{:x} len {} ls {} le {}",
                c.p_mod_sample, c.dw_flags, c.n_period, c.increment.0, c.n_volume, c.n_ins_vol, c.n_global_vol, c.n_real_volume, c.n_real_pan, c.new_left_vol, c.new_right_vol, c.left_vol, c.right_vol, c.n_ramp_length, c.resampling_mode, c.n_cut_off, c.n_resonance, c.n_filter_a0, c.n_filter_b0, c.n_filter_b1, c.n_length, c.n_loop_start, c.n_loop_end);
        }
        let mut sink = |_: &[i32]| {};
        let spt = sf.m_ps.m_n_buffer_count as usize;
        sf.m_ps.m_n_buffer_count = spt as u32;
        let _ = sf.read(0, &mut sink);
        sf.create_stereo_mix(spt.min(512));
        sf.m_ps.m_n_buffer_count = 0;
    }
}
