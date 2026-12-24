use modplay::sndfile::SoundFile;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&a[1]).unwrap();
    let mut sf = Box::<SoundFile>::default();
    sf.m_mixer_settings.mixing_freq = 44100;
    assert!(sf.read_it(&data) && sf.finish_create());
    for i in 1..=sf.m_n_instruments as usize {
        if let Some(ins) = &sf.instruments[i] {
            println!("ins {i}: fade {} gv {} pan {} flags {:x} nna {:?} dct {:?} dna {:?} pps {} ppc {} ifc {:x} ifr {:x} fm {:?}", ins.n_fade_out, ins.n_global_vol, ins.n_pan, ins.dw_flags, ins.n_nna, ins.n_dct, ins.n_dna, ins.n_pps, ins.n_ppc, ins.n_ifc, ins.n_ifr, ins.filter_mode);
            for (n, e) in [("vol", &ins.vol_env), ("pan", &ins.pan_env), ("pit", &ins.pitch_env)] {
                println!("  {n} flags {:x} loop {}-{} sus {}-{} nodes {:?}", e.dw_flags, e.n_loop_start, e.n_loop_end, e.n_sustain_start, e.n_sustain_end, e.nodes.iter().map(|x| (x.tick, x.value)).collect::<Vec<_>>());
            }
            if let Some(k) = a.get(2) { let k: usize = k.parse().unwrap(); println!("  key {} -> note {} smp {}", k, ins.note_map[k], ins.keyboard[k]); }
        }
    }
    for i in 1..=sf.m_n_samples as usize {
        let s = &sf.samples[i];
        println!("smp {i}: len {} loop {}-{} sus {}-{} c5 {} vol {} gv {} pan {} flags {:x} vib {} {} {} {}", s.n_length, s.n_loop_start, s.n_loop_end, s.n_sustain_start, s.n_sustain_end, s.n_c5_speed, s.n_volume, s.n_global_vol, s.n_pan, s.u_flags, s.n_vib_type, s.n_vib_sweep, s.n_vib_depth, s.n_vib_rate);
    }
}
