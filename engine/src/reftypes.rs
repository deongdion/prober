//! Reference types of SSA values, the second stage of type inference (GUIDE 3.5): the
//! class or array type of each value [`crate::types`] found to be a reference.
//!
//! What defines a reference names its type: `new-instance`, `new-array`, a string or class
//! constant, `check-cast`, a field, a call's return, a parameter, a caught exception. A
//! move passes it on, and `aget-object` gives the element type of its array. Where several
//! meet in a phi, the value is of the closest type all of them are, whatever their order:
//! the nearest common superclass; if that is `Object`, the one common interface no other
//! common one extends; else `Object`. An array is also a `Cloneable` and a `Serializable`.
//! `null` names no type and joins as nothing.
//!
//! A value only `null` flows into (a phi of `null`s, a move of one) takes its type from
//! what reads it instead: an argument's parameter, a field or array element it is stored
//! into, the method's return, `throw`, a typed phi or move it flows into. Of the types its
//! reads name, it takes the one that is all of them; where none is (d8 passes one `null`
//! register as several unrelated arguments), `Object`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

use crate::{
    dex::{DexFile, TryBlock, descriptor_to_java},
    ir::{
        cfg::Cfg,
        ssa::{Def, Ssa},
    },
    types::{Kinds, kind::L},
};

/// Most steps passing the types a value's reads name on to its copies' sources.
const READS_WORK: usize = 1 << 24;
/// Most types a value's reads may name and it still take one of them.
const READ_NAMES: usize = 64;
/// Most tests of one named type against another for a method.
const READ_TESTS: usize = 1 << 22;

const OBJECT: &str = "Ljava/lang/Object;";
const NONE: u32 = u32::MAX;

/// The types instructions name, by their indexes (types are named by [`Table`] once).
pub trait RefLookup {
    /// Descriptor of type `idx`.
    fn type_desc(&self, idx: u32) -> Option<String>;
    /// Type of field `idx`.
    fn field_type(&self, idx: u32) -> Option<u32>;
    /// Return type of method `idx`.
    fn method_ret(&self, idx: u32) -> Option<u32>;
    /// Return type of proto `idx`.
    fn proto_ret(&self, idx: u32) -> Option<u32>;
    /// The class of method `idx` and its first `most` parameters' types.
    fn method_args(&self, idx: u32, most: usize) -> Option<Vec<u32>>;
}

impl RefLookup for DexFile {
    fn type_desc(&self, idx: u32) -> Option<String> {
        self.type_descriptor(idx).ok().map(|d| d.to_string())
    }
    fn field_type(&self, idx: u32) -> Option<u32> {
        Some(self.field(idx).ok()?.type_)
    }
    fn method_ret(&self, idx: u32) -> Option<u32> {
        let m = self.method(idx).ok()?;
        self.proto_ret(m.proto)
    }
    fn proto_ret(&self, idx: u32) -> Option<u32> {
        Some(self.proto(idx).ok()?.return_type)
    }
    fn method_args(&self, idx: u32, most: usize) -> Option<Vec<u32>> {
        let m = self.method(idx).ok()?;
        let p = self.proto(m.proto).ok()?;
        let mut v = vec![m.class];
        v.extend(self.type_list_head(p.parameters_off, most).ok()?);
        Some(v)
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
    /// Whether the types still changed when the rounds ran out, or the work on
    /// supertypes did (see [`SUPER_WORK`]).
    pub capped: bool,
    /// Whether, after the last round of typing from reads, reads would still type a value
    /// left with no type, or a bound on that typing's work cut it short.
    pub read_capped: bool,
    /// Values typed from what reads them, and of those, the ones whose reads name no one
    /// type that is all the others (left `Object`): unrelated types, or where a class is
    /// unknown (`read_unknown`, counted in neither).
    pub from_reads: u32,
    pub read_conflicts: u32,
    pub read_unknown: u32,
}

impl Refs {
    /// The type descriptor of value `v`; `None` for a value that is no reference, or that
    /// nothing names a type of (`null` only, `invoke-custom`).
    pub fn get(&self, v: u32) -> Option<&str> {
        let t = *self.ty.get(v as usize)?;
        self.names.get(t as usize).map(|s| &**s)
    }
}

/// What one type is: its superclass chain (itself first) and all its supertypes (itself
/// included), as types of a [`Table`]; and whether every class on the way is known.
struct Supertypes {
    chain: Vec<u32>,
    all: HashSet<u32>,
    known: bool,
}

/// At most this many rounds of typing from reads and flowing on, after the first.
const MAX_READ_ROUNDS: u32 = 8;

/// At most this many supertypes of one type are followed.
const MAX_SUPERS: usize = 256;

/// At most this many parents (the same one again included) are looked at for the
/// supertypes of one type.
const MAX_PARENTS: usize = 1 << 14;

/// The most work on supertypes one method may take (names gone over, each one and one
/// more for each 32 bytes of it, and supertypes joins weigh against each other): past
/// it, types not yet worked out are unknown.
const SUPER_WORK: usize = 1 << 24;

/// Takes the work of going over name `n` from `work` (see [`SUPER_WORK`]); false, and
/// none left, where that would leave none.
fn take(work: &mut usize, n: &str) -> bool {
    match work.checked_sub(1 + n.len() / 32) {
        Some(left) if left > 0 => {
            *work = left;
            true
        }
        _ => {
            *work = 0;
            false
        }
    }
}

/// Supertypes of `class` (Java name), itself included; and whether all were known (not
/// where more than [`MAX_SUPERS`] are, or more than [`MAX_PARENTS`] parents, or `work`,
/// are looked at on the way). Each parent looked at takes its work (`class` itself
/// that of its caller).
fn ancestors(sup: &dyn Supers, class: &str, work: &mut usize) -> (Vec<Box<str>>, bool) {
    let mut seen: HashSet<Box<str>> = HashSet::from([class.into()]);
    let mut order: Vec<Box<str>> = vec![class.into()];
    let mut known = true;
    let mut looked = 0usize;
    let mut queue: VecDeque<Box<str>> = VecDeque::from([class.into()]);
    'classes: while let Some(c) = queue.pop_front() {
        match sup.parents(&c) {
            Some(ps) => {
                for p in ps {
                    looked += 1;
                    if looked > MAX_PARENTS || !take(work, p) {
                        known = false;
                        break 'classes;
                    }
                    if seen.contains(p) {
                        continue;
                    }
                    if seen.len() >= MAX_SUPERS {
                        known = false;
                        break 'classes;
                    }
                    seen.insert(p.clone());
                    order.push(p.clone());
                    queue.push_back(p.clone());
                }
            }
            None if &*c != "java.lang.Object" => known = false,
            None => {}
        }
    }
    (order, known)
}

struct Table<'a> {
    names: Vec<Box<str>>,
    index: HashMap<Box<str>, u32>,
    sup: &'a dyn Supers,
    /// Joins already made, by the sorted types joined.
    joined: HashMap<Vec<u32>, (u32, bool)>,
    /// The supertypes of each type asked of, and the element type of each array of
    /// references.
    supers: HashMap<u32, Rc<Supertypes>>,
    elems: HashMap<u32, u32>,
    /// Each class type as its supertypes are named (see [`Table::norm`]).
    norms: HashMap<u32, u32>,
    /// Each type of the dex file named: its type (`NONE` for a primitive or none) and
    /// whether it is wide.
    dex_types: HashMap<u32, Option<(u32, bool)>>,
    /// `Object`.
    object: u32,
    /// Work on supertypes left (see [`SUPER_WORK`]), and whether it ran out.
    work: usize,
    out_of_work: bool,
}

impl<'a> Table<'a> {
    fn new(sup: &'a dyn Supers) -> Self {
        let mut t = Table {
            names: Vec::new(),
            index: HashMap::new(),
            sup,
            joined: HashMap::new(),
            supers: HashMap::new(),
            elems: HashMap::new(),
            norms: HashMap::new(),
            dex_types: HashMap::new(),
            object: 0,
            work: SUPER_WORK,
            out_of_work: false,
        };
        t.object = t.intern(OBJECT);
        t
    }

    fn intern(&mut self, d: &str) -> u32 {
        if let Some(&i) = self.index.get(d) {
            return i;
        }
        let i = self.names.len() as u32;
        self.names.push(d.into());
        self.index.insert(d.into(), i);
        i
    }

    /// Type `idx` of the dex file (see [`RefLookup`]): its type (`NONE` for a primitive
    /// or none) and whether it is wide, its name read once.
    fn dex_type(&mut self, lk: &dyn RefLookup, idx: u32) -> Option<(u32, bool)> {
        if let Some(&r) = self.dex_types.get(&idx) {
            return r;
        }
        let r = lk.type_desc(idx).map(|d| {
            let wide = d.starts_with(['J', 'D']);
            (self.reference(Some(d)), wide)
        });
        self.dex_types.insert(idx, r);
        r
    }

    /// A reference descriptor's index; `NONE` for a primitive or nothing.
    fn reference(&mut self, d: Option<String>) -> u32 {
        match d {
            Some(d) if d.starts_with(['L', '[']) => self.intern(&d),
            _ => NONE,
        }
    }

    /// Whether type `t` is an array.
    fn array(&self, t: u32) -> bool {
        self.names
            .get(t as usize)
            .is_some_and(|d| d.starts_with('['))
    }

    /// The element type of array type `t`, when that is a reference.
    fn elem(&mut self, t: u32) -> Option<u32> {
        if let Some(&e) = self.elems.get(&t) {
            return Some(e);
        }
        let d = self.names.get(t as usize)?.strip_prefix('[')?;
        if !d.starts_with(['L', '[']) {
            return None;
        }
        let d = d.to_string();
        let e = self.intern(&d);
        self.elems.insert(t, e);
        Some(e)
    }

    /// The supertypes of type `t`, worked out once.
    fn supers_of(&mut self, t: u32) -> Rc<Supertypes> {
        if let Some(st) = self.supers.get(&t) {
            return st.clone();
        }
        let d = self.names.get(t as usize).cloned().unwrap_or_default();
        let st = if !take(&mut self.work, &d) {
            Supertypes {
                chain: Vec::new(),
                all: HashSet::new(),
                known: false,
            }
        } else if d.starts_with('[') {
            // Every array is an Object, a Cloneable and a Serializable.
            let all = [OBJECT, "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"];
            Supertypes {
                chain: vec![self.object],
                all: all.iter().map(|c| self.intern(c)).collect(),
                known: true,
            }
        } else {
            let class = descriptor_to_java(&d);
            let (names, mut known) = ancestors(self.sup, &class, &mut self.work);
            let mut chain = Vec::new();
            let mut cur: Option<Box<str>> = Some(class.into());
            while let Some(c) = cur {
                if chain.len() >= MAX_SUPERS || !take(&mut self.work, &c) {
                    known = false;
                    break;
                }
                cur = self.sup.parents(&c).and_then(|p| p.first()).cloned();
                chain.push(self.intern(&class_descriptor(&c)));
            }
            // (Each name gone over again, its work taken when it was looked at.)
            Supertypes {
                chain,
                all: names
                    .iter()
                    .map(|c| self.intern(&class_descriptor(c)))
                    .collect(),
                known,
            }
        };
        self.out_of_work |= self.work == 0;
        let st = Rc::new(st);
        self.supers.insert(t, st.clone());
        st
    }

    /// Class type `t` as its supertypes are named: by the descriptor of its Java name
    /// (the same but where a name is no proper descriptor), worked out once.
    fn norm(&mut self, t: u32) -> u32 {
        if let Some(&n) = self.norms.get(&t) {
            return n;
        }
        let d = self.names.get(t as usize).cloned().unwrap_or_default();
        let n = if take(&mut self.work, &d) {
            self.intern(&class_descriptor(&descriptor_to_java(&d)))
        } else {
            self.out_of_work = true;
            t
        };
        self.norms.insert(t, n);
        n
    }

    /// Whether a value of type `t` is also of type `s`; `None` where an unknown class
    /// leaves it open.
    fn is_a(&mut self, t: u32, s: u32) -> Option<bool> {
        if t == s || s == self.object {
            return Some(true);
        }
        match (self.array(t), self.array(s)) {
            (true, true) => match (self.elem(t), self.elem(s)) {
                (Some(a), Some(b)) => self.is_a(a, b),
                _ => Some(false),
            },
            (_, true) => Some(false),
            _ => {
                let st = self.supers_of(t);
                let s = self.norm(s);
                if st.all.contains(&s) {
                    Some(true)
                } else {
                    st.known.then_some(false)
                }
            }
        }
    }

    /// The closest type all of `types` are (`NONE` ignored), and whether every class on
    /// the way is known. The order of `types` does not matter.
    fn join(&mut self, types: &[u32]) -> (u32, bool) {
        // Most phis join one type (or it and nothing): no set to build.
        let mut it = types.iter().copied().filter(|&x| x != NONE);
        let one = it.next().unwrap_or(NONE);
        if it.all(|x| x == one) {
            return (one, true);
        }
        let mut set: Vec<u32> = types.iter().copied().filter(|&x| x != NONE).collect();
        set.sort_unstable();
        set.dedup();
        if let Some(&r) = self.joined.get(&set) {
            return r;
        }
        let elems: Option<Vec<u32>> = set.iter().map(|&t| self.elem(t)).collect();
        let r = if set.contains(&self.object) {
            (self.object, true)
        } else if let Some(elems) = elems {
            // Arrays of references: arrays of what their elements join to.
            let (e, known) = self.join(&elems);
            let d = format!("[{}", self.names.get(e as usize).map_or("", |d| &**d));
            (self.intern(&d), known)
        } else {
            self.common(&set)
        };
        self.joined.insert(set, r);
        r
    }

    /// The closest class or interface all of `types` are: their nearest common
    /// superclass; if that is `Object`, the one common interface no other common one
    /// extends; else `Object`.
    fn common(&mut self, types: &[u32]) -> (u32, bool) {
        let object = self.object;
        let st: Vec<Rc<Supertypes>> = types.iter().map(|&t| self.supers_of(t)).collect();
        let known = st.iter().all(|s| s.known);
        let Some((first, rest)) = st.split_first() else {
            return (object, known);
        };
        let in_all = |c: &u32| rest.iter().all(|s| s.all.contains(c));
        // A common class is on every chain, so the first one's nearest common is the
        // nearest.
        if let Some(&c) = first.chain.iter().find(|c| in_all(c))
            && c != object
        {
            return (c, true);
        }
        let mut shared: Vec<u32> = first
            .all
            .iter()
            .copied()
            .filter(|&c| c != object && in_all(&c))
            .collect();
        shared.sort_unstable();
        // Each against each other: out of work, not known.
        let weighed = shared.len().saturating_mul(shared.len());
        if weighed >= self.work {
            self.work = 0;
            self.out_of_work = true;
            return (object, false);
        }
        self.work -= weighed;
        let above: Vec<Rc<Supertypes>> = shared.iter().map(|&d| self.supers_of(d)).collect();
        // (Out of work for those: what one of them extends may not be seen.)
        let known = known && self.work > 0;
        let nearest: Vec<u32> = shared
            .iter()
            .copied()
            .filter(|&c| {
                !shared
                    .iter()
                    .zip(&above)
                    .any(|(&d, a)| d != c && a.all.contains(&c))
            })
            .collect();
        match nearest[..] {
            // A supertype not known may hide a nearer common one.
            [one] => (one, known),
            _ => (object, known),
        }
    }
}

/// The descriptor of class `c` (Java name).
fn class_descriptor(c: &str) -> String {
    format!("L{};", c.replace('.', "/"))
}

/// What the method itself says about its values.
pub struct Method<'a> {
    /// Descriptors of the parameters as [`param_types`] gives them.
    pub params: &'a [String],
    /// Descriptor of the return type.
    pub ret: Option<&'a str>,
    pub tries: &'a [TryBlock],
}

/// Infers the reference type of each value `kinds` found to be a reference.
pub fn infer(
    cfg: &Cfg,
    ssa: &Ssa,
    kinds: &Kinds,
    lk: &dyn RefLookup,
    sup: &dyn Supers,
    m: &Method,
) -> Refs {
    infer_within(cfg, ssa, kinds, lk, sup, m, SUPER_WORK)
}

/// [`infer`], with `work` on supertypes at most (see [`SUPER_WORK`]).
fn infer_within(
    cfg: &Cfg,
    ssa: &Ssa,
    kinds: &Kinds,
    lk: &dyn RefLookup,
    sup: &dyn Supers,
    m: &Method,
    work: usize,
) -> Refs {
    let Method { params, ret, tries } = *m;
    let n = ssa.values.len();
    let mut t = Table::new(sup);
    t.work = work;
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
    // Instructions whose result follows from another value's type.
    let mut flowing: Vec<usize> = Vec::new();
    for (v, val) in ssa.values.iter().enumerate() {
        if let Def::Param = val.def {
            ty[v] = param_at.get(&val.reg).copied().unwrap_or(NONE);
        }
    }
    // The types each handler address catches (`None`: all), each list gone over once.
    let mut caught_at: HashMap<u32, Vec<Option<u32>>> = HashMap::new();
    let mut lists = HashSet::new();
    for tr in tries {
        if lists.insert(std::sync::Arc::as_ptr(&tr.handlers) as *const u8 as usize) {
            for h in tr.handlers.iter() {
                caught_at.entry(h.addr).or_default().push(h.type_);
            }
        }
    }
    for (i, insn) in cfg.insns.iter().enumerate() {
        let Some(&d) = defs(i).first() else { continue };
        let mut of = |x: Option<u32>| x.and_then(|x| t.dex_type(lk, x)).map_or(NONE, |r| r.0);
        let named = match insn.opcode {
            0x1a | 0x1b => t.intern("Ljava/lang/String;"),
            0x1c => t.intern("Ljava/lang/Class;"),
            0xfe => t.intern("Ljava/lang/invoke/MethodHandle;"),
            0xff => t.intern("Ljava/lang/invoke/MethodType;"),
            0x1f | 0x22 | 0x23 | 0x24 | 0x25 => of(Some(insn.index)),
            0x54 | 0x62 => of(lk.field_type(insn.index)),
            0x6e..=0x72 | 0x74..=0x78 => of(lk.method_ret(insn.index)),
            0xfa | 0xfb => of(lk.proto_ret(insn.index2)),
            0x0d => {
                // The types the handlers at this address catch; catch-all is Throwable.
                let mut caught = Vec::new();
                for &ty in caught_at.get(&insn.offset).map_or(&[][..], Vec::as_slice) {
                    caught.push(match ty {
                        Some(x) => t.dex_type(lk, x).map_or(NONE, |r| r.0),
                        None => t.intern("Ljava/lang/Throwable;"),
                    });
                }
                ty[d as usize] = t.join(&caught).0;
                continue;
            }
            0x07..=0x09 | 0x0c | 0x46 => {
                flowing.push(i);
                continue;
            }
            _ => continue,
        };
        ty[d as usize] = named;
    }
    let mut capped = settle(cfg, ssa, kinds, &mut t, &mut ty, &flowing, &[]);
    // A value typed from its reads flows on like any other: a phi or move it reaches is
    // made at least its type again (one left Object makes those Object too). Where that
    // leaves another value with no type (an element of an array now Object), its reads
    // type it in turn.
    let mut held = vec![NONE; n];
    let (mut from_reads_typed, mut read_conflicts, mut read_unknown) = (0, 0, 0);
    let mut read_capped = false;
    let code = Code {
        cfg,
        ssa,
        kinds,
        lk,
    };
    for round in 0..=MAX_READ_ROUNDS {
        let reads = from_reads(&code, &mut t, &mut ty, ret, true);
        read_capped |= reads.capped;
        if reads.typed == 0 {
            break;
        }
        from_reads_typed += reads.typed;
        read_conflicts += reads.unrelated;
        read_unknown += reads.unknown;
        // A value is typed from its reads once: held, it never has no type again.
        for (h, r) in held.iter_mut().zip(&reads.held) {
            if *r != NONE {
                *h = *r;
            }
        }
        capped |= settle(cfg, ssa, kinds, &mut t, &mut ty, &flowing, &held);
        // After the last round, whether reads would still type a value it left with no
        // type (asked without typing it).
        if round == MAX_READ_ROUNDS {
            read_capped |= from_reads(&code, &mut t, &mut ty, ret, false).typed > 0;
        }
    }
    let mut args: Vec<u32> = Vec::new();
    let mut joins = 0;
    let mut unknown_joins = 0;
    for p in &ssa.phis {
        args.clear();
        args.extend(
            p.args
                .iter()
                .filter(|&&a| !kinds.literal[a as usize])
                .map(|&a| ty[a as usize])
                .filter(|&x| x != NONE),
        );
        args.sort_unstable();
        args.dedup();
        if args.len() > 1 {
            joins += 1;
            let (j, known) = t.join(&args);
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
        capped: capped || t.out_of_work,
        read_capped,
        from_reads: from_reads_typed,
        read_conflicts,
        read_unknown,
    }
}

/// Moves, array reads and phis until nothing changes; whether the rounds ran out. A phi's
/// type rises as its arguments' do, but an element read falls back to no type once its
/// array's rises to `Object`, so the rounds are bounded. A value its reads typed (`held`)
/// falls back to that type, not to none.
fn settle(
    cfg: &Cfg,
    ssa: &Ssa,
    kinds: &Kinds,
    t: &mut Table,
    ty: &mut [u32],
    flowing: &[usize],
    held: &[u32],
) -> bool {
    let fallback = |v: u32, x: u32| fall_back(held, v, x);
    let defs = |i: usize| &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
    let uses = |i: usize| &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
    let mut args: Vec<u32> = Vec::new();
    for _ in 0..64 {
        let mut changed = false;
        for &i in flowing {
            let (Some(&d), Some(&u)) = (defs(i).first(), uses(i).first()) else {
                continue;
            };
            let next = if cfg.insns[i].opcode == 0x46 {
                // (Worked out once for each array type.)
                t.elem(ty[u as usize]).unwrap_or(NONE)
            } else {
                ty[u as usize]
            };
            let next = fallback(d, next);
            if next != ty[d as usize] {
                ty[d as usize] = next;
                changed = true;
            }
        }
        for p in &ssa.phis {
            args.clear();
            args.extend(
                p.args
                    .iter()
                    .filter(|&&a| !kinds.literal[a as usize])
                    .map(|&a| ty[a as usize]),
            );
            // A phi no typed value flows into (only nulls) keeps the type its reads gave.
            let j = fallback(p.value, t.join(&args).0);
            if j != ty[p.value as usize] {
                ty[p.value as usize] = j;
                changed = true;
            }
        }
        if !changed {
            return false;
        }
    }
    true
}

/// The type `v` takes when what defines it gives `x`: `x`, or where that is no type, what
/// its reads gave (`held`), if anything.
fn fall_back(held: &[u32], v: u32, x: u32) -> u32 {
    match x {
        NONE => held.get(v as usize).copied().unwrap_or(NONE),
        x => x,
    }
}

/// A method's code and what is known of it, as [`from_reads`] reads it.
#[derive(Clone, Copy)]
struct Code<'a> {
    cfg: &'a Cfg,
    ssa: &'a Ssa,
    kinds: &'a Kinds,
    lk: &'a dyn RefLookup,
}

/// What [`from_reads`] did.
struct FromReads {
    typed: u32,
    /// Values whose reads name types none of which is all the others.
    unrelated: u32,
    /// Values whose reads name no type known to be all the others, where an unknown class
    /// may hide one that is (apart from `unrelated`).
    unknown: u32,
    /// Per value, the type given here; `NONE` for the others.
    held: Vec<u32>,
    /// Whether a bound on the work cut it short (some value not typed as it could be).
    capped: bool,
}

/// Types the values nothing names a type for (only `null` flows in) by what reads them
/// (or with `apply` false, only counts what it would type: no value's type changes, though
/// names it meets are added to `t`);
/// returns how many were typed, and how many of those had reads naming no one type that
/// is all the others.
fn from_reads(
    code: &Code,
    t: &mut Table,
    ty: &mut [u32],
    ret: Option<&str>,
    apply: bool,
) -> FromReads {
    let Code {
        cfg,
        ssa,
        kinds,
        lk,
    } = *code;
    let untyped = |v: u32| {
        ty[v as usize] == NONE
            && !kinds.literal[v as usize]
            && kinds.kind.get(v as usize) == Some(&L)
    };
    if !(0..ty.len() as u32).any(untyped) {
        return FromReads {
            typed: 0,
            unrelated: 0,
            unknown: 0,
            held: Vec::new(),
            capped: false,
        };
    }
    let defs = |i: usize| &ssa.defs[ssa.def_at[i] as usize..ssa.def_at[i + 1] as usize];
    let uses = |i: usize| &ssa.uses[ssa.use_at[i] as usize..ssa.use_at[i + 1] as usize];
    // The types each untyped value's reads name, and the untyped values copying it.
    let mut named: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut copies: HashMap<u32, Vec<u32>> = HashMap::new();
    let ret = t.reference(ret.map(str::to_string));
    for (i, insn) in cfg.insns.iter().enumerate() {
        let us = uses(i);
        let mut name = |v: u32, x: u32| {
            if x != NONE && untyped(v) {
                named.entry(v).or_default().push(x);
            }
        };
        match insn.opcode {
            0x11 if ret != NONE => {
                if let Some(&v) = us.first()
                    && untyped(v)
                {
                    named.entry(v).or_default().push(ret);
                }
            }
            0x27 => {
                if let Some(&v) = us.first() {
                    name(v, t.intern("Ljava/lang/Throwable;"));
                }
            }
            0x4d => {
                if let (Some(&v), Some(&a)) = (us.first(), us.get(1)) {
                    name(v, t.elem(ty[a as usize]).unwrap_or(NONE));
                }
            }
            0x5b | 0x69 => {
                if let Some(&v) = us.first() {
                    let x = lk
                        .field_type(insn.index)
                        .and_then(|x| t.dex_type(lk, x))
                        .map_or(NONE, |r| r.0);
                    name(v, x);
                }
            }
            0x6e..=0x72 | 0x74..=0x78 => {
                // (No more parameters than registers passed.)
                let Some(mut args) = lk.method_args(insn.index, us.len()) else {
                    continue;
                };
                if matches!(insn.opcode, 0x71 | 0x77) {
                    args.remove(0);
                }
                // One slot per register, a wide parameter taking two; a type not read
                // leaves the call out (where the next slots are is not known).
                let mut slots: Vec<u32> = Vec::new();
                let mut read = true;
                for a in args {
                    let Some((x, wide)) = t.dex_type(lk, a) else {
                        read = false;
                        break;
                    };
                    slots.push(x);
                    if wide {
                        slots.push(NONE);
                    }
                }
                if !read {
                    continue;
                }
                for (&v, x) in us.iter().zip(slots) {
                    name(v, x);
                }
            }
            // A copy reads its source as what the copy is: a typed copy names its type,
            // an untyped one passes on what its own reads name.
            0x07..=0x09 => {
                if let (Some(&d), Some(&u)) = (defs(i).first(), us.first())
                    && untyped(u)
                {
                    if untyped(d) {
                        copies.entry(u).or_default().push(d);
                    } else if ty[d as usize] != NONE {
                        named.entry(u).or_default().push(ty[d as usize]);
                    }
                }
            }
            _ => {}
        }
    }
    for p in &ssa.phis {
        let phi = ty[p.value as usize];
        for &a in &p.args {
            if !untyped(a) {
                continue;
            }
            if untyped(p.value) {
                copies.entry(a).or_default().push(p.value);
            } else if phi != NONE {
                named.entry(a).or_default().push(phi);
            }
        }
    }
    // What a copy's reads name, its source's reads name too, through any chain of
    // copies: each value and type named passed on once to the copies' sources. Past
    // [`READS_WORK`] steps no value is typed from its reads.
    let mut sources: HashMap<u32, Vec<u32>> = HashMap::new();
    for (&src, dsts) in &copies {
        for &d in dsts {
            sources.entry(d).or_default().push(src);
        }
    }
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut work: Vec<(u32, u32)> = Vec::new();
    for (&v, n) in &named {
        for &x in n {
            if seen.insert((v, x)) {
                work.push((v, x));
            }
        }
    }
    let mut steps = 0usize;
    let mut capped = false;
    'passing: while let Some((v, x)) = work.pop() {
        for &s in sources.get(&v).map_or(&[][..], Vec::as_slice) {
            steps += 1;
            if steps > READS_WORK {
                named.clear();
                capped = true;
                break 'passing;
            }
            if seen.insert((s, x)) {
                named.entry(s).or_default().push(x);
                work.push((s, x));
            }
        }
    }
    let mut r = FromReads {
        typed: 0,
        unrelated: 0,
        unknown: 0,
        held: vec![NONE; ty.len()],
        capped,
    };
    let mut sorted: Vec<(u32, Vec<u32>)> = named.into_iter().collect();
    sorted.sort_unstable_by_key(|e| e.0);
    let mut tests_left = READ_TESTS;
    for (v, mut names) in sorted {
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            continue;
        }
        // The one named type that is all the others; whether one is not known not to be
        // (an unknown class left it open).
        r.typed += 1;
        if !apply {
            continue;
        }
        let mut pick = None;
        // Each named type against the others: so many at most, for a value and in all
        // (past them, Object, counted as left open).
        let pairs = names.len().saturating_mul(names.len());
        let within = names.len() <= READ_NAMES && pairs <= tests_left;
        r.capped |= !within;
        let mut open = !within;
        tests_left = tests_left.saturating_sub(pairs);
        for &c in names.iter().filter(|_| within) {
            let (mut fails, mut unsure) = (false, false);
            for &o in &names {
                match t.is_a(c, o) {
                    Some(true) => {}
                    Some(false) => {
                        fails = true;
                        break;
                    }
                    None => unsure = true,
                }
            }
            if !fails && !unsure {
                pick = Some(c);
                break;
            }
            open |= !fails;
        }
        ty[v as usize] = match pick {
            Some(c) => c,
            None => {
                if open {
                    r.unknown += 1;
                } else {
                    r.unrelated += 1;
                }
                t.intern(OBJECT)
            }
        };
        r.held[v as usize] = ty[v as usize];
    }
    r
}

#[cfg(test)]
mod tests {
    use super::{RefLookup, Supers, infer};
    use crate::{
        dex::{CodeItem, insn::Insns},
        ir::{cfg::Cfg, dom::Dom, ssa::Ssa},
        types::{self, Sig, kind::*},
    };
    use std::collections::HashMap;

    const TYPES: [&str; 6] = ["LA;", "LB;", "LD;", "[LA;", "[LB;", "LU;"];

    /// Classes A and B extend C and implement I; D extends Object and implements I; G
    /// extends D. E and F implement I and J; interface K extends both, and P and Q
    /// implement K. V extends X, which is unknown, and implements I; U is unknown.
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
                ("J".into(), p(&["java.lang.Object"])),
                ("E".into(), p(&["java.lang.Object", "I", "J"])),
                ("F".into(), p(&["java.lang.Object", "I", "J"])),
                ("java.lang.Cloneable".into(), p(&["java.lang.Object"])),
                ("G".into(), p(&["D"])),
                ("V".into(), p(&["X", "I"])),
                ("K".into(), p(&["java.lang.Object", "I", "J"])),
                ("P".into(), p(&["java.lang.Object", "K"])),
                ("Q".into(), p(&["java.lang.Object", "K"])),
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
        /// [`TYPES`], and from 100 `Z`, `D` and `I`.
        fn type_desc(&self, idx: u32) -> Option<String> {
            match idx {
                100..=102 => ["LZ;", "LD;", "LI;"].get(idx as usize - 100),
                _ => TYPES.get(idx as usize),
            }
            .map(|s| s.to_string())
        }
        fn field_type(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn proto_ret(&self, _: u32) -> Option<u32> {
            None
        }
        /// Static method 0 takes a D, method 1 an I (class Z).
        fn method_args(&self, idx: u32, most: usize) -> Option<Vec<u32>> {
            let p = [101, 102].get(idx as usize)?;
            Some(
                [100]
                    .into_iter()
                    .chain([*p].into_iter().take(most))
                    .collect(),
            )
        }
    }
    impl types::Lookup for World {
        fn field(&self, _: u32) -> Option<u8> {
            None
        }
        fn method(&self, _: u32, _: usize) -> Option<Sig> {
            Some(Sig {
                params: vec![L],
                ret: ALL,
            })
        }
        fn proto(&self, _: u32, _: usize) -> Option<Sig> {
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
        returned_as(units, registers, None)
    }

    /// [`returned`], of a method returning `ret`.
    fn returned_as(units: &[u16], registers: u16, ret: Option<&str>) -> (Option<String>, u32, u32) {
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
        let m = super::Method {
            params: &[],
            ret,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &k, &w, &w, &m);
        let last = cfg.insns.len() - 1;
        let v = ssa.uses[ssa.use_at[last] as usize];
        (r.get(v).map(str::to_string), r.joins, r.unknown_joins)
    }

    /// The type of the one phi of a method returning `ret`, and the count of values whose
    /// reads named no one type.
    fn phi_typed(units: &[u16], registers: u16, ret: Option<&str>) -> (Option<String>, u32) {
        let (t, n, _) = phi_typed_within(units, registers, ret, super::SUPER_WORK);
        (t, n)
    }

    /// [`phi_typed`] with `work` on supertypes at most, and whether the types were left
    /// short.
    fn phi_typed_within(
        units: &[u16],
        registers: u16,
        ret: Option<&str>,
        work: usize,
    ) -> (Option<String>, u32, bool) {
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
        let k = types::infer(&cfg, &ssa, &w, &[], if ret.is_some() { L } else { ALL });
        assert!(k.conflicts.is_empty() && k.unmodeled == 0);
        let m = super::Method {
            params: &[],
            ret,
            tries: &[],
        };
        let r = super::infer_within(&cfg, &ssa, &k, &w, &w, &m, work);
        let p = ssa.phis.first().expect("a phi");
        (
            r.get(p.value).map(str::to_string),
            r.read_conflicts,
            r.capped,
        )
    }

    /// The types of all phis of a method returning `ret`.
    fn phis_typed(units: &[u16], registers: u16, ret: Option<&str>) -> Vec<Option<String>> {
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
        let m = super::Method {
            params: &[],
            ret,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &k, &w, &w, &m);
        ssa.phis
            .iter()
            .map(|p| r.get(p.value).map(str::to_string))
            .collect()
    }

    #[test]
    fn long_copy_chains() {
        // const/4 v1, 0; if-eqz v1, L; const/4 v0, 0; goto M; L: const/4 v0, 0; M: `k`
        // moves back and forth between v0 and v1; invoke-static {v0}, m (a D);
        // return-void: the phi at M read as a D through every copy (the old rounds took
        // some 26 s and gave none).
        let k = 20_000;
        let mut units = vec![0x0112u16, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012];
        for i in 0..k {
            units.push(if i % 2 == 0 { 0x0107 } else { 0x1007 });
        }
        units.extend([
            0x1071,
            0x0000,
            if k % 2 == 0 { 0x0000 } else { 0x0001 },
            0x000e,
        ]);
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 2,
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
        let kinds = types::infer(&cfg, &ssa, &w, &[], L);
        let m = super::Method {
            params: &[],
            ret: None,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &kinds, &w, &w, &m);
        let p = ssa.phis.first().expect("a phi");
        assert_eq!(r.get(p.value), Some("LD;"));
    }

    /// Classes `W0` to `W{n-1}`, and `Wall` of them all; static method `k` takes `Wk`
    /// (`Wall` for `n`).
    struct Wide(u32);
    impl Supers for Wide {
        fn parents(&self, class: &str) -> Option<&[Box<str>]> {
            // (Leaked: a test's few names.)
            let all: Vec<Box<str>> = (0..self.0).map(|k| format!("W{k}").into()).collect();
            let object: Vec<Box<str>> = vec!["java.lang.Object".into()];
            match class {
                "Wall" => Some(Box::leak(all.into_boxed_slice())),
                c if c.starts_with('W') || c == "java.lang.Object" => {
                    Some(if c == "java.lang.Object" {
                        &[]
                    } else {
                        Box::leak(object.into_boxed_slice())
                    })
                }
                _ => None,
            }
        }
    }
    impl RefLookup for Wide {
        /// `Wk` for `k`, `Wall` for `n` and `Z` past it.
        fn type_desc(&self, idx: u32) -> Option<String> {
            Some(match idx {
                k if k < self.0 => format!("LW{k};"),
                k if k == self.0 => "LWall;".to_string(),
                _ => "LZ;".to_string(),
            })
        }
        fn field_type(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn proto_ret(&self, _: u32) -> Option<u32> {
            None
        }
        /// Static method `k` takes type `k` (class Z).
        fn method_args(&self, idx: u32, most: usize) -> Option<Vec<u32>> {
            Some(
                [self.0 + 1]
                    .into_iter()
                    .chain([idx].into_iter().take(most))
                    .collect(),
            )
        }
    }
    impl types::Lookup for Wide {
        fn field(&self, _: u32) -> Option<u8> {
            None
        }
        fn method(&self, _: u32, _: usize) -> Option<Sig> {
            Some(Sig {
                params: vec![L],
                ret: ALL,
            })
        }
        fn proto(&self, _: u32, _: usize) -> Option<Sig> {
            None
        }
        fn element(&self, _: u32) -> Option<u8> {
            None
        }
    }

    /// The type of the phi of `null`s passed, through `moves` copies back and forth
    /// between v0 and v1 (an even number), to `W0` .. `W{n-1}` and `Wall` (see
    /// [`Wide`]), whether typing from reads was cut short, and the values it left Object
    /// as of unrelated types.
    fn wide(n: u32, moves: usize) -> (Option<String>, bool, u32) {
        let mut units = vec![0x0112u16, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012];
        for i in 0..moves {
            units.push(if i % 2 == 0 { 0x0107 } else { 0x1007 });
        }
        for k in 0..=n {
            units.extend([0x1071, k as u16, 0x0000]);
        }
        units.push(0x000e);
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 2,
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
        let w = Wide(n);
        let kinds = types::infer(&cfg, &ssa, &w, &[], L);
        let m = super::Method {
            params: &[],
            ret: None,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &kinds, &w, &w, &m);
        let p = ssa.phis.first().expect("a phi");
        (
            r.get(p.value).map(str::to_string),
            r.read_capped,
            r.read_conflicts,
        )
    }

    #[test]
    fn many_read_types() {
        // The one of them all, of a few; of more than are tried against each other, Object.
        // (Of more, as left open: none of unrelated types.)
        assert_eq!(wide(3, 0), (Some("LWall;".to_string()), false, 0));
        assert_eq!(wide(80, 0), (Some(super::OBJECT.to_string()), true, 0));
    }

    /// Classes by name with their parents, and the times parents were asked for.
    struct Counted(HashMap<String, Vec<Box<str>>>, std::cell::Cell<usize>);
    impl Supers for Counted {
        fn parents(&self, class: &str) -> Option<&[Box<str>]> {
            self.1.set(self.1.get() + 1);
            self.0.get(class).map(Vec::as_slice)
        }
    }

    #[test]
    fn supertypes_bounded() {
        let names = |p: &str, n: usize| -> Vec<Box<str>> {
            (0..n).map(|k| format!("{p}{k}").into()).collect()
        };
        let object = || vec![Box::<str>::from("java.lang.Object")];
        let mut m: HashMap<String, Vec<Box<str>>> = HashMap::new();
        // A class of 60 000 interfaces: no more than so many followed, and not known.
        m.insert("Many".into(), names("I", 60_000));
        for k in 0..60_000 {
            m.insert(format!("I{k}"), object());
        }
        // One naming the same interface 60 000 times: past the parents looked at.
        m.insert("Again".into(), vec![Box::<str>::from("I0"); 60_000]);
        m.insert("java.lang.Object".into(), Vec::new());
        let w = Counted(m, std::cell::Cell::new(0));
        let (all, known) = super::ancestors(&w, "Many", &mut usize::MAX.clone());
        assert!(!known && all.len() <= super::MAX_SUPERS);
        let (all, known) = super::ancestors(&w, "Again", &mut usize::MAX.clone());
        assert!(!known && all.len() <= 3);
        // Work by the length of the names gone over: 10 parents of 64 Ki bytes each are
        // more than 16 Ki; of 1 byte, not.
        let long = |b: usize| -> Vec<Box<str>> {
            (0..10)
                .map(|k| format!("{k}{}", "x".repeat(b)).into())
                .collect()
        };
        for (b, fits) in [(1 << 16, false), (1, true)] {
            let ps = long(b);
            let mut m: HashMap<String, Vec<Box<str>>> =
                ps.iter().map(|p| (p.to_string(), object())).collect();
            m.insert("Long".into(), ps);
            m.insert("java.lang.Object".into(), Vec::new());
            let lw = Counted(m, std::cell::Cell::new(0));
            let mut work = 1 << 14;
            let (_, known) = super::ancestors(&lw, "Long", &mut work);
            assert_eq!(known, fits, "{b}");
        }
        // A parent's name no proper descriptor (`a.b`): asked of by its descriptor
        // (`La.b;`), it is a supertype still.
        let odd = Counted(
            [
                (
                    "Sub".to_string(),
                    vec![Box::<str>::from("java.lang.Object"), "a.b".into()],
                ),
                ("a.b".to_string(), object()),
                ("java.lang.Object".to_string(), Vec::new()),
            ]
            .into_iter()
            .collect(),
            std::cell::Cell::new(0),
        );
        let mut t = super::Table::new(&odd);
        let (a, b) = (t.intern("LSub;"), t.intern("La.b;"));
        assert_eq!(t.is_a(a, b), Some(true));
        // A class of 200 interfaces, each of `K` and Object: known, all of them, each
        // once.
        let mut shared = object();
        shared.push("K".into());
        let few = Counted(
            [("Few".to_string(), names("I", 200))]
                .into_iter()
                .chain((0..200).map(|k| (format!("I{k}"), shared.clone())))
                .chain([
                    ("K".to_string(), object()),
                    ("java.lang.Object".to_string(), Vec::new()),
                ])
                .collect(),
            std::cell::Cell::new(0),
        );
        let (all, known) = super::ancestors(&few, "Few", &mut usize::MAX.clone());
        assert!(known && all.len() == 203);
        // Asked of again and again: worked out once.
        let mut t = super::Table::new(&few);
        let (a, b) = (t.intern("LFew;"), t.intern("LI7;"));
        let c = t.intern("LI300;");
        for _ in 0..1000 {
            assert_eq!(t.is_a(a, b), Some(true));
            assert_eq!(t.is_a(a, c), Some(false));
        }
        assert!(few.1.get() < 1000);
        // Out of work on supertypes: those not worked out yet are not known.
        let mut t = super::Table::new(&few);
        t.work = 100;
        let (a, b) = (t.intern("LFew;"), t.intern("LI7;"));
        let c = t.intern("LI300;");
        assert_eq!(t.is_a(a, c), None);
        assert!(t.out_of_work);
        // (What was seen still is: a partial set says what it holds.)
        assert_eq!(t.is_a(a, b), Some(true));
        // A join weighing 100 common interfaces against each other: none nearest, Object
        // (known); out of work for that, Object not known.
        // (Object the superclass: first.)
        let mut js = object();
        js.extend(names("J", 100));
        let two = Counted(
            [("A".to_string(), js.clone()), ("B".to_string(), js)]
                .into_iter()
                .chain((0..100).map(|k| (format!("J{k}"), object())))
                .chain([("java.lang.Object".to_string(), Vec::new())])
                .collect(),
            std::cell::Cell::new(0),
        );
        let join = |work: usize| {
            let mut t = super::Table::new(&two);
            t.work = work;
            let (a, b) = (t.intern("LA;"), t.intern("LB;"));
            let (j, known) = t.join(&[a, b]);
            (t.names[j as usize].to_string(), known, t.out_of_work)
        };
        let obj = super::OBJECT.to_string();
        assert_eq!(join(1 << 20), (obj.clone(), true, false));
        assert_eq!(join(5000), (obj.clone(), false, true));
        // ... out of work past weighing them, working out what they extend: not known.
        let mut t = super::Table::new(&two);
        let (a, b) = (t.intern("LA;"), t.intern("LB;"));
        t.supers_of(a);
        t.supers_of(b);
        t.work = 100 * 100 + 5;
        let (j, known) = t.join(&[a, b]);
        assert_eq!((t.names[j as usize].to_string(), known), (obj, false));
        // Interfaces `J{i}` each extending those before it, classes `A0` .. `A199` of
        // them all, joined two by two: the supertypes of each type worked out once.
        let mut m: HashMap<String, Vec<Box<str>>> = HashMap::new();
        for i in 0..250 {
            let mut ps = object();
            ps.extend(names("J", i));
            m.insert(format!("J{i}"), ps);
        }
        let mut js = object();
        js.extend(names("J", 250));
        for k in 0..200 {
            m.insert(format!("A{k}"), js.clone());
        }
        m.insert("java.lang.Object".into(), Vec::new());
        let chained = Counted(m, std::cell::Cell::new(0));
        let mut t = super::Table::new(&chained);
        let ids: Vec<u32> = (0..20).map(|k| t.intern(&format!("LA{k};"))).collect();
        t.join(ids.get(..2).unwrap_or_default());
        let first = chained.1.get();
        for (i, &a) in ids.iter().enumerate() {
            for &b in ids.get(i + 1..).unwrap_or_default() {
                t.join(&[a, b]);
            }
        }
        // (Each class's own, the interfaces' already worked out.)
        assert!(
            chained.1.get() - first < 20 * 300,
            "{first} {}",
            chained.1.get()
        );
    }

    /// Field 0 of type 0 (`A`) and static method 0 taking it (class 1, `Z`); the times a
    /// type's name was read.
    struct Named(std::cell::Cell<usize>);
    impl RefLookup for Named {
        fn type_desc(&self, idx: u32) -> Option<String> {
            self.0.set(self.0.get() + 1);
            ["LA;", "LZ;"].get(idx as usize).map(|d| d.to_string())
        }
        fn field_type(&self, _: u32) -> Option<u32> {
            Some(0)
        }
        fn method_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn proto_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_args(&self, _: u32, most: usize) -> Option<Vec<u32>> {
            Some([1].into_iter().chain([0].into_iter().take(most)).collect())
        }
    }
    impl types::Lookup for Named {
        fn field(&self, _: u32) -> Option<u8> {
            Some(b'L')
        }
        fn method(&self, _: u32, _: usize) -> Option<Sig> {
            Some(Sig {
                params: vec![L],
                ret: ALL,
            })
        }
        fn proto(&self, _: u32, _: usize) -> Option<Sig> {
            None
        }
        fn element(&self, _: u32) -> Option<u8> {
            None
        }
    }

    /// Static method 0 taking a long and an `A` (types 2 and 0; class 1, `Z`).
    struct AfterWide;
    impl RefLookup for AfterWide {
        fn type_desc(&self, idx: u32) -> Option<String> {
            ["LA;", "LZ;", "J"].get(idx as usize).map(|d| d.to_string())
        }
        fn field_type(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn proto_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_args(&self, _: u32, most: usize) -> Option<Vec<u32>> {
            Some(
                [1].into_iter()
                    .chain([2, 0].into_iter().take(most))
                    .collect(),
            )
        }
    }
    impl types::Lookup for AfterWide {
        fn field(&self, _: u32) -> Option<u8> {
            None
        }
        fn method(&self, _: u32, _: usize) -> Option<Sig> {
            Some(Sig {
                params: vec![J, L],
                ret: ALL,
            })
        }
        fn proto(&self, _: u32, _: usize) -> Option<Sig> {
            None
        }
        fn element(&self, _: u32) -> Option<u8> {
            None
        }
    }

    #[test]
    fn read_after_a_wide_parameter() {
        // const/4 v1, 0; if-eqz v1, L; const/4 v0, 0; goto M; L: const/4 v0, 0;
        // M: const-wide/16 v2, 0; invoke-static {v2, v3, v0}, m; return-void: the phi at M
        // passed after a long (two registers) as an A.
        let units = [
            0x0112u16, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012, 0x0216, 0x0000, 0x3071, 0x0000,
            0x0032, 0x000e,
        ];
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 4,
            ins: 0,
            outs: 3,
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
        let kinds = types::infer(&cfg, &ssa, &AfterWide, &[], L);
        let m = super::Method {
            params: &[],
            ret: None,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &kinds, &AfterWide, &World::new(), &m);
        let p = ssa.phis.first().expect("a phi");
        assert_eq!(r.get(p.value), Some("LA;"));
    }

    /// Static method 0 taking an `A` and a type not read (2) (class 1, `Z`).
    struct Unread;
    impl RefLookup for Unread {
        fn type_desc(&self, idx: u32) -> Option<String> {
            ["LA;", "LZ;"].get(idx as usize).map(|d| d.to_string())
        }
        fn field_type(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn proto_ret(&self, _: u32) -> Option<u32> {
            None
        }
        fn method_args(&self, _: u32, most: usize) -> Option<Vec<u32>> {
            Some(
                [1].into_iter()
                    .chain([0, 2].into_iter().take(most))
                    .collect(),
            )
        }
    }
    impl types::Lookup for Unread {
        fn field(&self, _: u32) -> Option<u8> {
            None
        }
        fn method(&self, _: u32, _: usize) -> Option<Sig> {
            Some(Sig {
                params: vec![L, L],
                ret: ALL,
            })
        }
        fn proto(&self, _: u32, _: usize) -> Option<Sig> {
            None
        }
        fn element(&self, _: u32) -> Option<u8> {
            None
        }
    }

    #[test]
    fn call_left_out_after_a_type_not_read() {
        // As in `read_after_a_wide_parameter`, the phi passed as an `A` to a method with
        // a parameter whose type is not read: the call is left out (where the slots after
        // that one are is not known), and the phi not named.
        let units = [
            0x0112u16, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012, 0x0212, 0x2071, 0x0000, 0x0020,
            0x000e,
        ];
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 3,
            ins: 0,
            outs: 2,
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
        let kinds = types::infer(&cfg, &ssa, &Unread, &[], L);
        let m = super::Method {
            params: &[],
            ret: None,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &kinds, &Unread, &World::new(), &m);
        let p = ssa.phis.first().expect("a phi");
        assert_eq!(r.get(p.value), None);
    }

    #[test]
    fn type_names_read_once() {
        // 1000 times `sget-object v0, f; invoke-static {v0}, m`; return-void: each type's
        // name read once.
        let mut units = Vec::new();
        for _ in 0..1000 {
            units.extend([0x0062u16, 0x0000, 0x1071, 0x0000, 0x0000]);
        }
        units.push(0x000e);
        let bytes: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        let code = CodeItem {
            registers: 1,
            ins: 0,
            outs: 1,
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
        let w = Named(std::cell::Cell::new(0));
        let kinds = types::infer(&cfg, &ssa, &w, &[], L);
        let m = super::Method {
            params: &[],
            ret: None,
            tries: &[],
        };
        let r = infer(&cfg, &ssa, &kinds, &w, &World::new(), &m);
        let typed = (0..ssa.values.len() as u32)
            .filter(|&v| r.get(v) == Some("LA;"))
            .count();
        assert_eq!(typed, 1000);
        assert!(w.0.get() <= 2, "{}", w.0.get());
    }

    #[test]
    fn read_types_passed_along_bounded() {
        // 61 types read through 2 copies are passed back to the phi; through 300 000,
        // past `READS_WORK` steps, none are (with no limit, `Wall` some 6 times slower).
        assert_eq!(wide(60, 2), (Some("LWall;".to_string()), false, 0));
        let (ty, capped, _) = wide(60, 300_000);
        assert_eq!((ty, capped), (None, true));
    }

    #[test]
    fn null_takes_the_type_its_reads_name() {
        // const/4 v1, 0; if-eqz v1, L; const/4 v0, 0; goto M; L: const/4 v0, 0;
        // M: invoke-static {v0}, m; return-void: m takes a D.
        let call = |m: u16, last: u16| {
            [
                0x0112, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012, 0x1071, m, 0x0000, last,
            ]
        };
        assert_eq!(
            phi_typed(&call(0, 0x000e), 2, None),
            (Some("LD;".into()), 0)
        );
        // ... and return-object v0 from a method returning A: D is no A; Object.
        assert_eq!(
            phi_typed(&call(0, 0x0011), 2, Some("LA;")),
            (Some("Ljava/lang/Object;".into()), 1)
        );
        // ... passed as an I and returned as an A: A is an I.
        assert_eq!(
            phi_typed(&call(1, 0x0011), 2, Some("LA;")),
            (Some("LA;".into()), 0)
        );
        // ... with no work on supertypes to tell: Object, and the types left short.
        assert_eq!(
            phi_typed_within(&call(1, 0x0011), 2, Some("LA;"), 0),
            (Some("Ljava/lang/Object;".into()), 0, true)
        );
        assert!(!phi_typed_within(&call(1, 0x0011), 2, Some("LA;"), 1 << 10).2);
        // const/4 v1, 0; if-eqz v1, L; const/4 v0, 0; goto M; L: const/4 v0, 0;
        // M: if-eqz v1, N; new-instance v0, A; N: return-object v0: the phi of nulls at M
        // flows into the phi at N, which new-instance makes an A.
        let into = [
            0x0112, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012, 0x0138, 0x0004, 0x0022, 0x0000, 0x0011,
        ];
        let a = Some("LA;".to_string());
        assert_eq!(phis_typed(&into, 2, None), vec![a.clone(), a]);
        // const/4 v1, 0; if-eqz v1, L; const/4 v0, 0; goto M; L: const/4 v0, 0;
        // M: invoke-static {v0}, m (a D); if-eqz v1, N; const/4 v0, 0;
        // N: return-object v0 (an A): the phi at M is read as a D and, through the phi at
        // N, as an A: Object. The phi at N, read only as an A, is then no narrower.
        let both = [
            0x0112, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012, 0x1071, 0x0000, 0x0000, 0x0138, 0x0003,
            0x0012, 0x0011,
        ];
        let o = Some("Ljava/lang/Object;".to_string());
        assert_eq!(phis_typed(&both, 2, Some("LA;")), vec![o.clone(), o]);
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

    /// Joins `types` in every order; all must give the same type.
    fn join(types: &[&str]) -> (String, bool) {
        let w = World::new();
        let mut seen = None;
        let mut order: Vec<usize> = (0..types.len()).collect();
        // Every permutation, by Heap's algorithm.
        let mut c = vec![0; types.len()];
        let mut i = 0;
        let mut each = |order: &[usize]| {
            let mut t = super::Table::new(&w);
            let ids: Vec<u32> = order.iter().map(|&k| t.intern(types[k])).collect();
            let (j, known) = t.join(&ids);
            let r = (t.names[j as usize].to_string(), known);
            assert!(seen.as_ref().is_none_or(|s| *s == r), "{order:?}: {r:?}");
            seen = Some(r);
        };
        each(&order);
        while i < types.len() {
            if c[i] < i {
                order.swap(if i % 2 == 0 { 0 } else { c[i] }, i);
                each(&order);
                c[i] += 1;
                i = 0;
            } else {
                c[i] = 0;
                i += 1;
            }
        }
        seen.expect("a join")
    }

    #[test]
    fn joins_do_not_depend_on_order() {
        let ok = |s: &str| (s.to_string(), true);
        // A, B and D: no common class but Object; I is common.
        assert_eq!(join(&["LA;", "LB;", "LD;"]), ok("LI;"));
        // E and F both implement I and J, neither extending the other: Object.
        assert_eq!(join(&["LE;", "LF;"]), ok("Ljava/lang/Object;"));
        // E, F and A: only I in common.
        assert_eq!(join(&["LE;", "LF;", "LA;"]), ok("LI;"));
        // I and A: A is an I.
        assert_eq!(join(&["LI;", "LA;", "LB;"]), ok("LI;"));
        // An unknown class with Object is Object, known; with A, Object, unknown.
        assert_eq!(
            join(&["LU;", "Ljava/lang/Object;"]),
            ok("Ljava/lang/Object;")
        );
        assert_eq!(
            join(&["LU;", "LA;"]),
            ("Ljava/lang/Object;".to_string(), false)
        );
        // Arrays: of references by element; of primitives with each other, Object; with
        // Cloneable, Cloneable.
        assert_eq!(join(&["[LA;", "[LB;", "[LD;"]), ok("[LI;"));
        assert_eq!(join(&["[I", "[J"]), ok("Ljava/lang/Object;"));
        assert_eq!(
            join(&["[I", "Ljava/lang/Cloneable;"]),
            ok("Ljava/lang/Cloneable;")
        );
        assert_eq!(join(&["[I", "[[I"]), ok("Ljava/lang/Object;"));
        assert_eq!(join(&["[LA;", "LA;"]), ok("Ljava/lang/Object;"));
        assert_eq!(join(&["[[I", "[LA;"]), ok("[Ljava/lang/Object;"));
        // G extends D, so is an I through its superclass.
        assert_eq!(join(&["LG;", "LA;"]), ok("LI;"));
        // P and Q implement K, which extends I and J: K is nearest.
        assert_eq!(join(&["LP;", "LQ;"]), ok("LK;"));
        // V extends X, unknown, and implements I: with A, I is the one interface found,
        // but X may hide a nearer common type.
        assert_eq!(join(&["LV;", "LA;"]), ("LI;".to_string(), false));
    }

    #[test]
    fn falling_back() {
        use super::{NONE, fall_back};
        // The first flow holds nothing: a phi or element read falls back to no type.
        assert_eq!(fall_back(&[], 0, NONE), NONE);
        assert_eq!(fall_back(&[], 0, 3), 3);
        // Later, a value its reads typed falls back to that type, others to none.
        let held = [7, NONE];
        assert_eq!(fall_back(&held, 0, NONE), 7);
        assert_eq!(fall_back(&held, 1, NONE), NONE);
        assert_eq!(fall_back(&held, 0, 3), 3);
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
        // const/4 v0, 0; const/4 v1, 0; aget-object v2, v0, v1; return-object v2 from a
        // method returning A: an element of null names nothing, its return an A, which
        // the flow after typing from reads keeps.
        let elem = [0x0012, 0x0112, 0x0246, 0x0100, 0x0211];
        assert_eq!(returned_as(&elem, 3, Some("LA;")).0.as_deref(), Some("LA;"));
        // const/4 v1, 0; if-eqz v1, L; const/4 v0, 0; goto M; L: const/4 v0, 0;
        // M: invoke-static {v0}, m (a D); if-eqz v1, N; new-array v0, v1, A[];
        // N: aget-object v2, v0, v1; return-object v2 from a method returning A: the phi
        // of nulls at M is read as a D and as the A[] it flows into, so Object; the phi
        // at N then is Object, its element no type, and its reads type it an A again.
        // A phi given a type in the first flow loses it when it no longer has one: const/4
        // v1, 0; if-eqz v1, L; new-instance v2, D; goto M; L: new-array v2, v1, A[];
        // M: if-eqz v1, N; new-array v3, v1, A[]; goto O; N: move-object v3, v2;
        // O: aget-object v4, v3, v1; if-eqz v1, P; const/4 v4, 0; P: return-object v4
        // from a method returning B. The phi at M is Object (a D or an A[]); the phi at O
        // is an A[] in the first round and Object once the move brings that in; so its
        // element is an A, then no type, and so is the phi at P, which its read types B.
        let lost = [
            0x0112, 0x0138, 0x0005, 0x0222, 0x0002, 0x0328, 0x1223, 0x0003, 0x0138, 0x0005, 0x1323,
            0x0003, 0x0228, 0x2307, 0x0446, 0x0103, 0x0138, 0x0003, 0x0412, 0x0411,
        ];
        assert_eq!(returned_as(&lost, 5, Some("LB;")).0.as_deref(), Some("LB;"));
        let again = [
            0x0112, 0x0138, 0x0004, 0x0012, 0x0228, 0x0012, 0x1071, 0x0000, 0x0000, 0x0138, 0x0004,
            0x1023, 0x0003, 0x0246, 0x0100, 0x0211,
        ];
        assert_eq!(
            returned_as(&again, 3, Some("LA;")).0.as_deref(),
            Some("LA;")
        );
    }
}
