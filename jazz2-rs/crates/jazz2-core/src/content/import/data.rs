//! JJ2's `Data.j2d` (as `JJ2Data::Open()`): a "PLIB" archive of named, zlib-packed items

/// The items of a `Data.j2d`, by name, or `None` when it is not one
pub fn items(bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let u32_at = |o: usize| bytes.get(o..o + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if u32_at(0)? != 0x4249_4c50 || u32_at(4)? != 0xbeba_adde {
        return None;
    }
    let packed = u32_at(20)? as usize;
    let header = miniz_oxide::inflate::decompress_to_vec_zlib(bytes.get(28..28 + packed)?).ok()?;
    let base = 28 + packed;
    let mut out = Vec::new();
    for entry in header.chunks_exact(52) {
        let name = String::from_utf8_lossy(entry[..32].split(|&b| b == 0).next().unwrap_or(&[])).into_owned();
        let at = |o: usize| u32::from_le_bytes([entry[o], entry[o + 1], entry[o + 2], entry[o + 3]]) as usize;
        let (offset, size) = (at(36), at(44));
        let data = miniz_oxide::inflate::decompress_to_vec_zlib(bytes.get(base + offset..base + offset + size)?).ok()?;
        out.push((name, data));
    }
    Some(out)
}
