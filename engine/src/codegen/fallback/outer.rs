//! The outer instance of an inner class, for simple mode: a Java compiler keeps it in a
//! synthetic field (`this$0`) its constructors store from their first parameter before
//! calling `super(...)`, and a Java source names neither. An inner class whose field,
//! constructors and uses are all of that shape is written without the field and the
//! parameter, reads of the field as `Outer.this`, and its creations as
//! `outer.new Inner(...)` (`outer.super(...)` from a subclass). Anything else leaves
//! the class as it is.

use std::collections::{HashMap, HashSet};

use super::simple::args;
use crate::codegen::flags as F;
use crate::dex::DexFile;
use crate::dex::insn::{Insn, Item};

/// An inner class written with its outer instance implicit.
#[derive(Debug, Clone)]
pub struct OuterThis {
    /// Raw name of the outer class.
    pub outer: Box<str>,
    /// Name of the field holding it.
    pub field: Box<str>,
    /// The class has type parameters of its own (its creations then take `<>`: a
    /// qualified creation may not use a raw type).
    pub generic: bool,
}

pub(super) fn ty(types: &[Box<str>], idx: u32) -> &str {
    types.get(idx as usize).map_or("", |s| s)
}

/// Decoded instructions of the code at `code_off`, with the register count and the
/// parameter register count; None when unreadable or absent.
pub(super) fn insns(dex: &DexFile, code_off: u32) -> Option<(Vec<Insn>, u32, u32)> {
    if code_off == 0 {
        return None;
    }
    let code = dex.code_item(code_off).ok()?;
    let mut v = Vec::new();
    for item in code.insns.iter() {
        match item {
            Ok(Item::Insn(i)) => v.push(i),
            Ok(Item::Payload(..)) => {}
            Err(_) => return None,
        }
    }
    Some((v, u32::from(code.registers), u32::from(code.ins)))
}

/// Whether an instruction writes its first register.
pub(super) fn writes_first(op: u8) -> bool {
    matches!(
        op,
        0x01..=0x0d
            | 0x12..=0x1c
            | 0x1f..=0x23
            | 0x2d..=0x31
            | 0x44..=0x4a
            | 0x52..=0x58
            | 0x60..=0x66
            | 0x7b..=0xe2
            | 0xfe
            | 0xff
    )
}

/// A field reference's class, name and type.
fn field_ref(dex: &DexFile, types: &[Box<str>], idx: u32) -> Option<(String, String, String)> {
    let f = dex.field(idx).ok()?;
    Some((
        ty(types, f.class).to_string(),
        dex.string(f.name).ok()?.into_owned(),
        ty(types, f.type_).to_string(),
    ))
}

/// Method `idx`'s name, class and parameter types.
fn method_ref(
    dex: &DexFile,
    types: &[Box<str>],
    idx: u32,
) -> Option<(String, String, Vec<String>)> {
    let m = dex.method(idx).ok()?;
    let p = dex.proto(m.proto).ok()?;
    let l = dex.type_list(p.parameters_off).ok()?;
    Some((
        dex.string(m.name).ok()?.into_owned(),
        ty(types, m.class).to_string(),
        l.iter().map(|t| ty(types, *t).to_string()).collect(),
    ))
}

/// Class `def_idx` (raw name `raw`, written nested in `outer`) when its outer instance
/// can be left implicit: a class in a class (written without `static` then: a compiler
/// may mark one static that keeps its outer instance all the same), with one
/// synthetic instance field of the outer type, which every constructor stores from its
/// first parameter (of that type, not written before) before its first call, or hands on
/// as the first argument of `this(...)`; and which its methods only read from `this`.
/// Other reads of the parameter are written `Outer.this`.
pub fn candidate(
    dex: &DexFile,
    types: &[Box<str>],
    def_idx: u32,
    raw: &str,
    outer: &str,
    outer_flags: u32,
) -> Option<OuterThis> {
    let def = dex.class_def(def_idx).ok()?;
    let kinds = F::INTERFACE | F::ANNOTATION | F::ENUM;
    if outer_flags & kinds != 0 || def.access_flags & kinds != 0 || ty(types, def.class) != raw {
        return None;
    }
    let data = dex.class_data(def.class_data_off).ok()?;
    let mut fields = data.instance_fields.iter().filter(|f| {
        f.access_flags & F::SYNTHETIC != 0
            && dex
                .field(f.field)
                .is_ok_and(|x| ty(types, x.type_) == outer)
    });
    let field = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    let fname = dex
        .string(dex.field(field.field).ok()?.name)
        .ok()?
        .into_owned();
    let is_field =
        |idx: u32| field_ref(dex, types, idx).is_some_and(|(c, n, _)| c == raw && n == fname);
    let mut ctors = 0;
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        let (name, _, params) = method_ref(dex, types, m.method)?;
        let is_static = m.access_flags & F::STATIC != 0;
        let Some((ins, regs, ins_n)) = insns(dex, m.code_off) else {
            if name == "<init>" {
                return None;
            }
            continue;
        };
        let this = regs.checked_sub(ins_n)?;
        // `this` is never overwritten, so a use of it is one of the object.
        if !is_static
            && ins
                .iter()
                .any(|i| writes_first(i.opcode) && i.regs().first() == Some(&this))
        {
            return None;
        }
        let uses = |i: &Insn| matches!(i.opcode, 0x52..=0x5f) && is_field(i.index);
        if name == "<init>" {
            ctors += 1;
            if params.first().map(String::as_str) != Some(outer) {
                return None;
            }
            let p = this + 1;
            let first_call = ins.iter().position(|i| matches!(i.opcode, 0x70 | 0x76))?;
            let call = ins.get(first_call)?;
            let delegates = method_ref(dex, types, call.index)
                .is_some_and(|(n, c, _)| n == "<init>" && c == raw)
                && args(call).first() == Some(&this);
            let stores: Vec<usize> = ins
                .iter()
                .enumerate()
                .filter(|(_, i)| uses(i))
                .map(|(k, _)| k)
                .collect();
            // The parameter's other reads of the outer instance are written `Outer.this`
            // (Java allows it before `super(...)` too); the register may be used again
            // after the store and the first call (each value is a variable of its own).
            let first_write = ins
                .iter()
                .position(|i| writes_first(i.opcode) && i.regs().first() == Some(&p));
            let ca = args(call);
            if delegates {
                // `this(outer, ...)`: handed on first, which Java does by itself.
                if !stores.is_empty()
                    || ca.get(1) != Some(&p)
                    || first_write.is_some_and(|w| w < first_call)
                {
                    return None;
                }
            } else {
                // One store of the parameter, before the first call.
                let [at] = stores.as_slice() else {
                    return None;
                };
                let st = ins.get(*at)?;
                if st.opcode != 0x5b
                    || st.regs() != [p, this]
                    || *at > first_call
                    || first_write.is_some_and(|w| w < *at)
                {
                    return None;
                }
            }
        } else {
            // Reads of the field from `this` only.
            if ins.iter().any(|i| {
                uses(i) && (i.opcode != 0x54 || is_static || i.regs().get(1) != Some(&this))
            }) {
                return None;
            }
        }
    }
    (ctors > 0).then(|| OuterThis {
        outer: outer.into(),
        field: fname.into(),
        generic: false,
    })
}

/// Classes of `bare` (raw names) class `def_idx` makes, or whose constructor it calls,
/// each with whether from a static method.
pub fn made_by<'a>(
    bare: &HashMap<&'a str, &str>,
    dex: &DexFile,
    types: &[Box<str>],
    def_idx: u32,
) -> Vec<(&'a str, bool)> {
    let mut out = Vec::new();
    let Ok(def) = dex.class_def(def_idx) else {
        return out;
    };
    let Ok(data) = dex.class_data(def.class_data_off) else {
        return out;
    };
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        let Some((ins, ..)) = insns(dex, m.code_off) else {
            continue;
        };
        let is_static = m.access_flags & F::STATIC != 0;
        for i in &ins {
            if !matches!(i.opcode, 0x70 | 0x76) {
                continue;
            }
            let Some((n, c, _)) = method_ref(dex, types, i.index) else {
                continue;
            };
            if n != "<init>" {
                continue;
            }
            if let Some((&key, _)) = bare.get_key_value(c.as_str())
                && !out.contains(&(key, is_static))
            {
                out.push((key, is_static));
            }
        }
    }
    out
}

/// Whether class `def_idx` keeps an instance of class `outer` (raw) as a compiler keeps
/// an inner class's outer instance: in a synthetic instance field of that type.
pub fn holds_outer(dex: &DexFile, types: &[Box<str>], def_idx: u32, outer: &str) -> bool {
    let Ok(def) = dex.class_def(def_idx) else {
        return false;
    };
    let Ok(data) = dex.class_data(def.class_data_off) else {
        return false;
    };
    data.instance_fields.iter().any(|f| {
        f.access_flags & F::SYNTHETIC != 0
            && dex
                .field(f.field)
                .is_ok_and(|x| ty(types, x.type_) == outer)
    })
}

/// Whether class `def_idx` names, in a generic signature of itself, a field or a method,
/// a type variable it does not declare (one of a class it is written in, which a static
/// class could not name), or has one that does not parse.
pub fn names_outer_vars(dex: &DexFile, types: &[Box<str>], def_idx: u32) -> bool {
    use crate::signature as sig;
    let Ok(def) = dex.class_def(def_idx) else {
        return false;
    };
    let Ok(dir) = dex.annotations_directory(def.annotations_off) else {
        return false;
    };
    let free = |t: &sig::Type, own: &[&str]| {
        let mut found = false;
        each_var(t, &mut |v| found |= !own.contains(&v));
        found
    };
    let joined = |anns: &[crate::dex::Annotation]| super::joined_signature(dex, types, anns);
    let mut own: Vec<String> = Vec::new();
    if let Some(s) = joined(&dir.class) {
        let Ok(cs) = sig::parse_class(&s) else {
            return true;
        };
        own = cs.params.iter().map(|p| p.name.clone()).collect();
        let names: Vec<&str> = own.iter().map(String::as_str).collect();
        if cs
            .params
            .iter()
            .flat_map(|p| &p.bounds)
            .chain(std::iter::once(&cs.superclass))
            .chain(&cs.interfaces)
            .any(|t| free(t, &names))
        {
            return true;
        }
    }
    let names: Vec<&str> = own.iter().map(String::as_str).collect();
    for (_, a) in &dir.fields {
        if let Some(s) = joined(a) {
            match sig::parse_field(&s) {
                Ok(t) if !free(&t, &names) => {}
                _ => return true,
            }
        }
    }
    for (_, a) in &dir.methods {
        if let Some(s) = joined(a) {
            let Ok(m) = sig::parse_method(&s) else {
                return true;
            };
            let mut all = names.clone();
            all.extend(m.params.iter().map(|p| p.name.as_str()));
            if m.params
                .iter()
                .flat_map(|p| &p.bounds)
                .chain(&m.args)
                .chain(std::iter::once(&m.ret))
                .chain(&m.throws)
                .any(|t| free(t, &all))
            {
                return true;
            }
        }
    }
    false
}

/// The raw names of the classes class `def_idx`'s generic signatures (of itself, its fields
/// and methods) name after a parameterized class (`Outer<T>.Inner`): such a type selects
/// an inner class, which a static one cannot be.
pub fn qualified_inners(dex: &DexFile, types: &[Box<str>], def_idx: u32) -> Vec<String> {
    use crate::signature as sig;
    let mut out = Vec::new();
    let Ok(def) = dex.class_def(def_idx) else {
        return out;
    };
    let Ok(dir) = dex.annotations_directory(def.annotations_off) else {
        return out;
    };
    let joined = |anns: &[crate::dex::Annotation]| super::joined_signature(dex, types, anns);
    let mut all: Vec<sig::Type> = Vec::new();
    let bounds = |ps: &[sig::TypeParam]| -> Vec<sig::Type> {
        ps.iter().flat_map(|p| p.bounds.iter().cloned()).collect()
    };
    if let Some(cs) = joined(&dir.class).and_then(|s| sig::parse_class(&s).ok()) {
        all.extend(bounds(&cs.params));
        all.push(cs.superclass);
        all.extend(cs.interfaces);
    }
    for (_, a) in &dir.fields {
        if let Some(t) = joined(a).and_then(|s| sig::parse_field(&s).ok()) {
            all.push(t);
        }
    }
    for (_, a) in &dir.methods {
        if let Some(m) = joined(a).and_then(|s| sig::parse_method(&s).ok()) {
            all.extend(bounds(&m.params));
            all.extend(m.args);
            all.push(m.ret);
            all.extend(m.throws);
        }
    }
    for t in &all {
        each_class(t, &mut |package, parts| {
            let mut name = package.to_string();
            let mut args = false;
            for (k, (n, a)) in parts.iter().enumerate() {
                if k > 0 {
                    name.push('$');
                    if args && !out.contains(&format!("{name}{n}")) {
                        out.push(format!("{name}{n}"));
                    }
                } else if !name.is_empty() {
                    name.push('.');
                }
                name.push_str(n);
                args |= !a.is_empty();
            }
        });
    }
    out
}

/// A class type's parts: outer-to-inner names with their type arguments.
type Parts = [(String, Vec<crate::signature::Arg>)];

/// Calls `f` with the package and parts of each class type in type `t`, itself and those
/// in its type arguments.
fn each_class(t: &crate::signature::Type, f: &mut dyn FnMut(&str, &Parts)) {
    use crate::signature::{Arg, Type};
    match t {
        Type::Array(x) => each_class(x, f),
        Type::Class { package, parts } => {
            f(package, parts);
            for (_, args) in parts {
                for a in args {
                    match a {
                        Arg::Any => {}
                        Arg::Extends(x) | Arg::Super(x) | Arg::Exact(x) => each_class(x, f),
                    }
                }
            }
        }
        Type::Var(_) | Type::Primitive(_) => {}
    }
}

/// Calls `f` with each type variable type `t` names.
fn each_var(t: &crate::signature::Type, f: &mut dyn FnMut(&str)) {
    use crate::signature::{Arg, Type};
    match t {
        Type::Var(v) => f(v),
        Type::Array(x) => each_var(x, f),
        Type::Class { parts, .. } => {
            for (_, args) in parts {
                for a in args {
                    match a {
                        Arg::Any => {}
                        Arg::Extends(x) | Arg::Super(x) | Arg::Exact(x) => each_var(x, f),
                    }
                }
            }
        }
        Type::Primitive(_) => {}
    }
}

/// Classes of `found` (raw name to candidate) class `def_idx` keeps from being written
/// so: it reads or writes the outer instance field from outside them, or through
/// another class's name (`supers` maps a class to its superclass; `declares` gives the
/// instance fields (name and type) a class declares among the candidates' field names,
/// and the field meant is the one of the first class from the named one up that
/// declares it), or
/// makes one (or a subclass calls its constructor) with a literal null outer instance
/// (through moves and casts), which `outer.new Inner()` could not pass on.
pub fn used_elsewhere<'a>(
    found: &HashMap<&'a str, OuterThis>,
    supers: &HashMap<&str, &str>,
    declares: &HashMap<&str, Vec<(String, String)>>,
    dex: &DexFile,
    types: &[Box<str>],
    def_idx: u32,
) -> HashSet<&'a str> {
    let mut bad = HashSet::new();
    let Ok(def) = dex.class_def(def_idx) else {
        return bad;
    };
    let me = ty(types, def.class);
    let Ok(data) = dex.class_data(def.class_data_off) else {
        return bad;
    };
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        let Some((ins, ..)) = insns(dex, m.code_off) else {
            continue;
        };
        for (k, i) in ins.iter().enumerate() {
            if matches!(i.opcode, 0x70 | 0x76) {
                let Some((n, c, _)) = method_ref(dex, types, i.index) else {
                    continue;
                };
                if n != "<init>" {
                    continue;
                }
                let Some((&key, _)) = found.get_key_value(c.as_str()) else {
                    continue;
                };
                // The outer instance's register, last written by a literal null (a cast
                // keeps the value; a move hands on another register's).
                let Some(&r) = args(i).get(1) else {
                    continue;
                };
                let mut reg = r;
                let mut end = k;
                let mut null = false;
                for _ in 0..64 {
                    let last = ins
                        .get(..end)
                        .unwrap_or_default()
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, w)| {
                            writes_first(w.opcode)
                                && w.opcode != 0x1f
                                && w.regs().first() == Some(&reg)
                        });
                    match last {
                        Some((_, w)) if matches!(w.opcode, 0x12..=0x15) => {
                            null = w.literal == 0;
                            break;
                        }
                        Some((at, w)) if matches!(w.opcode, 0x07..=0x09) => {
                            let Some(&from) = w.regs().get(1) else {
                                break;
                            };
                            reg = from;
                            end = at;
                        }
                        _ => break,
                    }
                }
                if null {
                    bad.insert(key);
                }
                continue;
            }
            if !matches!(i.opcode, 0x52..=0x5f) {
                continue;
            }
            let Some((c, n, t)) = field_ref(dex, types, i.index) else {
                continue;
            };
            // The first class from the one named up declaring a field of that name and
            // type.
            let mut at = c.as_str();
            let mut steps = 0;
            let hit = loop {
                if declares
                    .get(at)
                    .is_some_and(|v| v.iter().any(|(dn, dt)| *dn == n && *dt == t))
                {
                    break found
                        .get_key_value(at)
                        .filter(|(_, o)| *o.field == *n)
                        .map(|(&k, _)| k);
                }
                match supers.get(at) {
                    Some(&s) if steps < 64 => {
                        at = s;
                        steps += 1;
                    }
                    _ => break None,
                }
            };
            if let Some(k) = hit
                && (k != me || c != k)
            {
                bad.insert(k);
            }
        }
    }
    bad
}
