//! The lock a synchronized method's instructions take on its object for the whole call.
//!
//! A `synchronized` method's flag does nothing on Android: its code takes the lock
//! itself (`monitor-enter` on `this` first, `monitor-exit` on each way out, a handler
//! releasing it and throwing on). Java takes that lock for the method, so the
//! instructions doing it are left out where they do just that: the code then reads
//! without a `synchronized (this)` block (or the instructions no block can be written
//! for) inside the method.

use crate::dex::{
    CodeItem, TryBlock,
    insn::{Insn, Insns},
};
use crate::ir::{
    cfg::{Cfg, EdgeKind},
    sem::{self, Flow},
};

/// A method's code without its own lock: the instructions as `nop`, and the handlers
/// that only released it and threw on taken out of their ranges.
pub struct Unlocked {
    bytes: Vec<u8>,
    tries: Vec<TryBlock>,
}

impl Unlocked {
    /// `code` with these instructions and ranges.
    pub fn code<'b>(&'b self, code: &CodeItem<'_>) -> CodeItem<'b> {
        CodeItem {
            registers: code.registers,
            ins: code.ins,
            outs: code.outs,
            debug_info_off: code.debug_info_off,
            insns: Insns {
                bytes: &self.bytes,
                file_offset: code.insns.file_offset,
            },
            tries: self.tries.clone(),
        }
    }
}

/// Whether the method holds its lock at a point of its code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Lock {
    /// Not yet taken: only instructions doing nothing anyone sees come before.
    Before,
    Held,
    /// Released: only those instructions, then leaving the method.
    Released,
}

/// What a synchronized method's lock is on.
#[derive(Clone, Copy)]
pub enum Owner {
    /// `this`, in this register (an instance method).
    This(u32),
    /// The class, by type index (a static method): its literal.
    Class(u32),
}

/// The code of a method that Java runs holding the lock on `owner` without the
/// instructions taking it. The lock's registers: `this`'s, never written; or for the
/// class, each written only by its literal (`const-class`), not a parameter's. One `monitor-enter` on one
/// of them that every path from the start reaches before anything anyone sees, and on
/// every path from there exactly one `monitor-exit` on one, followed only by such
/// instructions before leaving (a `return` or a `throw` leaving the method; no loop
/// among them, which would run on without the lock where Java holds it). Every
/// instruction that can throw while the lock is held is in a range with a handler for
/// any exception (the lock is not left held by an exception leaving the method). A
/// handler for any exception that moves the exception, releases the lock and throws it
/// out of the method (in no range) is taken out of its ranges: the exception leaves as
/// it did, the lock released with it by Java (the instructions after the move maybe
/// reached by `goto`, as one release shared by handlers; the class's literal loaded
/// again before the release). A lock instruction on a copy of a lock register moved
/// from it (or from a copy), or on a register written by the class's literal and
/// otherwise too, makes it None; one on the object reached otherwise (a field holding
/// it) is taken as on another object. None when the code does not show that.
pub fn without_own_lock(code: &CodeItem<'_>, owner: Owner) -> Option<Unlocked> {
    let cfg = Cfg::build(code).ok()?;
    // Code no path reaches: not looked at, so not judged.
    if cfg.unreachable != 0 {
        return None;
    }
    let literal = |i: &Insn| matches!(owner, Owner::Class(c) if i.opcode == 0x1c && i.index == c);
    // Each register with the instructions writing it: all the class's literal, or not.
    let mut written: std::collections::HashMap<u32, bool> = std::collections::HashMap::new();
    let mut e = sem::Effect::default();
    for insn in &cfg.insns {
        if !sem::effect(insn, cfg.registers, &mut e) {
            return None;
        }
        for &d in &e.defs {
            let by_literal = literal(insn) && insn.regs.first() == Some(&d);
            let w = written.entry(d).or_insert(true);
            *w = *w && by_literal;
        }
    }
    let locks: std::collections::HashSet<u32> = match owner {
        Owner::This(r) => {
            if written.contains_key(&r) {
                return None;
            }
            [r].into_iter().collect()
        }
        // Not a parameter's register: it holds the argument until written.
        Owner::Class(_) => written
            .iter()
            .filter(|&(&r, &l)| l && r < u32::from(code.registers.saturating_sub(code.ins)))
            .map(|(&r, _)| r)
            .collect(),
    };
    let own =
        |i: &Insn, op: u8| i.opcode == op && i.regs.first().is_some_and(|r| locks.contains(r));
    // Registers a move writes from a lock register or from one of these (a copy of a
    // copy), to none more, and those also written otherwise: the lock taken or released
    // through one may be the same.
    // (Each move followed once, from the registers it copies.)
    let mut moves: std::collections::HashMap<u32, Vec<u32>> = std::collections::HashMap::new();
    for i in cfg.insns.iter().filter(|i| matches!(i.opcode, 0x07..=0x09)) {
        if let (Some(&d), Some(&s)) = (i.regs.first(), i.regs.get(1)) {
            moves.entry(s).or_default().push(d);
        }
    }
    let mut copies: std::collections::HashSet<u32> = locks.clone();
    let mut work: Vec<u32> = locks.iter().copied().collect();
    while let Some(r) = work.pop() {
        for &d in moves.get(&r).map_or(&[][..], Vec::as_slice) {
            if copies.insert(d) {
                work.push(d);
            }
        }
    }
    let by_literal: std::collections::HashSet<u32> = cfg
        .insns
        .iter()
        .filter(|i| literal(i))
        .filter_map(|i| i.regs.first().copied())
        .collect();
    let mixed = |r: &u32| by_literal.contains(r) && !locks.contains(r);
    if cfg.insns.iter().any(|i| {
        matches!(i.opcode, 0x1d | 0x1e)
            && i.regs
                .first()
                .is_some_and(|r| !locks.contains(r) && (copies.contains(r) || mixed(r)))
    }) {
        return None;
    }
    if cfg.insns.iter().filter(|i| own(i, 0x1d)).count() != 1 {
        return None;
    }
    // Each range found by a search; each one's catch-all seen once.
    let index = crate::dex::TryIndex::new(&code.tries);
    let all: Vec<bool> = code
        .tries
        .iter()
        .map(|t| t.handlers.iter().any(|h| h.type_.is_none()))
        .collect();
    let range = |off: u32| index.find(&code.tries, off).and_then(|k| code.tries.get(k));
    let caught_all = |off: u32| {
        index
            .find(&code.tries, off)
            .is_some_and(|k| all.get(k) == Some(&true))
    };
    // Nothing anyone sees: `nop`, a move or a constant of a register, a `goto`; the
    // class's own literal (the class is loaded: its method runs).
    let inert =
        |i: &Insn| matches!(i.opcode, 0x00..=0x09 | 0x12..=0x19 | 0x28..=0x2a) || literal(i);
    let mut at: Vec<Option<Lock>> = vec![None; cfg.blocks.len()];
    let mut work = vec![0u32];
    if let Some(s) = at.get_mut(0) {
        *s = Some(Lock::Before);
    }
    let mut steps = 0usize;
    // Edges taken with the lock released, for loops among them.
    let mut released: Vec<(u32, u32)> = Vec::new();
    // Whether the lock is taken on some path (maybe released in the same block). With
    // every block reached and one lock taken, it is: kept as a guard.
    let mut taken = false;
    while let Some(b) = work.pop() {
        steps += 1;
        if steps > 4 * cfg.blocks.len() + 64 {
            return None;
        }
        let blk = cfg.blocks.get(b as usize)?;
        let mut s = (*at.get(b as usize)?)?;
        // The state before the block's last instruction, for its exception edges; none
        // for the lock's own instructions, which do not throw while it is held by this
        // thread on `this` (never null).
        let mut thrown: Option<Lock> = None;
        for i in blk.insns.clone() {
            let insn = cfg.insns.get(i as usize)?;
            thrown = Some(s);
            if own(insn, 0x1d) {
                if s != Lock::Before {
                    return None;
                }
                s = Lock::Held;
                taken = true;
                thrown = None;
                continue;
            }
            if own(insn, 0x1e) {
                if s != Lock::Held {
                    return None;
                }
                s = Lock::Released;
                thrown = None;
                continue;
            }
            let flow = sem::flow(insn.opcode);
            let leaves = matches!(flow, Flow::Return | Flow::Throw);
            match s {
                Lock::Before if !inert(insn) => return None,
                Lock::Released if !(inert(insn) || leaves) => return None,
                Lock::Held if flow == Flow::Return => return None,
                Lock::Held
                    if sem::can_throw(insn.opcode)
                        && !literal(insn)
                        && !caught_all(insn.offset) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        for edge in &blk.succs {
            let next = match edge.kind {
                EdgeKind::Exception => match thrown {
                    Some(t) => t,
                    None => continue,
                },
                EdgeKind::Normal | EdgeKind::Synthetic => s,
            };
            if next == Lock::Released {
                released.push((b, edge.to));
            }
            let slot = at.get_mut(edge.to as usize)?;
            match *slot {
                Some(had) if had != next => return None,
                Some(_) => {}
                None => {
                    *slot = Some(next);
                    work.push(edge.to);
                }
            }
        }
    }
    // Every block reached; the lock taken on the way.
    if at.iter().any(Option::is_none) || !taken {
        return None;
    }
    if has_loop(&released) {
        return None;
    }
    // Lock registers nothing else reads: the class's literals loaded into them go too.
    let mut read_otherwise: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for insn in &cfg.insns {
        if own(insn, 0x1d) || own(insn, 0x1e) || !sem::effect(insn, cfg.registers, &mut e) {
            continue;
        }
        read_otherwise.extend(e.uses.iter().filter(|r| locks.contains(r)));
    }
    let mut bytes = code.insns.bytes.to_vec();
    for insn in &cfg.insns {
        let units = if own(insn, 0x1d) || own(insn, 0x1e) {
            1
        } else if literal(insn)
            && insn
                .regs
                .first()
                .is_some_and(|r| locks.contains(r) && !read_otherwise.contains(r))
        {
            2
        } else {
            continue;
        };
        let k = insn.offset as usize * 2;
        bytes.get_mut(k..k + 2 * units)?.fill(0);
    }
    // A handler that moves the exception, releases the lock and throws it out.
    let rethrows = |addr: u32| -> bool {
        // The instruction at `a`, past `goto`s.
        let read = |a: u32| {
            let mut at = a;
            for _ in 0..16 {
                let i = code.insns.decode(at).ok()?;
                if !matches!(i.opcode, 0x28..=0x2a) {
                    return Some(i);
                }
                at = at.checked_add_signed(i.target)?;
            }
            None
        };
        let Some(mv) = read(addr).filter(|i| i.opcode == 0x0d) else {
            return false;
        };
        // The class's literal loaded again first, into a lock register.
        let Some(mut ex) = read(mv.offset + 1) else {
            return false;
        };
        if literal(&ex) && ex.regs.first() != mv.regs.first() {
            match read(ex.offset + 2) {
                Some(i) => ex = i,
                None => return false,
            }
        }
        if !own(&ex, 0x1e) {
            return false;
        }
        read(ex.offset + 1).is_some_and(|t| {
            t.opcode == 0x27 && t.regs.first() == mv.regs.first() && range(t.offset).is_none()
        })
    };
    // (A list shared by try items made once, shared still.)
    let mut lists: std::collections::HashMap<usize, std::sync::Arc<[crate::dex::CatchHandler]>> =
        std::collections::HashMap::new();
    let tries = code
        .tries
        .iter()
        .filter_map(|t| {
            let key = std::sync::Arc::as_ptr(&t.handlers) as *const u8 as usize;
            let handlers = lists
                .entry(key)
                .or_insert_with(|| {
                    t.handlers
                        .iter()
                        .filter(|h| !(h.type_.is_none() && rethrows(h.addr)))
                        .cloned()
                        .collect()
                })
                .clone();
            (!handlers.is_empty()).then_some(TryBlock {
                start: t.start,
                count: t.count,
                handlers,
            })
        })
        .collect();
    Some(Unlocked { bytes, tries })
}

/// Whether the edges `edges` make a loop.
fn has_loop(edges: &[(u32, u32)]) -> bool {
    use std::collections::HashMap;
    let mut next: HashMap<u32, Vec<u32>> = HashMap::new();
    for &(a, b) in edges {
        next.entry(a).or_default().push(b);
    }
    // 1: on the path being followed; 2: done.
    let mut mark: HashMap<u32, u8> = HashMap::new();
    for &(start, _) in edges {
        if mark.contains_key(&start) {
            continue;
        }
        let mut stack: Vec<(u32, usize)> = vec![(start, 0)];
        mark.insert(start, 1);
        while let Some(&mut (n, ref mut k)) = stack.last_mut() {
            let succ = next.get(&n).and_then(|v| v.get(*k)).copied();
            *k += 1;
            match succ {
                Some(m) => match mark.get(&m) {
                    Some(1) => return true,
                    Some(_) => {}
                    None => {
                        mark.insert(m, 1);
                        stack.push((m, 0));
                    }
                },
                None => {
                    mark.insert(n, 2);
                    stack.pop();
                }
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::has_loop;

    #[test]
    fn loops() {
        assert!(!has_loop(&[]));
        assert!(!has_loop(&[(1, 2), (2, 3), (1, 3)]));
        assert!(has_loop(&[(1, 2), (2, 1)]));
        assert!(has_loop(&[(4, 4)]));
        assert!(has_loop(&[(1, 2), (2, 3), (3, 2)]));
    }
}
