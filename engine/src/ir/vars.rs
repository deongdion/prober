//! Variables out of SSA: the values a phi links share one Java variable where none of
//! them is live where another is defined and they are of one type; otherwise the phi's
//! variable takes a copy of the argument on the edge from that predecessor.
//!
//! Where that copy goes is the writer's to place, on the edge and not merely at the end
//! of the predecessor: along an exception edge, before the throwing instruction (the
//! handler sees no write of it); from a predecessor with other successors, on that edge
//! alone (a variable live along another must keep its value); and a block's copies
//! together, as one parallel copy (a phi may take another phi's value of the block).
//! Interference here is only that of the SSA values, which assumes copies so placed.
//!
//! Liveness is that of the SSA values. A phi's argument is live out of its predecessor;
//! along an exception edge, only up to the throwing instruction that ends it, before
//! that instruction writes anything (what the handler sees).

use super::{
    cfg::{Cfg, EdgeKind},
    ssa::{Def, Ssa},
};
use crate::{
    reftypes::Refs,
    types::{
        Kinds,
        kind::{H, L},
    },
};

const NONE: u32 = u32::MAX;

/// Work (live values met where a value is defined, members compared when joining) past
/// which a method's phis are left as copies.
const MAX_WORK: u64 = 1 << 24;

/// Each value's variable, and what became of the phis' arguments.
#[derive(Debug, Default)]
pub struct Vars {
    /// Per SSA value, its variable; `NONE` for the high half of a wide value and for a
    /// value defined nowhere.
    pub of: Vec<u32>,
    pub count: u32,
    /// Variables there would be if every phi took its arguments' variables.
    pub webs: u32,
    /// Arguments of phis that are no high half: in the phi's variable, defined nowhere on that path (no copy),
    /// copied as live where the other is defined, copied as of another kind, copied as
    /// of another reference type.
    pub args: u32,
    pub joined: u32,
    pub undefined: u32,
    pub interfering: u32,
    pub kinds_apart: u32,
    pub types_apart: u32,
    /// The phi value and argument of each argument copied as of another kind.
    pub kind_samples: Vec<(u32, u32)>,
    /// Whether the method was past the work limit: no phi takes its arguments' variable,
    /// and its defined arguments are counted in `left` alone.
    pub too_large: bool,
    pub left: u32,
}

/// What a variable holds: one kind (0 while it holds only literals), the kinds all its
/// literals may be, and its reference type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Key<'a> {
    kind: u8,
    lits: u8,
    ty: Option<&'a str>,
    /// A value of no one kind (a conflict): it joins nothing.
    alone: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Apart {
    Kind,
    Type,
}

/// What value `v` holds; `None` for the high half of a wide value.
fn key<'a>(kinds: &Kinds, refs: &'a Refs, v: u32) -> Option<Key<'a>> {
    let i = v as usize;
    if kinds.kind.get(i) == Some(&H) || kinds.of.get(i) == Some(&H) {
        return None;
    }
    Some(if kinds.literal.get(i).copied().unwrap_or(false) {
        Key {
            kind: 0,
            lits: kinds.of.get(i).copied().unwrap_or(0),
            ty: None,
            alone: false,
        }
    } else {
        let k = kinds.kind.get(i).copied().unwrap_or(0);
        Key {
            kind: k,
            lits: u8::MAX,
            ty: if k == L { refs.get(v) } else { None },
            alone: k.count_ones() != 1,
        }
    })
}

/// The key of a variable holding what both hold, if one can.
fn join<'a>(a: Key<'a>, b: Key<'a>) -> Result<Key<'a>, Apart> {
    if a.alone || b.alone || (a.kind != 0 && b.kind != 0 && a.kind != b.kind) {
        return Err(Apart::Kind);
    }
    let kind = a.kind | b.kind;
    let lits = a.lits & b.lits;
    if lits & if kind != 0 { kind } else { u8::MAX } == 0 {
        return Err(Apart::Kind);
    }
    if a.kind != 0 && b.kind != 0 && a.ty != b.ty {
        return Err(Apart::Type);
    }
    Ok(Key {
        kind,
        lits,
        ty: a.ty.or(b.ty),
        alone: false,
    })
}

/// A set of small integers with constant-time insert, remove and clear.
struct Set {
    dense: Vec<u32>,
    at: Vec<u32>,
}

impl Set {
    fn new(n: usize) -> Set {
        Set {
            dense: Vec::new(),
            at: vec![NONE; n],
        }
    }
    fn insert(&mut self, x: u32) {
        if self.at[x as usize] == NONE {
            self.at[x as usize] = self.dense.len() as u32;
            self.dense.push(x);
        }
    }
    fn remove(&mut self, x: u32) {
        let k = self.at[x as usize];
        if k == NONE {
            return;
        }
        self.at[x as usize] = NONE;
        if let Some(last) = self.dense.pop()
            && last != x
        {
            self.dense[k as usize] = last;
            self.at[last as usize] = k;
        }
    }
    fn clear(&mut self) {
        for &x in &self.dense {
            self.at[x as usize] = NONE;
        }
        self.dense.clear();
    }
}

fn find(parent: &mut [u32], mut x: u32) -> u32 {
    let mut root = x;
    while parent[root as usize] != root {
        root = parent[root as usize];
    }
    while parent[x as usize] != root {
        let next = parent[x as usize];
        parent[x as usize] = root;
        x = next;
    }
    root
}

/// Variables of a method's values (see the module).
pub fn merge(cfg: &Cfg, ssa: &Ssa, kinds: &Kinds, refs: &Refs) -> Vars {
    merge_by(cfg, ssa, &|v| key(kinds, refs, v))
}

fn merge_by<'a>(cfg: &Cfg, ssa: &Ssa, key: &dyn Fn(u32) -> Option<Key<'a>>) -> Vars {
    let n = ssa.values.len();
    let wide_half = |v: u32| key(v).is_none();
    let defined = |v: u32| !matches!(ssa.values[v as usize].def, Def::Undef);
    // Values a phi links: they alone may share a variable.
    let mut cand = vec![NONE; n];
    let mut members: Vec<u32> = Vec::new();
    let mut keys: Vec<Key> = Vec::new();
    for p in &ssa.phis {
        for v in std::iter::once(p.value).chain(p.args.iter().copied()) {
            if defined(v)
                && cand[v as usize] == NONE
                && let Some(k) = key(v)
            {
                cand[v as usize] = members.len() as u32;
                members.push(v);
                keys.push(k);
            }
        }
    }
    let mut vars = Vars::default();
    if members.is_empty() {
        // No phi links anything: each value is its own variable.
        vars.of = vec![NONE; n];
        for v in 0..n as u32 {
            if defined(v) && !wide_half(v) {
                vars.of[v as usize] = vars.count;
                vars.count += 1;
            }
        }
        vars.webs = vars.count;
        return vars;
    }
    for p in &ssa.phis {
        if cand[p.value as usize] != NONE {
            vars.args += p.args.len() as u32;
        }
    }
    let block_of = cfg.block_of();
    let def_block = |v: u32| match ssa.values[v as usize].def {
        Def::Param => 0,
        Def::Phi(b) => b,
        Def::Insn(i) => block_of.get(i as usize).copied().unwrap_or(NONE),
        Def::Undef => NONE,
    };
    let uses = |i: usize| &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
    let defs = |i: usize| &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
    let nb = cfg.blocks.len();
    let mut work: u64 = 0;

    // Where each linked value is live out of a block: along normal edges, and along
    // exception edges only (up to the throwing instruction).
    let mut out_normal: Vec<Vec<u32>> = vec![Vec::new(); nb];
    let mut out_exc: Vec<Vec<u32>> = vec![Vec::new(); nb];
    {
        // Where each value is read: instructions by block, phi arguments by edge.
        let mut read_in: Vec<Vec<u32>> = vec![Vec::new(); members.len()];
        let mut read_out: Vec<Vec<(u32, EdgeKind)>> = vec![Vec::new(); members.len()];
        for (i, &b) in block_of.iter().enumerate() {
            for &u in uses(i) {
                let c = cand[u as usize];
                if c != NONE && b != def_block(u) {
                    read_in[c as usize].push(b);
                }
            }
        }
        for (b, r) in ssa.block_phis.iter().enumerate() {
            for p in &ssa.phis[r.start as usize..r.end as usize] {
                for (k, &a) in p.args.iter().enumerate() {
                    let c = cand[a as usize];
                    if let (true, Some(&e)) = (c != NONE, cfg.blocks[b].preds.get(k)) {
                        read_out[c as usize].push(e);
                    }
                }
            }
        }
        let mut in_mark = vec![NONE; nb];
        let mut out_mark = vec![NONE; nb];
        let mut exc_mark = vec![NONE; nb];
        let mut stack: Vec<u32> = Vec::new();
        for (c, &v) in members.iter().enumerate() {
            let db = def_block(v);
            let c = c as u32;
            let mut outs: Vec<(u32, EdgeKind)> = read_out[c as usize].clone();
            for &b in &read_in[c as usize] {
                if in_mark[b as usize] != c {
                    in_mark[b as usize] = c;
                    stack.push(b);
                }
            }
            loop {
                while let Some(b) = stack.pop() {
                    outs.extend(cfg.blocks[b as usize].preds.iter().copied());
                }
                let Some((p, kind)) = outs.pop() else { break };
                work += 1;
                let (mark, list) = match kind {
                    EdgeKind::Exception => (&mut exc_mark, &mut out_exc),
                    _ => (&mut out_mark, &mut out_normal),
                };
                if mark[p as usize] != c {
                    mark[p as usize] = c;
                    list[p as usize].push(v);
                }
                if p != db && in_mark[p as usize] != c {
                    in_mark[p as usize] = c;
                    stack.push(p);
                }
            }
            if work > MAX_WORK {
                vars.too_large = true;
                break;
            }
        }
    }

    // Values live where a linked value is defined interfere with it.
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); members.len()];
    if !vars.too_large {
        let mut live = Set::new(members.len());
        let add = |adj: &mut Vec<Vec<u32>>, live: &Set, d: u32| {
            for &x in &live.dense {
                if x != d {
                    adj[d as usize].push(x);
                    adj[x as usize].push(d);
                }
            }
            live.dense.len() as u64
        };
        'blocks: for (b, blk) in cfg.blocks.iter().enumerate() {
            live.clear();
            for &v in &out_normal[b] {
                live.insert(cand[v as usize]);
            }
            let throwing = cfg.throwing_end(b as u32);
            for i in blk.insns.clone().rev() {
                for &d in defs(i as usize) {
                    let c = cand[d as usize];
                    if c != NONE {
                        // (Checked before the edges are made.)
                        if work + live.dense.len() as u64 > MAX_WORK {
                            vars.too_large = true;
                            break 'blocks;
                        }
                        work += add(&mut adj, &live, c);
                        live.remove(c);
                    }
                }
                if Some(i) == throwing {
                    for &v in &out_exc[b] {
                        live.insert(cand[v as usize]);
                    }
                }
                for &u in uses(i as usize) {
                    let c = cand[u as usize];
                    if c != NONE {
                        live.insert(c);
                    }
                }
                if work > MAX_WORK {
                    vars.too_large = true;
                    break 'blocks;
                }
            }
            if throwing.is_none() {
                for &v in &out_exc[b] {
                    live.insert(cand[v as usize]);
                }
            }
            let r = &ssa.block_phis[b];
            for p in &ssa.phis[r.start as usize..r.end as usize] {
                let c = cand[p.value as usize];
                if c != NONE {
                    if work + live.dense.len() as u64 > MAX_WORK {
                        vars.too_large = true;
                        break 'blocks;
                    }
                    work += add(&mut adj, &live, c);
                }
            }
        }
    }

    // A pair met at several points is one edge.
    for a in &mut adj {
        a.sort_unstable();
        a.dedup();
    }

    // Phis take their arguments' variables where they can.
    let mut parent: Vec<u32> = (0..members.len() as u32).collect();
    let mut held: Vec<Vec<u32>> = (0..members.len() as u32).map(|c| vec![c]).collect();
    let mut web: Vec<u32> = parent.clone();
    for p in &ssa.phis {
        let cp = cand[p.value as usize];
        if cp == NONE {
            // The high half of a wide phi goes with its low half.
            continue;
        }
        for &a in &p.args {
            let ca = cand[a as usize];
            if !defined(a) {
                vars.undefined += 1;
                continue;
            }
            if ca == NONE {
                vars.kinds_apart += 1;
                vars.kind_samples.push((p.value, a));
                continue;
            }
            let (wa, wp) = (find(&mut web, ca), find(&mut web, cp));
            if wa != wp {
                web[wa as usize] = wp;
            }
            let (ra, rp) = (find(&mut parent, ca), find(&mut parent, cp));
            if ra == rp {
                vars.joined += 1;
                continue;
            }
            if vars.too_large {
                continue;
            }
            let k = match join(keys[ra as usize], keys[rp as usize]) {
                Ok(k) => k,
                Err(Apart::Kind) => {
                    vars.kinds_apart += 1;
                    vars.kind_samples.push((p.value, a));
                    continue;
                }
                Err(Apart::Type) => {
                    vars.types_apart += 1;
                    continue;
                }
            };
            let (small, large) = if held[ra as usize].len() < held[rp as usize].len() {
                (ra, rp)
            } else {
                (rp, ra)
            };
            let mut clash = false;
            'm: for &m in &held[small as usize] {
                for &x in &adj[m as usize] {
                    work += 1;
                    if find(&mut parent, x) == large {
                        clash = true;
                        break 'm;
                    }
                }
            }
            if work > MAX_WORK {
                vars.too_large = true;
            }
            if vars.too_large {
                continue;
            }
            if clash {
                vars.interfering += 1;
                continue;
            }
            parent[small as usize] = large;
            keys[large as usize] = k;
            let moved = std::mem::take(&mut held[small as usize]);
            held[large as usize].extend(moved);
            vars.joined += 1;
        }
    }
    if vars.too_large {
        // Past the limit nothing is joined: every value is its own variable.
        parent = (0..members.len() as u32).collect();
        vars.left = vars.args - vars.undefined;
        vars.joined = 0;
        vars.interfering = 0;
        vars.kinds_apart = 0;
        vars.types_apart = 0;
    }

    vars.of = vec![NONE; n];
    let mut var_of_root = vec![NONE; members.len()];
    for v in 0..n as u32 {
        if !defined(v) || wide_half(v) {
            continue;
        }
        let c = cand[v as usize];
        let id = if c == NONE {
            None
        } else {
            Some(find(&mut parent, c) as usize)
        };
        let x = match id {
            Some(r) if var_of_root[r] != NONE => var_of_root[r],
            _ => {
                let x = vars.count;
                vars.count += 1;
                if let Some(r) = id {
                    var_of_root[r] = x;
                }
                x
            }
        };
        vars.of[v as usize] = x;
    }
    // Each class of linked values is one variable; joining all of a web's makes one.
    let (mut classes, mut webs) = (0, 0);
    for c in 0..members.len() as u32 {
        classes += (find(&mut parent, c) == c) as u32;
        webs += (find(&mut web, c) == c) as u32;
    }
    vars.webs = vars.count - classes + webs;
    vars
}

#[cfg(test)]
mod tests {
    use super::{Key, Vars, merge_by};
    use crate::dex::{CatchHandler, CodeItem, TryBlock, insn::Insns};
    use crate::ir::{
        cfg::Cfg,
        dom::Dom,
        ssa::{Def, Ssa},
    };
    use crate::types::kind::{F, I, L};

    fn int(_: Option<u32>) -> Key<'static> {
        Key {
            kind: I,
            lits: u8::MAX,
            ty: None,
            alone: false,
        }
    }

    /// The SSA form of a method and its variables, each value's key given by the offset
    /// of the instruction defining it (`None` for phis and parameters); `edit` may change
    /// the SSA form first.
    fn vars_by(
        units: &[u16],
        registers: u16,
        tries: Vec<TryBlock>,
        key_at: &dyn Fn(Option<u32>) -> Key<'static>,
        edit: &dyn Fn(&Cfg, &mut Ssa),
    ) -> (Ssa, Vars) {
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers,
            ins: 0,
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
        let mut ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        edit(&cfg, &mut ssa);
        let key = |v: u32| {
            Some(key_at(match ssa.values[v as usize].def {
                Def::Insn(i) => Some(cfg.insns[i as usize].offset),
                _ => None,
            }))
        };
        let v = merge_by(&cfg, &ssa, &key);
        (ssa, v)
    }

    fn vars(units: &[u16], registers: u16) -> (Ssa, Vars) {
        vars_by(units, registers, Vec::new(), &int, &|_, _| {})
    }

    /// The phi arguments joined, copied as they interfere, of another kind, of another
    /// type.
    fn counts(v: &Vars) -> (u32, u32, u32, u32, u32) {
        (
            v.args,
            v.joined,
            v.interfering,
            v.kinds_apart,
            v.types_apart,
        )
    }

    #[test]
    fn branches_share_a_variable() {
        // const/4 v0, 0; if-eqz v0, L; const/4 v0, 1; L: return v0
        let (ssa, v) = vars(&[0x0012, 0x0038, 0x0003, 0x1012, 0x000f], 1);
        assert_eq!(ssa.phis.len(), 1);
        assert_eq!(counts(&v), (2, 2, 0, 0, 0));
        let p = &ssa.phis[0];
        assert!(
            p.args
                .iter()
                .all(|&a| v.of[a as usize] == v.of[p.value as usize])
        );
        assert_eq!(v.count, 1);
    }

    #[test]
    fn a_handler_sees_the_value_before_the_throw() {
        // const/4 v0, 0; try { div-int/lit8 v0, v0, 1; div-int/lit8 v0, v0, 1 }
        // goto H; H (also the catch-all handler): return v0. The handler's phi takes the
        // value before each division; the second division's result, live out of its
        // block along the normal edge, is not live along the exception edge where the
        // first's is: they do not interfere, and all four share one variable.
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
        let (ssa, v) = vars_by(&units, 1, tries, &int, &|_, _| {});
        assert_eq!(ssa.phis.len(), 1);
        assert_eq!(counts(&v), (3, 3, 0, 0, 0));
        assert_eq!(v.count, 1);
    }

    #[test]
    fn values_live_at_once_take_copies() {
        // const/4 v0, 0; const/4 v1, 1; if-eqz v0, L; const/4 v0, 2;
        // L: add-int/2addr v0, v1; return v0. The phi at L takes v1's value in place of
        // the first v0 (an SSA form no register gives): v1's value is still read after
        // the phi is defined, so the two interfere and the phi copies it.
        let units = [0x0012, 0x1112, 0x0038, 0x0003, 0x2012, 0x10b0, 0x000f];
        let swap = |_: &Cfg, ssa: &mut Ssa| {
            let one = ssa.values.iter().position(|x| x.reg == 1).expect("v1") as u32;
            ssa.phis[0].args[0] = one;
        };
        let (_, v) = vars_by(&units, 2, Vec::new(), &int, &swap);
        assert_eq!(counts(&v), (2, 1, 1, 0, 0));
        // Both arguments v1's value: only the phi, defined while that value is live,
        // interferes with it, and neither argument joins.
        let both = |_: &Cfg, ssa: &mut Ssa| {
            let one = ssa.values.iter().position(|x| x.reg == 1).expect("v1") as u32;
            ssa.phis[0].args = vec![one, one];
        };
        let (_, v) = vars_by(&units, 2, Vec::new(), &int, &both);
        assert_eq!(counts(&v), (2, 0, 2, 0, 0));
        // Unchanged, both arguments join.
        let (_, v) = vars_by(&units, 2, Vec::new(), &int, &|_, _| {});
        assert_eq!(counts(&v), (2, 2, 0, 0, 0));
    }

    #[test]
    fn kinds_and_types_keep_apart() {
        // const/4 v0, 0; if-eqz v0, L; const/4 v0, 1; L: return v0, the value at 3 of
        // another kind, or another reference type.
        let units = [0x0012, 0x0038, 0x0003, 0x1012, 0x000f];
        let float = |at: Option<u32>| Key {
            kind: if at == Some(3) { F } else { I },
            ..int(at)
        };
        let (_, v) = vars_by(&units, 1, Vec::new(), &float, &|_, _| {});
        assert_eq!(counts(&v), (2, 1, 0, 1, 0));
        let typed = |at: Option<u32>| Key {
            kind: L,
            ty: Some(if at == Some(3) { "LB;" } else { "LA;" }),
            ..int(at)
        };
        let (_, v) = vars_by(&units, 1, Vec::new(), &typed, &|_, _| {});
        assert_eq!(counts(&v), (2, 1, 0, 0, 1));
        // A literal joins a variable of any kind it may be, and none it may not.
        let lit = |at: Option<u32>| match at {
            Some(3) => Key {
                kind: 0,
                lits: I | F,
                ..int(at)
            },
            _ => Key { kind: F, ..int(at) },
        };
        let (_, v) = vars_by(&units, 1, Vec::new(), &lit, &|_, _| {});
        assert_eq!(counts(&v), (2, 2, 0, 0, 0));
        let lit_int = |at: Option<u32>| match at {
            Some(3) => Key {
                kind: 0,
                lits: I,
                ..int(at)
            },
            _ => Key { kind: F, ..int(at) },
        };
        let (_, v) = vars_by(&units, 1, Vec::new(), &lit_int, &|_, _| {});
        assert_eq!(counts(&v), (2, 1, 0, 1, 0));
    }
}
