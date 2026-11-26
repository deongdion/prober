//! Enum constants for simple mode: an enum class whose `<clinit>` makes each constant
//! as `new E("NAME", ordinal, literals...)` stored to its field is written with Java's
//! constant list, its constructors without the name and ordinal, and without what a
//! Java compiler writes again (`values()`, `valueOf(String)`, the array of the
//! constants and the method building it). Anything not of these shapes leaves the
//! class as it is.

use std::collections::{HashMap, HashSet};

use super::simple::args;
use super::{Ctx, Inner};
use crate::codegen::flags as F;
use crate::dex::insn::{Insn, Item};
use crate::dex::value::EncodedValue;
use crate::dex::{ClassData, ClassDef, DexFile};

/// How an enum class is written.
#[derive(Debug, Default)]
pub struct EnumPlan {
    /// Constants in ordinal order: the field and its arguments' Java text.
    pub constants: Vec<(u32, Vec<String>)>,
    /// Fields not declared: the constants and the array of them.
    pub fields: HashSet<u32>,
    /// Methods not written: `values()`, `valueOf(String)` and the one building the array.
    pub methods: HashSet<u32>,
    /// Instructions of `<clinit>` (by offset) not written.
    pub skip: HashSet<u32>,
    /// Instructions of `<clinit>` reading the array of the constants (its building
    /// method's call, or the field), written as `values()`: the same constants in the
    /// same order, in an array of its own.
    pub values_at: HashSet<u32>,
    /// Constructors (method index) and the offset of their first call, `super(name,
    /// ordinal)` (left out, false) or `this(name, ordinal, ...)` (written without the
    /// two, true).
    pub ctors: HashMap<u32, (u32, bool)>,
    /// Constants with a body: the field and the nested class (index in the list given)
    /// written as it.
    pub bodies: HashMap<u32, usize>,
    /// Constants' `new` instructions of `<clinit>` (by offset) whose register is read
    /// after the constants: written as a read of the constant's field (by index), which
    /// Java has set by then.
    pub loads: HashMap<u32, u32>,
}

/// For class `def_idx` named `cls`, a subclass of enum `raw` (members `data`) whose
/// constructors only hand their parameters, in order, on to one of the enum's with the
/// same parameters: a constant's body, which has no constructor of its own. A
/// constructor may instead add a null argument for a synthetic constructor of the enum
/// that only hands the rest on (one a compiler adds to reach a private constructor);
/// those are returned, as the body's class they name is not written. None when it is
/// not of these shapes.
fn plain_body(ctx: &Ctx, def_idx: u32, cls: &str, raw: &str, data: &ClassData) -> Option<Vec<u32>> {
    let def = ctx.dex.class_def(def_idx).ok()?;
    if ctx.raw_ty(def.class) != cls || ctx.raw_ty(def.superclass) != raw {
        return None;
    }
    let sub = ctx.dex.class_data(def.class_data_off).ok()?;
    // Its class is written as the enum's: it may declare no static member (one would be
    // read as the enum's).
    if !sub.static_fields.is_empty()
        || sub
            .direct_methods
            .iter()
            .any(|m| m.access_flags & F::STATIC != 0)
    {
        return None;
    }
    // Nor may an instruction make or test for it.
    for m in sub.direct_methods.iter().chain(&sub.virtual_methods) {
        if m.code_off == 0 {
            continue;
        }
        let (ins, ..) = insns(ctx, m.code_off)?;
        if ins.iter().any(|i| {
            matches!(i.opcode, 0x1c | 0x1f | 0x20 | 0x22..=0x25)
                && ctx.raw_ty(i.index).trim_end_matches("[]") == cls
        }) {
            return None;
        }
    }
    let mut ctors = 0;
    let mut markers = Vec::new();
    for m in &sub.direct_methods {
        let (name, _, params, _) = method(ctx, m.method)?;
        if name != "<init>" {
            continue;
        }
        ctors += 1;
        let (ins, regs, ins_n, _) = insns(ctx, m.code_off)?;
        let this = u32::from(regs.checked_sub(ins_n)?);
        let all: Vec<u32> = (this..u32::from(regs)).collect();
        let to_enum = |call: &Insn, extra: &[u32]| -> Option<Vec<String>> {
            let (n, c, p, _) = method(ctx, call.index)?;
            let mut want = all.clone();
            want.extend_from_slice(extra);
            (matches!(call.opcode, 0x70 | 0x76) && args(call) == want && n == "<init>" && c == raw)
                .then_some(p)
        };
        match ins.as_slice() {
            [call, ret] if ret.opcode == 0x0e && to_enum(call, &[])? == params => {}
            [null, call, ret] if ret.opcode == 0x0e && null.opcode == 0x12 && null.literal == 0 => {
                let n = *null.regs().first()?;
                if n >= this {
                    return None;
                }
                let target = to_enum(call, &[n])?;
                if target.get(..target.len().checked_sub(1)?) != Some(params.as_slice()) {
                    return None;
                }
                // The enum's constructor: synthetic, handing all but the last on.
                let em = data
                    .direct_methods
                    .iter()
                    .find(|e| e.method == call.index && e.access_flags & F::SYNTHETIC != 0)?;
                let (eins, eregs, eins_n, _) = insns(ctx, em.code_off)?;
                let ethis = u32::from(eregs.checked_sub(eins_n)?);
                let rest: Vec<u32> = (ethis..u32::from(eregs).checked_sub(1)?).collect();
                let ok = matches!(eins.as_slice(), [c, r]
                    if r.opcode == 0x0e
                        && matches!(c.opcode, 0x70 | 0x76)
                        && args(c) == rest
                        && method(ctx, c.index)
                            .is_some_and(|(n, cl, p, _)| n == "<init>" && cl == raw && p == params));
                if !ok {
                    return None;
                }
                markers.push(em.method);
            }
            _ => return None,
        }
    }
    (ctors > 0).then_some(markers)
}

/// One decoded instruction list, payloads left out, with the register count, the
/// parameter register count and whether it has try blocks; None when unreadable.
fn insns(ctx: &Ctx, code_off: u32) -> Option<(Vec<Insn>, u16, u16, bool)> {
    let code = ctx.dex.code_item(code_off).ok()?;
    let mut v = Vec::new();
    for item in code.insns.iter() {
        match item {
            Ok(Item::Insn(i)) => v.push(i),
            Ok(Item::Payload(..)) => {}
            Err(_) => return None,
        }
    }
    Some((v, code.registers, code.ins, !code.tries.is_empty()))
}

/// A register's known value in `<clinit>`.
#[derive(Clone, Copy)]
enum Lit {
    Int(i64),
    Wide(i64),
    Str(u32),
}

/// The literal a `const*` instruction loads.
fn lit_of(i: &Insn) -> Option<Lit> {
    match i.opcode {
        0x12..=0x15 => Some(Lit::Int(i.literal)),
        0x16..=0x19 => Some(Lit::Wide(i.literal)),
        0x1a | 0x1b => Some(Lit::Str(i.index)),
        _ => None,
    }
}

/// Java text of literal `l` as a value of raw type `ty` (written `shown`); None for types
/// not handled.
fn lit_text(ctx: &Ctx, l: Lit, ty: &str, shown: &str) -> Option<String> {
    match (l, ty) {
        (Lit::Int(v), "int") => Some((v as i32).to_string()),
        (Lit::Int(v), "short") => Some(format!("(short) {v}")),
        (Lit::Int(v), "byte") => Some(format!("(byte) {v}")),
        (Lit::Int(v), "char") => {
            let mut s = String::new();
            super::escape_char(&mut s, u16::try_from(v).ok()?);
            Some(s)
        }
        (Lit::Int(0), "boolean") => Some("false".to_string()),
        (Lit::Int(1), "boolean") => Some("true".to_string()),
        (Lit::Wide(v), "long") => Some(format!("{v}L")),
        (Lit::Int(v), "float") => super::typed::float_text(v, false),
        (Lit::Wide(v), "double") => super::typed::float_text(v, true),
        (Lit::Str(i), "java.lang.String") => {
            let mut s = String::new();
            ctx.string_lit(&mut s, i);
            Some(s)
        }
        // A null reference, cast to the parameter's type so the same constructor is
        // chosen among overloads.
        (Lit::Int(0), t) if !is_primitive(t) => Some(format!("({shown}) null")),
        _ => None,
    }
}

fn is_primitive(t: &str) -> bool {
    matches!(
        t,
        "int" | "short" | "byte" | "char" | "boolean" | "long" | "float" | "double" | "void"
    )
}

/// Name, raw class, raw parameter types and raw return type of method `idx`.
fn method(ctx: &Ctx, idx: u32) -> Option<(String, String, Vec<String>, String)> {
    let m = ctx.dex.method(idx).ok()?;
    let p = ctx.dex.proto(m.proto).ok()?;
    let l = ctx.dex.type_list(p.parameters_off).ok()?;
    Some((
        ctx.dex.string(m.name).ok()?.into_owned(),
        ctx.raw_ty(m.class).to_string(),
        l.iter().map(|t| ctx.raw_ty(*t).to_string()).collect(),
        ctx.raw_ty(p.return_type).to_string(),
    ))
}

/// Parameter types of method `idx` as written.
fn shown_params(ctx: &Ctx, idx: u32) -> Option<Vec<String>> {
    let m = ctx.dex.method(idx).ok()?;
    let p = ctx.dex.proto(m.proto).ok()?;
    let l = ctx.dex.type_list(p.parameters_off).ok()?;
    Some(l.iter().map(|t| ctx.ty(*t).to_string()).collect())
}

/// Whether an instruction writes its first register without reading it (its other
/// registers it reads). Others read all theirs.
fn writes_first(op: u8) -> bool {
    matches!(
        op,
        0x01..=0x0d
            | 0x12..=0x1c
            | 0x20..=0x23
            | 0x2d..=0x31
            | 0x44..=0x4a
            | 0x52..=0x58
            | 0x60..=0x66
            | 0x7b..=0xaf
            | 0xd0..=0xe2
    )
}

/// Whether an instruction's first register, when written, is a wide pair.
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

/// Whether an instruction may read a wide pair from a register it names (its other
/// half is the next register). Calls name both halves.
fn reads_wide(op: u8) -> bool {
    matches!(
        op,
        0x04..=0x06
            | 0x10
            | 0x2f..=0x31
            | 0x4c
            | 0x5a
            | 0x68
            | 0x7d
            | 0x7e
            | 0x80
            | 0x84..=0x86
            | 0x8a..=0x8c
            | 0x9b..=0xa5
            | 0xab..=0xaf
            | 0xbb..=0xc5
            | 0xcb..=0xcf
    )
}

/// Whether an instruction writes its first register after reading it (`check-cast`,
/// two-address arithmetic).
fn reads_and_writes_first(op: u8) -> bool {
    matches!(op, 0x1f | 0xb0..=0xcf)
}

/// An array of type `arr` built from `ins[start..]`: `filled-new-array` (or its range
/// form) and `move-result-object`, or `new-array` of a literal length filled slot by slot
/// with `aput-object`. `fields` gives the constant a register holds (`sget-object` in
/// the code updates it). Returns the index past it, the array's register and the
/// constants in slot order.
fn array_items(
    ctx: &Ctx,
    ins: &[Insn],
    start: usize,
    arr: &str,
    fields: &mut HashMap<u32, u32>,
    consts: &HashMap<u32, String>,
) -> Option<(usize, u32, Vec<u32>)> {
    let mut lits: HashMap<u32, i64> = HashMap::new();
    let mut slots: Option<(u32, Vec<Option<u32>>)> = None;
    // The slots stored to so far.
    let mut filled = 0usize;
    let mut k = start;
    while let Some(i) = ins.get(k) {
        let first = i.regs().first().copied();
        match i.opcode {
            0x62 if consts.contains_key(&i.index) => {
                fields.insert(first?, i.index);
            }
            0x12..=0x15 => {
                fields.remove(&first?);
                lits.insert(first?, i.literal);
            }
            0x24 | 0x25 if slots.is_none() && ctx.raw_ty(i.index) == arr => {
                let res = ins.get(k + 1)?;
                if res.opcode != 0x0c {
                    return None;
                }
                let items = args(i)
                    .iter()
                    .map(|r| fields.get(r).copied())
                    .collect::<Option<Vec<_>>>()?;
                return Some((k + 2, *res.regs().first()?, items));
            }
            0x23 if slots.is_none() && ctx.raw_ty(i.index) == arr => {
                let n = usize::try_from(*lits.get(i.regs().get(1)?)?).ok()?;
                if n > consts.len() {
                    return None;
                }
                fields.remove(&first?);
                slots = Some((first?, vec![None; n]));
            }
            0x4d => {
                let (a, s) = slots.as_mut()?;
                let regs = i.regs();
                if regs.get(1) != Some(a) {
                    return None;
                }
                let at = usize::try_from(*lits.get(regs.get(2)?)?).ok()?;
                let slot = s.get_mut(at)?;
                if slot.is_none() {
                    filled += 1;
                }
                *slot = Some(*fields.get(regs.first()?)?);
                if filled == s.len() {
                    let a = *a;
                    let items = s.iter().copied().collect::<Option<Vec<_>>>()?;
                    return Some((k + 1, a, items));
                }
            }
            _ => return None,
        }
        k += 1;
    }
    None
}

/// The names enum class `def_idx` makes its constants with, where they differ from
/// their fields' names (an obfuscated build renames the fields, not the strings): field
/// name, field type and the name, for each constant field `<clinit>` stores a
/// `new E(name, ...)` (or a subclass's) to, its name a valid identifier made once, in a
/// `<clinit>` without branches or catches.
pub fn constant_names(
    dex: &DexFile,
    types: &[Box<str>],
    def_idx: u32,
) -> Vec<(String, String, String)> {
    use super::outer::{insns, ty, writes_first};
    let mut out = Vec::new();
    let Ok(def) = dex.class_def(def_idx) else {
        return out;
    };
    let raw = ty(types, def.class);
    if def.access_flags & F::ENUM == 0 || ty(types, def.superclass) != "java.lang.Enum" {
        return out;
    }
    let Ok(data) = dex.class_data(def.class_data_off) else {
        return out;
    };
    // The constant fields, by index.
    let consts: HashSet<u32> = data
        .static_fields
        .iter()
        .filter(|f| f.access_flags & F::ENUM != 0)
        .map(|f| f.field)
        .collect();
    let clinit = data.direct_methods.iter().find(|m| {
        dex.method(m.method)
            .is_ok_and(|x| dex.string(x.name).is_ok_and(|n| n == "<clinit>"))
    });
    let Some(clinit) = clinit else {
        return out;
    };
    // Straight code only: a branch could join other names to one constructor call.
    if dex
        .code_item(clinit.code_off)
        .is_ok_and(|c| !c.tries.is_empty())
    {
        return out;
    }
    let Some((ins, ..)) = insns(dex, clinit.code_off) else {
        return out;
    };
    if ins
        .iter()
        .any(|i| matches!(i.opcode, 0x28..=0x2c | 0x32..=0x3d))
    {
        return out;
    }
    // Registers holding a string, and objects made with a name.
    let mut strings: HashMap<u32, String> = HashMap::new();
    let mut named: HashMap<u32, String> = HashMap::new();
    let mut found: Vec<(u32, String)> = Vec::new();
    for i in &ins {
        match i.opcode {
            0x1a | 0x1b => {
                if let (Some(&r), Ok(s)) = (i.regs().first(), dex.string(i.index)) {
                    named.remove(&r);
                    strings.insert(r, s.into_owned());
                }
                continue;
            }
            0x70 | 0x76 => {
                let a = args(i);
                let is_ctor = dex
                    .method(i.index)
                    .is_ok_and(|m| dex.string(m.name).is_ok_and(|n| n == "<init>"));
                if is_ctor
                    && let (Some(&obj), Some(s)) =
                        (a.first(), a.get(1).and_then(|r| strings.get(r)))
                {
                    named.insert(obj, s.clone());
                }
                continue;
            }
            0x69 if consts.contains(&i.index) => {
                if let Some(s) = i.regs().first().and_then(|r| named.get(r)) {
                    found.push((i.index, s.clone()));
                }
                continue;
            }
            _ => {}
        }
        if writes_first(i.opcode)
            && let Some(r) = i.regs().first()
        {
            strings.remove(r);
            named.remove(r);
        }
    }
    // Each constant stored once, each name used once.
    let mut per_field: HashMap<u32, usize> = HashMap::new();
    let mut per_name: HashMap<&str, usize> = HashMap::new();
    for (f, s) in &found {
        *per_field.entry(*f).or_default() += 1;
        *per_name.entry(s.as_str()).or_default() += 1;
    }
    for (f, s) in &found {
        if per_field.get(f) != Some(&1)
            || per_name.get(s.as_str()) != Some(&1)
            || !crate::rename::is_valid_identifier(s)
        {
            continue;
        }
        let Ok(fid) = dex.field(*f) else {
            continue;
        };
        let Ok(name) = dex.string(fid.name) else {
            continue;
        };
        let fty = ty(types, fid.type_);
        if fty == raw && *name != **s {
            out.push((name.into_owned(), fty.to_string(), s.clone()));
        }
    }
    out
}

/// Enums a class other than them and their constants' bodies relies on in a way their
/// constant list would break, found in class `def_idx`: one naming a body's class
/// (`bodies` maps a candidate body's raw name to its enum's) other than the body itself
/// and its enum, or writing an enum's field or using its array field (`enums` holds
/// the raw names of the enums).
pub fn shared(
    dex: &DexFile,
    types: &[Box<str>],
    def_idx: u32,
    enums: &HashSet<&str>,
    bodies: &HashMap<&str, &str>,
) -> HashSet<String> {
    use super::outer::{insns, ty};
    let mut found = HashSet::new();
    let Ok(def) = dex.class_def(def_idx) else {
        return found;
    };
    let me = ty(types, def.class);
    let mark = |t: &str, found: &mut HashSet<String>| {
        let t = t.trim_end_matches("[]");
        if let Some(&e) = bodies.get(t)
            && t != me
            && e != me
        {
            found.insert(e.to_string());
        }
    };
    let proto = |idx: u32| -> Vec<&str> {
        let Ok(p) = dex.proto(idx) else {
            return Vec::new();
        };
        let mut v = vec![ty(types, p.return_type)];
        if let Ok(l) = dex.type_list(p.parameters_off) {
            v.extend(l.iter().map(|t| ty(types, *t)));
        }
        v
    };
    // A method handle: its field (written, for a static put of a constant) or method.
    let handle = |h: u32, found: &mut HashSet<String>| {
        let Ok(mh) = dex.method_handle(h) else {
            return;
        };
        if mh.kind <= 3 {
            let Ok(f) = dex.field(mh.target) else {
                return;
            };
            let (c, t) = (ty(types, f.class), ty(types, f.type_));
            mark(c, found);
            mark(t, found);
            if c != me
                && enums.contains(c)
                && ((mh.kind == 0 && t == c) || t.strip_suffix("[]") == Some(c))
            {
                found.insert(c.to_string());
            }
        } else if let Ok(m) = dex.method(mh.target) {
            mark(ty(types, m.class), found);
            for t in proto(m.proto) {
                mark(t, found);
            }
        }
    };
    let Ok(data) = dex.class_data(def.class_data_off) else {
        return found;
    };
    for f in data.static_fields.iter().chain(&data.instance_fields) {
        if let Ok(x) = dex.field(f.field) {
            mark(ty(types, x.type_), &mut found);
        }
    }
    // Call sites already gone over: each names the same classes again.
    let mut sites: HashSet<u32> = HashSet::new();
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        if let Ok(x) = dex.method(m.method) {
            for t in proto(x.proto) {
                mark(t, &mut found);
            }
        }
        let Some((ins, ..)) = insns(dex, m.code_off) else {
            continue;
        };
        for i in &ins {
            match i.opcode {
                0x1c | 0x1f | 0x20 | 0x22..=0x25 => mark(ty(types, i.index), &mut found),
                0x52..=0x6d => {
                    let Ok(f) = dex.field(i.index) else {
                        continue;
                    };
                    let (c, t) = (ty(types, f.class), ty(types, f.type_));
                    mark(c, &mut found);
                    mark(t, &mut found);
                    // A constant written, or the array of them used.
                    if c != me
                        && enums.contains(c)
                        && ((matches!(i.opcode, 0x67..=0x6d) && t == c)
                            || t.strip_suffix("[]") == Some(c))
                    {
                        found.insert(c.to_string());
                    }
                }
                0x6e..=0x72 | 0x74..=0x78 => {
                    let Ok(x) = dex.method(i.index) else {
                        continue;
                    };
                    let c = ty(types, x.class);
                    mark(c, &mut found);
                    // A body's call of its enum's constructor (`plan` checks it): the
                    // marker parameter names a body class.
                    if bodies.get(me) == Some(&c) && dex.string(x.name).is_ok_and(|n| n == "<init>")
                    {
                        continue;
                    }
                    for t in proto(x.proto) {
                        mark(t, &mut found);
                    }
                }
                // Method handles, method types and call sites name what they hold.
                0xfa | 0xfb => {
                    for t in proto(i.index2) {
                        mark(t, &mut found);
                    }
                }
                0xfc | 0xfd if sites.insert(i.index) => {
                    let mut todo = dex.call_site(i.index).unwrap_or_default();
                    while let Some(v) = todo.pop() {
                        match v {
                            EncodedValue::MethodHandle(h) => handle(h, &mut found),
                            EncodedValue::MethodType(p) => {
                                for t in proto(p) {
                                    mark(t, &mut found);
                                }
                            }
                            EncodedValue::Type(t) => mark(ty(types, t), &mut found),
                            EncodedValue::Field(f) | EncodedValue::Enum(f) => {
                                if let Ok(x) = dex.field(f) {
                                    mark(ty(types, x.class), &mut found);
                                    mark(ty(types, x.type_), &mut found);
                                }
                            }
                            EncodedValue::Method(m) => {
                                if let Ok(x) = dex.method(m) {
                                    mark(ty(types, x.class), &mut found);
                                    for t in proto(x.proto) {
                                        mark(t, &mut found);
                                    }
                                }
                            }
                            EncodedValue::Array(a) => todo.extend(a),
                            _ => {}
                        }
                    }
                }
                0xfe => handle(i.index, &mut found),
                0xff => {
                    for t in proto(i.index) {
                        mark(t, &mut found);
                    }
                }
                _ => {}
            }
        }
    }
    found
}

/// The plan for enum class `def` with members `data`, or None when it is not of the
/// shapes handled.
pub fn plan(ctx: &Ctx, def: &ClassDef, data: &ClassData, inner: &[Inner]) -> Option<EnumPlan> {
    let raw = ctx.raw_ty(def.class);
    if def.access_flags & F::ENUM == 0
        || ctx.raw_ty(def.superclass) != "java.lang.Enum"
        || ctx.shared_enums.contains(raw)
    {
        return None;
    }
    let arr = format!("{raw}[]");
    let mut plan = EnumPlan::default();
    // The inner classes by their names (the first of a name), the ones a constant's body
    // already, and the constants' fields so far.
    let mut inner_at: HashMap<&str, usize> = HashMap::new();
    for (j, c) in inner.iter().enumerate() {
        inner_at.entry(&*c.raw).or_insert(j);
    }
    let mut used_bodies: HashSet<usize> = HashSet::new();
    let mut const_fields: HashSet<u32> = HashSet::new();
    // The constants' fields, by their names.
    let mut consts: HashMap<u32, String> = HashMap::new();
    for f in &data.static_fields {
        if f.access_flags & F::ENUM == 0 {
            continue;
        }
        let fid = ctx.dex.field(f.field).ok()?;
        let name = ctx.dex.string(fid.name).ok()?;
        let ty = ctx.raw_ty(fid.type_);
        if ty != raw {
            return None;
        }
        // The constant's name in the output, which must be the name it is made with
        // (checked below).
        consts.insert(f.field, ctx.members.field(raw, &name, ty).to_string());
    }
    if consts.is_empty() {
        return None;
    }
    let own_static = |idx: u32, ty: &str| -> bool {
        data.static_fields.iter().any(|f| f.field == idx)
            && ctx
                .dex
                .field(idx)
                .is_ok_and(|fid| ctx.raw_ty(fid.type_) == ty)
    };
    // The field `values()` copies.
    let mut values_field: Option<u32> = None;
    let mut clinit = None;
    let mut values_method: Option<(u32, u32)> = None;
    for m in &data.direct_methods {
        let (name, _, params, ret) = method(ctx, m.method)?;
        let is_static = m.access_flags & F::STATIC != 0;
        match name.as_str() {
            "<clinit>" => clinit = Some(m.code_off),
            "<init>" => {
                // First `super(name, ordinal)` or `this(name, ordinal, ...)`, those two
                // parameters read nowhere else.
                if params.get(..2) != Some(&["java.lang.String".to_string(), "int".to_string()])
                    || m.code_off == 0
                {
                    return None;
                }
                let (ins, regs, ins_n, _) = insns(ctx, m.code_off)?;
                let this = u32::from(regs.checked_sub(ins_n)?);
                let first = ins.first()?;
                let call = args(first);
                if !matches!(first.opcode, 0x70 | 0x76)
                    || call.get(..3) != Some(&[this, this + 1, this + 2])
                    || call
                        .get(3..)
                        .is_some_and(|rest| rest.iter().any(|&r| r == this + 1 || r == this + 2))
                {
                    return None;
                }
                let (cname, cclass, cparams, _) = method(ctx, first.index)?;
                let delegates = match (cname.as_str(), cclass.as_str()) {
                    ("<init>", "java.lang.Enum") => false,
                    ("<init>", c) if c == raw && cparams.get(..2) == params.get(..2) => true,
                    _ => return None,
                };
                if ins
                    .get(1..)?
                    .iter()
                    .any(|i| args(i).iter().any(|&r| r == this + 1 || r == this + 2))
                {
                    return None;
                }
                plan.ctors.insert(m.method, (first.offset, delegates));
            }
            "values" if params.is_empty() && ret == arr && is_static => {
                let (ins, ..) = insns(ctx, m.code_off)?;
                let ok = matches!(ins.as_slice(), [a, b, c, d, e]
                    if a.opcode == 0x62 && own_static(a.index, &arr)
                        && b.opcode == 0x6e
                        && method(ctx, b.index).is_some_and(|x| x.0 == "clone")
                        && c.opcode == 0x0c && d.opcode == 0x1f && e.opcode == 0x11);
                let a = ins.first().filter(|_| ok)?;
                values_field = Some(a.index);
                plan.methods.insert(m.method);
            }
            "valueOf" if params == ["java.lang.String"] && ret == raw && is_static => {
                let (ins, ..) = insns(ctx, m.code_off)?;
                let ok = matches!(ins.as_slice(), [a, b, c, d, e]
                    if a.opcode == 0x1c && ctx.raw_ty(a.index) == raw
                        && b.opcode == 0x71
                        && method(ctx, b.index)
                            .is_some_and(|x| x.0 == "valueOf" && x.1 == "java.lang.Enum")
                        && c.opcode == 0x0c && d.opcode == 0x1f && e.opcode == 0x11);
                if !ok {
                    return None;
                }
                plan.methods.insert(m.method);
            }
            _ if params.is_empty()
                && ret == arr
                && m.access_flags & (F::STATIC | F::SYNTHETIC) == F::STATIC | F::SYNTHETIC =>
            {
                values_method = Some((m.method, m.code_off));
            }
            _ => {}
        }
    }
    let values_field = values_field?;
    // The array field is left out: no other method may use it; the constants are
    // stored by `<clinit>` alone.
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        if plan.methods.contains(&m.method) || Some(m.code_off) == clinit || m.code_off == 0 {
            continue;
        }
        let (ins, ..) = insns(ctx, m.code_off)?;
        if ins.iter().any(|i| {
            (matches!(i.opcode, 0x60..=0x6d) && i.index == values_field)
                || (matches!(i.opcode, 0x67..=0x6d) && consts.contains_key(&i.index))
        }) {
            return None;
        }
    }
    // `<clinit>`: the constants, then the array of them.
    let (ins, _, _, has_tries) = insns(ctx, clinit?)?;
    if has_tries {
        return None;
    }
    let mut lits: HashMap<u32, Lit> = HashMap::new();
    // Literals loaded before a constant's `new`, skipped with it.
    let mut pending: Vec<u32> = Vec::new();
    // The constant each register holds (a constant just made, or one read).
    let mut holds: HashMap<u32, u32> = HashMap::new();
    // Synthetic constructors left out with the bodies that reach them.
    let mut markers: HashSet<u32> = HashSet::new();
    // The constants' `new` instructions (by offset) and their fields; and the registers
    // a constant with a body is made in (a variable of its class's type, not written).
    let mut made_at: HashMap<u32, u32> = HashMap::new();
    let mut body_regs: HashSet<u32> = HashSet::new();
    let mut k = 0;
    let at = |k: usize| ins.get(k);
    while let Some(i) = at(k) {
        if let Some(l) = lit_of(i) {
            let r = *i.regs().first()?;
            lits.insert(r, l);
            holds.remove(&r);
            pending.push(i.offset);
            k += 1;
            continue;
        }
        if i.opcode != 0x22 {
            break;
        }
        // The enum, or a subclass of it written as the constant's body.
        let made = ctx.raw_ty(i.index);
        let body = if made == raw {
            None
        } else {
            let j = *inner_at.get(made)?;
            let c = inner.get(j)?;
            if c.body.is_none() || used_bodies.contains(&j) {
                return None;
            }
            // Synthetic constructors of the enum it reaches are not written: they name
            // its class.
            for marker in plain_body(ctx, c.def?, made, raw, data)? {
                plan.ctors.remove(&marker);
                plan.methods.insert(marker);
                markers.insert(marker);
            }
            Some(j)
        };
        let inst = *i.regs().first()?;
        // Literals loaded for the call may come between.
        let mut j = k + 1;
        let mut loads = Vec::new();
        while let Some(c) = at(j) {
            let Some(l) = lit_of(c) else {
                break;
            };
            let r = *c.regs().first()?;
            if r == inst {
                return None;
            }
            lits.insert(r, l);
            holds.remove(&r);
            loads.push(c.offset);
            j += 1;
        }
        let (call, put) = (at(j)?, at(j + 1)?);
        let regs = args(call);
        if !matches!(call.opcode, 0x70 | 0x76)
            || regs.first() != Some(&inst)
            || put.opcode != 0x69
            || put.regs().first() != Some(&inst)
        {
            return None;
        }
        let (cname, cclass, ps, _) = method(ctx, call.index)?;
        if cname != "<init>" || cclass != made {
            return None;
        }
        let name = match lits.get(regs.get(1)?)? {
            Lit::Str(s) => ctx.dex.string(*s).ok()?.into_owned(),
            _ => return None,
        };
        match lits.get(regs.get(2)?)? {
            Lit::Int(o) if *o == plan.constants.len() as i64 => {}
            _ => return None,
        }
        if consts.get(&put.index) != Some(&name) || const_fields.contains(&put.index) {
            return None;
        }
        // The other arguments, one or two registers each.
        let mut cargs = Vec::new();
        let mut r = 3;
        let shown = shown_params(ctx, call.index)?;
        for (p, s) in ps.iter().zip(&shown).skip(2) {
            cargs.push(lit_text(ctx, *lits.get(regs.get(r)?)?, p, s)?);
            r += if matches!(p.as_str(), "long" | "double") {
                2
            } else {
                1
            };
        }
        if r != regs.len() {
            return None;
        }
        plan.constants.push((put.index, cargs));
        const_fields.insert(put.index);
        if let Some(j) = body {
            plan.bodies.insert(put.index, j);
            used_bodies.insert(j);
            body_regs.insert(inst);
        }
        made_at.insert(i.offset, put.index);
        plan.skip.extend(pending.drain(..));
        plan.skip.extend(loads);
        plan.skip.extend([i.offset, call.offset, put.offset]);
        lits.remove(&inst);
        holds.insert(inst, put.index);
        k = j + 2;
    }
    if plan.constants.len() != consts.len() {
        return None;
    }
    // Literals loaded after the last constant stay, and are read again below.
    let k = k.checked_sub(pending.len())?;
    let order: Vec<u32> = plan.constants.iter().map(|(f, _)| *f).collect();
    // The array: from a method building it, or built here; then stored.
    let (k, a) = match values_method {
        Some((vm, vcode)) if at(k).is_some_and(|c| c.opcode == 0x71 && c.index == vm) => {
            // That method lists the constants in order and returns them.
            let (vins, ..) = insns(ctx, vcode)?;
            let (end, a, items) = array_items(ctx, &vins, 0, &arr, &mut HashMap::new(), &consts)?;
            let ret = vins.get(end)?;
            if items != order || end + 1 != vins.len() || ret.opcode != 0x11 || ret.regs() != [a] {
                return None;
            }
            let (call, res) = (at(k)?, at(k + 1)?);
            if res.opcode != 0x0c {
                return None;
            }
            plan.values_at.insert(call.offset);
            plan.methods.insert(vm);
            (k + 2, *res.regs().first()?)
        }
        _ => {
            let (end, a, items) = array_items(ctx, &ins, k, &arr, &mut holds, &consts)?;
            if items != order {
                return None;
            }
            for i in ins.get(k..end)? {
                plan.skip.insert(i.offset);
            }
            (end, a)
        }
    };
    let put = at(k)?;
    if put.opcode != 0x69 || put.index != values_field || put.regs() != [a] {
        return None;
    }
    plan.skip.insert(put.offset);
    plan.fields.insert(values_field);
    // Registers last written by a skipped instruction may not be read after it (up to
    // the first jump: past it, any path could); a read of the array field is written as
    // `values()`.
    // (A register a constant's `new` wrote: read as the constant, as Java does.)
    let mut dirty: HashMap<u32, Option<(u32, u32)>> = HashMap::new();
    for i in ins.get(..=k)? {
        let Some(&r) = i.regs().first() else {
            continue;
        };
        if writes_first(i.opcode) || reads_and_writes_first(i.opcode) {
            let wide = writes_wide(i.opcode);
            if plan.skip.contains(&i.offset) && !plan.values_at.contains(&i.offset) {
                // None in a register a body's constant is made in (its variable is of
                // the body's class; kept to the register, which is stricter than needed).
                let constant = made_at
                    .get(&i.offset)
                    .filter(|_| !body_regs.contains(&r))
                    .map(|&f| (i.offset, f));
                dirty.insert(r, constant);
                if wide {
                    dirty.insert(r + 1, None);
                }
            } else {
                dirty.remove(&r);
                if wide {
                    dirty.remove(&(r + 1));
                }
            }
        }
    }
    for i in ins.get(k + 1..)? {
        if i.opcode == 0x62 && i.index == values_field {
            plan.values_at.insert(i.offset);
        }
        let regs = args(i);
        let (w, reads): (Option<u32>, &[u32]) = if writes_first(i.opcode) {
            (regs.first().copied(), regs.get(1..).unwrap_or(&[]))
        } else if reads_and_writes_first(i.opcode) {
            (regs.first().copied(), &regs)
        } else {
            (None, &regs)
        };
        let wide = reads_wide(i.opcode);
        if wide
            && reads
                .iter()
                .any(|r| dirty.contains_key(r) || dirty.contains_key(&(r + 1)))
        {
            return None;
        }
        for r in reads {
            match dirty.get(r) {
                Some(Some((at, f))) => {
                    plan.loads.insert(*at, *f);
                    dirty.remove(r);
                }
                Some(None) => return None,
                None => {}
            }
        }
        if let Some(w) = w {
            dirty.remove(&w);
            if writes_wide(i.opcode) {
                dirty.remove(&(w + 1));
            }
        }
        if matches!(i.opcode, 0x27..=0x2c | 0x32..=0x3d) && !dirty.is_empty() {
            return None;
        }
        // The array field and the constants are written nowhere else.
        if matches!(i.opcode, 0x67..=0x6d)
            && (i.index == values_field || consts.contains_key(&i.index))
        {
            return None;
        }
    }
    plan.fields.extend(consts.keys());
    // A body's class and the constructors left out are not written: nothing else of the
    // enum may name them.
    let bodies: HashSet<&str> = plan
        .bodies
        .values()
        .filter_map(|&j| inner.get(j))
        .map(|c| &*c.raw)
        .collect();
    if !bodies.is_empty() {
        let names_body = |t: &str| bodies.contains(t.trim_end_matches("[]"));
        for f in data.static_fields.iter().chain(&data.instance_fields) {
            if names_body(ctx.raw_ty(ctx.dex.field(f.field).ok()?.type_)) {
                return None;
            }
        }
        for m in data.direct_methods.iter().chain(&data.virtual_methods) {
            if plan.methods.contains(&m.method) {
                continue;
            }
            let (_, _, params, ret) = method(ctx, m.method)?;
            if params.iter().any(|p| names_body(p)) || names_body(&ret) {
                return None;
            }
            if m.code_off == 0 {
                continue;
            }
            let (mins, ..) = insns(ctx, m.code_off)?;
            let skipped = Some(m.code_off) == clinit;
            for i in &mins {
                if skipped && plan.skip.contains(&i.offset) {
                    continue;
                }
                let named = match i.opcode {
                    0x1c | 0x1f | 0x20 | 0x22..=0x25 => names_body(ctx.raw_ty(i.index)),
                    0x52..=0x6d => ctx.dex.field(i.index).is_ok_and(|f| {
                        names_body(ctx.raw_ty(f.class)) || names_body(ctx.raw_ty(f.type_))
                    }),
                    // Method handles and call sites may name anything.
                    0xfa..=0xff => true,
                    0x6e..=0x72 | 0x74..=0x78 => {
                        markers.contains(&i.index)
                            || method(ctx, i.index).is_some_and(|(_, c, p, r)| {
                                names_body(&c) || names_body(&r) || p.iter().any(|x| names_body(x))
                            })
                    }
                    _ => false,
                };
                if named {
                    return None;
                }
            }
        }
    }
    Some(plan)
}
