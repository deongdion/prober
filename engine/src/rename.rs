//! Display names for classes and packages.
//!
//! App class `a.Outer$Inner` becomes `a.Outer.Inner` and is nested in its outer class
//! when `a.Outer` is an app class (split at the last `$`). Invalid names get
//! valid aliases. Top-level names are unique even on case-insensitive file systems.
//! Planning is deterministic: it follows the input load order.

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

const RESERVED: &[&str] = &[
    "_",
    "abstract",
    "assert",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "goto",
    "if",
    "implements",
    "import",
    "instanceof",
    "int",
    "interface",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "strictfp",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "void",
    "volatile",
    "while",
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

/// A name from the input as written in code: identifier characters, `-` (Kotlin mangles
/// names with it) and any other non-ASCII character that is no space or control
/// (obfuscators use unassigned ones; they cannot end a token) kept, `<init>`/`<clinit>`
/// kept; ASCII punctuation, backslashes, spaces and control characters are written as
/// `_`, so a name cannot add code. Such names are returned as they are.
pub fn code_ident(s: &str) -> Cow<'_, str> {
    let ok = |c: char| {
        !c.is_control() && !c.is_whitespace() && (is_part(c) || c == '-' || !c.is_ascii())
    };
    if s == "<init>" || s == "<clinit>" || s.chars().all(ok) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.chars().map(|c| if ok(c) { c } else { '_' }).collect())
}

/// Keeps identifier characters only.
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| is_part(c) && !c.is_control())
        .collect()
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

/// Package for classes declared in the default package.
pub const DEFAULT_PACKAGE: &str = "defpackage";

/// Splits `pkg.Short` at the last dot.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) => (&name[..i], &name[i + 1..]),
        None => ("", name),
    }
}

/// Outer class candidate (raw) and inner short name, split at the last `$` of the short name.
pub(crate) fn split_inner(name: &str) -> Option<(String, &str)> {
    let (pkg, short) = split(name);
    let sep = short.rfind('$')?;
    if sep == 0 || sep == short.len() - 1 {
        return None;
    }
    let outer = if pkg.is_empty() {
        short[..sep].to_string()
    } else {
        format!("{pkg}.{}", &short[..sep])
    };
    Some((outer, &short[sep + 1..]))
}

#[derive(Default)]
pub struct ClassNames {
    /// Raw app class name -> display name, only where they differ.
    display: HashMap<Box<str>, Box<str>>,
    /// Display name -> raw app class name, where they differ.
    raw: HashMap<Box<str>, Box<str>>,
    /// Raw inner app class -> raw outer app class.
    pub outer: HashMap<Box<str>, Box<str>>,
    /// Raw app classes whose name was changed beyond `$` nesting.
    pub renamed: HashSet<Box<str>>,
    app: HashSet<Box<str>>,
}

/// The key a file system telling names apart by neither case nor composed form gives
/// path `s` (some take `ſ` for `s`, or a decomposed `é` for a composed one): composed
/// (NFC), case mapped up and down (`ß` to `ss`, `K` to `k`: as one, or as more, names
/// as alike as any such system does), composed again. Two paths with one key are taken
/// as the same file.
pub(crate) fn fold(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    let composed: String = s.nfc().collect();
    composed.to_uppercase().to_lowercase().nfc().collect()
}

/// The next `_n` suffix to try for each base name, so taking many names of one base is
/// linear, not quadratic. Valid while the names taken only grow: every suffix below the
/// one remembered was taken when it was passed and still is, so the first free one is the
/// same as a search from 1.
#[derive(Default)]
pub(crate) struct Suffixes(HashMap<String, u64>);

impl Suffixes {
    /// The first `n >= 1` (from where `key` left off) for which `taken(n)` is false.
    pub(crate) fn first_free(&mut self, key: &str, taken: impl Fn(u64) -> bool) -> u64 {
        let n = self.0.entry(key.to_string()).or_insert(1);
        while taken(*n) {
            *n += 1;
        }
        let free = *n;
        *n += 1;
        free
    }
}

#[derive(Default)]
struct Planner {
    memo: HashMap<String, String>,
    /// Suffixes handed out per base, for `packages_folded`, `taken_top` and `siblings`.
    suffixes: Suffixes,
    taken_top: HashSet<String>,
    siblings: HashMap<String, HashSet<String>>,
    /// Original package prefix -> alias prefix.
    packages: HashMap<String, String>,
    /// Case-folded alias of every package prefix in use.
    packages_folded: HashSet<String>,
    /// Source simple names of local classes.
    source: HashMap<String, String>,
    /// Preferred raw names (from a mapping file), by raw name.
    alias: HashMap<String, String>,
    /// Readable aliases for short names (`--deobf`).
    deobf: Option<crate::mapping::Deobf>,
    deobf_counter: u32,
    /// Set while planning a name taken from a mapping file: original names are not
    /// renamed by `deobf`.
    original: bool,
    /// Classes with a preferred name (also when it equals the raw name, as for classes a
    /// mapping keeps): their names are original.
    mapped: HashSet<String>,
}

/// True for an Android resource class (`R`, `R$id`, ...), which `deobf` leaves alone.
pub fn is_r_class(raw: &str) -> bool {
    let short = raw.rsplit('.').next().unwrap_or(raw);
    short == "R" || short.starts_with("R$")
}

/// A first package segment that is a country-code top-level domain (`io`, `de`, `kr`):
/// part of a reverse domain name, which `deobf` leaves alone.
fn is_tld_segment(pkg_prefix: &str, seg: &str) -> bool {
    pkg_prefix == seg && seg.len() == 2 && seg.bytes().all(|b| b.is_ascii_lowercase())
}

impl Planner {
    fn deobf_wants(&self, name: &str) -> bool {
        !self.original && self.deobf.is_some_and(|d| d.wants(name))
    }

    /// Valid package alias, unique per case-folded prefix (case-insensitive file systems).
    fn package(&mut self, pkg: &str) -> String {
        if pkg.is_empty() {
            // Classes in the default package cannot be imported; move them.
            return self.package(DEFAULT_PACKAGE);
        }
        if let Some(a) = self.packages.get(pkg) {
            return a.clone();
        }
        let mut orig = String::new();
        let mut alias = String::new();
        for seg in pkg.split('.') {
            if !orig.is_empty() {
                orig.push('.');
            }
            orig.push_str(seg);
            if let Some(a) = self.packages.get(&orig) {
                alias = a.clone();
                continue;
            }
            let base = match fix_package_segment(seg) {
                Some(f) => f,
                None if self.deobf_wants(seg) && !is_tld_segment(&orig, seg) => {
                    self.deobf_counter += 1;
                    format!("p{:03}{seg}", self.deobf_counter)
                }
                None => seg.to_string(),
            };
            let join = |s: &str| {
                if alias.is_empty() {
                    s.to_string()
                } else {
                    format!("{alias}.{s}")
                }
            };
            let mut cand = join(&base);
            if self.packages_folded.contains(&fold(&cand)) {
                let folded = &self.packages_folded;
                let key = format!("p\0{}", fold(&cand));
                let n = self.suffixes.first_free(&key, |n| {
                    folded.contains(&fold(&join(&format!("{base}_{n}"))))
                });
                cand = join(&format!("{base}_{n}"));
            }
            self.packages_folded.insert(fold(&cand));
            self.packages.insert(orig.clone(), cand.clone());
            alias = cand;
        }
        alias
    }
}

impl ClassNames {
    /// Plans names for app classes given in load order (first definition wins).
    /// `has_method(class, name)` tells whether app class `class` declares a method `name`;
    /// it places local classes `Outer$method$1` into `Outer` when `Outer$method` is no class.
    pub fn plan<'a>(
        classes: impl Iterator<Item = &'a str>,
        has_method: impl Fn(&str, &str) -> bool,
    ) -> Self {
        Self::plan_with(classes, has_method, |_| None)
    }

    /// Like [`plan`](Self::plan); `source_name(class)` gives the simple name recorded in the
    /// class's `InnerClass` annotation. It names local classes (`Outer$1Local` -> `Local`)
    /// when it is a valid identifier and the raw name ends with it.
    pub fn plan_with<'a>(
        classes: impl Iterator<Item = &'a str>,
        has_method: impl Fn(&str, &str) -> bool,
        source_name: impl Fn(&str) -> Option<String>,
    ) -> Self {
        Self::plan_full(classes, has_method, source_name, |_| None, None)
    }

    /// Like [`plan_with`](Self::plan_with); `alias(class)` gives a preferred raw name (from
    /// a mapping file) and `deobf` renames short names readably. A preferred name moves a
    /// top-level class to its package; for a nested class only its simple name is used.
    pub fn plan_full<'a>(
        classes: impl Iterator<Item = &'a str>,
        has_method: impl Fn(&str, &str) -> bool,
        source_name: impl Fn(&str) -> Option<String>,
        alias: impl Fn(&str) -> Option<String>,
        deobf: Option<crate::mapping::Deobf>,
    ) -> Self {
        let order: Vec<&str> = classes.collect();
        let mut names = ClassNames {
            app: order.iter().map(|&c| c.into()).collect(),
            ..Default::default()
        };
        for &c in &order {
            if let Some((outer, _)) = split_inner(c) {
                if names.app.contains(outer.as_str()) {
                    names.outer.insert(c.into(), outer.into_boxed_str());
                } else if let Some((upper, method)) = split_inner(&outer)
                    && names.app.contains(upper.as_str())
                    && has_method(&upper, method)
                {
                    names.outer.insert(c.into(), upper.into_boxed_str());
                }
            }
        }
        let mut p = Planner {
            deobf,
            ..Default::default()
        };
        for &c in &order {
            if let Some(a) = alias(c) {
                p.mapped.insert(c.to_string());
                if a != c {
                    p.alias.insert(c.to_string(), a);
                }
            }
        }
        for &c in &order {
            if names.outer.contains_key(c)
                && let (Some(n), Some((_, short))) = (source_name(c), split_inner(c))
                && is_valid_identifier(&n)
                && short != n
                && short.ends_with(n.as_str())
            {
                p.source.insert(c.to_string(), n);
            }
        }
        // Packages first, so class names can avoid every package name; packages of mapped
        // classes before the others, so that an original package name is never replaced
        // by a `deobf` alias planned for an unmapped class.
        for mapped_pass in [true, false] {
            for &c in &order {
                if !names.outer.contains_key(c) && p.mapped.contains(c) == mapped_pass {
                    let name = p.alias.get(c).cloned().unwrap_or_else(|| c.to_string());
                    p.original = mapped_pass;
                    p.package(split(&name).0);
                    p.original = false;
                }
            }
        }
        for &c in &order {
            names.resolve(c, &mut p);
        }
        for (raw, disp) in p.memo {
            if raw != disp {
                names.raw.insert(disp.clone().into(), raw.clone().into());
                names
                    .display
                    .insert(raw.into_boxed_str(), disp.into_boxed_str());
            }
        }
        names
    }

    fn resolve(&mut self, raw: &str, p: &mut Planner) -> String {
        if let Some(d) = p.memo.get(raw) {
            return d.clone();
        }
        let disp = match self.outer.get(raw).map(|o| o.to_string()) {
            Some(outer_raw) => {
                let outer_disp = self.resolve(&outer_raw, p);
                let short = split_inner(raw).map_or_else(|| split(raw).1, |(_, s)| s);
                let mapped = p.alias.get(raw).map(|a| {
                    let s = split_inner(a).map(|(_, s)| s.to_string());
                    s.unwrap_or_else(|| split(a).1.to_string())
                });
                // An original anonymous (`1`) or local (`1Local`) class name: `Local`, or
                // the fixed form of an anonymous number.
                let mapped = mapped.map(|m| {
                    let t = m.trim_start_matches(|c: char| c.is_ascii_digit());
                    if is_valid_identifier(t) {
                        t.to_string()
                    } else {
                        fix_class_name(&m).unwrap_or(m)
                    }
                });
                let is_mapped = p.mapped.contains(raw);
                let r_class = is_r_class(&outer_raw);
                let fixed = mapped
                    .filter(|m| is_valid_identifier(m))
                    .or_else(|| p.source.get(raw).cloned())
                    .or_else(|| fix_class_name(short))
                    .or_else(|| {
                        (!is_mapped && !r_class && p.deobf_wants(short)).then(|| {
                            p.deobf_counter += 1;
                            format!("C{:04}{}", p.deobf_counter, clean(short))
                        })
                    });
                let base = fixed.clone().unwrap_or_else(|| short.to_string());
                // Unique among siblings and different from every enclosing simple name.
                let enclosing = |c: &str| outer_disp.split('.').any(|s| s == c);
                let taken = p.siblings.entry(outer_disp.clone()).or_default();
                let mut cand = base.clone();
                if taken.contains(&cand) || enclosing(&cand) {
                    let key = format!("s\0{outer_disp}\0{base}");
                    let n = p.suffixes.first_free(&key, |n| {
                        let c = format!("{base}_{n}");
                        taken.contains(&c) || enclosing(&c)
                    });
                    cand = format!("{base}_{n}");
                }
                taken.insert(cand.clone());
                if fixed.is_some() || cand != base {
                    self.renamed.insert(raw.into());
                }
                format!("{outer_disp}.{cand}")
            }
            None => {
                let is_mapped = p.mapped.contains(raw);
                let name = p.alias.get(raw).cloned().unwrap_or_else(|| raw.to_string());
                let (pkg, short) = split(&name);
                p.original = is_mapped;
                let pkg_alias = p.package(pkg);
                p.original = false;
                let short_alias = fix_class_name(short)
                    .or_else(|| {
                        (!is_mapped && !is_r_class(raw) && p.deobf_wants(short)).then(|| {
                            p.deobf_counter += 1;
                            format!("C{:04}{}", p.deobf_counter, clean(short))
                        })
                    })
                    .unwrap_or_else(|| short.to_string());
                let join = |s: &str| {
                    if pkg_alias.is_empty() {
                        s.to_string()
                    } else {
                        format!("{pkg_alias}.{s}")
                    }
                };
                let mut full = join(&short_alias);
                let mut folded = fold(&full);
                // Unique on case-insensitive file systems and never equal to a package name.
                if p.taken_top.contains(&folded) || p.packages_folded.contains(&folded) {
                    let (top, pkgs) = (&p.taken_top, &p.packages_folded);
                    let key = format!("t\0{folded}");
                    let n = p.suffixes.first_free(&key, |n| {
                        let f = fold(&join(&format!("{short_alias}_{n}")));
                        top.contains(&f) || pkgs.contains(&f)
                    });
                    full = join(&format!("{short_alias}_{n}"));
                    folded = fold(&full);
                }
                p.taken_top.insert(folded);
                if full != raw {
                    self.renamed.insert(raw.into());
                }
                full
            }
        };
        p.memo.insert(raw.to_string(), disp.clone());
        disp
    }

    /// The raw name of the app class displayed as `display`, where they differ.
    pub fn app_raw(&self, display: &str) -> Option<&str> {
        self.raw.get(display).map(|r| &**r)
    }

    /// True if `raw` is an app class nested in another app class.
    pub fn is_inner(&self, raw: &str) -> bool {
        self.outer.contains_key(raw)
    }

    /// Whether raw class `raw` is one of the app's.
    pub fn is_app(&self, raw: &str) -> bool {
        self.app.contains(raw)
    }

    /// Display name for any class name (app or not). Arrays keep their `[]` suffix.
    pub fn display<'s>(&'s self, raw: &'s str) -> Cow<'s, str> {
        let base = raw.trim_end_matches("[]");
        let dims = &raw[base.len()..];
        if let Some(d) = self.display.get(base) {
            return if dims.is_empty() {
                Cow::Borrowed(d)
            } else {
                Cow::Owned(format!("{d}{dims}"))
            };
        }
        if self.app.contains(base) {
            return Cow::Borrowed(raw);
        }
        // Non-app class: nest at every `$` split. Its names are not renamed;
        // characters that are no part of a name are written as `_`.
        match split_inner(base) {
            Some((outer, inner)) => {
                let o = self.display(&outer).into_owned();
                Cow::Owned(format!("{o}.{}{dims}", code_ident(inner)))
            }
            None => {
                let parts: Vec<Cow<str>> = base.split('.').map(code_ident).collect();
                if parts.iter().all(|p| matches!(p, Cow::Borrowed(_))) {
                    Cow::Borrowed(raw)
                } else {
                    Cow::Owned(format!("{}{dims}", parts.join(".")))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_keys() {
        // Case, long s, sharp s, the Kelvin sign, composed or not: one key each.
        assert_eq!(fold("a/Sx.java"), fold("a/sx.java"));
        assert_eq!(fold("\u{17f}x"), fold("sx"));
        assert_eq!(fold("Stra\u{df}e"), fold("STRASSE"));
        assert_eq!(fold("\u{212a}"), fold("k"));
        assert_eq!(fold("\u{e9}x"), fold("e\u{301}x"));
        // Names told apart by more stay apart.
        assert_ne!(fold("ex"), fold("\u{e9}x"));
        assert_ne!(fold("sx"), fold("tx"));
    }

    #[test]
    fn code_names() {
        assert_eq!(code_ident("getFoo-abc12"), "getFoo-abc12");
        assert_eq!(code_ident("<init>"), "<init>");
        assert_eq!(code_ident("a{} class X {"), "a___class_X__");
        assert_eq!(code_ident(r"x\u002a"), "x_u002a");
        assert_eq!(code_ident("a\nb"), "a_b");
    }

    #[test]
    fn class_names() {
        assert_eq!(fix_class_name("Foo"), None);
        assert_eq!(
            fix_class_name("0668").as_deref(),
            Some("AnonymousClass0668")
        );
        assert_eq!(fix_class_name("08X7").as_deref(), Some("C08X7"));
        assert_eq!(fix_class_name("int").as_deref(), Some("Cint"));
    }

    #[test]
    fn case_collisions_get_unique_aliases() {
        let n = ClassNames::plan(
            ["X.08X7", "X.08x7", "X.Foo", "X.foo"].into_iter(),
            |_, _| false,
        );
        assert_eq!(n.display("X.08X7"), "X.C08X7");
        assert_eq!(n.display("X.08x7"), "X.C08x7_1");
        assert_eq!(n.display("X.Foo"), "X.Foo");
        assert_eq!(n.display("X.foo"), "X.foo_1");
    }

    #[test]
    fn inner_classes() {
        let n = ClassNames::plan(
            [
                "a.Outer$1",
                "a.Outer",
                "a.Outer$In",
                "a.Outer$In$In",
                "a.Lone$X",
                "a.B$$Lambda0",
                "a.Outer$run$1",
            ]
            .into_iter(),
            |c, m| c == "a.Outer" && m == "run",
        );
        assert_eq!(n.display("a.Outer$run$1"), "a.Outer.AnonymousClass1_1");
        assert_eq!(n.display("a.Outer$1"), "a.Outer.AnonymousClass1");
        assert_eq!(n.display("a.Outer$In"), "a.Outer.In");
        assert_eq!(n.display("a.Outer$In$In"), "a.Outer.In.In_1");
        assert_eq!(n.display("a.Outer$In[][]"), "a.Outer.In[][]");
        assert_eq!(n.display("a.Lone$X"), "a.Lone$X");
        assert_eq!(n.display("a.B$$Lambda0"), "a.B$$Lambda0");
        assert_eq!(
            n.display("android.os.Build$VERSION"),
            "android.os.Build.VERSION"
        );
        assert_eq!(
            n.outer.get("a.Outer$In$In").map(|s| &**s),
            Some("a.Outer$In")
        );
        assert!(!n.renamed.contains("a.Outer$In"));
        assert!(n.renamed.contains("a.Outer$1"));
        let d = ClassNames::plan(["Top", "Top$In"].into_iter(), |_, _| false);
        assert_eq!(d.display("Top"), "defpackage.Top");
        assert_eq!(d.display("Top$In"), "defpackage.Top.In");
        let l = ClassNames::plan_with(
            ["a.O", "a.O$1Local", "a.O$2Local", "a.O$1"].into_iter(),
            |_, _| false,
            |c| match c {
                "a.O$1Local" | "a.O$2Local" => Some("Local".into()),
                "a.O$1" => Some("Bogus".into()),
                _ => None,
            },
        );
        assert_eq!(l.display("a.O$1Local"), "a.O.Local");
        assert_eq!(l.display("a.O$2Local"), "a.O.Local_1");
        assert_eq!(l.display("a.O$1"), "a.O.AnonymousClass1");
        let c = ClassNames::plan(
            [
                "t.Pkg.Z",
                "t.pkg.Z",
                "t.clash",
                "t.clash.In",
                "a.B$x",
                "a.B$X",
                "a.B",
            ]
            .into_iter(),
            |_, _| false,
        );
        assert_eq!(c.display("t.Pkg.Z"), "t.Pkg.Z");
        assert_eq!(c.display("t.pkg.Z"), "t.pkg_1.Z");
        assert_eq!(c.display("t.clash"), "t.clash_1");
        assert_eq!(c.display("t.clash.In"), "t.clash.In");
        assert_eq!(c.display("a.B$x"), "a.B.x");
        assert_eq!(c.display("a.B$X"), "a.B.X");
    }
}
