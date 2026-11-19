//! Dominators (Cooper, Harvey, Kennedy: "A Simple, Fast Dominance Algorithm") and
//! dominance frontiers. Every block of a [`Cfg`] is reachable from block 0.

use super::cfg::Cfg;

#[derive(Debug)]
pub struct Dom {
    /// Immediate dominator; the entry's is itself.
    pub idom: Vec<u32>,
    /// Blocks in reverse postorder.
    pub rpo: Vec<u32>,
    /// Dominator tree children.
    pub children: Vec<Vec<u32>>,
    /// Preorder and postorder numbers in the dominator tree, for constant-time queries.
    pre: Vec<u32>,
    post: Vec<u32>,
}

impl Dom {
    pub fn new(cfg: &Cfg) -> Dom {
        let n = cfg.blocks.len();
        // Reverse postorder by an explicit depth-first walk.
        let mut post_order: Vec<u32> = Vec::with_capacity(n);
        let mut seen = vec![false; n];
        let mut stack: Vec<(u32, usize)> = vec![(0, 0)];
        seen[0] = true;
        while let Some(&mut (b, ref mut k)) = stack.last_mut() {
            let succs = &cfg.blocks[b as usize].succs;
            if let Some(e) = succs.get(*k) {
                *k += 1;
                if !seen[e.to as usize] {
                    seen[e.to as usize] = true;
                    stack.push((e.to, 0));
                }
            } else {
                post_order.push(b);
                stack.pop();
            }
        }
        let rpo: Vec<u32> = post_order.iter().rev().copied().collect();
        let mut order = vec![u32::MAX; n];
        for (k, &b) in rpo.iter().enumerate() {
            order[b as usize] = k as u32;
        }
        const UNDEF: u32 = u32::MAX;
        let mut idom = vec![UNDEF; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in rpo.iter().skip(1) {
                let mut new = UNDEF;
                for &(p, _) in &cfg.blocks[b as usize].preds {
                    if idom[p as usize] == UNDEF {
                        continue;
                    }
                    new = if new == UNDEF {
                        p
                    } else {
                        let (mut x, mut y) = (p, new);
                        while x != y {
                            while order[x as usize] > order[y as usize] {
                                x = idom[x as usize];
                            }
                            while order[y as usize] > order[x as usize] {
                                y = idom[y as usize];
                            }
                        }
                        x
                    };
                }
                if idom[b as usize] != new {
                    idom[b as usize] = new;
                    changed = true;
                }
            }
        }
        let mut children = vec![Vec::new(); n];
        for &b in rpo.iter().skip(1) {
            children[idom[b as usize] as usize].push(b);
        }
        let (mut pre, mut post) = (vec![0u32; n], vec![0u32; n]);
        let mut clock = 0u32;
        let mut stack: Vec<(u32, usize)> = vec![(0, 0)];
        pre[0] = 0;
        while let Some(&mut (b, ref mut k)) = stack.last_mut() {
            if let Some(&c) = children[b as usize].get(*k) {
                *k += 1;
                clock += 1;
                pre[c as usize] = clock;
                stack.push((c, 0));
            } else {
                clock += 1;
                post[b as usize] = clock;
                stack.pop();
            }
        }
        Dom {
            idom,
            rpo,
            children,
            pre,
            post,
        }
    }

    /// Whether `a` dominates `b` (also when they are the same block).
    pub fn dominates(&self, a: u32, b: u32) -> bool {
        self.pre[a as usize] <= self.pre[b as usize]
            && self.post[b as usize] <= self.post[a as usize]
    }

    /// Dominance frontier of every block.
    pub fn frontiers(&self, cfg: &Cfg) -> Vec<Vec<u32>> {
        let mut df: Vec<Vec<u32>> = vec![Vec::new(); cfg.blocks.len()];
        for (b, blk) in cfg.blocks.iter().enumerate() {
            if blk.preds.len() < 2 {
                continue;
            }
            for &(p, _) in &blk.preds {
                let mut runner = p;
                while runner != self.idom[b] {
                    let f = &mut df[runner as usize];
                    if f.last() != Some(&(b as u32)) {
                        f.push(b as u32);
                    }
                    runner = self.idom[runner as usize];
                }
            }
        }
        df
    }

    /// Checks the dominator tree against its definition on small graphs: `idom(b)`
    /// dominates every predecessor path into `b`. The first wrong block.
    pub fn verify(&self, cfg: &Cfg) -> Result<(), String> {
        for &b in self.rpo.iter().skip(1) {
            let d = self.idom[b as usize];
            if d == u32::MAX || d == b {
                return Err(format!("block {b}: no immediate dominator"));
            }
            // Every predecessor is dominated by idom(b).
            for &(p, _) in &cfg.blocks[b as usize].preds {
                if !self.dominates(d, p) {
                    return Err(format!(
                        "block {b}: idom {d} does not dominate predecessor {p}"
                    ));
                }
            }
        }
        Ok(())
    }
}
