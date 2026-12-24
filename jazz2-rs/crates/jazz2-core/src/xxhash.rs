//! XXH3-64 with seed 0 and the default secret (`Death::Cryptography::xxHash3`, Shared/Cryptography/
//! xxHash.cpp, the scalar paths): what `.pak` files with a hashed index key their items by.

const SECRET: [u8; 192] = [
    0xb8, 0xfe, 0x6c, 0x39, 0x23, 0xa4, 0x4b, 0xbe, 0x7c, 0x01, 0x81, 0x2c, 0xf7, 0x21, 0xad, 0x1c, //
    0xde, 0xd4, 0x6d, 0xe9, 0x83, 0x90, 0x97, 0xdb, 0x72, 0x40, 0xa4, 0xa4, 0xb7, 0xb3, 0x67, 0x1f, //
    0xcb, 0x79, 0xe6, 0x4e, 0xcc, 0xc0, 0xe5, 0x78, 0x82, 0x5a, 0xd0, 0x7d, 0xcc, 0xff, 0x72, 0x21, //
    0xb8, 0x08, 0x46, 0x74, 0xf7, 0x43, 0x24, 0x8e, 0xe0, 0x35, 0x90, 0xe6, 0x81, 0x3a, 0x26, 0x4c, //
    0x3c, 0x28, 0x52, 0xbb, 0x91, 0xc3, 0x00, 0xcb, 0x88, 0xd0, 0x65, 0x8b, 0x1b, 0x53, 0x2e, 0xa3, //
    0x71, 0x64, 0x48, 0x97, 0xa2, 0x0d, 0xf9, 0x4e, 0x38, 0x19, 0xef, 0x46, 0xa9, 0xde, 0xac, 0xd8, //
    0xa8, 0xfa, 0x76, 0x3f, 0xe3, 0x9c, 0x34, 0x3f, 0xf9, 0xdc, 0xbb, 0xc7, 0xc7, 0x0b, 0x4f, 0x1d, //
    0x8a, 0x51, 0xe0, 0x4b, 0xcd, 0xb4, 0x59, 0x31, 0xc8, 0x9f, 0x7e, 0xc9, 0xd9, 0x78, 0x73, 0x64, //
    0xea, 0xc5, 0xac, 0x83, 0x34, 0xd3, 0xeb, 0xc3, 0xc5, 0x81, 0xa0, 0xff, 0xfa, 0x13, 0x63, 0xeb, //
    0x17, 0x0d, 0xdd, 0x51, 0xb7, 0xf0, 0xda, 0x49, 0xd3, 0x16, 0x55, 0x26, 0x29, 0xd4, 0x68, 0x9e, //
    0x2b, 0x16, 0xbe, 0x58, 0x7d, 0x47, 0xa1, 0xfc, 0x8f, 0xf8, 0xb8, 0xd1, 0x7a, 0xd0, 0x31, 0xce, //
    0x45, 0xcb, 0x3a, 0x8f, 0x95, 0x16, 0x04, 0x28, 0xaf, 0xd7, 0xfb, 0xca, 0xbb, 0x4b, 0x40, 0x7e, //
];

const P32_1: u64 = 0x9E37_79B1;
const P32_2: u64 = 0x85EB_CA77;
const P32_3: u64 = 0xC2B2_AE3D;
const P64_1: u64 = 0x9E37_79B1_85EB_CA87;
const P64_2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const P64_3: u64 = 0x1656_67B1_9E37_79F9;
const P64_4: u64 = 0x85EB_CA77_C2B2_AE63;
const P64_5: u64 = 0x27D4_EB2F_1656_67C5;
const PRIME_MX1: u64 = 0x1656_6791_9E37_79F9;
const PRIME_MX2: u64 = 0x9FB2_1C65_1E98_DF25;

fn r64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}
fn r32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}
fn xorshift(v: u64, s: u32) -> u64 {
    v ^ (v >> s)
}
fn mul128_fold64(a: u64, b: u64) -> u64 {
    let p = a as u128 * b as u128;
    (p as u64) ^ ((p >> 64) as u64)
}
fn avalanche(h: u64) -> u64 {
    xorshift(xorshift(h, 37).wrapping_mul(PRIME_MX1), 32)
}
fn xxh64_avalanche(mut h: u64) -> u64 {
    h ^= h >> 33;
    h = h.wrapping_mul(P64_2);
    h ^= h >> 29;
    h = h.wrapping_mul(P64_3);
    h ^ (h >> 32)
}
fn rrmxmx(mut h: u64, len: u64) -> u64 {
    h ^= h.rotate_left(49) ^ h.rotate_left(24);
    h = h.wrapping_mul(PRIME_MX2);
    h ^= (h >> 35).wrapping_add(len);
    h = h.wrapping_mul(PRIME_MX2);
    xorshift(h, 28)
}
fn mix16(input: &[u8], at: usize, s: usize) -> u64 {
    mul128_fold64(r64(input, at) ^ r64(&SECRET, s), r64(input, at + 8) ^ r64(&SECRET, s + 8))
}

/// `XXH3_64bits(data)`
pub fn xxh3_64(input: &[u8]) -> u64 {
    let len = input.len();
    let l = len as u64;
    match len {
        0 => xxh64_avalanche(r64(&SECRET, 56) ^ r64(&SECRET, 64)),
        1..=3 => {
            let combined = ((input[0] as u32) << 16) | ((input[len >> 1] as u32) << 24) | input[len - 1] as u32 | ((len as u32) << 8);
            let bitflip = (r32(&SECRET, 0) ^ r32(&SECRET, 4)) as u64;
            xxh64_avalanche(combined as u64 ^ bitflip)
        }
        4..=8 => {
            let (i1, i2) = (r32(input, 0) as u64, r32(input, len - 4) as u64);
            let bitflip = r64(&SECRET, 8) ^ r64(&SECRET, 16);
            rrmxmx((i2.wrapping_add(i1 << 32)) ^ bitflip, l)
        }
        9..=16 => {
            let lo = r64(input, 0) ^ (r64(&SECRET, 24) ^ r64(&SECRET, 32));
            let hi = r64(input, len - 8) ^ (r64(&SECRET, 40) ^ r64(&SECRET, 48));
            avalanche(l.wrapping_add(lo.swap_bytes()).wrapping_add(hi).wrapping_add(mul128_fold64(lo, hi)))
        }
        17..=128 => {
            let mut acc = l.wrapping_mul(P64_1);
            if len > 32 {
                if len > 64 {
                    if len > 96 {
                        acc = acc.wrapping_add(mix16(input, 48, 96)).wrapping_add(mix16(input, len - 64, 112));
                    }
                    acc = acc.wrapping_add(mix16(input, 32, 64)).wrapping_add(mix16(input, len - 48, 80));
                }
                acc = acc.wrapping_add(mix16(input, 16, 32)).wrapping_add(mix16(input, len - 32, 48));
            }
            acc = acc.wrapping_add(mix16(input, 0, 0)).wrapping_add(mix16(input, len - 16, 16));
            avalanche(acc)
        }
        129..=240 => {
            let mut acc = l.wrapping_mul(P64_1);
            for i in 0..8 {
                acc = acc.wrapping_add(mix16(input, 16 * i, 16 * i));
            }
            let mut acc_end = mix16(input, len - 16, 136 - 17);
            acc = avalanche(acc);
            for i in 8..len / 16 {
                acc_end = acc_end.wrapping_add(mix16(input, 16 * i, 16 * (i - 8) + 3));
            }
            avalanche(acc.wrapping_add(acc_end))
        }
        _ => hash_long(input),
    }
}

fn accumulate_512(acc: &mut [u64; 8], input: &[u8], at: usize, s: usize) {
    for lane in 0..8 {
        let v = r64(input, at + lane * 8);
        let key = v ^ r64(&SECRET, s + lane * 8);
        acc[lane ^ 1] = acc[lane ^ 1].wrapping_add(v);
        acc[lane] = ((key & 0xFFFF_FFFF) * (key >> 32)).wrapping_add(acc[lane]);
    }
}

fn hash_long(input: &[u8]) -> u64 {
    const STRIPE: usize = 64;
    const RATE: usize = 8;
    let len = input.len();
    let mut acc = [P32_3, P64_1, P64_2, P64_3, P64_4, P32_2, P64_5, P32_1];
    let stripes_per_block = (SECRET.len() - STRIPE) / RATE;
    let block_len = STRIPE * stripes_per_block;
    let nb_blocks = (len - 1) / block_len;
    let stripes = |acc: &mut [u64; 8], at: usize, n: usize| {
        for k in 0..n {
            accumulate_512(acc, input, at + k * STRIPE, k * RATE);
        }
    };
    for n in 0..nb_blocks {
        stripes(&mut acc, n * block_len, stripes_per_block);
        let s = SECRET.len() - STRIPE;
        for (lane, a) in acc.iter_mut().enumerate() {
            *a = (xorshift(*a, 47) ^ r64(&SECRET, s + lane * 8)).wrapping_mul(P32_1);
        }
    }
    let n = ((len - 1) - block_len * nb_blocks) / STRIPE;
    stripes(&mut acc, nb_blocks * block_len, n);
    accumulate_512(&mut acc, input, len - STRIPE, SECRET.len() - STRIPE - 7);
    let mut r = (len as u64).wrapping_mul(P64_1);
    for i in 0..4 {
        r = r.wrapping_add(mul128_fold64(acc[2 * i] ^ r64(&SECRET, 11 + 16 * i), acc[2 * i + 1] ^ r64(&SECRET, 11 + 16 * i + 8)));
    }
    avalanche(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Vectors from the C++ (tools/xxhash-vectors.cpp): every length path
    #[test]
    fn matches_cpp() {
        let data: Vec<u8> = (0..400u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let got: Vec<u64> = [0usize, 1, 3, 4, 8, 9, 16, 17, 64, 100, 128, 129, 200, 240, 241, 400].iter().map(|&n| xxh3_64(&data[..n])).collect();
        assert_eq!(got, include!("../tests/xxh3.in"));
    }
}
