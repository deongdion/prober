//! Pruned SSA form over registers (Cytron et al., with phis only where the register is
//! live). Each register slot is a variable; the result pseudo-register is one more.
//!
//! An exception edge carries the registers as they were before the throwing instruction
//! that ends its block: a handler's phi takes the value reaching that instruction, not
//! one it defines.

use std::ops::Range;

use super::{
    cfg::{Cfg, EdgeKind},
    dom::Dom,
    sem,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Def {
    /// A parameter register, set on entry.
    Param,
    /// Read before any write on some path (verified code has none).
    Undef,
    /// A phi of this block.
    Phi(u32),
    /// An instruction (index into [`Cfg::insns`]).
    Insn(u32),
}

#[derive(Debug, Clone, Copy)]
pub struct Value {
    pub reg: u32,
    pub def: Def,
}

#[derive(Debug, Clone)]
pub struct Phi {
    pub reg: u32,
    pub value: u32,
    /// One value per predecessor, in the order of the block's `preds`.
    pub args: Vec<u32>,
}

#[derive(Debug)]
pub struct Ssa {
    pub values: Vec<Value>,
    pub phis: Vec<Phi>,
    /// Phis of each block, as a range of `phis`.
    pub block_phis: Vec<Range<u32>>,
    /// Values each instruction reads, in [`sem::effect`] order: `uses[use_at[i]..use_at[i + 1]]`.
    pub uses: Vec<u32>,
    pub use_at: Vec<u32>,
    /// Values each instruction writes, likewise.
    pub defs: Vec<u32>,
    pub def_at: Vec<u32>,
}

const UNSET: u32 = u32::MAX;

/// The value of a register at the current point of renaming (by register stacks).
type TopFn<'a> = dyn FnMut(&Vec<Vec<u32>>, &mut Vec<Value>, u32) -> u32 + 'a;

/// Fixed-size bit set over registers.
#[derive(Clone)]
pub(super) struct Bits(Vec<u64>);

impl Bits {
    fn new(n: usize) -> Bits {
        Bits(vec![0; n.div_ceil(64)])
    }
    fn set(&mut self, i: u32) {
        self.0[i as usize / 64] |= 1 << (i % 64);
    }
    fn get(&self, i: u32) -> bool {
        self.0[i as usize / 64] >> (i % 64) & 1 != 0
    }
    /// `self |= a & !b`; whether `self` changed.
    fn or_minus(&mut self, a: &Bits, b: &Bits) -> bool {
        let mut changed = false;
        for ((s, a), b) in self.0.iter_mut().zip(&a.0).zip(&b.0) {
            let n = *s | (a & !b);
            changed |= n != *s;
            *s = n;
        }
        changed
    }
    fn or(&mut self, a: &Bits) {
        for (s, a) in self.0.iter_mut().zip(&a.0) {
            *s |= a;
        }
    }
}

/// Most words of register sets [`liveness`] goes over in all.
const LIVE_WORK: usize = 1 << 28;

/// Registers live into each block; `None` past `bound` words of register sets gone over
/// ([`LIVE_WORK`] for a method).
pub(super) fn liveness(
    cfg: &Cfg,
    dom: &Dom,
    effects: &[sem::Effect],
    bound: usize,
) -> Option<Vec<Bits>> {
    let n = cfg.blocks.len();
    let nregs = cfg.registers as usize + 1;
    // Per block: uses before any def (`ue`), all defs (`kill`), and defs before the
    // throwing last instruction (`kill_exc`; what an exception edge sees as written).
    let mut ue = vec![Bits::new(nregs); n];
    let mut kill = vec![Bits::new(nregs); n];
    let mut kill_exc = vec![Bits::new(nregs); n];
    for (b, blk) in cfg.blocks.iter().enumerate() {
        let throwing = cfg.throwing_end(b as u32);
        for i in blk.insns.clone() {
            let e = &effects[i as usize];
            for &r in &e.uses {
                if !kill[b].get(r) {
                    ue[b].set(r);
                }
            }
            if Some(i) == throwing {
                kill_exc[b] = kill[b].clone();
            }
            for &r in &e.defs {
                kill[b].set(r);
            }
        }
        if b == 0 {
            // The entry block writes the parameters.
            for r in cfg.registers - cfg.ins..cfg.registers {
                kill[b].set(r);
            }
        }
    }
    let mut live_in = ue.clone();
    let mut out_n = Bits::new(nregs);
    let mut out_e = Bits::new(nregs);
    // Blocks to look at again (their successors' sets grew), first in reverse order.
    let mut work: std::collections::VecDeque<u32> = dom.rpo.iter().rev().copied().collect();
    let mut queued = vec![false; n];
    for &b in &work {
        if let Some(q) = queued.get_mut(b as usize) {
            *q = true;
        }
    }
    let words = nregs.div_ceil(64);
    let mut work_left = bound;
    while let Some(b) = work.pop_front() {
        let b = b as usize;
        if let Some(q) = queued.get_mut(b) {
            *q = false;
        }
        let blk = cfg.blocks.get(b)?;
        work_left = work_left.checked_sub((blk.succs.len() + blk.preds.len() + 2) * words)?;
        out_n.0.fill(0);
        out_e.0.fill(0);
        for e in &blk.succs {
            let to = live_in.get(e.to as usize)?;
            if e.kind == EdgeKind::Exception {
                out_e.or(to);
            } else {
                out_n.or(to);
            }
        }
        let (Some(l), Some(k), Some(ke)) = (live_in.get_mut(b), kill.get(b), kill_exc.get(b))
        else {
            return None;
        };
        let mut c = l.or_minus(&out_n, k);
        c |= l.or_minus(&out_e, ke);
        if c {
            for &(p, _) in &blk.preds {
                if let Some(q) = queued.get_mut(p as usize)
                    && !*q
                {
                    *q = true;
                    work.push_back(p);
                }
            }
        }
    }
    Some(live_in)
}

/// Most phi arguments a method's SSA form may have in all, whatever its size (4 bytes
/// each, and more in the analyses after): far more than large methods have.
const MAX_ARGS: usize = 1 << 25;

impl Ssa {
    /// SSA form of `cfg`, for tests. Panics past the analysis limits; see
    /// [`Ssa::try_build`].
    #[cfg(test)]
    pub fn build(cfg: &Cfg, dom: &Dom) -> Ssa {
        Self::try_build(cfg, dom).expect("method within the analysis limits")
    }

    /// SSA form of `cfg`; `None` if its dominance frontiers, the work of placing phis, or
    /// the phis themselves (or their arguments, past [`MAX_ARGS`]) grow far beyond the
    /// method's size.
    pub fn try_build(cfg: &Cfg, dom: &Dom) -> Option<Ssa> {
        let n = cfg.blocks.len();
        let edges: usize = cfg.blocks.iter().map(|b| b.succs.len()).sum();
        let size = cfg.insns.len() + n + edges;
        let most = size.saturating_mul(16).saturating_add(1 << 20);
        let mut work_left: usize = 1 << 27;
        let mut phi_count = 0usize;
        let nregs = cfg.registers + 1;
        let mut effects: Vec<sem::Effect> = Vec::with_capacity(cfg.insns.len());
        for i in &cfg.insns {
            let mut e = sem::Effect::default();
            sem::effect(i, cfg.registers, &mut e);
            effects.push(e);
        }
        let live = liveness(cfg, dom, &effects, LIVE_WORK)?;
        let slots = cfg.pred_slots();
        // Blocks writing each register.
        let mut def_blocks: Vec<Vec<u32>> = vec![Vec::new(); nregs as usize];
        for r in cfg.registers - cfg.ins..cfg.registers {
            def_blocks[r as usize].push(0);
        }
        for (b, blk) in cfg.blocks.iter().enumerate() {
            for i in blk.insns.clone() {
                for &r in &effects[i as usize].defs {
                    let d = &mut def_blocks[r as usize];
                    if d.last() != Some(&(b as u32)) {
                        d.push(b as u32);
                    }
                }
            }
        }
        // Phi placement on iterated dominance frontiers, where the register is live.
        let df = dom.frontiers(cfg, most)?;
        let mut phi_regs: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut has_phi = vec![UNSET; n];
        let mut queued = vec![UNSET; n];
        let mut work: Vec<u32> = Vec::new();
        // A handler reading a register its throwing predecessor writes takes the value from
        // before the throw through a phi (renaming along the dominator tree alone would
        // give it the new value).
        let mut forced: Vec<Vec<u32>> = vec![Vec::new(); nregs as usize];
        for (y, blk) in cfg.blocks.iter().enumerate() {
            for &(p, kind) in &blk.preds {
                if kind != EdgeKind::Exception {
                    continue;
                }
                let last = cfg.blocks[p as usize].insns.end - 1;
                for &r in &effects[last as usize].defs {
                    let f = &mut forced[r as usize];
                    if live[y].get(r) && f.last() != Some(&(y as u32)) {
                        f.push(y as u32);
                    }
                }
            }
        }
        for r in 0..nregs {
            for &b in &def_blocks[r as usize] {
                queued[b as usize] = r;
                work.push(b);
            }
            for &y in &forced[r as usize] {
                if has_phi[y as usize] != r {
                    has_phi[y as usize] = r;
                    phi_regs[y as usize].push(r);
                    phi_count += 1;
                    if queued[y as usize] != r {
                        queued[y as usize] = r;
                        work.push(y);
                    }
                }
            }
            while let Some(b) = work.pop() {
                work_left = work_left.checked_sub(df[b as usize].len() + 1)?;
                for &y in &df[b as usize] {
                    if has_phi[y as usize] != r && live[y as usize].get(r) {
                        has_phi[y as usize] = r;
                        phi_regs[y as usize].push(r);
                        phi_count += 1;
                        if phi_count > most {
                            return None;
                        }
                        if queued[y as usize] != r {
                            queued[y as usize] = r;
                            work.push(y);
                        }
                    }
                }
            }
        }
        // The phis' arguments, one for each predecessor of their block: as many as
        // registers times the blocks that can throw into a handler, at most so many.
        let args = phi_regs
            .iter()
            .zip(&cfg.blocks)
            .fold(0usize, |a, (regs, blk)| {
                a.saturating_add(regs.len().saturating_mul(blk.preds.len()))
            });
        if args > MAX_ARGS {
            return None;
        }
        let mut values: Vec<Value> = Vec::new();
        let mut phis: Vec<Phi> = Vec::new();
        let mut block_phis: Vec<Range<u32>> = Vec::with_capacity(n);
        for (b, regs) in phi_regs.iter().enumerate() {
            let start = phis.len() as u32;
            for &r in regs {
                values.push(Value {
                    reg: r,
                    def: Def::Phi(b as u32),
                });
                phis.push(Phi {
                    reg: r,
                    value: values.len() as u32 - 1,
                    args: vec![UNSET; cfg.blocks[b].preds.len()],
                });
            }
            block_phis.push(start..phis.len() as u32);
        }
        // Renaming over the dominator tree.
        let mut uses: Vec<u32> = Vec::new();
        let mut use_at: Vec<u32> = vec![0; cfg.insns.len() + 1];
        let mut defs: Vec<u32> = Vec::new();
        let mut def_at: Vec<u32> = vec![0; cfg.insns.len() + 1];
        let mut uses_of: Vec<Vec<u32>> = vec![Vec::new(); cfg.insns.len()];
        let mut defs_of: Vec<Vec<u32>> = vec![Vec::new(); cfg.insns.len()];
        let mut current: Vec<Vec<u32>> = vec![Vec::new(); nregs as usize];
        let mut undef: Vec<u32> = vec![UNSET; nregs as usize];
        // Registers pushed by each open block, to pop on leaving it.
        let mut pushed: Vec<Vec<u32>> = vec![Vec::new(); n];
        let mut stack: Vec<(u32, bool)> = vec![(0, false)];
        let mut top = |current: &Vec<Vec<u32>>, values: &mut Vec<Value>, r: u32| -> u32 {
            match current[r as usize].last() {
                Some(&v) => v,
                None => {
                    if undef[r as usize] == UNSET {
                        values.push(Value {
                            reg: r,
                            def: Def::Undef,
                        });
                        undef[r as usize] = values.len() as u32 - 1;
                    }
                    undef[r as usize]
                }
            }
        };
        while let Some((b, leaving)) = stack.pop() {
            let bu = b as usize;
            if leaving {
                for &r in &pushed[bu] {
                    current[r as usize].pop();
                }
                continue;
            }
            stack.push((b, true));
            let mut push = |current: &mut Vec<Vec<u32>>, r: u32, v: u32| {
                current[r as usize].push(v);
                pushed[bu].push(r);
            };
            if b == 0 {
                for r in cfg.registers - cfg.ins..cfg.registers {
                    values.push(Value {
                        reg: r,
                        def: Def::Param,
                    });
                    push(&mut current, r, values.len() as u32 - 1);
                }
            }
            for p in block_phis[bu].clone() {
                let ph = &phis[p as usize];
                push(&mut current, ph.reg, ph.value);
            }
            let blk = &cfg.blocks[bu];
            let throwing = cfg.throwing_end(b);
            // Fills the phi arguments of successors along edges of `kind`.
            let fill = |phis: &mut Vec<Phi>,
                        current: &Vec<Vec<u32>>,
                        values: &mut Vec<Value>,
                        top: &mut TopFn<'_>,
                        exceptional: bool| {
                for (k, e) in blk.succs.iter().enumerate() {
                    if (e.kind == EdgeKind::Exception) != exceptional {
                        continue;
                    }
                    let slot = slots[b as usize][k] as usize;
                    for p in block_phis[e.to as usize].clone() {
                        let r = phis[p as usize].reg;
                        let v = top(current, values, r);
                        phis[p as usize].args[slot] = v;
                    }
                }
            };
            for i in blk.insns.clone() {
                let e = &effects[i as usize];
                for &r in &e.uses {
                    let v = top(&current, &mut values, r);
                    uses_of[i as usize].push(v);
                }
                if Some(i) == throwing {
                    fill(&mut phis, &current, &mut values, &mut top, true);
                }
                for &r in &e.defs {
                    values.push(Value {
                        reg: r,
                        def: Def::Insn(i),
                    });
                    let v = values.len() as u32 - 1;
                    push(&mut current, r, v);
                    defs_of[i as usize].push(v);
                }
            }
            fill(&mut phis, &current, &mut values, &mut top, false);
            for &c in dom.children[bu].iter().rev() {
                stack.push((c, false));
            }
        }
        for i in 0..cfg.insns.len() {
            use_at[i] = uses.len() as u32;
            uses.extend_from_slice(&uses_of[i]);
            def_at[i] = defs.len() as u32;
            defs.extend_from_slice(&defs_of[i]);
        }
        use_at[cfg.insns.len()] = uses.len() as u32;
        def_at[cfg.insns.len()] = defs.len() as u32;
        Some(Ssa {
            values,
            phis,
            block_phis,
            uses,
            use_at,
            defs,
            def_at,
        })
    }

    /// Reads of registers no write reaches (none in verified code).
    pub fn undefined_uses(&self) -> usize {
        self.uses
            .iter()
            .chain(self.phis.iter().flat_map(|p| &p.args))
            .filter(|&&v| {
                self.values
                    .get(v as usize)
                    .is_some_and(|x| x.def == Def::Undef)
            })
            .count()
    }

    /// The first instruction (or phi block) reading an unset register: (register, where).
    pub fn first_undefined(&self, cfg: &Cfg) -> Option<(u32, String)> {
        let undef = |v: u32| self.values[v as usize].def == Def::Undef;
        for i in 0..cfg.insns.len() {
            for &v in &self.uses[self.use_at[i] as usize..self.use_at[i + 1] as usize] {
                if undef(v) {
                    let ins = &cfg.insns[i];
                    return Some((
                        self.values[v as usize].reg,
                        format!("{:#x} {}", ins.offset, ins.info().name),
                    ));
                }
            }
        }
        for (b, r) in self.block_phis.iter().enumerate() {
            for p in r.clone() {
                if self.phis[p as usize].args.iter().any(|&v| undef(v)) {
                    let at = cfg.blocks[b].insns.start as usize;
                    return Some((
                        self.phis[p as usize].reg,
                        format!("phi at {:#x}", cfg.insns[at].offset),
                    ));
                }
            }
        }
        None
    }

    /// Whether [`Ssa::verify`] runs its data-flow check on `cfg` (states for every block of a
    /// very large method would take too much memory).
    pub fn fully_checked(cfg: &Cfg) -> bool {
        cfg.blocks.len().saturating_mul(cfg.registers as usize + 1) <= 1 << 26
    }

    /// Checks the form against an independent forward data flow over the graph: the value
    /// of each register reaching every point (an exception edge carries the values from
    /// before the throwing instruction). Every use must read the value reaching it, every
    /// phi argument the value leaving its predecessor, and phis have one argument per
    /// predecessor. The first broken rule.
    pub fn verify(&self, cfg: &Cfg, dom: &Dom) -> Result<(), String> {
        const UNKNOWN: u32 = u32::MAX;
        const CONFLICT: u32 = u32::MAX - 1;
        // Not written on entry: only a `Def::Undef` value of the register may be read.
        const ENTRY: u32 = u32::MAX - 2;
        let n = cfg.blocks.len();
        let nregs = cfg.registers as usize + 1;
        for (b, blk) in cfg.blocks.iter().enumerate() {
            for p in self.block_phis[b].clone() {
                let ph = &self.phis[p as usize];
                if ph.args.len() != blk.preds.len() {
                    return Err(format!("block {b}: phi argument count"));
                }
                let v = self.values.get(ph.value as usize).map(|v| (v.reg, v.def));
                if v != Some((ph.reg, Def::Phi(b as u32))) {
                    return Err(format!("block {b}: phi value"));
                }
            }
        }
        if !Self::fully_checked(cfg) {
            return Ok(());
        }
        let slots = cfg.pred_slots();
        let undef_of = |v: u32, r: u32| {
            self.values
                .get(v as usize)
                .is_some_and(|x| x.reg == r && x.def == Def::Undef)
        };
        let mut e = sem::Effect::default();
        // Runs block `b` from `state` (its entry state after phis), leaving the state at its
        // end, and in `before` the state before its throwing last instruction. Checks uses
        // and definitions if `check`.
        let mut run = |b: usize,
                       state: &mut Vec<u32>,
                       before: &mut Vec<u32>,
                       check: bool|
         -> Result<(), String> {
            let blk = &cfg.blocks[b];
            let throwing = cfg.throwing_end(b as u32);
            for i in blk.insns.clone() {
                if Some(i) == throwing {
                    before.clone_from(state);
                }
                sem::effect(&cfg.insns[i as usize], cfg.registers, &mut e);
                let iu = i as usize;
                let us = &self.uses[self.use_at[iu] as usize..self.use_at[iu + 1] as usize];
                let ds = &self.defs[self.def_at[iu] as usize..self.def_at[iu + 1] as usize];
                if check {
                    if us.len() != e.uses.len() || ds.len() != e.defs.len() {
                        return Err(format!("insn {i}: operand count"));
                    }
                    for (&v, &r) in us.iter().zip(&e.uses) {
                        let want = state[r as usize];
                        let ok = if want == ENTRY {
                            undef_of(v, r)
                        } else {
                            v == want
                        };
                        if !ok {
                            return Err(format!("insn {i}: use of v{r} reads the wrong value"));
                        }
                    }
                    for (&v, &r) in ds.iter().zip(&e.defs) {
                        let val = self.values[v as usize];
                        if val.reg != r || val.def != Def::Insn(i) {
                            return Err(format!("insn {i}: definition of v{r}"));
                        }
                    }
                }
                for (&v, &r) in ds.iter().zip(&e.defs) {
                    state[r as usize] = v;
                }
            }
            Ok(())
        };
        // Entry state of each block, before its phis.
        let mut ins: Vec<Vec<u32>> = vec![vec![UNKNOWN; nregs]; n];
        ins[0] = vec![ENTRY; nregs];
        for (k, v) in self.values.iter().enumerate() {
            if v.def == Def::Param {
                ins[0][v.reg as usize] = k as u32;
            }
        }
        let mut state = vec![0u32; nregs];
        let mut before = vec![0u32; nregs];
        let mut changed = true;
        let mut rounds = 0;
        while changed {
            changed = false;
            rounds += 1;
            if rounds > n + 2 {
                return Err("data flow does not settle".into());
            }
            for &b in &dom.rpo {
                let b = b as usize;
                state.clone_from(&ins[b]);
                for p in self.block_phis[b].clone() {
                    let ph = &self.phis[p as usize];
                    state[ph.reg as usize] = ph.value;
                }
                run(b, &mut state, &mut before, false)?;
                for edge in &cfg.blocks[b].succs {
                    let out = if edge.kind == EdgeKind::Exception {
                        &before
                    } else {
                        &state
                    };
                    let target = &mut ins[edge.to as usize];
                    for r in 0..nregs {
                        let (t, o) = (target[r], out[r]);
                        let merged = if o == UNKNOWN || t == o {
                            t
                        } else if t == UNKNOWN {
                            o
                        } else {
                            CONFLICT
                        };
                        if merged != t {
                            target[r] = merged;
                            changed = true;
                        }
                    }
                }
            }
        }
        // Final pass: uses (a register merged from different values is an error only when
        // read without a phi) and phi arguments.
        for (b, blk) in cfg.blocks.iter().enumerate() {
            state.clone_from(&ins[b]);
            for p in self.block_phis[b].clone() {
                let ph = &self.phis[p as usize];
                state[ph.reg as usize] = ph.value;
            }
            run(b, &mut state, &mut before, true)?;
            for (k, edge) in blk.succs.iter().enumerate() {
                let out = if edge.kind == EdgeKind::Exception {
                    &before
                } else {
                    &state
                };
                let slot = slots[b][k] as usize;
                if slot == u32::MAX as usize {
                    return Err("unmirrored edge".into());
                }
                for p in self.block_phis[edge.to as usize].clone() {
                    let ph = &self.phis[p as usize];
                    let want = out[ph.reg as usize];
                    let got = ph.args[slot];
                    let ok = if want == ENTRY {
                        undef_of(got, ph.reg)
                    } else {
                        got == want
                    };
                    if !ok {
                        return Err(format!(
                            "block {}: phi argument from {b} is not the value leaving it",
                            edge.to
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}
