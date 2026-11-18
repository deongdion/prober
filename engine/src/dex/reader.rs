//! Bounds-checked little-endian reading over dex bytes.

use crate::DexErrorKind;

/// Read failure with the byte offset where it happened.
#[derive(Debug, Clone, Copy)]
pub struct ReadError {
    pub offset: usize,
    pub kind: DexErrorKind,
}

pub type ReadResult<T> = std::result::Result<T, ReadError>;

#[inline]
fn truncated(offset: usize) -> ReadError {
    ReadError {
        offset,
        kind: DexErrorKind::Truncated,
    }
}

#[inline]
pub fn u8_at(data: &[u8], off: usize) -> ReadResult<u8> {
    data.get(off).copied().ok_or_else(|| truncated(off))
}

#[inline]
pub fn u16_at(data: &[u8], off: usize) -> ReadResult<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| truncated(off))
}

#[inline]
pub fn u32_at(data: &[u8], off: usize) -> ReadResult<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| truncated(off))
}

/// Sequential reader.
#[derive(Clone)]
pub struct Cursor<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos }
    }

    #[inline]
    pub fn u8(&mut self) -> ReadResult<u8> {
        let v = u8_at(self.data, self.pos)?;
        self.pos += 1;
        Ok(v)
    }

    #[inline]
    pub fn u16(&mut self) -> ReadResult<u16> {
        let v = u16_at(self.data, self.pos)?;
        self.pos += 2;
        Ok(v)
    }

    #[inline]
    pub fn u32(&mut self) -> ReadResult<u32> {
        let v = u32_at(self.data, self.pos)?;
        self.pos += 4;
        Ok(v)
    }

    #[inline]
    pub fn bytes(&mut self, n: usize) -> ReadResult<&'a [u8]> {
        let s = self
            .data
            .get(self.pos..self.pos + n)
            .ok_or_else(|| truncated(self.pos))?;
        self.pos += n;
        Ok(s)
    }

    #[inline]
    pub fn uleb128(&mut self) -> ReadResult<u32> {
        let start = self.pos;
        let mut result: u32 = 0;
        for i in 0..5 {
            let b = self.u8()?;
            result |= ((b & 0x7f) as u32) << (7 * i);
            if b & 0x80 == 0 {
                return Ok(result);
            }
        }
        Err(ReadError {
            offset: start,
            kind: DexErrorKind::BadLeb128,
        })
    }

    #[inline]
    pub fn sleb128(&mut self) -> ReadResult<i32> {
        let start = self.pos;
        let mut result: i32 = 0;
        for i in 0..5 {
            let b = self.u8()?;
            result |= ((b & 0x7f) as i32) << (7 * i);
            if b & 0x80 == 0 {
                let shift = 7 * (i + 1);
                if shift < 32 && (b & 0x40) != 0 {
                    result |= -1i32 << shift;
                }
                return Ok(result);
            }
        }
        Err(ReadError {
            offset: start,
            kind: DexErrorKind::BadLeb128,
        })
    }
}
