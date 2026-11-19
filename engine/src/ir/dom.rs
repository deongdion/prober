//! Dominators (Lengauer and Tarjan, "A Fast Algorithm for Finding Dominators in a
//! Flowgraph", with path compression) and dominance frontiers. Every block of a [`Cfg`] is reachable from block 0.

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
        const NONE: u32 = u32::MAX;
        let n = cfg.blocks.len();
        // Depth-first walk: preorder numbers (`num`, `vert`), tree parents, postorder.
        let mut num = vec![NONE; n];
        let mut vert: Vec<u32> = Vec::with_capacity(n);
        let mut parent: Vec<u32> = Vec::with_capacity(n);
        let mut post_order: Vec<u32> = Vec::with_capacity(n);
        let mut stack: Vec<(u32, usize)> = vec![(0, 0)];
        num[0] = 0;
        vert.push(0);
        parent.push(0);
        while let Some(&mut (b, ref mut k)) = stack.last_mut() {
            let succs = &cfg.blocks[b as usize].succs;
            if let Some(e) = succs.get(*k) {
                *k += 1;
                if num[e.to as usize] == NONE {
                    num[e.to as usize] = vert.len() as u32;
                    parent.push(num[b as usize]);
                    vert.push(e.to);
                    stack.push((e.to, 0));
                }
            } else {
                post_order.push(b);
                stack.pop();
            }
        }
        let rpo: Vec<u32> = post_order.iter().rev().copied().collect();
        // Lengauer-Tarjan with path compression: semidominators, then each immediate
        // dominator from the vertex of least semidominator on the tree path, found while
        // the tree is linked (no walk up the dominator tree: that is quadratic on wide
        // graphs). All numbers are preorder numbers.
        let m = vert.len();
        let mut semi: Vec<u32> = (0..m as u32).collect();
        let mut label: Vec<u32> = (0..m as u32).collect();
        let mut ancestor = vec![NONE; m];
        let mut path: Vec<u32> = Vec::new();
        // Vertices by semidominator, as linked lists.
        let mut bucket = vec![NONE; m];
        let mut next = vec![NONE; m];
        let mut inum = vec![0u32; m];
        // Vertex of least semidominator on the path from `v` up to the root of its tree.
        let eval =
            |v: u32, ancestor: &mut [u32], label: &mut [u32], semi: &[u32], path: &mut Vec<u32>| {
                if ancestor[v as usize] == NONE {
                    return v;
                }
                let mut x = v;
                while ancestor[ancestor[x as usize] as usize] != NONE {
                    path.push(x);
                    x = ancestor[x as usize];
                }
                while let Some(y) = path.pop() {
                    let a = ancestor[y as usize];
                    if semi[label[a as usize] as usize] < semi[label[y as usize] as usize] {
                        label[y as usize] = label[a as usize];
                    }
                    ancestor[y as usize] = ancestor[a as usize];
                }
                label[v as usize]
            };
        for w in (1..m).rev() {
            for &(p, _) in &cfg.blocks[vert[w] as usize].preds {
                let v = num[p as usize];
                if v == NONE {
                    continue;
                }
                let u = eval(v, &mut ancestor, &mut label, &semi, &mut path);
                semi[w] = semi[w].min(semi[u as usize]);
            }
            let s = semi[w] as usize;
            next[w] = bucket[s];
            bucket[s] = w as u32;
            let pw = parent[w];
            ancestor[w] = pw;
            let mut v = std::mem::replace(&mut bucket[pw as usize], NONE);
            while v != NONE {
                let u = eval(v, &mut ancestor, &mut label, &semi, &mut path);
                inum[v as usize] = if semi[u as usize] < semi[v as usize] {
                    u
                } else {
                    pw
                };
                v = next[v as usize];
            }
        }
        for w in 1..m {
            if inum[w] != semi[w] {
                inum[w] = inum[inum[w] as usize];
            }
        }
        let mut idom = vec![NONE; n];
        for w in 0..m {
            idom[vert[w] as usize] = vert[inum[w] as usize];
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

    /// Dominance frontier of every block; `None` past `limit` entries in all (frontiers
    /// can hold blocks times blocks entries).
    pub fn frontiers(&self, cfg: &Cfg, limit: usize) -> Option<Vec<Vec<u32>>> {
        let mut df: Vec<Vec<u32>> = vec![Vec::new(); cfg.blocks.len()];
        let mut total = 0usize;
        for (b, blk) in cfg.blocks.iter().enumerate() {
            if blk.preds.len() < 2 {
                continue;
            }
            for &(p, _) in &blk.preds {
                let mut runner = p;
                while runner != self.idom[b] {
                    let f = &mut df[runner as usize];
                    // Reached by an earlier predecessor of `b`: so is the rest of the walk.
                    if f.last() == Some(&(b as u32)) {
                        break;
                    }
                    f.push(b as u32);
                    total += 1;
                    if total > limit {
                        return None;
                    }
                    runner = self.idom[runner as usize];
                }
            }
        }
        Some(df)
    }

    /// Checks the dominator tree: `idom(b)` dominates every predecessor of `b`, and on
    /// graphs of at most [`FULL_CHECK`] blocks, the tree's dominance relation equals the
    /// one found by the iterative set equations. The first wrong block.
    pub fn verify(&self, cfg: &Cfg) -> Result<(), String> {
        let n = cfg.blocks.len();
        if self.rpo.len() != n || self.rpo.first() != Some(&0) {
            return Err("reverse postorder does not cover the graph".into());
        }
        for &b in self.rpo.iter().skip(1) {
            let d = self.idom[b as usize];
            if d as usize >= n || d == b || !self.dominates(d, b) {
                return Err(format!("block {b}: no immediate dominator"));
            }
            for &(p, _) in &cfg.blocks[b as usize].preds {
                if !self.dominates(d, p) {
                    return Err(format!(
                        "block {b}: idom {d} does not dominate predecessor {p}"
                    ));
                }
            }
        }
        if n > FULL_CHECK {
            return if n <= ITERATIVE_CHECK {
                self.verify_iterative(cfg)
            } else {
                Ok(())
            };
        }
        // dom(b) = {b} + the intersection of dom(p) over predecessors p, to a fixed point.
        let words = n.div_ceil(64);
        let mut sets = vec![u64::MAX; n * words];
        sets[..words].fill(0);
        sets[0] |= 1;
        let mut changed = true;
        let mut acc = vec![0u64; words];
        while changed {
            changed = false;
            for &b in self.rpo.iter().skip(1) {
                let b = b as usize;
                acc.fill(u64::MAX);
                for &(p, _) in &cfg.blocks[b].preds {
                    let ps = &sets[p as usize * words..(p as usize + 1) * words];
                    for (a, x) in acc.iter_mut().zip(ps) {
                        *a &= x;
                    }
                }
                acc[b / 64] |= 1 << (b % 64);
                let cur = &mut sets[b * words..(b + 1) * words];
                if *cur != acc[..] {
                    cur.copy_from_slice(&acc);
                    changed = true;
                }
            }
        }
        let count = |b: usize| {
            sets[b * words..(b + 1) * words]
                .iter()
                .map(|w| w.count_ones())
                .sum::<u32>()
        };
        for b in 1..n {
            // The immediate dominator is the strict dominator with the most dominators.
            let want = (0..n)
                .filter(|&a| a != b && sets[b * words + a / 64] >> (a % 64) & 1 == 1)
                .max_by_key(|&a| count(a));
            if want != Some(self.idom[b] as usize) {
                return Err(format!("block {b}: immediate dominator is {want:?}"));
            }
        }
        for b in 0..n {
            for a in 0..n {
                let by_sets = sets[b * words + a / 64] >> (a % 64) & 1 == 1;
                if by_sets != self.dominates(a as u32, b as u32) {
                    return Err(format!(
                        "block {b}: tree and set equations disagree on block {a}"
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Largest graph whose dominators [`Dom::verify`] recomputes by set equations.
const FULL_CHECK: usize = 1024;
/// Largest graph whose immediate dominators [`Dom::verify`] recomputes by the iterative
/// algorithm (Cooper, Harvey, Kennedy), independent of the semi-NCA construction.
const ITERATIVE_CHECK: usize = 1 << 14;

impl Dom {
    fn verify_iterative(&self, cfg: &Cfg) -> Result<(), String> {
        const UNDEF: u32 = u32::MAX;
        let n = cfg.blocks.len();
        let mut order = vec![UNDEF; n];
        for (k, &b) in self.rpo.iter().enumerate() {
            order[b as usize] = k as u32;
        }
        let mut idom = vec![UNDEF; n];
        idom[0] = 0;
        let mut changed = true;
        while changed {
            changed = false;
            for &b in self.rpo.iter().skip(1) {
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
        match (0..n).find(|&b| idom[b] != self.idom[b]) {
            Some(b) => Err(format!(
                "block {b}: immediate dominator {} by the iterative algorithm, {} here",
                idom[b], self.idom[b]
            )),
            None => Ok(()),
        }
    }
}
