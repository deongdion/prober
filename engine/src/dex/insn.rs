//! Instruction decoding over a code item's `insns` array.

use super::{
    opcode::{Format, OPCODES, OpInfo},
    reader::{ReadError, ReadResult},
};
use crate::DexErrorKind;

/// A decoded instruction. Operand fields are filled according to the opcode's format.
#[derive(Debug, Clone, Copy)]
pub struct Insn {
    /// Offset in code units from the start of `insns`.
    pub offset: u32,
    pub opcode: u8,
    /// Registers in operand order (A, B, C for fixed formats; argument list for 35c/45cc).
    pub regs: [u32; 5],
    pub reg_count: u8,
    /// First register and count for range formats (3rc/4rcc).
    pub range: Option<(u32, u16)>,
    pub literal: i64,
    pub index: u32,
    /// Proto index for invoke-polymorphic.
    pub index2: u32,
    /// Relative branch/payload offset in code units.
    pub target: i32,
}

impl Insn {
    pub fn info(&self) -> &'static OpInfo {
        &OPCODES[self.opcode as usize]
    }

    pub fn regs(&self) -> &[u32] {
        &self.regs[..self.reg_count as usize]
    }

    /// Absolute target offset for branches and payload references.
    pub fn target_offset(&self) -> u32 {
        (self.offset as i64 + self.target as i64) as u32
    }
}

/// Switch / array payload pseudo-instructions.
#[derive(Debug, Clone)]
pub enum Payload<'a> {
    PackedSwitch {
        first_key: i32,
        targets: Vec<i32>,
    },
    SparseSwitch {
        keys: Vec<i32>,
        targets: Vec<i32>,
    },
    FillArrayData {
        element_width: u16,
        count: u32,
        data: &'a [u8],
    },
}

pub const PACKED_SWITCH_IDENT: u16 = 0x0100;
pub const SPARSE_SWITCH_IDENT: u16 = 0x0200;
pub const FILL_ARRAY_IDENT: u16 = 0x0300;

/// View over the raw `insns` bytes of a code item.
#[derive(Clone, Copy)]
pub struct Insns<'a> {
    /// Raw little-endian code units.
    pub bytes: &'a [u8],
    /// File offset of `bytes`, for error reporting.
    pub file_offset: usize,
}

impl<'a> Insns<'a> {
    pub fn len_units(&self) -> u32 {
        (self.bytes.len() / 2) as u32
    }

    #[inline]
    fn unit(&self, at: u32) -> ReadResult<u16> {
        let i = at as usize * 2;
        self.bytes
            .get(i..i + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .ok_or(ReadError {
                offset: self.file_offset + i,
                kind: DexErrorKind::Truncated,
            })
    }

    fn err(&self, at: u32, kind: DexErrorKind) -> ReadError {
        ReadError {
            offset: self.file_offset + at as usize * 2,
            kind,
        }
    }

    /// Size in code units of the payload starting at `at`, if one starts there.
    pub fn payload_units(&self, at: u32) -> ReadResult<Option<u32>> {
        let u = self.unit(at)?;
        Ok(match u {
            PACKED_SWITCH_IDENT => Some(self.unit(at + 1)? as u32 * 2 + 4),
            SPARSE_SWITCH_IDENT => Some(self.unit(at + 1)? as u32 * 4 + 2),
            FILL_ARRAY_IDENT => {
                let width = self.unit(at + 1)? as u64;
                let count = self.unit(at + 2)? as u64 | (self.unit(at + 3)? as u64) << 16;
                Some(((width * count).div_ceil(2) + 4) as u32)
            }
            _ => None,
        })
    }

    /// Decodes the payload at an absolute code-unit offset.
    pub fn payload(&self, at: u32) -> ReadResult<Payload<'a>> {
        let i32_at = |p: u32| -> ReadResult<i32> {
            Ok((self.unit(p)? as u32 | (self.unit(p + 1)? as u32) << 16) as i32)
        };
        match self.unit(at)? {
            PACKED_SWITCH_IDENT => {
                let size = self.unit(at + 1)? as u32;
                let first_key = i32_at(at + 2)?;
                let targets = (0..size)
                    .map(|k| i32_at(at + 4 + k * 2))
                    .collect::<ReadResult<_>>()?;
                Ok(Payload::PackedSwitch { first_key, targets })
            }
            SPARSE_SWITCH_IDENT => {
                let size = self.unit(at + 1)? as u32;
                let keys = (0..size)
                    .map(|k| i32_at(at + 2 + k * 2))
                    .collect::<ReadResult<_>>()?;
                let targets = (0..size)
                    .map(|k| i32_at(at + 2 + size * 2 + k * 2))
                    .collect::<ReadResult<_>>()?;
                Ok(Payload::SparseSwitch { keys, targets })
            }
            FILL_ARRAY_IDENT => {
                let element_width = self.unit(at + 1)?;
                let count = i32_at(at + 2)? as u32;
                let start = (at as usize + 4) * 2;
                let len = element_width as usize * count as usize;
                let data = self
                    .bytes
                    .get(start..start + len)
                    .ok_or_else(|| self.err(at, DexErrorKind::BadPayload))?;
                Ok(Payload::FillArrayData {
                    element_width,
                    count,
                    data,
                })
            }
            _ => Err(self.err(at, DexErrorKind::BadPayload)),
        }
    }

    /// Decodes the instruction at `at`.
    pub fn decode(&self, at: u32) -> ReadResult<Insn> {
        let u0 = self.unit(at)?;
        let opcode = (u0 & 0xff) as u8;
        let info = &OPCODES[opcode as usize];
        let aa = (u0 >> 8) as u32;
        let a4 = ((u0 >> 8) & 0xf) as u32;
        let b4 = (u0 >> 12) as u32;
        let mut insn = Insn {
            offset: at,
            opcode,
            regs: [0; 5],
            reg_count: 0,
            range: None,
            literal: 0,
            index: 0,
            index2: 0,
            target: 0,
        };
        let u = |k: u32| self.unit(at + k);
        let u32_from = |k: u32| -> ReadResult<u32> { Ok(u(k)? as u32 | (u(k + 1)? as u32) << 16) };
        let set = |insn: &mut Insn, regs: &[u32]| {
            insn.regs[..regs.len()].copy_from_slice(regs);
            insn.reg_count = regs.len() as u8;
        };
        match info.format {
            Format::F10x => {}
            Format::F12x => set(&mut insn, &[a4, b4]),
            Format::F11n => {
                set(&mut insn, &[a4]);
                insn.literal = (((u0 >> 12) as i8) << 4 >> 4) as i64;
            }
            Format::F11x => set(&mut insn, &[aa]),
            Format::F10t => insn.target = (aa as u8) as i8 as i32,
            Format::F20t => insn.target = u(1)? as i16 as i32,
            Format::F22x => set(&mut insn, &[aa, u(1)? as u32]),
            Format::F21t => {
                set(&mut insn, &[aa]);
                insn.target = u(1)? as i16 as i32;
            }
            Format::F21s => {
                set(&mut insn, &[aa]);
                insn.literal = u(1)? as i16 as i64;
            }
            Format::F21h => {
                set(&mut insn, &[aa]);
                let v = u(1)? as i16 as i64;
                // const/high16 shifts by 16, const-wide/high16 by 48.
                insn.literal = if opcode == 0x15 { v << 16 } else { v << 48 };
            }
            Format::F21c => {
                set(&mut insn, &[aa]);
                insn.index = u(1)? as u32;
            }
            Format::F23x => {
                let u1 = u(1)?;
                set(&mut insn, &[aa, (u1 & 0xff) as u32, (u1 >> 8) as u32]);
            }
            Format::F22b => {
                let u1 = u(1)?;
                set(&mut insn, &[aa, (u1 & 0xff) as u32]);
                insn.literal = (u1 >> 8) as u8 as i8 as i64;
            }
            Format::F22t => {
                set(&mut insn, &[a4, b4]);
                insn.target = u(1)? as i16 as i32;
            }
            Format::F22s => {
                set(&mut insn, &[a4, b4]);
                insn.literal = u(1)? as i16 as i64;
            }
            Format::F22c => {
                set(&mut insn, &[a4, b4]);
                insn.index = u(1)? as u32;
            }
            Format::F30t => insn.target = u32_from(1)? as i32,
            Format::F32x => set(&mut insn, &[u(1)? as u32, u(2)? as u32]),
            Format::F31i => {
                set(&mut insn, &[aa]);
                let v = u32_from(1)? as i32 as i64;
                insn.literal = v;
            }
            Format::F31t => {
                set(&mut insn, &[aa]);
                insn.target = u32_from(1)? as i32;
            }
            Format::F31c => {
                set(&mut insn, &[aa]);
                insn.index = u32_from(1)?;
            }
            Format::F35c | Format::F45cc => {
                let count = b4.min(5) as usize;
                insn.index = u(1)? as u32;
                let u2 = u(2)? as u32;
                let all = [u2 & 0xf, (u2 >> 4) & 0xf, (u2 >> 8) & 0xf, u2 >> 12, a4];
                set(&mut insn, &all[..count]);
                if info.format == Format::F45cc {
                    insn.index2 = u(3)? as u32;
                }
            }
            Format::F3rc | Format::F4rcc => {
                insn.index = u(1)? as u32;
                insn.range = Some((u(2)? as u32, aa as u16));
                if info.format == Format::F4rcc {
                    insn.index2 = u(3)? as u32;
                }
            }
            Format::F51l => {
                set(&mut insn, &[aa]);
                let lo = u32_from(1)? as u64;
                let hi = u32_from(3)? as u64;
                insn.literal = (lo | hi << 32) as i64;
            }
        }
        Ok(insn)
    }

    /// Linear sweep: every instruction and payload, in order.
    pub fn iter(&self) -> InsnIter<'a> {
        InsnIter {
            insns: *self,
            at: 0,
        }
    }
}

/// Item produced by a linear sweep.
pub enum Item {
    Insn(Insn),
    /// Payload start offset and size in code units.
    Payload(u32, u32),
}

pub struct InsnIter<'a> {
    insns: Insns<'a>,
    at: u32,
}

impl Iterator for InsnIter<'_> {
    type Item = ReadResult<Item>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.insns.len_units() {
            return None;
        }
        let at = self.at;
        let r = (|| {
            if let Some(n) = self.insns.payload_units(at)? {
                self.at = at + n;
                return Ok(Item::Payload(at, n));
            }
            let insn = self.insns.decode(at)?;
            self.at = at + insn.info().format.units();
            Ok(Item::Insn(insn))
        })();
        if r.is_err() {
            // Stop after the first malformed unit.
            self.at = u32::MAX;
        }
        Some(r)
    }
}
