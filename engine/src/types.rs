//! Primitive kinds of SSA values, the first stage of type inference (GUIDE 3.5): each
//! value is an int (or a narrower integer), a boolean, a float, a long, a double, a
//! reference, or the high half of a wide value.
//!
//! Every value starts with all kinds possible. What defines a value and what reads it
//! narrow its set; a move, a phi, or `if-eq`/`if-ne` (whose operands share a type) make
//! two values one class. Constants are literals: `const/4 v0, 0` may be read as `0`,
//! `false`, `0.0f` and `null` in one method, so each read checks the constant's kinds
//! instead of narrowing them. `and`, `or` and `xor` give a boolean of booleans and an int
//! otherwise.
//!
//! Booleans are ints to the VM, both ways: a boolean may be read as an int, and an int as
//! a boolean. Verified apps do both: d8 and R8 write `b ? 1 : 0` as `b`, and Kotlin
//! coroutines keep a boolean in an int field (`I$0`) and pass it back to a boolean
//! parameter as it is. Where the two meet, the class is an int, and the Java text
//! converts (`b ? 1 : 0`, `x != 0`). A reference, a float or a wide value read as anything
//! else is a conflict.

use crate::{
    dex::{DexFile, insn::Insn},
    ir::{
        cfg::Cfg,
        ssa::{Def, Ssa},
    },
};

/// Kinds, as bit sets.
pub mod kind {
    /// int, short, byte or char.
    pub const I: u8 = 1;
    pub const Z: u8 = 2;
    pub const F: u8 = 4;
    pub const J: u8 = 8;
    pub const D: u8 = 16;
    pub const L: u8 = 32;
    /// The high half of a long or double.
    pub const H: u8 = 64;
    pub const ALL: u8 = 127;
    /// What a one-register value without a reference may be.
    pub const NARROW: u8 = I | Z | F;
    pub const WIDE: u8 = J | D;
}

use kind::*;

/// The kind of a type descriptor; `ALL` for `V` (no constraint) and anything unknown.
pub fn of_descriptor(desc: &str) -> u8 {
    desc.bytes().next().map_or(ALL, of_type_char)
}

/// The kind of a type descriptor starting with `c`.
fn of_type_char(c: u8) -> u8 {
    match c {
        b'Z' => Z,
        b'B' | b'C' | b'S' | b'I' => I,
        b'F' => F,
        b'J' => J,
        b'D' => D,
        b'L' | b'[' => L,
        _ => ALL,
    }
}

/// Parameter and return kinds of a method or prototype (no receiver).
#[derive(Debug, Clone, Default)]
pub struct Sig {
    pub params: Vec<u8>,
    pub ret: u8,
}

/// Kinds of the members and types instructions name.
pub trait Lookup {
    /// First character of the field's type descriptor (`I`, `B`, `L`, `[`...); `None`
    /// if the field or its type cannot be read, or the descriptor is empty.
    fn field(&self, idx: u32) -> Option<u8>;
    /// Kinds of method `idx`'s signature, of no more than its first `most` parameters
    /// (an instruction passing `n` registers reads `n + 1`: enough to tell one taking
    /// more than it passes; the method's own signature, all of them).
    fn method(&self, idx: u32, most: usize) -> Option<Sig>;
    /// As [`Lookup::method`], of prototype `idx`.
    fn proto(&self, idx: u32, most: usize) -> Option<Sig>;
    /// Kind of the elements of array type `idx`.
    fn element(&self, idx: u32) -> Option<u8>;
}

/// Kinds of method `idx`'s own signature, written as its code is: every parameter.
pub fn own_sig(dex: &DexFile, idx: u32) -> Option<Sig> {
    Lookup::method(dex, idx, usize::MAX)
}

/// Kinds of the members and types a dex file's instructions name, each read from the
/// first character or two of a descriptor (not going over the rest of it).
impl Lookup for DexFile {
    fn field(&self, idx: u32) -> Option<u8> {
        let f = DexFile::field(self, idx).ok()?;
        self.type_descriptor_byte(f.type_, 0).ok()?
    }
    fn method(&self, idx: u32, most: usize) -> Option<Sig> {
        let m = DexFile::method(self, idx).ok()?;
        Lookup::proto(self, m.proto, most)
    }
    fn proto(&self, idx: u32, most: usize) -> Option<Sig> {
        let p = DexFile::proto(self, idx).ok()?;
        let kind = |t: u32| -> Option<u8> {
            Some(
                self.type_descriptor_byte(t, 0)
                    .ok()?
                    .map_or(ALL, of_type_char),
            )
        };
        let ret = kind(p.return_type)?;
        let mut params = Vec::new();
        for t in self.type_list_head(p.parameters_off, most).ok()? {
            params.push(kind(t)?);
        }
        Some(Sig { params, ret })
    }
    fn element(&self, idx: u32) -> Option<u8> {
        if self.type_descriptor_byte(idx, 0).ok()? != Some(b'[') {
            return None;
        }
        Some(
            self.type_descriptor_byte(idx, 1)
                .ok()?
                .map_or(ALL, of_type_char),
        )
    }
}

/// Where a kind conflict shows: the instruction reading or writing the value, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Conflict {
    pub value: u32,
    pub insn: Option<u32>,
}

#[derive(Debug, Default)]
pub struct Kinds {
    /// Per SSA value, the kinds it may have (a literal: the kinds of the constant).
    pub of: Vec<u8>,
    /// Whether the value is a literal.
    pub literal: Vec<bool>,
    /// Per SSA value, one kind: of those it may have, the one its reads point to, else
    /// the first of int, boolean, float, long, double, reference (`guessed`). A literal's
    /// is its kinds, decided per read. A value whose kinds conflict has 0.
    pub kind: Vec<u8>,
    /// Whether `kind` was picked by that order, nothing pointing to it.
    pub guessed: Vec<bool>,
    pub conflicts: Vec<Conflict>,
    /// Instructions whose operands did not match their description (malformed code).
    pub unmodeled: u32,
    /// The kinds a literal may be where an instruction reads it, by (instruction,
    /// operand position among its uses): what the instruction takes there, and the kind
    /// of a value it is one type with (a compared operand). Absent where nothing says (a
    /// move). By position, as one literal may be read twice as two types (`m(0, null)`
    /// from one register).
    pub lit_read: std::collections::HashMap<(u32, u32), u8>,
}

/// An operand of one instruction: a use or a def, by position in [`crate::ir::sem::effect`]
/// order.
#[derive(Debug, Clone, Copy)]
enum Slot {
    U(usize),
    D(usize),
}

/// Kinds an instruction requires of its operands, in effect order, and which operands
/// are of one type.
#[derive(Default)]
struct Model {
    uses: Vec<u8>,
    defs: Vec<u8>,
    same: Vec<(Slot, Slot)>,
}

impl Model {
    fn clear(&mut self) {
        self.uses.clear();
        self.defs.clear();
        self.same.clear();
    }
}

fn push(v: &mut Vec<u8>, k: u8) {
    v.push(k);
    if k == J || k == D || k == WIDE {
        v.push(H);
    }
}

/// Kinds of the constant `insn` loads.
fn literal_kind(insn: &Insn) -> u8 {
    match insn.opcode {
        0x16..=0x19 => WIDE,
        // `const/high16` sets the top bits only: a float, or an int.
        0x15 => I | F,
        _ => match insn.literal {
            0 => I | Z | F | L,
            1 => I | Z | F,
            _ => I | F,
        },
    }
}

/// Describes `insn`; `false` if it names what cannot be read.
fn model(insn: &Insn, ret: u8, lk: &dyn Lookup, m: &mut Model) -> bool {
    use Slot::{D as Def_, U};
    m.clear();
    let (u, d) = (&mut m.uses, &mut m.defs);
    let op = insn.opcode;
    match op {
        0x00 | 0x0e | 0x28..=0x2a => {}
        0x01..=0x03 => {
            d.push(NARROW);
            u.push(NARROW);
            m.same.push((Def_(0), U(0)));
        }
        0x04..=0x06 => {
            push(d, WIDE);
            push(u, WIDE);
            m.same.push((Def_(0), U(0)));
        }
        0x07..=0x09 => {
            d.push(L);
            u.push(L);
            m.same.push((Def_(0), U(0)));
        }
        0x0a | 0x0c => {
            let k = if op == 0x0a { NARROW } else { L };
            d.push(k);
            u.push(k);
            m.same.push((Def_(0), U(0)));
        }
        0x0b => {
            push(d, WIDE);
            u.push(WIDE);
            m.same.push((Def_(0), U(0)));
        }
        0x0d => d.push(L),
        0x0f => u.push(ret & NARROW),
        0x10 => push(u, ret & WIDE),
        0x11 => u.push(L),
        0x12..=0x15 => d.push(literal_kind(insn)),
        0x16..=0x19 => push(d, WIDE),
        0x1a..=0x1c | 0x22 | 0xfe | 0xff => d.push(L),
        0x1d | 0x1e | 0x26 | 0x27 => u.push(L),
        0x1f => {
            u.push(L);
            d.push(L);
        }
        0x20 => {
            d.push(Z);
            u.push(L);
        }
        0x21 => {
            d.push(I);
            u.push(L);
        }
        0x23 => {
            d.push(L);
            u.push(I);
        }
        0x24 | 0x25 => {
            let Some(e) = lk.element(insn.index) else {
                return false;
            };
            let n = insn.range.map_or(insn.reg_count as usize, |r| r.1 as usize);
            u.extend(std::iter::repeat_n(e, n));
            d.push(L);
        }
        0x2b | 0x2c => u.push(I),
        0x2d | 0x2e => {
            d.push(I);
            u.extend([F, F]);
        }
        0x2f..=0x31 => {
            d.push(I);
            let k = if op == 0x31 { J } else { D };
            push(u, k);
            push(u, k);
        }
        0x32 | 0x33 => {
            u.extend([I | Z | L, I | Z | L]);
            m.same.push((U(0), U(1)));
        }
        0x34..=0x37 => u.extend([I, I]),
        0x38 | 0x39 => u.push(I | Z | L),
        0x3a..=0x3d => u.push(I),
        0x44..=0x51 => {
            let k = match op {
                0x44 | 0x4b => NARROW & !Z,
                0x45 | 0x4c => WIDE,
                0x46 | 0x4d => L,
                0x47 | 0x4e => Z,
                _ => I,
            };
            if op <= 0x4a {
                push(d, k);
            } else {
                push(u, k);
            }
            u.extend([L, I]);
        }
        0x52..=0x6d => {
            // iget, iput, sget, sput; each in seven forms: plain, wide, object, boolean,
            // byte, char, short.
            // The field's type must be the form's own (an int field is not read by
            // `iget-byte`).
            let form: &[u8] = match (op - 0x52) % 7 {
                0 => b"IF",
                1 => b"JD",
                2 => b"L[",
                3 => b"Z",
                4 => b"B",
                5 => b"C",
                _ => b"S",
            };
            let Some(t) = lk.field(insn.index).filter(|t| form.contains(t)) else {
                return false;
            };
            let k = of_type_char(t);
            if matches!(op, 0x52..=0x58 | 0x60..=0x66) {
                push(d, k);
            } else {
                push(u, k);
            }
            if op <= 0x5f {
                u.push(L);
            }
        }
        0x6e..=0x72 | 0x74..=0x78 | 0xfa | 0xfb => {
            // No more parameters than registers passed, and one past: a method taking
            // more is no call this makes.
            let most = insn
                .range
                .map_or(insn.reg_count as usize, |r| r.1 as usize)
                .saturating_add(1);
            let sig = if op >= 0xfa {
                lk.proto(insn.index2, most)
            } else {
                lk.method(insn.index, most)
            };
            let Some(sig) = sig else { return false };
            if !matches!(op, 0x71 | 0x77) {
                u.push(L);
            }
            for &k in &sig.params {
                push(u, k);
            }
            d.push(sig.ret);
        }
        // invoke-custom: the call site's type is not read here.
        0xfc | 0xfd => {
            let n = insn.range.map_or(insn.reg_count as usize, |r| r.1 as usize);
            u.extend(std::iter::repeat_n(ALL, n));
            d.push(ALL);
        }
        0x7b..=0x8f => {
            let (dk, sk) = match op {
                0x7b | 0x7c | 0x8d..=0x8f => (I, I),
                0x7d | 0x7e => (J, J),
                0x7f => (F, F),
                0x80 => (D, D),
                0x81 => (J, I),
                0x82 => (F, I),
                0x83 => (D, I),
                0x84 => (I, J),
                0x85 => (F, J),
                0x86 => (D, J),
                0x87 => (I, F),
                0x88 => (J, F),
                0x89 => (D, F),
                0x8a => (I, D),
                0x8b => (J, D),
                _ => (F, D),
            };
            push(d, dk);
            push(u, sk);
        }
        0x90..=0xcf => {
            let k = if op >= 0xb0 { op - 0x20 } else { op };
            let (dk, ak, bk) = match k {
                // and, or, xor: of ints or of booleans.
                0x95..=0x97 => (I | Z, I | Z, I | Z),
                0x90..=0x9a => (I, I, I),
                0xa3..=0xa5 => (J, J, I),
                0x9b..=0xa2 => (J, J, J),
                0xa6..=0xaa => (F, F, F),
                _ => (D, D, D),
            };
            push(u, ak);
            push(u, bk);
            push(d, dk);
        }
        0xd0..=0xe2 => {
            let k = if bit_op(insn).is_some() { I | Z } else { I };
            d.push(k);
            u.push(k);
        }
        _ => return false,
    }
    true
}

/// Kinds both `a` and `b` allow. Booleans are ints to the VM: a boolean and an int (a phi
/// of `isEnabled()` and `n + 1`, as R8 writes `(b ? 1 : 0) + 1`; an int field passed to a
/// boolean parameter) make an int, which the Java text gets by converting.
fn meet(a: u8, b: u8) -> u8 {
    match a & b {
        0 if a & (I | Z) != 0 && b & (I | Z) != 0 => I,
        k => k,
    }
}

/// For `and`, `or` and `xor` of ints: whether the instruction takes a literal operand
/// that may be a boolean (`Some(true)`: `0` or `1`), or none (`Some(false)`).
fn bit_op(insn: &Insn) -> Option<bool> {
    match insn.opcode {
        0x95..=0x97 | 0xb5..=0xb7 => Some(false),
        0xd5..=0xd7 | 0xdd..=0xdf => Some(matches!(insn.literal, 0 | 1)),
        _ => None,
    }
}

/// Union-find over values with a kind set per class.
struct Classes {
    parent: Vec<u32>,
    mask: Vec<u8>,
}

impl Classes {
    fn find(&mut self, mut v: u32) -> u32 {
        while self.parent[v as usize] != v {
            let p = self.parent[v as usize];
            self.parent[v as usize] = self.parent[p as usize];
            v = p;
        }
        v
    }
}

/// Kinds of the values of `ssa`. `params` are the kinds of the parameter registers in
/// order (the receiver first, a wide parameter as its kind and `H`); `ret` is the
/// method's return kind.
pub fn infer(cfg: &Cfg, ssa: &Ssa, lk: &dyn Lookup, params: &[u8], ret: u8) -> Kinds {
    let n = ssa.values.len();
    let mut literal = vec![false; n];
    let mut lit_kind = vec![ALL; n];
    let mut cl = Classes {
        parent: (0..n as u32).collect(),
        mask: vec![ALL; n],
    };
    let mut conflicts = Vec::new();
    // Checks left for the end: a literal read as kinds, or of one type with a value.
    let mut lit_reads: Vec<(u32, u8, Option<u32>)> = Vec::new();
    let mut lit_read: std::collections::HashMap<(u32, u32), u8> = Default::default();
    // Literal operands one type with a value: (instruction, position, value).
    let mut lit_with: Vec<(u32, u32, u32)> = Vec::new();
    let mut lit_pairs: Vec<(u32, u32, Option<u32>)> = Vec::new();
    // Kinds reads name exactly (an `add-int` operand is an int), to settle values left
    // with several kinds.
    let mut hints: Vec<(u32, u8)> = Vec::new();

    let first_param = cfg.registers.saturating_sub(cfg.ins);
    let params_fit = params.len() == cfg.ins as usize;
    for (v, val) in ssa.values.iter().enumerate() {
        match val.def {
            Def::Param if params_fit => {
                if let Some(&k) = val
                    .reg
                    .checked_sub(first_param)
                    .and_then(|p| params.get(p as usize))
                {
                    cl.mask[v] = k;
                }
            }
            Def::Insn(i) => {
                if let Some(insn) = cfg.insns.get(i as usize)
                    && matches!(insn.opcode, 0x12..=0x19)
                {
                    literal[v] = true;
                    let low = ssa.defs.get(ssa.def_at[i as usize] as usize) == Some(&(v as u32));
                    lit_kind[v] = if low { literal_kind(insn) } else { H };
                }
            }
            _ => {}
        }
    }
    // A move of a literal is the literal again (`v1 = 0; v3 = v1;` sets both to `0`):
    // from each literal, follow the moves reading it.
    let mut moved: std::collections::HashMap<u32, Vec<u32>> = Default::default();
    for (i, insn) in cfg.insns.iter().enumerate() {
        if matches!(insn.opcode, 0x01..=0x09) {
            let uses = &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
            let defs = &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
            for (&d, &u) in defs.iter().zip(uses) {
                moved.entry(u).or_default().push(d);
            }
        }
    }
    let mut work: Vec<u32> = (0..n as u32).filter(|&v| literal[v as usize]).collect();
    while let Some(u) = work.pop() {
        for &d in moved.get(&u).map_or(&[][..], Vec::as_slice) {
            if !literal[d as usize] {
                literal[d as usize] = true;
                lit_kind[d as usize] = lit_kind[u as usize];
                work.push(d);
            }
        }
    }

    let narrow = |cl: &mut Classes,
                  conflicts: &mut Vec<Conflict>,
                  lit_reads: &mut Vec<(u32, u8, Option<u32>)>,
                  v: u32,
                  k: u8,
                  at: Option<u32>| {
        if literal[v as usize] {
            lit_reads.push((v, k, at));
            return;
        }
        let r = cl.find(v) as usize;
        let before = cl.mask[r];
        cl.mask[r] = meet(cl.mask[r], k);
        if before != 0 && cl.mask[r] == 0 {
            conflicts.push(Conflict { value: v, insn: at });
        }
    };
    let same = |cl: &mut Classes,
                conflicts: &mut Vec<Conflict>,
                lit_pairs: &mut Vec<(u32, u32, Option<u32>)>,
                a: u32,
                b: u32,
                at: Option<u32>| {
        match (literal[a as usize], literal[b as usize]) {
            (true, true) => {
                if meet(lit_kind[a as usize], lit_kind[b as usize]) == 0 {
                    conflicts.push(Conflict { value: a, insn: at });
                }
            }
            (true, false) => lit_pairs.push((a, b, at)),
            (false, true) => lit_pairs.push((b, a, at)),
            (false, false) => {
                let (ra, rb) = (cl.find(a), cl.find(b));
                if ra == rb {
                    return;
                }
                let k = meet(cl.mask[ra as usize], cl.mask[rb as usize]);
                if k == 0 && cl.mask[ra as usize] != 0 && cl.mask[rb as usize] != 0 {
                    conflicts.push(Conflict { value: a, insn: at });
                }
                cl.parent[rb as usize] = ra;
                cl.mask[ra as usize] = k;
            }
        }
    };

    let mut m = Model::default();
    let mut unmodeled = 0;
    for (i, insn) in cfg.insns.iter().enumerate() {
        let uses = &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
        let defs = &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
        if !model(insn, ret, lk, &mut m) || m.uses.len() != uses.len() || m.defs.len() != defs.len()
        {
            unmodeled += 1;
            continue;
        }
        let at = Some(i as u32);
        for (j, (&v, &k)) in uses.iter().zip(&m.uses).enumerate() {
            // A boolean may be read as an int (ART's verifier takes it so, and d8 writes
            // `z ? 1 : 0` as `z`); the Java text then converts it.
            if k.count_ones() == 1 && !literal[v as usize] {
                hints.push((v, k));
            }
            let k = if k & I != 0 { k | Z } else { k };
            if literal[v as usize] {
                *lit_read.entry((i as u32, j as u32)).or_insert(ALL) &= k;
            }
            narrow(&mut cl, &mut conflicts, &mut lit_reads, v, k, at);
        }
        for (&v, &k) in defs.iter().zip(&m.defs) {
            if !literal[v as usize] {
                narrow(&mut cl, &mut conflicts, &mut lit_reads, v, k, at);
            }
        }
        for &(a, b) in &m.same {
            let pick = |s: Slot| match s {
                Slot::U(k) => uses[k],
                Slot::D(k) => defs[k],
            };
            for (s, o) in [(a, b), (b, a)] {
                if let Slot::U(j) = s
                    && literal[pick(s) as usize]
                    && !literal[pick(o) as usize]
                {
                    lit_with.push((i as u32, j as u32, pick(o)));
                }
            }
            same(
                &mut cl,
                &mut conflicts,
                &mut lit_pairs,
                pick(a),
                pick(b),
                at,
            );
        }
    }
    for phi in &ssa.phis {
        for &a in &phi.args {
            if matches!(ssa.values[a as usize].def, Def::Undef) {
                continue;
            }
            same(&mut cl, &mut conflicts, &mut lit_pairs, phi.value, a, None);
        }
    }
    // `and`, `or` and `xor` give a boolean of booleans and an int otherwise (as ART's
    // verifier has it): settle each once its operands are settled, until none changes.
    // Classes no longer join here, and each settles at most once (its kinds lose `I` or
    // `Z`), so revisiting the operations reading a class when it settles is linear.
    let bit_ops: Vec<usize> = (0..cfg.insns.len())
        .filter(|&i| bit_op(&cfg.insns[i]).is_some())
        .collect();
    let mut readers: std::collections::HashMap<u32, Vec<usize>> = Default::default();
    for &i in &bit_ops {
        for &u in &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize] {
            if !literal[u as usize] {
                let r = cl.find(u);
                readers.entry(r).or_default().push(i);
            }
        }
    }
    let mut work: Vec<usize> = bit_ops.iter().rev().copied().collect();
    while let Some(i) = work.pop() {
        {
            let Some(&d) = ssa.defs.get(ssa.def_at[i] as usize) else {
                continue;
            };
            let r = cl.find(d) as usize;
            if cl.mask[r] & (I | Z) != I | Z {
                continue;
            }
            let uses = &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
            // Per operand: may it be a boolean, and is it one for sure?
            let mut operands: Vec<(bool, bool)> = uses
                .iter()
                .map(|&u| {
                    let k = if literal[u as usize] {
                        lit_kind[u as usize]
                    } else {
                        let r = cl.find(u) as usize;
                        cl.mask[r]
                    };
                    (
                        k & Z != 0,
                        k & Z != 0 && (literal[u as usize] || k & !Z == 0),
                    )
                })
                .collect();
            if let Some(lit) = bit_op(&cfg.insns[i]).filter(|_| uses.len() == 1) {
                operands.push((lit, lit));
            }
            let k = if operands.iter().any(|o| !o.0) {
                I
            } else if operands.iter().all(|o| o.1) {
                Z
            } else {
                continue;
            };
            narrow(
                &mut cl,
                &mut conflicts,
                &mut lit_reads,
                d,
                k,
                Some(i as u32),
            );
            if let Some(next) = readers.get(&(r as u32)) {
                work.extend(next.iter().rev());
            }
        }
    }
    for (v, k, at) in lit_reads {
        if meet(lit_kind[v as usize], k) == 0 {
            conflicts.push(Conflict { value: v, insn: at });
        }
    }
    for (lit, v, at) in lit_pairs {
        let r = cl.find(v) as usize;
        // A constant joined in that is no `0` or `1` is no boolean (nor `null`). The high
        // half of a wide one (H) points to nothing: it is no value of its own.
        if lit_kind[lit as usize] & (Z | H) == 0 {
            hints.push((v, lit_kind[lit as usize]));
        }
        if meet(lit_kind[lit as usize], cl.mask[r]) == 0 && cl.mask[r] != 0 {
            conflicts.push(Conflict {
                value: lit,
                insn: at,
            });
        }
    }
    let of = (0..n)
        .map(|v| {
            if literal[v] {
                lit_kind[v]
            } else {
                let r = cl.find(v as u32) as usize;
                cl.mask[r]
            }
        })
        .collect::<Vec<u8>>();
    let mut pointed = vec![0u8; n];
    for (v, k) in hints {
        let r = cl.find(v) as usize;
        pointed[r] |= k;
    }
    let mut kind = vec![0u8; n];
    let mut guessed = vec![false; n];
    for v in 0..n {
        let m = of[v];
        if literal[v] || m.count_ones() <= 1 {
            kind[v] = m;
            continue;
        }
        let r = cl.find(v as u32) as usize;
        let p = m & pointed[r];
        kind[v] = if p.count_ones() == 1 {
            p
        } else {
            guessed[v] = true;
            first(if p != 0 { p } else { m })
        };
    }
    for (i, j, v) in lit_with {
        *lit_read.entry((i, j)).or_insert(ALL) &= kind[v as usize];
    }
    Kinds {
        of,
        literal,
        kind,
        guessed,
        conflicts,
        unmodeled,
        lit_read,
    }
}

/// The first kind of `m` in the order int, boolean, float, long, double, reference.
fn first(m: u8) -> u8 {
    m & m.wrapping_neg()
}

/// Parameter kinds of a method: the receiver unless static, then each parameter (a wide
/// one as its kind and `H`).
pub fn param_kinds(is_static: bool, sig: &Sig) -> Vec<u8> {
    let mut v = Vec::with_capacity(sig.params.len() + 1);
    if !is_static {
        v.push(L);
    }
    for &k in &sig.params {
        push(&mut v, k);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::{Lookup, Sig, infer, kind::*, meet};
    use crate::{
        dex::{CodeItem, insn::Insns},
        ir::{cfg::Cfg, dom::Dom, ssa::Ssa},
    };

    #[test]
    fn own_signature_read_whole() {
        // Method 0 takes 300 ints: its own signature has them all, a call's no more than
        // asked for.
        let ints = [0u16; 300];
        let dex = crate::dex::test_dex(
            &[b"\x01I\0", b"\x01V\0"],
            &[0, 1],
            &[(1, &ints)],
            &[(0, 0, 0)],
        );
        let all = super::own_sig(&dex, 0).expect("sig");
        assert_eq!(all.params.len(), 300);
        assert!(all.params.iter().all(|&k| k == super::of_type_char(b'I')));
        assert_eq!(Lookup::method(&dex, 0, 4).map(|s| s.params.len()), Some(4));
        assert_eq!(
            Lookup::proto(&dex, 0, 299).map(|s| s.params.len()),
            Some(299)
        );
    }

    /// Method 0 takes one parameter of kind `.0`; field 0's type starts with `.1`.
    struct Nothing(u8, u8);
    impl Lookup for Nothing {
        fn field(&self, _: u32) -> Option<u8> {
            Some(self.1)
        }
        fn method(&self, _: u32, _: usize) -> Option<Sig> {
            Some(Sig {
                params: vec![self.0],
                ret: ALL,
            })
        }
        fn proto(&self, _: u32, _: usize) -> Option<Sig> {
            None
        }
        fn element(&self, _: u32) -> Option<u8> {
            None
        }
    }

    /// Conflicts in a method of `registers` registers, no parameters, returning `ret`.
    fn conflicts(units: &[u16], registers: u16, ret: u8) -> usize {
        with(units, registers, ret, &Nothing(ALL, b'I')).0
    }

    /// Conflicts and unmodeled instructions, with `lk` naming what instructions name.
    fn with(units: &[u16], registers: u16, ret: u8, lk: &Nothing) -> (usize, u32) {
        let k = kinds(units, registers, ret, lk);
        (k.conflicts.len(), k.unmodeled)
    }

    fn kinds(units: &[u16], registers: u16, ret: u8, lk: &dyn Lookup) -> super::Kinds {
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let item = CodeItem {
            registers,
            ins: 0,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries: Vec::new(),
        };
        let cfg = Cfg::build(&item).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        infer(&cfg, &ssa, lk, &[], ret)
    }

    #[test]
    fn call_passing_fewer_than_the_method_takes() {
        // Method 0 takes two ints: `const/4 v0, 0; invoke-static {v0}, m; return-void`
        // passes one, and is no call of it; `invoke-static {v0, v0}, m` is.
        let dex = crate::dex::test_dex(
            &[b"\x01I\0", b"\x01V\0", b"\x01Z\0"],
            &[0, 1, 2],
            &[(1, &[0, 0])],
            &[(2, 0, 0)],
        );
        let k = kinds(&[0x0012, 0x1071, 0x0000, 0x0000, 0x000e], 1, ALL, &dex);
        assert_eq!(k.unmodeled, 1);
        let k = kinds(&[0x0012, 0x2071, 0x0000, 0x0000, 0x000e], 1, ALL, &dex);
        assert_eq!(k.unmodeled, 0);
    }

    #[test]
    fn literals_take_each_reader_kind() {
        // const/4 v0, 0; return-object v0
        assert_eq!(conflicts(&[0x0012, 0x0011], 1, L), 0);
        // const/4 v0, 0; move v1, v0; add-int/lit8 v2, v1, 1; return-object v1:
        // a copy of a literal is the literal, read as an int and as null.
        assert_eq!(
            conflicts(&[0x0012, 0x0101, 0x02d8, 0x0101, 0x0111], 3, L),
            0
        );
    }

    #[test]
    fn mismatches_are_conflicts() {
        // const/4 v0, 1; add-int/lit8 v0, v0, 1; return-object v0: an int as a reference.
        assert_eq!(conflicts(&[0x1012, 0x00d8, 0x0100, 0x0011], 1, L), 1);
        // const/4 v0, 1; int-to-float v1, v0; add-int/2addr v1, v1; return-void.
        assert_eq!(conflicts(&[0x1012, 0x0182, 0x11b0, 0x000e], 2, ALL), 1);
        // const/4 v2, 1; int-to-long v0, v2; return v0: a long as an int.
        assert_eq!(conflicts(&[0x1212, 0x2081, 0x000f], 3, I), 1);
    }

    #[test]
    fn ints_and_booleans_stand_for_each_other() {
        // const/4 v0, 1; add-int/lit8 v0, v0, 1; invoke-static {v0}, m(Z); return-void:
        // an int passed as a boolean, as Kotlin coroutines do with a boolean kept in an
        // int field, is no conflict; a float is.
        let call = [0x1012, 0x00d8, 0x0100, 0x1071, 0x0000, 0x0000, 0x000e];
        assert_eq!(with(&call, 1, ALL, &Nothing(Z, ALL)), (0, 0));
        // const/4 v0, 1; int-to-float v0, v0; invoke-static {v0}, m(Z); return-void
        let float = [0x1012, 0x0082, 0x1071, 0x0000, 0x0000, 0x000e];
        assert_eq!(with(&float, 1, ALL, &Nothing(Z, ALL)), (1, 0));
        // const/4 v1, 0; iget-boolean v0, v1, f: an int field read as a boolean does not
        // match its instruction.
        let get = [0x0112, 0x1055, 0x0000, 0x000e];
        assert_eq!(with(&get, 2, ALL, &Nothing(ALL, b'I')).1, 1);
        assert_eq!(with(&get, 2, ALL, &Nothing(ALL, b'Z')), (0, 0));
    }

    #[test]
    fn field_instructions_match_their_field() {
        let field = |units: &[u16], regs, t| with(units, regs, ALL, &Nothing(ALL, t));
        // const/4 v1, 0; iget-byte v0, v1, f: of a byte field only.
        let get = [0x0112, 0x1056, 0x0000, 0x000e];
        assert_eq!(field(&get, 2, b'B'), (0, 0));
        assert_eq!(field(&get, 2, b'I').1, 1);
        // const/4 v1, 0; iget-char v0, v1, f: of a char field, not a short one.
        let char_ = [0x0112, 0x1057, 0x0000, 0x000e];
        assert_eq!(field(&char_, 2, b'C'), (0, 0));
        assert_eq!(field(&char_, 2, b'S').1, 1);
        // const/4 v1, 0; iget v0, v1, f: of an int or a float field.
        let plain = [0x0112, 0x1052, 0x0000, 0x000e];
        assert_eq!(field(&plain, 2, b'F'), (0, 0));
        assert_eq!(field(&plain, 2, b'Z').1, 1);
        // const/4 v0, 1; sput-boolean v0, f: of a boolean field only.
        let put = [0x1012, 0x006a, 0x0000, 0x000e];
        assert_eq!(field(&put, 1, b'Z'), (0, 0));
        assert_eq!(field(&put, 1, b'I').1, 1);
        // sget-object v0, f: of an object or array field.
        let obj = [0x0062, 0x0000, 0x000e];
        assert_eq!(field(&obj, 1, b'['), (0, 0));
        assert_eq!(field(&obj, 1, b'J').1, 1);
        // const-wide/16 v0, 1; const/4 v2, 0; iput-wide v0, v2, f: of a long or double.
        let wide = [0x0016, 0x0001, 0x0212, 0x205a, 0x0000, 0x000e];
        assert_eq!(field(&wide, 3, b'J'), (0, 0));
        assert_eq!(field(&wide, 3, b'I').1, 1);
    }

    #[test]
    fn reads_settle_values_of_several_kinds() {
        // const/4 v1, 0; const/4 v0, 0; if-eqz v1, L; const/4 v0, 1;
        // L: add-int/lit8 v2, v0, 1: the phi of 0 and 1 may be an int or a boolean, and
        // `add-int` reads it as an int.
        let read = [
            0x0112, 0x0012, 0x0138, 0x0003, 0x1012, 0x02d8, 0x0100, 0x000e,
        ];
        let k = kinds(&read, 3, ALL, &Nothing(ALL, b'I'));
        let v = (0..k.of.len())
            .find(|&v| !k.literal[v] && k.of[v] == I | Z)
            .expect("phi");
        assert_eq!((k.kind[v], k.guessed[v]), (I, false));
        // ... L: if-eqz v0, M; M: return-void: nothing tells; the first, int, is guessed.
        let test = [
            0x0112, 0x0012, 0x0138, 0x0003, 0x1012, 0x0038, 0x0002, 0x000e,
        ];
        let k = kinds(&test, 3, ALL, &Nothing(ALL, b'I'));
        let v = (0..k.of.len())
            .find(|&v| !k.literal[v] && k.of[v] == I | Z | L)
            .expect("phi");
        assert_eq!((k.kind[v], k.guessed[v]), (I, true));
        // const/4 v1, 0; const/4 v0, 0; if-eqz v1, L; const/4 v0, 2; L: if-eqz v0, M:
        // the constant 2 makes the phi no boolean and no reference.
        let two = [
            0x0112, 0x0012, 0x0138, 0x0003, 0x2012, 0x0038, 0x0002, 0x000e,
        ];
        let k = kinds(&two, 3, ALL, &Nothing(ALL, b'I'));
        let v = (0..k.of.len())
            .find(|&v| !k.literal[v] && k.of[v] == I | Z | L)
            .expect("phi");
        assert_eq!((k.kind[v], k.guessed[v]), (I, false));
        // ... L: move v2, v0: an int or a float still; the first, int, is guessed. (Of
        // two kinds pointed to, the first is also the first of the value's own here: the
        // path is reached, the choice not told apart.)
        let moved = [0x0112, 0x0012, 0x0138, 0x0003, 0x2012, 0x0201, 0x000e];
        let k = kinds(&moved, 3, ALL, &Nothing(ALL, b'I'));
        let v = (0..k.of.len())
            .find(|&v| !k.literal[v] && k.of[v] == I | Z | F)
            .expect("phi");
        assert_eq!((k.kind[v], k.guessed[v]), (I, true));
        // const/4 v2, 0; const-wide/16 v0, 1; if-eqz v2, L; const/4 v1, 0;
        // L: invoke-custom {v1}, c: call site types are not read yet, so its arguments
        // are read as anything and the phi of a high half and 0 keeps every kind; the
        // high half points to none. (Once call sites are typed, this needs another reader
        // of anything.)
        let high = [
            0x0212, 0x0016, 0x0001, 0x0238, 0x0003, 0x0112, 0x10fc, 0x0000, 0x0001, 0x000e,
        ];
        let k = kinds(&high, 3, ALL, &Nothing(ALL, b'I'));
        let v = (0..k.of.len())
            .find(|&v| !k.literal[v] && k.of[v] == ALL)
            .expect("phi");
        assert_eq!((k.kind[v], k.guessed[v]), (I, true));
        assert_eq!(super::first(Z | L), Z);
        assert_eq!(super::first(J | D), J);
    }

    #[test]
    fn a_literal_read_twice_takes_each_kind() {
        // const/4 v0, 0; invoke-static {v0, v0}, m(int, Object); return-void: the one
        // literal is an int at the first argument and null at the second.
        struct IntAndObject;
        impl Lookup for IntAndObject {
            fn field(&self, _: u32) -> Option<u8> {
                None
            }
            fn method(&self, _: u32, _: usize) -> Option<Sig> {
                Some(Sig {
                    params: vec![I, L],
                    ret: ALL,
                })
            }
            fn proto(&self, _: u32, _: usize) -> Option<Sig> {
                None
            }
            fn element(&self, _: u32) -> Option<u8> {
                None
            }
        }
        let units: [u16; 5] = [0x0012, 0x2071, 0x0000, 0x0000, 0x000e];
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let item = CodeItem {
            registers: 1,
            ins: 0,
            outs: 2,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries: Vec::new(),
        };
        let cfg = Cfg::build(&item).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        let k = infer(&cfg, &ssa, &IntAndObject, &[], ALL);
        assert!(k.conflicts.is_empty());
        let first = k.lit_read.get(&(1, 0)).copied().unwrap_or(0);
        assert_eq!(first & L, 0);
        assert_ne!(first & I, 0);
        assert_eq!(k.lit_read.get(&(1, 1)), Some(&L));
    }

    #[test]
    fn booleans_join_ints() {
        assert_eq!(meet(Z, I), I);
        assert_eq!(meet(Z, I | F), I);
        assert_eq!(meet(Z, L), 0);
        assert_eq!(meet(F, I | Z), 0);
        assert_eq!(meet(I | Z | L, L), L);
    }
}
