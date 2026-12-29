//! `.pak` archives (Shared/IO/PakFile.cpp): `Cache/Source.pak` holds what Resurrection converted from
//! the JJ2 data (animations, sounds, ...). Footer: signature F0 9F 8C AA, u16 version 1, u16 flags
//! (1 deflated index, 2 encrypted index, 4 hashed index, 8 relative offsets), u64 root index offset.
//! The index: the mount point (root only), then per item varint flags (1 directory, compression in
//! bits 8-11), the name (varint length + bytes, or the 8-byte xxHash3 of the lowercased path in a
//! hashed index), the offset (varint, zigzag when relative), the size and, if compressed, the packed
//! size. Items are sorted (by name, or by the hash bytes) and directories nest.

use super::stream::{ReadError, Result};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn bad(s: &str) -> ReadError {
    ReadError(s.to_string())
}

fn io(e: std::io::Error) -> ReadError {
    ReadError(format!("pak: {e}"))
}

const SIGNATURE: [u8; 4] = [0xF0, 0x9F, 0x8C, 0xAA];
const FOOTER_SIZE: u64 = 16;

#[derive(Clone, Debug)]
struct Item {
    name: Vec<u8>,
    flags: u32,
    offset: u64,
    size: u32,
    packed_size: u32,
    children: Vec<Item>,
}

const DIRECTORY: u32 = 0x01;

#[derive(Debug)]
pub struct Pak {
    path: PathBuf,
    mount_point: String,
    hashed: bool,
    root: Vec<Item>,
}

/// A byte cursor with the varints `Stream::ReadVariable*()` reads
struct Cur<'a> {
    d: &'a [u8],
    p: usize,
}

impl Cur<'_> {
    fn byte(&mut self) -> Result<u8> {
        let b = *self.d.get(self.p).ok_or(bad("pak: unexpected end"))?;
        self.p += 1;
        Ok(b)
    }
    fn var_u64(&mut self) -> Result<u64> {
        let (mut r, mut shift) = (0u64, 0u32);
        loop {
            let b = self.byte()?;
            if shift < 64 {
                r |= ((b & 0x7F) as u64) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                return Ok(r);
            }
        }
    }
    fn var_u32(&mut self) -> Result<u32> {
        Ok(self.var_u64()? as u32)
    }
    fn bytes(&mut self, n: usize) -> Result<&[u8]> {
        let s = self.d.get(self.p..self.p + n).ok_or(bad("pak: unexpected end"))?;
        self.p += n;
        Ok(s)
    }
}

/// `FileNameToHash()`: slashes unified and not doubled, ASCII lowercased, xxHash3
pub fn file_name_hash(name: &str) -> u64 {
    let mut n = Vec::with_capacity(name.len());
    let mut last_slash = false;
    for mut c in name.bytes() {
        if c == b'\\' {
            c = b'/';
        }
        if c == b'/' {
            if last_slash {
                continue;
            }
            last_slash = true;
        } else {
            last_slash = false;
        }
        n.push(c.to_ascii_lowercase());
    }
    crate::xxhash::xxh3_64(&n)
}

impl Pak {
    pub fn open(path: &Path) -> Result<Pak> {
        let mut f = std::fs::File::open(path).map_err(io)?;
        let len = f.metadata().map_err(io)?.len();
        if len <= FOOTER_SIZE + 8 {
            return Err(bad("pak too short"));
        }
        f.seek(SeekFrom::Start(len - FOOTER_SIZE)).map_err(io)?;
        let mut footer = [0u8; 16];
        f.read_exact(&mut footer).map_err(io)?;
        if footer[..4] != SIGNATURE {
            // (a .pak appended to an executable is not looked for)
            return Err(bad("pak signature"));
        }
        if u16::from_le_bytes([footer[4], footer[5]]) != 1 {
            return Err(bad("pak version"));
        }
        let flags = u16::from_le_bytes([footer[6], footer[7]]);
        let mut root_offset = u64::from_le_bytes(footer[8..16].try_into().unwrap());
        let relative = flags & 0x08 != 0;
        if relative {
            root_offset = (len - FOOTER_SIZE).wrapping_add(root_offset);
        }
        if flags & 0x02 != 0 {
            return Err(bad("encrypted pak index"));
        }
        // the whole file from the root index on (the index trees live at the end)
        let mut all = Vec::new();
        f.seek(SeekFrom::Start(0)).map_err(io)?;
        f.read_to_end(&mut all).map_err(io)?;
        let deflated = flags & 0x01 != 0;
        let mut pak = Pak { path: path.to_path_buf(), mount_point: String::new(), hashed: flags & 0x04 != 0, root: Vec::new() };
        pak.root = pak.read_index(&all, root_offset as usize, true, deflated, relative, 0)?;
        Ok(pak)
    }

    fn read_index(&mut self, all: &[u8], at: usize, root: bool, deflated: bool, relative: bool, depth: u32) -> Result<Vec<Item>> {
        if depth >= 32 {
            return Err(bad("pak directories too deep"));
        }
        let inflated;
        let data: &[u8] = if deflated {
            inflated = miniz_oxide::inflate::decompress_to_vec(all.get(at..).ok_or(bad("pak: unexpected end"))?).map_err(|_| bad("pak index deflate"))?;
            &inflated
        } else {
            all.get(at..).ok_or(bad("pak: unexpected end"))?
        };
        let mut c = Cur { d: data, p: 0 };
        if root {
            let n = c.var_u32()? as usize;
            let mut m = String::from_utf8_lossy(c.bytes(n)?).into_owned();
            if !m.is_empty() && !m.ends_with('/') && !m.ends_with('\\') {
                m.push('/');
            }
            self.mount_point = m;
        }
        let count = c.var_u32()? as usize;
        let mut items = Vec::with_capacity(count.min(1 << 20));
        for _ in 0..count {
            let flags = c.var_u32()?;
            let name = if self.hashed {
                c.bytes(8)?.to_vec()
            } else {
                let n = c.var_u32()? as usize;
                c.bytes(n)?.to_vec()
            };
            let offset = if relative {
                let z = c.var_u64()?;
                let rel = ((z >> 1) as i64) ^ -((z & 1) as i64);
                (at as i64 + rel) as u64
            } else {
                c.var_u64()?
            };
            let (mut size, mut packed_size) = (0, 0);
            if flags & DIRECTORY == 0 {
                size = c.var_u32()?;
                if flags & 0xF00 != 0 {
                    packed_size = c.var_u32()?;
                }
            }
            items.push(Item { name, flags, offset, size, packed_size, children: Vec::new() });
        }
        for i in 0..items.len() {
            if items[i].flags & DIRECTORY != 0 {
                let off = items[i].offset as usize;
                items[i].children = self.read_index(all, off, false, deflated, relative, depth + 1)?;
            }
        }
        Ok(items)
    }

    /// `GetMountPoint()`: the prefix of the content paths this archive answers for
    pub fn mount_point(&self) -> &str {
        &self.mount_point
    }

    fn find(&self, path: &str) -> Option<&Item> {
        let path = path.trim_start_matches(['/', '\\']);
        if self.hashed {
            let h = file_name_hash(path).to_le_bytes();
            let i = self.root.partition_point(|it| it.name.as_slice() < &h[..]);
            return self.root.get(i).filter(|it| it.name == h);
        }
        let mut items = &self.root;
        let mut parts = path.split(['/', '\\']).filter(|p| !p.is_empty()).peekable();
        while let Some(name) = parts.next() {
            let i = items.partition_point(|it| it.name.as_slice() < name.as_bytes());
            let it = items.get(i).filter(|it| it.name == name.as_bytes())?;
            if parts.peek().is_none() {
                return Some(it);
            }
            items = &it.children;
        }
        None
    }

    pub fn contains(&self, path: &str) -> bool {
        self.find(path).is_some_and(|it| it.flags & DIRECTORY == 0)
    }

    /// `OpenFile()` read whole: the item at `path` (relative to the mount point), unpacked
    pub fn read(&self, path: &str) -> Option<Result<Vec<u8>>> {
        let it = self.find(path)?;
        if it.flags & DIRECTORY != 0 {
            return None;
        }
        Some((|| {
            let mut f = std::fs::File::open(&self.path).map_err(io)?;
            f.seek(SeekFrom::Start(it.offset)).map_err(io)?;
            match (it.flags & 0xF00) >> 8 {
                0 => {
                    let mut v = vec![0; it.size as usize];
                    f.read_exact(&mut v).map_err(io)?;
                    Ok(v)
                }
                1 => {
                    let mut v = vec![0; it.packed_size as usize];
                    f.read_exact(&mut v).map_err(io)?;
                    let mut out = miniz_oxide::inflate::decompress_to_vec(&v).map_err(|_| bad("pak item deflate"))?;
                    out.truncate(it.size as usize);
                    Ok(out)
                }
                _ => Err(bad("pak item compressed with LZ4/LZMA2/Zstd (not supported)")),
            }
        })())
    }

    /// The file paths of a pak with a tree index (none for a hashed one)
    pub fn paths(&self) -> Vec<String> {
        fn walk(v: &[Item], pre: &str, out: &mut Vec<String>) {
            for i in v {
                let n = format!("{pre}{}", String::from_utf8_lossy(&i.name));
                if i.flags & DIRECTORY != 0 {
                    walk(&i.children, &format!("{n}/"), out);
                } else {
                    out.push(n);
                }
            }
        }
        let mut out = Vec::new();
        if !self.hashed {
            walk(&self.root, "", &mut out);
        }
        out
    }

    pub fn file_count(&self) -> usize {
        fn count(v: &[Item]) -> usize {
            v.iter().map(|i| if i.flags & DIRECTORY != 0 { count(&i.children) } else { 1 }).sum()
        }
        count(&self.root)
    }
}
