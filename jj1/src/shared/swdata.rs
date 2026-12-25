//! Shareware (v1.0) data files in the layout the v1.3 engine reads.
//!
//! The shareware's levels, tile sets, sprites, sounds and songs are the
//! same files as v1.3's. A few differ in layout; for those the program
//! serves a rebuilt copy (Hle.vfiles) made from the user's own file:
//!
//! - MENU.000: a list of RLE blocks (u16 length, data). v1.3 has 20:
//!   picture set A (palette, two screens), set B (the same for the
//!   holiday season, gE668), the menu palette and screen, the episode
//!   palette and 11 episode pictures. The shareware has 12: set A, the
//!   menu palette and screen, the episode palette and 6 pictures. Set A
//!   stands in for set B and the last picture for the 5 episodes the
//!   shareware does not have (its menu lists 6; they are never shown).

/// The RLE blocks of a block file, or None if it does not parse exactly
fn blocks(d: &[u8]) -> Option<Vec<&[u8]>> {
    let mut v = Vec::new();
    let mut o = 0usize;
    while o < d.len() {
        let n = u16::from_le_bytes([d[o], *d.get(o + 1)?]) as usize;
        v.push(d.get(o..o + 2 + n)?);
        o += 2 + n;
    }
    Some(v)
}

/// Blocks in the shareware's MENU.000
pub const SW_MENU_BLOCKS: usize = 12;

/// MENU.000 in v1.3's layout from the shareware's, None if `d` is not a
/// shareware MENU.000
pub fn menu000(d: &[u8]) -> Option<Vec<u8>> {
    let b = blocks(d)?;
    if b.len() != SW_MENU_BLOCKS {
        return None;
    }
    let mut order: Vec<usize> = vec![0, 1, 2, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    order.extend([11; 5]);
    Some(order.iter().flat_map(|&i| b[i].iter().copied()).collect())
}

/// Whether the game folder holds the shareware's data (its MENU.000)
pub fn is_shareware(game: &std::path::Path) -> bool {
    std::fs::read(game.join("MENU.000")).ok().and_then(|d| blocks(&d).map(|b| b.len() == SW_MENU_BLOCKS)).unwrap_or(false)
}

/// The rebuilt files for a shareware game folder: (name, contents)
pub fn files(game: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut v = Vec::new();
    if let Some(m) = std::fs::read(game.join("MENU.000")).ok().and_then(|d| menu000(&d)) {
        v.push(("MENU.000".to_string(), m));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    /// JAZZ_SW_DIR=/abs/shareware/dir cargo test -p jazz-shared swdata
    #[test]
    fn menu_blocks() {
        let Ok(dir) = std::env::var("JAZZ_SW_DIR") else { return };
        let d = std::fs::read(std::path::Path::new(&dir).join("MENU.000")).unwrap();
        let m = menu000(&d).expect("a shareware MENU.000");
        assert_eq!(blocks(&m).unwrap().len(), 20);
    }
}
