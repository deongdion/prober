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

use std::collections::HashMap;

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
use crate::dex::CodeItem;

const NONE: u32 = u32::MAX;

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
    /// Copies before and after the statement at an offset, and before the first one.
    pub before: HashMap<u32, Vec<String>>,
    pub after: HashMap<u32, Vec<String>>,
    pub entry: Vec<String>,
    /// Copies written, and variables declared `Object` though not only `null` flows in.
    pub copies: u32,
    pub objects: u32,
}

/// What a statement writing a literal becomes.
pub enum LiteralDef {
    /// Nothing: the literal is written where it is read.
    Drop,
    /// The statement, assigning it to its variable.
    Assign(String),
}

impl Typed {
    /// The value instruction `offset` reads (`def` false) or writes in register `reg`.
    fn value(&self, offset: u32, reg: u32, def: bool) -> Option<(u32, u32)> {
        let i = *self.at.get(&offset)?;
        let (at, all) = if def {
            (&self.ssa.def_at, &self.ssa.defs)
        } else {
            (&self.ssa.use_at, &self.ssa.uses)
        };
        let (s, e) = (
            *at.get(i as usize)? as usize,
            *at.get(i as usize + 1)? as usize,
        );
        let v = *all
            .get(s..e)?
            .iter()
            .find(|&&v| self.ssa.values.get(v as usize).map(|x| x.reg) == Some(reg))?;
        Some((i, v))
    }

    /// The text of register `reg` as instruction `offset` reads it (`def` false) or
    /// writes it: its variable, or a literal it reads.
    pub fn name(&self, ctx: &Ctx, offset: u32, reg: u32, def: bool) -> Option<String> {
        let (i, v) = self.value(offset, reg, def)?;
        if !def && let Some(&(op, x)) = self.lits.get(&v) {
            let k = match self.kinds.lit_read.get(&(i, v)) {
                Some(&k) => k,
                // A move reads it as what it writes.
                None => self
                    .ssa
                    .defs
                    .get(*self.ssa.def_at.get(i as usize)? as usize)
                    .and_then(|&d| self.vars.of.get(d as usize))
                    .and_then(|&x| self.var_kind.get(x as usize))
                    .copied()
                    .unwrap_or(0),
            };
            let of = self.kinds.of.get(v as usize).copied().unwrap_or(0);
            return Some(literal(ctx, op, x, if k & of != 0 { k & of } else { of }));
        }
        let x = *self.vars.of.get(v as usize)?;
        self.names.get(x as usize).cloned()
    }

    /// What register `reg` is compared with by a test against zero at `offset`: `null`
    /// for a reference, `false` for a boolean, else `0`.
    pub fn zero(&self, offset: u32, reg: u32) -> &'static str {
        let Some((i, v)) = self.value(offset, reg, false) else {
            return "0";
        };
        let k = match self.lits.get(&v) {
            Some(_) => self.kinds.lit_read.get(&(i, v)).copied().unwrap_or(I),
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
        let (_, v) = self.value(offset, reg, true)?;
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
}

/// Java text of the constant `x` loaded by `op`, read as kinds `k` (the first of them).
fn literal(ctx: &Ctx, op: u8, x: i64, k: u8) -> String {
    let k = k & k.wrapping_neg();
    let wide = op >= 0x16;
    match k {
        L if x == 0 => "null".to_string(),
        Z if x == 0 || x == 1 => (x == 1).to_string(),
        F if !wide => float(f32::from_bits(x as u32) as f64, "f", "Float"),
        D if wide => float(f64::from_bits(x as u64), "d", "Double"),
        _ if wide => format!("{x}L"),
        _ => super::simple::int_literal(ctx, x as i32),
    }
}

fn float(f: f64, suffix: &str, class: &str) -> String {
    if f.is_nan() {
        format!("{class}.NaN")
    } else if f.is_infinite() {
        let sign = if f > 0.0 { "POSITIVE" } else { "NEGATIVE" };
        format!("{class}.{sign}_INFINITY")
    } else {
        format!("{f:?}{suffix}")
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
    let ret = crate::reftypes::RefLookup::method_ret(dex, method);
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
    for (i, insn) in cfg.insns.iter().enumerate() {
        let defs = &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
        let uses = &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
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
    let mut var_kind = vec![0u8; n];
    let mut lit_kinds = vec![u8::MAX; n];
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
    let mut names = vec![String::new(); n];
    for (v, val) in ssa.values.iter().enumerate() {
        let x = vars.of[v];
        if x != NONE
            && matches!(val.def, Def::Param)
            && let Some((_, name)) = params.iter().find(|(r, _)| *r == val.reg)
        {
            names[x as usize] = name.clone();
        }
    }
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
        let k = per_reg.entry(val.reg).or_insert(0);
        names[xi] = if *k == 0 {
            format!("r{}", val.reg)
        } else {
            format!("r{}_{k}", val.reg)
        };
        *k += 1;
        if val.reg != pseudo {
            declared.push(x);
        }
    }

    let mut typed = Typed {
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
                let site = match last.and_then(|l| cfg.insns.get(l as usize)) {
                    None => Site::Entry,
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
    use super::{Site, copy_sites};
    use crate::dex::{CatchHandler, CodeItem, TryBlock, insn::Insns};
    use crate::ir::{cfg::Cfg, dom::Dom, ssa::Ssa};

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
            }],
        }];
        let units = [0x0012, 0x00db, 0x0100, 0x00db, 0x0100, 0x0128, 0x000f];
        let s = sites(&units, 1, 0, tries);
        assert_eq!(s, vec![Site::Before(1), Site::Before(3), Site::Before(5)]);
    }
}
