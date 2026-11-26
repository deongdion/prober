#![allow(clippy::needless_range_loop, clippy::unnecessary_unwrap)]
//! Review tests: hand-made code items, a random-program fuzzer with an independent
//! trace oracle, brute-force dominators, and SSA mutation against the verifier.

use super::{
    cfg::{Cfg, EdgeKind},
    dom::Dom,
    sem,
    ssa::{Def, Ssa},
};
use crate::dex::{CatchHandler, CodeItem, TryBlock, insn::Insns};

pub fn item<'a>(bytes: &'a [u8], registers: u16, ins: u16, tries: Vec<TryBlock>) -> CodeItem<'a> {
    CodeItem {
        registers,
        ins,
        outs: 0,
        debug_info_off: 0,
        insns: Insns {
            bytes,
            file_offset: 0,
        },
        tries,
    }
}

pub fn bytes(units: &[u16]) -> Vec<u8> {
    units.iter().flat_map(|u| u.to_le_bytes()).collect()
}

fn all(units: &[u16], regs: u16, ins: u16, tries: Vec<TryBlock>) -> (Cfg, Dom, Ssa) {
    let b = bytes(units);
    let it = item(&b, regs, ins, tries);
    let cfg = Cfg::build(&it).expect("cfg");
    let dom = Dom::new(&cfg);
    let ssa = Ssa::build(&cfg, &dom);
    cfg.verify().expect("cfg verify");
    dom.verify(&cfg).expect("dom verify");
    ssa.verify(&cfg, &dom).expect("ssa verify");
    (cfg, dom, ssa)
}

fn catch_all(start: u32, count: u16, addr: u32) -> TryBlock {
    TryBlock {
        start,
        count,
        handlers: vec![CatchHandler { type_: None, addr }].into(),
    }
}

// ---------- small RNG ----------
pub struct Rng(u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    pub fn chance(&mut self, pct: u64) -> bool {
        self.next() % 100 < pct
    }
}

// ---------- trace oracle ----------
/// Runs random paths over the graph, tracking which SSA value each register holds, and
/// checks every use and phi argument. Independent of liveness, DF and the verifier.
pub fn trace_check(cfg: &Cfg, ssa: &Ssa, rng: &mut Rng, traces: usize) -> Result<(), String> {
    const UNSET: u32 = u32::MAX;
    let nregs = cfg.registers as usize + 1;
    let param = |r: u32| {
        ssa.values
            .iter()
            .position(|v| v.reg == r && v.def == Def::Param)
            .map(|k| k as u32)
    };
    let is_undef = |v: u32, r: u32| {
        ssa.values
            .get(v as usize)
            .is_some_and(|x| x.reg == r && x.def == Def::Undef)
    };
    let mut e = sem::Effect::default();
    for _ in 0..traces {
        let mut cur = vec![UNSET; nregs];
        for r in cfg.registers - cfg.ins..cfg.registers {
            cur[r as usize] = param(r).ok_or("no param value")?;
        }
        let mut b = 0usize;
        for _step in 0..300 {
            let blk = &cfg.blocks[b];
            let throwing = cfg.throwing_end(b as u32);
            let mut before: Option<Vec<u32>> = None;
            for i in blk.insns.clone() {
                if Some(i) == throwing {
                    before = Some(cur.clone());
                }
                sem::effect(&cfg.insns[i as usize], cfg.registers, &mut e);
                let iu = i as usize;
                let us = &ssa.uses[ssa.use_at[iu] as usize..ssa.use_at[iu + 1] as usize];
                let ds = &ssa.defs[ssa.def_at[iu] as usize..ssa.def_at[iu + 1] as usize];
                if us.len() != e.uses.len() || ds.len() != e.defs.len() {
                    return Err(format!("insn {i}: operand count"));
                }
                for (&v, &r) in us.iter().zip(&e.uses) {
                    let want = cur[r as usize];
                    let ok = if want == UNSET {
                        is_undef(v, r)
                    } else {
                        v == want
                    };
                    if !ok {
                        return Err(format!(
                            "insn {i} (block {b}): v{r} reads {v}, holds {want}"
                        ));
                    }
                }
                for (&v, &r) in ds.iter().zip(&e.defs) {
                    cur[r as usize] = v;
                }
            }
            // Pick an edge.
            let exc: Vec<_> = blk
                .succs
                .iter()
                .filter(|s| s.kind == EdgeKind::Exception)
                .collect();
            let norm: Vec<_> = blk
                .succs
                .iter()
                .filter(|s| s.kind != EdgeKind::Exception)
                .collect();
            let (edge, state) = if !exc.is_empty() && (norm.is_empty() || rng.chance(35)) {
                (*exc[rng.below(exc.len())], before.clone().unwrap())
            } else if !norm.is_empty() {
                (*norm[rng.below(norm.len())], cur.clone())
            } else {
                break;
            };
            let to = edge.to as usize;
            let slot = cfg.blocks[to]
                .preds
                .iter()
                .position(|&p| p == (b as u32, edge.kind))
                .ok_or("unmirrored")?;
            let mut next = state.clone();
            for p in ssa.block_phis[to].clone() {
                let ph = &ssa.phis[p as usize];
                let a = ph.args[slot];
                let want = state[ph.reg as usize];
                let ok = if want == UNSET {
                    is_undef(a, ph.reg)
                } else {
                    a == want
                };
                if !ok {
                    return Err(format!(
                        "phi v{} in block {to}, arg from {b} ({:?}) is {a}, holds {want}",
                        ph.reg, edge.kind
                    ));
                }
                next[ph.reg as usize] = ph.value;
            }
            cur = next;
            b = to;
        }
    }
    Ok(())
}

// ---------- random programs ----------
#[derive(Clone, Debug)]
enum Op {
    Const4(u32, u32),
    Add2(u32, u32),
    Div2(u32, u32),
    ConstWide(u32),
    MoveWide(u32, u32),
    AddLong2(u32, u32),
    DivLong2(u32, u32),
    IgetWide(u32, u32),
    Invoke(u32),
    MoveResult(u32),
    CheckCast(u32),
    MonEnter(u32),
    MonExit(u32),
    MoveExc(u32),
    IfEqz(u32, usize),
    Goto(usize),
    Switch(u32, Vec<usize>),
    Ret(u32),
    RetVoid,
    Throw(u32),
}

fn size(op: &Op) -> u32 {
    match op {
        Op::ConstWide(_) | Op::IgetWide(..) | Op::IfEqz(..) | Op::Goto(_) | Op::CheckCast(_) => 2,
        Op::Invoke(_) | Op::Switch(..) => 3,
        _ => 1,
    }
}

pub struct Prog {
    pub units: Vec<u16>,
    pub tries: Vec<TryBlock>,
    pub regs: u16,
    pub ins: u16,
}

pub fn random_prog(rng: &mut Rng, n: usize) -> Prog {
    let regs = 4u32;
    let mut ops: Vec<Op> = Vec::new();
    let r = |rng: &mut Rng| rng.below(4) as u32;
    let w = |rng: &mut Rng| rng.below(3) as u32;
    while ops.len() < n {
        let t = |rng: &mut Rng| rng.below(n + 4);
        let op = match rng.below(21) {
            0 | 1 => Op::Const4(r(rng), rng.below(8) as u32),
            2 => Op::Add2(r(rng), r(rng)),
            3 | 4 => Op::Div2(r(rng), r(rng)),
            5 => Op::ConstWide(w(rng)),
            6 => Op::MoveWide(w(rng), w(rng)),
            7 => Op::AddLong2(w(rng), w(rng)),
            8 | 9 => {
                ops.push(Op::Invoke(r(rng)));
                Op::MoveResult(r(rng))
            }
            10 => Op::CheckCast(r(rng)),
            11 => {
                if rng.chance(50) {
                    Op::MonEnter(r(rng))
                } else {
                    Op::MonExit(r(rng))
                }
            }
            12 | 13 => Op::IfEqz(r(rng), t(rng)),
            14 => Op::Goto(t(rng)),
            15 => {
                let k = 1 + rng.below(4);
                Op::Switch(r(rng), (0..k).map(|_| t(rng)).collect())
            }
            16 => Op::Ret(r(rng)),
            17 => Op::Throw(r(rng)),
            19 => Op::DivLong2(w(rng), w(rng)),
            20 => Op::IgetWide(w(rng), r(rng)),
            _ => Op::MoveExc(r(rng)),
        };
        ops.push(op);
    }
    ops.push(Op::RetVoid);
    // Targets must not be a move-result (keep them right after their invoke).
    let len = ops.len();
    let fix = |t: usize, ops: &Vec<Op>| {
        let mut t = t % len;
        while matches!(ops[t], Op::MoveResult(_)) {
            t = (t + 1) % len;
        }
        t
    };
    for k in 0..len {
        let o = ops[k].clone();
        ops[k] = match o {
            Op::IfEqz(a, t) => Op::IfEqz(a, fix(t, &ops)),
            Op::Goto(t) => Op::Goto(fix(t, &ops)),
            Op::Switch(a, ts) => Op::Switch(a, ts.into_iter().map(|t| fix(t, &ops)).collect()),
            o => o,
        };
    }
    let mut off = vec![0u32; len + 1];
    for k in 0..len {
        off[k + 1] = off[k] + size(&ops[k]);
    }
    let mut payload_at = off[len];
    let mut units: Vec<u16> = Vec::new();
    let mut payloads: Vec<(usize, Vec<u16>)> = Vec::new(); // (switch op, payload units)
    for (k, op) in ops.iter().enumerate() {
        if let Op::Switch(_, ts) = op {
            let mut p = vec![0x0100u16, ts.len() as u16, 0, 0];
            for &t in ts {
                let rel = off[t] as i32 - off[k] as i32;
                p.push(rel as u16);
                p.push((rel >> 16) as u16);
            }
            payloads.push((k, p));
        }
    }
    let mut payload_off = Vec::new();
    if payload_at % 2 == 1 {
        payload_at += 1;
    }
    for (_, p) in &payloads {
        payload_off.push(payload_at);
        payload_at += p.len() as u32;
    }
    let mut sw = 0;
    for (k, op) in ops.iter().enumerate() {
        let rel = |t: usize| (off[t] as i32 - off[k] as i32) as u16;
        match *op {
            Op::Const4(a, l) => units.push(0x12 | (a << 8) as u16 | (l << 12) as u16),
            Op::Add2(a, b) => units.push(0xb0 | (a << 8) as u16 | (b << 12) as u16),
            Op::Div2(a, b) => units.push(0xb3 | (a << 8) as u16 | (b << 12) as u16),
            Op::ConstWide(a) => units.extend([0x16 | (a << 8) as u16, 1]),
            Op::MoveWide(a, b) => units.push(0x04 | (a << 8) as u16 | (b << 12) as u16),
            Op::AddLong2(a, b) => units.push(0xbb | (a << 8) as u16 | (b << 12) as u16),
            Op::Invoke(a) => units.extend([0x1071, 0, a as u16]),
            Op::DivLong2(a, b) => units.push(0xbe | (a << 8) as u16 | (b << 12) as u16),
            Op::IgetWide(a, b) => units.extend([0x53 | (a << 8) as u16 | (b << 12) as u16, 0]),
            Op::MoveResult(a) => units.push(0x0a | (a << 8) as u16),
            Op::CheckCast(a) => units.extend([0x1f | (a << 8) as u16, 0]),
            Op::MonEnter(a) => units.push(0x1d | (a << 8) as u16),
            Op::MonExit(a) => units.push(0x1e | (a << 8) as u16),
            Op::MoveExc(a) => units.push(0x0d | (a << 8) as u16),
            Op::IfEqz(a, t) => units.extend([0x38 | (a << 8) as u16, rel(t)]),
            Op::Goto(t) => units.extend([0x29, rel(t)]),
            Op::Switch(a, _) => {
                let r = payload_off[sw] as i32 - off[k] as i32;
                sw += 1;
                units.extend([0x2b | (a << 8) as u16, r as u16, (r >> 16) as u16]);
            }
            Op::Ret(a) => units.push(0x0f | (a << 8) as u16),
            Op::RetVoid => units.push(0x0e),
            Op::Throw(a) => units.push(0x27 | (a << 8) as u16),
        }
    }
    if !payloads.is_empty() && units.len() % 2 == 1 {
        units.push(0);
    }
    for (_, p) in &payloads {
        units.extend(p);
    }
    // Non-overlapping try ranges with 1-2 handlers each.
    let mut tries = Vec::new();
    let mut at = 0usize;
    while at < len && tries.len() < 3 {
        let s = at + rng.below(len - at);
        let e = (s + 1 + rng.below(6)).min(len);
        let h = (0..1 + rng.below(2))
            .map(|_| CatchHandler {
                type_: if rng.chance(50) { None } else { Some(1) },
                addr: off[fix(rng.below(len), &ops)],
            })
            .collect();
        tries.push(TryBlock {
            start: off[s],
            count: (off[e] - off[s]) as u16,
            handlers: h,
        });
        at = e + rng.below(4);
    }
    let _ = regs;
    Prog {
        units,
        tries,
        regs: 4,
        ins: rng.below(3) as u16,
    }
}

// ---------- brute-force dominators ----------
fn brute_dom(cfg: &Cfg) -> Vec<Vec<bool>> {
    let n = cfg.blocks.len();
    let mut d = vec![vec![true; n]; n];
    d[0] = vec![false; n];
    d[0][0] = true;
    let mut changed = true;
    while changed {
        changed = false;
        for b in 1..n {
            let mut s = vec![true; n];
            for &(p, _) in &cfg.blocks[b].preds {
                for k in 0..n {
                    s[k] &= d[p as usize][k];
                }
            }
            s[b] = true;
            if s != d[b] {
                d[b] = s;
                changed = true;
            }
        }
    }
    d
}

fn check_dom(cfg: &Cfg, dom: &Dom) -> Result<(), String> {
    let n = cfg.blocks.len();
    let d = brute_dom(cfg);
    for b in 0..n {
        for a in 0..n {
            if dom.dominates(a as u32, b as u32) != d[b][a] {
                return Err(format!("dominates({a},{b})"));
            }
        }
        if b > 0 {
            // idom: strict dominator dominated by all other strict dominators.
            let sd: Vec<usize> = (0..n).filter(|&a| a != b && d[b][a]).collect();
            let id = *sd.iter().find(|&&x| sd.iter().all(|&y| d[x][y])).unwrap();
            if dom.idom[b] as usize != id {
                return Err(format!("idom({b}) = {} want {id}", dom.idom[b]));
            }
        }
    }
    let df = dom.frontiers(cfg, usize::MAX).expect("no limit");
    for x in 0..n {
        let mut want: Vec<u32> = (0..n)
            .filter(|&y| {
                cfg.blocks[y].preds.iter().any(|&(p, _)| d[p as usize][x]) && !(x != y && d[y][x])
            })
            .map(|y| y as u32)
            .collect();
        let mut got = df[x].clone();
        want.sort();
        got.sort();
        got.dedup();
        if want != got {
            return Err(format!("DF({x}) = {got:?} want {want:?}"));
        }
    }
    Ok(())
}

fn is_irreducible(cfg: &Cfg, d: &[Vec<bool>]) -> bool {
    // A retreating DFS edge whose target does not dominate its source.
    let n = cfg.blocks.len();
    let mut state = vec![0u8; n];
    let mut stack = vec![(0usize, 0usize)];
    state[0] = 1;
    let mut irr = false;
    while let Some(&mut (b, ref mut k)) = stack.last_mut() {
        if let Some(e) = cfg.blocks[b].succs.get(*k) {
            *k += 1;
            let t = e.to as usize;
            if state[t] == 0 {
                state[t] = 1;
                stack.push((t, 0));
            } else if state[t] == 1 && !d[b][t] {
                irr = true;
            }
        } else {
            state[b] = 2;
            stack.pop();
        }
    }
    irr
}

fn clone_ssa(s: &Ssa) -> Ssa {
    Ssa {
        values: s.values.clone(),
        phis: s.phis.clone(),
        block_phis: s.block_phis.clone(),
        uses: s.uses.clone(),
        use_at: s.use_at.clone(),
        defs: s.defs.clone(),
        def_at: s.def_at.clone(),
    }
}

#[test]
fn fuzz_random_programs() {
    let mut rng = Rng(0x9e3779b97f4a7c15);
    let (mut built, mut irr, mut with_exc) = (0, 0, 0);
    for it in 0..20000 {
        let n = 3 + rng.below(28);
        let p = random_prog(&mut rng, n);
        let b = bytes(&p.units);
        let ci = item(&b, p.regs, p.ins, p.tries.clone());
        let Ok(cfg) = Cfg::build(&ci) else { continue };
        built += 1;
        let dom = Dom::new(&cfg);
        let ssa = Ssa::build(&cfg, &dom);
        let ctx = || {
            format!(
                "iter {it}: units {:04x?} tries {:?} ins {}",
                p.units, p.tries, p.ins
            )
        };
        cfg.verify()
            .unwrap_or_else(|e| panic!("cfg {e}: {}", ctx()));
        dom.verify(&cfg)
            .unwrap_or_else(|e| panic!("dom {e}: {}", ctx()));
        check_dom(&cfg, &dom).unwrap_or_else(|e| panic!("brute dom {e}: {}", ctx()));
        ssa.verify(&cfg, &dom)
            .unwrap_or_else(|e| panic!("ssa {e}: {}", ctx()));
        trace_check(&cfg, &ssa, &mut rng, 40).unwrap_or_else(|e| panic!("trace {e}: {}", ctx()));
        if is_irreducible(&cfg, &brute_dom(&cfg)) {
            irr += 1;
        }
        if cfg
            .blocks
            .iter()
            .any(|b| b.succs.iter().any(|e| e.kind == EdgeKind::Exception))
        {
            with_exc += 1;
        }
    }
    eprintln!("fuzz: {built} graphs, {irr} irreducible, {with_exc} with exception edges");
    assert!(irr > 100 && with_exc > 1000);
}

/// Mutates valid SSA forms and compares the verifier with the trace oracle.
#[test]
fn mutation_verifier_vs_oracle() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    let (mut tried, mut oracle_caught, mut verify_caught, mut missed) = (0, 0, 0, 0);
    let mut samples = Vec::new();
    for _ in 0..6000 {
        let n = 3 + rng.below(20);
        let p = random_prog(&mut rng, n);
        let b = bytes(&p.units);
        let ci = item(&b, p.regs, p.ins, p.tries.clone());
        let Ok(cfg) = Cfg::build(&ci) else { continue };
        let dom = Dom::new(&cfg);
        let ssa = Ssa::build(&cfg, &dom);
        for _ in 0..4 {
            let mut m = clone_ssa(&ssa);
            let kind = rng.below(4);
            let desc;
            match kind {
                0 if !m.uses.is_empty() => {
                    // a use reads another value of the same register
                    let k = rng.below(m.uses.len());
                    let reg = m.values[m.uses[k] as usize].reg;
                    let cands: Vec<u32> = (0..m.values.len() as u32)
                        .filter(|&v| m.values[v as usize].reg == reg && v != m.uses[k])
                        .collect();
                    if cands.is_empty() {
                        continue;
                    }
                    m.uses[k] = cands[rng.below(cands.len())];
                    desc = "use";
                }
                1 if !m.phis.is_empty() => {
                    let k = rng.below(m.phis.len());
                    let reg = m.phis[k].reg;
                    let a = rng.below(m.phis[k].args.len());
                    let cands: Vec<u32> = (0..m.values.len() as u32)
                        .filter(|&v| m.values[v as usize].reg == reg && v != m.phis[k].args[a])
                        .collect();
                    if cands.is_empty() {
                        continue;
                    }
                    m.phis[k].args[a] = cands[rng.below(cands.len())];
                    desc = "phi arg";
                }
                2 if !m.phis.is_empty() => {
                    // drop a phi: its uses read its first argument instead
                    let k = rng.below(m.phis.len());
                    let (v, a0) = (m.phis[k].value, m.phis[k].args[0]);
                    for u in m.uses.iter_mut() {
                        if *u == v {
                            *u = a0;
                        }
                    }
                    for p in m.phis.iter_mut() {
                        for x in p.args.iter_mut() {
                            if *x == v {
                                *x = a0;
                            }
                        }
                    }
                    m.phis.remove(k);
                    for r in m.block_phis.iter_mut() {
                        if r.start > k as u32 {
                            r.start -= 1;
                        }
                        if r.end > k as u32 {
                            r.end -= 1;
                        }
                    }
                    desc = "drop phi";
                }
                3 if !m.phis.is_empty() => {
                    let k = rng.below(m.phis.len());
                    if m.phis[k].args.len() < 2 {
                        continue;
                    }
                    m.phis[k].args.swap(0, 1);
                    desc = "swap args";
                }
                _ => continue,
            }
            tried += 1;
            let o = trace_check(&cfg, &m, &mut rng, 200);
            let v = m.verify(&cfg, &dom);
            if o.is_err() {
                oracle_caught += 1;
            }
            if v.is_err() {
                verify_caught += 1;
            }
            if o.is_err() && v.is_ok() {
                missed += 1;
                if samples.len() < 3 {
                    samples.push(format!(
                        "{desc}: {} | {:04x?} {:?}",
                        o.unwrap_err(),
                        p.units,
                        p.tries
                    ));
                }
            }
        }
    }
    eprintln!(
        "mutations: {tried}, oracle rejects {oracle_caught}, verify rejects {verify_caught}, verify misses {missed}"
    );
    for s in &samples {
        eprintln!("  {s}");
    }
    assert_eq!(missed, 0);
}

// ---------- hand-made cases ----------

#[test]
fn wide_pairs() {
    // const-wide/16 v0, 1; move-wide v1, v0; add-long/2addr v1, v0 ; return-wide v1
    let (cfg, _, ssa) = all(&[0x0016, 1, 0x0104, 0x01bb, 0x0110], 3, 0, vec![]);
    // move-wide v1, v0 reads (v0, v1) from the const-wide.
    let us = &ssa.uses[ssa.use_at[1] as usize..ssa.use_at[2] as usize];
    assert!(
        us.iter()
            .all(|&v| ssa.values[v as usize].def == Def::Insn(0))
    );
    // add-long/2addr v1, v0 reads v1,v2 (move-wide) and v0 (const) and v1 (move-wide!)
    let us = &ssa.uses[ssa.use_at[2] as usize..ssa.use_at[3] as usize];
    let d: Vec<_> = us.iter().map(|&v| ssa.values[v as usize].def).collect();
    assert_eq!(d, [Def::Insn(1), Def::Insn(1), Def::Insn(0), Def::Insn(1)]);
    assert_eq!(cfg.blocks.len(), 2);
}

#[test]
fn move_result_after_invoke_in_try() {
    // 0 invoke-static {v0} ; 3 move-result v0 ; 4 return v0 ; 5 move-exception v1 ; 6 return v0
    let (cfg, _, ssa) = all(
        &[0x1071, 0, 0x0001, 0x000a, 0x000f, 0x000d, 0x000f],
        2,
        1,
        vec![catch_all(0, 3, 5)],
    );
    // The invoke ends block 1; move-result starts block 2 and reads the invoke's result.
    assert_eq!(cfg.blocks.len(), 4);
    let v = ssa.uses[ssa.use_at[1] as usize];
    assert_eq!(ssa.values[v as usize].def, Def::Insn(0));
    // The handler's v0 is the parameter (v1 is the parameter; v0 here: registers 2, ins 1)
    trace_check(&cfg, &ssa, &mut Rng(7), 50).unwrap();
}

#[test]
fn handler_is_normal_target_and_self_loop() {
    // synchronized-style: 0 monitor-enter v1 ; 1 div-int/2addr v0, v0 (try) ; 2 monitor-exit v1 (try)
    // 3 return v0 ; 4 move-exception v2 ; 5 monitor-exit v1 (try -> 4) ; 6 throw v2
    // handler at 4 also the fall target of nothing; add a goto into the handler: replace
    let units = [0x011d, 0x00b3, 0x011e, 0x000f, 0x020d, 0x011e, 0x0227];
    let tries = vec![catch_all(1, 2, 4), catch_all(5, 1, 4)];
    let (cfg, _, ssa) = all(&units, 3, 3, tries);
    trace_check(&cfg, &ssa, &mut Rng(3), 200).unwrap();
    // div in try falling into its own handler: 0 div-int/2addr v0, v1 (try -> 1) ; 1 return v0
    let (cfg, _, ssa) = all(&[0x10b3, 0x000f], 2, 2, vec![catch_all(0, 1, 1)]);
    assert_eq!(
        ssa.phis.len(),
        1,
        "forced phi on the merge of the normal and exception edge"
    );
    trace_check(&cfg, &ssa, &mut Rng(3), 50).unwrap();
}

#[test]
fn switch_duplicate_targets_and_loop_to_zero_and_handler_at_zero() {
    // 0 packed-switch v0, +6 ; 3 return v0 ; 4 nop(pad)... targets 3,3,3
    // payload at 4: 0x0100, 3, key(2), t0(2), t1(2), t2(2)
    let u = [0x002b, 4, 0, 0x000f, 0x0100, 3, 0, 0, 3, 0, 3, 0, 3, 0];
    let (cfg, _, _) = all(&u, 1, 1, vec![]);
    assert_eq!(cfg.blocks[1].succs.len(), 1);
    // loop to 0: 0 add-int/lit8 v0, v0, 1 ; 2 if-nez v0, -2 ; 4 return v0
    let (cfg, _, ssa) = all(&[0x00d8, 0x0100, 0x0039, 0xfffe, 0x000f], 1, 1, vec![]);
    assert_eq!(cfg.blocks[1].preds.len(), 2);
    assert_eq!(ssa.phis.len(), 1);
    // handler at 0: 0 add-int/lit8 v0,v0,1 ; 2 invoke-static {} (try -> 0) ; 5 return v0
    let (cfg, _, ssa) = all(
        &[0x00d8, 0x0100, 0x0071, 0, 0, 0x000f],
        1,
        1,
        vec![catch_all(2, 3, 0)],
    );
    assert!(
        cfg.blocks[1]
            .preds
            .iter()
            .any(|p| p.1 == EdgeKind::Exception)
    );
    assert_eq!(ssa.phis.len(), 1);
    trace_check(&cfg, &ssa, &mut Rng(5), 50).unwrap();
}

#[test]
fn fill_array_data() {
    // 0 const/4 v0,2 ; 1 new-array v0,v0,[I ; 3 fill-array-data v0,+4 ; 6 return-object v0
    // 7 nop ; 8 payload: 0x0300, width 4, size 2 (2 units), data 4 units
    let u = [
        0x2012, 0x0023, 0, 0x0026, 5, 0, 0x0011, 0, 0x0300, 4, 2, 0, 1, 0, 2, 0,
    ];
    let (cfg, _, _) = all(&u, 1, 0, vec![catch_all(3, 3, 6)]);
    assert!(
        cfg.blocks
            .iter()
            .any(|b| b.succs.iter().any(|e| e.kind == EdgeKind::Exception))
    );
}

/// Falling through into a payload is accepted: the edge skips the payload.
#[test]
fn falls_into_payload_is_accepted() {
    // 0 const/4 v0,0 ; 1 fill-array-data v0,+5 (to 6) ; 4 const/4 v0,1 ; 5 nop ;
    // 6 payload (array data, width 1, 0 elems: 4 units) ; 10 return v0
    let u = [0x0012, 0x0026, 5, 0, 0x1012, 0, 0x0300, 1, 0, 0, 0x000f];
    let b = bytes(&u);
    let r = Cfg::build(&item(&b, 1, 0, vec![]));
    eprintln!(
        "falls into payload: {:?}",
        r.as_ref().map(|c| c.blocks.len())
    );
    assert!(r.is_err(), "accepted");
}

/// Dom::verify accepts a dominator tree where every block's idom is the entry.
#[test]
fn dom_verify_accepts_flat_tree() {
    // 0 if-eqz v0, +3 ; 2 const/4 v0, 1 ; 3 return v0  (chain 1 -> 2 -> 3)
    let b = bytes(&[0x0038, 3, 0x1012, 0x000f]);
    let cfg = Cfg::build(&item(&b, 1, 1, vec![])).unwrap();
    let dom = Dom::new(&cfg);
    // Rebuild a Dom with every idom = 0 through the public constructor path is not
    // possible (fields private), so mutate idom only: dominates() keeps old pre/post.
    let mut flat = Dom::new(&cfg);
    for b in 1..flat.idom.len() {
        flat.idom[b] = 0;
    }
    assert_ne!(flat.idom, dom.idom);
    assert!(flat.verify(&cfg).is_err(), "verify accepted a wrong idom");
}

/// ins > registers: arithmetic underflow (panics in debug builds).
#[test]
fn ins_above_registers() {
    let b = bytes(&[0x000e]);
    assert!(Cfg::build(&item(&b, 1, 2, vec![])).is_err());
}

#[test]
#[ignore]
fn phase_times_try_chain() {
    for n in [5000usize, 10000, 20000] {
        let mut u: Vec<u16> = Vec::new();
        for _ in 0..n {
            u.extend([0x0071, 0, 0]);
        }
        u.push(0x000e); // return-void
        let h = u.len() as u32;
        u.extend([0x000d, 0x000e]);
        let tries: Vec<TryBlock> = (0..n)
            .step_by(20000)
            .map(|s| catch_all(s as u32 * 3, (20000.min(n - s) * 3) as u16, h))
            .collect();
        let b = bytes(&u);
        let it = item(&b, 1, 0, tries);
        let t = std::time::Instant::now();
        let cfg = Cfg::build(&it).unwrap();
        let t1 = t.elapsed();
        let dom = Dom::new(&cfg);
        let t2 = t.elapsed();
        let _df = dom.frontiers(&cfg, usize::MAX);
        let t3 = t.elapsed();
        let ssa = Ssa::build(&cfg, &dom);
        let t4 = t.elapsed();
        ssa.verify(&cfg, &dom).unwrap();
        let t5 = t.elapsed();
        eprintln!(
            "n={n}: cfg {:?} dom {:?} df {:?} ssa(incl. df) {:?} verify {:?}",
            t1,
            t2 - t1,
            t3 - t2,
            t4 - t3,
            t5 - t4
        );
    }
}

/// Packed-switch payload: (key 0) targets relative to the switch at `from`.
fn packed(targets: &[u32], from: u32) -> Vec<u16> {
    let mut u = vec![0x0100, targets.len() as u16, 0, 0];
    for &t in targets {
        let d = t.wrapping_sub(from);
        u.extend([d as u16, (d >> 16) as u16]);
    }
    u
}

/// Fan: a switch to `m` leaves, a chain of `k` blocks, a second switch to the same leaves.
/// Every chain block's dominance frontier holds every leaf (k times m entries).
fn fan(k: usize, m: usize) -> Vec<u16> {
    let b = 3 + 2 * k as u32;
    let l0 = b + 4;
    let mut p1 = l0 + m as u32;
    p1 += p1 % 2;
    let p2 = p1 + 4 + 2 * m as u32;
    let leaves: Vec<u32> = (0..m as u32).map(|j| l0 + j).collect();
    let mut u = vec![0x002b, p1 as u16, (p1 >> 16) as u16];
    for _ in 0..k {
        u.extend([0x0038, 2]);
    }
    let d = p2 - b;
    u.extend([0x002b, d as u16, (d >> 16) as u16, 0x000e]);
    u.extend(std::iter::repeat_n(0x000e, m));
    if u.len() % 2 == 1 {
        u.push(0);
    }
    u.extend(packed(&leaves, 0));
    u.extend(packed(&leaves, b));
    u
}

#[test]
fn fan_frontiers_are_refused_quickly() {
    let b = bytes(&fan(20000, 20000));
    let cfg = Cfg::build(&item(&b, 1, 0, vec![])).unwrap();
    let t = std::time::Instant::now();
    let dom = Dom::new(&cfg);
    assert!(Ssa::try_build(&cfg, &dom).is_none());
    assert!(t.elapsed().as_secs_f64() < 2.0, "{:?}", t.elapsed());
    // Small fans are built.
    let b = bytes(&fan(50, 50));
    let cfg = Cfg::build(&item(&b, 1, 0, vec![])).unwrap();
    let dom = Dom::new(&cfg);
    assert!(Ssa::try_build(&cfg, &dom).is_some());
    dom.verify(&cfg).unwrap();
}

/// `m` nested loop headers around a block writing `r` registers, all read after the loops:
/// a phi for every register at every header.
fn phi_bomb(m: u32, r: u32) -> Vec<u16> {
    let mut u: Vec<u16> = Vec::new();
    let heads: Vec<u32> = (0..m).collect();
    u.extend(std::iter::repeat_n(0x0000, m as usize)); // nop headers
    let defs = 3 * r;
    // if-nez v0 to the writes; else goto/32 over them.
    u.extend([0x0039, 5, 0x002a]);
    let over = 3 + defs;
    u.extend([over as u16, (over >> 16) as u16]);
    for x in 1..=r {
        u.extend([0x0003, x as u16, 0]);
    }
    // Back edges, innermost first: if-eqz v0 +4 (skip), goto/32 header.
    for k in (0..m).rev() {
        let at = u.len() as u32;
        u.extend([0x0038, 5]);
        let back = heads[k as usize].wrapping_sub(at + 2);
        u.extend([0x002a, back as u16, (back >> 16) as u16]);
    }
    for x in 1..=r {
        u.extend([0x0003, 0, x as u16]);
    }
    u.push(0x000e);
    u
}

#[test]
fn phi_bomb_is_refused() {
    // Small: a phi per register per header.
    let b = bytes(&phi_bomb(20, 50));
    let cfg = Cfg::build(&item(&b, 51, 0, vec![])).unwrap();
    let dom = Dom::new(&cfg);
    let ssa = Ssa::try_build(&cfg, &dom).unwrap();
    assert!(ssa.phis.len() >= 20 * 50, "{}", ssa.phis.len());
    ssa.verify(&cfg, &dom).unwrap();
    let (m, r) = (100u32, 65000u32);
    let b = bytes(&phi_bomb(m, r));
    let cfg = Cfg::build(&item(&b, (r + 1) as u16, 0, vec![])).unwrap();
    let t = std::time::Instant::now();
    let dom = Dom::new(&cfg);
    assert!(Ssa::try_build(&cfg, &dom).is_none());
    assert!(t.elapsed().as_secs_f64() < 5.0, "{:?}", t.elapsed());
}

#[test]
fn liveness_work_is_bounded() {
    // Blocks one after another, each a branch to the next: gone over once, the register
    // sets of 64 registers (2 words) are past a bound of 1 Mi words; of 16 (1), not.
    let mut u: Vec<u16> = Vec::new();
    for _ in 0..200_000 {
        u.extend([0x0038, 2]);
    }
    u.push(0x000e);
    let b = bytes(&u);
    let live = |registers: u16| {
        let it = item(&b, registers, 0, vec![]);
        let cfg = Cfg::build(&it).expect("cfg");
        let dom = Dom::new(&cfg);
        let effects: Vec<super::sem::Effect> = cfg
            .insns
            .iter()
            .map(|i| {
                let mut e = super::sem::Effect::default();
                super::sem::effect(i, cfg.registers, &mut e);
                e
            })
            .collect();
        super::ssa::liveness(&cfg, &dom, &effects, 1 << 20).is_some()
    };
    assert!(!live(64));
    assert!(live(16));
}

#[test]
fn many_blocks_are_too_large() {
    let mut u: Vec<u16> = Vec::new();
    for _ in 0..300_000 {
        u.extend([0x0038, 2]);
    }
    u.push(0x000e);
    let b = bytes(&u);
    assert!(matches!(
        Cfg::build(&item(&b, 1, 0, vec![])),
        Err(crate::ir::cfg::CfgError::TooLarge)
    ));
}

#[test]
fn verify_catches_flat_tree_above_1024() {
    for n in [1025usize, 5000] {
        let mut u: Vec<u16> = Vec::new();
        for _ in 0..n {
            u.extend([0x0038, 2]);
        }
        u.push(0x000e);
        let b = bytes(&u);
        let cfg = Cfg::build(&item(&b, 1, 0, vec![])).unwrap();
        let mut dom = Dom::new(&cfg);
        dom.verify(&cfg).unwrap();
        for b in 2..dom.idom.len() {
            dom.idom[b] = 1;
        }
        assert!(dom.verify(&cfg).is_err(), "n={n}");
    }
}

#[test]
fn wide_fan_dominators_are_quick() {
    // Each of `k` branches joins every one of `m` leaves: walking up the dominator tree
    // for every vertex took O(k * m).
    let b = bytes(&fan(50000, 50000));
    let cfg = Cfg::build(&item(&b, 1, 0, vec![])).unwrap();
    let t = std::time::Instant::now();
    let dom = Dom::new(&cfg);
    let took = t.elapsed();
    eprintln!("fan 50000: {took:?}");
    assert!(took.as_secs_f64() < 1.0, "{took:?}");
    dom.verify(&cfg).unwrap();
}

/// `n` units of `monitor-enter v0` (each can throw) and `return-void`.
fn throwing(n: usize) -> Vec<u8> {
    let mut u = vec![0x001d_u16; n];
    u.push(0x000e);
    bytes(&u)
}

#[test]
fn many_handlers() {
    use super::cfg::CfgError;
    let n = 5000;
    let b = throwing(n);
    let whole = |handlers: Vec<CatchHandler>| TryBlock {
        start: 0,
        count: n as u16,
        handlers: handlers.into(),
    };
    // One handler named over and over: one edge from each block.
    let same = vec![
        CatchHandler {
            type_: None,
            addr: 0
        };
        100_000
    ];
    let cfg = Cfg::build(&item(&b, 1, 0, vec![whole(same)]));
    assert!(cfg.is_ok_and(|c| c.blocks.iter().all(|b| b.succs.len() <= 2)));
    // Handlers enough to give every block thousands of edges: refused.
    let many = (0..4000)
        .map(|a| CatchHandler {
            type_: None,
            addr: a,
        })
        .collect();
    let cfg = Cfg::build(&item(&b, 1, 0, vec![whole(many)]));
    assert!(matches!(cfg, Err(CfgError::TooLarge)));
    // Ranges over one another, many times over the code: refused.
    let over = (0..100).map(|_| catch_all(0, n as u16, 0)).collect();
    let cfg = Cfg::build(&item(&b, 1, 0, over));
    assert!(matches!(cfg, Err(CfgError::TooLarge)));
}

#[test]
fn many_phi_arguments() {
    assert!(phi_arguments(200, 8400, 20).is_none());
    // Few registers, many handlers: under the bound the method's size gives, past the
    // fixed one.
    assert!(phi_arguments(16, 21000, 128).is_none());
    // Few of each: built.
    assert!(phi_arguments(4, 100, 4).is_some());
}

/// SSA form of `b` blocks each setting one of `r` registers and then able to throw into
/// each of `l` handlers, which read every register: a phi of each register in each
/// handler, with an argument for each block.
fn phi_arguments(r: u16, b: usize, l: usize) -> Option<Ssa> {
    let mut u: Vec<u16> = Vec::new();
    for i in 0..b {
        u.extend([0x13 | ((i as u16 % r) << 8), i as u16, 0x001d]);
    }
    u.push(0x000e);
    let code_end = u.len() as u32;
    let mut handlers = Vec::new();
    for _ in 0..l {
        handlers.push(CatchHandler {
            type_: Some(1),
            addr: u.len() as u32,
        });
        for x in 0..r {
            u.extend([0x02, x]);
        }
        u.push(0x000e);
    }
    let tries = vec![TryBlock {
        start: 0,
        count: code_end as u16,
        handlers: handlers.into(),
    }];
    let bs = bytes(&u);
    let it = item(&bs, r, 0, tries);
    let cfg = Cfg::build(&it).expect("cfg");
    let dom = Dom::new(&cfg);
    Ssa::try_build(&cfg, &dom)
}
