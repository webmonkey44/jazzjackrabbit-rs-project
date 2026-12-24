//! Reading the game's binary files the way `Death::IO::Stream` does (little-endian values,
//! 7-bit variable-length integers) and inflating `DeflateStream` blocks (raw deflate).

#[derive(Debug)]
pub struct ReadError(pub String);

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReadError {}

pub type Result<T> = std::result::Result<T, ReadError>;

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Reader { data, pos: 0 }
    }

    pub fn position(&self) -> usize {
        self.pos
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(ReadError(format!("unexpected end at {} (wanted {n} bytes)", self.pos)));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    pub fn skip(&mut self, n: usize) -> Result<()> {
        self.bytes(n).map(|_| ())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.bytes(2)?.try_into().unwrap()))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    pub fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_bits(self.u32()?))
    }

    /// `ReadVariableUint32()`: 7 bits a byte, low first; stops at the end of the data as the C++ does
    pub fn var_u32(&mut self) -> Result<u32> {
        let mut result = 0u32;
        let mut shift = 0u32;
        while self.pos < self.data.len() {
            let b = self.u8()?;
            if shift < 32 {
                result |= ((b & 0x7F) as u32) << shift;
            }
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
        }
        Ok(result)
    }

    /// `ReadVariableInt32()`: zigzag
    pub fn var_i32(&mut self) -> Result<i32> {
        let n = self.var_u32()?;
        Ok((n >> 1) as i32 ^ -((n & 1) as i32))
    }

    /// A string with a one-byte length
    pub fn string8(&mut self) -> Result<String> {
        let n = self.u8()? as usize;
        Ok(String::from_utf8_lossy(self.bytes(n)?).into_owned())
    }

    /// A string with a two-byte length
    pub fn string16(&mut self) -> Result<String> {
        let n = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.bytes(n)?).into_owned())
    }

    /// `DeflateStream(stream, size)` (raw inflate): the next `size` bytes, inflated
    pub fn inflate(&mut self, size: usize) -> Result<Vec<u8>> {
        let packed = self.bytes(size)?;
        miniz_oxide::inflate::decompress_to_vec(packed).map_err(|e| ReadError(format!("inflate: {e:?}")))
    }
}
