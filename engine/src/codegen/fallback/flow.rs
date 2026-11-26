//! Control flow as labeled blocks and loops instead of `goto` (after Ramsey, "Beyond
//! Relooper", for reducible graphs).
//!
//! Each block's code is followed in the dominator tree by the blocks it dominates. A
//! block entered by a forward edge from elsewhere than its immediate dominator, or by
//! two forward edges, is a join: it comes after a labeled block holding its immediate
//! dominator's code, and each edge to it is `break` out of that block. The others are
//! written where the edge leaves (inline). A block that is the target of an edge from
//! a block it dominates heads a `while (true)` loop around its code; that edge is
//! `continue`. Joins of one immediate dominator nest by reverse postorder, the last
//! outermost, so every forward edge leaves blocks that enclose it. A loop head's
//! dominated blocks outside its loop (its exits) are joins outside the loop, so loops
//! one after another do not nest. Code never runs off the end of a block or loop: every
//! exit is written.
//!
//! An exception edge is taken by a `catch` around the throwing statement, which leaves
//! like any branch: a handler is a join (or a loop head, for an edge back), never
//! inline. A retreating edge to a block that does not dominate its source (an
//! irreducible graph) has no form here. One kind is left out instead: a `monitor-exit`
//! throwing back to a handler that does not dominate it (a `synchronized` block's
//! handler, covering its own release, entered from two places). Its graph is planned
//! without those edges, which [`Plan::uncaught`] lists; any other gives `None`.

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::dex::{CodeItem, insn::Payload};
use crate::ir::{
    cfg::{Cfg, EdgeKind},
    dom::Dom,
};

/// How a written edge leaves its block.
#[derive(Debug, PartialEq, Eq)]
pub enum Exit {
    /// Out of the labeled block before the target.
    Break(u32),
    /// To the head of the loop of the target.
    Continue(u32),
    /// The target's code, written here.
    Inline(Vec<Node>),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Node {
    /// A block's statements; how each successor is reached (by a branch, falling
    /// through, or a `catch`), by successor.
    Block { block: u32, exits: Vec<(u32, Exit)> },
    /// `L: { .. }`, left to reach the block named.
    Labeled(u32, Vec<Node>),
    /// `L: while (true) { .. }` headed by the block named.
    Loop(u32, Vec<Node>),
}

/// Nesting (blocks, loops, inline code) past this many levels is not planned (`None`).
const MAX_DEPTH: usize = 400;

/// A method's code as nodes.
#[derive(Debug)]
pub struct Plan {
    pub nodes: Vec<Node>,
    /// Exception edges (block, handler) left out: no `catch` takes them.
    pub uncaught: HashSet<(u32, u32)>,
}

/// The method's code as nodes; `None` for an irreducible graph (but for the edges
/// [`Plan::uncaught`] leaves out) or one nested too deep. `code` gives the switches'
/// cases: one edge of the graph may be several of them.
pub fn plan(cfg: &Cfg, dom: &Dom, code: &CodeItem) -> Option<Plan> {
    if let Some(nodes) = plan_on(cfg, dom, code) {
        return Some(Plan {
            nodes,
            uncaught: HashSet::new(),
        });
    }
    let uncaught = released_back(cfg, dom)?;
    let reduced = without(cfg, &uncaught);
    let dom = Dom::new(&reduced);
    let nodes = plan_on(&reduced, &dom, code)?;
    Some(Plan { nodes, uncaught })
}

/// Whether `plan` writes `cfg` whole: starting with the entry block (0); each block once; at each, every edge (but those
/// left uncaught) once, as a `break` out of a labeled block around it named for the
/// target, a `continue` of a loop around it headed by the target, or the target's code
/// inline; a labeled block followed by its block's code, a loop starting with its
/// head's. The error says what is not so.
pub fn verify(plan: &Plan, cfg: &Cfg) -> Result<(), String> {
    // Every other block is placed by the edges into it; the entry by being first.
    match first_block(&plan.nodes) {
        Some(0) => {}
        Some(b) => return Err(format!("starts with block {b}, not the entry")),
        None => return Err("no first block (empty, or nested too deep)".to_string()),
    }
    let mut seen = vec![0u32; cfg.blocks.len()];
    let mut scopes: HashMap<(bool, u32), u32> = HashMap::new();
    walk(&plan.nodes, cfg, &plan.uncaught, &mut seen, &mut scopes, 0)?;
    match seen.iter().position(|&k| k != 1) {
        Some(b) => Err(format!(
            "block {b} written {} times",
            seen.get(b).copied().unwrap_or(0)
        )),
        None => Ok(()),
    }
}

/// The block whose code `nodes` starts with.
fn first_block(nodes: &[Node]) -> Option<u32> {
    let mut nodes = nodes;
    // Each step goes one level in: at most as many as levels.
    for _ in 0..=MAX_DEPTH + 1 {
        match nodes.first()? {
            Node::Block { block, .. } => return Some(*block),
            Node::Labeled(_, inner) | Node::Loop(_, inner) => nodes = inner,
        }
    }
    None
}

/// The scopes `walk` is in, as the number of times each is open: one more of `s`.
fn enter(scopes: &mut HashMap<(bool, u32), u32>, s: (bool, u32)) {
    *scopes.entry(s).or_insert(0) += 1;
}

/// One fewer of `s`, gone at none.
fn leave(scopes: &mut HashMap<(bool, u32), u32>, s: (bool, u32)) {
    if let Some(k) = scopes.get_mut(&s) {
        *k = k.saturating_sub(1);
        if *k == 0 {
            scopes.remove(&s);
        }
    }
}

fn walk(
    nodes: &[Node],
    cfg: &Cfg,
    uncaught: &HashSet<(u32, u32)>,
    seen: &mut [u32],
    scopes: &mut HashMap<(bool, u32), u32>,
    depth: usize,
) -> Result<(), String> {
    if depth > MAX_DEPTH + 1 {
        return Err("nested too deep".to_string());
    }
    for (k, n) in nodes.iter().enumerate() {
        match n {
            Node::Block { block, exits } => {
                let b = *block;
                *seen
                    .get_mut(b as usize)
                    .ok_or_else(|| format!("no block {b}"))? += 1;
                let blk = cfg.blocks.get(b as usize).ok_or("no block")?;
                let want: BTreeSet<u32> = blk
                    .succs
                    .iter()
                    .filter(|e| e.kind != EdgeKind::Exception || !uncaught.contains(&(b, e.to)))
                    .map(|e| e.to)
                    .collect();
                let have: BTreeSet<u32> = exits.iter().map(|(t, _)| *t).collect();
                if have.len() != exits.len() || want != have {
                    return Err(format!("block {b}: edges {want:?}, written {have:?}"));
                }
                for (t, x) in exits {
                    match x {
                        Exit::Break(c) if c == t && scopes.contains_key(&(false, *c)) => {}
                        Exit::Continue(h) if h == t && scopes.contains_key(&(true, *h)) => {}
                        Exit::Inline(inner) if first_block(inner) == Some(*t) => {
                            walk(inner, cfg, uncaught, seen, scopes, depth + 1)?;
                        }
                        _ => return Err(format!("block {b}: edge to {t} not in place")),
                    }
                }
            }
            Node::Labeled(c, inner) => {
                if nodes
                    .get(k + 1)
                    .and_then(|n| first_block(std::slice::from_ref(n)))
                    != Some(*c)
                {
                    return Err(format!("labeled block {c} not followed by its code"));
                }
                enter(scopes, (false, *c));
                walk(inner, cfg, uncaught, seen, scopes, depth + 1)?;
                leave(scopes, (false, *c));
            }
            Node::Loop(h, inner) => {
                if first_block(inner) != Some(*h) {
                    return Err(format!("loop {h} not starting with its head"));
                }
                enter(scopes, (true, *h));
                walk(inner, cfg, uncaught, seen, scopes, depth + 1)?;
                leave(scopes, (true, *h));
            }
        }
    }
    Ok(())
}

/// The exception edges from a `monitor-exit` to a handler before it that does not
/// dominate it; `None` if there are none.
fn released_back(cfg: &Cfg, dom: &Dom) -> Option<HashSet<(u32, u32)>> {
    let n = cfg.blocks.len();
    if dom.rpo.len() != n {
        return None;
    }
    let mut order = vec![0u32; n];
    for (k, &b) in dom.rpo.iter().enumerate() {
        *order.get_mut(b as usize)? = k as u32;
    }
    let mut out = HashSet::new();
    for (b, blk) in cfg.blocks.iter().enumerate() {
        let b = b as u32;
        let releases = blk
            .insns
            .end
            .checked_sub(1)
            .filter(|_| !blk.insns.is_empty())
            .and_then(|l| cfg.insns.get(l as usize))
            .is_some_and(|i| i.opcode == 0x1e);
        if !releases {
            continue;
        }
        for e in blk.succs.iter().filter(|e| e.kind == EdgeKind::Exception) {
            if !dom.dominates(e.to, b) && order.get(e.to as usize)? <= order.get(b as usize)? {
                out.insert((b, e.to));
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// `cfg` without the edges `gone`.
fn without(cfg: &Cfg, gone: &HashSet<(u32, u32)>) -> Cfg {
    let mut blocks = cfg.blocks.clone();
    for (b, blk) in blocks.iter_mut().enumerate() {
        let b = b as u32;
        blk.succs
            .retain(|e| e.kind != EdgeKind::Exception || !gone.contains(&(b, e.to)));
        blk.preds
            .retain(|&(p, k)| k != EdgeKind::Exception || !gone.contains(&(p, b)));
    }
    Cfg {
        insns: cfg.insns.clone(),
        blocks,
        registers: cfg.registers,
        ins: cfg.ins,
        unreachable: cfg.unreachable,
    }
}

fn plan_on(cfg: &Cfg, dom: &Dom, code: &CodeItem) -> Option<Vec<Node>> {
    let n = cfg.blocks.len();
    if dom.idom.len() != n || dom.children.len() != n || dom.rpo.len() != n {
        return None;
    }
    let mut order = vec![0u32; n];
    for (k, &b) in dom.rpo.iter().enumerate() {
        *order.get_mut(b as usize)? = k as u32;
    }
    // Edges into each block that are not back edges.
    let mut forward = vec![0u32; n];
    let mut header = vec![false; n];
    for (b, blk) in cfg.blocks.iter().enumerate() {
        for e in &blk.succs {
            let t = e.to as usize;
            if t >= n {
                return None;
            }
            if dom.dominates(e.to, b as u32) {
                header[t] = true;
            } else if order[t] <= order[b] {
                return None;
            } else {
                forward[t] += 1;
            }
        }
    }
    let (loop_of, parent) = loops(cfg, &order, &header)?;
    let shared = shared(cfg, code)?;
    let thrown = cfg
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, blk)| {
            blk.succs
                .iter()
                .filter(|e| e.kind == EdgeKind::Exception)
                .map(move |e| (b as u32, e.to))
        })
        .collect();
    let span = spans(&parent)?;
    let p = Planner {
        shared,
        thrown,
        span,
        cfg,
        dom,
        order,
        forward,
        header,
        loop_of,
    };
    p.tree(0, 0)
}

const NONE: u32 = u32::MAX;

/// (block, successor) pairs that the block's branch reaches from more than one place
/// (switch cases with one target, a case or an `if` going where it falls through): one
/// edge in the graph, but its target cannot be written inline at each.
fn shared(cfg: &Cfg, code: &CodeItem) -> Option<HashSet<(u32, u32)>> {
    let mut block_at: HashMap<u32, u32> = HashMap::new();
    for (b, blk) in cfg.blocks.iter().enumerate() {
        if let Some(i) = cfg.insns.get(blk.insns.start as usize) {
            block_at.insert(i.offset, b as u32);
        }
    }
    let mut out = HashSet::new();
    let mut sites: HashMap<u32, u32> = HashMap::new();
    for (b, blk) in cfg.blocks.iter().enumerate() {
        let Some(last) = blk.insns.end.checked_sub(1) else {
            continue;
        };
        let Some(i) = cfg
            .insns
            .get(last as usize)
            .filter(|_| !blk.insns.is_empty())
        else {
            continue;
        };
        // The fall-through successor: the graph adds it first.
        let fall = blk
            .succs
            .iter()
            .find(|e| e.kind != EdgeKind::Exception)
            .map(|e| e.to);
        match i.opcode {
            0x32..=0x3d => {
                let t = *block_at.get(&i.target_offset())?;
                if Some(t) == fall {
                    out.insert((b as u32, t));
                }
                continue;
            }
            0x2b | 0x2c => {
                let rel = match code.insns.payload(i.target_offset()).ok()? {
                    Payload::PackedSwitch { targets, .. } => targets,
                    Payload::SparseSwitch { targets, .. } => targets,
                    Payload::FillArrayData { .. } => return None,
                };
                for r in rel {
                    let off = (i.offset as i64 + r as i64) as u32;
                    *sites.entry(*block_at.get(&off)?).or_default() += 1;
                }
            }
            _ => continue,
        }
        if let Some(f) = fall {
            *sites.entry(f).or_default() += 1;
        }
        out.extend(
            sites
                .drain()
                .filter(|&(_, k)| k > 1)
                .map(|(t, _)| (b as u32, t)),
        );
    }
    Some(out)
}

/// Natural loops: per block the head of the innermost loop holding it (a head its own),
/// and per head the head of the loop around it. A loop holds its head and the blocks
/// that reach a back edge to it without passing the head.
fn loops(cfg: &Cfg, order: &[u32], header: &[bool]) -> Option<(Vec<u32>, Vec<u32>)> {
    let n = cfg.blocks.len();
    let mut loop_of = vec![NONE; n];
    let mut parent = vec![NONE; n];
    let mut heads: Vec<u32> = (0..n as u32).filter(|&b| header[b as usize]).collect();
    // Inner loops first: a loop's head is dominated by, so after, the heads around it.
    heads.sort_by_key(|&h| std::cmp::Reverse(order.get(h as usize).copied().unwrap_or(0)));
    for &h in &heads {
        *loop_of.get_mut(h as usize)? = h;
    }
    // Per head, a head of a loop around it (`NONE` for itself), the steps to the
    // outermost one shortened as they are taken.
    let mut top = vec![NONE; n];
    let outermost = |top: &mut [u32], x: u32| -> Option<u32> {
        // Each step goes out at least one loop: at most as many steps as heads.
        let mut r = x;
        let mut steps = 0;
        loop {
            let p = *top.get(r as usize)?;
            if p == NONE {
                break;
            }
            r = p;
            steps += 1;
            if steps > n {
                return None;
            }
        }
        // Every head passed has the outermost one as its own.
        let mut y = x;
        while y != r {
            let slot = top.get_mut(y as usize)?;
            let next = *slot;
            *slot = r;
            y = next;
        }
        Some(r)
    };
    for &h in &heads {
        let blk = cfg.blocks.get(h as usize)?;
        let mut work: Vec<u32> = blk
            .preds
            .iter()
            // Back edges: with a reducible graph, those to a block no later.
            .filter(|&&(p, _)| order.get(h as usize) <= order.get(p as usize))
            .map(|&(p, _)| p)
            .collect();
        while let Some(m) = work.pop() {
            let l = *loop_of.get(m as usize)?;
            if l == NONE {
                loop_of[m as usize] = h;
                let preds = &cfg.blocks.get(m as usize)?.preds;
                work.extend(preds.iter().map(|&(p, _)| p));
                continue;
            }
            // In a loop already found (or this one): its outermost head joins this loop.
            let x = outermost(&mut top, l)?;
            if x != h {
                *parent.get_mut(x as usize)? = h;
                *top.get_mut(x as usize)? = h;
                let preds = &cfg.blocks.get(x as usize)?.preds;
                work.extend(preds.iter().map(|&(p, _)| p));
            }
        }
    }
    Some((loop_of, parent))
}

/// Per head, the first and last place of the heads in its loop (its own the first) in an
/// order of the loops each inside the one around it: a loop holds another when its span
/// holds the other's.
fn spans(parent: &[u32]) -> Option<Vec<(u32, u32)>> {
    let n = parent.len();
    let mut kids: Vec<Vec<u32>> = vec![Vec::new(); n];
    let mut roots = Vec::new();
    for (x, &p) in parent.iter().enumerate() {
        if p == NONE {
            roots.push(x as u32);
        } else {
            kids.get_mut(p as usize)?.push(x as u32);
        }
    }
    let mut span = vec![(NONE, NONE); n];
    let mut next = 0u32;
    // Heads entered, with how many of their loops are done.
    let mut stack: Vec<(u32, usize)> = Vec::new();
    for r in roots {
        stack.push((r, 0));
        span.get_mut(r as usize)?.0 = next;
        next += 1;
        while let Some((x, k)) = stack.last_mut() {
            let x = *x;
            match kids.get(x as usize)?.get(*k) {
                Some(&c) => {
                    *k += 1;
                    span.get_mut(c as usize)?.0 = next;
                    next += 1;
                    stack.push((c, 0));
                }
                None => {
                    span.get_mut(x as usize)?.1 = next;
                    stack.pop();
                }
            }
        }
    }
    Some(span)
}

struct Planner<'a> {
    shared: HashSet<(u32, u32)>,
    /// (block, successor) pairs joined by an exception edge.
    thrown: HashSet<(u32, u32)>,
    /// [`spans`] of the loop heads.
    span: Vec<(u32, u32)>,
    cfg: &'a Cfg,
    dom: &'a Dom,
    order: Vec<u32>,
    forward: Vec<u32>,
    header: Vec<bool>,
    loop_of: Vec<u32>,
}

impl Planner<'_> {
    /// Whether `c` is in the loop headed by `h`.
    fn in_loop(&self, c: u32, h: u32) -> bool {
        let x = self.loop_of.get(c as usize).copied().unwrap_or(NONE);
        match (self.span.get(x as usize), self.span.get(h as usize)) {
            (Some(&(xa, xb)), Some(&(ha, hb))) => x != NONE && ha <= xa && xb <= hb && ha != NONE,
            _ => false,
        }
    }

    /// Whether `c`, dominated by `b`, is outside the loop `b` heads.
    fn exit_of(&self, b: u32, c: u32) -> bool {
        self.header.get(b as usize) == Some(&true) && !self.in_loop(c, b)
    }

    /// Whether the edge from `b` to `t` is written as `t`'s code there: a normal edge,
    /// `t` with no other way in (a switch case too, in braces after its `case`), and not
    /// an exit of the loop `b` heads.
    fn inline(&self, b: u32, t: u32) -> bool {
        !self.thrown.contains(&(b, t))
            && !self.exit_of(b, t)
            && !self.shared.contains(&(b, t))
            && self.dom.idom.get(t as usize) == Some(&b)
            && self.forward.get(t as usize) == Some(&1)
            && !self.dom.dominates(t, b)
    }

    /// Whether some edge reaches `t` by `break`.
    fn joined(&self, t: u32) -> bool {
        self.cfg.blocks.get(t as usize).is_some_and(|blk| {
            blk.preds
                .iter()
                .any(|&(p, _)| !self.dom.dominates(t, p) && !self.inline(p, t))
        })
    }

    /// `b`'s code and that of the blocks it dominates; `depth` counts the levels of
    /// nesting around it.
    fn tree(&self, b: u32, depth: usize) -> Option<Vec<Node>> {
        let blk = self.cfg.blocks.get(b as usize)?;
        let mut kids: Vec<u32> = self.dom.children.get(b as usize)?.clone();
        kids.sort_by_key(|&c| self.order.get(c as usize).copied().unwrap_or(0));
        // Blocks reached only through exceptions: after the code, inside every label
        // (and the loop, if in it).
        let (mut joins, mut exits_out, mut thrown_in, mut thrown_out) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for c in kids {
            let out = self.exit_of(b, c);
            if self.joined(c) {
                if out { &mut exits_out } else { &mut joins }.push(c);
            } else if !self.inline(b, c) {
                if out { &mut thrown_out } else { &mut thrown_in }.push(c);
            }
        }
        let head = self.header.get(b as usize) == Some(&true);
        // The levels each node is nested in (bounding the depth of writing and dropping
        // them): `b`'s code in all the labeled blocks and the loop; a join's code in the
        // joins' blocks after its own, the loop, and the exits' blocks; an exit's in the
        // exits' blocks after its own.
        let (j, x, h) = (joins.len(), exits_out.len(), usize::from(head));
        let depth = depth + 1;
        if depth + j + x + h > MAX_DEPTH {
            return None;
        }
        let inside = depth + j + x + h;
        let mut exits: Vec<(u32, Exit)> = Vec::new();
        let mut seen: HashSet<u32> = HashSet::new();
        for e in &blk.succs {
            if !seen.insert(e.to) {
                continue;
            }
            let x = if self.dom.dominates(e.to, b) {
                Exit::Continue(e.to)
            } else if self.inline(b, e.to) {
                Exit::Inline(self.tree(e.to, inside)?)
            } else {
                Exit::Break(e.to)
            };
            exits.push((e.to, x));
        }
        let mut inner = vec![Node::Block { block: b, exits }];
        for c in thrown_in {
            inner.extend(self.tree(c, inside)?);
        }
        for (k, c) in joins.into_iter().enumerate() {
            let mut next = vec![Node::Labeled(c, inner)];
            next.extend(self.tree(c, depth + (j - k - 1) + h + x)?);
            inner = next;
        }
        if head {
            inner = vec![Node::Loop(b, inner)];
        }
        for c in thrown_out {
            inner.extend(self.tree(c, depth + x)?);
        }
        for (k, c) in exits_out.into_iter().enumerate() {
            let mut next = vec![Node::Labeled(c, inner)];
            next.extend(self.tree(c, depth + (x - k - 1))?);
            inner = next;
        }
        Some(inner)
    }
}

#[cfg(test)]
mod tests {
    use super::{Exit, Node, plan, verify};
    use crate::dex::{CatchHandler, CodeItem, TryBlock, insn::Insns};
    use crate::ir::{cfg::Cfg, dom::Dom};

    /// The plan of a method, its blocks named by their first instruction's offset
    /// (the entry block, empty, as 0xffff).
    fn shape(units: &[u16], registers: u16, ins: u16, tries: Vec<TryBlock>) -> Option<String> {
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
        let p = plan(&cfg, &dom, &code)?;
        assert_eq!(verify(&p, &cfg), Ok(()));
        let p = p.nodes;
        let name = |b: u32| {
            let blk = &cfg.blocks[b as usize];
            if blk.insns.is_empty() {
                "E".to_string()
            } else {
                format!("{:x}", cfg.insns[blk.insns.start as usize].offset)
            }
        };
        fn write(nodes: &[Node], name: &dyn Fn(u32) -> String, s: &mut String) {
            for n in nodes {
                match n {
                    Node::Block { block, exits } => {
                        s.push_str(&name(*block));
                        for (_, x) in exits {
                            match x {
                                Exit::Break(t) => s.push_str(&format!(" b{}", name(*t))),
                                Exit::Continue(t) => s.push_str(&format!(" c{}", name(*t))),
                                Exit::Inline(inner) => {
                                    s.push_str(" (");
                                    write(inner, name, s);
                                    s.push(')');
                                }
                            }
                        }
                        s.push(';');
                    }
                    Node::Labeled(t, inner) => {
                        s.push_str(&format!("L{}{{", name(*t)));
                        write(inner, name, s);
                        s.push('}');
                    }
                    Node::Loop(t, inner) => {
                        s.push_str(&format!("W{}{{", name(*t)));
                        write(inner, name, s);
                        s.push('}');
                    }
                }
            }
        }
        let mut s = String::new();
        write(&p, &name, &mut s);
        Some(s)
    }

    #[test]
    fn an_if_joins_after_a_labeled_block() {
        // 0: if-eqz v0, 3; 2: const/4 v0, 1; 3: return v0. The `if` falls through to 2
        // (inline) or leaves the block before 3, the join; so does 2.
        let s = shape(&[0x0038, 0x0003, 0x1012, 0x000f], 1, 1, Vec::new());
        assert_eq!(s.as_deref(), Some("E (L3{0 (2 b3;) b3;}3;);"));
    }

    #[test]
    fn joins_nest_the_last_outermost() {
        // 0: if-eqz v0, 4; 2: if-nez v0, 5; 4: const/4 v0, 1; 5: return v0. 4 and 5
        // are joins of 0; 4 breaks to 5, so 5's block holds 4's code.
        let units = [0x0038, 0x0004, 0x0039, 0x0003, 0x1012, 0x000f];
        let s = shape(&units, 1, 1, Vec::new());
        assert_eq!(s.as_deref(), Some("E (L5{L4{0 (2 b4 b5;) b4;}4 b5;}5;);"));
    }

    #[test]
    fn an_if_to_where_it_falls_is_a_join() {
        // 0: if-eqz v0, 2; 2: return v0. One edge to 2, from two places: written once,
        // after a block both leave.
        let s = shape(&[0x0038, 0x0002, 0x000f], 1, 1, Vec::new());
        assert_eq!(s.as_deref(), Some("E (L2{0 b2;}2;);"));
    }

    #[test]
    fn switch_cases_with_one_target_are_a_join() {
        // 0: packed-switch v0, 6; 3: return v0; 4: const/4 v0, 1; 5: return v0;
        // 6: payload: cases 1 and 2 both to 4. One case alone (to 3) stays inline.
        let units = [
            0x002b, 0x0006, 0x0000, 0x000f, 0x1012, 0x000f, 0x0100, 0x0002, 0x0001, 0x0000, 0x0004,
            0x0000, 0x0004, 0x0000,
        ];
        let s = shape(&units, 1, 1, Vec::new());
        assert_eq!(s.as_deref(), Some("E (L4{0 (3;) b4;}4;);"));
    }

    #[test]
    fn an_if_else_writes_both_arms_inline() {
        // 0: if-eqz v0, 4; 2: const/4 v0, 1; 3: return v0; 4: return v0.
        let s = shape(&[0x0038, 0x0004, 0x1012, 0x000f, 0x000f], 1, 1, Vec::new());
        assert_eq!(s.as_deref(), Some("E (0 (2;) (4;););"));
    }

    #[test]
    fn a_loop_with_its_test_at_the_bottom() {
        // 0: goto 3; 1: add-int/lit8 v0, v0, 1 (1-2); 3: if-nez v0, 1; 5: return v0.
        // Entered at the test (3), not at the code before it in the file.
        let units = [0x0328, 0x00d8, 0x0100, 0x0039, 0xfffe, 0x000f];
        let s = shape(&units, 1, 1, Vec::new());
        // The exit (5) after the loop, not in it.
        assert_eq!(s.as_deref(), Some("E (0 (L5{W3{3 b5 (1 c3;);}}5;););"));
    }

    #[test]
    fn loops_one_after_another_do_not_nest() {
        // 0: add-int/lit8 v0, v0, 1; 2: if-nez v0, 0; 4: add-int/lit8 v0, v0, 1;
        // 6: if-nez v0, 4; 8: return v0.
        let units = [
            0x00d8, 0x0100, 0x0039, 0xfffe, 0x00d8, 0x0100, 0x0039, 0xfffe, 0x000f,
        ];
        let s = shape(&units, 1, 1, Vec::new());
        assert_eq!(
            s.as_deref(),
            Some("E (L4{W0{0 b4 c0;}}L8{W4{4 b8 c4;}}8;);")
        );
    }

    #[test]
    fn a_handler_dominating_its_thrower_heads_a_loop() {
        // 0: div-int/lit8 v0, v0, 1 (in a try with catch-all 0, its own handler);
        // 2: return v0. Throwing goes back to 0: `continue`.
        let tries = vec![TryBlock {
            start: 0,
            count: 2,
            handlers: vec![CatchHandler {
                type_: None,
                addr: 0,
            }]
            .into(),
        }];
        let units = [0x00db, 0x0100, 0x000f];
        let s = shape(&units, 1, 1, tries);
        assert_eq!(s.as_deref(), Some("E (L2{W0{0 b2 c0;}}2;);"));
    }

    #[test]
    fn a_release_throwing_back_into_its_handler_is_left_out() {
        // 0: if-eqz v1, +3; 2: const/4 v1, 0; 3: monitor-exit v0 (catch-all to 2);
        // 4: return-void. 2 and 3 form a cycle entered at both: without the throw back
        // to 2, a join.
        let tries = |addr| {
            vec![TryBlock {
                start: 3,
                count: 1,
                handlers: vec![CatchHandler { type_: None, addr }].into(),
            }]
        };
        let units = [0x0138, 0x0003, 0x0112, 0x001e, 0x000e];
        let bytes: Vec<u8> = units.iter().flat_map(|u: &u16| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 2,
            ins: 2,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries: tries(2),
        };
        let cfg = Cfg::build(&code).expect("cfg");
        let dom = Dom::new(&cfg);
        let p = plan(&cfg, &dom, &code).expect("plan");
        assert_eq!(p.uncaught.len(), 1);
        let s = shape(&units, 2, 2, tries(2));
        assert_eq!(s.as_deref(), Some("E (L3{0 (2 b3;) b3;}3 (4;););"));
        // Any other instruction throwing back so stays irreducible: monitor-enter.
        let units = [0x0138, 0x0003, 0x0112, 0x001d, 0x000e];
        assert_eq!(shape(&units, 2, 2, tries(2)), None);
    }

    #[test]
    fn the_check_finds_an_edge_left_out() {
        // 0: if-eqz v0, +3; 2: return v0; 3: return v0.
        let units = [0x0038, 0x0003, 0x000f, 0x000f];
        let bytes: Vec<u8> = units.iter().flat_map(|u: &u16| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 1,
            ins: 1,
            outs: 0,
            debug_info_off: 0,
            insns: Insns {
                bytes: &bytes,
                file_offset: 0,
            },
            tries: vec![],
        };
        let cfg = Cfg::build(&code).expect("cfg");
        let dom = Dom::new(&cfg);
        let mut p = plan(&cfg, &dom, &code).expect("plan");
        assert_eq!(verify(&p, &cfg), Ok(()));
        // The block with the `if` loses its taken way.
        fn drop_last_exit(nodes: &mut [Node]) -> bool {
            for n in nodes {
                match n {
                    Node::Block { exits, .. } if exits.len() == 2 => {
                        exits.pop();
                        return true;
                    }
                    Node::Block { exits, .. } => {
                        for (_, x) in exits {
                            if let Exit::Inline(inner) = x
                                && drop_last_exit(inner)
                            {
                                return true;
                            }
                        }
                    }
                    Node::Labeled(_, inner) | Node::Loop(_, inner) => {
                        if drop_last_exit(inner) {
                            return true;
                        }
                    }
                }
            }
            false
        }
        assert!(drop_last_exit(&mut p.nodes));
        assert!(verify(&p, &cfg).is_err());
        // A block twice: one with no successor, written again at the end.
        let ret = cfg
            .blocks
            .iter()
            .position(|b| b.succs.is_empty())
            .expect("return") as u32;
        let again = || Node::Block {
            block: ret,
            exits: vec![],
        };
        let mut p = plan(&cfg, &dom, &code).expect("plan");
        p.nodes.push(again());
        assert_eq!(
            verify(&p, &cfg),
            Err(format!("block {ret} written 2 times"))
        );
        // Not starting with the entry: that block first instead.
        let mut p = plan(&cfg, &dom, &code).expect("plan");
        p.nodes.insert(0, again());
        assert_eq!(
            verify(&p, &cfg),
            Err(format!("starts with block {ret}, not the entry"))
        );
        // Nothing at all.
        let mut p = plan(&cfg, &dom, &code).expect("plan");
        p.nodes.clear();
        assert_eq!(
            verify(&p, &cfg),
            Err("no first block (empty, or nested too deep)".to_string())
        );
    }

    #[test]
    fn a_jump_into_a_loop_is_irreducible() {
        // 0: if-eqz v0, 4; 2: add-int/lit8 v0, v0, 1 (2-3); 4: add-int/lit8 v0, v0, 1;
        // 6: goto 2. Both 2 and 4 are entered from 0: the loop has two heads.
        let units = [0x0038, 0x0004, 0x00d8, 0x0100, 0x00d8, 0x0100, 0xfc28];
        assert_eq!(shape(&units, 1, 1, Vec::new()), None);
    }

    #[test]
    fn a_handler_is_a_join() {
        // try { 0: div-int/lit8 v0, v0, 1 } catch-all 3; 2: return v0; 3: return v0.
        let tries = vec![TryBlock {
            start: 0,
            count: 2,
            handlers: vec![CatchHandler {
                type_: None,
                addr: 3,
            }]
            .into(),
        }];
        let units = [0x00db, 0x0100, 0x000f, 0x000f];
        let s = shape(&units, 1, 1, tries);
        // The handler is a join: its catch leaves the block before it.
        assert_eq!(s.as_deref(), Some("E (L3{0 (2;) b3;}3;);"));
    }

    /// `d` loops one in another, all their back edges from blocks a switch in the
    /// innermost goes to: each loop around is found from the innermost one.
    fn nested_loops(d: u32) -> Vec<u16> {
        let mut u: Vec<u16> = vec![0x0000; d as usize];
        let switch_at = d;
        // packed-switch v0, and `return-void` past it.
        u.extend([0x002b, 0, 0, 0x000e]);
        for i in 0..d {
            let rel = i.wrapping_sub(u.len() as u32);
            u.extend([0x002a, rel as u16, (rel >> 16) as u16]);
        }
        if u.len() % 2 == 1 {
            u.push(0x0000);
        }
        let rel = (u.len() as u32).wrapping_sub(switch_at);
        u[switch_at as usize + 1] = rel as u16;
        u[switch_at as usize + 2] = (rel >> 16) as u16;
        u.extend([0x0100, d as u16, 0, 0]);
        for i in 0..d {
            let rel = (d + 4 + 3 * i).wrapping_sub(switch_at);
            u.extend([rel as u16, (rel >> 16) as u16]);
        }
        u
    }

    #[test]
    fn deep_loops() {
        // Few: written, one in another.
        let s = shape(&nested_loops(2), 1, 1, vec![]);
        assert_eq!(
            s.as_deref(),
            Some("E (W0{0 (L5{L6{W1{1 b5 b6 (9 c1;);}}6 c0;}5;);});")
        );
        // Many: too deep to write, refused without going out each loop from the
        // innermost one (some 2e9 steps).
        let t = std::time::Instant::now();
        assert_eq!(shape(&nested_loops(65_000), 1, 1, vec![]), None);
        assert!(t.elapsed().as_secs() < 30, "{:?}", t.elapsed());
    }
}
