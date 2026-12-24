//! `MemoryStream` reading and writing as the C++ tree does it, with the reader bounds-checked (every read
//! fails cleanly on short or malformed input instead of trusting lengths from the network).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Malformed;

pub type R<T> = Result<T, Malformed>;

#[derive(Default, Clone, Debug)]
pub struct Writer {
    pub buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u8(&mut self, v: u8) -> &mut Self {
        self.buf.push(v);
        self
    }
    pub fn u16(&mut self, v: u16) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn u32(&mut self, v: u32) -> &mut Self {
        self.buf.extend_from_slice(&v.to_le_bytes());
        self
    }
    pub fn i32(&mut self, v: i32) -> &mut Self {
        self.u32(v as u32)
    }
    pub fn f32(&mut self, v: f32) -> &mut Self {
        self.u32(v.to_bits())
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.buf.extend_from_slice(b);
        self
    }
    pub fn var_u32(&mut self, v: u32) -> &mut Self {
        self.var_u64(v as u64)
    }
    pub fn var_u64(&mut self, mut v: u64) -> &mut Self {
        while v >= 0x80 {
            self.buf.push((v as u8) | 0x80);
            v >>= 7;
        }
        self.buf.push(v as u8);
        self
    }
    pub fn var_i32(&mut self, v: i32) -> &mut Self {
        self.var_u32(((v << 1) ^ (v >> 31)) as u32)
    }
    pub fn var_i64(&mut self, v: i64) -> &mut Self {
        self.var_u64(((v << 1) ^ (v >> 63)) as u64)
    }
    /// Length (LEB128) + bytes.
    pub fn str_var(&mut self, s: &[u8]) -> &mut Self {
        self.var_u32(s.len() as u32).bytes(s)
    }
    /// Length (u8) + bytes; longer input is cut at 255.
    pub fn str_u8(&mut self, s: &[u8]) -> &mut Self {
        let s = &s[..s.len().min(255)];
        self.u8(s.len() as u8).bytes(s)
    }
}

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    pub fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }
    pub fn bytes(&mut self, n: usize) -> R<&'a [u8]> {
        if n > self.remaining() {
            return Err(Malformed);
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    pub fn rest(&mut self) -> &'a [u8] {
        let s = &self.data[self.pos..];
        self.pos = self.data.len();
        s
    }
    pub fn u8(&mut self) -> R<u8> {
        Ok(self.bytes(1)?[0])
    }
    pub fn u16(&mut self) -> R<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    pub fn u32(&mut self) -> R<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn i32(&mut self) -> R<i32> {
        Ok(self.u32()? as i32)
    }
    pub fn f32(&mut self) -> R<f32> {
        Ok(f32::from_bits(self.u32()?))
    }
    /// LEB128, at most 10 bytes; anything longer is malformed (the C++ reader would shift past 64 bits).
    pub fn var_u64(&mut self) -> R<u64> {
        let mut v = 0u64;
        for i in 0..10 {
            let b = self.u8()?;
            v |= ((b & 0x7F) as u64) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(Malformed)
    }
    pub fn var_u32(&mut self) -> R<u32> {
        let v = self.var_u64()?;
        u32::try_from(v).map_err(|_| Malformed)
    }
    pub fn var_i32(&mut self) -> R<i32> {
        let n = self.var_u32()?;
        Ok(((n >> 1) as i32) ^ -((n & 1) as i32))
    }
    pub fn var_i64(&mut self) -> R<i64> {
        let n = self.var_u64()?;
        Ok(((n >> 1) as i64) ^ -((n & 1) as i64))
    }
    /// Length (LEB128) + bytes, refused above `max`.
    pub fn str_var(&mut self, max: usize) -> R<&'a [u8]> {
        let n = self.var_u32()? as usize;
        if n > max {
            return Err(Malformed);
        }
        self.bytes(n)
    }
    pub fn str_u8(&mut self) -> R<&'a [u8]> {
        let n = self.u8()? as usize;
        self.bytes(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let mut w = Writer::new();
        w.var_u32(0).var_u32(127).var_u32(128).var_u32(u32::MAX).var_i32(-1).var_i32(i32::MIN).var_i64(-5).u16(0xBEEF).str_var(b"abc");
        assert_eq!(&w.buf[..4], &[0, 0x7F, 0x80, 0x01]);
        let mut r = Reader::new(&w.buf);
        assert_eq!(r.var_u32().unwrap(), 0);
        assert_eq!(r.var_u32().unwrap(), 127);
        assert_eq!(r.var_u32().unwrap(), 128);
        assert_eq!(r.var_u32().unwrap(), u32::MAX);
        assert_eq!(r.var_i32().unwrap(), -1);
        assert_eq!(r.var_i32().unwrap(), i32::MIN);
        assert_eq!(r.var_i64().unwrap(), -5);
        assert_eq!(r.u16().unwrap(), 0xBEEF);
        assert_eq!(r.str_var(8).unwrap(), b"abc");
        assert!(r.at_end());
        assert!(r.u8().is_err());
    }
    #[test]
    fn hostile_input() {
        assert!(Reader::new(&[0xFF; 20]).var_u64().is_err());
        assert!(Reader::new(&[0xFF, 0xFF, 0xFF, 0xFF, 0x7F]).var_u32().is_err()); // > u32
        assert!(Reader::new(&[0x85, 0x01, b'a']).str_var(1000).is_err()); // says 133 bytes, has 1
        assert!(Reader::new(&[10, b'a']).str_var(5).is_err()); // over the cap
    }
}

/// CRC-32 (IEEE, zlib's `crc32()`), as the C++ tree checks assets with.
pub fn crc32(data: &[u8]) -> u32 {
    crc32_update(0, data)
}

pub fn crc32_update(crc: u32, data: &[u8]) -> u32 {
    let mut c = !crc;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

#[cfg(test)]
mod crc_tests {
    #[test]
    fn known() {
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(super::crc32_update(super::crc32(b"1234"), b"56789"), 0xCBF4_3926);
    }
}
