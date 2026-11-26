//! Control-flow graph of a method body, with exception edges.
//!
//! Blocks end at branches, at instructions that leave the method, and at instructions
//! that can throw inside a try range (Dalvik style): such an instruction has an exception
//! edge from its block to each handler, taken with the registers as they were before it.
//! Block 0 is an empty entry block whose single edge leads to the first instruction, so
//! the first instruction's block may have predecessors (a loop back to the start).
//! Blocks that cannot be reached from the entry are left out; [`Cfg::unreachable`] counts
//! their instructions.

use std::ops::Range;

use super::sem::{self, Flow};
use crate::dex::{
    CodeItem,
    insn::{Insn, Item, Payload},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    Normal,
    /// From a throwing instruction (the last of its block) to a handler.
    Exception,
    /// From the entry block.
    Synthetic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub to: u32,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone, Default)]
pub struct Block {
    /// Instructions, as indexes into [`Cfg::insns`].
    pub insns: Range<u32>,
    pub succs: Vec<Edge>,
    /// Predecessors with the kind of their edge; a block can come twice (a normal and an
    /// exception edge from one block).
    pub preds: Vec<(u32, EdgeKind)>,
}

#[derive(Debug)]
pub struct Cfg {
    /// Instructions of reachable blocks, in code order within each block.
    pub insns: Vec<Insn>,
    pub blocks: Vec<Block>,
    /// Registers of the method; the result pseudo-register is `registers`.
    pub registers: u32,
    /// Parameter registers (the last `ins` registers).
    pub ins: u32,
    /// Instructions left out because no path from the entry reaches them.
    pub unreachable: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CfgError {
    #[error("undecodable instruction at {0:#x}")]
    Decode(u32),
    #[error("undefined opcode at {0:#x}")]
    Opcode(u32),
    #[error("register out of range at {0:#x}")]
    Register(u32),
    #[error("branch target not at an instruction, from {0:#x}")]
    Target(u32),
    #[error("bad switch payload for {0:#x}")]
    Payload(u32),
    #[error("execution falls off the end of the code after {0:#x}")]
    FallsOff(u32),
    #[error("handler not at an instruction, for the try at {0:#x}")]
    Handler(u32),
    #[error("execution runs into a payload after {0:#x}")]
    IntoPayload(u32),
    #[error("more parameter registers than registers")]
    Ins,
    #[error("too large to analyse")]
    TooLarge,
}

const NONE: u32 = u32::MAX;

/// Most blocks times registers of a method analysed (bits of one per-block register set:
/// 32 MiB), each block counting [`BLOCK_COST`] registers more for what it holds besides.
const MAX_STATES: usize = 1 << 28;
const BLOCK_COST: usize = 1024;
/// Most successor edges a method's blocks may have in all (8 bytes each).
const MAX_EDGES: usize = 1 << 24;

impl Cfg {
    /// For every block, the slot of each of its successor edges in the successor's
    /// predecessor list.
    pub fn pred_slots(&self) -> Vec<Vec<u32>> {
        let mut at: std::collections::HashMap<(u32, u32, EdgeKind), u32> =
            std::collections::HashMap::new();
        for (t, blk) in self.blocks.iter().enumerate() {
            for (k, &(p, kind)) in blk.preds.iter().enumerate() {
                at.insert((p, t as u32, kind), k as u32);
            }
        }
        self.blocks
            .iter()
            .enumerate()
            .map(|(b, blk)| {
                blk.succs
                    .iter()
                    .map(|e| at.get(&(b as u32, e.to, e.kind)).copied().unwrap_or(NONE))
                    .collect()
            })
            .collect()
    }

    pub fn block_of(&self) -> Vec<u32> {
        let mut of = vec![NONE; self.insns.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            for i in blk.insns.clone() {
                of[i as usize] = b as u32;
            }
        }
        of
    }

    /// The block's last instruction, if it is a throwing one with exception edges.
    pub fn throwing_end(&self, b: u32) -> Option<u32> {
        let blk = &self.blocks[b as usize];
        blk.succs
            .iter()
            .any(|e| e.kind == EdgeKind::Exception)
            .then(|| blk.insns.end - 1)
    }

    pub fn build(code: &CodeItem<'_>) -> Result<Cfg, CfgError> {
        let registers = code.registers as u32;
        if code.ins > code.registers {
            return Err(CfgError::Ins);
        }
        let mut all: Vec<Insn> = Vec::new();
        // Instructions followed by a payload: execution must not run into it.
        let mut payload_after: Vec<bool> = Vec::new();
        let len = code.insns.len_units();
        for item in code.insns.iter() {
            match item {
                Ok(Item::Insn(i)) => {
                    all.push(i);
                    payload_after.push(false);
                }
                Ok(Item::Payload(at, _)) => match payload_after.last_mut() {
                    Some(p) => *p = true,
                    None => return Err(CfgError::IntoPayload(at)),
                },
                Err(e) => return Err(CfgError::Decode(e.offset as u32)),
            }
        }
        if all.len() >= i32::MAX as usize {
            return Err(CfgError::TooLarge);
        }
        // Offset -> instruction index.
        let mut at = vec![NONE; len as usize + 1];
        for (k, i) in all.iter().enumerate() {
            at[i.offset as usize] = k as u32;
        }
        let index_of = |off: u32| at.get(off as usize).copied().filter(|&k| k != NONE);
        // Check operands and collect each instruction's jump targets.
        let mut effect = sem::Effect::default();
        let mut targets: Vec<Vec<u32>> = vec![Vec::new(); all.len()];
        for (k, i) in all.iter().enumerate() {
            // The result pseudo-register as `NONE`, to tell it from a register past the end.
            if !sem::is_valid(i.opcode) || !sem::effect(i, NONE, &mut effect) {
                return Err(CfgError::Opcode(i.offset));
            }
            if !effect
                .uses
                .iter()
                .chain(&effect.defs)
                .all(|&r| r == NONE || r < registers)
            {
                return Err(CfgError::Register(i.offset));
            }
            match sem::flow(i.opcode) {
                Flow::Goto | Flow::If => {
                    let t = index_of(i.target_offset()).ok_or(CfgError::Target(i.offset))?;
                    targets[k].push(t);
                }
                Flow::Switch => {
                    let p = code
                        .insns
                        .payload(i.target_offset())
                        .map_err(|_| CfgError::Payload(i.offset))?;
                    let rel = match p {
                        Payload::PackedSwitch { targets, .. } => targets,
                        Payload::SparseSwitch { targets, .. } => targets,
                        Payload::FillArrayData { .. } => return Err(CfgError::Payload(i.offset)),
                    };
                    for r in rel {
                        let off = (i.offset as i64 + r as i64) as u32;
                        targets[k].push(index_of(off).ok_or(CfgError::Target(i.offset))?);
                    }
                }
                _ => {}
            }
        }
        // Handlers of each instruction that can throw inside a try range.
        let mut handlers: Vec<Option<u32>> = vec![None; all.len()];
        let mut handler_sets: Vec<Vec<u32>> = Vec::new();
        // The set (numbered from 1) last given each instruction as a handler: each set
        // without repeats in time linear in its list.
        let mut in_set = vec![0u32; all.len()];
        // Instructions visited over all the ranges: as many as there are in valid code,
        // where ranges do not overlap.
        let mut visited = 0usize;
        let most_visited = all.len().saturating_mul(4).saturating_add(1 << 16);
        for tr in &code.tries {
            let mut hs: Vec<u32> = Vec::new();
            let stamp = handler_sets.len() as u32 + 1;
            for h in tr.handlers.iter() {
                let k = index_of(h.addr).ok_or(CfgError::Handler(tr.start))?;
                if let Some(seen) = in_set.get_mut(k as usize)
                    && *seen != stamp
                {
                    *seen = stamp;
                    hs.push(k);
                }
            }
            if hs.is_empty() {
                continue;
            }
            let set = handler_sets.len() as u32;
            handler_sets.push(hs);
            let end = tr.start as u64 + tr.count as u64;
            let first = all.partition_point(|i| i.offset < tr.start);
            for k in first..all.len() {
                if all[k].offset as u64 >= end {
                    break;
                }
                visited += 1;
                if visited > most_visited {
                    return Err(CfgError::TooLarge);
                }
                // Ranges do not overlap in valid code; the first wins otherwise.
                if handlers[k].is_none() && sem::can_throw(all[k].opcode) {
                    handlers[k] = Some(set);
                }
            }
        }
        // Block leaders.
        let mut leader = vec![false; all.len() + 1];
        leader[0] = true;
        for (k, i) in all.iter().enumerate() {
            for &t in &targets[k] {
                leader[t as usize] = true;
            }
            // A payload ends the block before it, so running into it is seen.
            if sem::flow(i.opcode) != Flow::Next || handlers[k].is_some() || payload_after[k] {
                leader[k + 1] = true;
            }
        }
        for hs in &handler_sets {
            for &h in hs {
                leader[h as usize] = true;
            }
        }
        // Raw blocks over `all`; raw block of each instruction.
        let mut starts: Vec<u32> = (0..all.len() as u32)
            .filter(|&k| leader[k as usize])
            .collect();
        starts.push(all.len() as u32);
        let mut raw_of = vec![0u32; all.len()];
        for b in 0..starts.len() - 1 {
            for k in starts[b]..starts[b + 1] {
                raw_of[k as usize] = b as u32;
            }
        }
        let nraw = starts.len() - 1;
        // The edges to make, counted first: a handler set each block that can throw has
        // edges to, not bounded by the blocks' count.
        let edges = starts.windows(2).fold(0usize, |n, w| {
            let last = w.get(1).map_or(0, |&e| e as usize).saturating_sub(1);
            let thrown = handlers
                .get(last)
                .copied()
                .flatten()
                .and_then(|set| handler_sets.get(set as usize))
                .map_or(0, Vec::len);
            let jumps = targets.get(last).map_or(0, Vec::len);
            n.saturating_add(thrown)
                .saturating_add(jumps)
                .saturating_add(1)
        });
        if edges > MAX_EDGES {
            return Err(CfgError::TooLarge);
        }
        // Successors of raw blocks; `falls_off` for a block running past the end.
        let mut raw_succs: Vec<Vec<Edge>> = vec![Vec::new(); nraw];
        let mut falls_off = vec![false; nraw];
        // The block (numbered from 1) each block was last made a normal successor of: a
        // switch's targets without repeats in time linear in them.
        let mut normal_of = vec![0u32; nraw];
        for b in 0..nraw {
            let last = starts[b + 1] as usize - 1;
            let i = &all[last];
            let succs = &mut raw_succs[b];
            let stamp = b as u32 + 1;
            // (Handlers are told apart already: their edges are added without a look.)
            let mut add = |to: u32, kind: EdgeKind| {
                let e = Edge { to, kind };
                if kind == EdgeKind::Exception {
                    succs.push(e);
                } else if let Some(s) = normal_of.get_mut(to as usize)
                    && *s != stamp
                {
                    *s = stamp;
                    succs.push(e);
                }
            };
            let next = |add: &mut dyn FnMut(u32, EdgeKind), falls: &mut bool| {
                if last + 1 < all.len() && !payload_after[last] {
                    add(raw_of[last + 1], EdgeKind::Normal);
                } else {
                    *falls = true;
                }
            };
            match sem::flow(i.opcode) {
                Flow::Next | Flow::If | Flow::Switch => next(&mut add, &mut falls_off[b]),
                _ => {}
            }
            for &t in &targets[last] {
                add(raw_of[t as usize], EdgeKind::Normal);
            }
            if let Some(set) = handlers[last] {
                for &h in &handler_sets[set as usize] {
                    add(raw_of[h as usize], EdgeKind::Exception);
                }
            }
        }
        // Reachable raw blocks, numbered from 1 in code order.
        let mut reach = vec![false; nraw];
        let mut stack = vec![0u32];
        reach[0] = true;
        while let Some(b) = stack.pop() {
            for e in &raw_succs[b as usize] {
                if !reach[e.to as usize] {
                    reach[e.to as usize] = true;
                    stack.push(e.to);
                }
            }
        }
        let mut id = vec![NONE; nraw];
        let mut n = 1u32;
        for b in 0..nraw {
            if reach[b] {
                if falls_off[b] {
                    let last = starts[b + 1] as usize - 1;
                    return Err(if payload_after[last] {
                        CfgError::IntoPayload(all[last].offset)
                    } else {
                        CfgError::FallsOff(all[last].offset)
                    });
                }
                id[b] = n;
                n += 1;
            }
        }
        // The analyses keep a register set per block.
        if (n as usize).saturating_mul(registers as usize + 1 + BLOCK_COST) > MAX_STATES {
            return Err(CfgError::TooLarge);
        }
        let mut blocks: Vec<Block> = vec![Block::default(); n as usize];
        blocks[0].succs.push(Edge {
            to: 1,
            kind: EdgeKind::Synthetic,
        });
        let mut insns: Vec<Insn> = Vec::with_capacity(all.len());
        let mut unreachable = 0u32;
        for b in 0..nraw {
            let range = starts[b] as usize..starts[b + 1] as usize;
            if !reach[b] {
                unreachable += range.len() as u32;
                continue;
            }
            let first = insns.len() as u32;
            insns.extend_from_slice(&all[range]);
            let blk = &mut blocks[id[b] as usize];
            blk.insns = first..insns.len() as u32;
            blk.succs = raw_succs[b]
                .iter()
                .map(|e| Edge {
                    to: id[e.to as usize],
                    kind: e.kind,
                })
                .collect();
        }
        for b in 0..blocks.len() {
            for k in 0..blocks[b].succs.len() {
                let e = blocks[b].succs[k];
                blocks[e.to as usize].preds.push((b as u32, e.kind));
            }
        }
        Ok(Cfg {
            insns,
            blocks,
            registers,
            ins: code.ins as u32,
            unreachable,
        })
    }

    /// Checks the graph's invariants; the first broken one.
    pub fn verify(&self) -> Result<(), String> {
        let n = self.blocks.len();
        if n < 2 {
            return Err("no blocks".into());
        }
        let b0 = &self.blocks[0];
        if !b0.insns.is_empty()
            || !b0.preds.is_empty()
            || b0.succs
                != [Edge {
                    to: 1,
                    kind: EdgeKind::Synthetic,
                }]
        {
            return Err("entry block".into());
        }
        // Blocks partition the instructions, in order.
        let mut next = 0u32;
        for (b, blk) in self.blocks.iter().enumerate().skip(1) {
            if blk.insns.start != next || blk.insns.is_empty() {
                return Err(format!("block {b}: instructions"));
            }
            next = blk.insns.end;
        }
        if next as usize != self.insns.len() {
            return Err("instructions outside blocks".into());
        }
        // Edges and their reverse.
        for (b, blk) in self.blocks.iter().enumerate() {
            for e in &blk.succs {
                if e.to as usize >= n || e.to == 0 {
                    return Err(format!("block {b}: edge to {}", e.to));
                }
                let back = self.blocks[e.to as usize]
                    .preds
                    .iter()
                    .filter(|p| **p == (b as u32, e.kind))
                    .count();
                if back != 1 {
                    return Err(format!("block {b}: edge to {} not mirrored", e.to));
                }
            }
            for &(p, kind) in &blk.preds {
                if !self.blocks[p as usize]
                    .succs
                    .contains(&Edge { to: b as u32, kind })
                {
                    return Err(format!("block {b}: predecessor {p} without edge"));
                }
            }
        }
        // Only the last instruction of a block transfers control; its edges match it.
        let starts: std::collections::HashMap<u32, u32> = self
            .blocks
            .iter()
            .enumerate()
            .skip(1)
            .map(|(b, blk)| (self.insns[blk.insns.start as usize].offset, b as u32))
            .collect();
        for (b, blk) in self.blocks.iter().enumerate().skip(1) {
            for k in blk.insns.start..blk.insns.end - 1 {
                if sem::flow(self.insns[k as usize].opcode) != Flow::Next {
                    return Err(format!("block {b}: branch inside"));
                }
            }
            let last = &self.insns[blk.insns.end as usize - 1];
            let normal: Vec<u32> = blk
                .succs
                .iter()
                .filter(|e| e.kind == EdgeKind::Normal)
                .map(|e| e.to)
                .collect();
            let has = |off: u32| starts.get(&off).is_some_and(|t| normal.contains(t));
            let fall = || {
                self.insns
                    .get(blk.insns.end as usize)
                    .is_some_and(|i| has(i.offset))
            };
            let ok = match sem::flow(last.opcode) {
                Flow::Return | Flow::Throw => normal.is_empty(),
                Flow::Goto => normal.len() == 1 && has(last.target_offset()),
                Flow::If => has(last.target_offset()) && fall() && normal.len() <= 2,
                Flow::Next => normal.len() == 1 && fall(),
                Flow::Switch => fall(),
            };
            if !ok {
                return Err(format!(
                    "block {b}: edges do not match its last instruction"
                ));
            }
            if blk.succs.iter().any(|e| e.kind == EdgeKind::Exception)
                && !sem::can_throw(last.opcode)
            {
                return Err(format!(
                    "block {b}: exception edge from a non-throwing instruction"
                ));
            }
        }
        // Every block is reachable.
        let mut seen = vec![false; n];
        let mut stack = vec![0usize];
        seen[0] = true;
        while let Some(b) = stack.pop() {
            for e in &self.blocks[b].succs {
                if !seen[e.to as usize] {
                    seen[e.to as usize] = true;
                    stack.push(e.to as usize);
                }
            }
        }
        if let Some(b) = seen.iter().position(|s| !s) {
            return Err(format!("block {b}: unreachable"));
        }
        Ok(())
    }
}
