//! Tunnel mouth geometry model.
//!
//! Every tunnel mouth gets the fixed bevel (BEVELS[0]). The model looks at
//! the mask around a mouth and says whether JJ2 still needs a bigger one
//! (BEVELS[1..]) to get in the way JJ1 does. It never makes a bevel
//! smaller than the fixed one.
//!
//! Input: a window of WIN x WIN blocks of 4x4 pixels around the mouth,
//! mirrored so the tunnel goes to the right, 1 bit a block (solid when
//! half or more of its pixels are). Output: the bevel index.
//!
//! Two passes: a detector picks the bevel, then a safety model per bigger
//! bevel may step it down where it would break an entry the fixed one
//! has (Models::choose).
//!
//! The weights (geom-model.txt) are made by the geomodel tool
//! (crates/jj1geom), which labels mouths by trying them in JJ2. An empty
//! or missing model means the fixed bevel everywhere.

/// (ceiling pixels, floor pixels) cut at the mouth, sloping back to 0
/// over the floor length into the tunnel
pub const BEVELS: [(usize, usize); 4] = [(8, 13), (12, 19), (16, 25), (20, 31)];

/// window size in 4-pixel blocks (64 pixels). A second layer of 2-pixel
/// blocks was tried (2026-12-25): worse on held-out levels (70% against
/// 77%), too many inputs for 2678 mouths.
pub const WIN: usize = 16;
/// the block sizes of the layers
const LAYERS: [i32; 1] = [4];
pub const INPUTS: usize = LAYERS.len() * WIN * WIN;

/// The window around a mouth: face column `x` (first tunnel column),
/// opening rows y0..y1, `d` the inward direction (+1 right, -1 left).
/// Bits row-major, block (0, 0) top-left; the face sits at column WIN/2.
pub fn window(solid: &[bool], w: usize, h: usize, x: usize, y0: usize, y1: usize, d: i32) -> [u8; INPUTS / 8] {
    let mut out = [0u8; INPUTS / 8];
    for (layer, bs) in LAYERS.into_iter().enumerate() {
        let cy = (y0 + y1) as i32 / 2 - WIN as i32 / 2 * bs;
        for by in 0..WIN {
            for bx in 0..WIN {
                let mut n = 0;
                for py in 0..bs {
                    for px in 0..bs {
                        // column offset from the face, inward positive
                        let off = (bx as i32 - WIN as i32 / 2) * bs + px;
                        let sx = x as i32 + d * off;
                        let sy = cy + by as i32 * bs + py;
                        let s = sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 || solid[sy as usize * w + sx as usize];
                        n += s as usize;
                    }
                }
                if 2 * n >= (bs * bs) as usize {
                    let i = layer * WIN * WIN + by * WIN + bx;
                    out[i / 8] |= 1 << (i % 8);
                }
            }
        }
    }
    out
}

pub fn hex(win: &[u8]) -> String {
    win.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<[u8; INPUTS / 8]> {
    let mut out = [0u8; INPUTS / 8];
    if s.len() != INPUTS / 4 {
        return None;
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// inputs as +1 (solid) / -1 (open)
pub fn inputs(win: &[u8]) -> Vec<f32> {
    (0..INPUTS).map(|i| if win[i / 8] >> (i % 8) & 1 != 0 { 1.0 } else { -1.0 }).collect()
}

/// One hidden layer, tanh, softmax over the bevel indexes.
#[derive(Clone)]
pub struct Model {
    pub hidden: usize,
    /// hidden x (INPUTS + 1), bias last
    pub w1: Vec<f32>,
    /// outputs x (hidden + 1), bias last
    pub w2: Vec<f32>,
    /// BEVELS.len() for the detector, 2 (breaks, keeps) for a safety model
    pub outputs: usize,
    /// a bigger bevel only when the model gives the bigger ones together
    /// more than this (0.5: about the most likely)
    pub threshold: f32,
}

impl Model {
    pub fn new(hidden: usize, outputs: usize, seed: u64) -> Model {
        let mut s = seed | 1;
        let mut r = move || {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            ((s >> 40) as f32 / (1u64 << 24) as f32 - 0.5) * 0.2
        };
        Model {
            hidden,
            w1: (0..hidden * (INPUTS + 1)).map(|_| r()).collect(),
            w2: (0..outputs * (hidden + 1)).map(|_| r()).collect(),
            outputs,
            threshold: 0.5,
        }
    }

    /// hidden activations and class probabilities
    pub fn forward(&self, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let n = INPUTS + 1;
        let hid: Vec<f32> = (0..self.hidden)
            .map(|j| {
                let r = &self.w1[j * n..j * n + n];
                (r[INPUTS] + r[..INPUTS].iter().zip(x).map(|(a, b)| a * b).sum::<f32>()).tanh()
            })
            .collect();
        let m = self.hidden + 1;
        let z: Vec<f32> = (0..self.outputs)
            .map(|k| {
                let r = &self.w2[k * m..k * m + m];
                r[self.hidden] + r[..self.hidden].iter().zip(&hid).map(|(a, b)| a * b).sum::<f32>()
            })
            .collect();
        let mx = z.iter().cloned().fold(f32::MIN, f32::max);
        let e: Vec<f32> = z.iter().map(|v| (v - mx).exp()).collect();
        let t: f32 = e.iter().sum();
        (hid, e.iter().map(|v| v / t).collect())
    }

    pub fn predict(&self, win: &[u8]) -> usize {
        let (_, p) = self.forward(&inputs(win));
        if p[1..].iter().sum::<f32>() <= self.threshold {
            return 0;
        }
        (1..p.len()).max_by(|&a, &b| p[a].total_cmp(&p[b])).unwrap_or(0)
    }

    /// "geom-model 1 HIDDEN THRESHOLD OUTPUTS" then w1 and w2, one row a line
    pub fn to_text(&self) -> String {
        let mut s = format!("geom-model 1 {} {} {}\n", self.hidden, self.threshold, self.outputs);
        for row in self.w1.chunks(INPUTS + 1).chain(self.w2.chunks(self.hidden + 1)) {
            let v: Vec<String> = row.iter().map(|f| format!("{f:.5}")).collect();
            s += &v.join(" ");
            s.push('\n');
        }
        s
    }

    pub fn from_text(t: &str) -> Option<Model> {
        let mut lines = t.lines().filter(|l| !l.starts_with('#'));
        let head: Vec<&str> = lines.next()?.split_whitespace().collect();
        if !(3..=5).contains(&head.len()) || head[0] != "geom-model" || head[1] != "1" {
            return None;
        }
        let hidden: usize = head[2].parse().ok()?;
        let threshold: f32 = head.get(3).map_or(Some(0.5), |v| v.parse().ok())?;
        let outputs: usize = head.get(4).map_or(Some(BEVELS.len()), |v| v.parse().ok())?;
        let nums: Vec<f32> = lines.flat_map(|l| l.split_whitespace()).map(|v| v.parse().ok()).collect::<Option<_>>()?;
        let n1 = hidden * (INPUTS + 1);
        if nums.len() != n1 + outputs * (hidden + 1) {
            return None;
        }
        Some(Model { hidden, w1: nums[..n1].to_vec(), w2: nums[n1..].to_vec(), outputs, threshold })
    }

    /// a safety model: the bevel keeps every entry the fixed one has
    pub fn keeps(&self, win: &[u8]) -> bool {
        let (_, p) = self.forward(&inputs(win));
        p[1] > self.threshold
    }
}

/// Two passes: the detector picks a bevel, then the safety model of that
/// bevel (one per bigger bevel) may step it down, down to the fixed one.
pub struct Models {
    pub detect: Model,
    /// safety models for BEVELS[1..], in order
    pub safe: Vec<Model>,
}

impl Models {
    pub fn choose(&self, win: &[u8]) -> usize {
        let mut k = self.detect.predict(win);
        while k > 0 && self.safe.get(k - 1).is_some_and(|m| !m.keeps(win)) {
            k -= 1;
        }
        k
    }

    pub fn to_text(&self) -> String {
        std::iter::once(&self.detect).chain(&self.safe).map(|m| m.to_text()).collect()
    }

    /// the models one after the other, each from its "geom-model" line
    pub fn from_text(t: &str) -> Option<Models> {
        let mut blocks: Vec<String> = Vec::new();
        for l in t.lines() {
            if l.starts_with("geom-model") {
                blocks.push(String::new());
            }
            if let Some(b) = blocks.last_mut() {
                b.push_str(l);
                b.push('\n');
            }
        }
        let mut ms = blocks.iter().map(|b| Model::from_text(b)).collect::<Option<Vec<_>>>()?.into_iter();
        let detect = ms.next()?;
        Some(Models { detect, safe: ms.collect() })
    }
}

/// the shipped models (None until trained)
pub fn shipped() -> Option<Models> {
    Models::from_text(include_str!("geom-model.txt"))
}
