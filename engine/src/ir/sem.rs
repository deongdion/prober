//! What each Dalvik instruction reads, writes, and does to control flow.
//!
//! Registers are tracked one slot at a time: a wide (long or double) operand `vN` is the
//! pair `vN`, `vN+1`. The result of an invoke or `filled-new-array`, read by the next
//! `move-result*`, lives in an extra pseudo-register numbered `registers` (one past the
//! method's last register).

use crate::dex::insn::Insn;

/// How control leaves an instruction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Continues with the next instruction.
    Next,
    /// `goto`: jumps to its target only.
    Goto,
    /// `if-*`: its target or the next instruction.
    If,
    /// `packed-switch`, `sparse-switch`: the payload's targets or the next instruction.
    Switch,
    /// `return*`: leaves the method.
    Return,
    /// `throw`: leaves through a handler or the method.
    Throw,
}

/// Registers an instruction reads and writes, in operand order. Buffers are reused.
#[derive(Debug, Default, Clone)]
pub struct Effect {
    pub uses: Vec<u32>,
    pub defs: Vec<u32>,
}

/// Whether the instruction can throw (as ART's verifier sees it: a throwing instruction
/// inside a try range has edges to the range's handlers).
pub const fn can_throw(op: u8) -> bool {
    matches!(
        op,
        0x1a..=0x27
            | 0x44..=0x72
            | 0x74..=0x78
            | 0x93
            | 0x94
            | 0x9e
            | 0x9f
            | 0xb3
            | 0xb4
            | 0xbe
            | 0xbf
            | 0xd3
            | 0xd4
            | 0xdb
            | 0xdc
            | 0xfa..=0xff
    )
}

pub const fn flow(op: u8) -> Flow {
    match op {
        0x0e..=0x11 => Flow::Return,
        0x27 => Flow::Throw,
        0x28..=0x2a => Flow::Goto,
        0x2b | 0x2c => Flow::Switch,
        0x32..=0x3d => Flow::If,
        _ => Flow::Next,
    }
}

/// Whether `op` is a defined instruction.
pub const fn is_valid(op: u8) -> bool {
    !matches!(op, 0x3e..=0x43 | 0x73 | 0x79 | 0x7a | 0xe3..=0xf9)
}

/// Fills `e` with the registers `insn` reads and writes; `result` is the result
/// pseudo-register. `false` for an undefined opcode.
pub fn effect(insn: &Insn, result: u32, e: &mut Effect) -> bool {
    e.uses.clear();
    e.defs.clear();
    let r = &insn.regs;
    let (a, b, c) = (r[0], r[1], r[2]);
    let Effect { uses, defs } = e;
    let one = |v: &mut Vec<u32>, x: u32| v.push(x);
    let wide = |v: &mut Vec<u32>, x: u32| {
        v.push(x);
        v.push(x.wrapping_add(1));
    };
    // Operand widths of a unary or binary arithmetic instruction: (dst, src1, src2) wide.
    let arith = |op: u8| -> (bool, bool, bool) {
        match op {
            0x90..=0x9a => (false, false, false),
            0x9b..=0xa2 => (true, true, true),
            // Shifts of a long take an int count.
            0xa3..=0xa5 => (true, true, false),
            0xa6..=0xaa => (false, false, false),
            _ => (true, true, true),
        }
    };
    match insn.opcode {
        0x00 | 0x0e | 0x28..=0x2a => {}
        0x01..=0x03 | 0x07..=0x09 => {
            one(defs, a);
            one(uses, b);
        }
        0x04..=0x06 => {
            wide(defs, a);
            wide(uses, b);
        }
        0x0a | 0x0c => {
            one(defs, a);
            one(uses, result);
        }
        0x0b => {
            wide(defs, a);
            one(uses, result);
        }
        0x0d | 0x12..=0x15 | 0x1a..=0x1c | 0x22 | 0x60 | 0x62..=0x66 | 0xfe | 0xff => one(defs, a),
        0x16..=0x19 | 0x61 => wide(defs, a),
        0x0f
        | 0x11
        | 0x1d
        | 0x1e
        | 0x26
        | 0x27
        | 0x2b
        | 0x2c
        | 0x38..=0x3d
        | 0x67
        | 0x69..=0x6d => one(uses, a),
        0x10 | 0x68 => wide(uses, a),
        0x1f => {
            one(uses, a);
            one(defs, a);
        }
        0x20 | 0x21 | 0x23 | 0x52 | 0x54..=0x58 | 0xd0..=0xe2 => {
            one(defs, a);
            one(uses, b);
        }
        0x53 => {
            wide(defs, a);
            one(uses, b);
        }
        0x24 | 0x25 | 0x6e..=0x72 | 0x74..=0x78 | 0xfa..=0xfd => {
            match insn.range {
                Some((first, n)) => uses.extend((0..n as u32).map(|k| first.wrapping_add(k))),
                None => uses.extend_from_slice(insn.regs()),
            }
            one(defs, result);
        }
        0x2d | 0x2e => {
            one(defs, a);
            one(uses, b);
            one(uses, c);
        }
        0x2f..=0x31 => {
            one(defs, a);
            wide(uses, b);
            wide(uses, c);
        }
        0x32..=0x37 => {
            one(uses, a);
            one(uses, b);
        }
        0x44 | 0x46..=0x4a => {
            one(defs, a);
            one(uses, b);
            one(uses, c);
        }
        0x45 => {
            wide(defs, a);
            one(uses, b);
            one(uses, c);
        }
        0x4b | 0x4d..=0x51 => {
            one(uses, a);
            one(uses, b);
            one(uses, c);
        }
        0x4c => {
            wide(uses, a);
            one(uses, b);
            one(uses, c);
        }
        0x59 | 0x5b..=0x5f => {
            one(uses, a);
            one(uses, b);
        }
        0x5a => {
            wide(uses, a);
            one(uses, b);
        }
        op @ 0x7b..=0x8f => {
            // (dst wide, src wide)
            let (dw, sw) = match op {
                0x7d | 0x7e | 0x80 | 0x86 | 0x8b => (true, true),
                0x81 | 0x83 | 0x88 | 0x89 => (true, false),
                0x84 | 0x85 | 0x8a | 0x8c => (false, true),
                _ => (false, false),
            };
            if dw {
                wide(defs, a)
            } else {
                one(defs, a)
            }
            if sw { wide(uses, b) } else { one(uses, b) }
        }
        op @ 0x90..=0xaf => {
            let (dw, w1, w2) = arith(op);
            if dw {
                wide(defs, a)
            } else {
                one(defs, a)
            }
            if w1 {
                wide(uses, b)
            } else {
                one(uses, b)
            }
            if w2 { wide(uses, c) } else { one(uses, c) }
        }
        op @ 0xb0..=0xcf => {
            // `op/2addr vA, vB` is `op vA, vA, vB`.
            let (dw, w1, w2) = arith(op - 0x20);
            if w1 {
                wide(uses, a)
            } else {
                one(uses, a)
            }
            if w2 {
                wide(uses, b)
            } else {
                one(uses, b)
            }
            if dw { wide(defs, a) } else { one(defs, a) }
        }
        _ => return false,
    }
    true
}
