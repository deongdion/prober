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

/// The code of an instance method that Java runs holding the lock on `this` (register
/// `this_reg`, never written) without the instructions taking it: one `monitor-enter`
/// on it that every path from the start reaches before anything anyone sees, and on
/// every path from there exactly one `monitor-exit` on it, followed only by such
/// instructions before leaving (a `return` or a `throw` leaving the method; no loop
/// among them, which would run on without the lock where Java holds it). Every
/// instruction that can throw while the lock is held is in a range with a handler for
/// any exception (the lock is not left held by an exception leaving the method). A
/// handler for any exception that moves the exception, releases the lock and throws it
/// out of the method (in no range) is taken out of its ranges: the exception leaves as
/// it did, the lock released with it by Java (the instructions after the move maybe
/// reached by `goto`, as one release shared by handlers). A lock instruction on a copy
/// of `this` moved from its register (or from a copy) makes it None; one on `this` reached otherwise (a
/// field holding it) is taken as on another object. None when the code does not show
/// that.
pub fn without_own_lock(code: &CodeItem<'_>, this_reg: u32) -> Option<Unlocked> {
    let cfg = Cfg::build(code).ok()?;
    // Code no path reaches: not looked at, so not judged.
    if cfg.unreachable != 0 {
        return None;
    }
    let mut e = sem::Effect::default();
    for insn in &cfg.insns {
        if !sem::effect(insn, cfg.registers, &mut e) || e.defs.contains(&this_reg) {
            return None;
        }
    }
    let own = |i: &Insn, op: u8| i.opcode == op && i.regs.first() == Some(&this_reg);
    // Registers a move writes from `this` or from one of these (a copy of a copy), to
    // none more: the lock taken or released through one may be the same.
    let mut copies: Vec<u32> = vec![this_reg];
    loop {
        let more: Vec<u32> = cfg
            .insns
            .iter()
            .filter(|i| {
                matches!(i.opcode, 0x07..=0x09) && i.regs.get(1).is_some_and(|r| copies.contains(r))
            })
            .filter_map(|i| i.regs.first().copied())
            .filter(|r| !copies.contains(r))
            .collect();
        if more.is_empty() {
            break;
        }
        copies.extend(more);
    }
    if cfg.insns.iter().any(|i| {
        matches!(i.opcode, 0x1d | 0x1e)
            && i.regs
                .first()
                .is_some_and(|r| *r != this_reg && copies.contains(r))
    }) {
        return None;
    }
    if cfg.insns.iter().filter(|i| own(i, 0x1d)).count() != 1 {
        return None;
    }
    let range = |off: u32| {
        code.tries
            .iter()
            .find(|t| off >= t.start && off - t.start < u32::from(t.count))
    };
    let caught_all =
        |off: u32| range(off).is_some_and(|t| t.handlers.iter().any(|h| h.type_.is_none()));
    // Nothing anyone sees: `nop`, a move or a constant of a register, a `goto`.
    let inert = |op: u8| matches!(op, 0x00..=0x09 | 0x12..=0x19 | 0x28..=0x2a);
    let mut at: Vec<Option<Lock>> = vec![None; cfg.blocks.len()];
    let mut work = vec![0u32];
    if let Some(s) = at.get_mut(0) {
        *s = Some(Lock::Before);
    }
    let mut steps = 0usize;
    // Edges taken with the lock released, for loops among them.
    let mut released: Vec<(u32, u32)> = Vec::new();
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
                Lock::Before if !inert(insn.opcode) => return None,
                Lock::Released if !(inert(insn.opcode) || leaves) => return None,
                Lock::Held if flow == Flow::Return => return None,
                Lock::Held if sem::can_throw(insn.opcode) && !caught_all(insn.offset) => {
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
    if at.iter().any(Option::is_none) || !at.contains(&Some(Lock::Held)) {
        return None;
    }
    if has_loop(&released) {
        return None;
    }
    let mut bytes = code.insns.bytes.to_vec();
    for insn in cfg.insns.iter().filter(|i| own(i, 0x1d) || own(i, 0x1e)) {
        let k = insn.offset as usize * 2;
        bytes.get_mut(k..k + 2)?.copy_from_slice(&[0, 0]);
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
        let Some(ex) = read(mv.offset + 1).filter(|i| own(i, 0x1e)) else {
            return false;
        };
        read(ex.offset + 1).is_some_and(|t| {
            t.opcode == 0x27 && t.regs.first() == mv.regs.first() && range(t.offset).is_none()
        })
    };
    let tries = code
        .tries
        .iter()
        .filter_map(|t| {
            let handlers: Vec<_> = t
                .handlers
                .iter()
                .filter(|h| !(h.type_.is_none() && rethrows(h.addr)))
                .cloned()
                .collect();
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
