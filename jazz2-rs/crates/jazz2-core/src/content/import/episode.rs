//! `JJ2Episode`: an original `.j2e` / `.j2pe` episode, converted to the game's episode file

use super::{file_type, level_token, recode_string, strip_suffix_ci, write_image, Block, Writer, MENU_PALETTE, SIGNATURE};
use std::path::Path;

#[derive(Default, Debug)]
pub struct Episode {
    pub position: i32,
    /// the file's name, lowercase
    pub name: String,
    pub display_name: Vec<u8>,
    pub first_level: String,
    pub previous: String,
    pub next: String,
    pub image_width: i32,
    pub image_height: i32,
    pub image: Vec<u8>,
    /// (Extended) the true-colour background of jj1to2's episodes (the "J2XRGB01" trailer)
    pub image_rgb: Option<Vec<u8>>,
    pub title_width: i32,
    pub title_height: i32,
    pub title: Vec<u8>,
}

fn cstr(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

fn lower(b: &[u8]) -> String {
    String::from_utf8_lossy(cstr(b)).to_lowercase()
}

impl Episode {
    /// `JJ2Episode::Open()`
    pub fn open(path: &Path) -> Option<Episode> {
        let d = std::fs::read(path).ok()?;
        let name = path.file_stem()?.to_string_lossy().to_lowercase();
        let mut p = 0usize;
        let i32_ = |p: &mut usize| -> i32 {
            let v = d.get(*p..*p + 4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);
            *p += 4;
            v
        };
        let _header = i32_(&mut p);
        let position = i32_(&mut p);
        let _flags = i32_(&mut p);
        let _unknown = i32_(&mut p);
        let take = |p: &mut usize, n: usize| -> Vec<u8> {
            let v = d.get(*p..*p + n).map(|b| b.to_vec()).unwrap_or_else(|| vec![0; n]);
            *p += n;
            v
        };
        let display_name = cstr(&take(&mut p, 64)).to_vec();
        let previous = lower(&take(&mut p, 32));
        let next = lower(&take(&mut p, 32));
        let first_level = lower(&take(&mut p, 32));
        let image_width = i32_(&mut p);
        let image_height = i32_(&mut p);
        i32_(&mut p);
        i32_(&mut p);
        let title_width = i32_(&mut p);
        let title_height = i32_(&mut p);
        i32_(&mut p);
        i32_(&mut p);
        let block = |p: &mut usize, unpacked: usize| -> Vec<u8> {
            let packed = i32_(p).max(0) as usize;
            let src = d.get(*p..(*p + packed).min(d.len())).unwrap_or(&[]);
            *p += packed;
            Block::new(src, unpacked).raw(unpacked)
        };
        let iw = (image_width.max(0) * image_height.max(0)) as usize;
        let image = block(&mut p, iw);
        let tw = (title_width.max(0) * title_height.max(0)) as usize;
        let title = block(&mut p, tw);
        // the dark title (skipped), then the true-colour trailer if there is one
        let mut image_rgb = None;
        let dark = i32_(&mut p);
        if dark >= 0 && p + dark as usize <= d.len() {
            p += dark as usize;
            if d.get(p..p + 8) == Some(b"J2XRGB01") {
                p += 8;
                let u16_ = |p: &mut usize| {
                    let v = d.get(*p..*p + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0);
                    *p += 2;
                    v
                };
                let (w, h) = (u16_(&mut p), u16_(&mut p));
                let packed = i32_(&mut p);
                let size = w as usize * h as usize * 3;
                if w as i32 == image_width && h as i32 == image_height && size > 0 && packed > 2 {
                    let src = d.get(p..(p + packed as usize).min(d.len())).unwrap_or(&[]);
                    image_rgb = Some(Block::new(src, size).raw(size));
                }
            }
        }
        Some(Episode { position, name, display_name, first_level, previous, next, image_width, image_height, image, image_rgb, title_width, title_height, title })
    }

    /// `EpisodeNameConversion`
    pub fn converted_name(&self) -> String {
        let dn = self.display_name.as_slice();
        match (self.name.as_str(), dn) {
            ("share", b"#Shareware@Levels") => "Shareware Demo".into(),
            ("xmas98", b"#Xmas 98@Levels") => "Holiday Hare '98".into(),
            ("xmas99", b"#Xmas 99@Levels") => "The Christmas Chronicles".into(),
            ("secretf", b"#Secret@Files") => "The Secret Files".into(),
            ("hh17", b"Holiday Hare 17") => "Holiday Hare '17".into(),
            ("hh18", b"Holiday Hare 18") => "Holiday Hare '18".into(),
            ("hh24", b"HH24") => "Holiday Hare '24".into(),
            _ => recode_string(dn, true, false),
        }
    }

    /// `EpisodePrevNext`
    fn prev_next(&self) -> (&'static str, &'static str) {
        match self.name.as_str() {
            "prince" => ("", "rescue"),
            "rescue" => ("prince", "flash"),
            "flash" => ("rescue", "monk"),
            "monk" => ("flash", ""),
            _ => ("", ""),
        }
    }

    /// `JJ2Episode::Convert()` with the conversions `ConvertLevels()` gives it
    pub fn convert(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.u64(SIGNATURE);
        w.u8(file_type::EPISODE);
        w.u16(0);
        let dn = self.converted_name();
        w.u8(dn.len() as u8);
        w.bytes(dn.as_bytes());
        w.u16(self.position as u16);
        let fl = strip_suffix_ci(&self.first_level, ".j2l").or_else(|| strip_suffix_ci(&self.first_level, ".lev")).unwrap_or(&self.first_level);
        let token = if fl.starts_with(':') { super::LevelToken { episode: String::new(), level: fl.into() } } else { level_token(fl) };
        w.u8(token.level.len() as u8);
        w.bytes(token.level.as_bytes());
        let strip_ep = |s: &str| -> String { strip_suffix_ci(s, ".j2e").or_else(|| strip_suffix_ci(s, ".j2pe")).unwrap_or(s).to_string() };
        if !self.previous.is_empty() || !self.next.is_empty() {
            w.string8(&strip_ep(&self.previous));
            w.string8(&strip_ep(&self.next));
        } else {
            let (p, n) = self.prev_next();
            w.string8(p);
            w.string8(n);
        }
        w.u16(self.title_width as u16);
        w.u16(self.title_height as u16);
        let mut t = Vec::with_capacity(self.title.len() * 4);
        for &c in &self.title {
            let c = if c == 63 || c == 143 { 0 } else { c };
            t.extend_from_slice(&MENU_PALETTE[c as usize]);
        }
        write_image(&mut w, &t, self.title_width as usize, self.title_height as usize, 4);
        w.u16(self.image_width as u16);
        w.u16(self.image_height as u16);
        let mut im = Vec::with_capacity(self.image.len() * 4);
        for (i, &c) in self.image.iter().enumerate() {
            match &self.image_rgb {
                Some(rgb) => im.extend_from_slice(&[rgb[i * 3], rgb[i * 3 + 1], rgb[i * 3 + 2], 255]),
                None => im.extend_from_slice(&MENU_PALETTE[c as usize]),
            }
        }
        write_image(&mut w, &im, self.image_width as usize, self.image_height as usize, 4);
        w.data
    }
}

/// The file name the converted episode gets (`xmas98` becomes `xmas99`)
pub fn target_name(name: &str) -> String {
    format!("{}.j2e", if name == "xmas98" { "xmas99" } else { name })
}

/// `ConvertLevels()`'s handling of one episode: the custom-levels entry and the positions
pub fn prepare(ep: &mut Episode) {
    if ep.name == "home" {
        ep.first_level = ":custom-levels".into();
        ep.position = u16::MAX as i32;
    } else if ep.position as u32 >= u32::MAX {
        ep.position = u16::MAX as i32 - 1;
    }
}

/// Converts an episode file into `episodes_dir`
pub fn convert_file(src: &Path, episodes_dir: &Path) -> Result<(), String> {
    let mut ep = Episode::open(src).ok_or_else(|| format!("{}: cannot read", src.display()))?;
    prepare(&mut ep);
    let out = episodes_dir.join(target_name(&ep.name));
    std::fs::write(&out, ep.convert()).map_err(|e| format!("{}: {e}", out.display()))
}
