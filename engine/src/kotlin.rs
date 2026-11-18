//! Names recovered from Kotlin compiler output: the class name stored in `kotlin.Metadata`,
//! and field names from the `toString()` of data classes (`User(name=…, age=…)`), which
//! survive obfuscation because they are string constants.

use crate::dex::{DexFile, insn::Item, value::EncodedValue};

const METADATA: &str = "kotlin.Metadata";

/// The class name in `kotlin.Metadata.d2[0]` (`com/example/User` or `Lcom/example/User;`),
/// as a dotted name, if it can be an alias of `raw`: a valid name with the same package
/// depth, a different simple name, no `$`, and not in `java.`.
pub fn class_alias(dex: &DexFile, types: &[Box<str>], def_idx: u32, raw: &str) -> Option<String> {
    let def = dex.class_def(def_idx).ok()?;
    let dir = dex.annotations_directory(def.annotations_off).ok()?;
    let a = dir
        .class
        .iter()
        .find(|a| types.get(a.type_ as usize).map(|s| &**s) == Some(METADATA))?;
    // Only class metadata (`k == 1`, the default) names a class; file facades and
    // synthetic classes (`k` 2..5) put other names in `d2`.
    let kind = a
        .elements
        .iter()
        .find_map(|(name, v)| (dex.string(*name).ok()? == "k").then_some(v));
    if let Some(k) = kind
        && !matches!(k, EncodedValue::Int(1))
    {
        return None;
    }
    let d2 = a
        .elements
        .iter()
        .find_map(|(name, v)| (dex.string(*name).ok()? == "d2").then_some(v))?;
    let EncodedValue::Array(items) = d2 else {
        return None;
    };
    let Some(EncodedValue::String(s)) = items.first() else {
        return None;
    };
    let s = dex.string(*s).ok()?;
    let s = s.trim();
    let s = s
        .strip_prefix('L')
        .and_then(|x| x.strip_suffix(';'))
        .unwrap_or(s);
    let name = s.replace('/', ".");
    let (pkg, short) = name.rsplit_once('.').unwrap_or(("", &name));
    let (rpkg, rshort) = raw.rsplit_once('.').unwrap_or(("", raw));
    let depth = |p: &str| {
        if p.is_empty() {
            0
        } else {
            p.split('.').count()
        }
    };
    let valid = !name.contains('$')
        && name.split('.').all(crate::rename::is_valid_identifier)
        && short != rshort
        && depth(pkg) == depth(rpkg)
        && !pkg.starts_with("java.")
        && pkg != "java";
    valid.then_some(name)
}

/// Field names from the data-class `toString()` of class `def_idx`:
/// (field name, field type as a raw name, recovered name). Only fields of the class itself.
pub fn tostring_fields(
    dex: &DexFile,
    types: &[Box<str>],
    def_idx: u32,
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let Ok(def) = dex.class_def(def_idx) else {
        return out;
    };
    let Ok(data) = dex.class_data(def.class_data_off) else {
        return out;
    };
    let ty = |i: u32| types.get(i as usize).map(|s| &**s).unwrap_or("?");
    let m = data.virtual_methods.iter().find(|m| {
        let Ok(id) = dex.method(m.method) else {
            return false;
        };
        let Ok(p) = dex.proto(id.proto) else {
            return false;
        };
        dex.string(id.name).is_ok_and(|n| n == "toString")
            && p.parameters_off == 0
            && ty(p.return_type) == "java.lang.String"
    });
    let Some(m) = m else { return out };
    if m.code_off == 0 {
        return out;
    }
    let Ok(code) = dex.code_item(m.code_off) else {
        return out;
    };
    let mut started = false;
    let mut pending: Option<String> = None;
    for item in code.insns.iter() {
        let Ok(Item::Insn(insn)) = item else { break };
        match insn.opcode {
            // const-string, const-string/jumbo
            0x1a | 0x1b => {
                let Ok(s) = dex.string(insn.index) else {
                    continue;
                };
                if !started {
                    // `Name(field=`: the start of a data-class string.
                    let Some((cls, rest)) = s.split_once('(') else {
                        return out;
                    };
                    if !crate::rename::is_valid_identifier(cls) {
                        return out;
                    }
                    let Some(field) = rest.strip_suffix('=') else {
                        return out;
                    };
                    started = true;
                    pending = Some(field.to_string());
                } else if let Some(f) = s.strip_prefix(", ").and_then(|r| r.strip_suffix('=')) {
                    pending = Some(f.to_string());
                }
            }
            // iget variants: the field read after a `name=` string carries that name.
            0x52..=0x58 => {
                let (Some(alias), Ok(f)) = (pending.take(), dex.field(insn.index)) else {
                    continue;
                };
                if f.class != def.class || !crate::rename::is_valid_identifier(&alias) {
                    continue;
                }
                if let Ok(name) = dex.string(f.name) {
                    out.push((name.into_owned(), ty(f.type_).to_string(), alias));
                }
            }
            _ => {}
        }
    }
    out
}
