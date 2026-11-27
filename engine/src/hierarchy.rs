//! Class hierarchy over app classes plus the platform classpath, used for override detection.

use std::collections::{HashMap, HashSet, VecDeque};

use rayon::prelude::*;

use crate::{
    clsp::Classpath,
    codegen::flags as F,
    dex::{DexFile, NO_INDEX},
};

/// One app method: 128-bit hash of its key `name(params)`, access flags and return kind.
/// 128 bits make a false match practically impossible (about 2^-100 for this many keys).
#[derive(Clone)]
struct AppMethod {
    key: u128,
    /// The key itself.
    text: Box<str>,
    /// Hash of its name and its number of parameters.
    shape: (u128, usize),
    flags: u32,
    ret: RetKind,
    /// The kinds of return type (bit `RetKind` for each) of the instance methods (not
    /// private) of the key the class declares: a shrinker may overload by return type
    /// alone, and only the first method of a key is kept.
    instance_rets: u16,
    /// Raw names of the classes `dalvik.annotation.Throws` lists.
    throws: Box<[Box<str>]>,
}

/// Return type as far as overriding cares: reference types are all alike (covariant
/// returns), primitives must match exactly.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RetKind(u8);

impl RetKind {
    /// Its bit in a set of kinds.
    fn bit(self) -> u16 {
        1u16.checked_shl(u32::from(self.0)).unwrap_or(0)
    }

    fn of(ty: &str) -> Self {
        const PRIMS: [&str; 9] = [
            "boolean", "byte", "short", "char", "int", "long", "float", "double", "void",
        ];
        RetKind(
            PRIMS
                .iter()
                .position(|p| *p == ty)
                .map_or(0, |i| i as u8 + 1),
        )
    }
}

/// One constructor: the hash of its key, the constructor it calls on `this` (its class
/// and key hash) when it calls one only once, and whether nothing else it does lets
/// `this` be seen (it only reads and writes fields of it).
struct AppCtor {
    key: u128,
    call: Option<(Box<str>, u128)>,
    quiet: bool,
    /// Every field of `this` it writes before that call is one its own class declares.
    own_sets: bool,
    /// Quiet, and besides it only moves registers, loads numbers and strings and returns:
    /// it reads and changes nothing outside `this`, and throws nothing.
    pure: bool,
}

struct AppClass {
    parents: Box<[Box<str>]>,
    /// Access flags as Java declares them (a member class's from its `InnerClass`
    /// annotation) and whether it is a member class.
    access: (u32, bool),
    /// Sorted by key.
    ctors: Box<[AppCtor]>,
    /// Sorted by key.
    methods: Box<[AppMethod]>,
    /// Sorted 128-bit hashes of the method names.
    method_names: Box<[u128]>,
}

impl AppClass {
    fn method(&self, key: u128) -> Option<&AppMethod> {
        self.methods
            .binary_search_by(|m| m.key.cmp(&key))
            .ok()
            .map(|i| &self.methods[i])
    }
}

/// Whether an instruction writes a register pair starting at its first register.
fn writes_wide(op: u8) -> bool {
    matches!(
        op,
        0x04..=0x06
            | 0x0b
            | 0x16..=0x19
            | 0x45
            | 0x53
            | 0x61
            | 0x7d
            | 0x7e
            | 0x80
            | 0x81
            | 0x83
            | 0x86
            | 0x88
            | 0x89
            | 0x8b
            | 0x9b..=0xa5
            | 0xab..=0xaf
            | 0xbb..=0xc5
            | 0xcb..=0xcf
    )
}

/// Constructor of class `class` (superclass `sup`) with code at `code_off`: the
/// constructor it calls on `this`, whether it is quiet and whether it writes only its
/// class's own fields before the call (see [`AppCtor`]). The call
/// is None unless there is exactly one.
fn ctor_calls(
    dex: &DexFile,
    types: &[Box<str>],
    class: &str,
    sup: Option<&str>,
    own_fields: &[u32],
    code_off: u32,
) -> (Option<(Box<str>, u128)>, bool, bool, bool) {
    use crate::dex::insn::Item;
    let none = (None, false, false, false);
    let Ok(code) = dex.code_item(code_off) else {
        return none;
    };
    let Some(this) = u32::from(code.registers).checked_sub(u32::from(code.ins)) else {
        return none;
    };
    let ty = |i: u32| types.get(i as usize).map(|s| &**s).unwrap_or("?");
    let mut call = None;
    let mut calls = 0usize;
    let mut quiet = true;
    let mut own_sets = true;
    let mut pure = true;
    for item in code.insns.iter() {
        let i = match item {
            Ok(Item::Insn(i)) => i,
            Ok(Item::Payload(..)) => continue,
            Err(_) => return none,
        };
        // Optimized forms: not judged.
        if (0xe3..=0xf9).contains(&i.opcode) {
            return none;
        }
        let regs = i.regs();
        let first = regs.first().copied();
        let in_range = i
            .range
            .is_some_and(|(r, n)| r <= this && this < r + u32::from(n));
        let mentions = regs.contains(&this) || in_range;
        // A pair over `this`, written or (a wide field write) read.
        if (writes_wide(i.opcode) || i.opcode == 0x5a) && first.is_some_and(|r| r + 1 == this) {
            quiet = false;
        }
        if !mentions {
            // nop, register moves, return-void, number and string constants.
            if !matches!(i.opcode, 0x00..=0x09 | 0x0e | 0x12..=0x1b) {
                pure = false;
            }
            continue;
        }
        let init = |idx: u32| {
            let m = dex.method(idx).ok()?;
            let owner = ty(m.class);
            let (key, _) = method_key(dex, types, idx)?;
            (key.starts_with("<init>(") && (owner == class || Some(owner) == sup))
                .then(|| (Box::<str>::from(owner), hash128(&key)))
        };
        match i.opcode {
            // A field of it read or written; one written before the call, its class's own.
            0x52..=0x5f if regs.get(1) == Some(&this) && first != Some(this) => {
                // Declared by the class: a reference names the class written to, which
                // may be one a superclass declares the field of.
                let own = own_fields.contains(&i.index);
                if i.opcode >= 0x59 && calls == 0 && !own {
                    own_sets = false;
                }
            }
            // A constructor of its class or superclass called on it.
            0x70 if first == Some(this) && !regs.get(1..).is_some_and(|r| r.contains(&this)) => {
                match init(i.index) {
                    Some(c) => {
                        call = Some(c);
                        calls += 1;
                    }
                    None => quiet = false,
                }
            }
            0x76 if i.range.is_some_and(|(r, _)| r == this) => match init(i.index) {
                Some(c) => {
                    call = Some(c);
                    calls += 1;
                }
                None => quiet = false,
            },
            _ => quiet = false,
        }
    }
    (call.filter(|_| calls == 1), quiet, own_sets, pure && quiet)
}

/// Raw names of the classes the `dalvik.annotation.Throws` among `anns` lists (a type
/// variable as its erasure, as Java counts it called on a raw type).
fn declared_throws(anns: &[crate::dex::Annotation], types: &[Box<str>]) -> Box<[Box<str>]> {
    use crate::dex::value::EncodedValue;
    anns.iter()
        .filter(|a| types.get(a.type_ as usize).map(|s| &**s) == Some("dalvik.annotation.Throws"))
        .flat_map(|a| a.elements.iter())
        .flat_map(|(_, v)| match v {
            EncodedValue::Array(parts) => parts.as_slice(),
            _ => &[],
        })
        .filter_map(|p| match p {
            EncodedValue::Type(i) => types.get(*i as usize).cloned(),
            _ => None,
        })
        .collect()
}

/// Deterministic 128-bit hash: two SipHash-1-3 runs with different prefixes.
fn hash128(s: &str) -> u128 {
    use std::hash::{DefaultHasher, Hasher};
    let half = |salt: u8| {
        let mut h = DefaultHasher::new();
        h.write_u8(salt);
        h.write(s.as_bytes());
        h.finish()
    };
    ((half(1) as u128) << 64) | half(2) as u128
}

pub struct Hierarchy {
    app: HashMap<Box<str>, AppClass>,
    /// App classes declaring `finalize()`.
    finalizers: Box<[Box<str>]>,
    clsp: std::sync::Arc<Classpath>,
    /// [`Ups`] of each class asked for, each walked once while they fit.
    ups: std::sync::RwLock<UpsCache>,
}

/// Most classes [`Hierarchy::ups_among`] looks for along a list, not through a set.
const AMONG_ALONG: usize = 4;

/// Most bytes the cached [`Ups`] hold (see [`Ups::bytes`]): past it, a class's is
/// walked each time it is asked for, its work still bounded.
const UPS_CACHED: usize = 1 << 26;

/// The [`Ups`] cached, by class, and the bytes they hold.
#[derive(Debug)]
struct UpsCache {
    by_class: HashMap<Box<str>, std::sync::Arc<Ups>>,
    bytes: usize,
    /// Most bytes they may hold.
    cap: usize,
}

impl Default for UpsCache {
    fn default() -> Self {
        UpsCache {
            by_class: HashMap::new(),
            bytes: 0,
            cap: UPS_CACHED,
        }
    }
}

impl Ups {
    /// Bytes this holds cached for `class`: its names and their boxes, itself behind its
    /// `Arc` (with the counts), and the map's entry.
    fn bytes(&self, class: &str) -> usize {
        let boxes = std::mem::size_of::<Box<str>>().saturating_mul(self.names.len());
        let entry = std::mem::size_of::<(Box<str>, std::sync::Arc<Ups>)>()
            + std::mem::size_of::<Ups>()
            + 2 * std::mem::size_of::<usize>();
        self.names.iter().fold(
            class.len().saturating_add(boxes).saturating_add(entry),
            |n, c| n.saturating_add(c.len()),
        )
    }
}

/// A class and its supertypes, as far as a walk over them goes.
#[derive(Debug, Default)]
struct Ups {
    /// The class first, then its supertypes breadth first, each once.
    names: Box<[Box<str>]>,
    /// Every supertype is among `names`.
    whole: bool,
    /// One of `names` other than `java.lang.Object` is a class neither the app nor the
    /// platform knows (its supertypes not known).
    unknown: bool,
}

/// The access flags an `InnerClass` annotation among `anns` gives a member class.
fn inner_flags(dex: &DexFile, types: &[Box<str>], anns: &[crate::dex::Annotation]) -> Option<u32> {
    use crate::dex::value::EncodedValue;
    let a = anns.iter().find(|a| {
        a.visibility == crate::dex::VISIBILITY_SYSTEM
            && types.get(a.type_ as usize).map(|t| &**t) == Some("dalvik.annotation.InnerClass")
    })?;
    a.elements.iter().find_map(|(n, v)| match v {
        EncodedValue::Int(f) if matches!(dex.string(*n).as_deref(), Ok("accessFlags")) => {
            Some(*f as u32)
        }
        _ => None,
    })
}

/// Hash of the name of method key `name(params)` and its number of parameters.
fn key_shape(key: &str) -> (u128, usize) {
    let (name, rest) = key.split_once('(').unwrap_or((key, ")"));
    let params = rest.strip_suffix(')').unwrap_or(rest);
    let arity = if params.is_empty() {
        0
    } else {
        params.matches(',').count() + 1
    };
    (hash128(name), arity)
}

/// Most supertypes a class's [`Ups`] lists besides itself.
const WALK_UP: usize = 256;

/// Most bytes of names (each one's length and 1) the walk making a class's [`Ups`]
/// queues: the supertypes past it are not queued.
const WALK_BYTES: usize = 1 << 16;

/// Class `name` (raw) and the classes enclosing it by name: each part before a `$`, the
/// nearest first.
fn enclosing(name: &str) -> impl Iterator<Item = &str> {
    std::iter::once(name).chain(
        name.char_indices()
            .rev()
            .filter(|&(i, c)| c == '$' && i > 0)
            .filter_map(move |(i, _)| name.get(..i)),
    )
}

/// Whether `t` is a primitive type's name.
pub fn is_primitive(t: &str) -> bool {
    matches!(
        t,
        "boolean" | "byte" | "short" | "char" | "int" | "long" | "float" | "double"
    )
}

fn package_of(name: &str) -> &str {
    name.rfind('.').and_then(|i| name.get(..i)).unwrap_or("")
}

/// Method key `name(param,types)` in Java names.
pub fn method_key(
    dex: &DexFile,
    types: &[Box<str>],
    method_idx: u32,
) -> Option<(String, Box<str>)> {
    method_key_within(dex, types, method_idx, usize::MAX).flatten()
}

/// [`method_key`], its bytes taken from `lookups` (one longer than all that is left is
/// refused, and not built): None once that refuses, or when it is not read.
pub(crate) fn method_key_looked(
    dex: &DexFile,
    types: &[Box<str>],
    method_idx: u32,
    lookups: &crate::input::Lookups,
) -> Option<String> {
    let left = usize::try_from(lookups.left()).unwrap_or(usize::MAX);
    match method_key_within(dex, types, method_idx, left)? {
        Some((key, _)) => lookups.spend(key.len() as u64).then_some(key),
        None => {
            lookups.refuse();
            None
        }
    }
}

/// [`method_key`], when the key is no longer than `most` bytes (`Some(None)` when longer,
/// its parameters read only as far as that; None when it is not read).
pub fn method_key_within(
    dex: &DexFile,
    types: &[Box<str>],
    method_idx: u32,
    most: usize,
) -> Option<Option<(String, Box<str>)>> {
    let m = dex.method(method_idx).ok()?;
    let p = dex.proto(m.proto).ok()?;
    // Each parameter takes at least a byte of the key.
    let params = dex
        .type_list_head(p.parameters_off, most.saturating_add(1))
        .ok()?;
    let name = dex.string(m.name).ok()?;
    let ty = |i: u32| types.get(i as usize).map(|s| &**s).unwrap_or("?");
    // Name, brackets, each parameter's name and the commas between them.
    let len = params
        .iter()
        .fold(name.len().saturating_add(2), |n, t| {
            n.saturating_add(ty(*t).len()).saturating_add(1)
        })
        .saturating_sub(usize::from(!params.is_empty()));
    if len > most {
        return Some(None);
    }
    let mut key = String::with_capacity(len);
    key.push_str(&name);
    key.push('(');
    for (k, t) in params.iter().enumerate() {
        if k > 0 {
            key.push(',');
        }
        key.push_str(ty(*t));
    }
    key.push(')');
    Some(Some((key, ty(p.return_type).into())))
}

impl Hierarchy {
    /// Builds the app hierarchy. The first definition of a class (dex load order) wins:
    /// it is the one a machine loads. `ctors`: also read what constructors call on
    /// `this` (for [`Self::quiet_super_call`]).
    pub fn build(
        dexes: &[DexFile],
        types: &[Vec<Box<str>>],
        clsp: std::sync::Arc<Classpath>,
        ctors: bool,
    ) -> Self {
        let per_dex: Vec<Vec<(Box<str>, AppClass)>> = dexes
            .par_iter()
            .zip(types.par_iter())
            .map(|(dex, types)| {
                let ty = |i: u32| types.get(i as usize).cloned().unwrap_or_else(|| "?".into());
                (0..dex.class_def_count())
                    .filter_map(|d| {
                        let def = dex.class_def(d).ok()?;
                        let name = ty(def.class);
                        let mut parents = Vec::new();
                        if def.superclass != NO_INDEX {
                            parents.push(ty(def.superclass));
                        }
                        parents.extend(dex.type_list(def.interfaces_off).ok()?.into_iter().map(ty));
                        // An interface named again adds nothing.
                        crate::members::each_once(&mut parents);
                        let data = dex.class_data(def.class_data_off).ok()?;
                        let mut ctor_list: Vec<AppCtor> = Vec::new();
                        let own_fields: Vec<u32> =
                            data.instance_fields.iter().map(|f| f.field).collect();
                        for m in data.direct_methods.iter().filter(|_| ctors) {
                            if m.access_flags & F::CONSTRUCTOR == 0
                                || m.access_flags & F::STATIC != 0
                                || m.code_off == 0
                            {
                                continue;
                            }
                            if let Some((key, _)) = method_key(dex, types, m.method) {
                                let sup = parents.first().filter(|_| def.superclass != NO_INDEX);
                                let (call, quiet, own_sets, pure) = ctor_calls(
                                    dex,
                                    types,
                                    &name,
                                    sup.map(|s| &**s),
                                    &own_fields,
                                    m.code_off,
                                );
                                ctor_list.push(AppCtor {
                                    key: hash128(&key),
                                    call,
                                    quiet,
                                    own_sets,
                                    pure,
                                });
                            }
                        }
                        ctor_list.sort_by_key(|c| c.key);
                        ctor_list.dedup_by_key(|c| c.key);
                        let mut methods: Vec<AppMethod> = Vec::new();
                        let mut method_names: Vec<u128> = Vec::new();
                        let dir = dex.annotations_directory(def.annotations_off).ok();
                        for m in data.direct_methods.iter().chain(&data.virtual_methods) {
                            if let Some((key, ret)) = method_key(dex, types, m.method) {
                                method_names
                                    .push(hash128(&key[..key.find('(').unwrap_or(key.len())]));
                                let throws = match dir.as_ref() {
                                    Some(d) => declared_throws(d.method(m.method), types),
                                    None => Box::default(),
                                };
                                methods.push(AppMethod {
                                    key: hash128(&key),
                                    text: key.as_str().into(),
                                    shape: key_shape(&key),
                                    flags: m.access_flags,
                                    ret: RetKind::of(&ret),
                                    instance_rets: if m.access_flags & (F::PRIVATE | F::STATIC) == 0
                                    {
                                        RetKind::of(&ret).bit()
                                    } else {
                                        0
                                    },
                                    throws,
                                });
                            }
                        }
                        // The first definition of a key wins, as before.
                        methods.sort_by_key(|m| m.key);
                        methods.dedup_by(|later, kept| {
                            let same = later.key == kept.key;
                            if same {
                                kept.instance_rets |= later.instance_rets;
                            }
                            same
                        });
                        method_names.sort_unstable();
                        method_names.dedup();
                        let access = dir
                            .as_ref()
                            .and_then(|d| inner_flags(dex, types, &d.class))
                            .map_or((def.access_flags, false), |f| (f, true));
                        Some((
                            name,
                            AppClass {
                                parents: parents.into(),
                                access,
                                ctors: ctor_list.into(),
                                methods: methods.into(),
                                method_names: method_names.into(),
                            },
                        ))
                    })
                    .collect()
            })
            .collect();
        let mut app = HashMap::new();
        for list in per_dex {
            for (name, cls) in list {
                app.entry(name).or_insert(cls);
            }
        }
        let finalize = hash128("finalize()");
        let mut finalizers: Vec<Box<str>> = app
            .iter()
            .filter(|(_, c)| c.method(finalize).is_some())
            .map(|(n, _)| n.clone())
            .collect();
        finalizers.sort_unstable();
        Hierarchy {
            app,
            finalizers: finalizers.into(),
            clsp,
            ups: Default::default(),
        }
    }

    /// Class `class` and its supertypes (app and platform; superclasses and interfaces)
    /// breadth first: up to [`WALK_UP`] of them, those queued within [`WALK_BYTES`].
    /// Walked once for each class while those cached fit [`UpsCache::cap`], so that what
    /// asks it often does that work once.
    fn ups(&self, class: &str) -> std::sync::Arc<Ups> {
        if let Ok(c) = self.ups.read()
            && let Some(u) = c.by_class.get(class)
        {
            return u.clone();
        }
        let u = std::sync::Arc::new(self.walk_up(class));
        if let Ok(mut c) = self.ups.write()
            && !c.by_class.contains_key(class)
        {
            let n = u.bytes(class);
            if let Some(b) = c.bytes.checked_add(n).filter(|&b| b <= c.cap) {
                c.bytes = b;
                c.by_class.insert(class.into(), u.clone());
            }
        }
        u
    }

    fn walk_up(&self, class: &str) -> Ups {
        let mut names: Vec<Box<str>> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut queue: VecDeque<&str> = VecDeque::from([class]);
        let mut room = WALK_BYTES;
        let mut whole = true;
        let mut unknown = false;
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c) {
                continue;
            }
            if names.len() > WALK_UP {
                whole = false;
                break;
            }
            names.push(c.into());
            match self.parents(c) {
                Some(ps) => {
                    for p in ps {
                        // Past the room, the rest not queued; those queued still walked.
                        match room.checked_sub(p.len().saturating_add(1)) {
                            Some(r) if whole => {
                                room = r;
                                queue.push_back(p);
                            }
                            _ => {
                                whole = false;
                                break;
                            }
                        }
                    }
                }
                None => unknown |= c != "java.lang.Object",
            }
        }
        Ups {
            names: names.into(),
            whole,
            unknown,
        }
    }

    /// Whether class `sub` is class `sup` or may have it among its supertypes: also when
    /// one of them is not known, or they go past [`Self::ups`]'s bounds.
    pub fn may_extend(&self, sub: &str, sup: &str) -> bool {
        let u = self.ups(sub);
        !u.whole || u.unknown || u.names.iter().any(|n| **n == *sup)
    }

    /// Whether class `sub` is class `sup` or has it among its supertypes as far as
    /// [`Self::ups`] goes (past its bounds: no).
    pub fn is_subtype_up(&self, sub: &str, sup: &str) -> bool {
        self.ups(sub).names.iter().any(|n| **n == *sup)
    }

    /// Which of `among` class `sub` is or has among its supertypes as far as
    /// [`Self::ups`] goes, by index: its list taken once for all of them. A few looked
    /// for along the list each; more through a set of its names.
    pub fn ups_among(&self, sub: &str, among: &[Box<str>]) -> Vec<usize> {
        let u = self.ups(sub);
        let found: Vec<bool> = if among.len() <= AMONG_ALONG {
            among.iter().map(|o| u.names.contains(o)).collect()
        } else {
            let names: HashSet<&str> = u.names.iter().map(|n| &**n).collect();
            among.iter().map(|o| names.contains(&**o)).collect()
        };
        found
            .iter()
            .enumerate()
            .filter(|&(_, &f)| f)
            .map(|(i, _)| i)
            .collect()
    }

    /// Whether class `class` or an app class among its supertypes declares a method
    /// called `name`, or one may: a supertype is not known, or they go past
    /// [`Self::ups`]'s bounds.
    pub fn may_have_method_named_up(&self, class: &str, name: &str) -> bool {
        let u = self.ups(class);
        u.unknown || self.named_in(&u, name)
    }

    /// Whether `u` goes past its bounds or an app class in it declares a method called
    /// `name`.
    fn named_in(&self, u: &Ups, name: &str) -> bool {
        let key = hash128(name);
        !u.whole
            || u.names.iter().any(|c| {
                self.app
                    .get(&**c)
                    .is_some_and(|a| a.method_names.binary_search(&key).is_ok())
            })
    }

    /// Whether constructor `key` (`<init>(params)`) of app class `class` calls one
    /// constructor on `this` whose run, through every constructor it calls in turn up to
    /// `Object`'s, never lets `this` be seen: what the class stores in its own fields
    /// before that call cannot be told from after it.
    pub fn quiet_super_call(&self, class: &str, key: &str) -> bool {
        self.super_chain(class, key, false)
    }

    /// Like [`Self::quiet_super_call`], each constructor in turn also pure (see
    /// [`AppCtor`]): the call changes and reads nothing but `this`, and throws nothing.
    pub fn pure_super_call(&self, class: &str, key: &str) -> bool {
        self.super_chain(class, key, true)
    }

    fn super_chain(&self, class: &str, key: &str, pure: bool) -> bool {
        let ctor = |cls: &str, k: u128| {
            let c = self.app.get(cls)?;
            let at = c.ctors.binary_search_by(|x| x.key.cmp(&k)).ok()?;
            c.ctors.get(at)
        };
        let object = hash128("<init>()");
        // Its own writes before the call only of its class's fields (a superclass's
        // constructor may read or set one it declares).
        let Some(mut next) = ctor(class, hash128(key))
            .filter(|c| c.own_sets)
            .and_then(|c| c.call.clone())
        else {
            return false;
        };
        for _ in 0..64 {
            let (cls, k) = &next;
            if &**cls == "java.lang.Object" {
                return *k == object;
            }
            let Some(c) = ctor(cls, *k) else {
                return false;
            };
            if !c.quiet || (pure && !c.pure) {
                return false;
            }
            let Some(n) = c.call.clone() else {
                return false;
            };
            next = n;
        }
        false
    }

    /// Whether an object made by a constructor of app class `class` may have a
    /// `finalize()` of the app: the class, an app class above it or one below it
    /// declares one.
    pub fn may_finalize(&self, class: &str) -> bool {
        let mut cur: &str = class;
        for _ in 0..256 {
            if self.finalizers.binary_search_by(|f| (**f).cmp(cur)).is_ok() {
                return true;
            }
            match self.app.get(cur).and_then(|c| c.parents.first()) {
                Some(p) => cur = p,
                None => break,
            }
        }
        self.finalizers.iter().any(|f| {
            let mut cur: &str = f;
            for _ in 0..256 {
                if cur == class {
                    return true;
                }
                match self.app.get(cur).and_then(|c| c.parents.first()) {
                    Some(p) => cur = p,
                    None => return false,
                }
            }
            false
        })
    }

    /// Access flags of app class `class` as Java declares it, and whether it is a member
    /// class; None for a class the app does not have.
    pub fn access(&self, class: &str) -> Option<(u32, bool)> {
        self.app.get(class).map(|c| c.access)
    }

    /// The platform's classes.
    pub fn platform(&self) -> &Classpath {
        &self.clsp
    }

    /// Direct supertypes of `class` (superclass first), from the app or the platform;
    /// `None` if neither has it.
    pub fn parents(&self, class: &str) -> Option<&[Box<str>]> {
        match self.app.get(class) {
            Some(c) => Some(&c.parents),
            None => self.clsp.get(class).map(|c| &c.parents[..]),
        }
    }

    /// Whether class `class` (app or platform) declares method `key` (`name(param,types)`,
    /// raw) as a member of class `start` (raw; a subtype, or itself) that class `from`
    /// (raw, the caller) can access, as Java sees one. A member: any of its own; of
    /// another, not a private one, an interface's static one, or a package-private one
    /// unless every class on the superclass chain from `start` to `class` is in its
    /// package. Accessible: a public one; a private one from within the same top-level
    /// class; a package-private one from its package; a protected one from its package or
    /// within a subclass (`from` or a class enclosing it, by name before a `$`).
    pub fn declares(&self, class: &str, key: &str, start: &str, from: &str) -> bool {
        self.declares_within(class, key, start, from, &|_| true)
            .unwrap_or(false)
    }

    /// [`Self::declares`], its work (each class on the superclass chains gone up, by its
    /// name's length) taken by `work`: None once that refuses some.
    pub fn declares_within(
        &self,
        class: &str,
        key: &str,
        start: &str,
        from: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<bool> {
        const PUBLIC: u32 = 0x1;
        const PRIVATE: u32 = 0x2;
        const PROTECTED: u32 = 0x4;
        const STATIC: u32 = 0x8;
        const INTERFACE: u32 = 0x200;
        let (class_flags, flags) = match self.app.get(class) {
            Some(c) => match c.method(hash128(key)) {
                Some(m) => (c.access.0, m.flags),
                None => return Some(false),
            },
            None => match self.clsp.get(class) {
                Some(c) => match c.methods.get(key) {
                    Some(&f) => (c.flags, f),
                    None => return Some(false),
                },
                None => return Some(false),
            },
        };
        let package = package_of(class);
        let package_private = flags & (PUBLIC | PROTECTED | PRIVATE) == 0;
        let member = class == start
            || flags & PRIVATE == 0
                && (flags & STATIC == 0 || class_flags & INTERFACE == 0)
                && (!package_private || self.chain_in(start, class, package, work)?);
        let top = |c: &str| c.split('$').next().unwrap_or(c).to_string();
        let accessible = if flags & PUBLIC != 0 {
            true
        } else if flags & PRIVATE != 0 {
            top(from) == top(class)
        } else if package_of(from) == package {
            true
        } else if flags & PROTECTED != 0 {
            let mut sub = false;
            for c in enclosing(from) {
                if self.extends_within(c, class, work)? == Some(true) {
                    sub = true;
                    break;
                }
            }
            sub
        } else {
            false
        };
        Some(member && accessible)
    }

    /// Whether every class on the superclass chain from `start` up to `class` is in
    /// package `package`: false when `class` is not on it, or the chain is unknown or
    /// longer than 256. Each class gone over is taken from `work` by its name's length:
    /// None once that refuses some.
    fn chain_in(
        &self,
        start: &str,
        class: &str,
        package: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<bool> {
        let mut cur = start;
        for _ in 0..256 {
            if !work(cur.len()) {
                return None;
            }
            if package_of(cur) != package {
                return Some(false);
            }
            if cur == class {
                return Some(true);
            }
            match self.parents_of(cur).first() {
                Some(next) => cur = next,
                None => return Some(false),
            }
        }
        Some(false)
    }

    /// True if app class `class` declares an instance method (not private) of key `key`
    /// (`name(params)`) returning a type of the kind of `ret` (raw; references alike).
    pub fn declares_instance(&self, class: &str, key: &str, ret: &str) -> bool {
        self.app
            .get(class)
            .and_then(|c| c.method(hash128(key)))
            .is_some_and(|m| m.instance_rets & RetKind::of(ret).bit() != 0)
    }

    /// True if app class `class` declares a method called `name`.
    pub fn has_method_named(&self, class: &str, name: &str) -> bool {
        self.app
            .get(class)
            .is_some_and(|c| c.method_names.binary_search(&hash128(name)).is_ok())
    }

    /// True if app class `class` or an app class among its supertypes declares a method
    /// called `name` (one a method of `class` so named may clash with or hide).
    /// As far as [`Self::ups`] goes; past its bounds, true (one there may).
    pub fn has_method_named_up(&self, class: &str, name: &str) -> bool {
        self.named_in(&self.ups(class), name)
    }

    /// `Some(true)` if `class` is `java.lang.Throwable` or extends it, `Some(false)` if its
    /// superclass chain is known and ends elsewhere, `None` if a class on the way is unknown.
    pub fn is_throwable(&self, class: &str) -> Option<bool> {
        self.extends(class, "java.lang.Throwable")
    }

    /// Whether class `class` is class `sup` or has it on its superclass chain (interfaces
    /// not followed): None when a class on the way is unknown or the chain runs past 256.
    pub fn extends(&self, class: &str, sup: &str) -> Option<bool> {
        self.extends_within(class, sup, &|_| true).flatten()
    }

    /// [`Self::extends`], each class gone up taken from `work` by its name's length:
    /// None once that refuses some.
    pub fn extends_within(
        &self,
        class: &str,
        sup: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<Option<bool>> {
        let mut cur = class;
        for _ in 0..256 {
            if !work(cur.len()) {
                return None;
            }
            if cur == sup {
                return Some(Some(true));
            }
            if cur == "java.lang.Object" {
                return Some(Some(false));
            }
            let parents = match self.app.get(cur) {
                Some(c) => &c.parents[..],
                None => match self.clsp.get(cur) {
                    Some(c) => &c.parents[..],
                    None => return Some(None),
                },
            };
            cur = parents.first().map(|p| &**p).unwrap_or("java.lang.Object");
        }
        Some(None)
    }

    /// `Some(true)` if `class` is a checked exception (a `Throwable` that is no
    /// `RuntimeException` or `Error`), None when a class on the way is unknown.
    pub fn is_checked(&self, class: &str) -> Option<bool> {
        Some(
            self.extends(class, "java.lang.Throwable")?
                && !self.extends(class, "java.lang.RuntimeException")?
                && !self.extends(class, "java.lang.Error")?,
        )
    }

    /// Flags and declared exceptions of method `key` in class `c`,
    /// if `c` (known) declares it; `Err` when `c` is unknown.
    fn declared(&self, c: &str, key: &str, key_hash: u128) -> Result<Option<Declared>, ()> {
        if let Some(a) = self.app.get(c) {
            Ok(a.method(key_hash).map(|m| (m.flags, m.throws.to_vec())))
        } else if let Some(p) = self.clsp.get(c) {
            Ok(p.methods
                .get(key)
                .map(|&f| (f, p.throws.get(key).map(|t| t.to_vec()).unwrap_or_default())))
        } else {
            Err(())
        }
    }

    /// The number of methods named `name` taking `arity` parameters a call referring to
    /// `class` chooses among: those of `class` and of its supertypes, each signature once
    /// (constructors: those of `class`). Classes neither the app nor the platform has add
    /// none.
    pub fn overloads(&self, class: &str, name: &str, arity: usize) -> usize {
        let want = (hash128(name), arity);
        let mut keys: HashSet<u128> = HashSet::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut queue: VecDeque<&str> = VecDeque::from([class]);
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c) || seen.len() > 256 {
                continue;
            }
            match self.app.get(c) {
                Some(a) => keys.extend(a.methods.iter().filter(|m| m.shape == want).map(|m| m.key)),
                None => {
                    if let Some(p) = self.clsp.get(c) {
                        keys.extend(
                            p.methods
                                .keys()
                                .filter(|k| key_shape(k) == want)
                                .map(|k| hash128(k)),
                        );
                    }
                }
            }
            if name != "<init>" {
                queue.extend(self.parents_of(c).iter().map(|p| &**p));
            }
        }
        keys.len()
    }

    /// The keys (`name(param,types)`, raw) of the methods called `name` with `arity`
    /// parameters that class `class` and its supertypes declare (constructors: the class
    /// alone) as members of `class` that class `from` (raw, the caller) can access (see
    /// [`Self::declares`]): each once, in no particular order. Its work (bytes of names
    /// and methods gone over) is taken by `work`: None once that refuses some.
    pub fn overload_keys(
        &self,
        class: &str,
        name: &str,
        arity: usize,
        from: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<Vec<Box<str>>> {
        let want = (hash128(name), arity);
        let mut keys: Vec<Box<str>> = Vec::new();
        let mut taken: HashSet<&str> = HashSet::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut queue: VecDeque<&str> = VecDeque::from([class]);
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c) {
                continue;
            }
            // Past the bound every class left is passed over.
            if seen.len() > 256 {
                break;
            }
            let methods = match self.app.get(c) {
                Some(a) => a.methods.len(),
                None => self.clsp.get(c).map_or(0, |p| p.methods.len()),
            };
            if !work(c.len().saturating_add(methods)) {
                return None;
            }
            let found: Vec<&str> = match self.app.get(c) {
                Some(a) => a
                    .methods
                    .iter()
                    .filter(|m| m.shape == want)
                    .map(|m| &*m.text)
                    .collect(),
                None => self
                    .clsp
                    .get(c)
                    .map(|p| {
                        p.methods
                            .keys()
                            .filter(|k| key_shape(k) == want)
                            .map(|k| &**k)
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            for k in found {
                if !work(k.len()) {
                    return None;
                }
                if !taken.contains(k) && self.declares_within(c, k, class, from, work)? {
                    taken.insert(k);
                    keys.push(k.into());
                }
            }
            if name != "<init>" {
                let parents = self.parents_of(c);
                if !work(parents.len()) {
                    return None;
                }
                queue.extend(parents.iter().map(|p| &**p));
            }
        }
        Some(keys)
    }

    /// Whether a value of reference type `from` (raw, `[]` for arrays) can be assigned to
    /// reference type `to` without a cast (a widening reference conversion, or the same
    /// type): None when a class on the way is unknown.
    pub fn assignable(&self, from: &str, to: &str) -> Option<bool> {
        self.assignable_within(from, to, &|_| true)
    }

    /// [`Self::assignable`], its work (each class looked at by its name's length, and its
    /// supertypes queued by theirs) taken by `work`: None (as for a class not known) once
    /// that refuses some.
    pub fn assignable_within(
        &self,
        from: &str,
        to: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<bool> {
        if from == to || to == "java.lang.Object" {
            return Some(true);
        }
        match (from.strip_suffix("[]"), to.strip_suffix("[]")) {
            (Some(f), Some(t)) => {
                if is_primitive(f) || is_primitive(t) {
                    return Some(f == t);
                }
                return self.assignable_within(f, t, work);
            }
            (Some(_), None) => {
                return Some(matches!(to, "java.lang.Cloneable" | "java.io.Serializable"));
            }
            (None, Some(_)) => return Some(false),
            (None, None) => {}
        }
        let mut seen: HashSet<&str> = HashSet::new();
        let mut queue: VecDeque<&str> = VecDeque::from([from]);
        let mut unknown = false;
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c) {
                continue;
            }
            // Past the bound every class left is passed over.
            if seen.len() > 256 {
                break;
            }
            if !work(c.len()) {
                return None;
            }
            if c == to {
                return Some(true);
            }
            if c == "java.lang.Object" {
                continue;
            }
            match self.parents(c) {
                Some(ps) => {
                    if !work(ps.iter().map(|p| p.len() + 1).sum()) {
                        return None;
                    }
                    queue.extend(ps.iter().map(|p| &**p))
                }
                None => unknown = true,
            }
        }
        if unknown { None } else { Some(false) }
    }

    /// Access flags of class `c`, the app's as Java declares them or the platform's; None
    /// for a class neither has.
    fn flags(&self, c: &str) -> Option<u32> {
        match self.app.get(c) {
            Some(a) => Some(a.access.0),
            None => self.clsp.get(c).map(|p| p.flags),
        }
    }

    /// Whether reference type `c` (raw, `[]` for arrays) is an interface: None when it is
    /// not known.
    pub fn is_interface(&self, c: &str) -> Option<bool> {
        if c.ends_with("[]") {
            return Some(false);
        }
        self.flags(c).map(|f| f & 0x200 != 0)
    }

    /// Whether Java takes a cast from reference type `from` to reference type `to` (raw,
    /// `[]` for arrays) at all (JLS 5.5.1, the erasures): one way or the other a widening
    /// conversion; between two classes only that; a class and an interface unless the
    /// class is final (an enum too, which Java lets nothing extend but its constants'
    /// bodies) and does not implement it; two interfaces always; an array and a class or
    /// interface only as a widening. `Some(false)` only when known not to; None when a
    /// class on the way is unknown. (Sealed types, which Java 17 also counts, are not
    /// known here: such a cast stays as it is.)
    pub fn castable(&self, from: &str, to: &str) -> Option<bool> {
        self.castable_within(from, to, &|_| true)
    }

    /// [`Self::castable`], its work taken by `work` as [`Self::assignable_within`]'s:
    /// None once that refuses some.
    pub fn castable_within(
        &self,
        from: &str,
        to: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<bool> {
        const INTERFACE: u32 = 0x200;
        // Final, or an enum.
        const FINAL: u32 = 0x10 | 0x4000;
        let up = self.assignable_within(from, to, work);
        let down = self.assignable_within(to, from, work);
        if up == Some(true) || down == Some(true) {
            return Some(true);
        }
        if up.is_none() || down.is_none() {
            return None;
        }
        match (from.strip_suffix("[]"), to.strip_suffix("[]")) {
            (Some(f), Some(t)) => {
                if is_primitive(f) || is_primitive(t) {
                    return Some(false);
                }
                return self.castable_within(f, t, work);
            }
            (Some(_), None) | (None, Some(_)) => return Some(false),
            (None, None) => {}
        }
        let (f, t) = (self.flags(from)?, self.flags(to)?);
        Some(match (f & INTERFACE != 0, t & INTERFACE != 0) {
            (false, false) => false,
            (false, true) => f & FINAL == 0,
            (true, false) => t & FINAL == 0,
            (true, true) => true,
        })
    }

    fn parents_of(&self, c: &str) -> &[Box<str>] {
        match self.app.get(c) {
            Some(a) => &a.parents,
            None => self.clsp.get(c).map(|p| &p.parents[..]).unwrap_or_default(),
        }
    }

    /// The exceptions (raw names) a call of method `key` (`name(param,types)`) referring
    /// to class `class` may throw as Java counts them: those of the method a superclass
    /// chain from `class` declares first, when it is not abstract; otherwise each that
    /// every abstract declaration (on the chain and on the interfaces reached) allows.
    /// None when a class on the way is unknown or none is found.
    /// Its work (each class looked in by its name's length, each supertype queued, and
    /// each class gone up testing one exception against another) is taken by `work`:
    /// None once that refuses some.
    pub fn throws_of(
        &self,
        class: &str,
        key: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<Vec<Box<str>>> {
        let key_hash = hash128(key);
        let mut found: Vec<Vec<Box<str>>> = Vec::new();
        // The superclass chain.
        let mut chain: Vec<&str> = Vec::new();
        let mut cur = class;
        // A constructor is not inherited: only the class's own.
        if key.starts_with("<init>(") {
            return self.declared(class, key, key_hash).ok()?.map(|(_, t)| t);
        }
        for _ in 0..256 {
            chain.push(cur);
            if !work(cur.len()) {
                return None;
            }
            if let Some((flags, t)) = self.declared(cur, key, key_hash).ok()? {
                if flags & F::ABSTRACT == 0 {
                    return Some(t);
                }
                found.push(t);
                break;
            }
            if cur == "java.lang.Object" {
                break;
            }
            let parents = self.parents_of(cur);
            cur = parents.first().map(|p| &**p).unwrap_or("java.lang.Object");
        }
        // The interfaces of every class on the chain, and theirs.
        let mut queue: VecDeque<&str> = VecDeque::new();
        for c in &chain {
            let parents = self.parents_of(c);
            if !work(parents.len()) {
                return None;
            }
            queue.extend(parents.iter().skip(1).map(|p| &**p));
        }
        let mut seen: HashSet<&str> = HashSet::new();
        while let Some(i) = queue.pop_front() {
            if !seen.insert(i) {
                continue;
            }
            // Past the bound every interface left is passed over.
            if seen.len() > 4096 {
                break;
            }
            if !work(i.len()) {
                return None;
            }
            match self.declared(i, key, key_hash).ok()? {
                Some((_, t)) => found.push(t),
                None => {
                    let parents = self.parents_of(i);
                    if !work(parents.len()) {
                        return None;
                    }
                    queue.extend(parents.iter().map(|p| &**p));
                }
            }
        }
        let (first, rest) = found.split_first()?;
        let mut thrown = Vec::new();
        for e in first {
            let mut all = true;
            for l in rest {
                let mut any = false;
                for d in l {
                    if self.extends_within(e, d, work)? == Some(true) {
                        any = true;
                        break;
                    }
                }
                if !any {
                    all = false;
                    break;
                }
            }
            if all {
                thrown.push(e.clone());
            }
        }
        Some(thrown)
    }

    /// Classes whose method `key` is overridden by method (`flags`, `ret`) of class `class`,
    /// and the widest access among the overridden methods. Empty when nothing is overridden.
    /// Its supertypes as far as [`Self::ups`] goes (walked once for the class, whatever
    /// its declarations; each call then looks each of them up, within [`WALK_BYTES`]).
    pub fn overridden_in(&self, class: &str, key: &str, ret: &str, flags: u32) -> Overrides {
        let mut found = Overrides::default();
        if flags & (F::STATIC | F::PRIVATE | F::CONSTRUCTOR) != 0
            || key.starts_with("<init>(")
            || key.starts_with("<clinit>(")
        {
            return found;
        }
        let package = package_of(class);
        let key_hash = hash128(key);
        let ret_kind = RetKind::of(ret);
        let ups = self.ups(class);
        for sup in ups.names.iter().skip(1) {
            let sup = &**sup;
            if let Some(c) = self.app.get(sup) {
                if let Some(m) = c.method(key_hash) {
                    let visible = m.flags & F::PRIVATE == 0
                        && (m.flags & (F::PUBLIC | F::PROTECTED) != 0
                            || package_of(sup) == package);
                    let ret_ok = m.ret == ret_kind;
                    if m.flags & F::STATIC == 0 && visible && ret_ok {
                        found.add(sup, m.flags);
                    }
                }
            } else if let Some(c) = self.clsp.get(sup)
                && let Some(&f) = c.methods.get(key)
            {
                found.add(sup, f);
            }
        }
        found
    }
}

/// Flags and declared exceptions of a method.
type Declared = (u32, Vec<Box<str>>);

/// Result of [`Hierarchy::overridden_in`].
#[derive(Debug, Default)]
pub struct Overrides {
    pub owners: Vec<Box<str>>,
    /// `F::PUBLIC`, `F::PROTECTED` or 0 (package): the widest overridden access.
    pub access: u32,
}

/// 3 public, 2 protected, 1 package, 0 private.
pub fn access_rank(flags: u32) -> u8 {
    if flags & F::PUBLIC != 0 {
        3
    } else if flags & F::PROTECTED != 0 {
        2
    } else if flags & F::PRIVATE != 0 {
        0
    } else {
        1
    }
}

impl Overrides {
    fn add(&mut self, owner: &str, flags: u32) {
        self.owners.push(owner.into());
        if self.owners.len() == 1 || access_rank(flags) > access_rank(self.access) {
            self.access = flags & (F::PUBLIC | F::PROTECTED);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }

    /// These and `other`'s owners (each once), with the widest access of them all (one
    /// owner's two methods, overridden by a method and its bridge, may differ in it).
    pub fn merge(&mut self, other: Overrides) {
        if other.owners.is_empty() {
            return;
        }
        if self.owners.is_empty() || access_rank(other.access) > access_rank(self.access) {
            self.access = other.access;
        }
        for o in other.owners {
            if !self.owners.contains(&o) {
                self.owners.push(o);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_merged() {
        let mut a = Overrides::default();
        a.add("p.A", F::PROTECTED);
        let mut b = Overrides::default();
        b.add("p.A", F::PROTECTED);
        b.add("java.lang.Comparable", F::PUBLIC);
        a.merge(b);
        assert_eq!(a.owners, vec!["p.A".into(), "java.lang.Comparable".into()]);
        assert_eq!(a.access, F::PUBLIC);
        // Into none: the other's, as it is.
        let mut none = Overrides::default();
        let mut c = Overrides::default();
        c.add("p.B", 0);
        none.merge(c);
        assert_eq!(none.owners, vec![Box::<str>::from("p.B")]);
        assert_eq!(none.access, 0);
        // An owner already there, overridden public through the bridge: public.
        let mut d = Overrides::default();
        d.add("p.B", F::PUBLIC);
        none.merge(d);
        assert_eq!(none.owners, vec![Box::<str>::from("p.B")]);
        assert_eq!(none.access, F::PUBLIC);
    }

    fn class(parents: &[&str], methods: &[(&str, u32, &[&str])]) -> AppClass {
        let mut methods: Vec<AppMethod> = methods
            .iter()
            .map(|(k, flags, throws)| AppMethod {
                key: hash128(k),
                text: (*k).into(),
                shape: key_shape(k),
                flags: *flags,
                ret: RetKind::of("void"),
                instance_rets: if *flags & (F::PRIVATE | F::STATIC) == 0 {
                    RetKind::of("void").bit()
                } else {
                    0
                },
                throws: throws.iter().map(|t| (*t).into()).collect(),
            })
            .collect();
        methods.sort_by_key(|m| m.key);
        AppClass {
            parents: parents.iter().map(|p| (*p).into()).collect(),
            access: (0, false),
            ctors: Box::default(),
            methods: methods.into(),
            method_names: Box::default(),
        }
    }

    #[test]
    fn throws_resolved() {
        let io: &[&str] = &["java.io.IOException"];
        let mut app = HashMap::new();
        app.insert(
            "a.A".into(),
            class(
                &["java.lang.Object"],
                &[("<init>(int)", 0, io), ("m()", 0, &[])],
            ),
        );
        app.insert("a.B".into(), class(&["a.A", "a.I"], &[]));
        app.insert(
            "a.I".into(),
            class(&["java.lang.Object"], &[("m()", F::ABSTRACT, io)]),
        );
        // K declares m() abstract, throwing nothing, and implements I.
        app.insert(
            "a.K".into(),
            class(&["java.lang.Object", "a.I"], &[("m()", F::ABSTRACT, &[])]),
        );
        let h = Hierarchy {
            app,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        // A constructor is the class's own: B declares none.
        let all = |_: usize| true;
        assert_eq!(h.throws_of("a.B", "<init>(int)", &all), None);
        assert_eq!(
            h.throws_of("a.A", "<init>(int)", &all).map(|t| t.len()),
            Some(1)
        );
        // A's concrete m() implements I's: nothing thrown.
        assert_eq!(h.throws_of("a.B", "m()", &all), Some(Vec::new()));
        assert_eq!(h.throws_of("a.I", "m()", &all).map(|t| t.len()), Some(1));
        // Its work refused: none.
        assert_eq!(h.throws_of("a.I", "m()", &|_| false), None);
        assert_eq!(h.throws_of("a.B", "m()", &|n| n < 3), None);
        // The work: K looked in (3), its supertypes queued (2), I looked in (3); what
        // both declare thrown, nothing.
        let used = std::cell::Cell::new(0usize);
        let k = h.throws_of("a.K", "m()", &|n| {
            used.set(used.get() + n);
            true
        });
        assert_eq!(k, Some(Vec::new()));
        assert_eq!(used.get(), 3 + 2 + 3);
    }

    /// Runs `f` with a work that counts what it takes; that count, and whether `f` gives
    /// the same with less refused (once for each amount short of it).
    fn counted<T: PartialEq + std::fmt::Debug>(
        f: impl Fn(&dyn Fn(usize) -> bool) -> Option<T>,
    ) -> (Option<T>, usize) {
        let used = std::cell::Cell::new(0usize);
        let all = f(&|n| {
            used.set(used.get() + n);
            true
        });
        for most in 0..used.get() {
            let left = std::cell::Cell::new(most);
            let within = f(&|n| {
                let ok = n <= left.get();
                left.set(left.get().saturating_sub(n));
                ok
            });
            assert_eq!(within, None, "{most}");
        }
        (all, used.get())
    }

    #[test]
    fn walks_within() {
        let mut app = HashMap::new();
        app.insert(
            "a.A".into(),
            class(
                &["java.lang.Object"],
                &[("m()", F::PROTECTED, &[]), ("n()", 0, &[])],
            ),
        );
        app.insert("a.B".into(), class(&["a.A", "a.I"], &[]));
        app.insert("a.I".into(), class(&["java.lang.Object"], &[]));
        app.insert("b.C$D".into(), class(&["a.B"], &[]));
        // X's m() throws E1, Y's E0, which E1 extends.
        app.insert(
            "a.X".into(),
            class(
                &["java.lang.Object", "a.Y"],
                &[("m()", F::ABSTRACT, &["a.E1"])],
            ),
        );
        app.insert(
            "a.Y".into(),
            class(&["java.lang.Object"], &[("m()", F::ABSTRACT, &["a.E0"])]),
        );
        app.insert("a.E1".into(), class(&["a.E0"], &[]));
        app.insert("a.E0".into(), class(&["java.lang.Object"], &[]));
        let h = Hierarchy {
            app,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        // B looked at (3), its supertypes queued (4 + 4), A (3), its queued (17), I (3).
        let (r, n) = counted(|w| h.assignable_within("a.B", "a.I", w).map(Some));
        assert_eq!((r, n), (Some(Some(true)), 3 + 8 + 3 + 17 + 3));
        // Each way: A to B (A, Object queued, Object), B to A (B, two queued, A).
        let (r, n) = counted(|w| h.castable_within("a.A", "a.B", w).map(Some));
        assert_eq!((r, n), (Some(Some(true)), 3 + 17 + 16 + 3 + 8 + 3));
        assert_eq!(h.castable("a.A", "a.B"), Some(true));
        // Up the superclasses: D (5), B (3), A (3).
        let (r, n) = counted(|w| h.extends_within("b.C$D", "a.A", w));
        assert_eq!((r, n), (Some(Some(true)), 11));
        assert_eq!(h.extends_within("x.U", "a.A", &|_| true), Some(None));
        // A protected method, from a subclass in another package: D's superclasses
        // gone up (as above).
        let (r, n) = counted(|w| h.declares_within("a.A", "m()", "a.B", "b.C$D", w));
        assert_eq!((r, n), (Some(true), 11));
        assert!(h.declares("a.A", "m()", "a.B", "b.C$D"));
        // A package-private one, as B's: the chain from B to A in its package (3, 3).
        let (r, n) = counted(|w| h.declares_within("a.A", "n()", "a.B", "a.Z", w));
        assert_eq!((r, n), (Some(true), 6));
        // A's package-private n() as B's: B (3, no methods), its supertypes queued (2), A
        // (3, 2 methods), its key (3) with the chain from B to A (3, 3) that makes it a
        // member of B, A's queued (1), I (3), its queued (1), Object (16, not known).
        let (r, n) = counted(|w| h.overload_keys("a.B", "n", 0, "a.Z", w));
        assert_eq!(r.map(|k| k.len()), Some(1));
        assert_eq!(n, 3 + 2 + 5 + 3 + 6 + 1 + 3 + 1 + 16);
        // Past the bytes a walk queues: those queued looked in, the rest not, and
        // a method so named may be there.
        let mut wide = HashMap::new();
        let many: Vec<String> = (0..super::WALK_BYTES / 4)
            .map(|k| format!("a.X{k}"))
            .collect();
        let mut ps: Vec<&str> = many.iter().map(String::as_str).collect();
        ps.push("a.A");
        wide.insert("a.C".into(), class(&ps, &[]));
        ps.insert(0, "a.A");
        wide.insert("a.E".into(), class(&ps, &[]));
        wide.insert("a.D".into(), class(&["a.A"], &[]));
        let mut a = class(&["java.lang.Object"], &[("m()", F::PUBLIC, &[])]);
        a.method_names = Box::new([hash128("m")]);
        wide.insert("a.A".into(), a);
        let w = Hierarchy {
            app: wide,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        assert!(w.overridden_in("a.C", "m()", "void", 0).is_empty());
        assert_eq!(w.overridden_in("a.D", "m()", "void", 0).owners.len(), 1);
        assert_eq!(w.overridden_in("a.E", "m()", "void", 0).owners.len(), 1);
        assert!(w.has_method_named_up("a.C", "m"));
        assert!(w.has_method_named_up("a.D", "m"));
        assert!(!w.has_method_named_up("a.D", "n"));
        assert!(w.has_method_named_up("a.E", "n"));
        assert!(w.may_extend("a.C", "a.Q"));
        assert!(!w.may_extend("a.D", "a.Q"));
        assert!(w.may_extend("a.D", "a.A"));
        assert!(w.is_subtype_up("a.E", "a.A"));
        assert!(!w.is_subtype_up("a.C", "a.A"));
        assert!(!w.may_have_method_named_up("a.D", "n"));
        assert!(w.may_have_method_named_up("a.C", "n"));
        // Once the room is out, a shorter name later is not queued either: B's
        // supertype M fits what is left (36 bytes) but is past it.
        let long = format!("a.{}", "Y".repeat(97));
        let mut ps: Vec<&str> = vec!["a.B"];
        ps.extend(std::iter::repeat_n(
            long.as_str(),
            super::WALK_BYTES / 100 + 1,
        ));
        let mut gm = HashMap::new();
        gm.insert("a.G".into(), class(&ps, &[]));
        gm.insert("a.B".into(), class(&["a.M"], &[]));
        let g = Hierarchy {
            app: gm,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        assert!(g.is_subtype_up("a.G", "a.B"));
        assert!(g.is_subtype_up("a.G", &long));
        assert!(!g.is_subtype_up("a.G", "a.M"));
        // Each class walked once, then taken as it was.
        assert_eq!(w.ups.read().map(|c| c.by_class.len()).ok(), Some(3));
        // Past the bytes the cache holds, walked again each time, the answers alike.
        let held = w.ups.read().map(|c| c.bytes).unwrap_or(0);
        assert!(held > 0);
        if let Ok(mut c) = w.ups.write() {
            c.cap = held;
        }
        assert!(w.has_method_named_up("a.D", "m"));
        assert!(!w.has_method_named_up("a.B", "m"));
        assert!(w.is_subtype_up("a.B", "a.B"));
        let owners: Vec<Box<str>> = vec!["a.Q".into(), "a.A".into(), "a.D".into()];
        assert_eq!(w.ups_among("a.D", &owners), vec![1, 2]);
        // C's walk stopped at the bytes it queues, so A not in it.
        assert_eq!(w.ups_among("a.C", &owners), Vec::<usize>::new());
        // One the cache has no room for: walked for the call, the same answer.
        assert_eq!(w.ups_among("a.A", &owners), vec![1]);
        assert_eq!(w.ups_among("a.A", &owners), vec![1]);
        // More than looked for along the list: through a set, the same answer.
        let many: Vec<Box<str>> = ["a.Q", "a.A", "a.D", "a.R", "a.A", "java.lang.Object"]
            .iter()
            .map(|&n| n.into())
            .collect();
        assert!(many.len() > super::AMONG_ALONG);
        assert_eq!(w.ups_among("a.D", &many), vec![1, 2, 4, 5]);
        assert_eq!(w.ups.read().map(|c| c.by_class.len()).ok(), Some(3));
        assert_eq!(
            w.ups.read().map(|c| (c.by_class.len(), c.bytes)).ok(),
            Some((3, held))
        );
        // A supertype neither knows: it may extend anything, any method so named.
        let mut odd = HashMap::new();
        odd.insert("a.F".into(), class(&["a.Gone"], &[]));
        let o = Hierarchy {
            app: odd,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        assert!(o.may_extend("a.F", "a.Q"));
        assert!(o.may_have_method_named_up("a.F", "n"));
        assert!(!o.has_method_named_up("a.F", "n"));
        assert!(!o.is_subtype_up("a.F", "a.Q"));
        assert!(o.is_subtype_up("a.F", "a.Gone"));
        // More than 256 supertypes: those past them not listed.
        let mut deep = HashMap::new();
        for k in 0..300 {
            deep.insert(
                format!("a.L{k}").into(),
                class(&[&format!("a.L{}", k + 1)], &[]),
            );
        }
        let d = Hierarchy {
            app: deep,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        assert!(d.is_subtype_up("a.L0", "a.L256"));
        assert!(!d.is_subtype_up("a.L0", "a.L257"));
        assert!(d.may_extend("a.L0", "a.L257"));
        // B's m() overrides A's; a static one nothing.
        let ov = h.overridden_in("a.B", "m()", "void", 0);
        assert_eq!(ov.owners, vec![Box::<str>::from("a.A")]);
        assert!(h.overridden_in("a.B", "m()", "void", F::STATIC).is_empty());
        // Exceptions both allow: X (3), its interfaces queued (2), Y (3); E1 against E0
        // (4, 4).
        let (r, n) = counted(|w| h.throws_of("a.X", "m()", w));
        assert_eq!(n, 3 + 2 + 3 + 8);
        assert_eq!(
            r.map(|t| t.iter().map(|e| e.to_string()).collect::<Vec<_>>()),
            Some(vec!["a.E1".to_string()])
        );
    }

    #[test]
    fn enclosing_classes() {
        let all = |n| enclosing(n).collect::<Vec<_>>();
        assert_eq!(all("a.B$C$1"), ["a.B$C$1", "a.B$C", "a.B"]);
        assert_eq!(all("a.B"), ["a.B"]);
        assert_eq!(all("$a"), ["$a"]);
        // A synthesized class's empty part: up to its class all the same.
        assert_eq!(all("a.B$$L0"), ["a.B$$L0", "a.B$", "a.B"]);
    }

    #[test]
    fn keys_within() {
        // m(int, int) of class Z: key `m(int,int)`, 10 bytes; and m(): `m()`, 3.
        let dex = crate::dex::test_dex(
            &[b"\x01I\0", b"\x01V\0", b"\x03LZ;\0", b"\x01m\0"],
            &[0, 1, 2],
            &[(1, &[0, 0]), (1, &[])],
            &[(2, 0, 3), (2, 1, 3)],
        );
        let types: Vec<Box<str>> = vec!["int".into(), "void".into(), "Z".into()];
        let key = |idx, most| super::method_key_within(&dex, &types, idx, most);
        let k = |idx, most| key(idx, most).map(|k| k.map(|k| k.0));
        assert_eq!(k(0, usize::MAX), Some(Some("m(int,int)".into())));
        assert_eq!(k(0, 10), Some(Some("m(int,int)".into())));
        assert_eq!(k(0, 9), Some(None));
        assert_eq!(k(0, 0), Some(None));
        assert_eq!(k(1, 3), Some(Some("m()".into())));
        assert_eq!(k(1, 2), Some(None));
        // Not read: none at all.
        assert_eq!(k(7, usize::MAX), None);
        // Taken from the lookup work: its bytes; one longer than what is left refused.
        let t = crate::input::TextBudget::new(0, 0, Some(12));
        let looked = super::method_key_looked(&dex, &types, 0, t.lookups());
        assert_eq!(looked.as_deref(), Some("m(int,int)"));
        assert_eq!((t.lookups().left(), t.lookups().refused()), (2, false));
        assert_eq!(super::method_key_looked(&dex, &types, 0, t.lookups()), None);
        assert_eq!((t.lookups().left(), t.lookups().refused()), (0, true));
        // Not read: nothing taken, nothing refused.
        let t = crate::input::TextBudget::new(0, 0, Some(12));
        assert_eq!(super::method_key_looked(&dex, &types, 7, t.lookups()), None);
        assert_eq!((t.lookups().left(), t.lookups().refused()), (12, false));
        assert_eq!(
            super::method_key(&dex, &types, 0).map(|k| (k.0, k.1)),
            Some(("m(int,int)".to_string(), "void".into()))
        );
    }

    #[test]
    fn overload_counts() {
        let mut app = HashMap::new();
        app.insert(
            "a.A".into(),
            class(
                &["java.lang.Object"],
                &[
                    ("<init>(int)", 0, &[]),
                    ("<init>(long)", 0, &[]),
                    ("m(int)", 0, &[]),
                    ("m()", 0, &[]),
                    ("m(int,int)", 0, &[]),
                    ("m(short)", F::PRIVATE, &[]),
                ],
            ),
        );
        // B overrides m(int) (one signature) and adds m(long); I adds m(char).
        app.insert(
            "a.B".into(),
            class(&["a.A", "a.I"], &[("m(int)", 0, &[]), ("m(long)", 0, &[])]),
        );
        app.insert(
            "a.I".into(),
            class(
                &["java.lang.Object"],
                &[
                    ("m(char)", F::ABSTRACT | F::PUBLIC, &[]),
                    ("m(byte)", F::BRIDGE | F::PUBLIC, &[]),
                ],
            ),
        );
        let h = Hierarchy {
            app,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        assert_eq!(h.overloads("a.A", "m", 1), 2);
        assert_eq!(h.overloads("a.B", "m", 1), 5);
        assert_eq!(h.overloads("a.B", "m", 0), 1);
        assert_eq!(h.overloads("a.B", "m", 2), 1);
        // Constructors: the class's own only.
        assert_eq!(h.overloads("a.A", "<init>", 1), 2);
        assert_eq!(h.overloads("a.B", "<init>", 1), 0);
        assert_eq!(h.overloads("x.Unknown", "m", 1), 0);
        // Their keys, each once, of the members the caller can access (not A's private
        // one as B's, nor package-private ones from another package).
        let mut keys = h
            .overload_keys("a.B", "m", 1, "a.Z", &|_| true)
            .expect("keys");
        keys.sort();
        assert_eq!(
            keys.iter().map(|k| &**k).collect::<Vec<_>>(),
            ["m(byte)", "m(char)", "m(int)", "m(long)"]
        );
        assert!(
            h.overload_keys("a.B", "<init>", 1, "a.Z", &|_| true)
                .is_some_and(|k| k.is_empty())
        );
        let mut keys = h
            .overload_keys("a.B", "m", 1, "b.Z", &|_| true)
            .expect("keys");
        keys.sort();
        assert_eq!(
            keys.iter().map(|k| &**k).collect::<Vec<_>>(),
            ["m(byte)", "m(char)"]
        );
        let mut keys = h
            .overload_keys("a.A", "m", 1, "a.A", &|_| true)
            .expect("keys");
        keys.sort();
        assert_eq!(
            keys.iter().map(|k| &**k).collect::<Vec<_>>(),
            ["m(int)", "m(short)"]
        );
        assert_eq!(
            h.overload_keys("a.A", "m", 1, "a.Z", &|_| true)
                .map(|k| k.len()),
            Some(1)
        );
        // Their work: the names and methods gone over, refused past what is given.
        let used = std::cell::Cell::new(0usize);
        let all = h.overload_keys("a.B", "m", 1, "a.Z", &|n| {
            used.set(used.get() + n);
            true
        });
        assert_eq!(all.map(|k| k.len()), Some(4));
        // Each class's name and methods: B (3 bytes, 2), A (3, 6), I (3, 2) and Object
        // (16, none: not known); and the keys of the shape, B's two (6, 7), A's (6, 8)
        // and I's (7, 7); and the supertypes queued, B's two and A's and I's one each.
        assert_eq!(used.get(), 5 + 9 + 5 + 16 + 13 + 14 + 14 + 4);
        for most in [0, 1, used.get() - 1] {
            let left = std::cell::Cell::new(most);
            let within = h.overload_keys("a.B", "m", 1, "a.Z", &|n| {
                let ok = n <= left.get();
                left.set(left.get().saturating_sub(n));
                ok
            });
            assert!(within.is_none(), "{most}");
        }
        // Assignable: by superclass or interface; arrays by element; unknown: None.
        assert_eq!(h.assignable("a.B", "a.I"), Some(true));
        assert_eq!(h.assignable("a.B", "a.A"), Some(true));
        assert_eq!(h.assignable("a.A", "a.B"), Some(false));
        assert_eq!(h.assignable("a.A", "java.lang.Object"), Some(true));
        assert_eq!(h.assignable("x.Unknown", "a.A"), None);
        assert_eq!(h.assignable("a.B[]", "a.I[]"), Some(true));
        assert_eq!(h.assignable("a.A[]", "a.B[]"), Some(false));
        assert_eq!(h.assignable("int[]", "long[]"), Some(false));
        assert_eq!(h.assignable("int[]", "int[]"), Some(true));
        assert_eq!(h.assignable("a.B[]", "java.io.Serializable"), Some(true));
        assert_eq!(h.assignable("a.B[]", "a.A"), Some(false));
        assert_eq!(h.assignable("a.B", "a.A[]"), Some(false));
    }

    #[test]
    fn super_chains() {
        // (class, ctor key, call (class, key), quiet, pure)
        type Ctor<'a> = (&'a str, &'a str, (&'a str, &'a str), bool, bool);
        let ctors: &[Ctor] = &[
            (
                "a.A",
                "<init>()",
                ("java.lang.Object", "<init>()"),
                true,
                true,
            ),
            // Counts in a static: quiet, not pure.
            ("a.B", "<init>()", ("a.A", "<init>()"), true, false),
            ("a.B", "<init>(int)", ("a.B", "<init>()"), true, true),
            ("a.C", "<init>()", ("a.B", "<init>(int)"), true, true),
            ("a.D", "<init>()", ("a.A", "<init>()"), true, true),
            ("a.E", "<init>()", ("a.D", "<init>()"), true, true),
        ];
        let mut app: HashMap<Box<str>, AppClass> = HashMap::new();
        for (cls, key, (to, to_key), quiet, pure) in ctors {
            let c = app.entry((*cls).into()).or_insert_with(|| class(&[], &[]));
            let mut list: Vec<AppCtor> = std::mem::take(&mut c.ctors).into();
            list.push(AppCtor {
                key: hash128(key),
                call: Some(((*to).into(), hash128(to_key))),
                quiet: *quiet,
                own_sets: true,
                pure: *pure,
            });
            list.sort_by_key(|c| c.key);
            c.ctors = list.into();
        }
        let h = Hierarchy {
            app,
            finalizers: Box::default(),
            clsp: std::sync::Arc::new(Classpath::default()),
            ups: Default::default(),
        };
        // Two steps up, all pure.
        assert!(h.pure_super_call("a.E", "<init>()"));
        // A pure constructor whose `this(...)` reaches one that is not, two steps up.
        assert!(h.quiet_super_call("a.C", "<init>()"));
        assert!(!h.pure_super_call("a.C", "<init>()"));
        assert!(!h.pure_super_call("a.B", "<init>(int)"));
    }
}
