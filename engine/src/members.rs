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
    /// For a bridge method: the descriptor of the method of the same name it calls in its
    /// class (the method it stands for).
    bridge: Option<Box<str>>,
}

struct ClassMembers {
    parents: Vec<Box<str>>,
    fields: Vec<Member>,
    methods: Vec<Member>,
}

/// Preferred names for members: original names from a mapping file, and readable
/// aliases for short names.
#[derive(Default, Clone, Copy)]
pub struct Hints<'a> {
    pub mapping: Option<&'a crate::mapping::Mapping>,
    pub deobf: Option<crate::mapping::Deobf>,
    /// Platform classes: a method that overrides one of theirs keeps its name.
    pub library: Option<&'a crate::clsp::Classpath>,
    /// Field names recovered from code (Kotlin data-class `toString`), keyed like
    /// `Mapping::fields`; used only for short or invalid names.
    pub recovered_fields: Option<&'a HashMap<(String, String, String), String>>,
}

impl Hints<'_> {
    fn field(&self, class: &str, f: &Member) -> Option<String> {
        if let Some(m) = self.mapping
            && let Some(n) =
                m.fields
                    .get(&(class.to_string(), f.name.to_string(), f.sig.to_string()))
            && *n != *f.name
        {
            return Some(n.clone());
        }
        let weak = f.name.chars().count() < 3 || !is_valid_identifier(&f.name);
        if weak
            && let Some(r) = self.recovered_fields
            && let Some(n) = r.get(&(class.to_string(), f.name.to_string(), f.sig.to_string()))
            && *n != *f.name
        {
            return Some(n.clone());
        }
        None
    }

    fn method(&self, class: &str, m: &Member) -> Option<String> {
        if let Some(map) = self.mapping
            && let Some(n) =
                map.methods
                    .get(&(class.to_string(), m.name.to_string(), m.sig.to_string()))
            && *n != *m.name
        {
            return Some(n.clone());
        }
        None
    }

    /// `deobf` renames a short field unless a mapping file names it (even unchanged) or it
    /// belongs to an Android `R` class.
    fn deobf_field(&self, class: &str, f: &Member) -> bool {
        self.deobf.is_some_and(|d| d.wants(&f.name))
            && !crate::rename::is_r_class(class)
            && !self.mapping.is_some_and(|m| {
                m.fields
                    .contains_key(&(class.to_string(), f.name.to_string(), f.sig.to_string()))
            })
    }

    fn deobf_method(&self, class: &str, m: &Member) -> bool {
        self.deobf.is_some_and(|d| d.wants(&m.name))
            && !self.mapping.is_some_and(|map| {
                map.methods.contains_key(&(
                    class.to_string(),
                    m.name.to_string(),
                    m.sig.to_string(),
                ))
            })
    }

    fn any(&self, class: &str, c: &ClassMembers) -> bool {
        if self.mapping.is_none() && self.deobf.is_none() && self.recovered_fields.is_none() {
            return false;
        }
        let special = |m: &Member| &*m.name == "<init>" || &*m.name == "<clinit>";
        c.fields
            .iter()
            .any(|f| self.field(class, f).is_some() || self.deobf_field(class, f))
            || c.methods.iter().any(|m| {
                !special(m) && (self.method(class, m).is_some() || self.deobf_method(class, m))
            })
    }
}

#[derive(Default)]
pub struct MemberNames {
    /// Counter for `--deobf` aliases.
    deobf_counter: u32,
    /// `class \0 name \0 sig` -> alias, for renamed members only.
    fields: HashMap<String, Box<str>>,
    methods: HashMap<String, Box<str>>,
    /// Names that were renamed somewhere; references with other names skip resolution.
    renamed_field_names: HashSet<Box<str>>,
    renamed_method_names: HashSet<Box<str>>,
    /// Declared members with a renamed name: `class \0 name \0 sig`.
    declared: HashSet<String>,
    /// Override groups of the planned classes: methods (`class \0 name \0 sig`) that
    /// override each other share one name.
    groups: Groups,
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

fn method_sig(
    dex: &DexFile,
    types: &[Box<str>],
    method_idx: u32,
) -> Option<(Box<str>, String, usize)> {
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

/// Descriptor of the method named `name` of class type `class` that the code at
/// `code_off` invokes (the target of a bridge method).
fn bridge_target(
    dex: &DexFile,
    types: &[Box<str>],
    code_off: u32,
    class: u32,
    name: &str,
    own_sig: &str,
) -> Option<Box<str>> {
    if code_off == 0 {
        return None;
    }
    let code = dex.code_item(code_off).ok()?;
    let params = own_sig
        .split(')')
        .next()
        .map(|p| p.matches(',').count() + usize::from(p.len() > 1));
    for item in code.insns.iter() {
        let Ok(crate::dex::insn::Item::Insn(insn)) = item else {
            return None;
        };
        // invoke-virtual/super/direct/interface and their /range forms.
        // The target is in the class or a superclass, with as many parameters.
        if matches!(insn.opcode, 0x6e..=0x72 | 0x74..=0x78)
            && let Ok(m) = dex.method(insn.index)
            && (m.class == class || insn.opcode == 0x6f || insn.opcode == 0x75)
            && dex.string(m.name).ok()?.as_ref() == name
            && let Some((_, sig, _)) = method_sig(dex, types, insn.index)
            && params
                == sig
                    .split(')')
                    .next()
                    .map(|p| p.matches(',').count() + usize::from(p.len() > 1))
        {
            return Some(sig.into());
        }
    }
    None
}

/// Members of one class, read from its dex. `None` if the class data is unreadable.
fn read_class(dex: &DexFile, types: &[Box<str>], d: u32) -> Option<ClassMembers> {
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
                bridge: None,
            })
        })
        .collect();
    let methods = data
        .direct_methods
        .iter()
        .chain(&data.virtual_methods)
        .filter_map(|m| {
            let (name, sig, params_len) = method_sig(dex, types, m.method)?;
            let bridge = (m.access_flags & F::BRIDGE != 0)
                .then(|| bridge_target(dex, types, m.code_off, def.class, &name, &sig))
                .flatten();
            Some(Member {
                name,
                sig: sig.into(),
                params_len,
                flags: m.access_flags,
                bridge,
            })
        })
        .collect();
    Some(ClassMembers {
        parents,
        fields,
        methods,
    })
}

impl ClassMembers {
    /// True if a member needs a new name even without inherited aliases: an invalid name,
    /// two fields with one name, or two methods with one Java key (name and parameters).
    fn locally_dirty(&self) -> bool {
        let mut seen = HashSet::new();
        if self
            .fields
            .iter()
            .any(|f| !is_valid_identifier(&f.name) || !seen.insert(&*f.name))
        {
            return true;
        }
        let mut seen = HashSet::new();
        self.methods.iter().any(|m| {
            let special = &*m.name == "<init>" || &*m.name == "<clinit>";
            !special
                && (!is_valid_identifier(&m.name)
                    || !seen.insert((&*m.name, &m.sig[..m.params_len])))
        })
    }
}

impl MemberNames {
    /// Plans member names. `first` lists each app class once: raw name, dex index, class_def index.
    ///
    /// Only classes that rename something locally, and their subtypes (which may inherit an
    /// alias), are planned in full; every other class keeps all its names, so its members
    /// are never held in memory together.
    pub fn plan(dexes: &[DexFile], types: &[Vec<Box<str>>], first: &[(&str, usize, u32)]) -> Self {
        Self::plan_with(dexes, types, first, Hints::default())
    }

    /// Like [`plan`](Self::plan), preferring the names given by `hints`.
    pub fn plan_with(
        dexes: &[DexFile],
        types: &[Vec<Box<str>>],
        first: &[(&str, usize, u32)],
        hints: Hints,
    ) -> Self {
        let scanned: Vec<Option<(Vec<Box<str>>, bool)>> = first
            .par_iter()
            .map(|&(raw, di, d)| {
                let c = read_class(&dexes[di], &types[di], d)?;
                let dirty = c.locally_dirty() || hints.any(raw, &c);
                Some((c.parents, dirty))
            })
            .collect();
        let mut names = MemberNames::default();
        let mut children: HashMap<Box<str>, Vec<&str>> = HashMap::new();
        let mut pending: Vec<&str> = Vec::new();
        for (&(raw, _, _), s) in first.iter().zip(scanned) {
            let Some((parents, dirty)) = s else { continue };
            for p in &parents {
                children.entry(p.clone()).or_default().push(raw);
            }
            names.parents.insert(raw.into(), parents);
            if dirty {
                pending.push(raw);
            }
        }
        // Dirty classes and everything below them, plus their app supertypes (whose
        // methods they may override, and which then share names with them).
        let mut needed: HashSet<&str> = HashSet::new();
        while let Some(c) = pending.pop() {
            if needed.insert(c) {
                pending.extend(children.get(c).into_iter().flatten().copied());
            }
        }
        let app: HashSet<&str> = first.iter().map(|f| f.0).collect();
        let mut up: Vec<&str> = needed.iter().copied().collect();
        while let Some(c) = up.pop() {
            for p in names.parents.get(c).into_iter().flatten() {
                if let Some(&r) = app.get(&**p)
                    && needed.insert(r)
                {
                    up.push(r);
                }
            }
        }
        let at: HashMap<&str, (usize, u32)> =
            first.iter().map(|&(r, di, d)| (r, (di, d))).collect();
        let classes: HashMap<&str, ClassMembers> = needed
            .par_iter()
            .filter_map(|&raw| {
                let (di, d) = at[raw];
                Some((raw, read_class(&dexes[di], &types[di], d)?))
            })
            .collect();
        // Without a mapping or `deobf`, only invalid names and names that clash within a
        // class (methods differing only in return type) are renamed: only their groups
        // matter.
        let all = hints.deobf.is_some() || hints.mapping.is_some();
        names.groups = Groups::build(&classes, &names.parents, hints.library, all);
        let mut done: HashSet<&str> = HashSet::new();
        for &(raw, _, _) in first {
            names.plan_class(raw, &classes, &mut done, &hints);
        }
        names.groups = Groups::default();
        drop(classes);
        if names.renamed_field_names.is_empty() && names.renamed_method_names.is_empty() {
            return names;
        }
        // Declarations of renamed names anywhere, for reference resolution.
        let declared: Vec<String> = first
            .par_iter()
            .flat_map_iter(|&(raw, di, d)| {
                let c = read_class(&dexes[di], &types[di], d);
                let mut out = Vec::new();
                if let Some(c) = c {
                    for f in &c.fields {
                        if names.renamed_field_names.contains(&f.name) {
                            out.push(key(raw, &f.name, &f.sig));
                        }
                    }
                    for m in &c.methods {
                        if names.renamed_method_names.contains(&m.name) {
                            out.push(key(raw, &m.name, &m.sig));
                        }
                    }
                }
                out
            })
            .collect();
        names.declared.extend(declared);
        names
    }

    fn plan_class<'c>(
        &mut self,
        raw: &'c str,
        classes: &'c HashMap<&'c str, ClassMembers>,
        done: &mut HashSet<&'c str>,
        hints: &Hints,
    ) {
        let Some((&raw, c)) = classes.get_key_value(raw) else {
            return;
        };
        if !done.insert(raw) {
            return;
        }
        // Supertypes first, so overrides can take their aliases.
        for p in &c.parents {
            self.plan_class(p, classes, done, hints);
        }

        // Fields: valid unique names without a hint stay; others avoid every kept name.
        let mut seen: HashSet<String> = HashSet::new();
        let mut keep = vec![false; c.fields.len()];
        let field_hint: Vec<Option<String>> = c
            .fields
            .iter()
            .map(|f| {
                hints
                    .field(raw, f)
                    .filter(|h| is_valid_identifier(h))
                    .or_else(|| {
                        hints.deobf_field(raw, f).then(|| {
                            self.deobf_counter += 1;
                            format!("f{}{}", self.deobf_counter, clean(&f.name))
                        })
                    })
            })
            .collect();
        for (i, f) in c.fields.iter().enumerate() {
            if field_hint[i].is_none()
                && is_valid_identifier(&f.name)
                && seen.insert(f.name.to_string())
            {
                keep[i] = true;
            }
        }
        for (i, f) in c.fields.iter().enumerate() {
            if keep[i] {
                continue;
            }
            let base = if let Some(h) = &field_hint[i] {
                h.clone()
            } else if is_valid_identifier(&f.name) {
                f.name.to_string()
            } else {
                fix_member(&f.name, 'f')
            };
            let mut cand = base.clone();
            let mut n = 1;
            while seen.contains(&cand) {
                cand = format!("{base}_{n}");
                n += 1;
            }
            seen.insert(cand.clone());
            self.fields
                .insert(key(raw, &f.name, &f.sig), cand.into_boxed_str());
            self.renamed_field_names.insert(f.name.clone());
            self.renamed_fields += 1;
        }

        // Methods: Java distinguishes name + parameter types only.
        let is_special = |m: &Member| &*m.name == "<init>" || &*m.name == "<clinit>";
        let mut seen: HashSet<String> = HashSet::new();
        let mut alias: Vec<Option<String>> = vec![None; c.methods.len()];
        let mut keep = vec![false; c.methods.len()];
        let group: Vec<Option<usize>> = c
            .methods
            .iter()
            .map(|m| self.groups.find(&key(raw, &m.name, &m.sig)))
            .collect();
        // A name already chosen for the override group wins; non-synthetic methods first,
        // so a bridge with the same Java key is the one renamed.
        let order: Vec<usize> = (0..c.methods.len())
            .filter(|&i| c.methods[i].flags & F::SYNTHETIC == 0)
            .chain((0..c.methods.len()).filter(|&i| c.methods[i].flags & F::SYNTHETIC != 0))
            .collect();
        for &i in &order {
            let m = &c.methods[i];
            if let Some(g) = group[i]
                && let Some(a) = self.groups.name[g].clone()
            {
                let jkey = format!("{a}{}", &m.sig[..m.params_len]);
                if seen.insert(jkey) {
                    if a == *m.name {
                        keep[i] = true;
                    } else {
                        alias[i] = Some(a);
                    }
                }
            }
        }
        // Hinted names, for methods without a group name. Methods that override a platform
        // method keep their name.
        let mut method_hint: Vec<Option<String>> = vec![None; c.methods.len()];
        for (i, m) in c.methods.iter().enumerate() {
            if alias[i].is_some() || keep[i] || is_special(m) {
                continue;
            }
            let bound = group[i].is_some_and(|g| self.groups.library[g]);
            if bound {
                continue;
            }
            method_hint[i] = hints
                .method(raw, m)
                .filter(|h| is_valid_identifier(h))
                .or_else(|| {
                    hints.deobf_method(raw, m).then(|| {
                        self.deobf_counter += 1;
                        format!("m{}{}", self.deobf_counter, clean(&m.name))
                    })
                });
        }
        // Then valid names: non-synthetic methods before synthetic ones (bridges get renamed).
        for synthetic_pass in [false, true] {
            for (i, m) in c.methods.iter().enumerate() {
                if alias[i].is_some() || keep[i] || (m.flags & F::SYNTHETIC != 0) != synthetic_pass
                {
                    continue;
                }
                if is_special(m) {
                    keep[i] = true;
                    continue;
                }
                if method_hint[i].is_none()
                    && is_valid_identifier(&m.name)
                    && seen.insert(format!("{}{}", m.name, &m.sig[..m.params_len]))
                {
                    keep[i] = true;
                }
            }
        }
        // Kept names fix the name of their group first, so that a renamed bridge in the
        // group does not.
        for (i, m) in c.methods.iter().enumerate() {
            if keep[i]
                && let Some(g) = group[i]
                && self.groups.name[g].is_none()
            {
                self.groups.name[g] = Some(m.name.to_string());
            }
        }
        for (i, m) in c.methods.iter().enumerate() {
            if keep[i] {
                continue;
            }
            // A synthetic method renamed only to avoid a clash does not name its group.
            let mut suffixed = false;
            let chosen = match alias[i].take() {
                Some(a) => a,
                None => {
                    let base = if let Some(h) = method_hint[i].take() {
                        h
                    } else if is_valid_identifier(&m.name) {
                        m.name.to_string()
                    } else {
                        fix_member(&m.name, 'm')
                    };
                    let mut cand = base.clone();
                    let mut n = 1;
                    while seen.contains(&format!("{cand}{}", &m.sig[..m.params_len])) {
                        cand = format!("{base}_{n}");
                        n += 1;
                        suffixed = true;
                    }
                    seen.insert(format!("{cand}{}", &m.sig[..m.params_len]));
                    cand
                }
            };
            if let Some(g) = group[i]
                && self.groups.name[g].is_none()
                && !(suffixed && m.flags & F::SYNTHETIC != 0)
            {
                self.groups.name[g] = Some(chosen.clone());
            }
            if chosen != *m.name {
                self.methods
                    .insert(key(raw, &m.name, &m.sig), chosen.into_boxed_str());
                self.renamed_method_names.insert(m.name.clone());
                self.renamed_methods += 1;
            }
        }
    }

    /// Output name of field `name: ty` referenced through `class`.
    pub fn field<'a>(&'a self, class: &str, name: &'a str, ty: &str) -> &'a str {
        self.resolve(&self.fields, &self.renamed_field_names, class, name, ty)
            .unwrap_or(name)
    }

    /// Output name of method `name sig` referenced through `class`.
    pub fn method<'a>(&'a self, class: &str, name: &'a str, sig: &str) -> &'a str {
        self.resolve(&self.methods, &self.renamed_method_names, class, name, sig)
            .unwrap_or(name)
    }

    /// Like [`method`](Self::method); `sig` is computed only for names renamed somewhere.
    pub fn method_lazy<'a>(
        &'a self,
        class: &str,
        name: &'a str,
        sig: impl FnOnce() -> String,
    ) -> &'a str {
        if !self.renamed_method_names.contains(name) {
            return name;
        }
        self.method(class, name, &sig())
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

/// Override groups: overridable methods (not static, private or constructors) of the
/// planned classes, joined with the methods of the same name and descriptor in their app
/// supertypes. A group that also overrides a platform method (or a method of a supertype
/// that is neither an app class nor known) is `library`: its name cannot change.
#[derive(Default)]
struct Groups {
    index: HashMap<String, usize>,
    parent: Vec<usize>,
    /// Per root: the name chosen for the group, once a member is planned.
    name: Vec<Option<String>>,
    library: Vec<bool>,
}

impl Groups {
    fn root(&self, mut i: usize) -> usize {
        while self.parent[i] != i {
            i = self.parent[i];
        }
        i
    }

    fn find(&self, k: &str) -> Option<usize> {
        self.index.get(k).map(|&i| self.root(i))
    }

    fn id(&mut self, k: String) -> usize {
        let next = self.parent.len();
        let i = *self.index.entry(k).or_insert(next);
        if i == next {
            self.parent.push(i);
            self.library.push(false);
            self.name.push(None);
        }
        i
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.root(a), self.root(b));
        if ra != rb {
            self.parent[rb] = ra;
            self.library[ra] |= self.library[rb];
        }
    }

    fn build(
        classes: &HashMap<&str, ClassMembers>,
        parents: &HashMap<Box<str>, Vec<Box<str>>>,
        library: Option<&crate::clsp::Classpath>,
        all: bool,
    ) -> Self {
        let mut g = Groups::default();
        let mut clashing: HashSet<&str> = HashSet::new();
        if !all {
            for c in classes.values() {
                let mut seen = HashSet::new();
                for m in &c.methods {
                    if !is_valid_identifier(&m.name)
                        || !seen.insert((&*m.name, &m.sig[..m.params_len]))
                    {
                        clashing.insert(&m.name);
                    }
                }
            }
        }
        let overridable = |m: &Member| {
            m.flags & (F::STATIC | F::PRIVATE) == 0
                && &*m.name != "<init>"
                && &*m.name != "<clinit>"
                && (all || clashing.contains(&*m.name))
        };
        // Stable order for deterministic group roots.
        let mut order: Vec<&str> = classes.keys().copied().collect();
        order.sort_unstable();
        for raw in order {
            let c = &classes[raw];
            if !c.methods.iter().any(&overridable) {
                continue;
            }
            // Every supertype: app classes, and platform or unknown ones.
            let mut app: Vec<&str> = Vec::new();
            let mut lib: Vec<&str> = Vec::new();
            let mut unknown = false;
            let mut stack: Vec<&str> = c.parents.iter().map(|p| &**p).collect();
            let mut seen: HashSet<&str> = HashSet::new();
            while let Some(p) = stack.pop() {
                if !seen.insert(p) {
                    continue;
                }
                if let Some(ps) = parents.get(p) {
                    app.push(p);
                    stack.extend(ps.iter().map(|s| &**s));
                } else if let Some(lc) = library.and_then(|l| l.get(p)) {
                    lib.push(p);
                    stack.extend(lc.parents.iter().map(|s| &**s));
                } else if p != "java.lang.Object" {
                    unknown = true;
                }
            }
            // Every overridable method visible in this class, declared here or inherited:
            // methods with one name and descriptor must keep one name (also when two
            // unrelated supertypes meet here, such as a superclass and an interface).
            let mut visible: HashMap<(&str, &str), usize> = HashMap::new();
            let owners = std::iter::once(raw).chain(app.iter().copied());
            for owner in owners {
                let Some(oc) = classes.get(owner) else {
                    continue;
                };
                for x in oc.methods.iter().filter(|m| overridable(m)) {
                    let id = g.id(key(owner, &x.name, &x.sig));
                    match visible.get(&(&*x.name, &*x.sig)) {
                        Some(&first) => g.union(first, id),
                        None => {
                            visible.insert((&x.name, &x.sig), id);
                        }
                    }
                }
            }
            // A bridge stands for the method it calls (declared here or inherited): one
            // name for both.
            for m in c.methods.iter().filter(|m| overridable(m)) {
                if let Some(t) = &m.bridge
                    && let Some(&target) = visible.get(&(&*m.name, &**t))
                {
                    let me = g.id(key(raw, &m.name, &m.sig));
                    g.union(me, target);
                }
            }
            // A visible method that a platform supertype of this class declares overrides
            // it here: its group keeps its name.
            for (&(name, sig), &me) in &visible {
                let params = sig.find(')').map_or(sig, |i| &sig[..=i]);
                let jkey = format!("{name}{params}");
                let in_library = unknown
                    || lib.iter().any(|l| {
                        library
                            .and_then(|lb| lb.get(l))
                            .is_some_and(|lc| lc.methods.contains_key(jkey.as_str()))
                    })
                    || (library.is_some()
                        && library
                            .and_then(|lb| lb.get("java.lang.Object"))
                            .is_some_and(|o| o.methods.contains_key(jkey.as_str())));
                if in_library {
                    let r = g.root(me);
                    g.library[r] = true;
                }
            }
        }
        g
    }
}

/// Method descriptor `(params)ret` in raw Java names, as used by [`MemberNames::method`].
pub fn method_descriptor(dex: &DexFile, types: &[Box<str>], method_idx: u32) -> Option<String> {
    method_sig(dex, types, method_idx).map(|(_, sig, _)| sig)
}
