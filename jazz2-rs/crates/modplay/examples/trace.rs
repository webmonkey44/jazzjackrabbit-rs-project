//! trace MODULE CHANNEL [SECONDS]: prints each played row's cell on CHANNEL with the time it starts
use modplay::sndfile::SoundFile;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let data = std::fs::read(&a[1]).unwrap();
    let ch: usize = a[2].parse().unwrap();
    let secs: f64 = a.get(3).map(|s| s.parse().unwrap()).unwrap_or(8.0);
    let mut sf = Box::<SoundFile>::default();
    sf.m_mixer_settings.mixing_freq = 44100;
    let ok = if data.starts_with(b"Extended Module: ") { sf.read_xm(&data) } else if data.starts_with(b"IMPM") { sf.read_it(&data) } else if &data[44..48] == b"SCRM" { sf.read_s3m(&data) } else { sf.read_am(&data) };
    assert!(ok && sf.finish_create());
    sf.init_player();
    println!("chn {} smp {} ins {} speed {} tempo {:?} gv {} flags {:x} pb {:x} ver {:x} mix {:?}", sf.m_n_channels, sf.m_n_samples, sf.m_n_instruments, sf.m_n_default_speed, sf.m_n_default_tempo, sf.m_n_default_global_volume, sf.m_song_flags, sf.m_play_behaviour, sf.m_dw_last_saved_with_version, sf.m_n_mix_levels);
    let mut frames = 0usize;
    let mut last = (u16::MAX, u32::MAX);
    while (frames as f64) < secs * 44100.0 {
        let n = sf.read(64, &mut |_| {});
        if n == 0 { break; }
        let cur = (sf.m_ps.m_n_current_order, sf.m_ps.m_n_row);
        if cur != last {
            last = cur;
            let pat = sf.m_ps.m_n_pattern;
            let m = sf.cell(pat, sf.m_ps.m_n_row, ch as u16);
            let c = &sf.m_ps.chn[ch];
            println!("{:.3}s ord {} pat {} row {} speed {} | note {} ins {} vc {} v {} cmd {} p {:02x} | per {} vol {} smp {:?} pos {:x}", frames as f64 / 44100.0, cur.0, pat, cur.1, sf.m_ps.m_n_music_speed, m.note, m.instr, m.volcmd, m.vol, m.command, m.param, c.n_period, c.n_volume, c.p_mod_sample, c.position.0);
        }
        frames += n;
    }
}
