//! Restructure mode: the classes a class file names written by their short names where
//! Java reads those as the same classes, with the imports that takes.

use std::collections::{HashMap, HashSet};

use crate::hierarchy::Hierarchy;
use crate::rename::ClassNames;

/// Names that are no class.
const PRIMITIVES: [&str; 9] = [
    "boolean", "byte", "char", "short", "int", "long", "float", "double", "void",
];

/// Ancestors looked at for one class file, at most (past them, no more are added).
const MAX_ANCESTORS: usize = 10_000;

/// The classes of a run (those its inputs name and the platform's) by the names written.
#[derive(Default)]
pub struct ClassIndex {
    /// Name as written -> raw name.
    raw: HashMap<Box<str>, Box<str>>,
    /// Raw name -> name as written.
    shown: HashMap<Box<str>, Box<str>>,
    /// Raw class -> raw class it is a member of.
    outer: HashMap<Box<str>, Box<str>>,
    /// Raw class -> raw names of its member classes.
    members: HashMap<Box<str>, Vec<Box<str>>>,
    /// Package -> simple names of its top-level classes.
    packages: HashMap<Box<str>, HashSet<Box<str>>>,
    /// Raw class (of the inputs) -> names of its fields as written.
    fields: HashMap<Box<str>, Vec<Box<str>>>,
}

/// `name` split at its last `.`: what comes before it (empty for none) and after.
fn split_last(name: &str) -> (&str, &str) {
    name.rsplit_once('.').unwrap_or(("", name))
}

impl ClassIndex {
    /// The classes of `types` (raw names, each dex's) and of the platform, with the
    /// fields of the inputs' classes (raw class -> field names as written).
    pub fn new(
        types: &[Vec<Box<str>>],
        names: &ClassNames,
        hierarchy: &Hierarchy,
        fields: HashMap<Box<str>, Vec<Box<str>>>,
    ) -> Self {
        let mut ix = ClassIndex {
            fields,
            ..ClassIndex::default()
        };
        let platform = hierarchy.platform().classes.iter().map(|c| &*c.name);
        let info = |raw: &str| {
            let outer = match names.outer.get(raw) {
                Some(o) => Some(o.to_string()),
                None if !names.is_app(raw) => crate::rename::split_inner(raw).map(|(o, _)| o),
                None => None,
            };
            (names.display(raw).into_owned(), outer)
        };
        for raw in types.iter().flatten().map(|t| &**t).chain(platform) {
            ix.add(raw, &info);
        }
        ix
    }

    /// Class `raw` and those it is a member of (`info`: a raw class's name as written
    /// and the raw class it is a member of).
    fn add(&mut self, raw: &str, info: &dyn Fn(&str) -> (String, Option<String>)) {
        let mut cur = raw.to_string();
        loop {
            if self.shown.contains_key(cur.as_str())
                || cur.ends_with(']')
                || PRIMITIVES.contains(&cur.as_str())
                || cur.starts_with("type@")
            {
                return;
            }
            let (shown, outer) = info(&cur);
            self.raw.insert(shown.clone().into(), cur.clone().into());
            self.shown.insert(cur.clone().into(), shown.clone().into());
            match outer {
                Some(o) => {
                    self.members
                        .entry(o.clone().into())
                        .or_default()
                        .push(cur.clone().into());
                    self.outer.insert(cur.into(), o.clone().into());
                    cur = o;
                }
                None => {
                    let (pkg, simple) = split_last(&shown);
                    self.packages
                        .entry(pkg.into())
                        .or_default()
                        .insert(simple.into());
                    return;
                }
            }
        }
    }

    /// Simple name of raw class `raw` (as written).
    fn simple<'s>(&'s self, raw: &'s str) -> &'s str {
        split_last(self.shown.get(raw).map_or(raw, |s| &**s)).1
    }

    /// Raw classes from the top-level one holding raw class `raw` down to it.
    fn path<'s>(&'s self, raw: &'s str) -> Vec<&'s str> {
        let mut path = vec![raw];
        let mut cur = raw;
        while let Some(o) = self.outer.get(cur) {
            // A loop of members (not in valid input) ends the path.
            if path.contains(&&**o) {
                break;
            }
            path.push(o);
            cur = o;
        }
        path.reverse();
        path
    }
}

/// Whether the name at `at` in `text` is that of a class declared there.
fn declared_at(text: &str, at: usize) -> bool {
    let before = text.get(..at).unwrap_or("").trim_end();
    ["class", "interface", "enum"].iter().any(|k| {
        before.strip_suffix(k).is_some_and(|b| {
            !b.chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$')
        })
    })
}

/// Class file `text` (top-level class `top`, raw, with its package line first) with
/// the classes it names written short where Java reads the short name as the same
/// class, and the imports that takes after its package line:
/// - a class of the file: by its path from a member of the top-level class (that class
///   by its own name), where no other class of the file has that member's name and
///   nothing else goes by it; from the top-level class in that class's header (its
///   members are not seen there) and where that class is generic (a member's simple
///   name would take its type arguments);
/// - another class: by its path from its top-level class, by that class's simple name
///   where nothing else of the file goes by it (no other class it names, no variable or
///   type variable it uses or field it inherits, no package a name of it starts with,
///   no class it declares or inherits as a member, no other top-level class of its
///   package) and the class is not of the default package; imported unless of the
///   file's package or `java.lang`.
///
/// `parents`: the raw classes a raw class extends and implements.
pub fn shorten<'a>(
    text: &'a str,
    top: &'a str,
    ix: &'a ClassIndex,
    parents: impl Fn(&str) -> Option<&'a [Box<str>]>,
) -> String {
    let Some(top_shown) = ix.shown.get(top) else {
        return text.to_string();
    };
    let (pkg, _) = split_last(top_shown);
    // The package line stays as it is.
    let from = if text.starts_with("package ") {
        text.find('\n').map_or(text.len(), |i| i + 1)
    } else {
        0
    };
    // The file's classes: the top-level one and its members, at any depth.
    let mut own: Vec<&str> = vec![top];
    let mut own_set: HashSet<&str> = HashSet::from([top]);
    let mut k = 0;
    while let Some(&c) = own.get(k) {
        k += 1;
        for x in ix.members.get(c).into_iter().flatten() {
            if own_set.insert(x) {
                own.push(x);
            }
        }
    }
    let mut declared: HashMap<&str, usize> = HashMap::new();
    for &c in &own {
        *declared.entry(ix.simple(c)).or_default() += 1;
    }
    // Names joined by bare dots: a class (the longest start naming one) and what it
    // holds, or a name used otherwise.
    let ids = super::simple::identifiers(text);
    // Each: where it starts and ends, the class, the first name.
    let mut uses: Vec<(usize, usize, &str, &str)> = Vec::new();
    // Names of variables and type variables (no method's: those don't hide a class).
    let mut used: HashSet<&str> = HashSet::new();
    // Names the dotted names of the file start with.
    let mut roots: HashSet<&str> = HashSet::new();
    // Where the top-level class's body starts (its header and annotations are before).
    let mut body = None;
    let mut i = 0;
    while let Some(&(at, w, member)) = ids.get(i) {
        i += 1;
        if member {
            continue;
        }
        let mut end = at + w.len();
        let mut joined = w.to_string();
        let mut best = None;
        // (A class is found only past the first name.)
        let mut parts = 1;
        while let Some(&(a2, w2, m2)) = ids.get(i) {
            if !m2 || text.get(end..a2) != Some(".") {
                break;
            }
            joined.push('.');
            joined.push_str(w2);
            end = a2 + w2.len();
            parts += 1;
            if let Some(r) = ix.raw.get(joined.as_str()) {
                best = Some((end, &**r));
            }
            i += 1;
        }
        if at < from {
            continue;
        }
        // One name alone is a name used (a class of the default package so written is
        // too: it stays as it is), unless a class's declared or a method's.
        match best {
            Some((e, r)) => {
                roots.insert(w);
                uses.push((at, e, r, w));
            }
            _ if declared_at(text, at) => {
                if body.is_none() && w == ix.simple(top) {
                    body = text.get(at..).and_then(|r| r.find('{')).map(|b| at + b);
                }
            }
            _ if parts == 1
                && text
                    .get(end..)
                    .is_some_and(|r| r.trim_start().starts_with('(')) => {}
            _ => {
                roots.insert(w);
                used.insert(w);
            }
        }
    }
    // Member classes the file's classes inherit: their names are taken.
    let mut inherited: HashSet<&str> = HashSet::new();
    // Names of the fields of the file's classes and their ancestors.
    let mut fields: HashSet<&str> = HashSet::new();
    let mut seen: HashSet<&str> = own_set.clone();
    let mut queue: Vec<&str> = own.clone();
    let mut ancestors = 0;
    while let Some(c) = queue.pop() {
        for p in parents(c).unwrap_or_default() {
            if ancestors < MAX_ANCESTORS && seen.insert(p) {
                ancestors += 1;
                queue.push(p);
                for m in ix.members.get(&**p).into_iter().flatten() {
                    inherited.insert(ix.simple(m));
                }
                for f in ix.fields.get(&**p).into_iter().flatten() {
                    fields.insert(f);
                }
            }
        }
    }
    // The file's own fields (written in it, but as members where named through it).
    for c in &own {
        for f in ix.fields.get(*c).into_iter().flatten() {
            fields.insert(f);
        }
    }
    // A name starting with a local variable's is that variable's member, no class (one
    // starting with a field's is read as that field's member written long too: no
    // worse written short).
    uses.retain(|&(_, _, _, w)| !used.contains(w) || fields.contains(w));
    used.extend(fields.iter().copied());
    let body = body.unwrap_or(from);
    // Generic: the top-level class declared with type variables.
    let generic = text.get(..body).is_some_and(|h| {
        let s = ix.simple(top);
        h.match_indices(s).any(|(i, _)| {
            declared_at(h, i) && h.get(i + s.len()..).is_some_and(|r| r.starts_with('<'))
        })
    });
    let free = |s: &str| !used.contains(s) && !inherited.contains(s);
    // Top-level classes named, by simple name.
    let mut tops: HashMap<&str, HashSet<&str>> = HashMap::new();
    for &(_, _, r, _) in &uses {
        if let Some(&t) = ix.path(r).first()
            && !own_set.contains(t)
        {
            tops.entry(ix.simple(t)).or_default().insert(t);
        }
    }
    let short_ok = |t: &str| -> bool {
        let s = ix.simple(t);
        let (p, _) = split_last(ix.shown.get(t).map_or(t, |x| &**x));
        // (A class of the default package starts its names: a root, so kept.)
        free(s)
            && !roots.contains(s)
            && !declared.contains_key(s)
            && tops.get(s).is_some_and(|ts| ts.len() == 1)
            && (p == pkg || !ix.packages.get(pkg).is_some_and(|set| set.contains(s)))
    };
    let mut imports: Vec<&str> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, end, r, _) in uses {
        let path = ix.path(r);
        let Some(&t) = path.first() else {
            continue;
        };
        let name = if t == top {
            // A class of the file: from the top-level class's member holding it, or
            // from that class (a member class inherited or a variable may hide either).
            let skip = match path.get(1) {
                Some(&m)
                    if at >= body
                        && !generic
                        && declared.get(ix.simple(m)) == Some(&1)
                        && free(ix.simple(m)) =>
                {
                    Some(1)
                }
                _ if declared.get(ix.simple(top)) == Some(&1) && free(ix.simple(top)) => Some(0),
                _ => None,
            };
            skip.map(|k| {
                path.iter()
                    .skip(k)
                    .map(|c| ix.simple(c))
                    .collect::<Vec<_>>()
                    .join(".")
            })
        } else if short_ok(t) {
            let (p, _) = split_last(ix.shown.get(t).map_or(t, |x| &**x));
            if p != pkg && p != "java.lang" && !imports.contains(&t) {
                imports.push(t);
            }
            Some(
                path.iter()
                    .map(|c| ix.simple(c))
                    .collect::<Vec<_>>()
                    .join("."),
            )
        } else {
            None
        };
        if let (Some(n), Some(before)) = (name, text.get(last..at)) {
            out.push_str(before);
            out.push_str(&n);
            last = end;
        }
    }
    out.push_str(text.get(last..).unwrap_or(""));
    if imports.is_empty() {
        return out;
    }
    let mut lines: Vec<String> = imports
        .iter()
        .filter_map(|t| ix.shown.get(*t).map(|s| format!("import {s};\n")))
        .collect();
    lines.sort();
    // After the package line and the empty line that follows it.
    let at = if from > 0 && out.get(from..).is_some_and(|r| r.starts_with('\n')) {
        from + 1
    } else {
        from
    };
    let mut done = String::with_capacity(out.len() + lines.len() * 40 + 1);
    done.push_str(out.get(..at).unwrap_or(""));
    for l in &lines {
        done.push_str(l);
    }
    done.push('\n');
    done.push_str(out.get(at..).unwrap_or(""));
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Index of `classes` (raw names; `$` joins a member to its class) with `fields`.
    fn index(classes: &[&str], fields: &[(&str, &[&str])]) -> ClassIndex {
        let mut ix = ClassIndex {
            fields: fields
                .iter()
                .map(|(c, f)| (Box::from(*c), f.iter().map(|x| Box::from(*x)).collect()))
                .collect(),
            ..ClassIndex::default()
        };
        let info = |raw: &str| {
            let outer = raw.rsplit_once('$').map(|(o, _)| o.to_string());
            (raw.replace('$', "."), outer)
        };
        for c in classes {
            ix.add(c, &info);
        }
        ix
    }

    const CLASSES: &[&str] = &[
        "p.Top",
        "p.Top$In",
        "p.Top$In$Deep",
        "p.Near",
        "q.Far",
        "q.Far$Sub",
        "r.Far",
        "q.Base",
        "q.Base$Kept",
        "java.lang.String",
        "a.b.C",
        "s.Kept",
        "q.In",
        "s.Alpha",
        "q.Near",
        "Solo",
        "Solo$Inner",
        "p.Top$In$Dup",
        "p.Top$Dup",
        "z.a",
    ];

    fn short(text: &str, parents: &[(&str, &[Box<str>])]) -> String {
        let ix = index(CLASSES, &[("q.Base", &["hidden"])]);
        shorten(text, "p.Top", &ix, |c| {
            parents.iter().find(|(x, _)| *x == c).map(|(_, p)| *p)
        })
    }

    #[test]
    fn written_short() {
        let t = "package p;\n\nclass Top {\n    s.Alpha a;\n    q.Far f;\n    p.Near n;\n    java.lang.String str;\n    q.Far.Sub u;\n    p.Top.In.Deep d;\n    p.Top t;\n}\n";
        assert_eq!(
            short(t, &[]),
            "package p;\n\nimport q.Far;\nimport s.Alpha;\n\nclass Top {\n    Alpha a;\n    Far f;\n    Near n;\n    String str;\n    Far.Sub u;\n    In.Deep d;\n    Top t;\n}\n"
        );
        // Two classes of one simple name: both stay long.
        let t = "package p;\n\nclass Top {\n    q.Far f;\n    r.Far g;\n}\n";
        assert_eq!(short(t, &[]), t);
    }

    #[test]
    fn kept_long() {
        // A variable, a type variable, a field inherited, a package root, a class
        // inherited as a member: each hides the name.
        let t = "package p;\n\nclass Top {\n    q.Far Far;\n}\n";
        assert_eq!(short(t, &[]), t);
        let t = "package p;\n\nclass Top<Far> {\n    q.Far f;\n}\n";
        assert!(short(t, &[]).contains(" q.Far f;"));
        let ix = index(CLASSES, &[("q.Base", &["Far"])]);
        let t = "package p;\n\nclass Top extends q.Base {\n    q.Far f;\n}\n";
        let base: &[Box<str>] = &["q.Base".into()];
        let got = shorten(t, "p.Top", &ix, |c| (c == "p.Top").then_some(base));
        assert!(got.contains(" q.Far f;"), "{got}");
        let t = "package p;\n\nclass Top {\n    z.a f;\n    a.b.C c;\n}\n";
        assert!(short(t, &[]).contains(" z.a f;"));
        let t = "package p;\n\nclass Top {\n    q.Base.Kept k;\n    s.Kept x;\n}\n";
        let got = short(t, &[("p.Top", &["q.Base".into()])]);
        assert!(got.contains(" Base.Kept k;"), "{got}");
        assert!(got.contains(" s.Kept x;"), "{got}");
        // A local variable's member named as a class; a field's, written short.
        let t = "package p;\n\nclass Top {\n    void m(Object q) {\n        x = q.Far;\n    }\n}\n";
        assert_eq!(short(t, &[]), t);
        let ix = index(CLASSES, &[("p.Top", &["q"])]);
        let t = "package p;\n\nclass Top {\n    String q;\n    void m() {\n        x = q.Far.f;\n    }\n}\n";
        let got = shorten(t, "p.Top", &ix, |_| None);
        assert!(got.contains("x = Far.f;"), "{got}");
        // A class of the platform named as one of the package's.
        let ix = index(&["p.Top", "p.String", "java.lang.String"], &[]);
        let t = "package p;\n\nclass Top {\n    java.lang.String s;\n}\n";
        assert_eq!(shorten(t, "p.Top", &ix, |_| None), t);
        // A class of the default package; one named as a top-level class of the package.
        let t = "package p;\n\nclass Top {\n    Solo.Inner s;\n    q.Near n;\n}\n";
        assert_eq!(short(t, &[]), t);
        // A class named as one of the file's.
        let t = "package p;\n\nclass Top {\n    q.In x;\n}\n";
        assert_eq!(short(t, &[]), t);
        // A method's name hides nothing.
        let t = "package p;\n\nclass Top {\n    q.Far f;\n    void Far() {\n    }\n}\n";
        assert!(short(t, &[]).contains(" Far f;"));
    }

    #[test]
    fn own_classes() {
        // In the header, and where the class is generic, from the top-level class.
        let t = "package p;\n\n@A(p.Top.In.class)\nclass Top extends q.Base<p.Top.In> {\n    p.Top.In i;\n}\n";
        let got = short(t, &[]);
        assert!(
            got.contains("@A(Top.In.class)\nclass Top extends Base<Top.In> {\n    In i;"),
            "{got}"
        );
        let t = "package p;\n\nclass Top<T> {\n    p.Top.In i;\n}\n";
        assert!(short(t, &[]).contains("    Top.In i;"));
        // A field of the file named as a member class.
        let ix = index(CLASSES, &[("p.Top", &["In"])]);
        let t = "package p;\n\nclass Top {\n    p.Top.In.Deep d;\n}\n";
        let got = shorten(t, "p.Top", &ix, |_| None);
        assert!(got.contains("    Top.In.Deep d;"), "{got}");
        // Two classes of the file of one simple name; a field named as the class.
        let t = "package p;\n\nclass Top {\n    p.Top.Dup d;\n}\n";
        assert!(short(t, &[]).contains("    Top.Dup d;"));
        let ix = index(CLASSES, &[("p.Top", &["In", "Top"])]);
        let t = "package p;\n\nclass Top {\n    p.Top.In.Deep d;\n}\n";
        assert_eq!(shorten(t, "p.Top", &ix, |_| None), t);
    }

    #[test]
    fn placed() {
        // No package line: imports first.
        let ix = index(&["Top", "q.Far"], &[]);
        assert_eq!(
            shorten("class Top {\n    q.Far f;\n}\n", "Top", &ix, |_| None),
            "import q.Far;\n\nclass Top {\n    Far f;\n}\n"
        );
        // A comment after the package line's empty line stays after the imports.
        let t = "package p;\n\n/* renamed from: x */\nclass Top {\n    q.Far f;\n}\n";
        assert_eq!(
            short(t, &[]),
            "package p;\n\nimport q.Far;\n\n/* renamed from: x */\nclass Top {\n    Far f;\n}\n"
        );
    }

    #[test]
    fn declared() {
        assert!(declared_at("class Top", 6));
        assert!(declared_at("enum  Top", 6));
        assert!(!declared_at("subclass Top", 9));
        assert!(!declared_at("x Top", 2));
    }
}
