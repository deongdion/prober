//! Reference types of SSA values, the second stage of type inference (GUIDE 3.5): the
//! class or array type of each value [`crate::types`] found to be a reference.
//!
//! What defines a reference names its type: `new-instance`, `new-array`, a string or class
//! constant, `check-cast`, a field, a call's return, a parameter, a caught exception. A
//! move passes it on, and `aget-object` gives the element type of its array. Where several
//! meet in a phi, the value is of the closest type all of them are: the nearest common
//! superclass, or failing that (only `Object` in common) the first interface both
//! implement. `null` names no type and joins as nothing.

use std::collections::{HashMap, HashSet, VecDeque};

use crate::{
    dex::{DexFile, TryBlock, descriptor_to_java},
    ir::{
        cfg::Cfg,
        ssa::{Def, Ssa},
    },
    types::{Kinds, kind::L},
};

const OBJECT: &str = "Ljava/lang/Object;";
const NONE: u32 = u32::MAX;

/// Type descriptors of what instructions name.
pub trait RefLookup {
    /// Descriptor of type `idx`.
    fn type_desc(&self, idx: u32) -> Option<String>;
    /// Descriptor of the type of field `idx`.
    fn field_type(&self, idx: u32) -> Option<String>;
    /// Descriptor of the return type of method `idx`.
    fn method_ret(&self, idx: u32) -> Option<String>;
    /// Descriptor of the return type of proto `idx`.
    fn proto_ret(&self, idx: u32) -> Option<String>;
}

impl RefLookup for DexFile {
    fn type_desc(&self, idx: u32) -> Option<String> {
        self.type_descriptor(idx).ok().map(|d| d.to_string())
    }
    fn field_type(&self, idx: u32) -> Option<String> {
        let f = self.field(idx).ok()?;
        self.type_desc(f.type_)
    }
    fn method_ret(&self, idx: u32) -> Option<String> {
        let m = self.method(idx).ok()?;
        self.proto_ret(m.proto)
    }
    fn proto_ret(&self, idx: u32) -> Option<String> {
        let p = self.proto(idx).ok()?;
        self.type_desc(p.return_type)
    }
}

/// Direct supertypes of a class by Java name (`a.B$C`), superclass first; `None` if the
/// class is unknown.
pub trait Supers {
    fn parents(&self, class: &str) -> Option<&[Box<str>]>;
}

impl Supers for crate::hierarchy::Hierarchy {
    fn parents(&self, class: &str) -> Option<&[Box<str>]> {
        crate::hierarchy::Hierarchy::parents(self, class)
    }
}

/// Descriptors of a method's parameters as its registers hold them: the receiver unless
/// static, then each parameter.
pub fn param_types(dex: &DexFile, method_idx: u32, is_static: bool) -> Option<Vec<String>> {
    let m = dex.method(method_idx).ok()?;
    let p = dex.proto(m.proto).ok()?;
    let mut v = Vec::new();
    if !is_static {
        v.push(dex.type_desc(m.class)?);
    }
    for t in dex.type_list(p.parameters_off).ok()? {
        v.push(dex.type_desc(t)?);
    }
    Some(v)
}

/// Reference types of a method's values.
#[derive(Debug, Default)]
pub struct Refs {
    /// Per SSA value, an index into `names`; [`Refs::get`] reads it.
    ty: Vec<u32>,
    names: Vec<Box<str>>,
    /// Phis whose arguments are of different types.
    pub joins: u32,
    /// Of those, the ones that became `Object` because a class on the way is unknown.
    pub unknown_joins: u32,
}

impl Refs {
    /// The type descriptor of value `v`; `None` for a value that is no reference, or that
    /// nothing names a type of (`null` only, `invoke-custom`).
    pub fn get(&self, v: u32) -> Option<&str> {
        let t = *self.ty.get(v as usize)?;
        self.names.get(t as usize).map(|s| &**s)
    }
}

struct Table<'a> {
    names: Vec<Box<str>>,
    index: HashMap<Box<str>, u32>,
    sup: &'a dyn Supers,
    /// Joins already made, with whether the classes on the way were all known.
    joined: HashMap<(u32, u32), (u32, bool)>,
}

impl Table<'_> {
    fn intern(&mut self, d: &str) -> u32 {
        if let Some(&i) = self.index.get(d) {
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push(d.into());
        self.index.insert(d.into(), i);
        i
    }

    /// A reference descriptor's index; `NONE` for a primitive or nothing.
    fn reference(&mut self, d: Option<String>) -> u32 {
        match d {
            Some(d) if d.starts_with(['L', '[']) => self.intern(&d),
            _ => NONE,
        }
    }

    /// The closest type both `a` and `b` are, and whether every class on the way is known.
    fn join(&mut self, a: u32, b: u32) -> (u32, bool) {
        if a == b || b == NONE {
            return (a, true);
        }
        if a == NONE {
            return (b, true);
        }
        let key = (a.min(b), a.max(b));
        if let Some(&r) = self.joined.get(&key) {
            return r;
        }
        let (x, y) = (
            self.names[a as usize].clone(),
            self.names[b as usize].clone(),
        );
        let r = match (x.strip_prefix('['), y.strip_prefix('[')) {
            (Some(ex), Some(ey)) => {
                if ex.starts_with(['L', '[']) && ey.starts_with(['L', '[']) {
                    let (ea, eb) = (self.intern(ex), self.intern(ey));
                    let (e, known) = self.join(ea, eb);
                    let d = format!("[{}", self.names[e as usize]);
                    (self.intern(&d), known)
                } else {
                    (self.intern(OBJECT), true)
                }
            }
            (None, None) => {
                let (c, known) =
                    class_join(self.sup, &descriptor_to_java(&x), &descriptor_to_java(&y));
                let d = format!("L{};", c.replace('.', "/"));
                (self.intern(&d), known)
            }
            _ => (self.intern(OBJECT), true),
        };
        self.joined.insert(key, r);
        r
    }
}

/// Supertypes of `class`, itself first, nearest first; and whether all were known.
fn ancestors(sup: &dyn Supers, class: &str) -> (Vec<Box<str>>, bool) {
    let mut seen: HashSet<Box<str>> = HashSet::new();
    let mut order = Vec::new();
    let mut known = true;
    let mut queue: VecDeque<Box<str>> = VecDeque::from([class.into()]);
    while let Some(c) = queue.pop_front() {
        if order.len() >= 256 || !seen.insert(c.clone()) {
            continue;
        }
        match sup.parents(&c) {
            Some(ps) => queue.extend(ps.iter().cloned()),
            None if &*c != "java.lang.Object" => known = false,
            None => {}
        }
        order.push(c);
    }
    (order, known)
}

/// The closest class or interface both `x` and `y` are (Java names).
fn class_join(sup: &dyn Supers, x: &str, y: &str) -> (String, bool) {
    let (ax, kx) = ancestors(sup, x);
    let (ay, ky) = ancestors(sup, y);
    let in_y: HashSet<&str> = ay.iter().map(|s| &**s).collect();
    if in_y.contains(x) {
        return (x.to_string(), true);
    }
    if ax.iter().any(|c| **c == *y) {
        return (y.to_string(), true);
    }
    // The superclass chain first, then interfaces, nearest first.
    let mut cur: Option<&str> = Some(x);
    for _ in 0..256 {
        let Some(c) = cur else { break };
        if c != "java.lang.Object" && in_y.contains(c) {
            return (c.to_string(), true);
        }
        cur = sup.parents(c).and_then(|p| p.first()).map(|s| &**s);
    }
    for c in &ax {
        if &**c != "java.lang.Object" && in_y.contains(&**c) {
            return (c.to_string(), true);
        }
    }
    ("java.lang.Object".to_string(), kx && ky)
}

/// Infers the reference type of each value `kinds` found to be a reference. `params` are
/// the descriptors of the parameters as [`param_types`] gives them.
pub fn infer(
    cfg: &Cfg,
    ssa: &Ssa,
    kinds: &Kinds,
    lk: &dyn RefLookup,
    sup: &dyn Supers,
    params: &[String],
    tries: &[TryBlock],
) -> Refs {
    let n = ssa.values.len();
    let mut t = Table {
        names: Vec::new(),
        index: HashMap::new(),
        sup,
        joined: HashMap::new(),
    };
    let mut ty = vec![NONE; n];
    // Parameter registers, from `registers - ins` up, a wide parameter taking two.
    let mut param_at: HashMap<u32, u32> = HashMap::new();
    let mut r = cfg.registers.saturating_sub(cfg.ins);
    for p in params {
        let i = t.reference(Some(p.clone()));
        param_at.insert(r, i);
        r += if p.starts_with(['J', 'D']) { 2 } else { 1 };
    }
    let defs = |i: usize| &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
    let uses = |i: usize| &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
    // Instructions whose result follows from another value's type.
    let mut flowing: Vec<usize> = Vec::new();
    for (v, val) in ssa.values.iter().enumerate() {
        if let Def::Param = val.def {
            ty[v] = param_at.get(&val.reg).copied().unwrap_or(NONE);
        }
    }
    for (i, insn) in cfg.insns.iter().enumerate() {
        let Some(&d) = defs(i).first() else { continue };
        let named = match insn.opcode {
            0x1a | 0x1b => Some("Ljava/lang/String;".to_string()),
            0x1c => Some("Ljava/lang/Class;".to_string()),
            0x1f | 0x22 | 0x23 | 0x24 | 0x25 => lk.type_desc(insn.index),
            0x54 | 0x62 => lk.field_type(insn.index),
            0x6e..=0x72 | 0x74..=0x78 => lk.method_ret(insn.index),
            0xfa | 0xfb => lk.proto_ret(insn.index2),
            0x0d => {
                // The types the handlers at this address catch; catch-all is Throwable.
                let mut c = NONE;
                for h in tries.iter().flat_map(|tr| &tr.handlers) {
                    if h.addr == insn.offset {
                        let d = match h.type_ {
                            Some(x) => lk.type_desc(x),
                            None => Some("Ljava/lang/Throwable;".to_string()),
                        };
                        let x = t.reference(d);
                        c = t.join(c, x).0;
                    }
                }
                ty[d as usize] = c;
                continue;
            }
            0x07..=0x09 | 0x0c | 0x46 => {
                flowing.push(i);
                continue;
            }
            _ => continue,
        };
        ty[d as usize] = t.reference(named);
    }
    // Moves, array reads and phis until nothing changes. Types only rise toward
    // `Object`, so this ends; the bound guards against a hierarchy with a cycle.
    for _ in 0..64 {
        let mut changed = false;
        for &i in &flowing {
            let (Some(&d), Some(&u)) = (defs(i).first(), uses(i).first()) else {
                continue;
            };
            let next = if cfg.insns[i].opcode == 0x46 {
                match t.names.get(ty[u as usize] as usize) {
                    Some(a) => match a.strip_prefix('[') {
                        Some(e) => {
                            let e = e.to_string();
                            t.reference(Some(e))
                        }
                        None => NONE,
                    },
                    None => NONE,
                }
            } else {
                ty[u as usize]
            };
            if next != ty[d as usize] {
                ty[d as usize] = next;
                changed = true;
            }
        }
        for p in &ssa.phis {
            let mut j = NONE;
            for &a in &p.args {
                if !kinds.literal[a as usize] {
                    j = t.join(j, ty[a as usize]).0;
                }
            }
            if j != ty[p.value as usize] {
                ty[p.value as usize] = j;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut joins = 0;
    let mut unknown_joins = 0;
    for p in &ssa.phis {
        let mut args: Vec<u32> = p
            .args
            .iter()
            .filter(|&&a| !kinds.literal[a as usize])
            .map(|&a| ty[a as usize])
            .filter(|&x| x != NONE)
            .collect();
        args.sort_unstable();
        args.dedup();
        if args.len() > 1 {
            joins += 1;
            let mut j = args[0];
            let mut known = true;
            for &a in &args[1..] {
                let (r, k) = t.join(j, a);
                j = r;
                known &= k;
            }
            if !known && &*t.names[j as usize] == OBJECT {
                unknown_joins += 1;
            }
        }
    }
    for (v, x) in ty.iter_mut().enumerate() {
        if kinds.kind.get(v).is_none_or(|&k| k & L == 0) || kinds.literal[v] {
            *x = NONE;
        }
    }
    Refs {
        ty,
        names: t.names,
        joins,
        unknown_joins,
    }
}

#[cfg(test)]
mod tests {
    use super::{RefLookup, Supers, infer};
    use crate::{
        dex::{CodeItem, insn::Insns},
        ir::{cfg::Cfg, dom::Dom, ssa::Ssa},
        types::{self, Sig, kind::*},
    };

    const TYPES: [&str; 6] = ["LA;", "LB;", "LD;", "[LA;", "[LB;", "LU;"];

    /// Classes A and B extend C and implement I; D extends Object and implements I; U is
    /// unknown.
    type Parents = Box<[Box<str>]>;
    struct World(Vec<(Box<str>, Parents)>);
    impl World {
        fn new() -> Self {
            let p = |s: &[&str]| s.iter().map(|&x| x.into()).collect::<Box<[Box<str>]>>();
            World(vec![
                ("A".into(), p(&["C", "I"])),
                ("B".into(), p(&["C", "I"])),
                ("C".into(), p(&["java.lang.Object"])),
                ("D".into(), p(&["java.lang.Object", "I"])),
                ("I".into(), p(&["java.lang.Object"])),
                ("java.lang.Object".into(), p(&[])),
            ])
        }
    }
    impl Supers for World {
        fn parents(&self, class: &str) -> Option<&[Box<str>]> {
            self.0
                .iter()
                .find(|(c, _)| &**c == class)
                .map(|(_, p)| &p[..])
        }
    }
    impl RefLookup for World {
        fn type_desc(&self, idx: u32) -> Option<String> {
            TYPES.get(idx as usize).map(|s| s.to_string())
        }
        fn field_type(&self, _: u32) -> Option<String> {
            None
        }
        fn method_ret(&self, _: u32) -> Option<String> {
            None
        }
        fn proto_ret(&self, _: u32) -> Option<String> {
            None
        }
    }
    impl types::Lookup for World {
        fn field(&self, _: u32) -> Option<u8> {
            None
        }
        fn method(&self, _: u32) -> Option<Sig> {
            None
        }
        fn proto(&self, _: u32) -> Option<Sig> {
            None
        }
        fn element(&self, idx: u32) -> Option<u8> {
            TYPES
                .get(idx as usize)
                .map(|d| types::of_descriptor(d.get(1..).unwrap_or_default()))
        }
    }

    /// The type of what the method returns (`return-object` last), and the joins.
    fn returned(units: &[u16], registers: u16) -> (Option<String>, u32, u32) {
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
            tries: Vec::new(),
        };
        let cfg = Cfg::build(&code).expect("cfg");
        let dom = Dom::new(&cfg);
        let ssa = Ssa::try_build(&cfg, &dom).expect("ssa");
        let w = World::new();
        let k = types::infer(&cfg, &ssa, &w, &[], L);
        assert!(k.conflicts.is_empty() && k.unmodeled == 0);
        let r = infer(&cfg, &ssa, &k, &w, &w, &[], &[]);
        let last = cfg.insns.len() - 1;
        let v = ssa.uses[ssa.use_at[last] as usize];
        (r.get(v).map(str::to_string), r.joins, r.unknown_joins)
    }

    /// const/4 v1, 0; if-eqz v1, L; `first` v0; goto M; L: `second` v0; M: return-object v0
    fn phi(first: [u16; 2], second: [u16; 2]) -> (Option<String>, u32, u32) {
        let units = [
            0x0112, 0x0138, 0x0005, first[0], first[1], 0x0328, second[0], second[1], 0x0011,
        ];
        returned(&units, 2)
    }

    fn new(t: u16) -> [u16; 2] {
        [0x0022, t]
    }

    #[test]
    fn phis_take_the_closest_common_type() {
        // A and B: their superclass C.
        assert_eq!(phi(new(0), new(1)), (Some("LC;".into()), 1, 0));
        // A and D: no common superclass but Object; both implement I.
        assert_eq!(phi(new(0), new(2)), (Some("LI;".into()), 1, 0));
        // A and A: A, no join.
        assert_eq!(phi(new(0), new(0)), (Some("LA;".into()), 0, 0));
        // new-array v0, v1 of A[] and of B[]: C[].
        assert_eq!(phi([0x1023, 3], [0x1023, 4]), (Some("[LC;".into()), 1, 0));
        // A and an unknown class: Object, counted.
        assert_eq!(
            phi(new(0), new(5)),
            (Some("Ljava/lang/Object;".into()), 1, 1)
        );
    }

    #[test]
    fn null_names_no_type() {
        // A and `const/4 v0, 0; nop`: A.
        assert_eq!(phi(new(0), [0x0012, 0x0000]), (Some("LA;".into()), 0, 0));
    }

    #[test]
    fn arrays_and_casts_name_their_types() {
        // const/4 v1, 0; new-array v0, v1, A[]; aget-object v2, v0, v1; return-object v2
        let aget = [0x0112, 0x1023, 0x0003, 0x0246, 0x0100, 0x0211];
        assert_eq!(returned(&aget, 3).0.as_deref(), Some("LA;"));
        // const/4 v0, 0; check-cast v0, D; return-object v0
        let cast = [0x0012, 0x001f, 0x0002, 0x0011];
        assert_eq!(returned(&cast, 1).0.as_deref(), Some("LD;"));
    }
}
