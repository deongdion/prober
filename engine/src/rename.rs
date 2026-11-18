//! Valid-identifier aliases for classes and packages.
//!
//! Every alias is deterministic (input load order) and unique even on case-insensitive
//! file systems. The original name stays available for output comments.

use std::collections::{HashMap, HashSet};

const RESERVED: &[&str] = &[
    "_", "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class",
    "const", "continue", "default", "do", "double", "else", "enum", "extends", "false", "final",
    "finally", "float", "for", "goto", "if", "implements", "import", "instanceof", "int",
    "interface", "long", "native", "new", "null", "package", "private", "protected", "public",
    "return", "short", "static", "strictfp", "super", "switch", "synchronized", "this", "throw",
    "throws", "transient", "true", "try", "void", "volatile", "while",
];

fn is_start(c: char) -> bool {
    c == '$' || c == '_' || unicode_ident::is_xid_start(c)
}

fn is_part(c: char) -> bool {
    c == '$' || unicode_ident::is_xid_continue(c)
}

/// True for a valid, non-reserved Java identifier.
pub fn is_valid_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if is_start(c) => {}
        _ => return false,
    }
    chars.all(is_part) && !RESERVED.contains(&s)
}

/// Keeps identifier characters only.
fn clean(s: &str) -> String {
    s.chars().filter(|&c| is_part(c) && !c.is_control()).collect()
}

/// Valid alias for a class short name, or `None` if it is already valid.
pub fn fix_class_name(name: &str) -> Option<String> {
    if is_valid_identifier(name) {
        return None;
    }
    if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
        return Some(format!("AnonymousClass{name}"));
    }
    let c = clean(name);
    Some(match c.chars().next() {
        Some(f) if is_start(f) && f != '$' && !RESERVED.contains(&c.as_str()) => c,
        _ => format!("C{c}"),
    })
}

/// Valid alias for a package segment, or `None` if it is already valid.
pub fn fix_package_segment(seg: &str) -> Option<String> {
    if is_valid_identifier(seg) {
        return None;
    }
    let c = clean(seg);
    Some(match c.chars().next() {
        Some(f) if is_start(f) && !RESERVED.contains(&c.as_str()) => c,
        _ => format!("p{c}"),
    })
}

/// Plans aliases for `classes` (Java names, load order). Returns only changed names.
pub fn plan_class_aliases<'a>(classes: impl Iterator<Item = &'a str>) -> HashMap<Box<str>, Box<str>> {
    let mut aliases = HashMap::new();
    let mut taken_exact: HashSet<String> = HashSet::new();
    let mut taken_folded: HashSet<String> = HashSet::new();
    let mut pkg_cache: HashMap<String, String> = HashMap::new();
    for name in classes {
        let (pkg, short) = match name.rfind('.') {
            Some(i) => (&name[..i], &name[i + 1..]),
            None => ("", name),
        };
        let pkg_alias = pkg_cache
            .entry(pkg.to_string())
            .or_insert_with(|| {
                pkg.split('.')
                    .map(|s| fix_package_segment(s).unwrap_or_else(|| s.to_string()))
                    .collect::<Vec<_>>()
                    .join(".")
            })
            .clone();
        let short_alias = fix_class_name(short).unwrap_or_else(|| short.to_string());
        let join = |s: &str| if pkg_alias.is_empty() { s.to_string() } else { format!("{pkg_alias}.{s}") };
        let mut full = join(&short_alias);
        let mut n = 1;
        while taken_exact.contains(&full) || taken_folded.contains(&full.to_lowercase()) {
            full = join(&format!("{short_alias}_{n}"));
            n += 1;
        }
        taken_folded.insert(full.to_lowercase());
        taken_exact.insert(full.clone());
        if full != name {
            aliases.insert(name.into(), full.into_boxed_str());
        }
    }
    aliases
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_names() {
        assert_eq!(fix_class_name("Foo"), None);
        assert_eq!(fix_class_name("0668").as_deref(), Some("AnonymousClass0668"));
        assert_eq!(fix_class_name("08X7").as_deref(), Some("C08X7"));
        assert_eq!(fix_class_name("int").as_deref(), Some("Cint"));
    }

    #[test]
    fn case_collisions_get_unique_aliases() {
        let a = plan_class_aliases(["X.08X7", "X.08x7", "X.Foo", "X.foo"].into_iter());
        assert_eq!(a.get("X.08X7").map(|s| &**s), Some("X.C08X7"));
        assert_eq!(a.get("X.08x7").map(|s| &**s), Some("X.C08x7_1"));
        assert_eq!(a.get("X.Foo"), None);
        assert_eq!(a.get("X.foo").map(|s| &**s), Some("X.foo_1"));
    }
}
