//! `JJ2Tileset`: an original `.j2t` tile set, converted to the game's own tile set file in `Cache/Tilesets/`.

use super::{write_image, Block, Writer};
use std::path::Path;

const BLOCK_SIZE: usize = 32;
const IS_32BIT_TILE: u32 = 0x8000_0000;
const MASK_SIZE: usize = BLOCK_SIZE * BLOCK_SIZE / 8;

#[derive(Clone)]
struct Tile {
    image_offset: u32,
    alpha_offset: u32,
    mask_offset: u32,
    image: Vec<u8>,
    mask: [u8; MASK_SIZE],
}

impl Default for Tile {
    fn default() -> Tile {
        Tile { image_offset: 0, alpha_offset: 0, mask_offset: 0, image: vec![0; BLOCK_SIZE * BLOCK_SIZE * 4], mask: [0; MASK_SIZE] }
    }
}

pub struct Tileset {
    pub name: Vec<u8>,
    /// `JJ2Version::BaseGame`: 1024 tiles at most, otherwise 4096
    base_game: bool,
    palette: [u32; 256],
    tiles: Vec<Tile>,
    tile_count: i32,
}

impl Tileset {
    /// `Open(path, strictParser = false)`
    pub fn open(path: &Path) -> Option<Tileset> {
        let data = std::fs::read(path).ok()?;
        Tileset::parse(&data)
    }

    pub fn parse(data: &[u8]) -> Option<Tileset> {
        let mut pos = 180usize;
        let mut header = Block::new(data.get(pos..262)?, 0);
        pos = 262;
        if header.u32() != 0x454C_4954 || header.u32() != 0xAFBE_ADDE {
            return None;
        }
        let name = header.string(32, true);
        let version = header.u16();
        let _recorded_size = header.i32();
        let _crc = header.i32();
        let mut sizes = [0usize; 8];
        for s in sizes.iter_mut() {
            *s = header.i32().max(0) as usize;
        }
        let mut block = |packed: usize, unpacked: usize| {
            let end = pos.saturating_add(packed).min(data.len());
            let b = Block::new(&data[pos.min(end)..end], unpacked);
            pos = end;
            b
        };
        let mut info = block(sizes[0], sizes[1]);
        let mut image = block(sizes[2], sizes[3]);
        let mut alpha = block(sizes[4], sizes[5]);
        let mut mask = block(sizes[6], sizes[7]);

        let mut t = Tileset { name, base_game: version <= 0x200 && version != 0x300, palette: [0; 256], tiles: Vec::new(), tile_count: 0 };
        t.load_metadata(&mut info);
        t.load_image_data(&mut image, &mut alpha);
        t.load_mask_data(&mut mask);
        Some(t)
    }

    fn max_tiles(&self) -> usize {
        if self.base_game {
            1024
        } else {
            4096
        }
    }

    fn load_metadata(&mut self, block: &mut Block) {
        for p in self.palette.iter_mut() {
            let c = block.u32();
            *p = (c & 0x00FF_FFFF) | ((255 - ((c >> 24) & 0xFF)) << 24);
        }
        self.tile_count = block.i32();
        let max = self.max_tiles();
        self.tiles = vec![Tile::default(); max];
        // `Opaque` is not used by the conversion
        for _ in 0..max {
            block.bool();
        }
        block.skip(max);
        for t in self.tiles.iter_mut() {
            t.image_offset = block.u32();
        }
        block.skip(4 * max);
        for t in self.tiles.iter_mut() {
            t.alpha_offset = block.u32();
        }
        block.skip(4 * max);
        for t in self.tiles.iter_mut() {
            t.mask_offset = block.u32();
        }
        block.skip(4 * max);
    }

    fn load_image_data(&mut self, image: &mut Block, alpha: &mut Block) {
        // The buffers carry over from tile to tile, as in the original when a read comes up short
        let mut image_buf = vec![0u8; BLOCK_SIZE * BLOCK_SIZE * 4];
        let mut mask_buf = [0u8; MASK_SIZE];
        for tile in self.tiles.iter_mut() {
            let is32 = tile.image_offset & IS_32BIT_TILE != 0;
            image.seek((tile.image_offset & !IS_32BIT_TILE) as usize);
            if is32 {
                image.raw_into(&mut image_buf);
            } else {
                image.raw_into(&mut image_buf[..BLOCK_SIZE * BLOCK_SIZE]);
            }
            alpha.seek(tile.alpha_offset as usize);
            alpha.raw_into(&mut mask_buf);
            if is32 {
                tile.image.copy_from_slice(&image_buf);
            } else {
                for j in 0..BLOCK_SIZE * BLOCK_SIZE {
                    let mut idx = image_buf[j];
                    if (mask_buf[j / 8] >> (j % 8)) & 1 == 0 {
                        idx = 0;
                    }
                    tile.image[j] = idx;
                }
            }
        }
    }

    fn load_mask_data(&mut self, block: &mut Block) {
        for tile in self.tiles.iter_mut() {
            block.seek(tile.mask_offset as usize);
            block.raw_into(&mut tile.mask);
        }
        // Known bugs in some tile sets
        match &self.name[..] {
            b"Castle 1" | b"Castle 1 Night" => {
                // Spikes with an empty mask
                self.tiles[189].mask = self.tiles[184].mask;
            }
            b"Inferno Night" => {
                // Solid tiles with an empty mask
                for i in [142, 143, 146, 152, 153, 156] {
                    self.tiles[i].mask = [0xFF; MASK_SIZE];
                }
            }
            b"Town House 1" | b"Town House 2" => {
                // Vine/chain with an empty mask
                for i in 826..=829 {
                    let mask = &mut self.tiles[i].mask;
                    if mask.iter().all(|&p| p == 0) {
                        for y in 6..9 {
                            for x in 0..BLOCK_SIZE / 8 {
                                mask[y * (BLOCK_SIZE / 8) + x] = 0xFF;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn tile(&self, i: usize) -> Tile {
        self.tiles.get(i).cloned().unwrap_or_default()
    }

    /// `Convert()`: the converted file
    pub fn convert(&self) -> Vec<u8> {
        const MAX_TEXTURE_SIZE: i64 = 1024;
        let tile_count = self.tile_count.max(0) as i64;
        let bs = BLOCK_SIZE as i64;
        let mut tiles_per_row = (MAX_TEXTURE_SIZE / bs).max(1);
        let mut best = i64::MAX;
        for columns in 1..=tile_count {
            let w = columns * bs;
            let h = ((tile_count - 1) / columns + 1) * bs;
            if w > MAX_TEXTURE_SIZE || h > MAX_TEXTURE_SIZE {
                continue;
            }
            let (mut pw, mut ph) = (1i64, 1i64);
            while pw < w {
                pw <<= 1;
            }
            while ph < h {
                ph <<= 1;
            }
            let empty = columns * ((tile_count - 1) / columns + 1) - tile_count;
            let cost = pw * ph * 1024 + empty;
            if cost < best {
                best = cost;
                tiles_per_row = columns;
            }
        }
        let width = (tiles_per_row * bs) as usize;
        let height = if tile_count > 0 { (((tile_count - 1) / tiles_per_row + 1) * bs) as usize } else { bs as usize };
        let tile_count = tile_count as usize;
        let tiles_per_row = tiles_per_row as usize;

        let mut so = Writer::default();
        so.u64(0xB8EF_8498_E2BF_BBEF);
        so.u16(0x208F);
        so.u8(2);
        so.u8(0x20 | 0x40);
        let any32 = (0..tile_count).any(|i| self.tile(i).image_offset & IS_32BIT_TILE != 0);
        let channels = if any32 { 4 } else { 1 };
        so.u8(channels as u8);
        so.u32(width as u32);
        so.u32(height as u32);
        so.u16(tile_count as u16);

        let mut co = Writer::default();
        let mut palette = self.palette;
        if !palette[1..].iter().any(|&p| p & 0xFF00_0000 != 0) {
            for p in palette[1..].iter_mut() {
                *p |= 0xFF00_0000;
            }
        }
        palette[0] = 0;
        for p in palette {
            co.u32(p);
        }
        for i in 0..tile_count.div_ceil(8) {
            let mut agg = 0u8;
            for j in 0..(tile_count - i * 8).min(8) {
                if self.tile(i * 8 + j).image_offset & IS_32BIT_TILE != 0 {
                    agg |= 1 << j;
                }
            }
            co.u8(agg);
        }
        co.u32((tile_count * MASK_SIZE) as u32);
        for i in 0..tile_count {
            co.bytes(&self.tile(i).mask);
        }
        let packed = miniz_oxide::deflate::compress_to_vec(&co.data, 9);
        so.i32(packed.len() as i32);
        so.bytes(&packed);

        let mut pixels = vec![0u8; width * height * channels];
        for i in 0..tile_count {
            let tile = self.tile(i);
            let ox = (i % tiles_per_row) * BLOCK_SIZE;
            let oy = (i / tiles_per_row) * BLOCK_SIZE;
            for y in 0..BLOCK_SIZE {
                for x in 0..BLOCK_SIZE {
                    let p = width * (oy + y) + ox + x;
                    if tile.image_offset & IS_32BIT_TILE != 0 {
                        let s = (y * BLOCK_SIZE + x) * 4;
                        pixels[p * 4..p * 4 + 4].copy_from_slice(&tile.image[s..s + 4]);
                    } else if channels == 1 {
                        pixels[p] = tile.image[y * BLOCK_SIZE + x];
                    } else {
                        let s = tile.image[y * BLOCK_SIZE + x];
                        pixels[p * 4..p * 4 + 4].copy_from_slice(&[s, s, s, if s == 0 { 0 } else { 255 }]);
                    }
                }
            }
        }
        write_image(&mut so, &pixels, width, height, channels);
        so.data
    }
}

/// Converts `src` (a `.j2t`) into `target` (`Cache/Tilesets/<name>.j2t`)
pub fn convert_file(src: &Path, target: &Path) -> Result<(), String> {
    let t = Tileset::open(src).ok_or_else(|| format!("cannot read tile set {}", src.display()))?;
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(target, t.convert()).map_err(|e| format!("{}: {e}", target.display()))
}

/// Splits a converted tile set file into (the header, the inflated palette/mask section, the image stream),
/// for comparing two conversions whose deflate output differs but means the same
pub fn split_converted(data: &[u8]) -> Option<(&[u8], Vec<u8>, &[u8])> {
    let head = data.get(..23)?;
    let n = i32::from_le_bytes(data.get(23..27)?.try_into().ok()?) as usize;
    let packed = data.get(27..27 + n)?;
    let inflated = miniz_oxide::inflate::decompress_to_vec(packed).ok()?;
    Some((head, inflated, &data[27 + n..]))
}
