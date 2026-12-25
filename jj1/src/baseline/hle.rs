//! High-level emulation of the environment JAZZ.EXE runs in:
//! Borland RTM (KERNEL/RTM imports), DPMI 0.9 host, DOS INT 21h, and
//! the BIOS services it uses. Everything here is deterministic given
//! the same inputs and virtual clock.

use crate::alloc::Allocator;
use crate::cpu::*;
use crate::machine::{Hw, Machine, THUNK_BASE};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const ID_INT: u16 = 0x0100; // + vector
pub const ID_EXC: u16 = 0x0200; // + exception
pub const ID_KERNEL: u16 = 0x1000; // + ordinal
pub const ID_RTM: u16 = 0x2000; // + ordinal
/// Trap ids of routine replacements (+ hook index), handled by `Machine::trap`.
pub const ID_PORT: u16 = 0x8000;
/// Return trap for Rust code calling original code (`call_far`).
pub const ID_PORT_RET: u16 = 0x7FFF;
pub const ID_INT8_EOI: u16 = 0x0301;
pub const ID_RMCB: u16 = 0x0400; // + n

#[derive(Clone)]
pub struct OpenFile {
    pub path: PathBuf,
    pub data: Vec<u8>,
    pub pos: usize,
    pub dirty: bool,
    pub writable: bool,
}

#[derive(Clone)]
pub struct Hle {
    /// the extracted game data (jazz --extract) loaded in place of JAZZ.EXE
    pub data_file: Option<PathBuf>,
    /// which JAZZ.EXE build was loaded (None: not a known one)
    pub build: Option<&'static crate::relayout::Build>,
    /// its Holiday Hare layout (empty for Holiday Hare itself)
    pub layout: crate::relayout::Layout,
    pub game_dir: PathBuf,
    pub save_dir: PathBuf,
    pub ext: Allocator,
    pub dosmem: Allocator,
    pub files: Vec<Option<OpenFile>>,
    pub dta: (u16, u32),
    pub find_state: HashMap<u32, (Vec<(String, u32, u8)>, usize)>,
    pub psp_sel: u16,
    pub psp_seg: u16,
    pub env_sel: u16,
    pub seg_cache: HashMap<u16, u16>,
    pub thunks: HashMap<u16, u32>,
    thunk_next: u32,
    pub globals: HashMap<u16, (u32, u32, u16)>, // handle sel -> (base, size, nsel)
    pub mem_blocks: HashMap<u32, u32>,          // DPMI 0501 handle -> base
    pub dos_blocks: HashMap<u16, (u32, u16)>,   // sel -> (base, nsel)
    pub seg_sels: Vec<u16>,
    pub seg_bases: Vec<u32>,
    pub start_unix: u64,
    pub console: Vec<u8>,
    pub idle: bool,
    pub trace_calls: bool,
    pub unhandled: std::collections::BTreeMap<String, u32>,
    pub vif: bool,
    pub cmdline: String,
    pub rmcb_next: u16,
    pub video_mode: u8,
    pub log: bool,
    /// DOS console: scan code still to deliver after an extended key's 0
    pub pending_scan: Option<u8>,
    /// read-only file overlays (enabled mods), searched after the save dir
    pub overlays: Vec<PathBuf>,
    /// set when a LEVELn.www file is opened (for mod hooks)
    pub level_loaded: Option<(i64, i64)>,
    /// sound driver images bound by the game (file name, linear base)
    pub drivers: Vec<(String, u32)>,
    /// files the game opens that the program provides itself (upper-case
    /// base name -> contents): the sound driver images in port mode
    pub vfiles: HashMap<String, Vec<u8>>,
    /// a 64K block (selector, base) of our own for the sprites the level
    /// modes add when the game's sprite blocks are full (port load_sprites)
    pub extra_sprite_block: Option<(u16, u32)>,
}

fn rd16(hw: &mut Hw, a: u32) -> u16 {
    crate::cpu::Bus::rd16(hw, a)
}
fn wr16(hw: &mut Hw, a: u32, v: u16) {
    crate::cpu::Bus::wr16(hw, a, v)
}
fn rd32(hw: &mut Hw, a: u32) -> u32 {
    crate::cpu::Bus::rd32(hw, a)
}
fn wr32(hw: &mut Hw, a: u32, v: u32) {
    crate::cpu::Bus::wr32(hw, a, v)
}
fn rd8(hw: &mut Hw, a: u32) -> u8 {
    crate::cpu::Bus::rd8(hw, a)
}
fn wr8(hw: &mut Hw, a: u32, v: u8) {
    crate::cpu::Bus::wr8(hw, a, v)
}

impl Hle {
    pub fn new(game_dir: PathBuf, save_dir: PathBuf) -> Self {
        Hle {
            data_file: None,
            build: None,
            layout: Default::default(),
            game_dir,
            save_dir,
            ext: Allocator::new(0x0020_0000, (crate::machine::RAM_SIZE as u32) - 0x0020_0000, 16),
            dosmem: Allocator::new(0x0002_0000, 0x0009_F000 - 0x0002_0000, 16),
            files: (0..5).map(|_| None).collect(),
            dta: (0, 0),
            find_state: HashMap::new(),
            psp_sel: 0,
            psp_seg: 0,
            env_sel: 0,
            seg_cache: HashMap::new(),
            thunks: HashMap::new(),
            thunk_next: 0,
            globals: HashMap::new(),
            mem_blocks: HashMap::new(),
            dos_blocks: HashMap::new(),
            seg_sels: Vec::new(),
            seg_bases: Vec::new(),
            start_unix: 0,
            console: Vec::new(),
            idle: false,
            trace_calls: false,
            unhandled: Default::default(),
            vif: true,
            cmdline: String::new(),
            rmcb_next: 0,
            video_mode: 3,
            log: false,
            pending_scan: None,
            overlays: Vec::new(),
            level_loaded: None,
            drivers: Vec::new(),
            vfiles: HashMap::new(),
            extra_sprite_block: None,
        }
    }

    /// Create (or fetch) a thunk; `tail` is the code following the trap.
    pub fn thunk(&mut self, hw: &mut Hw, id: u16, tail: &[u8]) -> (u16, u32) {
        if let Some(&o) = self.thunks.get(&id) {
            return (hw.thunk_sel, o);
        }
        let o = self.thunk_next;
        let a = THUNK_BASE + o;
        hw.ram[a as usize] = 0xF1;
        hw.ram[a as usize + 1] = id as u8;
        hw.ram[a as usize + 2] = (id >> 8) as u8;
        hw.ram[a as usize + 3..a as usize + 3 + tail.len()].copy_from_slice(tail);
        self.thunk_next += ((3 + tail.len() as u32) + 7) & !7;
        self.thunks.insert(id, o);
        (hw.thunk_sel, o)
    }

    /// Describe a selector:offset as an NE segment reference (for traces).
    pub fn describe(&self, sel: u16, off: u32) -> String {
        if let Some(i) = self.seg_sels.iter().position(|&s| s == sel || s + 8 == sel) {
            format!("seg{}:{:04x}", i + 1, off)
        } else {
            format!("{:04x}:{:04x}", sel, off)
        }
    }

    // ---------------- file system ----------------
    /// Resolve a DOS path to (read path, write path).
    fn resolve(&self, dos: &[u8]) -> (PathBuf, PathBuf) {
        let mut b: Vec<u8> = dos.iter().map(|c| if *c == b'/' { b'\\' } else { c.to_ascii_uppercase() }).collect();
        if b.len() >= 2 && b[1] == b':' {
            b.drain(..2);
        }
        let mut parts: Vec<String> = Vec::new();
        for p in b.split(|c| *c == b'\\') {
            match p {
                b"" | b"." => {}
                b".." => {
                    parts.pop();
                }
                // DOS: "NAME." is NAME with an empty extension (the game
                // opens its score table as ".\HISCORES.")
                x => parts.push(x.strip_suffix(b".").unwrap_or(x).iter().map(|&c| c as char).collect()),
            }
        }
        if parts.first().map(|s| s.as_str()) == Some("JAZZ") {
            parts.remove(0);
        }
        let name = parts.join("/");
        let found = find_ci(&self.save_dir, &name)
            .or_else(|| self.overlays.iter().find_map(|o| find_ci(o, &name)))
            .or_else(|| find_ci(&self.game_dir, &name));
        (found.unwrap_or_else(|| self.game_dir.join(&name)), self.save_dir.join(&name))
    }

    fn alloc_handle(&mut self, f: OpenFile) -> u16 {
        for (i, slot) in self.files.iter_mut().enumerate().skip(5) {
            if slot.is_none() {
                *slot = Some(f);
                return i as u16;
            }
        }
        self.files.push(Some(f));
        (self.files.len() - 1) as u16
    }

    fn close(&mut self, h: usize) -> bool {
        if let Some(Some(f)) = self.files.get_mut(h) {
            if f.dirty {
                if let Some(p) = f.path.parent() {
                    let _ = std::fs::create_dir_all(p);
                }
                let _ = std::fs::write(&f.path, &f.data);
                dir_cache_clear();
            }
            self.files[h] = None;
            true
        } else {
            false
        }
    }
}

thread_local! {
    /// Directory listings for find_ci (upper-case name -> path), read once:
    /// listing a large folder on every DOS open was slow on Windows (about
    /// 20 ms in a Dropbox folder) and the game, which loads a dozen files
    /// at once, then fell behind real time. Cleared whenever the program
    /// writes, deletes or renames a file.
    static DIRS: std::cell::RefCell<std::collections::HashMap<PathBuf, std::rc::Rc<std::collections::HashMap<String, PathBuf>>>> = Default::default();
}

/// Contents of the game folder's files, kept after the first read (and
/// filled ahead by `preload`): the game folder is never written to, so a
/// level start reads from memory instead of opening a dozen files (on
/// Windows each open can be slow: virus scanning, synced folders)
static FILES: std::sync::Mutex<Option<std::collections::HashMap<PathBuf, std::sync::Arc<Vec<u8>>>>> = std::sync::Mutex::new(None);
static FILES_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Keep the game folder's files in memory, read in the background now
/// (setup: Preload Game Files)
pub fn preload(game_dir: PathBuf) {
    *FILES.lock().unwrap() = Some(Default::default());
    FILES_ON.store(true, std::sync::atomic::Ordering::Relaxed);
    std::thread::spawn(move || {
        let Ok(rd) = std::fs::read_dir(&game_dir) else { return };
        let mut paths: Vec<(u64, PathBuf)> = rd.flatten().filter_map(|e| e.metadata().ok().filter(|m| m.is_file() && m.len() <= 16 << 20).map(|m| (m.len(), e.path()))).collect();
        // small files first (levels, sprites), the large cut scenes last
        paths.sort();
        let t = std::time::Instant::now();
        let mut total = 0usize;
        for (_, p) in paths {
            if FILES.lock().unwrap().as_ref().is_some_and(|f| f.contains_key(&p)) {
                continue;
            }
            if let Ok(d) = std::fs::read(&p) {
                total += d.len();
                if let Some(f) = FILES.lock().unwrap().as_mut() {
                    f.entry(p).or_insert_with(|| std::sync::Arc::new(d));
                }
            }
        }
        crate::dlog::log(&format!("preloaded {:.1} MB of game files in {:.0} ms", total as f64 / 1e6, t.elapsed().as_secs_f64() * 1e3));
    });
}

/// A file's contents (and whether it is a file): from memory for the game
/// folder when preloading is on
fn read_file(path: &Path, game_dir: &Path) -> (std::io::Result<Vec<u8>>, bool) {
    if FILES_ON.load(std::sync::atomic::Ordering::Relaxed) && path.starts_with(game_dir) {
        if let Some(d) = FILES.lock().unwrap().as_ref().and_then(|f| f.get(path).cloned()) {
            return (Ok(d.as_ref().clone()), true);
        }
        let r = std::fs::read(path);
        let is_file = path.is_file();
        if let (Ok(d), true) = (&r, is_file) {
            if let Some(f) = FILES.lock().unwrap().as_mut() {
                f.insert(path.to_path_buf(), std::sync::Arc::new(d.clone()));
            }
        }
        return (r, is_file);
    }
    let r = std::fs::read(path);
    (r, path.is_file())
}

/// Forget the cached directory listings (after a file system change)
pub fn dir_cache_clear() {
    DIRS.with(|d| d.borrow_mut().clear());
}

fn listing(dir: &Path) -> Option<std::rc::Rc<std::collections::HashMap<String, PathBuf>>> {
    if let Some(l) = DIRS.with(|d| d.borrow().get(dir).cloned()) {
        return Some(l);
    }
    let rd = std::fs::read_dir(dir).ok()?;
    let mut m = std::collections::HashMap::new();
    for e in rd.flatten() {
        // the first entry of a name wins, as the uncached scan did
        m.entry(e.file_name().to_string_lossy().to_uppercase()).or_insert_with(|| e.path());
    }
    let l = std::rc::Rc::new(m);
    DIRS.with(|d| d.borrow_mut().insert(dir.to_path_buf(), l.clone()));
    Some(l)
}

fn find_ci(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut cur = dir.to_path_buf();
    for comp in name.split('/') {
        // "." (the game searches ".\SAVE.?" for its save slots)
        if comp.is_empty() || comp == "." {
            continue;
        }
        cur = listing(&cur)?.get(comp)?.clone();
    }
    Some(cur)
}

fn wildcard_match(pat: &str, name: &str) -> bool {
    // DOS 8.3 semantics: split name/ext
    let (pn, pe) = pat.split_once('.').unwrap_or((pat, ""));
    let (nn, ne) = name.split_once('.').unwrap_or((name, ""));
    fn part(p: &str, n: &str) -> bool {
        let pb = p.as_bytes();
        let nb = n.as_bytes();
        let mut i = 0;
        for (k, &c) in pb.iter().enumerate() {
            if c == b'*' {
                return true;
            }
            if c == b'?' {
                i += 1;
                continue;
            }
            if i >= nb.len() || nb[i] != c {
                let _ = k;
                return false;
            }
            i += 1;
        }
        i >= nb.len()
    }
    part(pn, nn) && (part(pe, ne) || (pe.is_empty() && ne.is_empty()) || pat.ends_with(".*"))
}

// ======================================================================
// Setup

/// Common environment (thunks, vectors, BIOS data area). Shared by NE and MZ.
fn setup_env(m: &mut Machine) {
    let hw = &mut m.hw;
    let hle = &mut m.hle;
    let ts = hw.alloc_selectors(1).unwrap();
    hw.set_desc(ts, Descriptor { base: THUNK_BASE, limit: 0xFFFF, code: true, writable: true, big: false, present: true });
    hw.thunk_sel = ts;
    for n in 0..=255u16 {
        let tail: &[u8] = match n {
            0x08 => &[0xCD, 0x1C, 0xF1, ID_INT8_EOI as u8, (ID_INT8_EOI >> 8) as u8, 0xCF],
            _ => &[0xCF],
        };
        let (s, o) = hle.thunk(hw, ID_INT + n, tail);
        hw.pm_vec[n as usize] = (s, o);
        hw.rm_vec[n as usize] = (0xF000, o as u16);
        // real-mode IVT
        crate::cpu::Bus::wr16(hw, n as u32 * 4, o as u16);
        crate::cpu::Bus::wr16(hw, n as u32 * 4 + 2, 0xF000);
    }
    for n in 0..32u16 {
        let (s, o) = hle.thunk(hw, ID_EXC + n, &[0xCB]);
        hw.exc_vec[n as usize] = (s, o);
    }
    let bda = |hw: &mut Hw, o: u32, v: u16| wr16(hw, 0x400 + o, v);
    bda(hw, 0x10, 0x0063);
    bda(hw, 0x13, 640);
    bda(hw, 0x1A, 0x1E);
    bda(hw, 0x1C, 0x1E);
    bda(hw, 0x80, 0x1E);
    bda(hw, 0x82, 0x3E);
    hw.ram[0x449] = 3;
    bda(hw, 0x4A, 80);
    bda(hw, 0x4C, 4096);
    bda(hw, 0x60, 0x0607);
    bda(hw, 0x63, 0x3D4);
    hw.ram[0x484] = 24;
    bda(hw, 0x85, 16);
    // clear the text screen with grey-on-black spaces
    for i in 0..2000u32 {
        wr16(hw, 0xB8000 + i * 2, 0x0720);
    }
}

fn build_env_block() -> Vec<u8> {
    let mut env: Vec<u8> = Vec::new();
    for v in ["PATH=C:\\", "COMSPEC=C:\\COMMAND.COM", "BLASTER=A220 I5 D1 H5 P330 T6", "ULTRASND=240,1,1,11,7"] {
        env.extend_from_slice(v.as_bytes());
        env.push(0);
    }
    env.push(0);
    env.extend_from_slice(&[1, 0]);
    env
}

/// Load and start a real-mode MZ executable (e.g. the original SETUP.EXE).
pub fn setup_mz(m: &mut Machine, exe: &Path, args: &str) -> Result<(), String> {
    let d = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let w = |o: usize| u16::from_le_bytes([d[o], d[o + 1]]) as u32;
    let (last, pages, nrel, hdr) = (w(2), w(4), w(6), w(8));
    let (ss, sp, ip, cs, relo) = (w(0x0E), w(0x10), w(0x14), w(0x16), w(0x18));
    let size = pages * 512 - if last != 0 { 512 - last } else { 0 } - hdr * 16;
    setup_env(m);
    m.cpu.real = true;
    m.hle.cmdline = args.to_string();
    let env_seg: u32 = 0x0800;
    let mut env = build_env_block();
    let name = format!("C:\\JAZZ\\{}", exe.file_name().unwrap().to_string_lossy().to_uppercase());
    env.extend_from_slice(name.as_bytes());
    env.push(0);
    m.hw.write_bytes(env_seg << 4, &env);
    let psp: u32 = 0x0900;
    let load = psp + 0x10;
    let p = (psp << 4) as usize;
    m.hw.ram[p] = 0xCD;
    m.hw.ram[p + 1] = 0x20;
    m.hw.ram[p + 2..p + 4].copy_from_slice(&0x9FFFu16.to_le_bytes());
    m.hw.ram[p + 0x2C..p + 0x2E].copy_from_slice(&(env_seg as u16).to_le_bytes());
    let tail = if args.is_empty() { String::new() } else { format!(" {}", args) };
    m.hw.ram[p + 0x80] = tail.len() as u8;
    m.hw.ram[p + 0x81..p + 0x81 + tail.len()].copy_from_slice(tail.as_bytes());
    m.hw.ram[p + 0x81 + tail.len()] = 0x0D;
    let img = &d[(hdr * 16) as usize..(hdr * 16 + size) as usize];
    m.hw.ram[(load << 4) as usize..(load << 4) as usize + img.len()].copy_from_slice(img);
    for i in 0..nrel {
        let off = w((relo + i * 4) as usize);
        let seg = w((relo + i * 4 + 2) as usize);
        let a = (((load + seg) << 4) + off) as usize;
        let v = u16::from_le_bytes([m.hw.ram[a], m.hw.ram[a + 1]]).wrapping_add(load as u16);
        m.hw.ram[a..a + 2].copy_from_slice(&v.to_le_bytes());
    }
    // conventional memory above the program for DOS allocations
    let top = ((load << 4) + size + 0x10000 + 0xFFF) & !0xFFF;
    m.hle.dosmem = Allocator::new(top, 0x9F000 - top, 16);
    m.hle.psp_seg = psp as u16;
    m.hle.psp_sel = psp as u16;
    m.hle.dta = (psp as u16, 0x80);
    let c = &mut m.cpu;
    c.load_seg(&mut m.hw, CS, (load + cs) as u16).unwrap();
    c.load_seg(&mut m.hw, SS, (load + ss) as u16).unwrap();
    c.load_seg(&mut m.hw, DS, psp as u16).unwrap();
    c.load_seg(&mut m.hw, ES, psp as u16).unwrap();
    c.eip = ip;
    c.r[ESP] = sp;
    c.flags = 0x0202;
    Ok(())
}

pub fn setup(m: &mut Machine, exe: &Path, args: &str) -> Result<(), String> {
    let data = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    if data.len() > 0x40 {
        let ne = u32::from_le_bytes([data[0x3C], data[0x3D], data[0x3E], data[0x3F]]) as usize;
        if ne + 2 > data.len() || &data[ne..ne + 2] != b"NE" {
            return setup_mz(m, exe, args);
        }
    }
    let build = crate::relayout::identify(&data);
    let mut img = crate::ne::NeImage::parse(data)?;
    // JAZZ_RELAYOUT=0: load another build as it is (original code only)
    if let Some(b) = build.filter(|_| std::env::var("JAZZ_RELAYOUT").map_or(true, |v| v != "0")) {
        m.hle.layout = crate::relayout::apply(&mut img, b)?;
    }
    m.hle.build = build;
    let hw = &mut m.hw;
    let hle = &mut m.hle;
    hle.cmdline = args.to_string();

    // thunk code segment
    let ts = hw.alloc_selectors(1).unwrap();
    hw.set_desc(ts, Descriptor { base: THUNK_BASE, limit: 0xFFFF, code: true, writable: true, big: false, present: true });
    hw.thunk_sel = ts;

    // default interrupt vectors
    for n in 0..=255u16 {
        let tail: &[u8] = match n {
            0x08 => &[0xCD, 0x1C, 0xF1, ID_INT8_EOI as u8, (ID_INT8_EOI >> 8) as u8, 0xCF],
            _ => &[0xCF],
        };
        let (s, o) = hle.thunk(hw, ID_INT + n, tail);
        hw.pm_vec[n as usize] = (s, o);
        hw.rm_vec[n as usize] = (0xF000, 0xFF53);
    }
    for n in 0..32u16 {
        let (s, o) = hle.thunk(hw, ID_EXC + n, &[0xCB]);
        hw.exc_vec[n as usize] = (s, o);
    }

    // BIOS data area
    let bda = |hw: &mut Hw, o: u32, v: u16| wr16(hw, 0x400 + o, v);
    bda(hw, 0x10, 0x0063); // equipment: FPU? no; VGA 80x25 color, 1 floppy
    bda(hw, 0x13, 640);
    bda(hw, 0x1A, 0x1E);
    bda(hw, 0x1C, 0x1E);
    bda(hw, 0x80, 0x1E);
    bda(hw, 0x82, 0x3E);
    hw.ram[0x449] = 3;
    bda(hw, 0x4A, 80);
    bda(hw, 0x63, 0x3D4);
    bda(hw, 0x60, 0x0607);
    hw.ram[0x484] = 24;
    bda(hw, 0x85, 16);
    // DOS text screen: grey-on-black spaces (what INT 10h/08 reads back)
    for i in 0..2000u32 {
        wr16(hw, 0xB8000 + i * 2, 0x0720);
    }

    // environment + PSP in conventional memory
    let env_base = hle.dosmem.alloc(0x400).unwrap();
    let mut env: Vec<u8> = Vec::new();
    for v in ["PATH=C:\\", "COMSPEC=C:\\COMMAND.COM", "BLASTER=A220 I5 D1 H5 P330 T6", "ULTRASND=240,1,1,11,7"] {
        env.extend_from_slice(v.as_bytes());
        env.push(0);
    }
    env.push(0);
    env.extend_from_slice(&[1, 0]);
    env.extend_from_slice(b"C:\\JAZZ\\JAZZ.EXE\0");
    hw.ram[env_base as usize..env_base as usize + env.len()].copy_from_slice(&env);
    hle.env_sel = hw.data_sel(env_base, 0x3FF);

    let psp_base = hle.dosmem.alloc(0x100).unwrap();
    hle.psp_seg = (psp_base >> 4) as u16;
    hle.psp_sel = hw.data_sel(psp_base, 0xFF);
    let p = psp_base as usize;
    hw.ram[p] = 0xCD;
    hw.ram[p + 1] = 0x20;
    hw.ram[p + 2..p + 4].copy_from_slice(&0x9FFFu16.to_le_bytes());
    hw.ram[p + 0x2C..p + 0x2E].copy_from_slice(&hle.env_sel.to_le_bytes());
    let tail = if args.is_empty() { String::new() } else { format!(" {}", args) };
    hw.ram[p + 0x80] = tail.len() as u8;
    hw.ram[p + 0x81..p + 0x81 + tail.len()].copy_from_slice(tail.as_bytes());
    hw.ram[p + 0x81 + tail.len()] = 0x0D;
    hle.dta = (hle.psp_sel, 0x80);

    // fixed real-mode segment selectors
    let mut fixed = HashMap::new();
    for (ord, seg) in [(193u16, 0x0040u16), (174, 0xA000), (181, 0xB000), (182, 0xB800), (183, 0x0000)] {
        let s = hw.data_sel((seg as u32) << 4, 0xFFFF);
        hle.seg_cache.insert(seg, s);
        fixed.insert(ord, s);
    }

    // load the image; imports resolve to pre-built thunks
    let mut imp: HashMap<u16, (u16, u16)> = HashMap::new();
    for ord in [91u16, 15, 17, 18, 19, 21, 132, 171, 175, 176, 177, 184, 185] {
        let id = ID_KERNEL + ord;
        let tail = ret_tail(import_argbytes(id));
        let (s, o) = hle.thunk(hw, id, &tail);
        imp.insert(id, (s, o as u16));
    }
    for ord in [5u16, 6, 21] {
        let id = ID_RTM + ord;
        let tail = ret_tail(import_argbytes(id));
        let (s, o) = hle.thunk(hw, id, &tail);
        imp.insert(id, (s, o as u16));
    }
    let mut ext = std::mem::replace(&mut hle.ext, Allocator::new(0, 0, 16));
    let mut missing = Vec::new();
    let loaded = crate::ne::load(hw, &img, &mut ext, |module, what| {
        let ord = match what {
            Ok(o) => o,
            Err(name) => {
                missing.push(format!("{module}.{name}"));
                return (0, 0);
            }
        };
        match (module, ord) {
            ("KERNEL", 114) => (0, 8),
            ("KERNEL", o) if fixed.contains_key(&o) => (0, fixed[&o]),
            (m, o) => {
                let id = if m == "KERNEL" { ID_KERNEL + o } else { ID_RTM + o };
                *imp.get(&id).unwrap_or_else(|| {
                    missing.push(format!("{m}.{o}"));
                    &(0, 0)
                })
            }
        }
    });
    hle.ext = ext;
    let loaded = loaded?;
    if !missing.is_empty() {
        return Err(format!("unresolved imports: {:?}", missing));
    }
    hle.seg_sels = loaded.seg_sels.clone();
    hle.seg_bases = loaded.seg_bases.clone();

    // initial CPU state
    let cpu = &mut m.cpu;
    let cs = loaded.seg_sels[img.cs_ip.0 as usize - 1];
    let ss = loaded.seg_sels[img.ss_sp.0 as usize - 1];
    let ds = loaded.seg_sels[img.autodata as usize - 1];
    cpu.load_seg(hw, CS, cs).unwrap();
    cpu.load_seg(hw, SS, ss).unwrap();
    cpu.load_seg(hw, DS, ds).unwrap();
    cpu.load_seg(hw, ES, hle.psp_sel).unwrap();
    cpu.eip = img.cs_ip.1 as u32;
    cpu.r[ESP] = if img.ss_sp.1 == 0 { 0xFFFE } else { img.ss_sp.1 as u32 };
    cpu.flags = 0x0202;
    Ok(())
}

fn ret_tail(argbytes: u16) -> Vec<u8> {
    if argbytes == 0 { vec![0xCB] } else { vec![0xCA, argbytes as u8, (argbytes >> 8) as u8] }
}

/// Bytes of pascal-convention arguments popped by each imported function.
fn import_argbytes(id: u16) -> u16 {
    match id {
        x if x == ID_KERNEL + 91 => 0,  // InitTask
        x if x == ID_KERNEL + 15 => 6,  // GlobalAlloc(flags, dwBytes)
        x if x == ID_KERNEL + 17 => 2,  // GlobalFree
        x if x == ID_KERNEL + 18 => 2,  // GlobalLock
        x if x == ID_KERNEL + 19 => 2,  // GlobalUnlock
        x if x == ID_KERNEL + 21 => 2,  // GlobalHandle
        x if x == ID_KERNEL + 132 => 0, // GetWinFlags
        x if x == ID_KERNEL + 171 => 2, // AllocDStoCSAlias
        x if x == ID_KERNEL + 175 => 2, // AllocSelector
        x if x == ID_KERNEL + 176 => 2, // FreeSelector
        x if x == ID_KERNEL + 177 => 4, // PrestoChangoSelector
        x if x == ID_KERNEL + 184 => 4, // GlobalDOSAlloc
        x if x == ID_KERNEL + 185 => 2, // GlobalDOSFree
        x if x == ID_RTM + 5 => 14,     // MemAllocateBlock
        x if x == ID_RTM + 6 => 2,      // MemFreeBlock
        x if x == ID_RTM + 21 => 4,     // MemQueryFreeMem
        _ => 0,
    }
}

// ======================================================================
// Dispatch

pub fn dispatch(m: &mut Machine, id: u16) -> Result<(), String> {
    crate::dlog::service(id, m.cpu.ax());
    if m.hle.trace_calls {
        eprintln!("HLE {:04x} AX={:04x} BX={:04x} CX={:04x} DX={:04x} from {}", id, m.cpu.ax(), m.cpu.bx(), m.cpu.cx(), m.cpu.dx(), {
            let ip = m.cpu.stack16(&mut m.hw, 0);
            let cs = m.cpu.stack16(&mut m.hw, 2);
            m.hle.describe(cs, ip as u32)
        });
    }
    match id {
        x if x >= ID_PORT || x == ID_PORT_RET => match m.trap {
            Some(t) => t(m, x),
            None => Err(format!("replacement trap {x:04x} without a handler")),
        },
        x if x >= ID_KERNEL && x < ID_KERNEL + 0x1000 => kernel(m, x - ID_KERNEL),
        x if x >= ID_RTM && x < ID_RTM + 0x1000 => rtm(m, x - ID_RTM),
        x if x >= ID_INT && x < ID_INT + 0x100 => int_default(m, (x - ID_INT) as u8),
        x if x >= ID_EXC && x < ID_EXC + 0x20 => Err(format!("unhandled CPU exception {} \n{}", x - ID_EXC, crate::debug::dump_regs(&m.cpu))),
        ID_INT8_EOI => {
            m.hw.pic.eoi(0);
            Ok(())
        }
        _ => Err(format!("unknown HLE id {id:#x}")),
    }
}

fn arg16(m: &mut Machine, n: u32) -> u16 {
    m.cpu.stack16(&mut m.hw, 4 + 2 * n)
}

fn kernel(m: &mut Machine, ord: u16) -> Result<(), String> {
    match ord {
        91 => {
            // InitTask
            m.cpu.set_ax(1);
            m.cpu.set_bx(0x81);
            m.cpu.set_cx(0x2000);
            m.cpu.set_dx(1);
            m.cpu.set_si(0);
            let ds = m.cpu.sreg[DS];
            m.cpu.set_di(ds);
            let psp = m.hle.psp_sel;
            m.cpu.load_seg(&mut m.hw, ES, psp).unwrap();
        }
        15 => {
            // GlobalAlloc(flags, dwBytes)
            let size = arg16(m, 0) as u32 | (arg16(m, 1) as u32) << 16;
            let flags = arg16(m, 2);
            let h = global_alloc(m, size, flags & 0x40 != 0);
            m.cpu.set_ax(h);
        }
        17 => {
            let h = arg16(m, 0);
            global_free(m, h);
            m.cpu.set_ax(0);
        }
        18 => {
            let h = arg16(m, 0);
            m.cpu.set_ax(0);
            m.cpu.set_dx(h);
        }
        19 => m.cpu.set_ax(0),
        21 => {
            let s = arg16(m, 0);
            m.cpu.set_ax(s);
            m.cpu.set_dx(s);
        }
        132 => {
            // GetWinFlags: WF_PMODE | WF_CPU486 | WF_STANDARD; bit 31 is
            // set by RTM under DOS (not Windows): the game prints "Running
            // under DOS protected mode" for it, and builds without the
            // exe-stamp check (CD) show the Windows warning without it
            m.cpu.set_ax(0x0001 | 0x0008 | 0x0010);
            m.cpu.set_dx(0x8000);
        }
        171 => {
            let s = arg16(m, 0);
            let mut d = m.hw.desc(s).unwrap_or_default();
            d.code = true;
            let n = m.hw.alloc_selectors(1).unwrap();
            m.hw.set_desc(n, d);
            m.cpu.set_ax(n);
        }
        175 => {
            let s = arg16(m, 0);
            let n = m.hw.alloc_selectors(1).unwrap();
            if s != 0 {
                if let Some(d) = m.hw.desc(s) {
                    m.hw.set_desc(n, d);
                }
            }
            m.cpu.set_ax(n);
        }
        176 => {
            let s = arg16(m, 0);
            m.hw.free_selector(s);
            m.cpu.set_ax(0);
        }
        177 => {
            let dst = arg16(m, 0);
            let src = arg16(m, 1);
            if let Some(mut d) = m.hw.desc(src) {
                d.code = !d.code;
                m.hw.set_desc(dst, d);
            }
            m.cpu.set_ax(dst);
        }
        184 => {
            let size = arg16(m, 0) as u32 | (arg16(m, 1) as u32) << 16;
            match dos_alloc(m, size) {
                Some((seg, sel)) => {
                    m.cpu.set_ax(sel);
                    m.cpu.set_dx(seg);
                }
                None => {
                    m.cpu.set_ax(0);
                    m.cpu.set_dx(0);
                }
            }
        }
        185 => {
            let s = arg16(m, 0);
            dos_free(m, s);
            m.cpu.set_ax(0);
        }
        _ => return Err(format!("unimplemented KERNEL.{ord}")),
    }
    Ok(())
}

fn rtm(m: &mut Machine, ord: u16) -> Result<(), String> {
    match ord {
        5 => {
            // MemAllocateBlock(size:longint, attr:word, eventproc:pointer, var sel:word)
            let pv_off = arg16(m, 0);
            let pv_seg = arg16(m, 1);
            let size = arg16(m, 5) as u32 | (arg16(m, 6) as u32) << 16;
            let h = global_alloc(m, size, false);
            if h == 0 {
                m.cpu.set_ax(8);
            } else {
                let a = m.hw.lin(pv_seg, pv_off as u32);
                wr16(&mut m.hw, a, h);
                m.cpu.set_ax(0);
            }
        }
        6 => {
            let s = arg16(m, 0);
            global_free(m, s);
            m.cpu.set_ax(0);
        }
        21 => {
            let f = m.hle.ext.total_free();
            m.cpu.set_ax(f as u16);
            m.cpu.set_dx((f >> 16) as u16);
        }
        _ => return Err(format!("unimplemented RTM.{ord}")),
    }
    Ok(())
}

fn global_alloc(m: &mut Machine, size: u32, zero: bool) -> u16 {
    let size = size.max(1);
    let Some(base) = m.hle.ext.alloc(size) else { return 0 };
    let n = ((size + 0xFFFF) >> 16).max(1) as usize;
    let Some(sel) = m.hw.alloc_selectors(n) else {
        m.hle.ext.free(base);
        return 0;
    };
    for i in 0..n {
        let rem = size - (i as u32) * 0x10000;
        let lim = if i == 0 { size - 1 } else { rem.min(0x10000) - 1 };
        m.hw.set_desc(sel + (i as u16) * 8, Descriptor { base: base + (i as u32) * 0x10000, limit: lim, code: false, writable: true, big: false, present: true });
    }
    if zero || true {
        // memory from our allocator is not guaranteed zero after reuse; RTM returns zeroed? keep deterministic
        m.hw.ram[base as usize..(base + size) as usize].fill(0);
        m.hw.dirty(base, size);
    }
    m.hle.globals.insert(sel, (base, size, n as u16));
    sel
}

fn global_free(m: &mut Machine, h: u16) {
    if let Some((base, _size, n)) = m.hle.globals.remove(&h) {
        m.hle.ext.free(base);
        for i in 0..n {
            m.hw.free_selector(h + i * 8);
        }
    }
}

fn dos_alloc(m: &mut Machine, size: u32) -> Option<(u16, u16)> {
    let base = m.hle.dosmem.alloc(size.max(16))?;
    let n = ((size + 0xFFFF) >> 16).max(1) as usize;
    let sel = m.hw.alloc_selectors(n)?;
    for i in 0..n {
        m.hw.set_desc(sel + (i as u16) * 8, Descriptor { base: base + (i as u32) * 0x10000, limit: 0xFFFF, code: false, writable: true, big: false, present: true });
    }
    m.hle.dos_blocks.insert(sel, (base, n as u16));
    Some(((base >> 4) as u16, sel))
}

fn dos_free(m: &mut Machine, sel: u16) -> bool {
    if let Some((base, n)) = m.hle.dos_blocks.remove(&sel) {
        m.hle.dosmem.free(base);
        for i in 0..n {
            m.hw.free_selector(sel + i * 8);
        }
        true
    } else {
        false
    }
}

// ----------------------------------------------------------------------
// Interrupt frame helpers: the thunk ends in IRET, so results in flags
// are written into the stacked FLAGS image.

fn set_iret_flag(m: &mut Machine, f: u32, on: bool) {
    let a = m.cpu.lin(SS, (m.cpu.r[ESP] & 0xFFFF).wrapping_add(4));
    let mut v = rd16(&mut m.hw, a) as u32;
    if on { v |= f } else { v &= !f }
    wr16(&mut m.hw, a, v as u16);
    m.cpu.setf(f, on);
}
fn set_cf(m: &mut Machine, on: bool) {
    set_iret_flag(m, CF, on)
}

fn int_default(m: &mut Machine, n: u8) -> Result<(), String> {
    match n {
        0x21 => dos(m),
        0x31 => dpmi(m),
        0x10 => video(m),
        0x16 => kbd_bios(m),
        0x09 => {
            irq1_bios(m);
            Ok(())
        }
        0x08 => {
            let t = rd32(&mut m.hw, 0x46C).wrapping_add(1);
            wr32(&mut m.hw, 0x46C, t);
            Ok(())
        }
        0x0A..=0x0F => {
            m.hw.pic.eoi(n - 8);
            Ok(())
        }
        0x70..=0x77 => {
            m.hw.pic.eoi(n - 0x70 + 8);
            Ok(())
        }
        0x1C | 0x1B | 0x23 | 0x24 | 0x28 => Ok(()),
        0x2F => {
            match m.cpu.ax() {
                0x1600 => m.cpu.set_al(0),
                0x1680 => {
                    m.hle.idle = true;
                    m.cpu.set_al(0);
                }
                0x1687 => m.cpu.set_ax(0), // DPMI present (we are the host)
                _ => {}
            }
            Ok(())
        }
        0x33 => {
            // no mouse
            if m.cpu.ax() == 0 {
                m.cpu.set_ax(0);
                m.cpu.set_bx(0);
            }
            Ok(())
        }
        0x1A => {
            match m.cpu.ah() {
                0x00 => {
                    let t = rd32(&mut m.hw, 0x46C);
                    m.cpu.set_cx((t >> 16) as u16);
                    m.cpu.set_dx(t as u16);
                    m.cpu.set_al(0);
                }
                _ => set_cf(m, true),
            }
            Ok(())
        }
        0x15 => {
            set_cf(m, true);
            m.cpu.set_ah(0x86);
            Ok(())
        }
        0x11 => {
            let v = rd16(&mut m.hw, 0x410);
            m.cpu.set_ax(v);
            Ok(())
        }
        0x12 => {
            m.cpu.set_ax(640);
            Ok(())
        }
        _ => {
            let k = format!("int {:02x} ax={:04x}", n, m.cpu.ax());
            *m.hle.unhandled.entry(k).or_default() += 1;
            Ok(())
        }
    }
}

// ----------------------------------------------------------------------
// BIOS keyboard

const SC_ASCII: [u8; 0x3A] = [
    0, 27, b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'0', b'-', b'=', 8, 9, b'q', b'w', b'e', b'r',
    b't', b'y', b'u', b'i', b'o', b'p', b'[', b']', 13, 0, b'a', b's', b'd', b'f', b'g', b'h', b'j', b'k', b'l',
    b';', b'\'', b'`', 0, b'\\', b'z', b'x', b'c', b'v', b'b', b'n', b'm', b',', b'.', b'/', 0, b'*', 0, b' ',
];
const SC_SHIFT: [u8; 0x3A] = [
    0, 27, b'!', b'@', b'#', b'$', b'%', b'^', b'&', b'*', b'(', b')', b'_', b'+', 8, 0, b'Q', b'W', b'E', b'R',
    b'T', b'Y', b'U', b'I', b'O', b'P', b'{', b'}', 13, 0, b'A', b'S', b'D', b'F', b'G', b'H', b'J', b'K', b'L',
    b':', b'"', b'~', 0, b'|', b'Z', b'X', b'C', b'V', b'B', b'N', b'M', b'<', b'>', b'?', 0, b'*', 0, b' ',
];

fn irq1_bios(m: &mut Machine) {
    let now = m.hw.time_at(m.cpu.icount);
    let sc = m.hw.kbd.read_data(now);
    let hw = &mut m.hw;
    let mut fl = hw.ram[0x417];
    let make = sc & 0x80 == 0;
    let code = sc & 0x7F;
    match code {
        0x2A => fl = if make { fl | 2 } else { fl & !2 },
        0x36 => fl = if make { fl | 1 } else { fl & !1 },
        0x1D => fl = if make { fl | 4 } else { fl & !4 },
        0x38 => fl = if make { fl | 8 } else { fl & !8 },
        _ => {
            if make && sc != 0xE0 {
                let shift = fl & 3 != 0;
                let ascii = if (code as usize) < SC_ASCII.len() {
                    if shift { SC_SHIFT[code as usize] } else { SC_ASCII[code as usize] }
                } else {
                    0
                };
                let tail = rd16(hw, 0x41C);
                let head = rd16(hw, 0x41A);
                let mut nt = tail + 2;
                if nt >= 0x3E {
                    nt = 0x1E;
                }
                if nt != head {
                    wr16(hw, 0x400 + tail as u32, (code as u16) << 8 | ascii as u16);
                    wr16(hw, 0x41C, nt);
                }
            }
        }
    }
    hw.ram[0x417] = fl;
    hw.dirty(0x417, 1);
    hw.pic.eoi(1);
}

fn kbd_bios(m: &mut Machine) -> Result<(), String> {
    let head = rd16(&mut m.hw, 0x41A);
    let tail = rd16(&mut m.hw, 0x41C);
    match m.cpu.ah() {
        0x00 | 0x10 => {
            if head == tail {
                // wait: re-execute this thunk after letting time pass
                m.cpu.eip -= 3;
                m.cpu.setf(IF, true);
                m.hle.idle = true;
            } else {
                let k = rd16(&mut m.hw, 0x400 + head as u32);
                let mut nh = head + 2;
                if nh >= 0x3E {
                    nh = 0x1E;
                }
                wr16(&mut m.hw, 0x41A, nh);
                m.cpu.set_ax(k);
            }
        }
        0x01 | 0x11 => {
            if head == tail {
                set_iret_flag(m, ZF, true);
                m.hle.idle = true;
            } else {
                let k = rd16(&mut m.hw, 0x400 + head as u32);
                m.cpu.set_ax(k);
                set_iret_flag(m, ZF, false);
            }
        }
        0x02 | 0x12 => {
            let f = m.hw.ram[0x417];
            m.cpu.set_al(f);
        }
        _ => {}
    }
    Ok(())
}

// ----------------------------------------------------------------------
// Video BIOS

fn video(m: &mut Machine) -> Result<(), String> {
    let ah = m.cpu.ah();
    match ah {
        0x00 => {
            let mode = m.cpu.al();
            let now = m.hw.now;
            m.hw.vga.set_mode(mode, now);
            m.hle.video_mode = mode & 0x7F;
            m.hw.ram[0x449] = mode & 0x7F;
            m.hw.dirty(0x449, 2);
            if mode & 0x7F == 0x13 {
                m.hw.ram[0x44A] = 40;
            } else {
                m.hw.ram[0x44A] = 80;
            }
            if m.hle.log {
                eprintln!("[video] set mode {:02x}", mode);
            }
        }
        0x0F => {
            let mode = m.hle.video_mode;
            m.cpu.set_al(mode);
            m.cpu.set_ah(if mode == 0x13 { 40 } else { 80 });
            m.cpu.set8(7, 0);
        }
        0x01 => {
            let (ch, cl) = (m.cpu.get8(5), m.cpu.cl());
            m.hw.vga.crtc[0x0A] = ch;
            m.hw.vga.crtc[0x0B] = cl;
            wr16(&mut m.hw, 0x460, (ch as u16) << 8 | cl as u16);
        }
        0x02 => {
            let (row, col) = (m.cpu.get8(6), m.cpu.dl());
            set_cursor(m, row, col);
        }
        0x03 => {
            let v = rd16(&mut m.hw, 0x460);
            m.cpu.set_cx(v);
            let pos = rd16(&mut m.hw, 0x450);
            m.cpu.set_dx(pos.rotate_left(8));
        }
        0x05 => {}
        0x06 | 0x07 => {
            let lines = m.cpu.al() as i32;
            let attr = m.cpu.get8(7);
            let (t, l, b, r) = (m.cpu.get8(5) as i32, m.cpu.cl() as i32, m.cpu.get8(6) as i32, m.cpu.dl() as i32);
            text_scroll(m, ah == 0x06, lines, attr, t, l, b.min(24), r.min(79));
        }
        0x08 => {
            let (row, col) = cursor(m);
            let a = 0xB8000 + (row as u32 * 80 + col as u32) * 2;
            let v = rd16(&mut m.hw, a);
            m.cpu.set_ax(v);
        }
        0x09 | 0x0A => {
            let (row, col) = cursor(m);
            let n = m.cpu.cx() as u32;
            let ch = m.cpu.al();
            let attr = m.cpu.bl();
            for i in 0..n {
                let pos = row as u32 * 80 + col as u32 + i;
                if pos >= 2000 {
                    break;
                }
                wr8(&mut m.hw, 0xB8000 + pos * 2, ch);
                if ah == 0x09 {
                    wr8(&mut m.hw, 0xB8000 + pos * 2 + 1, attr);
                }
            }
        }
        0x0E => {
            let c = m.cpu.al();
            m.hle.console.push(c);
            if m.hle.log {
                eprint!("{}", c as char);
            }
            teletype(m, c);
        }
        0x13 => {
            // write string ES:BP, CX chars at DH,DL, BL attr (AL bit0: move cursor)
            let n = m.cpu.cx() as u32;
            let a = m.cpu.lin(ES, m.cpu.bp() as u32);
            let (mut row, mut col) = (m.cpu.get8(6), m.cpu.dl());
            let attr = m.cpu.bl();
            let mode = m.cpu.al();
            for i in 0..n {
                let ch = rd8(&mut m.hw, a + if mode & 2 != 0 { i * 2 } else { i });
                let at = if mode & 2 != 0 { rd8(&mut m.hw, a + i * 2 + 1) } else { attr };
                let pos = row as u32 * 80 + col as u32;
                if pos < 2000 {
                    wr8(&mut m.hw, 0xB8000 + pos * 2, ch);
                    wr8(&mut m.hw, 0xB8000 + pos * 2 + 1, at);
                }
                col += 1;
                if col >= 80 {
                    col = 0;
                    row += 1;
                }
            }
            if mode & 1 != 0 {
                set_cursor(m, row, col);
            }
        }
        0x10 => {
            let al = m.cpu.al();
            match al {
                0x10 => {
                    let i = m.cpu.bx() as usize & 0xFF;
                    m.hw.vga.dac[i] = [m.cpu.get8(6) & 63, m.cpu.get8(5) & 63, m.cpu.cl() & 63];
                }
                0x12 => {
                    let start = m.cpu.bx() as usize;
                    let cnt = m.cpu.cx() as usize;
                    let a = m.cpu.lin(ES, m.cpu.dx() as u32);
                    for i in 0..cnt {
                        let e = [rd8(&mut m.hw, a + 3 * i as u32), rd8(&mut m.hw, a + 3 * i as u32 + 1), rd8(&mut m.hw, a + 3 * i as u32 + 2)];
                        m.hw.vga.dac[(start + i) & 0xFF] = [e[0] & 63, e[1] & 63, e[2] & 63];
                    }
                }
                0x15 => {
                    let i = m.cpu.bl() as usize;
                    let e = m.hw.vga.dac[i];
                    m.cpu.set8(6, e[0]);
                    m.cpu.set8(5, e[1]);
                    m.cpu.set8(1, e[2]);
                }
                0x17 => {
                    let start = m.cpu.bx() as usize;
                    let cnt = m.cpu.cx() as usize;
                    let a = m.cpu.lin(ES, m.cpu.dx() as u32);
                    for i in 0..cnt {
                        let e = m.hw.vga.dac[(start + i) & 0xFF];
                        for k in 0..3 {
                            wr8(&mut m.hw, a + 3 * i as u32 + k as u32, e[k]);
                        }
                    }
                }
                _ => {}
            }
        }
        0x11 => {
            if m.cpu.al() == 0x30 {
                m.cpu.set_cx(16);
                m.cpu.set8(2, 24);
            }
        }
        0x12 => {
            if m.cpu.bl() == 0x10 {
                m.cpu.set_bx(0x0003);
                m.cpu.set_cx(0x0009);
            }
        }
        0x1A => {
            if m.cpu.al() == 0 {
                m.cpu.set_al(0x1A);
                m.cpu.set_bx(0x0008);
            }
        }
        0x4F => {
            m.cpu.set_ax(0x0100); // VESA not supported
        }
        _ => {
            *m.hle.unhandled.entry(format!("int 10 ah={:02x}", ah)).or_default() += 1;
        }
    }
    Ok(())
}

fn cursor(m: &mut Machine) -> (u8, u8) {
    let v = rd16(&mut m.hw, 0x450);
    ((v >> 8) as u8, v as u8)
}

fn set_cursor(m: &mut Machine, row: u8, col: u8) {
    wr16(&mut m.hw, 0x450, (row as u16) << 8 | col as u16);
    let pos = row as u16 * 80 + col as u16;
    m.hw.vga.crtc[0x0E] = (pos >> 8) as u8;
    m.hw.vga.crtc[0x0F] = pos as u8;
}

fn text_scroll(m: &mut Machine, up: bool, lines: i32, attr: u8, t: i32, l: i32, b: i32, r: i32) {
    if t > b || l > r {
        return;
    }
    let h = b - t + 1;
    let n = if lines == 0 || lines > h { h } else { lines };
    let cell = |row: i32, col: i32| 0xB8000 + ((row * 80 + col) * 2) as u32;
    let rows: Vec<i32> = if up { (t..=b).collect() } else { (t..=b).rev().collect() };
    for &row in &rows {
        let src = if up { row + n } else { row - n };
        for col in l..=r {
            let v = if (up && src <= b) || (!up && src >= t) { rd16(&mut m.hw, cell(src, col)) } else { (attr as u16) << 8 | 0x20 };
            wr16(&mut m.hw, cell(row, col), v);
        }
    }
}

fn teletype(m: &mut Machine, c: u8) {
    let (mut row, mut col) = cursor(m);
    match c {
        b'\r' => col = 0,
        b'\n' => row += 1,
        8 => col = col.saturating_sub(1),
        7 => {}
        _ => {
            wr8(&mut m.hw, 0xB8000 + (row as u32 * 80 + col as u32) * 2, c);
            col += 1;
            if col >= 80 {
                col = 0;
                row += 1;
            }
        }
    }
    if row > 24 {
        text_scroll(m, true, 1, 0x07, 0, 0, 24, 79);
        row = 24;
    }
    set_cursor(m, row, col);
}

// ----------------------------------------------------------------------
// DOS

fn ds_dx(m: &Machine) -> u32 {
    m.cpu.lin(DS, m.cpu.dx() as u32)
}

fn dos(m: &mut Machine) -> Result<(), String> {
    let ah = m.cpu.ah();
    let mut cf = false;
    match ah {
        0x02 => {
            let c = m.cpu.dl();
            m.hle.console.push(c);
            if m.hle.log {
                eprint!("{}", c as char);
            }
        }
        0x06 => {
            if m.cpu.dl() != 0xFF {
                let c = m.cpu.dl();
                m.hle.console.push(c);
            } else {
                // direct console input: none available
                let head = rd16(&mut m.hw, 0x41A);
                let tail = rd16(&mut m.hw, 0x41C);
                if head == tail {
                    set_iret_flag(m, ZF, true);
                    m.cpu.set_al(0);
                    m.hle.idle = true;
                } else {
                    let k = rd16(&mut m.hw, 0x400 + head as u32);
                    let mut nh = head + 2;
                    if nh >= 0x3E {
                        nh = 0x1E;
                    }
                    wr16(&mut m.hw, 0x41A, nh);
                    m.cpu.set_al(k as u8);
                    set_iret_flag(m, ZF, false);
                }
            }
        }
        0x07 | 0x08 | 0x01 if m.hle.pending_scan.is_some() => {
            let sc = m.hle.pending_scan.take().unwrap();
            m.cpu.set_al(sc);
        }
        0x07 | 0x08 | 0x01 => {
            let head = rd16(&mut m.hw, 0x41A);
            let tail = rd16(&mut m.hw, 0x41C);
            if head == tail {
                m.cpu.eip -= 3;
                m.cpu.setf(IF, true);
                m.hle.idle = true;
                return Ok(());
            }
            let k = rd16(&mut m.hw, 0x400 + head as u32);
            let mut nh = head + 2;
            if nh >= 0x3E {
                nh = 0x1E;
            }
            wr16(&mut m.hw, 0x41A, nh);
            if k as u8 == 0 || k as u8 == 0xE0 {
                m.hle.pending_scan = Some((k >> 8) as u8);
                m.cpu.set_al(0);
            } else {
                m.cpu.set_al(k as u8);
            }
        }
        0x0B => {
            let head = rd16(&mut m.hw, 0x41A);
            let tail = rd16(&mut m.hw, 0x41C);
            m.cpu.set_al(if head == tail { 0 } else { 0xFF });
        }
        0x0C => {
            // flush buffer then call function in AL
            let t = rd16(&mut m.hw, 0x41C);
            wr16(&mut m.hw, 0x41A, t);
            let al = m.cpu.al();
            if matches!(al, 1 | 6 | 7 | 8 | 0x0A) {
                m.cpu.set_ah(al);
                return dos(m);
            }
        }
        0x09 => {
            let mut a = ds_dx(m);
            loop {
                let c = rd8(&mut m.hw, a);
                if c == b'$' {
                    break;
                }
                m.hle.console.push(c);
                if m.hle.log {
                    eprint!("{}", c as char);
                }
                a += 1;
            }
        }
        0x0E => m.cpu.set_al(3),
        0x19 => m.cpu.set_al(2), // C:
        0x1A => {
            m.hle.dta = (m.cpu.sreg[DS], m.cpu.dx() as u32);
        }
        0x2F => {
            let (s, o) = m.hle.dta;
            m.cpu.load_seg(&mut m.hw, ES, s).unwrap();
            m.cpu.set_bx(o as u16);
        }
        0x25 => {
            let n = m.cpu.al() as usize;
            if m.cpu.real {
                let (o, sg) = (m.cpu.dx(), m.cpu.sreg[DS]);
                wr16(&mut m.hw, n as u32 * 4, o);
                wr16(&mut m.hw, n as u32 * 4 + 2, sg);
            } else {
                m.hw.pm_vec[n] = (m.cpu.sreg[DS], m.cpu.dx() as u32);
            }
        }
        0x35 => {
            let n = m.cpu.al() as u32;
            let (s, o) = if m.cpu.real {
                (rd16(&mut m.hw, n * 4 + 2), rd16(&mut m.hw, n * 4) as u32)
            } else {
                m.hw.pm_vec[n as usize]
            };
            m.cpu.load_seg(&mut m.hw, ES, s).unwrap();
            m.cpu.set_bx(o as u16);
        }
        0x2A => {
            let (y, mo, d, wd, ..) = civil(m.hle.start_unix + m.hw.now / 1_000_000_000);
            m.cpu.set_cx(y as u16);
            m.cpu.set8(6, mo as u8);
            m.cpu.set8(2, d as u8);
            m.cpu.set_al(wd as u8);
        }
        0x2C => {
            let t = m.hle.start_unix * 1000 + m.hw.now / 1_000_000;
            let (_, _, _, _, h, mi, s) = civil(t / 1000);
            m.cpu.set8(5, h as u8);
            m.cpu.set8(1, mi as u8);
            m.cpu.set8(6, s as u8);
            m.cpu.set8(2, ((t % 1000) / 10) as u8);
        }
        0x30 => {
            m.cpu.set_ax(0x0005);
            m.cpu.set_bx(0);
            m.cpu.set_cx(0);
        }
        0x33 => {
            m.cpu.set8(2, 0);
        }
        0x36 => {
            // disk free: plenty
            m.cpu.set_ax(64);
            m.cpu.set_bx(0x7FFF);
            m.cpu.set_cx(512);
            m.cpu.set_dx(0xFFFF);
        }
        0x3B => {}
        0x3C | 0x5B => {
            let name = m.hw.read_cstr(ds_dx(m));
            let (_, wp) = m.hle.resolve(&name);
            if m.hle.log {
                eprintln!("[dos] create {}", String::from_utf8_lossy(&name));
            }
            let h = m.hle.alloc_handle(OpenFile { path: wp, data: Vec::new(), pos: 0, dirty: true, writable: true });
            m.cpu.set_ax(h);
        }
        0x3D => {
            let name = m.hw.read_cstr(ds_dx(m));
            let mode = m.cpu.al() & 3;
            let (rp, wp) = m.hle.resolve(&name);
            if std::env::var_os("JAZZ_LOG_OPEN").is_some() {
                eprintln!("[open] {}", String::from_utf8_lossy(&name));
            }
            if let Ok(spec) = std::env::var("JAZZ_SNAP_ON_OPEN") {
                // NAME:file  -> dump DGROUP when NAME is opened
                if let Some((n, f)) = spec.split_once(':') {
                    if String::from_utf8_lossy(&name).eq_ignore_ascii_case(n) {
                        let base = m.hle.seg_bases[10] as usize;
                        let _ = std::fs::write(f, &m.hw.ram[base..base + 0x10000]);
                    }
                }
            }
            {
                let up: String = name.iter().map(|&c| (c as char).to_ascii_uppercase()).collect();
                let base = up.rsplit(['\\', '/']).next().unwrap_or("").to_string();
                if let Some(rest) = base.strip_prefix("LEVEL") {
                    if let Some((l, w)) = rest.split_once('.') {
                        if let (Ok(l), Ok(w)) = (l.parse::<i64>(), w.parse::<i64>()) {
                            m.hle.level_loaded = Some((w, l));
                        }
                    }
                }
            }
            let own = name.rsplit(|&c| c == b'\\' || c == b'/').next().map(|b| String::from_utf8_lossy(b).to_ascii_uppercase()).and_then(|b| m.hle.vfiles.get(&b).cloned());
            let (rd, is_file) = match own {
                Some(d) => (Ok(d), true),
                None => read_file(&rp, &m.hle.game_dir),
            };
            if crate::dlog::ON.load(std::sync::atomic::Ordering::Relaxed) {
                crate::dlog::log(&format!("DOS open {} mode {mode} -> {} ({})", String::from_utf8_lossy(&name), rp.display(), match &rd { Ok(d) => format!("{} bytes, file {}", d.len(), is_file), Err(e) => e.to_string() }));
            }
            match rd {
                Ok(data) if is_file => {
                    if m.hle.log {
                        eprintln!("[dos] open {} ({} bytes) t={:.2}s", String::from_utf8_lossy(&name), data.len(), m.hw.now as f64 / 1e9);
                    }
                    let h = m.hle.alloc_handle(OpenFile { path: wp, data, pos: 0, dirty: false, writable: mode != 0 });
                    m.cpu.set_ax(h);
                }
                _ => {
                    if m.hle.log {
                        eprintln!("[dos] open {} FAILED", String::from_utf8_lossy(&name));
                    }
                    cf = true;
                    m.cpu.set_ax(2);
                }
            }
        }
        0x3E => {
            let h = m.cpu.bx() as usize;
            if h >= 5 && !m.hle.close(h) {
                cf = true;
                m.cpu.set_ax(6);
            }
        }
        0x3F => {
            let h = m.cpu.bx() as usize;
            let n = m.cpu.cx() as usize;
            let a = ds_dx(m);
            if h == 0 {
                m.cpu.set_ax(0);
            } else if let Some(Some(f)) = m.hle.files.get_mut(h) {
                let avail = f.data.len().saturating_sub(f.pos).min(n);
                let chunk = f.data[f.pos..f.pos + avail].to_vec();
                f.pos += avail;
                m.hw.write_bytes(a, &chunk);
                m.cpu.set_ax(avail as u16);
            } else {
                cf = true;
                m.cpu.set_ax(6);
            }
        }
        0x40 => {
            let h = m.cpu.bx() as usize;
            let n = m.cpu.cx() as usize;
            let a = ds_dx(m);
            let bytes = m.hw.read_bytes(a, n);
            if h == 1 || h == 2 {
                m.hle.console.extend_from_slice(&bytes);
                if m.hle.log {
                    eprint!("{}", String::from_utf8_lossy(&bytes));
                }
                m.cpu.set_ax(n as u16);
            } else if let Some(Some(f)) = m.hle.files.get_mut(h) {
                if n == 0 {
                    f.data.truncate(f.pos);
                } else {
                    if f.data.len() < f.pos + n {
                        f.data.resize(f.pos + n, 0);
                    }
                    f.data[f.pos..f.pos + n].copy_from_slice(&bytes);
                    f.pos += n;
                }
                f.dirty = true;
                m.cpu.set_ax(n as u16);
            } else {
                cf = true;
                m.cpu.set_ax(6);
            }
        }
        0x41 => {
            let name = m.hw.read_cstr(ds_dx(m));
            let (_, wp) = m.hle.resolve(&name);
            let _ = std::fs::remove_file(wp);
            dir_cache_clear();
        }
        0x42 => {
            let h = m.cpu.bx() as usize;
            let off = ((m.cpu.cx() as u32) << 16 | m.cpu.dx() as u32) as i32 as i64;
            let whence = m.cpu.al();
            if let Some(Some(f)) = m.hle.files.get_mut(h) {
                let base = match whence {
                    0 => 0,
                    1 => f.pos as i64,
                    _ => f.data.len() as i64,
                };
                let np = (base + off).max(0) as usize;
                f.pos = np;
                m.cpu.set_ax(np as u16);
                m.cpu.set_dx((np >> 16) as u16);
            } else {
                cf = true;
                m.cpu.set_ax(6);
            }
        }
        0x43 => {
            let name = m.hw.read_cstr(ds_dx(m));
            let (rp, _) = m.hle.resolve(&name);
            if rp.exists() {
                m.cpu.set_cx(0x20);
            } else {
                cf = true;
                m.cpu.set_ax(2);
            }
        }
        0x44 => {
            let h = m.cpu.bx() as usize;
            match m.cpu.al() {
                0x00 => {
                    let v = if h < 5 { 0x80D3 } else { 0x0002 };
                    m.cpu.set_dx(v);
                }
                0x08 => m.cpu.set_ax(1),
                0x09 => m.cpu.set_dx(0),
                _ => {
                    cf = true;
                    m.cpu.set_ax(1);
                }
            }
        }
        0x45 => {
            cf = true;
            m.cpu.set_ax(4);
        }
        0x47 => {
            let a = m.cpu.lin(DS, m.cpu.si() as u32);
            m.hw.write_bytes(a, b"JAZZ\0");
        }
        0x48 => {
            let paras = m.cpu.bx() as u32;
            let got = if m.cpu.real { m.hle.dosmem.alloc(paras.max(1) * 16) } else { None };
            match got {
                Some(b) => m.cpu.set_ax((b >> 4) as u16),
                None => {
                    cf = true;
                    m.cpu.set_ax(8);
                    let l = if m.cpu.real { (m.hle.dosmem.largest_free() / 16) as u16 } else { 0 };
                    m.cpu.set_bx(l);
                }
            }
        }
        0x49 => {
            if m.cpu.real {
                let b = (m.cpu.sreg[ES] as u32) << 4;
                m.hle.dosmem.free(b);
            }
        }
        0x4A => {
            if m.cpu.real && m.cpu.sreg[ES] != m.hle.psp_seg {
                let b = (m.cpu.sreg[ES] as u32) << 4;
                if !m.hle.dosmem.resize(b, m.cpu.bx() as u32 * 16) {
                    cf = true;
                    m.cpu.set_ax(8);
                    m.cpu.set_bx((m.hle.dosmem.size_of(b).unwrap_or(0) / 16) as u16);
                }
            }
        }
        0x4C => {
            m.exited = Some(m.cpu.al());
        }
        0x4E | 0x4F => {
            let (dsel, doff) = m.hle.dta;
            let dta = if m.cpu.real { ((dsel as u32) << 4) + doff } else { m.hw.lin(dsel, doff) };
            if ah == 0x4E {
                let pat = m.hw.read_cstr(ds_dx(m));
                if m.hle.log {
                    eprintln!("[dos] findfirst {} attr {:02x}", String::from_utf8_lossy(&pat), m.cpu.cl());
                }
                let pats = String::from_utf8_lossy(&pat).to_uppercase().replace('/', "\\");
                let (dir, fpat) = match pats.rfind('\\') {
                    Some(i) => (pats[..i].to_string(), pats[i + 1..].to_string()),
                    None => (String::new(), pats.clone()),
                };
                let fpat = if let Some(p) = fpat.strip_prefix(|c: char| c.is_ascii_alphabetic()).and_then(|p| p.strip_prefix(':')) { p.to_string() } else { fpat };
                let mut names: Vec<(String, u32, u8)> = Vec::new();
                let mut seen = std::collections::HashSet::new();
                let mut bases = vec![m.hle.save_dir.clone()];
                bases.extend(m.hle.overlays.iter().cloned());
                bases.push(m.hle.game_dir.clone());
                for base in bases {
                    let d = if dir.is_empty() { Some(base.clone()) } else { find_ci(&base, &dir.replace('\\', "/").trim_start_matches("C:/").trim_start_matches("JAZZ/").to_string()) };
                    let Some(d) = d else { continue };
                    if let Ok(rd) = std::fs::read_dir(&d) {
                        let mut v: Vec<_> = rd.flatten().collect();
                        v.sort_by_key(|e| e.file_name());
                        for e in v {
                            let n = e.file_name().to_string_lossy().to_uppercase();
                            if n.len() > 12 || n.starts_with('.') || !e.path().is_file() {
                                continue;
                            }
                            if wildcard_match(&fpat, &n) && seen.insert(n.clone()) {
                                let sz = e.metadata().map(|md| md.len() as u32).unwrap_or(0);
                                names.push((n, sz, 0x20));
                            }
                        }
                    }
                }
                m.hle.find_state.insert(dta, (names, 0));
            }
            let st = m.hle.find_state.get_mut(&dta);
            match st {
                Some((names, idx)) if *idx < names.len() => {
                    let (n, sz, attr) = names[*idx].clone();
                    *idx += 1;
                    m.hw.ram[(dta + 0x15) as usize] = attr;
                    m.hw.dirty(dta + 0x15, 1);
                    wr16(&mut m.hw, dta + 0x16, 0);
                    wr16(&mut m.hw, dta + 0x18, ((1995 - 1980) << 9) | (9 << 5) | 28);
                    wr32(&mut m.hw, dta + 0x1A, sz);
                    let mut nb = n.into_bytes();
                    nb.resize(13, 0);
                    m.hw.write_bytes(dta + 0x1E, &nb);
                }
                _ => {
                    cf = true;
                    m.cpu.set_ax(0x12);
                }
            }
        }
        0x50 | 0x51 | 0x62 => {
            if ah != 0x50 {
                let s = m.hle.psp_sel;
                m.cpu.set_bx(s);
            }
        }
        0x56 => {
            let a = m.hw.read_cstr(ds_dx(m));
            let b = m.hw.read_cstr(m.cpu.lin(ES, m.cpu.di() as u32));
            let (_, wa) = m.hle.resolve(&a);
            let (_, wb) = m.hle.resolve(&b);
            if std::fs::rename(wa, wb).is_err() {
                cf = true;
                m.cpu.set_ax(2);
            }
            dir_cache_clear();
        }
        0x57 => {
            m.cpu.set_cx(0);
            m.cpu.set_dx(((1995 - 1980) << 9) | (9 << 5) | 28);
        }
        0x58 => m.cpu.set_ax(0),
        0x59 => m.cpu.set_ax(0),
        _ => {
            *m.hle.unhandled.entry(format!("int 21 ah={:02x}", ah)).or_default() += 1;
            cf = true;
            m.cpu.set_ax(1);
        }
    }
    set_cf(m, cf);
    Ok(())
}

/// unix seconds -> (year, month, day, weekday, hour, min, sec)
fn civil(t: u64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let days = (t / 86400) as i64;
    let secs = t % 86400;
    let wd = ((days + 4) % 7) as u32;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = if mo <= 2 { y + 1 } else { y };
    (y, mo, d, wd, (secs / 3600) as u32, ((secs / 60) % 60) as u32, (secs % 60) as u32)
}

// ----------------------------------------------------------------------
// DPMI

fn dpmi(m: &mut Machine) -> Result<(), String> {
    let ax = m.cpu.ax();
    let mut cf = false;
    let bx = m.cpu.bx();
    match ax {
        0x0000 => {
            let n = m.cpu.cx().max(1) as usize;
            match m.hw.alloc_selectors(n) {
                Some(s) => {
                    for i in 0..n {
                        m.hw.set_desc(s + 8 * i as u16, Descriptor { base: 0, limit: 0, code: false, writable: true, big: false, present: true });
                    }
                    m.cpu.set_ax(s)
                }
                None => {
                    cf = true;
                    m.cpu.set_ax(0x8011);
                }
            }
        }
        0x0001 => m.hw.free_selector(bx),
        0x0002 => {
            let s = match m.hle.seg_cache.get(&bx) {
                Some(&s) => s,
                None => {
                    let s = m.hw.data_sel((bx as u32) << 4, 0xFFFF);
                    m.hle.seg_cache.insert(bx, s);
                    s
                }
            };
            m.cpu.set_ax(s);
        }
        0x0003 => m.cpu.set_ax(8),
        0x0006 => {
            let b = m.hw.sel_base(bx);
            m.cpu.set_cx((b >> 16) as u16);
            m.cpu.set_dx(b as u16);
        }
        0x0007 => {
            let b = (m.cpu.cx() as u32) << 16 | m.cpu.dx() as u32;
            if let Some(d) = m.hw.desc_mut(bx) {
                d.base = b;
            } else {
                cf = true;
            }
            m.cpu.refresh_segs(&mut m.hw);
        }
        0x0008 => {
            let l = (m.cpu.cx() as u32) << 16 | m.cpu.dx() as u32;
            if let Some(d) = m.hw.desc_mut(bx) {
                d.limit = l;
            } else {
                cf = true;
            }
            m.cpu.refresh_segs(&mut m.hw);
        }
        0x0009 => {
            let cl = m.cpu.cl();
            let ch = m.cpu.get8(5);
            if let Some(d) = m.hw.desc_mut(bx) {
                d.code = cl & 0x08 != 0;
                d.writable = cl & 0x02 != 0;
                d.present = cl & 0x80 != 0;
                d.big = ch & 0x40 != 0;
            } else {
                cf = true;
            }
            m.cpu.refresh_segs(&mut m.hw);
        }
        0x000A => {
            let mut d = m.hw.desc(bx).unwrap_or_default();
            d.code = false;
            d.writable = true;
            let s = m.hw.alloc_selectors(1).unwrap();
            m.hw.set_desc(s, d);
            m.cpu.set_ax(s);
        }
        0x000B => {
            let d = m.hw.desc(bx).unwrap_or_default();
            let a = m.cpu.lin(ES, m.cpu.di() as u32);
            let (lim, g) = if d.limit > 0xFFFFF { (d.limit >> 12, 0x80) } else { (d.limit, 0) };
            let access = 0x90 | if d.code { 0x0A } else if d.writable { 0x02 } else { 0 } | 0x60;
            let bytes = [
                lim as u8,
                (lim >> 8) as u8,
                d.base as u8,
                (d.base >> 8) as u8,
                (d.base >> 16) as u8,
                access as u8 | if d.present { 0x80 } else { 0 },
                ((lim >> 16) as u8 & 0x0F) | g | if d.big { 0x40 } else { 0 },
                (d.base >> 24) as u8,
            ];
            m.hw.write_bytes(a, &bytes);
        }
        0x000C => {
            let a = m.cpu.lin(ES, m.cpu.di() as u32);
            let b = m.hw.read_bytes(a, 8);
            let mut lim = b[0] as u32 | (b[1] as u32) << 8 | ((b[6] & 0x0F) as u32) << 16;
            if b[6] & 0x80 != 0 {
                lim = (lim << 12) | 0xFFF;
            }
            let base = b[2] as u32 | (b[3] as u32) << 8 | (b[4] as u32) << 16 | (b[7] as u32) << 24;
            let d = Descriptor { base, limit: lim, code: b[5] & 0x08 != 0, writable: b[5] & 0x02 != 0, big: b[6] & 0x40 != 0, present: b[5] & 0x80 != 0 };
            m.hw.set_desc(bx, d);
            m.cpu.refresh_segs(&mut m.hw);
        }
        0x0100 => {
            let size = bx as u32 * 16;
            match dos_alloc(m, size) {
                Some((seg, sel)) => {
                    m.cpu.set_ax(seg);
                    m.cpu.set_dx(sel);
                }
                None => {
                    cf = true;
                    m.cpu.set_ax(8);
                    let l = (m.hle.dosmem.largest_free() / 16) as u16;
                    m.cpu.set_bx(l);
                }
            }
        }
        0x0101 => {
            let s = m.cpu.dx();
            if !dos_free(m, s) {
                cf = true;
                m.cpu.set_ax(9);
            }
        }
        0x0102 => {
            let s = m.cpu.dx();
            let ok = m.hle.dos_blocks.get(&s).map(|&(b, _)| b).map_or(false, |b| m.hle.dosmem.resize(b, bx as u32 * 16));
            if !ok {
                cf = true;
                m.cpu.set_ax(8);
            }
        }
        0x0200 => {
            let (s, o) = m.hw.rm_vec[m.cpu.bl() as usize];
            m.cpu.set_cx(s);
            m.cpu.set_dx(o);
        }
        0x0201 => {
            let b = m.cpu.bl() as usize;
            m.hw.rm_vec[b] = (m.cpu.cx(), m.cpu.dx());
        }
        0x0202 => {
            let (s, o) = m.hw.exc_vec[(m.cpu.bl() & 31) as usize];
            m.cpu.set_cx(s);
            m.cpu.set_dx(o as u16);
        }
        0x0203 => {
            let b = (m.cpu.bl() & 31) as usize;
            m.hw.exc_vec[b] = (m.cpu.cx(), m.cpu.dx() as u32);
        }
        0x0204 => {
            let (s, o) = m.hw.pm_vec[m.cpu.bl() as usize];
            m.cpu.set_cx(s);
            m.cpu.set_dx(o as u16);
        }
        0x0205 => {
            let b = m.cpu.bl() as usize;
            m.hw.pm_vec[b] = (m.cpu.cx(), m.cpu.dx() as u32);
            if m.hle.log {
                eprintln!("[dpmi] set PM vector {:02x} -> {}", b, m.hle.describe(m.cpu.cx(), m.cpu.dx() as u32));
            }
        }
        0x0300..=0x0302 => {
            cf = !rm_call(m)?;
        }
        0x0303 => {
            let n = m.hle.rmcb_next;
            m.hle.rmcb_next += 1;
            m.cpu.set_cx(0xF100);
            m.cpu.set_dx(n * 16);
        }
        0x0304 => {}
        0x0305 => {
            m.cpu.set_ax(0);
            m.cpu.set_bx(0xF100);
            m.cpu.set_cx(0x100);
            m.cpu.set_si(m.hw.thunk_sel);
            m.cpu.set_di(0x7F00);
        }
        0x0400 => {
            m.cpu.set_ax(0x005A);
            m.cpu.set_bx(0x0005);
            m.cpu.set_cx(4);
            m.cpu.set_dx(0x0870);
        }
        0x0500 => {
            let a = m.cpu.lin(ES, m.cpu.di() as u32);
            let largest = m.hle.ext.largest_free();
            let pages = m.hle.ext.total_free() / 4096;
            let mut info = [0xFFu8; 48];
            info[0..4].copy_from_slice(&largest.to_le_bytes());
            info[4..8].copy_from_slice(&(largest / 4096).to_le_bytes());
            info[8..12].copy_from_slice(&(largest / 4096).to_le_bytes());
            info[12..16].copy_from_slice(&((crate::machine::RAM_SIZE / 4096) as u32).to_le_bytes());
            info[16..20].copy_from_slice(&pages.to_le_bytes());
            info[20..24].copy_from_slice(&pages.to_le_bytes());
            info[24..28].copy_from_slice(&((crate::machine::RAM_SIZE / 4096) as u32).to_le_bytes());
            m.hw.write_bytes(a, &info);
        }
        0x0501 => {
            let size = (bx as u32) << 16 | m.cpu.cx() as u32;
            match m.hle.ext.alloc(size) {
                Some(b) => {
                    m.hw.ram[b as usize..(b + size) as usize].fill(0);
                    m.hw.dirty(b, size);
                    m.hle.mem_blocks.insert(b, b);
                    m.cpu.set_bx((b >> 16) as u16);
                    m.cpu.set_cx(b as u16);
                    m.cpu.set_si((b >> 16) as u16);
                    m.cpu.set_di(b as u16);
                }
                None => {
                    cf = true;
                    m.cpu.set_ax(0x8013);
                }
            }
        }
        0x0502 => {
            let h = (m.cpu.si() as u32) << 16 | m.cpu.di() as u32;
            if m.hle.mem_blocks.remove(&h).is_some() {
                m.hle.ext.free(h);
            } else {
                cf = true;
                m.cpu.set_ax(0x8023);
            }
        }
        0x0503 => {
            let h = (m.cpu.si() as u32) << 16 | m.cpu.di() as u32;
            let size = (bx as u32) << 16 | m.cpu.cx() as u32;
            if m.hle.ext.resize(h, size) {
                m.cpu.set_bx((h >> 16) as u16);
                m.cpu.set_cx(h as u16);
            } else if let Some(nb) = m.hle.ext.alloc(size) {
                let old = m.hle.ext.size_of(h).unwrap_or(0).min(size);
                m.hw.ram.copy_within(h as usize..(h + old) as usize, nb as usize);
                m.hw.dirty(nb, old);
                m.hle.ext.free(h);
                m.hle.mem_blocks.remove(&h);
                m.hle.mem_blocks.insert(nb, nb);
                m.cpu.set_bx((nb >> 16) as u16);
                m.cpu.set_cx(nb as u16);
                m.cpu.set_si((nb >> 16) as u16);
                m.cpu.set_di(nb as u16);
            } else {
                cf = true;
                m.cpu.set_ax(0x8013);
            }
        }
        0x0600..=0x0603 => {}
        0x0604 => {
            m.cpu.set_bx(0);
            m.cpu.set_cx(4096);
        }
        0x0800 => {} // physical == linear (BX:CX unchanged)
        0x0801 => {}
        0x0900 => {
            let old = m.cpu.getf(IF);
            set_iret_flag(m, IF, false);
            m.cpu.set_al(old as u8);
        }
        0x0901 => {
            let old = m.cpu.getf(IF);
            set_iret_flag(m, IF, true);
            m.cpu.set_al(old as u8);
        }
        0x0902 => {
            let a = m.cpu.lin(SS, (m.cpu.r[ESP] & 0xFFFF) + 4);
            let v = rd16(&mut m.hw, a) & 0x200 != 0;
            m.cpu.set_al(v as u8);
        }
        0x0E00 => m.cpu.set_ax(0),
        0x0E01 => {}
        _ => {
            *m.hle.unhandled.entry(format!("int 31 ax={:04x}", ax)).or_default() += 1;
            cf = true;
            m.cpu.set_ax(0x8001);
        }
    }
    set_cf(m, cf);
    Ok(())
}

/// DPMI 0300h-0302h: simulate a real mode interrupt / call. We service the
/// handful of real-mode services by HLE on a temporary register context.
fn rm_call(m: &mut Machine) -> Result<bool, String> {
    let st = m.cpu.lin(ES, m.cpu.di() as u32);
    let intno = m.cpu.bl();
    let ax_fn = m.cpu.ax();
    if ax_fn != 0x0300 {
        *m.hle.unhandled.entry(format!("rm call {:04x}", ax_fn)).or_default() += 1;
        return Ok(false);
    }
    // Save PM state, load real-mode regs into CPU registers with temp selectors.
    let saved = m.cpu.clone();
    let g = |hw: &mut Hw, o: u32| rd32(hw, st + o);
    m.cpu.r[EDI] = g(&mut m.hw, 0x00);
    m.cpu.r[ESI] = g(&mut m.hw, 0x04);
    m.cpu.r[EBP] = g(&mut m.hw, 0x08);
    m.cpu.r[EBX] = g(&mut m.hw, 0x10);
    m.cpu.r[EDX] = g(&mut m.hw, 0x14);
    m.cpu.r[ECX] = g(&mut m.hw, 0x18);
    m.cpu.r[EAX] = g(&mut m.hw, 0x1C);
    let rm_es = rd16(&mut m.hw, st + 0x22);
    let rm_ds = rd16(&mut m.hw, st + 0x24);
    // temp selectors mapping the real mode segments
    let tes = m.hw.data_sel((rm_es as u32) << 4, 0xFFFF);
    let tds = m.hw.data_sel((rm_ds as u32) << 4, 0xFFFF);
    m.cpu.load_seg(&mut m.hw, ES, tes).unwrap();
    m.cpu.load_seg(&mut m.hw, DS, tds).unwrap();
    // fake an interrupt frame on our stack so set_iret_flag works
    m.cpu.push16(&mut m.hw, 0x0202);
    m.cpu.push16(&mut m.hw, 0);
    m.cpu.push16(&mut m.hw, 0);
    let res = match intno {
        0x21 => dos(m),
        0x10 => video(m),
        0x16 => kbd_bios(m),
        0x2F | 0x33 | 0x1A | 0x15 | 0x11 | 0x12 => int_default(m, intno),
        _ => {
            *m.hle.unhandled.entry(format!("rm int {:02x} ax={:04x}", intno, m.cpu.ax())).or_default() += 1;
            Ok(())
        }
    };
    m.cpu.pop16(&mut m.hw);
    m.cpu.pop16(&mut m.hw);
    let fl = m.cpu.pop16(&mut m.hw);
    let w = |hw: &mut Hw, o: u32, v: u32| wr32(hw, st + o, v);
    let c = m.cpu.clone();
    w(&mut m.hw, 0x00, c.r[EDI]);
    w(&mut m.hw, 0x04, c.r[ESI]);
    w(&mut m.hw, 0x08, c.r[EBP]);
    w(&mut m.hw, 0x10, c.r[EBX]);
    w(&mut m.hw, 0x14, c.r[EDX]);
    w(&mut m.hw, 0x18, c.r[ECX]);
    w(&mut m.hw, 0x1C, c.r[EAX]);
    wr16(&mut m.hw, st + 0x20, fl);
    m.hw.free_selector(tes);
    m.hw.free_selector(tds);
    let icount = m.cpu.icount;
    m.cpu = saved;
    m.cpu.icount = icount;
    res?;
    Ok(true)
}
