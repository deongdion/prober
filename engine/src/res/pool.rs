//! `ResStringPool`: the string table shared by binary XML and resource tables.

use std::borrow::Cow;

pub(crate) fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        d.get(o..o.checked_add(2)?)?.try_into().ok()?,
    ))
}

pub(crate) fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        d.get(o..o.checked_add(4)?)?.try_into().ok()?,
    ))
}

/// Chunk header: type, header size, total size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chunk {
    pub ty: u16,
    pub header: usize,
    pub size: usize,
}

impl Chunk {
    pub fn at(d: &[u8], o: usize) -> Option<Chunk> {
        let c = Chunk {
            ty: u16_at(d, o)?,
            header: u16_at(d, o + 2)? as usize,
            size: u32_at(d, o + 4)? as usize,
        };
        // A chunk must hold its own header and fit in the data.
        (c.header >= 8 && c.size >= c.header && o.checked_add(c.size)? <= d.len()).then_some(c)
    }
}

pub(crate) const STRING_POOL: u16 = 0x0001;
/// Style spans read per string.
pub const MAX_SPANS: usize = 1 << 14;
const UTF8_FLAG: u32 = 0x100;

/// One styled span: tag name (a pool string such as `b` or `font;color=red`) and the
/// first and last UTF-16 unit it covers.
#[derive(Debug, Clone, Copy)]
pub struct Span {
    pub name: u32,
    pub first: u32,
    pub last: u32,
}

/// A string pool, read lazily from the chunk bytes.
#[derive(Default)]
pub struct Pool<'a> {
    data: &'a [u8],
    count: usize,
    style_count: usize,
    utf8: bool,
    strings_start: usize,
    styles_start: usize,
    /// Offset of the offsets array.
    index: usize,
}

impl<'a> Pool<'a> {
    /// Parses the pool chunk at `o` in `d`; `None` if it is not a well-formed pool header.
    pub fn parse(d: &'a [u8], o: usize) -> Option<Pool<'a>> {
        let c = Chunk::at(d, o)?;
        if c.ty != STRING_POOL || c.header < 0x1c {
            return None;
        }
        let data = &d[o..o + c.size];
        let count = u32_at(data, 8)? as usize;
        let style_count = u32_at(data, 12)? as usize;
        let flags = u32_at(data, 16)?;
        Some(Pool {
            data,
            count: count.min(data.len() / 4),
            style_count: style_count.min(data.len() / 4),
            utf8: flags & UTF8_FLAG != 0,
            strings_start: u32_at(data, 20)? as usize,
            styles_start: u32_at(data, 24)? as usize,
            index: c.header,
        })
    }

    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// String `i`; `None` if out of range or malformed.
    pub fn get(&self, i: u32) -> Option<Cow<'a, str>> {
        let i = i as usize;
        if i >= self.count {
            return None;
        }
        let off = u32_at(self.data, self.index + i * 4)? as usize;
        let at = self.strings_start.checked_add(off)?;
        if self.utf8 {
            // UTF-16 length, then UTF-8 length (each 1 or 2 bytes), then the bytes.
            let (_, n1) = len8(self.data, at)?;
            let (len, n2) = len8(self.data, at + n1)?;
            let start = at + n1 + n2;
            let bytes = self.data.get(start..start.checked_add(len)?)?;
            Some(match std::str::from_utf8(bytes) {
                Ok(s) => Cow::Borrowed(s),
                // Modified UTF-8 (surrogate pairs as two 3-byte units) or broken data.
                Err(_) => Cow::Owned(String::from_utf16_lossy(&crate::dex::mutf8::to_utf16(
                    bytes,
                ))),
            })
        } else {
            let (len, n) = len16(self.data, at)?;
            let start = at + n;
            let bytes = self
                .data
                .get(start..start.checked_add(len.checked_mul(2)?)?)?;
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect();
            Some(Cow::Owned(String::from_utf16_lossy(&units)))
        }
    }

    /// Spans of string `i` (only strings below the style count have them), at most
    /// [`MAX_SPANS`].
    pub fn spans(&self, i: u32) -> Vec<Span> {
        let i = i as usize;
        let mut out = Vec::new();
        if i >= self.style_count {
            return out;
        }
        let Some(off) = u32_at(self.data, self.index + (self.count + i) * 4) else {
            return out;
        };
        let mut at = self.styles_start + off as usize;
        while let Some(name) = u32_at(self.data, at) {
            // Each span list ends with 0xffffffff.
            if name == 0xffff_ffff {
                break;
            }
            let (Some(first), Some(last)) = (u32_at(self.data, at + 4), u32_at(self.data, at + 8))
            else {
                break;
            };
            out.push(Span { name, first, last });
            // More spans than a string can have characters is malformed: stop there.
            if out.len() >= MAX_SPANS {
                break;
            }
            at += 12;
        }
        out
    }
}

fn len8(d: &[u8], o: usize) -> Option<(usize, usize)> {
    let b0 = *d.get(o)? as usize;
    if b0 & 0x80 != 0 {
        Some((((b0 & 0x7f) << 8) | *d.get(o + 1)? as usize, 2))
    } else {
        Some((b0, 1))
    }
}

fn len16(d: &[u8], o: usize) -> Option<(usize, usize)> {
    let w0 = u16_at(d, o)? as usize;
    if w0 & 0x8000 != 0 {
        Some((((w0 & 0x7fff) << 16) | u16_at(d, o + 2)? as usize, 4))
    } else {
        Some((w0, 2))
    }
}
