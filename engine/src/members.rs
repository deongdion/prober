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
    /// class (the method it stands for); empty if it passes its parameters to another
    /// method, `None` if it calls none (its body was inlined).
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
    /// Names enum constants are made with where their fields are named otherwise, keyed
    /// like `Mapping::fields` (an obfuscated build renames fields, not the strings).
    pub enum_names: Option<&'a HashMap<(String, String, String), String>>,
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
        // A mapping file naming the field (even unchanged) wins.
        let key = (class.to_string(), f.name.to_string(), f.sig.to_string());
        if let Some(r) = self.enum_names
            && !self.mapping.is_some_and(|m| m.fields.contains_key(&key))
            && let Some(n) = r.get(&key)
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
        if self.mapping.is_none()
            && self.deobf.is_none()
            && self.recovered_fields.is_none()
            && self.enum_names.is_none()
        {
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
    /// Declared renamed methods without parameters (annotation elements), by
    /// `class \0 name`: their return types and aliases, sorted by return type.
    nullary: HashMap<String, Vec<Nullary>>,
    /// Override groups of the planned classes: methods (`class \0 name \0 sig`) that
    /// override each other share one name.
    groups: Groups,
    parents: HashMap<Box<str>, Vec<Box<str>>>,
    pub renamed_fields: u64,
    pub renamed_methods: u64,
}

/// Return type and output name of a method without parameters.
type Nullary = (Box<str>, Box<str>);

/// What the encoding of an annotation value tells of its type.
pub enum ValueType<'a> {
    /// Nothing (method handles, method types, ...).
    Unknown,
    /// `null`: any type but a primitive.
    Null,
    /// This type, as the planner names types (`int`, `java.lang.String`, `a.B[]`).
    Exact(std::borrow::Cow<'a, str>),
    /// Some array type (an empty array, or one whose elements tell nothing).
    Array,
}

impl ValueType<'_> {
    /// True if a method returning `ret` may hold this value.
    pub fn accepts(&self, ret: &str) -> bool {
        match self {
            ValueType::Unknown => false,
            ValueType::Null => !matches!(
                ret,
                "boolean"
                    | "byte"
                    | "char"
                    | "short"
                    | "int"
                    | "long"
                    | "float"
                    | "double"
                    | "void"
            ),
            ValueType::Exact(t) => t == ret,
            ValueType::Array => ret.ends_with("[]"),
        }
    }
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
) -> Option<Box<str>> {
    if code_off == 0 {
        return None;
    }
    let code = dex.code_item(code_off).ok()?;
    let params = code.registers.checked_sub(code.ins)? as u32..code.registers as u32;
    for item in code.insns.iter() {
        let Ok(crate::dex::insn::Item::Insn(insn)) = item else {
            return None;
        };
        // invoke-virtual/super/direct/interface and their /range forms, passing the
        // bridge's own `this` and parameters in order: a method of the same name in the
        // class (or a superclass, through invoke-super).
        if !matches!(insn.opcode, 0x6e..=0x70 | 0x72 | 0x74..=0x76 | 0x78) {
            continue;
        }
        let args: Vec<u32> = match insn.range {
            Some((first, n)) => (first..first + n as u32).collect(),
            None => insn.regs().to_vec(),
        };
        if !args.iter().copied().eq(params.clone()) {
            continue;
        }
        let m = dex.method(insn.index).ok()?;
        if (m.class == class || matches!(insn.opcode, 0x6f | 0x75))
            && dex.string(m.name).ok()?.as_ref() == name
        {
            return method_sig(dex, types, insn.index).map(|(_, sig, _)| sig.into());
        }
        // Another method: the bridge stands for none of its class.
        return Some("".into());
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
    // An interface named again adds nothing.
    each_once(&mut parents);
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
                .then(|| bridge_target(dex, types, m.code_off, def.class, &name))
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
        let declared: Vec<(String, bool)> = first
            .par_iter()
            .flat_map_iter(|&(raw, di, d)| {
                let c = read_class(&dexes[di], &types[di], d);
                let mut out = Vec::new();
                if let Some(c) = c {
                    for f in &c.fields {
                        if names.renamed_field_names.contains(&f.name) {
                            out.push((key(raw, &f.name, &f.sig), false));
                        }
                    }
                    for m in &c.methods {
                        if names.renamed_method_names.contains(&m.name) {
                            // Annotation elements are abstract instance methods.
                            let element = m.flags & (F::ABSTRACT | F::STATIC) == F::ABSTRACT;
                            out.push((key(raw, &m.name, &m.sig), element));
                        }
                    }
                }
                out
            })
            .collect();
        // Abstract instance methods without parameters (annotation elements) declared with
        // a name renamed somewhere, whether renamed themselves or not.
        let (elements, others): (Vec<_>, Vec<_>) = declared.into_iter().partition(|(_, e)| *e);
        let elements: Vec<String> = elements.into_iter().map(|(k, _)| k).collect();
        names.declared.extend(others.into_iter().map(|(k, _)| k));
        for k in &elements {
            let mut it = k.splitn(3, '\0');
            let (Some(c), Some(n), Some(sig)) = (it.next(), it.next(), it.next()) else {
                continue;
            };
            let Some(ret) = sig.strip_prefix("()") else {
                continue;
            };
            if !names.renamed_method_names.contains(n) {
                continue;
            }
            let alias: Box<str> = names.methods.get(k).cloned().unwrap_or_else(|| n.into());
            names
                .nullary
                .entry(format!("{c}\0{n}"))
                .or_default()
                .push((ret.into(), alias));
        }
        names.declared.extend(elements);
        for v in names.nullary.values_mut() {
            v.sort();
        }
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
        let mut suffixes = crate::rename::Suffixes::default();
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
            if seen.contains(&cand) {
                let n = suffixes.first_free(&base, |n| seen.contains(&format!("{base}_{n}")));
                cand = format!("{base}_{n}");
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
        let mut suffixes = crate::rename::Suffixes::default();
        let mut alias: Vec<Option<String>> = vec![None; c.methods.len()];
        let mut keep = vec![false; c.methods.len()];
        let group: Vec<Option<usize>> = c
            .methods
            .iter()
            .map(|m| self.groups.find(&key(raw, &m.name, &m.sig)))
            .collect();
        // A name already chosen for the override group wins; non-synthetic methods first,
        // so a bridge with the same Java key is the one renamed.
        // A method with the descriptor of a bridge in its group yields too (a subclass
        // overriding both the bridge and its target, without the bridge flag).
        let rank = |i: usize| {
            let m = &c.methods[i];
            let synthetic = m.flags & F::SYNTHETIC != 0;
            let bridge_desc = group[i].is_some_and(|g| {
                self.groups
                    .bridge_desc
                    .contains(&(g, Box::<str>::from(&*m.sig)))
            });
            let implements = self.groups.overrides.contains(&key(raw, &m.name, &m.sig));
            (bridge_desc, !implements, synthetic)
        };
        let mut order: Vec<usize> = (0..c.methods.len()).collect();
        order.sort_by_key(|&i| rank(i));
        for &i in &order {
            let m = &c.methods[i];
            // The name the method it overrides has (its descriptor in the nearest supertype
            // declaring it), if free: before the group's name, so that bridges renamed
            // `m_1`, `m_2` keep their numbers down a hierarchy.
            if group[i].is_some() {
                let mut queue: std::collections::VecDeque<&str> =
                    c.parents.iter().map(|p| &**p).collect();
                let mut visited: HashSet<&str> = HashSet::new();
                let mut inherited = None;
                while let Some(p) = queue.pop_front() {
                    if !visited.insert(p) {
                        continue;
                    }
                    let Some(oc) = classes.get(p) else { continue };
                    if oc
                        .methods
                        .iter()
                        .any(|x| x.name == m.name && x.sig == m.sig)
                        // The same override group: not a private or static namesake.
                        && self.groups.find(&key(p, &m.name, &m.sig)) == group[i]
                    {
                        inherited = Some(
                            self.methods
                                .get(&key(p, &m.name, &m.sig))
                                .map_or_else(|| m.name.to_string(), |a| a.to_string()),
                        );
                        break;
                    }
                    queue.extend(oc.parents.iter().map(|x| &**x));
                }
                if let Some(n) = inherited {
                    let shadowed = m.flags & F::SYNTHETIC != 0
                        && c.methods.iter().any(|x| {
                            x.flags & F::SYNTHETIC == 0
                                && *x.name == *n
                                && x.sig.get(..x.params_len) == m.sig.get(..m.params_len)
                        });
                    if !shadowed && seen.insert(format!("{n}{}", &m.sig[..m.params_len])) {
                        if n == *m.name {
                            keep[i] = true;
                        } else {
                            alias[i] = Some(n);
                        }
                        continue;
                    }
                }
            }
            if let Some(g) = group[i]
                && let Some(a) = self.groups.name[g].clone()
            {
                let jkey = format!("{a}{}", &m.sig[..m.params_len]);
                // A synthetic method never takes the Java key of a non-synthetic method of
                // its class; it is renamed instead.
                let shadowed = m.flags & F::SYNTHETIC != 0
                    && c.methods.iter().any(|x| {
                        x.flags & F::SYNTHETIC == 0
                            && *x.name == *a
                            && x.sig.get(..x.params_len) == m.sig.get(..m.params_len)
                    });
                if shadowed {
                    continue;
                }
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
        // Per method, whether its hint is a mapping's name (not one made by deobfuscation).
        let mut mapped = vec![false; c.methods.len()];
        for (i, m) in c.methods.iter().enumerate() {
            if alias[i].is_some() || keep[i] || is_special(m) {
                continue;
            }
            let bound = group[i].is_some_and(|g| self.groups.library[g]);
            if bound {
                continue;
            }
            let from_map = hints.method(raw, m).filter(|h| is_valid_identifier(h));
            if let Some(slot) = mapped.get_mut(i) {
                *slot = from_map.is_some();
            }
            method_hint[i] = from_map.or_else(|| {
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
        // Per name of the class's methods (kept, given by a hint or another class, then
        // made), the names in the dex of those having it: a name made for another (not
        // from hints) takes none of another dex name, which calls would then choose among
        // as overloads, whatever the order of the methods.
        let mut named_from: HashMap<String, HashSet<Box<str>>> = HashMap::new();
        for (i, m) in c.methods.iter().enumerate() {
            let given = if keep[i] {
                Some(m.name.to_string())
            } else {
                alias[i].clone().or_else(|| method_hint[i].clone())
            };
            if let Some(n) = given {
                named_from.entry(n).or_default().insert(m.name.clone());
            }
        }
        // Names given (by another class or a hint) first: a made one then avoids what
        // they become, suffixed or not.
        let given = |i: &usize| alias[*i].is_some() || method_hint[*i].is_some();
        let order: Vec<usize> = (0..c.methods.len())
            .filter(given)
            .chain((0..c.methods.len()).filter(|i| !given(i)))
            .collect();
        for i in order {
            let Some(m) = c.methods.get(i) else {
                continue;
            };
            if keep[i] {
                continue;
            }
            let chosen = match alias[i].take() {
                Some(a) => a,
                None => {
                    let hinted = mapped.get(i).copied().unwrap_or(false);
                    let base = if let Some(h) = method_hint[i].take() {
                        h
                    } else if is_valid_identifier(&m.name) {
                        m.name.to_string()
                    } else {
                        fix_member(&m.name, 'm')
                    };
                    let params = &m.sig[..m.params_len];
                    // A mapping's own name is taken as given (it may be an overload of
                    // the source); one suffixed, or made by deobfuscation, is made.
                    let taken = |cand: &str| {
                        seen.contains(&format!("{cand}{params}"))
                            || !(hinted && cand == base)
                                && named_from
                                    .get(cand)
                                    .is_some_and(|o| o.iter().any(|o| *o != m.name))
                    };
                    let mut cand = base.clone();
                    if taken(&cand) {
                        let key = format!("{base}{params}");
                        let n = suffixes.first_free(&key, |n| taken(&format!("{base}_{n}")));
                        cand = format!("{base}_{n}");
                    }
                    seen.insert(format!("{cand}{params}"));
                    cand
                }
            };
            named_from
                .entry(chosen.clone())
                .or_default()
                .insert(m.name.clone());
            if let Some(g) = group[i]
                && self.groups.name[g].is_none()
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

    /// Output name of field `name: ty` that class `class` declares (looked for there
    /// only: its work is the key's; a field referenced through a class, see
    /// [`field_within`](Self::field_within)).
    pub fn field<'a>(&'a self, class: &str, name: &'a str, ty: &str) -> &'a str {
        own(&self.fields, &self.renamed_field_names, class, name, ty).unwrap_or(name)
    }

    /// [`field`](Self::field), its work taken by `work` as
    /// [`method_within`](Self::method_within)'s: None when that refuses some.
    pub fn field_within<'a>(
        &'a self,
        class: &str,
        name: &'a str,
        ty: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<&'a str> {
        self.resolve_within(
            &self.fields,
            &self.renamed_field_names,
            class,
            name,
            ty,
            work,
        )
        .map(|r| r.unwrap_or(name))
    }

    /// Output name of method `name sig` that class `class` declares (looked for there
    /// only, as [`field`](Self::field); a method referenced through a class, see
    /// [`method_within`](Self::method_within)).
    pub fn method<'a>(&'a self, class: &str, name: &'a str, sig: &str) -> &'a str {
        own(&self.methods, &self.renamed_method_names, class, name, sig).unwrap_or(name)
    }

    /// Output name of element `name` of annotation class `class`: the name of its method
    /// `name()`, declared there or in a supertype. Of several such methods (they differ in
    /// return type only), the nearest one whose return type accepts the value's type
    /// (`ret`, computed only for names renamed somewhere), else the nearest one, first by
    /// return type. Supertypes at the same depth are searched in the order they are
    /// declared, up to 256 classes. Its work (each class looked in, by its name's and
    /// `name`'s length and the methods there, and each supertype queued) is taken by
    /// `work`: None once that refuses some.
    pub fn annotation_element<'a, 'v>(
        &'a self,
        class: &str,
        name: &'a str,
        ret: impl FnOnce() -> ValueType<'v>,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<&'a str> {
        if !self.renamed_method_names.contains(name) {
            return Some(name);
        }
        let ret = ret();
        let mut queue = std::collections::VecDeque::from([class.to_string()]);
        let mut seen = HashSet::new();
        let mut nearest: Option<&str> = None;
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c.clone()) {
                continue;
            }
            // Past the bound every class left is passed over.
            if seen.len() > 256 {
                break;
            }
            if !work(c.len() + 1 + name.len()) {
                return None;
            }
            if let Some(v) = self.nullary.get(&format!("{c}\0{name}")) {
                if !work(v.len()) {
                    return None;
                }
                if let Some((_, a)) = v.iter().find(|(t, _)| ret.accepts(t)) {
                    return Some(a);
                }
                nearest = nearest.or(v.first().map(|(_, a)| &**a));
            }
            if let Some(ps) = self.parents.get(c.as_str()) {
                if !work(ps.iter().map(|p| p.len() + 1).sum()) {
                    return None;
                }
                queue.extend(ps.iter().map(|p| p.to_string()));
            }
        }
        Some(nearest.unwrap_or(name))
    }

    /// Output name of method `name` referenced through `class`: the one it is declared
    /// with there or in the nearest supertype declaring it (`sig`, its descriptor,
    /// computed only for names renamed somewhere). Its work (each class looked in, by its
    /// name's, `name`'s and the descriptor's length, and each supertype queued) is taken by
    /// `work`: None when `sig` gives none or `work` refuses some.
    pub fn method_within<'a>(
        &'a self,
        class: &str,
        name: &'a str,
        sig: impl FnOnce() -> Option<String>,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<&'a str> {
        if !self.renamed_method_names.contains(name) {
            return Some(name);
        }
        let sig = sig()?;
        self.resolve_within(
            &self.methods,
            &self.renamed_method_names,
            class,
            name,
            &sig,
            work,
        )
        .map(|r| r.unwrap_or(name))
    }

    /// The name member `name sig` is renamed to as `class` or the nearest supertype
    /// declaring it has it (None: not renamed), within `work`: None once it refuses some.
    fn resolve_within<'a>(
        &'a self,
        table: &'a HashMap<String, Box<str>>,
        renamed: &HashSet<Box<str>>,
        class: &str,
        name: &str,
        sig: &str,
        work: &dyn Fn(usize) -> bool,
    ) -> Option<Option<&'a str>> {
        if !renamed.contains(name) {
            return Some(None);
        }
        let mut queue = std::collections::VecDeque::from([class.to_string()]);
        let mut seen = HashSet::new();
        while let Some(c) = queue.pop_front() {
            if !seen.insert(c.clone()) {
                continue;
            }
            if !work(c.len() + name.len() + sig.len()) {
                return None;
            }
            let k = key(&c, name, sig);
            if self.declared.contains(&k) {
                return Some(table.get(&k).map(|s| &**s));
            }
            if let Some(ps) = self.parents.get(c.as_str()) {
                if !work(ps.iter().map(|p| p.len() + 1).sum()) {
                    return None;
                }
                queue.extend(ps.iter().map(|p| p.to_string()));
            }
        }
        Some(None)
    }
}

/// The name member `name sig` that `class` declares is renamed to, from `table` (None:
/// not renamed, or not declared there).
fn own<'a>(
    table: &'a HashMap<String, Box<str>>,
    renamed: &HashSet<Box<str>>,
    class: &str,
    name: &str,
    sig: &str,
) -> Option<&'a str> {
    if !renamed.contains(name) {
        return None;
    }
    table.get(&key(class, name, sig)).map(|s| &**s)
}

/// The names of `parents` each once, in their order.
pub(crate) fn each_once(parents: &mut Vec<Box<str>>) {
    let mut seen = HashSet::new();
    parents.retain(|p| seen.insert(p.clone()));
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
    /// Bridge members (key) whose target is in their group; after `build`, per root the
    /// descriptors of bridges, which yield the group's name to other descriptors.
    bridge_keys: Vec<String>,
    bridge_desc: HashSet<(usize, Box<str>)>,
    /// Methods (key) with the descriptor of a method an app supertype declares: they
    /// implement it, and take their group's name before other methods of their class.
    overrides: HashSet<String>,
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
                        Some(&first) => {
                            if owner != raw
                                && x.flags & F::BRIDGE == 0
                                && c.methods.iter().any(|y| y.name == x.name && y.sig == x.sig)
                            {
                                g.overrides.insert(key(raw, &x.name, &x.sig));
                            }
                            g.union(first, id)
                        }
                        None => {
                            visible.insert((&x.name, &x.sig), id);
                        }
                    }
                }
            }
            // A bridge stands for the method it calls (declared here or inherited): one
            // name for both. A bridge whose body was inlined (it calls no such method)
            // stands for the method of its class with its name and parameters.
            for m in c.methods.iter().filter(|m| overridable(m)) {
                if m.flags & F::BRIDGE == 0 {
                    continue;
                }
                let params = &m.sig[..m.params_len];
                // A bridge calling the superclass method of its own descriptor stands for
                // the method of its class too.
                let t = m.bridge.as_deref().filter(|t| *t != &*m.sig).or_else(|| {
                    c.methods
                        .iter()
                        .find(|x| {
                            x.flags & F::SYNTHETIC == 0
                                && x.name == m.name
                                && x.sig != m.sig
                                && x.sig.get(..x.params_len) == Some(params)
                        })
                        .map(|x| &*x.sig)
                });
                if let Some(t) = t
                    && let Some(&target) = visible.get(&(&*m.name, t))
                {
                    let me = g.id(key(raw, &m.name, &m.sig));
                    g.union(me, target);
                    // The bridge's descriptor yields the group's name, unless a supertype
                    // declares it as a real method: then the bridge implements that.
                    let implements = app.iter().any(|o| {
                        classes.get(o).is_some_and(|oc| {
                            oc.methods.iter().any(|x| {
                                x.flags & F::BRIDGE == 0 && x.name == m.name && x.sig == m.sig
                            })
                        })
                    });
                    if !implements {
                        g.bridge_keys.push(key(raw, &m.name, &m.sig));
                    }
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
        for k in std::mem::take(&mut g.bridge_keys) {
            if let Some(r) = g.find(&k) {
                let sig = k
                    .rsplit_once('\0')
                    .map(|(_, s)| s.to_string())
                    .unwrap_or_default();
                g.bridge_desc.insert((r, sig.into()));
            }
        }
        g
    }
}

/// Method descriptor `(params)ret` in raw Java names, as used by [`MemberNames::method`].
pub fn method_descriptor(dex: &DexFile, types: &[Box<str>], method_idx: u32) -> Option<String> {
    method_sig(dex, types, method_idx).map(|(_, sig, _)| sig)
}

/// The name method `idx` (named `name` in the dex, referenced through `class`, raw) is
/// written by (see [`MemberNames::method_within`]), its descriptor and the classes looked
/// in taken from `lookups`: None once that refuses some. A descriptor not read: none
/// looked for.
pub(crate) fn renamed_method<'a>(
    members: &'a MemberNames,
    dex: &DexFile,
    types: &[Box<str>],
    idx: u32,
    class: &str,
    name: &'a str,
    lookups: &crate::input::Lookups,
) -> Option<&'a str> {
    members.method_within(
        class,
        name,
        || {
            let left = usize::try_from(lookups.left()).unwrap_or(usize::MAX);
            match method_descriptor_within(dex, types, idx, left) {
                None => Some(String::new()),
                Some(Some(d)) => lookups.spend(d.len() as u64).then_some(d),
                Some(None) => {
                    lookups.refuse();
                    None
                }
            }
        },
        &|n| lookups.spend(n as u64),
    )
}

/// [`method_descriptor`], when it is no longer than `most` bytes (`Some(None)` when
/// longer, its parameters read only as far as that; None when it is not read).
pub fn method_descriptor_within(
    dex: &DexFile,
    types: &[Box<str>],
    method_idx: u32,
    most: usize,
) -> Option<Option<String>> {
    let m = dex.method(method_idx).ok()?;
    let p = dex.proto(m.proto).ok()?;
    // Each parameter takes at least a byte of it.
    let params = dex
        .type_list_head(p.parameters_off, most.saturating_add(1))
        .ok()?;
    let ty = |i: u32| types.get(i as usize).map(|s| &**s).unwrap_or("?");
    // Brackets, each parameter's name and the commas between them, the return type.
    let len = params
        .iter()
        .fold(2 + ty(p.return_type).len(), |n, t| {
            n.saturating_add(ty(*t).len()).saturating_add(1)
        })
        .saturating_sub(usize::from(!params.is_empty()));
    if len > most {
        return Some(None);
    }
    method_descriptor(dex, types, method_idx).map(Some)
}

#[cfg(test)]
mod tests {
    use super::{MemberNames, ValueType, each_once, key, method_descriptor_within, renamed_method};

    #[test]
    fn parents_once() {
        let mut ps: Vec<Box<str>> = vec!["a.A".into(), "a.I".into(), "a.A".into(), "a.I".into()];
        each_once(&mut ps);
        assert_eq!(ps, vec![Box::<str>::from("a.A"), "a.I".into()]);
    }

    #[test]
    fn elements_within_work() {
        // a.B extends a.A, whose v() is renamed `w` (returning int).
        let mut m = MemberNames::default();
        m.nullary
            .insert("a.A\0v".into(), vec![("int".into(), "w".into())]);
        m.renamed_method_names.insert("v".into());
        m.parents.insert("a.B".into(), vec!["a.A".into()]);
        let int = || ValueType::Exact("int".into());
        let el = |name, work: &dyn Fn(usize) -> bool| m.annotation_element("a.B", name, int, work);
        assert_eq!(el("v", &|_| true), Some("w"));
        // Not renamed anywhere: no work.
        assert_eq!(el("x", &|_| false), Some("x"));
        // The work: B looked in (3 + 1 + 1), its supertype queued (4), A (5) and its one
        // method.
        let used = std::cell::Cell::new(0usize);
        let n = el("v", &|n| {
            used.set(used.get() + n);
            true
        });
        assert_eq!(n, Some("w"));
        assert_eq!(used.get(), 5 + 4 + 5 + 1);
        for most in 0..used.get() {
            let left = std::cell::Cell::new(most);
            let within = el("v", &|n| {
                let ok = n <= left.get();
                left.set(left.get().saturating_sub(n));
                ok
            });
            assert_eq!(within, None, "{most}");
        }
    }

    #[test]
    fn renamed_within_work() {
        // a.B extends a.A, whose m(int) is renamed `n`.
        let mut m = MemberNames::default();
        let k = key("a.A", "m", "(int)void");
        m.methods.insert(k.clone(), "n".into());
        m.declared.insert(k);
        m.renamed_method_names.insert("m".into());
        m.parents.insert("a.B".into(), vec!["a.A".into()]);
        let sig = || Some("(int)void".to_string());
        let all = |_: usize| true;
        assert_eq!(m.method_within("a.B", "m", sig, &all), Some("n"));
        // Declared: as A has it; B declares none.
        assert_eq!(m.method("a.A", "m", "(int)void"), "n");
        assert_eq!(m.method("a.B", "m", "(int)void"), "m");
        // Not renamed anywhere: no descriptor asked for.
        assert_eq!(m.method_within("a.B", "x", || None, &all), Some("x"));
        // No descriptor, or the work refused: none.
        assert_eq!(m.method_within("a.B", "m", || None, &all), None);
        assert_eq!(m.method_within("a.B", "m", sig, &|_| false), None);
        // The work: B looked in (3 + 1 + 9), its supertype queued (3 + 1), A (13).
        let used = std::cell::Cell::new(0usize);
        let n = m.method_within("a.B", "m", sig, &|n| {
            used.set(used.get() + n);
            true
        });
        assert_eq!(n, Some("n"));
        assert_eq!(used.get(), 13 + 4 + 13);
        assert_eq!(m.method_within("a.B", "m", sig, &|n| n < 13), None);
    }

    #[test]
    fn fields_within_work() {
        // a.B extends a.A, whose f: int is renamed `g`.
        let mut m = MemberNames::default();
        let k = key("a.A", "f", "int");
        m.fields.insert(k.clone(), "g".into());
        m.declared.insert(k);
        m.renamed_field_names.insert("f".into());
        m.parents.insert("a.B".into(), vec!["a.A".into()]);
        let all = |_: usize| true;
        assert_eq!(m.field_within("a.B", "f", "int", &all), Some("g"));
        assert_eq!(m.field("a.A", "f", "int"), "g");
        assert_eq!(m.field("a.B", "f", "int"), "f");
        // Not renamed anywhere: no work.
        assert_eq!(m.field_within("a.B", "x", "int", &|_| false), Some("x"));
        assert_eq!(m.field_within("a.B", "f", "int", &|_| false), None);
        // The work: B looked in (3 + 1 + 3), its supertype queued (3 + 1), A (7).
        let used = std::cell::Cell::new(0usize);
        let n = m.field_within("a.B", "f", "int", &|n| {
            used.set(used.get() + n);
            true
        });
        assert_eq!(n, Some("g"));
        assert_eq!(used.get(), 7 + 4 + 7);
        assert_eq!(m.field_within("a.B", "f", "int", &|n| n < 7), None);
    }

    #[test]
    fn descriptors_within() {
        // (int, int)void, 13 bytes; ()void, 6.
        let dex = crate::dex::test_dex(
            &[b"\x01I\0", b"\x01V\0", b"\x03LZ;\0", b"\x01m\0"],
            &[0, 1, 2],
            &[(1, &[0, 0]), (1, &[])],
            &[(2, 0, 3), (2, 1, 3)],
        );
        let types: Vec<Box<str>> = vec!["int".into(), "void".into(), "Z".into()];
        let d = |idx, most| method_descriptor_within(&dex, &types, idx, most);
        assert_eq!(d(0, usize::MAX), Some(Some("(int,int)void".into())));
        assert_eq!(d(0, 13), Some(Some("(int,int)void".into())));
        assert_eq!(d(0, 12), Some(None));
        assert_eq!(d(1, 6), Some(Some("()void".into())));
        assert_eq!(d(1, 5), Some(None));
        // Not read: none at all.
        assert_eq!(d(7, usize::MAX), None);
        // A renamed method's name, its descriptor (13) and Z looked in (1 + 1 + 13) taken
        // from the lookup work.
        let mut m = MemberNames::default();
        let k = key("Z", "m", "(int,int)void");
        m.methods.insert(k.clone(), "n".into());
        m.declared.insert(k);
        m.renamed_method_names.insert("m".into());
        let named = |idx, most| {
            let t = crate::input::TextBudget::new(0, 0, Some(most));
            let n =
                renamed_method(&m, &dex, &types, idx, "Z", "m", t.lookups()).map(str::to_string);
            (n, t.lookups().left(), t.lookups().refused())
        };
        assert_eq!(named(0, 28), (Some("n".into()), 0, false));
        // The descriptor, but not the class: refused.
        assert_eq!(named(0, 13), (None, 0, true));
        // The descriptor longer than what is left: refused, not built.
        assert_eq!(named(0, 12), (None, 0, true));
        // Not read: looked for by no descriptor (Z: 1 + 1), the dex's name.
        assert_eq!(named(7, 28), (Some("m".into()), 28 - 2, false));
    }
}
