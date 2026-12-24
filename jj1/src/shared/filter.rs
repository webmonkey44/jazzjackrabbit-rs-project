//! Optional colour filters (setup Video: Color Filter), presentation only:
//! the game draws with a 256-colour palette, so a filter only changes the
//! palette's colours on the way to the screen.
//!
//! - protanopia / deuteranopia / tritanopia: colour-blind assists
//!   (daltonize: the colours a viewer with that deficiency cannot tell
//!   apart are simulated in LMS cone space, Vienot / Brettel / Mollon as
//!   in Fidaner et al., and the lost difference is moved into channels
//!   they can see)
//! - grayscale: smooth luminance (Rec. 601 weights)
//! - bw: hard black and white (luminance threshold at half)

/// Accepted filter names (anything else is off)
pub fn norm(v: &str) -> String {
    match v {
        "protanopia" | "deuteranopia" | "tritanopia" | "grayscale" | "bw" => v.into(),
        _ => "off".into(),
    }
}

/// The palette as shown with filter `mode` (0x00RRGGBB entries)
pub fn apply(pal: &[u32; 256], mode: &str) -> [u32; 256] {
    let mut out = *pal;
    if mode == "off" || mode.is_empty() {
        return out;
    }
    for c in out.iter_mut() {
        *c = one(*c, mode);
    }
    out
}

fn one(c: u32, mode: &str) -> u32 {
    let (r, g, b) = ((c >> 16 & 255) as f64, (c >> 8 & 255) as f64, (c & 255) as f64);
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let (r2, g2, b2) = match mode {
        "grayscale" => (y, y, y),
        "bw" => {
            let v = if y >= 127.5 { 255.0 } else { 0.0 };
            (v, v, v)
        }
        "protanopia" | "deuteranopia" | "tritanopia" => {
            let l = 17.8824 * r + 43.5161 * g + 4.11935 * b;
            let m = 3.45565 * r + 27.1554 * g + 3.86714 * b;
            let s = 0.0299566 * r + 0.184309 * g + 1.46709 * b;
            let (l2, m2, s2) = match mode {
                "protanopia" => (2.02344 * m - 2.52581 * s, m, s),
                "deuteranopia" => (l, 0.494207 * l + 1.24827 * s, s),
                _ => (l, m, -0.395913 * l + 0.801109 * m),
            };
            // simulated colour, back to RGB
            let sr = 0.0809444479 * l2 - 0.130504409 * m2 + 0.116721066 * s2;
            let sg = -0.0102485335 * l2 + 0.0540193266 * m2 - 0.113614708 * s2;
            let sb = -0.000365296938 * l2 - 0.00412161469 * m2 + 0.693511405 * s2;
            // what is lost, moved into what is still seen
            let (er, eg, eb) = (r - sr, g - sg, b - sb);
            (r, g + 0.7 * er + eg, b + 0.7 * er + eb)
        }
        _ => (r, g, b),
    };
    let k = |v: f64| v.round().clamp(0.0, 255.0) as u32;
    k(r2) << 16 | k(g2) << 8 | k(b2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters() {
        let mut p = [0u32; 256];
        p[1] = 0xFF0000;
        p[2] = 0x808080;
        p[3] = 0x204060;
        let g = apply(&p, "grayscale");
        assert_eq!(g[1], 0x4C4C4C);
        assert_eq!(g[2], 0x808080);
        let bw = apply(&p, "bw");
        assert_eq!((bw[1], bw[2], bw[3]), (0, 0xFFFFFF, 0));
        // greys stay grey under the assists; off changes nothing
        for m in ["protanopia", "deuteranopia", "tritanopia"] {
            let c = apply(&p, m)[2];
            let (r, g, b) = (c >> 16 & 255, c >> 8 & 255, c & 255);
            assert!(r.abs_diff(0x80) <= 2 && g.abs_diff(0x80) <= 2 && b.abs_diff(0x80) <= 2, "{m} {c:06x}");
        }
        assert_eq!(apply(&p, "off"), p);
        // red and green, alike to a protanope, come apart
        let mut q = [0u32; 256];
        q[1] = 0xC04000;
        q[2] = 0x40A000;
        let a = apply(&q, "protanopia");
        assert_ne!(a[1], q[1]);
    }
}
