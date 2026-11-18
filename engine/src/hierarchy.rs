//! Class hierarchy over app classes plus the platform classpath, used for override detection.

use std::collections::{HashMap, HashSet, VecDeque};

use rayon::prelude::*;

use crate::{
    clsp::Classpath,
    codegen::flags as F,
    dex::{DexFile, NO_INDEX},
};

struct AppMethod {
    ret: Box<str>,
    flags: u32,
}

struct AppClass {
    package: Box<str>,
    parents: Vec<Box<str>>,
    methods: HashMap<Box<str>, AppMethod>,
}

pub struct Hierarchy {
    app: HashMap<Box<str>, AppClass>,
    clsp: Classpath,
}

fn package_of(name: &str) -> &str {
    name.rfind('.').map(|i| &name[..i]).unwrap_or("")
}

fn is_primitive(ty: &str) -> bool {
    matches!(ty, "boolean" | "byte" | "short" | "char" | "int" | "long" | "float" | "double" | "void")
}

/// Method key `name(param,types)` in Java names.
pub fn method_key(dex: &DexFile, types: &[Box<str>], method_idx: u32) -> Option<(String, Box<str>)> {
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
    pub fn build(dexes: &[DexFile], types: &[Vec<Box<str>>], clsp: Classpath) -> Self {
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
                        let mut methods = HashMap::new();
                        for m in data.direct_methods.iter().chain(&data.virtual_methods) {
                            if let Some((key, ret)) = method_key(dex, types, m.method) {
                                methods.entry(key.into_boxed_str()).or_insert(AppMethod { ret, flags: m.access_flags });
                            }
                        }
                        Some((name.clone(), AppClass { package: package_of(&name).into(), parents, methods }))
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

    /// True if app class `class` declares a method called `name`.
    pub fn has_method_named(&self, class: &str, name: &str) -> bool {
        self.app.get(class).is_some_and(|c| {
            c.methods.keys().any(|k| k.len() > name.len() && k.starts_with(name) && k.as_bytes()[name.len()] == b'(')
        })
    }

    /// Classes whose method `key` is overridden by method (`flags`, `ret`) of class `class`.
    /// Empty when the method overrides nothing.
    pub fn overridden_in<'s>(&'s self, class: &'s str, key: &str, ret: &str, flags: u32) -> Vec<Box<str>> {
        let mut found = Vec::new();
        if flags & (F::STATIC | F::PRIVATE | F::CONSTRUCTOR) != 0 || key.starts_with("<init>(") || key.starts_with("<clinit>(") {
            return found;
        }
        let package = package_of(class);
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
                if let Some(m) = c.methods.get(key) {
                    let visible = m.flags & F::PRIVATE == 0
                        && (m.flags & (F::PUBLIC | F::PROTECTED) != 0 || &*c.package == package);
                    let ret_ok = &*m.ret == ret || (!is_primitive(&m.ret) && !is_primitive(ret));
                    if m.flags & F::STATIC == 0 && visible && ret_ok {
                        found.push(sup.into());
                    }
                }
            } else if let Some(c) = self.clsp.get(sup) {
                if c.methods.contains(key) {
                    found.push(sup.into());
                }
            }
            push_parents(&mut queue, sup);
        }
        found
    }
}
