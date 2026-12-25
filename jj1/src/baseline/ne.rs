//! NE (16-bit New Executable) loader, as Borland RTM would load JAZZ.EXE.

use crate::cpu::Descriptor;
use crate::machine::Hw;

pub struct NeSegment {
    pub file_off: usize,
    pub file_len: usize,
    pub flags: u16,
    pub min_alloc: u32,
    pub relocs: Vec<(u8, u8, u16, u16, u16)>,
}

pub struct NeImage {
    pub data: Vec<u8>,
    pub segs: Vec<NeSegment>,
    pub modules: Vec<String>,
    pub autodata: u16,
    pub cs_ip: (u16, u16),
    pub ss_sp: (u16, u16),
    imp_tab: usize,
    entry_tab: usize,
    entry_len: usize,
}

fn u16le(d: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([d[o], d[o + 1]])
}
fn u32le(d: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]])
}

impl NeImage {
    pub fn parse(data: Vec<u8>) -> Result<Self, String> {
        let ne = u32le(&data, 0x3C) as usize;
        if &data[ne..ne + 2] != b"NE" {
            return Err("not an NE executable".into());
        }
        let nseg = u16le(&data, ne + 0x1C) as usize;
        let nmod = u16le(&data, ne + 0x1E) as usize;
        let seg_tab = ne + u16le(&data, ne + 0x22) as usize;
        let modref = ne + u16le(&data, ne + 0x28) as usize;
        let imp_tab = ne + u16le(&data, ne + 0x2A) as usize;
        let entry_tab = ne + u16le(&data, ne + 4) as usize;
        let entry_len = u16le(&data, ne + 6) as usize;
        let shift = u16le(&data, ne + 0x32);
        let mut modules = Vec::new();
        for i in 0..nmod {
            let p = imp_tab + u16le(&data, modref + 2 * i) as usize;
            let n = data[p] as usize;
            modules.push(String::from_utf8_lossy(&data[p + 1..p + 1 + n]).into_owned());
        }
        let mut segs = Vec::new();
        for i in 0..nseg {
            let o = seg_tab + 8 * i;
            let sec = u16le(&data, o) as usize;
            let len = u16le(&data, o + 2) as usize;
            let flags = u16le(&data, o + 4);
            let mn = u16le(&data, o + 6) as u32;
            let file_off = sec << shift;
            let file_len = if sec == 0 { 0 } else if len == 0 { 0x10000 } else { len };
            let mut relocs = Vec::new();
            if flags & 0x100 != 0 && sec != 0 {
                let mut p = file_off + file_len;
                let n = u16le(&data, p) as usize;
                p += 2;
                for _ in 0..n {
                    relocs.push((data[p], data[p + 1], u16le(&data, p + 2), u16le(&data, p + 4), u16le(&data, p + 6)));
                    p += 8;
                }
            }
            segs.push(NeSegment { file_off, file_len, flags, min_alloc: if mn == 0 { 0x10000 } else { mn }, relocs });
        }
        let csip = u32le(&data, ne + 0x14);
        let sssp = u32le(&data, ne + 0x18);
        Ok(NeImage {
            autodata: u16le(&data, ne + 0x0E),
            cs_ip: ((csip >> 16) as u16, csip as u16),
            ss_sp: ((sssp >> 16) as u16, sssp as u16),
            data,
            segs,
            modules,
            imp_tab,
            entry_tab,
            entry_len,
        })
    }

    pub fn import_name(&self, off: u16) -> String {
        let p = self.imp_tab + off as usize;
        let n = self.data[p] as usize;
        String::from_utf8_lossy(&self.data[p + 1..p + 1 + n]).into_owned()
    }

    /// Resolve movable entry ordinal -> (segment number, offset)
    pub(crate) fn entry(&self, ord: u16) -> Option<(u16, u16)> {
        let mut p = self.entry_tab;
        let end = self.entry_tab + self.entry_len;
        let mut cur = 1u16;
        while p < end {
            let cnt = self.data[p] as u16;
            if cnt == 0 {
                break;
            }
            let seg = self.data[p + 1];
            p += 2;
            for _ in 0..cnt {
                if seg == 0 {
                    // unused
                } else if seg == 0xFF {
                    if cur == ord {
                        return Some((self.data[p + 3] as u16, u16le(&self.data, p + 4)));
                    }
                    p += 6;
                } else {
                    if cur == ord {
                        return Some((seg as u16, u16le(&self.data, p + 1)));
                    }
                    p += 3;
                }
                cur += 1;
            }
        }
        None
    }
}

pub struct Loaded {
    /// selector for each NE segment (index 0 = segment 1)
    pub seg_sels: Vec<u16>,
    pub seg_bases: Vec<u32>,
}

/// Load the image into memory. `resolve_import(module, ordinal_or_name) -> (sel, off)`.
pub fn load(
    hw: &mut Hw,
    img: &NeImage,
    mem: &mut crate::alloc::Allocator,
    mut resolve_import: impl FnMut(&str, Result<u16, String>) -> (u16, u16),
) -> Result<Loaded, String> {
    let mut seg_sels = Vec::new();
    let mut seg_bases = Vec::new();
    for s in &img.segs {
        let size = 0x10000u32; // full 64K per segment (limits are not enforced)
        let base = mem.alloc(size).ok_or("out of memory loading segments")?;
        // code/data selector + data alias at +8 (as RTM provides)
        let sel = hw.alloc_selectors(2).ok_or("out of selectors")?;
        let code = s.flags & 1 == 0;
        hw.set_desc(sel, Descriptor { base, limit: 0xFFFF, code, writable: true, big: false, present: true });
        hw.set_desc(sel + 8, Descriptor { base, limit: 0xFFFF, code: false, writable: true, big: false, present: true });
        let src = &img.data[s.file_off..s.file_off + s.file_len.min(img.data.len() - s.file_off)];
        hw.ram[base as usize..base as usize + src.len()].copy_from_slice(src);
        let _ = s.min_alloc;
        seg_sels.push(sel);
        seg_bases.push(base);
    }
    for (si, s) in img.segs.iter().enumerate() {
        let base = seg_bases[si] as usize;
        for &(atype, rtype, off, a, b) in &s.relocs {
            let (tsel, toff): (u16, u16) = match rtype & 3 {
                0 => {
                    if a == 0xFF {
                        let (sn, so) = img.entry(b).ok_or("bad entry ordinal")?;
                        (seg_sels[sn as usize - 1], so)
                    } else {
                        (seg_sels[a as usize - 1], b)
                    }
                }
                1 => resolve_import(&img.modules[a as usize - 1], Ok(b)),
                2 => resolve_import(&img.modules[a as usize - 1], Err(img.import_name(b))),
                _ => continue, // OS fixup (FPU) - none expected
            };
            let additive = rtype & 4 != 0;
            let mut o = off as usize;
            let mut guard = 0;
            loop {
                let p = base + o;
                let cur = u16le(&hw.ram[..], p);
                match atype {
                    0 => hw.ram[p] = if additive { hw.ram[p].wrapping_add(toff as u8) } else { toff as u8 },
                    2 => hw.ram[p..p + 2].copy_from_slice(&(if additive { cur.wrapping_add(tsel) } else { tsel }).to_le_bytes()),
                    3 => {
                        let no = if additive { cur.wrapping_add(toff) } else { toff };
                        hw.ram[p..p + 2].copy_from_slice(&no.to_le_bytes());
                        hw.ram[p + 2..p + 4].copy_from_slice(&tsel.to_le_bytes());
                    }
                    5 => hw.ram[p..p + 2].copy_from_slice(&(if additive { cur.wrapping_add(toff) } else { toff }).to_le_bytes()),
                    t => return Err(format!("unsupported relocation address type {t}")),
                }
                if additive || cur == 0xFFFF {
                    break;
                }
                o = cur as usize;
                guard += 1;
                if guard > 0x10000 {
                    return Err("relocation chain loop".into());
                }
            }
        }
    }
    Ok(Loaded { seg_sels, seg_bases })
}
