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
#[derive(Clone, Copy)]
struct AppMethod {
    key: u128,
    flags: u32,
    ret: RetKind,
}

/// Return type as far as overriding cares: reference types are all alike (covariant
/// returns), primitives must match exactly.
#[derive(Clone, Copy, PartialEq, Eq)]
struct RetKind(u8);

impl RetKind {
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

struct AppClass {
    parents: Box<[Box<str>]>,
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
    clsp: std::sync::Arc<Classpath>,
}

fn package_of(name: &str) -> &str {
    name.rfind('.').map(|i| &name[..i]).unwrap_or("")
}

/// Method key `name(param,types)` in Java names.
pub fn method_key(
    dex: &DexFile,
    types: &[Box<str>],
    method_idx: u32,
) -> Option<(String, Box<str>)> {
    let m = dex.method(method_idx).ok()?;
    let p = dex.proto(m.proto).ok()?;
    let params = dex.type_list(p.parameters_off).ok()?;
    let name = dex.string(m.name).ok()?;
    let ty = |i: u32| types.get(i as usize).map(|s| &**s).unwrap_or("?");
    let mut key = String::with_capacity(name.len() + 16);
    key.push_str(&name);
    key.push('(');
    for (k, t) in params.iter().enumerate() {
        if k > 0 {
            key.push(',');
        }
        key.push_str(ty(*t));
    }
    key.push(')');
    Some((key, ty(p.return_type).into()))
}

impl Hierarchy {
    /// Builds the app hierarchy. The first definition of a class (dex load order) wins.
    pub fn build(
        dexes: &[DexFile],
        types: &[Vec<Box<str>>],
        clsp: std::sync::Arc<Classpath>,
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
                        let data = dex.class_data(def.class_data_off).ok()?;
                        let mut methods: Vec<AppMethod> = Vec::new();
                        let mut method_names: Vec<u128> = Vec::new();
                        for m in data.direct_methods.iter().chain(&data.virtual_methods) {
                            if let Some((key, ret)) = method_key(dex, types, m.method) {
                                method_names
                                    .push(hash128(&key[..key.find('(').unwrap_or(key.len())]));
                                methods.push(AppMethod {
                                    key: hash128(&key),
                                    flags: m.access_flags,
                                    ret: RetKind::of(&ret),
                                });
                            }
                        }
                        // The first definition of a key wins, as before.
                        methods.sort_by_key(|m| m.key);
                        methods.dedup_by_key(|m| m.key);
                        method_names.sort_unstable();
                        method_names.dedup();
                        Some((
                            name,
                            AppClass {
                                parents: parents.into(),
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
        Hierarchy { app, clsp }
    }

    /// Direct supertypes of `class` (superclass first), from the app or the platform;
    /// `None` if neither has it.
    pub fn parents(&self, class: &str) -> Option<&[Box<str>]> {
        match self.app.get(class) {
            Some(c) => Some(&c.parents),
            None => self.clsp.get(class).map(|c| &c.parents[..]),
        }
    }

    /// True if app class `class` declares a method called `name`.
    pub fn has_method_named(&self, class: &str, name: &str) -> bool {
        self.app
            .get(class)
            .is_some_and(|c| c.method_names.binary_search(&hash128(name)).is_ok())
    }

    /// `Some(true)` if `class` is `java.lang.Throwable` or extends it, `Some(false)` if its
    /// superclass chain is known and ends elsewhere, `None` if a class on the way is unknown.
    pub fn is_throwable(&self, class: &str) -> Option<bool> {
        let mut cur = class;
        for _ in 0..256 {
            match cur {
                "java.lang.Throwable" => return Some(true),
                "java.lang.Object" => return Some(false),
                _ => {}
            }
            let parents = match self.app.get(cur) {
                Some(c) => &c.parents[..],
                None => &self.clsp.get(cur)?.parents[..],
            };
            // Interfaces have no superclass entry here: they are never throwable.
            cur = parents.first().map(|p| &**p).unwrap_or("java.lang.Object");
        }
        None
    }

    /// Classes whose method `key` is overridden by method (`flags`, `ret`) of class `class`,
    /// and the widest access among the overridden methods. Empty when nothing is overridden.
    pub fn overridden_in<'s>(
        &'s self,
        class: &'s str,
        key: &str,
        ret: &str,
        flags: u32,
    ) -> Overrides {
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
        let mut queue: VecDeque<&'s str> = VecDeque::new();
        let mut seen: HashSet<&'s str> = HashSet::new();
        let push_parents = |q: &mut VecDeque<&'s str>, name: &str| {
            if let Some(c) = self.app.get(name) {
                q.extend(c.parents.iter().map(|p| &**p));
            } else if let Some(c) = self.clsp.get(name) {
                q.extend(c.parents.iter().map(|p| &**p));
            }
        };
        push_parents(&mut queue, class);
        while let Some(sup) = queue.pop_front() {
            if !seen.insert(sup) {
                continue;
            }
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
            push_parents(&mut queue, sup);
        }
        found
    }
}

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
}
