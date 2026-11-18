//! `encoded_value` / `encoded_array` decoding (static field initial values, annotations).

use super::reader::{Cursor, ReadError, ReadResult};
use crate::DexErrorKind;

#[derive(Debug, Clone)]
pub enum EncodedValue {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    MethodType(u32),
    MethodHandle(u32),
    String(u32),
    Type(u32),
    Field(u32),
    Method(u32),
    Enum(u32),
    Array(Vec<EncodedValue>),
    Annotation {
        type_: u32,
        elements: Vec<(u32, EncodedValue)>,
    },
    Null,
    Boolean(bool),
}

fn read_sized(c: &mut Cursor, n: usize) -> ReadResult<u64> {
    let b = c.bytes(n)?;
    Ok(b.iter().rev().fold(0u64, |acc, &x| (acc << 8) | x as u64))
}

fn sign_extend(v: u64, n: usize) -> i64 {
    let shift = 64 - n * 8;
    ((v << shift) as i64) >> shift
}

/// Reads one encoded value.
pub fn read_value(c: &mut Cursor) -> ReadResult<EncodedValue> {
    let start = c.pos;
    let head = c.u8()?;
    let arg = (head >> 5) as usize;
    let n = arg + 1;
    let bad = || ReadError {
        offset: start,
        kind: DexErrorKind::BadEncodedValue,
    };
    Ok(match head & 0x1f {
        0x00 => EncodedValue::Byte(sign_extend(read_sized(c, n)?, n) as i8),
        0x02 => EncodedValue::Short(sign_extend(read_sized(c, n)?, n) as i16),
        0x03 => EncodedValue::Char(read_sized(c, n)? as u16),
        0x04 => EncodedValue::Int(sign_extend(read_sized(c, n)?, n) as i32),
        0x06 => EncodedValue::Long(sign_extend(read_sized(c, n)?, n)),
        // Floating point values are zero-extended to the right.
        0x10 => EncodedValue::Float(f32::from_bits(
            (read_sized(c, n)? << ((4 - n.min(4)) * 8)) as u32,
        )),
        0x11 => EncodedValue::Double(f64::from_bits(read_sized(c, n)? << ((8 - n) * 8))),
        0x15 => EncodedValue::MethodType(read_sized(c, n)? as u32),
        0x16 => EncodedValue::MethodHandle(read_sized(c, n)? as u32),
        0x17 => EncodedValue::String(read_sized(c, n)? as u32),
        0x18 => EncodedValue::Type(read_sized(c, n)? as u32),
        0x19 => EncodedValue::Field(read_sized(c, n)? as u32),
        0x1a => EncodedValue::Method(read_sized(c, n)? as u32),
        0x1b => EncodedValue::Enum(read_sized(c, n)? as u32),
        0x1c => EncodedValue::Array(read_array_body(c)?),
        0x1d => {
            let (type_, elements) = read_annotation_body(c)?;
            EncodedValue::Annotation { type_, elements }
        }
        0x1e => EncodedValue::Null,
        0x1f => EncodedValue::Boolean(arg != 0),
        _ => return Err(bad()),
    })
}

pub fn read_array_body(c: &mut Cursor) -> ReadResult<Vec<EncodedValue>> {
    let size = c.uleb128()?;
    (0..size).map(|_| read_value(c)).collect()
}

pub fn read_annotation_body(c: &mut Cursor) -> ReadResult<(u32, Vec<(u32, EncodedValue)>)> {
    let type_ = c.uleb128()?;
    let size = c.uleb128()?;
    let elements = (0..size)
        .map(|_| Ok((c.uleb128()?, read_value(c)?)))
        .collect::<ReadResult<_>>()?;
    Ok((type_, elements))
}
