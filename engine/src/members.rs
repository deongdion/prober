//! Valid, unique names for fields and methods of app classes.
//!
//! Dex allows names Java does not: invalid identifiers, several fields with one name, and
//! methods that differ only by return type. Each class keeps valid unique names as they
//! are; the rest get aliases. Aliases follow overrides: a method overriding a renamed app
//! method takes the same alias. References resolve to the declaring class through the
//! superclass chain and interfaces, so a reference prints the same name as its declaration.

use std::collections::{HashMap, HashSet};

use rayon::prelude::*;

use crate::{
    codegen::flags as F,
    dex::{DexFile, NO_INDEX},
    rename::{clean, is_valid_identifier},
};

struct Member {
    name: Box<str>,
    /// Field type, or method descriptor `(params)ret`, in raw Java names.
    sig: Box<str>,
    /// Method parameter part `(params)`; empty for fields.
    params_len: usize,
    flags: u32,
}

struct ClassMembers {
    parents: Vec<Box<str>>,
    fields: Vec<Member>,
    methods: Vec<Member>,
}

#[derive(Default)]
pub struct MemberNames {
    /// `class \0 name \0 sig` -> alias, for renamed members only.
    fields: HashMap<String, Box<str>>,
    methods: HashMap<String, Box<str>>,
    /// Names that were renamed somewhere; references with other names skip resolution.
    renamed_field_names: HashSet<Box<str>>,
    renamed_method_names: HashSet<Box<str>>,
    /// Declared members with a renamed name: `class \0 name \0 sig`.
    declared: HashSet<String>,
    parents: HashMap<Box<str>, Vec<Box<str>>>,
    pub renamed_fields: u64,
    pub renamed_methods: u64,
}

fn key(class: &str, name: &str, sig: &str) -> String {
    let mut k = String::with_capacity(class.len() + name.len() + sig.len() + 2);
    k.push_str(class);
    k.push('\0');
    k.push_str(name);
    k.push('\0');
    k.push_str(sig);
    k
}

/// Alias for an invalid member name: identifier characters only, `prefix` if needed.
fn fix_member(name: &str, prefix: char) -> String {
    let c = clean(name);
    if is_valid_identifier(&c) && !c.starts_with('$') {
        c
    } else {
        format!("{prefix}{c}")
    }
}

fn method_sig(dex: &DexFile, types: &[Box<str>], method_idx: u32) -> Option<(Box<str>, String, usize)> {
    let m = dex.method(method_idx).ok()?;
    let p = dex.proto(m.proto).ok()?;
    let params = dex.type_list(p.parameters_off).ok()?;
    let ty = |i: u32| types.get(i as usize).map(|s| &**s).unwrap_or("?");
    let mut sig = String::from("(");
    for (k, t) in params.iter().enumerate() {
        if k > 0 {
            sig.push(',');
        }
        sig.push_str(ty(*t));
    }
    sig.push(')');
    let params_len = sig.len();
    sig.push_str(ty(p.return_type));
    Some((dex.string(m.name).ok()?.into(), sig, params_len))
}

impl MemberNames {
    /// Plans member names. `first` lists each app class once: raw name, dex index, class_def index.
    pub fn plan(dexes: &[DexFile], types: &[Vec<Box<str>>], first: &[(&str, usize, u32)]) -> Self {
        let classes: HashMap<&str, ClassMembers> = first
            .par_iter()
            .filter_map(|&(raw, di, d)| {
                let dex = &dexes[di];
                let types = &types[di];
                let ty = |i: u32| types.get(i as usize).cloned().unwrap_or_else(|| "?".into());
                let def = dex.class_def(d).ok()?;
                let mut parents = Vec::new();
                if def.superclass != NO_INDEX {
                    parents.push(ty(def.superclass));
                }
                parents.extend(dex.type_list(def.interfaces_off).ok()?.into_iter().map(ty));
                let data = dex.class_data(def.class_data_off).ok()?;
                let fields = data
                    .static_fields
                    .iter()
                    .chain(&data.instance_fields)
                    .filter_map(|f| {
                        let fid = dex.field(f.field).ok()?;
                        Some(Member {
                            name: dex.string(fid.name).ok()?.into(),
                            sig: ty(fid.type_),
                            params_len: 0,
                            flags: f.access_flags,
                        })
                    })
                    .collect();
                let methods = data
                    .direct_methods
                    .iter()
                    .chain(&data.virtual_methods)
                    .filter_map(|m| {
                        let (name, sig, params_len) = method_sig(dex, types, m.method)?;
                        Some(Member { name, sig: sig.into(), params_len, flags: m.access_flags })
                    })
                    .collect();
                Some((raw, ClassMembers { parents, fields, methods }))
            })
            .collect();

        let mut names = MemberNames::default();
        for (raw, c) in &classes {
            names.parents.insert((*raw).into(), c.parents.clone());
        }
        let mut done: HashSet<&str> = HashSet::new();
        for &(raw, _, _) in first {
            names.plan_class(raw, &classes, &mut done);
        }
        for (raw, c) in &classes {
            for f in &c.fields {
                if names.renamed_field_names.contains(&f.name) {
                    names.declared.insert(key(raw, &f.name, &f.sig));
                }
            }
            for m in &c.methods {
                if names.renamed_method_names.contains(&m.name) {
                    names.declared.insert(key(raw, &m.name, &m.sig));
                }
            }
        }
        names
    }

    fn plan_class<'c>(&mut self, raw: &'c str, classes: &'c HashMap<&'c str, ClassMembers>, done: &mut HashSet<&'c str>) {
        let Some((&raw, c)) = classes.get_key_value(raw) else { return };
        if !done.insert(raw) {
            return;
        }
        // Supertypes first, so overrides can take their aliases.
        for p in &c.parents {
            self.plan_class(p, classes, done);
        }

        // Fields: valid unique names stay; others avoid every kept name.
        let mut seen: HashSet<String> = HashSet::new();
        let mut keep = vec![false; c.fields.len()];
        for (i, f) in c.fields.iter().enumerate() {
            if is_valid_identifier(&f.name) && seen.insert(f.name.to_string()) {
                keep[i] = true;
            }
        }
        for (i, f) in c.fields.iter().enumerate() {
            if keep[i] {
                continue;
            }
            let base = if is_valid_identifier(&f.name) { f.name.to_string() } else { fix_member(&f.name, 'f') };
            let mut cand = base.clone();
            let mut n = 1;
            while seen.contains(&cand) {
                cand = format!("{base}_{n}");
                n += 1;
            }
            seen.insert(cand.clone());
            self.fields.insert(key(raw, &f.name, &f.sig), cand.into_boxed_str());
            self.renamed_field_names.insert(f.name.clone());
            self.renamed_fields += 1;
        }

        // Methods: Java distinguishes name + parameter types only.
        let is_special = |m: &Member| &*m.name == "<init>" || &*m.name == "<clinit>";
        let mut seen: HashSet<String> = HashSet::new();
        let mut alias: Vec<Option<String>> = vec![None; c.methods.len()];
        let mut keep = vec![false; c.methods.len()];
        // Inherited aliases win.
        for (i, m) in c.methods.iter().enumerate() {
            if is_special(m) || m.flags & (F::STATIC | F::PRIVATE) != 0 {
                continue;
            }
            if let Some(a) = self.inherited_method_alias(raw, &m.name, &m.sig) {
                let jkey = format!("{a}{}", &m.sig[..m.params_len]);
                if seen.insert(jkey) {
                    alias[i] = Some(a.to_string());
                }
            }
        }
        // Then valid names: non-synthetic methods before synthetic ones (bridges get renamed).
        for synthetic_pass in [false, true] {
            for (i, m) in c.methods.iter().enumerate() {
                if alias[i].is_some() || keep[i] || (m.flags & F::SYNTHETIC != 0) != synthetic_pass {
                    continue;
                }
                if is_special(m) {
                    keep[i] = true;
                    continue;
                }
                if is_valid_identifier(&m.name) && seen.insert(format!("{}{}", m.name, &m.sig[..m.params_len])) {
                    keep[i] = true;
                }
            }
        }
        for (i, m) in c.methods.iter().enumerate() {
            if keep[i] {
                continue;
            }
            let chosen = match alias[i].take() {
                Some(a) => a,
                None => {
                    let base = if is_valid_identifier(&m.name) { m.name.to_string() } else { fix_member(&m.name, 'm') };
                    let mut cand = base.clone();
                    let mut n = 1;
                    while seen.contains(&format!("{cand}{}", &m.sig[..m.params_len])) {
                        cand = format!("{base}_{n}");
                        n += 1;
                    }
                    seen.insert(format!("{cand}{}", &m.sig[..m.params_len]));
                    cand
                }
            };
            if chosen != *m.name {
                self.methods.insert(key(raw, &m.name, &m.sig), chosen.into_boxed_str());
                self.renamed_method_names.insert(m.name.clone());
                self.renamed_methods += 1;
            }
        }
    }

    /// Alias of a renamed method with the same name and descriptor in an app supertype.
    fn inherited_method_alias(&self, class: &str, name: &str, sig: &str) -> Option<&str> {
        if !self.renamed_method_names.contains(name) {
            return None;
        }
        let mut stack: Vec<&str> = self.parents.get(class).map(|v| v.iter().map(|s| &**s).collect()).unwrap_or_default();
        let mut seen = HashSet::new();
        while let Some(p) = stack.pop() {
            if !seen.insert(p) {
                continue;
            }
            if let Some(a) = self.methods.get(&key(p, name, sig)) {
                return Some(a);
            }
            if let Some(ps) = self.parents.get(p) {
                stack.extend(ps.iter().map(|s| &**s));
            }
        }
        None
    }

    /// Output name of field `name: ty` referenced through `class`.
    pub fn field<'a>(&'a self, class: &str, name: &'a str, ty: &str) -> &'a str {
        self.resolve(&self.fields, &self.renamed_field_names, class, name, ty).unwrap_or(name)
    }

    /// Output name of method `name sig` referenced through `class`.
    pub fn method<'a>(&'a self, class: &str, name: &'a str, sig: &str) -> &'a str {
        self.resolve(&self.methods, &self.renamed_method_names, class, name, sig).unwrap_or(name)
    }

    fn resolve<'a>(
        &'a self,
        table: &'a HashMap<String, Box<str>>,
        renamed: &HashSet<Box<str>>,
        class: &str,
        name: &str,
        sig: &str,
    ) -> Option<&'a str> {
        if !renamed.contains(name) {
            return None;
        }
        let mut queue = std::collections::VecDeque::from([class.to_string()]);
        let mut seen = HashSet::new();
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c.clone()) {
                continue;
            }
            let k = key(&c, name, sig);
            if self.declared.contains(&k) {
                return table.get(&k).map(|s| &**s);
            }
            if let Some(ps) = self.parents.get(c.as_str()) {
                queue.extend(ps.iter().map(|p| p.to_string()));
            }
        }
        None
    }
}

/// Method descriptor `(params)ret` in raw Java names, as used by [`MemberNames::method`].
pub fn method_descriptor(dex: &DexFile, types: &[Box<str>], method_idx: u32) -> Option<String> {
    method_sig(dex, types, method_idx).map(|(_, sig, _)| sig)
}
