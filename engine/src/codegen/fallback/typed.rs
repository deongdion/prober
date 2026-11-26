//! Variables for `simple` mode bodies: the method's IR (graph, SSA form, kinds, reference
//! types, variables out of SSA) names each operand by its variable, declares the
//! variables with their types, and places the copies of phi arguments not joined.
//!
//! A literal is written where it is read, as what that read takes (`null`, `false`,
//! `0`, `0.0f`): one constant may be read as several types. Its own statement stays
//! only where its variable holds other values too (a phi takes it).
//!
//! The variables of one phi web are all values of one register (SSA here is built per
//! register), and at the end of a predecessor the only value of that register that may
//! be live is the argument itself. So a copy written there, even before a branch taken
//! to other successors too, overwrites no live value: along a normal edge it goes
//! before the branch that ends the block, or after its last instruction if that is no
//! branch; along an exception edge, before the throwing instruction (what the handler
//! sees); from the entry, before the first statement.

use std::collections::{HashMap, HashSet};

use crate::ir::{
    cfg::{Cfg, EdgeKind},
    dom::Dom,
    ssa::{Def, Ssa},
    vars::{self, Vars},
};
use crate::types::{
    Kinds,
    kind::{D, F, I, J, L, Z},
};

use super::Ctx;
use crate::dex::{CodeItem, insn::Insn};

const NONE: u32 = u32::MAX;

/// Per value, who reads it (see [`Typed::boolean_only`]).
struct Readers {
    insns: HashMap<u32, Vec<(u32, usize)>>,
    phis: HashMap<u32, Vec<u32>>,
}

/// A method's variables as `simple` mode writes them.
pub struct Typed {
    cfg: Cfg,
    ssa: Ssa,
    kinds: Kinds,
    vars: Vars,
    /// Instruction offset to index in the graph.
    at: HashMap<u32, u32>,
    /// Per literal value, the constant it is (`const` opcode and value).
    lits: HashMap<u32, (u8, i64)>,
    /// Per variable: name, kind, and whether it holds more than one value.
    names: Vec<String>,
    var_kind: Vec<u8>,
    shared: Vec<bool>,
    /// Declarations, one statement each.
    pub decls: Vec<String>,
    /// Per variable, its declared type (empty if not declared).
    types: Vec<String>,
    /// Per variable, its type raw (erased; empty where unknown).
    raw: Vec<String>,
    /// Copies before and after the statement at an offset, and before the first one.
    pub before: HashMap<u32, Vec<String>>,
    pub after: HashMap<u32, Vec<String>>,
    pub entry: Vec<String>,
    /// Copies written, and variables declared `Object` though not only `null` flows in.
    pub copies: u32,
    pub objects: u32,
    /// The body as labeled blocks and loops; `None` where the graph has no such form.
    pub flow: Option<super::flow::Plan>,
    /// Whether a plan was made but failed the edge check (and so is not used).
    pub flow_mismatch: bool,
    /// Who reads each value, made when first asked.
    readers: std::cell::OnceCell<Readers>,
    /// The values that may hold more than 0 or 1, made when first asked.
    not_bits: std::cell::OnceCell<HashSet<u32>>,
    /// Per value, the parameter register it holds the value of on entry ([`param_roots`]),
    /// made when first asked.
    params: std::cell::OnceCell<Vec<Option<u32>>>,
    /// The variables' names, made when first asked.
    name_set: std::cell::OnceCell<HashSet<String>>,
}

/// A local variable of the code's table: its register, the range of code units it
/// covers (both ends included), its name and declared type.
#[derive(Debug, Clone)]
pub struct DebugLocal {
    pub reg: u32,
    pub start: u32,
    pub end: u32,
    pub name: String,
    pub ty: Option<String>,
}

/// A value written where it is read (see [`Typed::inline_plan`]): its variable, the
/// offset of the statement writing it and of the instruction reading it.
#[derive(Debug, Clone)]
pub struct Inline {
    pub value: u32,
    pub name: String,
    pub def_at: u32,
    pub use_at: u32,
}

/// What a statement writing a literal becomes.
pub enum LiteralDef {
    /// Nothing: the literal is written where it is read.
    Drop,
    /// The statement, assigning it to its variable.
    Assign(String),
}

impl Typed {
    /// The values instruction `i` reads (`def` false) or writes.
    fn operands(&self, i: u32, def: bool) -> Option<&[u32]> {
        let (at, all) = if def {
            (&self.ssa.def_at, &self.ssa.defs)
        } else {
            (&self.ssa.use_at, &self.ssa.uses)
        };
        let (s, e) = (
            *at.get(i as usize)? as usize,
            *at.get(i as usize + 1)? as usize,
        );
        all.get(s..e)
    }

    /// The value instruction `offset` reads (`def` false) or writes in register `reg`,
    /// with the instruction's index and the value's position among its operands: at
    /// `slot` if that is in `reg`, else the first in it.
    fn value(
        &self,
        offset: u32,
        reg: u32,
        def: bool,
        slot: Option<usize>,
    ) -> Option<(u32, u32, u32)> {
        let i = *self.at.get(&offset)?;
        let ops = self.operands(i, def)?;
        let in_reg = |v: u32| self.ssa.values.get(v as usize).map(|x| x.reg) == Some(reg);
        let j = match slot.filter(|&j| ops.get(j).is_some_and(|&v| in_reg(v))) {
            Some(j) => j,
            None => ops.iter().position(|&v| in_reg(v))?,
        };
        Some((i, j as u32, *ops.get(j)?))
    }

    /// The declared type of register `reg` as instruction `offset` reads it.
    pub fn type_at(&self, offset: u32, reg: u32) -> Option<&str> {
        self.type_of(offset, reg, false)
    }

    /// The declared type of register `reg` as instruction `offset` reads it (`def`
    /// false) or writes it.
    /// The type of register `reg` as instruction `offset` reads it, raw (erased): a
    /// primitive's name, or a class's (`[]` for arrays).
    pub fn raw_type_at(&self, offset: u32, reg: u32) -> Option<&str> {
        let (_, _, v) = self.value(offset, reg, false, None)?;
        let var = *self.vars.of.get(v as usize)?;
        self.raw
            .get(var as usize)
            .map(String::as_str)
            .filter(|t| !t.is_empty())
    }

    pub fn type_of(&self, offset: u32, reg: u32, def: bool) -> Option<&str> {
        let (_, _, v) = self.value(offset, reg, def, None)?;
        let var = *self.vars.of.get(v as usize)?;
        self.types
            .get(var as usize)
            .map(String::as_str)
            .filter(|t| !t.is_empty())
    }

    /// Whether a variable of the body is named `name`.
    pub fn has_name(&self, name: &str) -> bool {
        self.name_set
            .get_or_init(|| self.names.iter().cloned().collect())
            .contains(name)
    }

    /// The text of register `reg` as instruction `offset` reads it (`def` false) or
    /// writes it: its variable, or a literal it reads. `slot` is the operand's position
    /// among the instruction's reads where one register may be read twice (call
    /// arguments).
    pub fn name(
        &self,
        ctx: &Ctx,
        offset: u32,
        reg: u32,
        def: bool,
        slot: Option<usize>,
    ) -> Option<String> {
        let (i, j, v) = self.value(offset, reg, def, slot)?;
        if !def && let Some(&(op, x)) = self.lits.get(&v) {
            let of = self.kinds.of.get(v as usize).copied().unwrap_or(0);
            let moved = self
                .cfg
                .insns
                .get(i as usize)
                .is_some_and(|x| matches!(x.opcode, 0x01..=0x09));
            let k = match self.kinds.lit_read.get(&(i, j)) {
                Some(&k) => k,
                // A move reads it as what it writes.
                None if moved => self
                    .operands(i, true)
                    .and_then(|d| d.first())
                    .and_then(|&d| self.vars.of.get(d as usize))
                    .and_then(|&x| self.var_kind.get(x as usize))
                    .copied()
                    .unwrap_or(of),
                None => of,
            };
            return Some(literal(ctx, op, x, if k & of != 0 { k & of } else { of }));
        }
        let x = *self.vars.of.get(v as usize)?;
        self.names.get(x as usize).cloned()
    }

    /// Whether register `reg` read at `offset` holds parameter register `param`'s value
    /// on entry, through the moves and phis copying it; `None` where the IR has no such
    /// read (code it did not reach).
    pub fn is_param(&self, offset: u32, reg: u32, param: u32) -> Option<bool> {
        let (_, _, v) = self.value(offset, reg, false, None)?;
        let roots = self
            .params
            .get_or_init(|| param_roots(&self.cfg, &self.ssa));
        Some(roots.get(v as usize).copied().flatten() == Some(param))
    }

    /// Per value, the instructions reading it (index, position among the reads) and the
    /// phis taking it (their values); made once.
    fn readers(&self) -> &Readers {
        self.readers.get_or_init(|| {
            let mut insns: HashMap<u32, Vec<(u32, usize)>> = HashMap::new();
            for i in 0..self.cfg.insns.len() as u32 {
                for (j, &v) in self.operands(i, false).unwrap_or(&[]).iter().enumerate() {
                    insns.entry(v).or_default().push((i, j));
                }
            }
            let mut phis: HashMap<u32, Vec<u32>> = HashMap::new();
            for p in &self.ssa.phis {
                for &a in &p.args {
                    phis.entry(a).or_default().push(p.value);
                }
            }
            Readers { insns, phis }
        })
    }

    /// Whether register `reg` as instruction `offset` reads it holds 0 or 1 only: a
    /// literal 0 or 1, through the moves and phis copying it.
    pub fn zero_one(&self, offset: u32, reg: u32) -> bool {
        let Some((_, _, v)) = self.value(offset, reg, false, None) else {
            return false;
        };
        !self.not_bits().contains(&v)
    }

    /// The values that may hold more than 0 or 1 (see [`Typed::zero_one`]), made once:
    /// any but a literal 0 or 1, a move and a phi, then what copies them (a move of one,
    /// a phi taking one), to a fixed point; a value only on a cycle of moves and phis of
    /// 0 or 1 is not one.
    fn not_bits(&self) -> &HashSet<u32> {
        self.not_bits.get_or_init(|| {
            let mut bad: HashSet<u32> = HashSet::new();
            let n = self.ssa.values.len();
            // Each phi's place by its value.
            let phi_of: HashMap<u32, u32> = (0u32..)
                .zip(&self.ssa.phis)
                .map(|(k, p)| (p.value, k))
                .collect();
            for (v, val) in self.ssa.values.iter().enumerate() {
                let v = v as u32;
                // A copy whose sources are all there (a move reading one, a phi of its
                // block with values for arguments); any other is bad as it stands.
                let copy = match val.def {
                    Def::Insn(i) => {
                        matches!(
                            self.cfg.insns.get(i as usize).map(|x| x.opcode),
                            Some(0x01..=0x03)
                        ) && self
                            .operands(i, false)
                            .and_then(|u| u.first())
                            .is_some_and(|&u| (u as usize) < n)
                    }
                    // (Its value's phi is one of its block's.)
                    Def::Phi(_) => phi_of
                        .get(&v)
                        .and_then(|&k| self.ssa.phis.get(k as usize))
                        .is_some_and(|p| p.args.iter().all(|&a| (a as usize) < n)),
                    _ => false,
                };
                let is_bad = match self.lits.get(&v) {
                    Some(&(_, x)) => x != 0 && x != 1,
                    None => !copy,
                };
                if is_bad {
                    bad.insert(v);
                }
            }
            let readers = self.readers();
            let mut todo: Vec<u32> = bad.iter().copied().collect();
            while let Some(v) = todo.pop() {
                let phis = readers.phis.get(&v).map(Vec::as_slice).unwrap_or(&[]);
                let moves = readers
                    .insns
                    .get(&v)
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                    .iter()
                    .filter(|(i, _)| {
                        matches!(
                            self.cfg.insns.get(*i as usize).map(|x| x.opcode),
                            Some(0x01..=0x03)
                        )
                    })
                    .filter_map(|&(i, _)| self.operands(i, true).and_then(|d| d.first()).copied());
                for d in phis.iter().copied().chain(moves).collect::<Vec<_>>() {
                    if bad.insert(d) {
                        todo.push(d);
                    }
                }
            }
            bad
        })
    }

    /// Whether the value instruction `offset` writes in register `reg` is read only as a
    /// boolean, as zero or not, through the moves and phis copying it: by a test against
    /// zero, or passed where a call takes a boolean (`arg_boolean`, by the call and the
    /// register slot among its reads: the verifier takes there only a value it holds a
    /// boolean, of operands 0 or 1). Anything else may read it as the number it is: a
    /// return or a store to a boolean field or element too (the verifier takes any int
    /// there, so a caller or a reader may see 2), arithmetic, another operator.
    pub fn boolean_only(
        &self,
        offset: u32,
        reg: u32,
        arg_boolean: &dyn Fn(&Insn, usize) -> bool,
    ) -> bool {
        let Some((_, _, v)) = self.value(offset, reg, true, None) else {
            return false;
        };
        let readers = self.readers();
        let mut seen: HashSet<u32> = HashSet::from([v]);
        let mut todo = vec![v];
        while let Some(v) = todo.pop() {
            for &p in readers.phis.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
                if seen.insert(p) {
                    todo.push(p);
                }
            }
            for &(i, j) in readers.insns.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
                let Some(insn) = self.cfg.insns.get(i as usize) else {
                    return false;
                };
                match insn.opcode {
                    0x38 | 0x39 => {}
                    0x6e..=0x72 | 0x74..=0x78 if arg_boolean(insn, j) => {}
                    0x01..=0x03 => {
                        let Some(&d) = self.operands(i, true).and_then(|d| d.first()) else {
                            return false;
                        };
                        if seen.insert(d) {
                            todo.push(d);
                        }
                    }
                    _ => return false,
                }
            }
        }
        true
    }

    /// The method's graph.
    pub fn cfg(&self) -> &Cfg {
        &self.cfg
    }

    /// Whether copies are written before or after the statement at `offset`.
    pub fn copies_at(&self, offset: u32) -> bool {
        self.before.contains_key(&offset) || self.after.contains_key(&offset)
    }

    /// What register `reg` is compared with by a test against zero at `offset`: `null`
    /// for a reference, `false` for a boolean, else `0`.
    pub fn zero(&self, offset: u32, reg: u32) -> &'static str {
        let Some((i, j, v)) = self.value(offset, reg, false, None) else {
            return "0";
        };
        let k = match self.lits.get(&v) {
            Some(_) => self.kinds.lit_read.get(&(i, j)).copied().unwrap_or(I),
            None => self.kinds.kind.get(v as usize).copied().unwrap_or(I),
        };
        match k & k.wrapping_neg() {
            L => "null",
            Z => "false",
            _ => "0",
        }
    }

    /// For an instruction writing a literal in register `reg`, what its statement
    /// becomes; `None` for any other.
    pub fn literal_def(&self, ctx: &Ctx, offset: u32, reg: u32) -> Option<LiteralDef> {
        let (_, _, v) = self.value(offset, reg, true, None)?;
        let &(op, x) = self.lits.get(&v)?;
        let var = *self.vars.of.get(v as usize)?;
        if var == NONE || !self.shared.get(var as usize).copied().unwrap_or(false) {
            return Some(LiteralDef::Drop);
        }
        let k = self.var_kind.get(var as usize).copied().unwrap_or(0);
        Some(LiteralDef::Assign(format!(
            "{} = {};",
            self.names.get(var as usize)?,
            literal(ctx, op, x, k)
        )))
    }

    /// Values written where they are read instead of through their variable (restructure
    /// mode): each read once, by an instruction of the
    /// block writing it (not a phi), its variable holding it alone and named by the
    /// body (`rN`, not a name the code had). For each instruction, its reads are taken
    /// last first, in the order Java evaluates them (a field or element set: the object,
    /// array and index before the value): a value written before the ones taken so far
    /// (the border) goes into it when every instruction between it and the reader, not
    /// taken into the reader already, writes no variable it (or what went into it)
    /// reads, and, where any of those may throw or change something, could change
    /// places with it (throws nothing and changes nothing); a throwing one also needs
    /// the same `try` ranges as the reader. So what runs keeps its order.
    /// `allowed(start, def, reader)` says whether the instructions from `start` to
    /// `def` (a call and the move of its result, or one) may be written as an
    /// expression in instruction `reader`; `refused` values are left out.
    pub fn inline_plan(
        &self,
        tries: &[crate::dex::TryBlock],
        allowed: &dyn Fn(u32, u32, u32) -> bool,
        refused: &std::collections::HashSet<u32>,
    ) -> Vec<Inline> {
        use crate::ir::sem::can_throw;
        let n = self.ssa.values.len();
        // Reads of each value; a phi's read counts past one.
        let mut reads = vec![0u32; n];
        for &v in &self.ssa.uses {
            if let Some(c) = reads.get_mut(v as usize) {
                *c += 1;
            }
        }
        for p in &self.ssa.phis {
            for &v in &p.args {
                if let Some(c) = reads.get_mut(v as usize) {
                    *c += 2;
                }
            }
        }
        let op_at = |i: u32| self.cfg.insns.get(i as usize).map(|x| x.opcode);
        let offset_at = |i: u32| self.cfg.insns.get(i as usize).map(|x| x.offset);
        // A string constant cannot fail as Java sees it.
        let quiet = |i: u32| op_at(i).is_some_and(|op| !can_throw(op) || matches!(op, 0x1a | 0x1b));
        let throws =
            |i: u32| op_at(i).is_some_and(|op| can_throw(op) && !matches!(op, 0x1a | 0x1b));
        // The try item holding an instruction, found by a search (one at most in valid
        // code, where ranges do not overlap).
        let index = crate::dex::TryIndex::new(tries);
        // Ranges over one another: whether two instructions are in the same one is not
        // told by a single range each, so nothing is moved.
        if index.overlapping() {
            return Vec::new();
        }
        let ranges = |i: u32| offset_at(i).and_then(|off| index.find(tries, off));
        let var_of = |v: u32| self.vars.of.get(v as usize).copied().unwrap_or(NONE);
        let vars_of = |i: u32, def: bool| -> Vec<u32> {
            self.operands(i, def)
                .unwrap_or(&[])
                .iter()
                .map(|&v| var_of(v))
                .filter(|&x| x != NONE)
                .collect()
        };
        let mut out = Vec::new();
        // Per instruction, the instructions taken into it (itself among them).
        let mut tree: HashMap<u32, Vec<u32>> = HashMap::new();
        for block in &self.cfg.blocks {
            let first = block.insns.start;
            for u in block.insns.clone() {
                let mut border = u;
                let mut taken: Vec<u32> = vec![u];
                let mut uses: Vec<u32> = self.operands(u, false).unwrap_or(&[]).to_vec();
                // A set reads its value first; Java evaluates it last.
                let value_width = match op_at(u) {
                    Some(0x4c | 0x5a) => 2,
                    Some(0x4b..=0x51 | 0x59..=0x5f) => 1,
                    _ => 0,
                };
                if value_width > 0 && uses.len() > value_width {
                    uses.rotate_left(value_width);
                }
                for &v in uses.iter().rev() {
                    let Some(Def::Insn(d)) = self.ssa.values.get(v as usize).map(|x| x.def) else {
                        continue;
                    };
                    let var = var_of(v);
                    if d < first
                        || d >= border
                        || refused.contains(&v)
                        || reads.get(v as usize) != Some(&1)
                        || var == NONE
                        || self.shared.get(var as usize).copied().unwrap_or(true)
                        || !self
                            .names
                            .get(var as usize)
                            .is_some_and(|n| super::simple::is_temp(n))
                    {
                        continue;
                    }
                    // A call's result is moved by the next instruction.
                    let start = if op_at(d).is_some_and(|o| matches!(o, 0x0a..=0x0c)) {
                        match d.checked_sub(1) {
                            Some(s) => s,
                            None => continue,
                        }
                    } else {
                        d
                    };
                    if start < first || !allowed(start, d, u) {
                        continue;
                    }
                    let mut moved: Vec<u32> = Vec::new();
                    for i in start..=d {
                        match tree.get(&i) {
                            Some(t) => moved.extend(t.iter().copied()),
                            None => moved.push(i),
                        }
                    }
                    let read: Vec<u32> = moved.iter().flat_map(|&i| vars_of(i, false)).collect();
                    let movable = moved.iter().all(|&i| quiet(i));
                    let between_ok = (start + 1..u)
                        .filter(|i| !taken.contains(i) && !moved.contains(i))
                        .all(|i| {
                            vars_of(i, true).iter().all(|x| !read.contains(x))
                                && (movable || quiet(i))
                        });
                    let here = ranges(u);
                    let same_try = moved.iter().all(|&i| !throws(i) || ranges(i) == here);
                    if !between_ok || !same_try {
                        continue;
                    }
                    let (Some(name), Some(def_at), Some(use_at)) =
                        (self.names.get(var as usize), offset_at(start), offset_at(u))
                    else {
                        continue;
                    };
                    out.push(Inline {
                        value: v,
                        name: name.clone(),
                        def_at,
                        use_at,
                    });
                    taken.extend(moved);
                    border = start;
                }
                tree.insert(u, taken);
            }
        }
        out
    }

    /// The values of the variables named `names`.
    pub fn values_of(
        &self,
        names: &std::collections::HashSet<String>,
    ) -> std::collections::HashSet<u32> {
        (0..self.ssa.values.len() as u32)
            .filter(|&v| {
                self.vars
                    .of
                    .get(v as usize)
                    .and_then(|&x| self.names.get(x as usize))
                    .is_some_and(|n| names.contains(n))
            })
            .collect()
    }

    /// The body's variables: name, declared type and the instructions writing their
    /// values (in code order).
    pub fn var_info(&self) -> Vec<(String, String, Vec<u32>)> {
        let mut defs: Vec<Vec<u32>> = vec![Vec::new(); self.names.len()];
        for (v, value) in self.ssa.values.iter().enumerate() {
            if let Def::Insn(d) = value.def
                && let Some(&var) = self.vars.of.get(v)
                && let Some(list) = defs.get_mut(var as usize)
            {
                list.push(d);
            }
        }
        self.names
            .iter()
            .zip(defs)
            .enumerate()
            .map(|(k, (n, mut d))| {
                d.sort_unstable();
                (n.clone(), self.types.get(k).cloned().unwrap_or_default(), d)
            })
            .collect()
    }

    /// New names for the body's variables from the code's local variable table
    /// (restructure mode): each value takes the local of its register starting right
    /// after the instruction writing it (where the table starts a stored local; even when
    /// that instruction reads the register), else one whose range holds that instruction
    /// (unless it also reads the register), else one reading it, else one overlapping the
    /// span from its write to its last read; a variable takes the first name its values
    /// take, where the local's type (when given) is the variable's own. Only variables
    /// named by the body (`rN`); (old name, new name) pairs, names not yet made unique
    /// (a name the same as the old one too); and the old names of the variables a local
    /// of another type covers.
    pub fn debug_names(&self, locals: &[DebugLocal]) -> (Vec<(String, String)>, Vec<String>) {
        if locals.is_empty() {
            return (Vec::new(), Vec::new());
        }
        let mut covered = Vec::new();
        let n = self.ssa.values.len();
        // Offsets of the instructions reading each value.
        let mut reads: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (i, insn) in self.cfg.insns.iter().enumerate() {
            for &v in self.operands(i as u32, false).unwrap_or(&[]) {
                if let Some(r) = reads.get_mut(v as usize)
                    && r.last() != Some(&insn.offset)
                {
                    r.push(insn.offset);
                }
            }
        }
        let of_reg = |reg: u32, at: u32| {
            locals
                .iter()
                .find(|l| l.reg == reg && l.start <= at && at <= l.end)
        };
        let mut named: Vec<Option<&DebugLocal>> = vec![None; self.names.len()];
        for (v, value) in self.ssa.values.iter().enumerate() {
            let Def::Insn(d) = value.def else {
                continue;
            };
            let Some(&var) = self.vars.of.get(v) else {
                continue;
            };
            if var == NONE || named.get(var as usize).is_none_or(Option::is_some) {
                continue;
            }
            let Some(def_at) = self.cfg.insns.get(d as usize).map(|x| x.offset) else {
                continue;
            };
            let reads_reg = self.operands(d, false).unwrap_or(&[]).iter().any(|&u| {
                self.ssa
                    .values
                    .get(u as usize)
                    .is_some_and(|x| x.reg == value.reg)
            });
            let at_reads = reads.get(v).map(Vec::as_slice).unwrap_or(&[]);
            // A local started right after the write names its value (the table starts a
            // local past the instruction storing it).
            let next_at = self.cfg.insns.get(d as usize + 1).map(|x| x.offset);
            let found = next_at
                .and_then(|a| locals.iter().find(|l| l.reg == value.reg && l.start == a))
                .or_else(|| (!reads_reg).then(|| of_reg(value.reg, def_at)).flatten())
                .or_else(|| at_reads.iter().find_map(|&o| of_reg(value.reg, o)))
                .or_else(|| {
                    let last = at_reads.iter().copied().max()?;
                    locals
                        .iter()
                        .find(|l| l.reg == value.reg && l.start <= last && def_at <= l.end)
                });
            let Some(local) = found else {
                continue;
            };
            let own = self.types.get(var as usize).map(|t| match t.find('<') {
                Some(k) => t.get(..k).unwrap_or(t),
                None => t.as_str(),
            });
            if local.ty.as_deref().is_some_and(|t| Some(t) != own) {
                if let Some(old) = self.names.get(var as usize)
                    && !covered.contains(old)
                {
                    covered.push(old.clone());
                }
                continue;
            }
            if let Some(slot) = named.get_mut(var as usize) {
                *slot = Some(local);
            }
        }
        let names = named
            .iter()
            .enumerate()
            .filter_map(|(var, l)| {
                let old = self.names.get(var)?;
                let l = (*l)?;
                super::simple::is_temp(old).then(|| (old.clone(), l.name.clone()))
            })
            .collect::<Vec<_>>();
        (names, covered)
    }
}

/// Java text of the constant `x` loaded by `op`, read as kinds `k` (the first of them).
fn literal(ctx: &Ctx, op: u8, x: i64, k: u8) -> String {
    match constant(op, x, k) {
        Some(t) => t,
        None => super::simple::int_literal(ctx, x as i32),
    }
}

/// [`literal`] but for an int, which it leaves to the caller (`None`).
fn constant(op: u8, x: i64, k: u8) -> Option<String> {
    let k = k & k.wrapping_neg();
    let wide = op >= 0x16;
    Some(match k {
        L if x == 0 => "null".to_string(),
        Z if x == 0 || x == 1 => (x == 1).to_string(),
        // A NaN of other bits than Java's own: by its bits.
        F if !wide && f32::from_bits(x as u32).is_nan() && x as u32 != f32::NAN.to_bits() => {
            format!("java.lang.Float.intBitsToFloat({:#x})", x as u32)
        }
        D if wide && f64::from_bits(x as u64).is_nan() && x as u64 != f64::NAN.to_bits() => {
            format!("java.lang.Double.longBitsToDouble({:#x}L)", x as u64)
        }
        F if !wide => {
            let f = f32::from_bits(x as u32);
            float(
                f.is_nan(),
                f.is_infinite(),
                f > 0.0,
                format!("{f:?}f"),
                "Float",
            )
        }
        D if wide => {
            let f = f64::from_bits(x as u64);
            float(
                f.is_nan(),
                f.is_infinite(),
                f > 0.0,
                format!("{f:?}d"),
                "Double",
            )
        }
        _ if wide => format!("{x}L"),
        _ => return None,
    })
}

/// Java text of a float (`wide` false: 32 bits of `x`) or double literal.
pub(super) fn float_text(x: i64, wide: bool) -> Option<String> {
    let (op, k) = if wide { (0x16, D) } else { (0x12, F) };
    constant(op, x, k)
}

/// A float or double literal: `text` (its shortest form, which reads back as it), or
/// the constant naming NaN or an infinity.
fn float(nan: bool, infinite: bool, positive: bool, text: String, class: &str) -> String {
    if nan {
        format!("{class}.NaN")
    } else if infinite {
        let sign = if positive { "POSITIVE" } else { "NEGATIVE" };
        format!("{class}.{sign}_INFINITY")
    } else {
        text
    }
}

/// Java type of a kind with no reference type.
fn primitive(k: u8) -> Option<&'static str> {
    Some(match k {
        I => "int",
        Z => "boolean",
        F => "float",
        J => "long",
        D => "double",
        _ => return None,
    })
}

/// The IR and variables of a method body; `None` where the IR cannot be built, kinds
/// conflict, or the variables are past their limit (the body keeps register names).
/// `params` names the parameter registers (`this` too), as the declaration does.
pub fn build(
    ctx: &Ctx,
    code: &CodeItem,
    method: u32,
    is_static: bool,
    params: &[(u32, String)],
) -> Option<Typed> {
    let cfg = Cfg::build(code).ok()?;
    let dom = Dom::new(&cfg);
    let ssa = Ssa::try_build(&cfg, &dom)?;
    let dex = ctx.dex;
    let sig = crate::types::Lookup::method(dex, method)?;
    let pk = crate::types::param_kinds(is_static, &sig);
    let kinds = crate::types::infer(&cfg, &ssa, dex, &pk, sig.ret);
    if !kinds.conflicts.is_empty() || kinds.unmodeled > 0 {
        return None;
    }
    let ptypes = crate::reftypes::param_types(dex, method, is_static)?;
    let ret = crate::reftypes::RefLookup::method_ret(dex, method)
        .and_then(|t| crate::reftypes::RefLookup::type_desc(dex, t));
    let m = crate::reftypes::Method {
        params: &ptypes,
        ret: ret.as_deref(),
        tries: &code.tries,
    };
    let refs = crate::reftypes::infer(&cfg, &ssa, &kinds, dex, ctx.hierarchy, &m);
    let vars = vars::merge(&cfg, &ssa, &kinds, &refs);
    if vars.too_large {
        return None;
    }
    let n = vars.count as usize;

    // The constant of each literal: its `const`, through the moves copying it.
    let mut lits: HashMap<u32, (u8, i64)> = HashMap::new();
    let mut moves: HashMap<u32, Vec<u32>> = HashMap::new();
    let slice = |at: &[u32], all: &'_ [u32], i: usize| -> Option<std::ops::Range<usize>> {
        let r = *at.get(i)? as usize..*at.get(i + 1)? as usize;
        all.get(r.clone()).map(|_| r)
    };
    for (i, insn) in cfg.insns.iter().enumerate() {
        let defs = &ssa.defs[slice(&ssa.def_at, &ssa.defs, i)?];
        let uses = &ssa.uses[slice(&ssa.use_at, &ssa.uses, i)?];
        match insn.opcode {
            0x12..=0x19 => {
                if let Some(&d) = defs.first() {
                    lits.insert(d, (insn.opcode, insn.literal));
                }
            }
            0x01..=0x09 => {
                if let (Some(&d), Some(&u)) = (defs.first(), uses.first()) {
                    moves.entry(u).or_default().push(d);
                }
            }
            _ => {}
        }
    }
    let mut work: Vec<u32> = lits.keys().copied().collect();
    while let Some(u) = work.pop() {
        let Some(&c) = lits.get(&u) else { continue };
        for &d in moves.get(&u).map_or(&[][..], Vec::as_slice) {
            if kinds.literal.get(d as usize) == Some(&true) && !lits.contains_key(&d) {
                lits.insert(d, c);
                work.push(d);
            }
        }
    }
    lits.retain(|&v, _| kinds.literal.get(v as usize) == Some(&true));

    // Per variable: how many values, whether all are literals, its kind and type.
    let mut size = vec![0u32; n];
    let mut only_lits = vec![true; n];
    let mut ty: Vec<Option<String>> = vec![None; n];
    let mut raw: Vec<String> = vec![String::new(); n];
    let mut var_kind = vec![0u8; n];
    let mut lit_kinds = vec![u8::MAX; n];
    // The kinds' and variables' vectors are per SSA value, and variable numbers are below
    // `vars.count` (each as `vars::merge` gives them).
    if [
        kinds.literal.len(),
        kinds.of.len(),
        kinds.kind.len(),
        vars.of.len(),
    ]
    .iter()
    .any(|&l| l != ssa.values.len())
        || vars.of.iter().any(|&x| x != NONE && x as usize >= n)
    {
        return None;
    }
    for (v, &x) in vars.of.iter().enumerate() {
        if x == NONE {
            continue;
        }
        let x = x as usize;
        size[x] += 1;
        if kinds.literal[v] {
            lit_kinds[x] &= kinds.of[v];
            continue;
        }
        only_lits[x] = false;
        if ty[x].is_some() {
            continue;
        }
        let k = kinds.kind[v];
        var_kind[x] = k;
        if let Some(slot) = raw.get_mut(x) {
            *slot = match primitive(k) {
                Some(p) => p.to_string(),
                None if k == L => match refs.get(v as u32) {
                    Some(d) => crate::dex::descriptor_to_java(d).into_owned(),
                    None => "java.lang.Object".to_string(),
                },
                None => String::new(),
            };
        }
        ty[x] = match primitive(k) {
            Some(p) => Some(p.to_string()),
            None if k == L => Some(match refs.get(v as u32) {
                Some(d) => ctx
                    .names
                    .display(&crate::dex::descriptor_to_java(d))
                    .into_owned(),
                None => "java.lang.Object".to_string(),
            }),
            None => None,
        };
    }
    for x in 0..n {
        if var_kind[x] == 0 {
            let l = lit_kinds[x];
            var_kind[x] = [I, Z, F, J, D, L]
                .into_iter()
                .find(|k| l & k != 0)
                .unwrap_or(I);
        }
    }

    // Names: a parameter's variable takes its name; others `r<register>`, then
    // `r<register>_<n>` for the register's next variables, by first value. Variables of
    // literals alone are never written.
    // `this` (or an outer instance, `Outer.this`) cannot be assigned: a variable holding
    // it and other values takes a name of its own and is set to it first.
    let mut names = vec![String::new(); n];
    let mut this_copy: Vec<(u32, String)> = Vec::new();
    for (v, val) in ssa.values.iter().enumerate() {
        let x = vars.of[v];
        if x != NONE
            && matches!(val.def, Def::Param)
            && let Some((_, name)) = params.iter().find(|(r, _)| *r == val.reg)
        {
            if (name == "this" || name.ends_with(".this")) && size[x as usize] > 1 {
                this_copy.push((x, name.clone()));
            } else {
                names[x as usize] = name.clone();
            }
        }
    }
    let taken: std::collections::HashSet<&str> = params.iter().map(|(_, n)| n.as_str()).collect();
    let mut per_reg: HashMap<u32, u32> = HashMap::new();
    let mut declared: Vec<u32> = Vec::new();
    let pseudo = cfg.registers;
    for (v, val) in ssa.values.iter().enumerate() {
        let x = vars.of[v];
        if x == NONE || !names[x as usize].is_empty() {
            continue;
        }
        let xi = x as usize;
        if only_lits[xi] && size[xi] == 1 {
            names[xi] = "?".to_string();
            continue;
        }
        names[xi] = fresh(val.reg, per_reg.entry(val.reg).or_insert(0), &taken);
        if val.reg != pseudo {
            declared.push(x);
        }
    }

    let flow = super::flow::plan(&cfg, &dom, code);
    let flow_mismatch = flow
        .as_ref()
        .is_some_and(|p| super::flow::verify(p, &cfg).is_err());
    let mut typed = Typed {
        flow: flow.filter(|_| !flow_mismatch),
        flow_mismatch,
        readers: std::cell::OnceCell::new(),
        params: std::cell::OnceCell::new(),
        name_set: std::cell::OnceCell::new(),
        not_bits: std::cell::OnceCell::new(),
        at: cfg
            .insns
            .iter()
            .enumerate()
            .map(|(i, x)| (x.offset, i as u32))
            .collect(),
        lits,
        shared: size.iter().map(|&s| s > 1).collect(),
        var_kind,
        decls: Vec::new(),
        types: vec![String::new(); ty.len()],
        raw,
        before: HashMap::new(),
        after: HashMap::new(),
        entry: Vec::new(),
        copies: 0,
        objects: 0,
        names,
        cfg,
        ssa,
        kinds,
        vars,
    };
    for x in declared {
        let xi = x as usize;
        let t = match &ty[xi] {
            Some(t) => t.clone(),
            None => primitive(typed.var_kind[xi])
                .unwrap_or("java.lang.Object")
                .to_string(),
        };
        if t == "java.lang.Object" && ty[xi].is_some() {
            typed.objects += 1;
        }
        typed.decls.push(format!("{t} {};", typed.names[xi]));
        if let Some(slot) = typed.types.get_mut(xi) {
            *slot = t;
        }
    }
    for (x, src) in this_copy {
        if let Some(name) = typed.names.get(x as usize) {
            typed.entry.push(format!("{name} = {src};"));
        }
    }

    for (site, p, a) in copy_sites(&typed.cfg, &typed.ssa, &typed.vars.of) {
        let (xp, xa) = (typed.vars.of[p as usize], typed.vars.of[a as usize]);
        let src = match typed.lits.get(&a) {
            Some(&(op, x)) => literal(ctx, op, x, typed.var_kind[xp as usize]),
            None => typed.names[xa as usize].clone(),
        };
        let text = format!("{} = {src};", typed.names[xp as usize]);
        typed.copies += 1;
        match site {
            Site::Entry => typed.entry.push(text),
            Site::Before(o) => typed.before.entry(o).or_default().push(text),
            Site::After(o) => typed.after.entry(o).or_default().push(text),
        }
    }
    Some(typed)
}

/// The parameter register each value is on entry, through the moves and phis copying it
/// (every phi argument the same parameter's); `None` for any other value. Made at once:
/// what each value may hold, joined from its
/// sources (a parameter's register; none past two of them, or another source) until
/// none changes, each value changing at most twice.
fn param_roots(cfg: &Cfg, ssa: &Ssa) -> Vec<Option<u32>> {
    #[derive(Clone, Copy, PartialEq)]
    enum Root {
        Nothing,
        Reg(u32),
        Mixed,
    }
    let join = |a: Root, b: Root| match (a, b) {
        (Root::Nothing, x) | (x, Root::Nothing) => x,
        (Root::Reg(x), Root::Reg(y)) if x == y => a,
        _ => Root::Mixed,
    };
    let n = ssa.values.len();
    let mut root = vec![Root::Nothing; n];
    let mut users: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (v, val) in ssa.values.iter().enumerate() {
        let source = match val.def {
            Def::Param => {
                if let Some(r) = root.get_mut(v) {
                    *r = Root::Reg(val.reg);
                }
                continue;
            }
            Def::Insn(i)
                if cfg
                    .insns
                    .get(i as usize)
                    .is_some_and(|x| matches!(x.opcode, 0x01..=0x09)) =>
            {
                ssa.use_at
                    .get(i as usize)
                    .and_then(|&at| ssa.uses.get(at as usize))
            }
            Def::Phi(_) => continue,
            _ => None,
        };
        match source.and_then(|&u| users.get_mut(u as usize)) {
            Some(us) => us.push(v as u32),
            None => {
                if let Some(r) = root.get_mut(v) {
                    *r = Root::Mixed;
                }
            }
        }
    }
    for p in &ssa.phis {
        for &a in &p.args {
            match users.get_mut(a as usize) {
                Some(us) => us.push(p.value),
                None => {
                    if let Some(r) = root.get_mut(p.value as usize) {
                        *r = Root::Mixed;
                    }
                }
            }
        }
    }
    let mut work: Vec<u32> = (0..n as u32)
        .filter(|&v| root.get(v as usize).is_some_and(|&r| r != Root::Nothing))
        .collect();
    while let Some(v) = work.pop() {
        let Some(r) = root.get(v as usize).copied() else {
            continue;
        };
        for &w in users.get(v as usize).map_or(&[][..], Vec::as_slice) {
            let Some(old) = root.get_mut(w as usize) else {
                continue;
            };
            let new = join(*old, r);
            if new != *old {
                *old = new;
                work.push(w);
            }
        }
    }
    root.into_iter()
        .map(|r| match r {
            Root::Reg(x) => Some(x),
            _ => None,
        })
        .collect()
}

/// The next name of register `reg`'s variables (`r<reg>`, then `r<reg>_<n>`) that no
/// parameter has; `next` counts those given.
fn fresh(reg: u32, next: &mut u32, taken: &std::collections::HashSet<&str>) -> String {
    loop {
        let name = if *next == 0 {
            format!("r{reg}")
        } else {
            format!("r{reg}_{next}")
        };
        *next += 1;
        if !taken.contains(name.as_str()) {
            return name;
        }
    }
}

/// Where a copy is written: before the first statement, or before or after the
/// statement at an offset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Site {
    Entry,
    Before(u32),
    After(u32),
}

/// The copies the phis need, as (site, phi value, argument), for the arguments not of
/// the phi's variable (`of`); see the module for where each goes.
fn copy_sites(cfg: &Cfg, ssa: &Ssa, of: &[u32]) -> Vec<(Site, u32, u32)> {
    let var = |v: u32| of.get(v as usize).copied().unwrap_or(NONE);
    let slots = cfg.pred_slots();
    let mut sites = Vec::new();
    for (b, blk) in cfg.blocks.iter().enumerate() {
        for (j, e) in blk.succs.iter().enumerate() {
            let Some(&slot) = slots.get(b).and_then(|s| s.get(j)) else {
                continue;
            };
            let Some(r) = ssa.block_phis.get(e.to as usize) else {
                continue;
            };
            for p in ssa
                .phis
                .get(r.start as usize..r.end as usize)
                .unwrap_or(&[])
            {
                let Some(&a) = p.args.get(slot as usize) else {
                    continue;
                };
                let (xp, xa) = (var(p.value), var(a));
                if xp == NONE || xa == NONE || xp == xa {
                    continue;
                }
                let last = blk
                    .insns
                    .end
                    .checked_sub(1)
                    .filter(|_| !blk.insns.is_empty());
                // The graph's one block without instructions is its entry (block 0).
                let site = match last.and_then(|l| cfg.insns.get(l as usize)) {
                    None if b == 0 => Site::Entry,
                    None => continue,
                    Some(insn) => {
                        let branch = matches!(insn.opcode, 0x28..=0x2c | 0x32..=0x3d);
                        if e.kind == EdgeKind::Exception || branch {
                            Site::Before(insn.offset)
                        } else {
                            Site::After(insn.offset)
                        }
                    }
                };
                sites.push((site, p.value, a));
            }
        }
    }
    sites
}

#[cfg(test)]
mod tests {
    use super::{Site, constant, copy_sites, fresh, param_roots};

    /// The root [`param_roots`] gives value `v`.
    fn param_of(cfg: &Cfg, ssa: &Ssa, v: u32) -> Option<u32> {
        param_roots(cfg, ssa).get(v as usize).copied().flatten()
    }
    use crate::dex::{CatchHandler, CodeItem, TryBlock, insn::Insns};
    use crate::ir::{cfg::Cfg, dom::Dom, ssa::Ssa};
    use crate::types::kind::{D, F, I, J, L, Z};

    /// Copy sites of a method whose values each have a variable of their own, by the
    /// offsets of the sites.
    fn sites(units: &[u16], registers: u16, ins: u16, tries: Vec<TryBlock>) -> Vec<Site> {
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers,
            ins,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries,
        };
        let cfg = Cfg::build(&code).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        let of: Vec<u32> = (0..ssa.values.len() as u32).collect();
        let mut s: Vec<Site> = copy_sites(&cfg, &ssa, &of)
            .into_iter()
            .map(|x| x.0)
            .collect();
        s.sort_by_key(|x| format!("{x:?}"));
        s
    }

    #[test]
    fn constants_are_written_as_read() {
        let narrow = 0x12;
        let wide = 0x18;
        assert_eq!(constant(narrow, 0, L).as_deref(), Some("null"));
        assert_eq!(constant(narrow, 1, Z).as_deref(), Some("true"));
        assert_eq!(constant(narrow, 0, Z | I).as_deref(), None);
        // A float as its shortest form, not as the double it widens to.
        let tenth = 0.1f32.to_bits() as i64;
        assert_eq!(constant(narrow, tenth, F).as_deref(), Some("0.1f"));
        assert_eq!(constant(narrow, tenth, I | F).as_deref(), None);
        let nan = f32::NAN.to_bits() as i64;
        assert_eq!(constant(narrow, nan, F).as_deref(), Some("Float.NaN"));
        let inf = f64::NEG_INFINITY.to_bits() as i64;
        assert_eq!(
            constant(wide, inf, D).as_deref(),
            Some("Double.NEGATIVE_INFINITY")
        );
        assert_eq!(
            constant(wide, 0.1f64.to_bits() as i64, D).as_deref(),
            Some("0.1d")
        );
        assert_eq!(constant(wide, 3, J).as_deref(), Some("3L"));
    }

    #[test]
    fn copies_of_a_parameter_are_it() {
        // move-object v0, v2; move-object v1, v0; return-object v1, v2 the parameter.
        let units: [u16; 3] = [0x2007, 0x0107, 0x0111];
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 3,
            ins: 1,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries: Vec::new(),
        };
        let cfg = Cfg::build(&code).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        let ret = ssa.uses[ssa.use_at[2] as usize];
        assert_eq!(param_of(&cfg, &ssa, ret), Some(2));
        let moved = ssa.uses[ssa.use_at[1] as usize];
        assert_eq!(param_of(&cfg, &ssa, moved), Some(2));
    }

    #[test]
    fn a_phi_of_copies_of_a_parameter_is_it() {
        // if-eqz v2, L; move-object v0, v2; goto M; L: move-object v0, v2; M: return-object
        // v0, v2 the parameter; then the same with v1 (undefined) on one path.
        let units: [u16; 7] = [0x0238, 0x0004, 0x2007, 0x0228, 0x2007, 0x0011, 0x0000];
        assert_eq!(phi_param(&units), Some(2));
        let units: [u16; 7] = [0x0238, 0x0004, 0x2007, 0x0228, 0x1007, 0x0011, 0x0000];
        assert_eq!(phi_param(&units), None);
        // The other register on the other path: either phi argument may be the odd one.
        let units: [u16; 7] = [0x0238, 0x0004, 0x1007, 0x0228, 0x2007, 0x0011, 0x0000];
        assert_eq!(phi_param(&units), None);
    }

    /// `param_of` the value `return-object` reads, in a method of 3 registers, 1 in.
    fn phi_param(units: &[u16]) -> Option<u32> {
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 3,
            ins: 1,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries: Vec::new(),
        };
        let cfg = Cfg::build(&code).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        let ret = cfg
            .insns
            .iter()
            .position(|i| i.opcode == 0x11)
            .expect("return");
        param_of(&cfg, &ssa, ssa.uses[ssa.use_at[ret] as usize])
    }

    #[test]
    fn names_avoid_parameters() {
        let taken = ["r1", "r1_1"].into_iter().collect();
        let mut next = 0;
        assert_eq!(fresh(1, &mut next, &taken), "r1_2");
        assert_eq!(fresh(1, &mut next, &taken), "r1_3");
        let mut next = 0;
        assert_eq!(fresh(2, &mut next, &taken), "r2");
    }

    #[test]
    fn copies_go_before_a_branch_or_after_a_fall_through() {
        // const/4 v0, 0; if-eqz v0, L; const/4 v0, 1; L: return v0. From the `if`, before
        // it (the copy runs on both edges, overwriting nothing live); from the `const`
        // falling through, after it.
        let s = sites(&[0x0012, 0x0038, 0x0003, 0x1012, 0x000f], 1, 0, Vec::new());
        assert_eq!(s, vec![Site::After(3), Site::Before(1)]);
    }

    #[test]
    fn copies_go_at_the_entry_and_before_a_goto() {
        // L: add-int/lit8 v0, v0, 1; goto L, v0 a parameter: the loop's phi takes the
        // parameter from the entry and the sum before the `goto`.
        let s = sites(&[0x00d8, 0x0100, 0xfe28], 1, 1, Vec::new());
        assert_eq!(s, vec![Site::Before(2), Site::Entry]);
    }

    #[test]
    fn copies_along_exception_edges_go_before_the_throw() {
        // const/4 v0, 0; try { div-int/lit8 v0, v0, 1; div-int/lit8 v0, v0, 1 } goto H;
        // H (the catch-all handler too): return v0. The handler's phi takes v0 as it is
        // before each division: those copies go before the divisions, not after.
        let tries = vec![TryBlock {
            start: 1,
            count: 4,
            handlers: vec![CatchHandler {
                type_: None,
                addr: 6,
            }]
            .into(),
        }];
        let units = [0x0012, 0x00db, 0x0100, 0x00db, 0x0100, 0x0128, 0x000f];
        let s = sites(&units, 1, 0, tries);
        assert_eq!(s, vec![Site::Before(1), Site::Before(3), Site::Before(5)]);
    }
}
