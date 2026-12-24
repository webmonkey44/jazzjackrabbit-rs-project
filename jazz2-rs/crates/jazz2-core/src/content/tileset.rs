//! Tile sets in Resurrection's format (`Cache/Tilesets/<name>.j2t`): `ContentResolver::RequestTileSet()`
//! as a headless build reads it (the palette and collision mask; the image data is for rendering).

use super::stream::{ReadError, Reader, Result};

pub const TILESET_SIGNATURE_1: u64 = 0xB8EF_8498_E2BF_BBEF;
pub const TILESET_SIGNATURE_2: u16 = 0x208F;
pub const TILE_SIZE: usize = 32;

#[derive(Clone, Debug, PartialEq)]
pub struct TileSet {
    pub name: String,
    pub channel_count: u8,
    pub width: u32,
    pub height: u32,
    pub tile_count: u16,
    pub palette: Vec<u32>,
    /// one bit per tile: the tile's image is 32-bit
    pub is_32bit_tile: Vec<u8>,
    /// packed mask, 1 bit per pixel, LSB first, row-major per tile (`TileSet` reads it so)
    pub mask: Vec<u8>,
    /// where the image follows the compressed block in the file (`BuildTilesetDiffuse()` reads it from there)
    pub image_at: usize,
    /// the file it was read from, for its pictures
    pub file: std::path::PathBuf,
    /// `PaletteRemapping` of an extra tile set: the colours its pictures get
    pub remap: Option<Vec<u8>>,
}

impl TileSet {
    /// The whole sheet as palette indices (0 is transparent), `width` x `height`, and the pixels of its 32-bit tiles
    /// (0 elsewhere, empty without such tiles)
    pub fn sheet(&self, file: &[u8]) -> Result<(Vec<u8>, Vec<u32>)> {
        let (w, h, c) = (self.width as usize, self.height as usize, self.channel_count as usize);
        let mut pos = self.image_at;
        let px = super::metadata::read_image(file, &mut pos, w, h, c)?;
        let per_row = (w / TILE_SIZE).max(1);
        let any32 = c >= 4 && self.is_32bit_tile.iter().any(|&b| b != 0);
        let (mut index, mut color) = (vec![0u8; w * h], vec![0u32; if any32 { w * h } else { 0 }]);
        for i in 0..w * h {
            let tile = (i / w / TILE_SIZE) * per_row + (i % w) / TILE_SIZE;
            let p = &px[i * c..i * c + c];
            if any32 && self.is_32bit_tile.get(tile / 8).is_some_and(|b| b & (1 << (tile & 7)) != 0) {
                color[i] = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            } else {
                index[i] = self.remap.as_ref().and_then(|m| m.get(p[0] as usize)).copied().unwrap_or(p[0]);
            }
        }
        Ok((index, color))
    }

    /// The whole sheet as RGBA (`r | g << 8 | b << 16 | a << 24`), `width` x `height`: 8-bit tiles through the
    /// tile set's palette, 32-bit tiles as stored. `file` is the tile set file this was read from.
    pub fn image_rgba(&self, file: &[u8]) -> Result<Vec<u32>> {
        let (w, h, c) = (self.width as usize, self.height as usize, self.channel_count as usize);
        let mut pos = self.image_at;
        let px = super::metadata::read_image(file, &mut pos, w, h, c)?;
        let per_row = (w / TILE_SIZE).max(1);
        let mut out = vec![0u32; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let tile = (y / TILE_SIZE) * per_row + x / TILE_SIZE;
                let is32 = self.is_32bit_tile.get(tile / 8).is_some_and(|b| b & (1 << (tile & 7)) != 0);
                let p = &px[i * c..i * c + c];
                out[i] = if is32 && c >= 4 {
                    u32::from_le_bytes([p[0], p[1], p[2], p[3]])
                } else {
                    // index 0 is transparent
                    if p[0] == 0 { 0 } else { self.palette[p[0] as usize] }
                };
            }
        }
        Ok(out)
    }

    /// Whether pixel (x, y) of tile `tile` is solid (`TileSet::IsTileMaskEmpty` and the collision scans
    /// read the packed mask: tile t's 32 rows of 32 bits follow one another)
    pub fn mask_pixel(&self, tile: u16, x: usize, y: usize) -> bool {
        let bit = (tile as usize * TILE_SIZE + y) * TILE_SIZE + x;
        self.mask.get(bit >> 3).is_some_and(|b| b & (1 << (bit & 7)) != 0)
    }
}

pub fn read_tileset(name: &str, file: &[u8]) -> Result<TileSet> {
    let mut f = Reader::new(file);
    let s1 = f.u64()?;
    let s2 = f.u16()?;
    let version = f.u8()?;
    let _flags = f.u8()?;
    if s1 != TILESET_SIGNATURE_1 || s2 != TILESET_SIGNATURE_2 || version != 2 {
        return Err(ReadError(format!("tile set \"{name}\" has an invalid signature")));
    }
    let channel_count = f.u8()?;
    let width = f.u32()?;
    let height = f.u32()?;
    let tile_count = f.u16()?;
    let packed = f.i32()?;
    let data = f.inflate(packed.max(0) as usize)?;
    let r = &mut Reader::new(&data);
    let palette = (0..256).map(|_| r.u32()).collect::<Result<Vec<_>>>()?;
    let is_32bit_tile = r.bytes((tile_count as usize).div_ceil(8))?.to_vec();
    let mask_size = r.u32()? as usize;
    let mask = r.bytes(mask_size)?.to_vec();
    Ok(TileSet { name: name.to_string(), channel_count, width, height, tile_count, palette, is_32bit_tile, mask, image_at: f.position(), file: Default::default(), remap: None })
}
