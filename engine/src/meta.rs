//! Where the file written for a class names what: the classes, fields and methods it
//! declares (at the name in each declaration), and those its code refers to (at the
//! name in each use).
//!
//! The writing rewrites its text in passes after it is first written (names shortened,
//! values put where they are read, lines joined), so places are read off the text it
//! gives in the end: it is read as Java tokens, its declarations found by the shape of
//! the class bodies, and each name matched to what the bytecode declares and refers to
//! ([`Known`]). A name is marked only when one thing matches it: in a method's code,
//! what that method's bytecode refers to by that name (and, for a call, that number of
//! arguments) first, then what the file's does; a name that could be of several things
//! (two overloads of one count called from one method, two classes of one simple name)
//! is left unmarked, not guessed.

use std::collections::{HashMap, HashSet};

/// A class, field or method, by its names as in the input.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Node {
    /// A class by its raw name (`a.b.Outer$Inner`).
    Class(String),
    /// A field of `class` (raw) by its name and type descriptor.
    Field {
        class: String,
        name: String,
        ty: String,
    },
    /// A method of `class` (raw) by its name (`<init>` for a constructor) and descriptor.
    Method {
        class: String,
        name: String,
        desc: String,
    },
}

/// A place of a file's text (`start..end`, in bytes) that names `node`: where it is
/// declared, or where it is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub start: usize,
    pub end: usize,
    pub node: Node,
    pub declared: bool,
}

/// A field or method a class declares, as written.
#[derive(Debug, Clone)]
pub struct Member {
    /// Its name as written (a constructor's is its class's simple name).
    pub shown: String,
    pub node: Node,
    /// The number of its parameters (none for a field).
    pub params: usize,
    /// The simple names of its parameters' types as written (`int`, `String`, `Entry`),
    /// to tell overloads of one count apart.
    pub param_types: Vec<String>,
}

/// A class written in the file.
#[derive(Debug, Clone)]
pub struct Declared {
    pub raw: String,
    /// Its whole name as written (`a.b.Outer.Inner`).
    pub shown: String,
    /// The class it is written in (raw); None for the top-level class.
    pub outer: Option<String>,
    /// Its fields and methods (constructors included; not `<clinit>`).
    pub members: Vec<Member>,
}

/// Something the file's bytecode refers to: a method once for each call of a method's
/// code, in the order of its bytecode (see [`Known::refs`]), else once from each.
#[derive(Debug, Clone)]
pub struct Referred {
    /// Its name as written: a class's whole (`a.b.Outer.Inner`), a member's own.
    pub shown: String,
    pub node: Node,
    /// The number of a method's parameters.
    pub params: usize,
    /// The method whose code refers to it (None for a class's own types: supertypes,
    /// the types of its fields and of its methods' parameters).
    pub from: Option<Node>,
}

/// What a file's text is matched to.
#[derive(Debug, Clone, Default)]
pub struct Known {
    pub classes: Vec<Declared>,
    pub refs: Vec<Referred>,
}

/// The places of a file's text, and how many names there were to mark.
#[derive(Debug, Clone, Default)]
pub struct Meta {
    /// In order of place, none overlapping.
    pub marks: Vec<Mark>,
    /// Names in declarations and code that may name a class, field or method (not
    /// keywords, nor the names of locals and parameters), marked or not.
    pub names: usize,
    /// The places (`start..end`) of those not marked, in order.
    pub missed: Vec<(usize, usize)>,
}

/// The places of `text` (a file written for a class) that `known` matches. `class_named`
/// gives the raw name of a class of the input by its whole name as written, for one the
/// text names (imported, or of its package) that `known` does not. `under(sub, sup)`:
/// whether class `sub` is `sup` or has it among its supertypes; None when that is not known
/// (a supertype of `sub` not known).
pub fn marks(
    text: &str,
    known: &Known,
    class_named: &dyn Fn(&str) -> Option<String>,
    under: &dyn Fn(&str, &str) -> Option<bool>,
) -> Meta {
    let toks = lex(text);
    let idx = Index::new(text, &toks, known);
    let mut w = Walk {
        text,
        toks: &toks,
        known,
        idx: &idx,
        class_named,
        under,
        out: Meta::default(),
        named: Vec::new(),
        tvars: HashMap::new(),
        scope: Vec::new(),
        bodies: 0,
        anonymous: 0,
        hidden: HashMap::new(),
        interfaces: HashSet::new(),
    };
    w.tvars = w.type_vars();
    w.class_level(0, toks.len(), None);
    w.out.marks.sort_by_key(|m| m.start);
    w.out.marks.dedup_by(|b, a| a.start == b.start);
    w.named.sort_unstable();
    w.named.dedup();
    w.out.names = w.named.len();
    let marked: HashSet<usize> = w.out.marks.iter().map(|m| m.start).collect();
    w.out.missed = w
        .named
        .iter()
        .filter_map(|&i| toks.get(i))
        .filter(|t| !marked.contains(&t.start))
        .map(|t| (t.start, t.end))
        .collect();
    w.out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ident,
    Punct,
    Literal,
}

#[derive(Debug, Clone, Copy)]
struct Tok {
    kind: Kind,
    start: usize,
    end: usize,
}

/// Java's tokens of `text` (comments left out), each by its place: names, literals
/// (numbers, strings, characters) and punctuation (`::`, `->` and `...` as one, else one
/// character each).
fn lex(text: &str) -> Vec<Tok> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    // Outside literals and comments, a character not ASCII is of a name (letters, and
    // marks: `e` and a combining accent).
    let ident_char = |c: char| {
        c.is_alphanumeric() || c == '_' || c == '$' || (!c.is_ascii() && !c.is_whitespace())
    };
    let push = |out: &mut Vec<Tok>, kind, start, end| out.push(Tok { kind, start, end });
    while let Some(c) = text.get(i..).and_then(|s| s.chars().next()) {
        let start = i;
        let rest = &text[i..];
        if c.is_whitespace() {
            i += c.len_utf8();
        } else if rest.starts_with("//") {
            i = rest.find('\n').map_or(b.len(), |n| i + n);
        } else if rest.starts_with("/*") {
            i = rest
                .get(2..)
                .and_then(|r| r.find("*/"))
                .map_or(b.len(), |n| i + n + 4);
        } else if rest.starts_with("\"\"\"") {
            // A text block, to its closing quotes (an escaped quote, `\"""`, not those).
            i += 3;
            while i < b.len() {
                if b.get(i) == Some(&b'\\') {
                    i += 2;
                } else if b.get(i..i + 3) == Some(b"\"\"\"") {
                    i += 3;
                    break;
                } else {
                    i += 1;
                }
            }
            i = i.min(b.len());
            push(&mut out, Kind::Literal, start, i);
        } else if c == '"' || c == '\'' {
            let q = c as u8;
            i += 1;
            while let Some(&x) = b.get(i) {
                i += if x == b'\\' { 2 } else { 1 };
                if x == q || x == b'\n' {
                    break;
                }
            }
            i = i.min(b.len());
            push(&mut out, Kind::Literal, start, i);
        } else if c.is_ascii_digit() || (c == '.' && b.get(i + 1).is_some_and(u8::is_ascii_digit)) {
            // A number: digits, letters (`0x`, `L`, `f`, exponents), `.`, `_`, and a sign
            // after an exponent's letter (not a hexadecimal digit `e`).
            let hex = rest.starts_with("0x") || rest.starts_with("0X");
            i += 1;
            while let Some(&x) = b.get(i) {
                let prev = b.get(i - 1).copied().unwrap_or(0);
                let signed = (x == b'+' || x == b'-')
                    && (matches!(prev, b'p' | b'P') || (!hex && matches!(prev, b'e' | b'E')));
                if x.is_ascii_alphanumeric() || x == b'.' || x == b'_' || signed {
                    i += 1;
                } else {
                    break;
                }
            }
            push(&mut out, Kind::Literal, start, i);
        } else if ident_char(c) {
            i += c.len_utf8();
            while let Some(x) = text.get(i..).and_then(|s| s.chars().next()) {
                if !ident_char(x) {
                    break;
                }
                i += x.len_utf8();
            }
            push(&mut out, Kind::Ident, start, i);
        } else {
            i += if rest.starts_with("...") {
                3
            } else if rest.starts_with("::") || rest.starts_with("->") {
                2
            } else {
                c.len_utf8()
            };
            push(&mut out, Kind::Punct, start, i);
        }
    }
    out
}

const KEYWORDS: &[&str] = &[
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
    "try",
    "void",
    "volatile",
    "while",
    "true",
    "false",
    "null",
    "var",
    "yield",
    "record",
    "sealed",
    "permits",
];

const PRIMITIVES: &[&str] = &[
    "boolean", "byte", "char", "short", "int", "long", "float", "double", "void", "var",
];

/// The class a member is of (None: a class).
fn member_class(node: &Node) -> Option<&str> {
    match node {
        Node::Field { class, .. } | Node::Method { class, .. } => Some(class),
        Node::Class(_) => None,
    }
}

fn keyword(w: &str) -> bool {
    KEYWORDS.contains(&w)
}

/// The last part of a whole name as written (`Inner` of `a.b.Outer.Inner`).
fn simple_of(shown: &str) -> &str {
    shown.rsplit('.').next().unwrap_or(shown)
}

fn is_field(n: &Node) -> bool {
    matches!(n, Node::Field { .. })
}

/// The one item, if there is exactly one.
fn unique<T>(mut it: impl Iterator<Item = T>) -> Option<T> {
    let one = it.next()?;
    it.next().is_none().then_some(one)
}

/// The one node of `rs`, if they are all of one.
fn one_node<'k>(rs: impl Iterator<Item = &'k Referred>) -> Option<&'k Node> {
    let mut found: Option<&Node> = None;
    for r in rs {
        match found {
            Some(n) if *n != r.node => return None,
            _ => found = Some(&r.node),
        }
    }
    found
}

/// What the text's names are looked up in.
struct Index<'k> {
    /// Classes of the file or that it refers to, by whole name as written, and by
    /// simple name.
    by_whole: HashMap<&'k str, &'k str>,
    /// The other way: raw name -> whole name as written.
    shown_of: HashMap<&'k str, &'k str>,
    by_simple: HashMap<&'k str, Vec<&'k str>>,
    /// The text's imports (`import a.b.C;`): simple name -> whole name.
    imports: HashMap<String, String>,
    /// Its package (empty for none).
    package: String,
    /// Members referred to, by name as written.
    methods: HashMap<&'k str, Vec<&'k Referred>>,
    fields: HashMap<&'k str, Vec<&'k Referred>>,
    /// Member classes by the raw name of the class they are declared in.
    members_of: HashMap<&'k str, Vec<&'k Declared>>,
    /// The names of the fields and of the methods each class of the file declares.
    declared: HashMap<(&'k str, bool), HashSet<&'k str>>,
    /// The classes members are imported from (`import static a.B.c;`, `a.B.*`), whole.
    static_from: Vec<String>,
}

impl<'k> Index<'k> {
    fn new(text: &str, toks: &[Tok], known: &'k Known) -> Index<'k> {
        let mut idx = Index {
            by_whole: HashMap::new(),
            shown_of: HashMap::new(),
            by_simple: HashMap::new(),
            imports: HashMap::new(),
            package: String::new(),
            methods: HashMap::new(),
            fields: HashMap::new(),
            members_of: HashMap::new(),
            declared: HashMap::new(),
            static_from: Vec::new(),
        };
        let add = |idx: &mut Index<'k>, shown: &'k str, raw: &'k str| {
            idx.by_whole.entry(shown).or_insert(raw);
            idx.shown_of.entry(raw).or_insert(shown);
            let v = idx.by_simple.entry(simple_of(shown)).or_default();
            if !v.contains(&raw) {
                v.push(raw);
            }
        };
        for c in &known.classes {
            add(&mut idx, &c.shown, &c.raw);
            if let Some(o) = &c.outer {
                idx.members_of.entry(o).or_default().push(c);
            }
            for m in &c.members {
                idx.declared
                    .entry((&c.raw, is_field(&m.node)))
                    .or_default()
                    .insert(&m.shown);
            }
        }
        for r in &known.refs {
            match &r.node {
                Node::Class(raw) => add(&mut idx, &r.shown, raw),
                Node::Field { .. } => idx.fields.entry(&r.shown).or_default().push(r),
                Node::Method { .. } => {
                    let v = idx.methods.entry(&r.shown).or_default();
                    if !v.iter().any(|o| o.node == r.node && o.from == r.from) {
                        v.push(r);
                    }
                }
            }
        }
        // `package a.b;` and `import a.b.C;` (before the class).
        let word = |t: &Tok| &text[t.start..t.end];
        let mut i = 0;
        while let Some(head) = toks.get(i).map(word) {
            if head != "package" && head != "import" {
                break;
            }
            let mut j = i + 1;
            let mut name = String::new();
            let mut is_static = false;
            while let Some(w) = toks.get(j).map(word) {
                if w == ";" {
                    break;
                }
                if w == "static" && name.is_empty() {
                    is_static = true;
                } else {
                    name.push_str(w);
                }
                j += 1;
            }
            if head == "package" {
                idx.package = name;
            } else if is_static {
                let class = name.rsplit_once('.').map_or("", |(c, _)| c);
                idx.static_from.push(class.to_string());
            } else if !name.ends_with(".*") {
                idx.imports.insert(simple_of(&name).to_string(), name);
            }
            i = j + 1;
        }
        idx
    }
}

struct Walk<'a, 'k> {
    text: &'a str,
    toks: &'a [Tok],
    known: &'k Known,
    idx: &'a Index<'k>,
    class_named: &'a dyn Fn(&str) -> Option<String>,
    out: Meta,
    /// The tokens of names that may name something (see [`Meta::names`]).
    named: Vec<usize>,
    /// The type variables the file declares (`T` of `class A<T>`, `<T> void m()`): no
    /// class's names. Each with its erasure's simple name (its first bound's, or
    /// `Object`), None when two of one name differ in it.
    tvars: HashMap<&'a str, Option<String>>,
    /// The classes whose bodies are being read, the innermost last.
    scope: Vec<&'k Declared>,
    /// How many class bodies are being read (those of classes not matched too).
    bodies: usize,
    /// How many anonymous classes' bodies are being read: what an unqualified name there
    /// names is not known (one of the class, of what it extends, or of the outer ones).
    anonymous: usize,
    /// Whether a class (raw name) is another or that one, or extends or implements it
    /// (None: not known).
    under: &'a dyn Fn(&str, &str) -> Option<bool>,
    /// The parameters only the bytecode has first in the constructors of each class
    /// matched (by its raw name), as its declaration says.
    hidden: HashMap<&'k str, Hidden>,
    /// The interfaces matched (their member classes are static).
    interfaces: HashSet<&'k str>,
}

/// The parameters a class's constructors have in the bytecode only, first.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Hidden {
    /// None (a top-level class, a static one, an interface, a record).
    Nothing,
    /// The outer instance (an inner class).
    Outer,
    /// An enum constant's name and place (`String, int`).
    NameAndPlace,
}

/// The class a class body is of (None: one not matched), and whether it is an enum's
/// (its constants first).
#[derive(Clone, Copy)]
struct Body<'k> {
    class: Option<&'k Declared>,
    is_enum: bool,
}

impl<'a, 'k> Walk<'a, 'k> {
    fn word(&self, i: usize) -> &'a str {
        self.toks.get(i).map_or("", |t| &self.text[t.start..t.end])
    }

    fn is_ident(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.kind == Kind::Ident)
    }

    /// A name that may name a class, field or method (a word, not a keyword).
    fn is_name(&self, i: usize) -> bool {
        self.is_ident(i) && !keyword(self.word(i))
    }

    fn prev(&self, i: usize) -> &'a str {
        i.checked_sub(1).map_or("", |p| self.word(p))
    }

    fn named(&mut self, i: usize) {
        self.named.push(i);
    }

    fn mark(&mut self, i: usize, node: Node, declared: bool) {
        if let Some(t) = self.toks.get(i) {
            self.out.marks.push(Mark {
                start: t.start,
                end: t.end,
                node,
                declared,
            });
        }
    }

    /// The token after the one closing the bracket at `open` (`(`, `{`, `[`), counting
    /// that kind only; `end` when none does.
    fn close(&self, open: usize, end: usize) -> usize {
        let (o, c) = match self.word(open) {
            "(" => ("(", ")"),
            "{" => ("{", "}"),
            _ => ("[", "]"),
        };
        let mut depth = 0usize;
        for i in open..end {
            let w = self.word(i);
            if w == o {
                depth += 1;
            } else if w == c {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1;
                }
            }
        }
        end
    }

    /// Past an annotation's name at `i` (after its `@`) and its arguments.
    fn past_annotation(&self, mut i: usize, end: usize) -> usize {
        while self.is_ident(i) {
            i += 1;
            if self.word(i) == "." && self.is_ident(i + 1) {
                i += 1;
            } else {
                break;
            }
        }
        if self.word(i) == "(" {
            i = self.close(i, end);
        }
        i
    }

    /// The raw name of the class named simply `w`, as Java looks it up from the file:
    /// the one imported by that name; else the one class of the file or that it refers to
    /// by that simple name; else the one of the file's package; else the one of
    /// `java.lang`.
    fn simple_class(&self, w: &str) -> Option<String> {
        // A class whose body this is in, or a member class of one, the innermost first.
        for c in self.scope.iter().rev() {
            if simple_of(&c.shown) == w {
                return Some(c.raw.clone());
            }
            let member = self
                .idx
                .members_of
                .get(c.raw.as_str())
                .and_then(|m| m.iter().find(|k| simple_of(&k.shown) == w));
            if let Some(k) = member {
                return Some(k.raw.clone());
            }
        }
        if let Some(whole) = self.idx.imports.get(w) {
            return self.whole_class(whole);
        }
        match self.idx.by_simple.get(w).map(Vec::as_slice) {
            Some([one]) => return Some((*one).to_string()),
            Some([_, _, ..]) => return None,
            _ => {}
        }
        let own = if self.idx.package.is_empty() {
            self.whole_class(w)
        } else {
            self.whole_class(&format!("{}.{w}", self.idx.package))
        };
        own.or_else(|| self.whole_class(&format!("java.lang.{w}")))
    }

    fn whole_class(&self, whole: &str) -> Option<String> {
        match self.idx.by_whole.get(whole) {
            Some(raw) => Some((*raw).to_string()),
            None => (self.class_named)(whole),
        }
    }

    /// The class a name at `i` (not after a dot) begins, if it names one: the place of
    /// its name's last part and its raw name. A whole name (`a.b.C`, the longest run of
    /// parts that is one), or one from a simple one (`Outer.Inner`, `Outer` looked up
    /// simply, then its nested classes): a name beginning with a capital, or (a
    /// lower-case name may be a variable's) one known as a class's simple name and no
    /// field's.
    fn class_at(&self, i: usize, typed: bool) -> Option<(usize, String)> {
        // The parts after the first, while they are names after dots (not `.class`).
        let mut parts = Vec::new();
        let mut last = i;
        while self.word(last + 1) == "." && self.is_name(last + 2) {
            last += 2;
            parts.push(last);
        }
        let longest = |mut whole: String| {
            let mut found = None;
            for &p in &parts {
                whole.push('.');
                whole.push_str(self.word(p));
                if let Some(raw) = self.whole_class(&whole) {
                    found = Some((p, raw));
                }
            }
            found
        };
        if let Some(found) = longest(self.word(i).to_string()) {
            return Some(found);
        }
        let w = self.word(i);
        let capital = w.starts_with(|c: char| c.is_uppercase());
        // A lower-case name (an obfuscated class's may be one) is a class's where only a
        // type goes, else when no field the file refers to has it.
        if self.tvars.contains_key(w)
            || (!capital
                && !(self.idx.by_simple.contains_key(w)
                    && (typed || !self.idx.fields.contains_key(w))))
        {
            return None;
        }
        let raw = self.simple_class(w)?;
        let shown = self.idx.shown_of.get(raw.as_str()).map(|s| s.to_string());
        let nested = shown.and_then(longest);
        // Where only a type goes, `a.z` (`z` of no class `a` has): `a` a package's.
        if typed && !capital && !parts.is_empty() && nested.is_none() {
            return None;
        }
        Some(nested.unwrap_or((i, raw)))
    }

    /// The type variables declared in the text: the names first in each part of the
    /// `<…>` after a class's name, or before a method's type (after a modifier or where a
    /// member begins).
    fn type_vars(&self) -> HashMap<&'a str, Option<String>> {
        let mut out: HashMap<&'a str, Option<String>> = HashMap::new();
        for (i, t) in self.toks.iter().enumerate() {
            if &self.text[t.start..t.end] != "<" {
                continue;
            }
            let prev = self.prev(i);
            let of_class = self.is_ident(i.wrapping_sub(1))
                && matches!(
                    self.prev(i.wrapping_sub(1)),
                    "class" | "interface" | "record" | "enum"
                );
            let of_method = matches!(
                prev,
                "public"
                    | "private"
                    | "protected"
                    | "static"
                    | "final"
                    | "abstract"
                    | "synchronized"
                    | "native"
                    | "default"
                    | "strictfp"
                    | ";"
                    | "{"
                    | "}"
            );
            if !of_class && !of_method {
                continue;
            }
            for (v, erased) in self.bounds_at(i) {
                match out.get(v) {
                    Some(e) if *e != Some(erased.clone()) => {
                        out.insert(v, None);
                    }
                    Some(_) => {}
                    None => {
                        out.insert(v, Some(erased));
                    }
                }
            }
        }
        out
    }

    /// The type variables of the `<…>` at `lt`, each with its erasure's simple name: its
    /// first bound's (a bound that is one of them, that one's), else `Object`.
    fn bounds_at(&self, lt: usize) -> Vec<(&'a str, String)> {
        let mut vars: Vec<(&'a str, String)> = Vec::new();
        let mut depth = 0usize;
        let mut j = lt;
        while j < self.toks.len() {
            match self.word(j) {
                "<" => depth += 1,
                ">" => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                w if depth == 1 && self.is_ident(j) && matches!(self.prev(j), "<" | ",") => {
                    // `T extends a.b.C<…> & D`: the last name of `a.b.C`.
                    let mut bound = "Object";
                    if self.word(j + 1) == "extends" {
                        let mut k = j + 2;
                        while self.is_ident(k) {
                            bound = self.word(k);
                            if self.word(k + 1) == "." {
                                k += 2;
                            } else {
                                break;
                            }
                        }
                    }
                    vars.push((w, bound.to_string()));
                }
                _ => {}
            }
            j += 1;
        }
        // A bound that is a variable of the list: its own erasure (a few steps at most).
        for _ in 0..vars.len() {
            let snapshot = vars.clone();
            for (_, b) in &mut vars {
                if let Some((_, e)) = snapshot.iter().find(|(v, _)| *v == b.as_str()) {
                    b.clone_from(e);
                }
            }
        }
        vars
    }

    /// Whether a parameter's type as the bytecode has it (`declared`: a simple name with
    /// `[]`s) is the one written (`written`): the same, or a type variable (of the
    /// method's `own`, else of the file's) erased to it, of as many dimensions; one whose
    /// erasure is not known, of as many dimensions.
    fn same_type(&self, declared: &str, written: &str, own: &[(&str, String)]) -> bool {
        let base = written.trim_end_matches("[]");
        let dims = &written[base.len()..];
        if declared == written {
            return true;
        }
        let erased = match own.iter().find(|(v, _)| *v == base) {
            // One bounded by a variable of the class (`<T extends E>`): that one's.
            Some((_, e)) => match self.tvars.get(e.as_str()) {
                Some(outer) if !own.iter().any(|(v, _)| v == e) => Some(outer.clone()),
                _ => Some(Some(e.clone())),
            },
            None => self.tvars.get(base).cloned(),
        };
        match erased {
            Some(Some(e)) => declared.strip_suffix(dims) == Some(e.as_str()),
            Some(None) => declared.len() - declared.trim_end_matches("[]").len() == dims.len(),
            None => false,
        }
    }

    /// The token after a run of names after dots from `i` (`a.b.C`).
    fn past_dotted(&self, i: usize) -> usize {
        let mut last = i;
        while self.word(last + 1) == "." && self.is_ident(last + 2) {
            last += 2;
        }
        last + 1
    }

    /// Marks the class named from `i` (see [`Walk::class_at`]); gives the token after
    /// its name (after `i` when none). A name that names none counts as one to mark when
    /// it may be a class's: one beginning with a capital (not a type variable), or the
    /// last part of a whole name (`java.util.Missing`, its package's parts not).
    fn class_use(&mut self, i: usize) -> usize {
        match self.class_at(i, true) {
            Some((at, raw)) => {
                self.named(at);
                self.mark(at, Node::Class(raw), false);
                at + 1
            }
            None => {
                let past = self.past_dotted(i);
                let w = self.word(i);
                if past > i + 1 && !w.starts_with(|c: char| c.is_uppercase()) {
                    self.named(past - 1);
                    return past;
                }
                if w.starts_with(|c: char| c.is_uppercase()) && !self.tvars.contains_key(w) {
                    self.named(i);
                }
                i + 1
            }
        }
    }

    /// Names of types in `from..end` (a header's, an annotation's): each class named.
    fn types(&mut self, from: usize, end: usize) {
        let mut i = from;
        while i < end {
            // Not an annotation's element (`name = …`), nor a name declared after its type
            // (a record's component, `b a,`).
            let p = self.prev(i);
            // (After an annotation's name, `@N b`, a type.)
            let annotation = i > from && {
                let mut k = i - 1;
                while k >= from + 2 && self.word(k - 1) == "." && self.is_ident(k - 2) {
                    k -= 2;
                }
                self.prev(k) == "@"
            };
            let declared = matches!(self.word(i + 1), "," | ")")
                && !annotation
                && (matches!(p, ">" | "]" | "...")
                    || (i > from
                        && self.is_ident(i - 1)
                        && (!keyword(p) || PRIMITIVES.contains(&p))));
            if self.is_name(i)
                && p != "."
                && self.word(i + 1) != "="
                && !declared
                && !PRIMITIVES.contains(&self.word(i))
            {
                i = self.class_use(i);
            } else {
                i += 1;
            }
        }
    }

    /// The members and nested classes of the tokens `from..end`: the body of a class
    /// (None: the file, where its top-level class is).
    fn class_level(&mut self, from: usize, end: usize, body: Option<Body<'k>>) {
        let class = body.and_then(|b| b.class);
        let mut i = from;
        if body.is_some_and(|b| b.is_enum) {
            i = self.enum_constants(i, end, class);
        }
        while i < end {
            i = self.member(i, end, class).max(i + 1);
        }
    }

    /// Whether an enum's body from `i` begins with constants (or the `;` of none): a name
    /// (after annotations) followed by `,`, `;`, `(`, `{` or the body's end; not a
    /// member (`private Name(…)`, as of a constant's class written as an enum).
    fn constants_at(&self, mut i: usize, end: usize, own: &str) -> bool {
        while self.word(i) == "@" && self.word(i + 1) != "interface" {
            i = self.past_annotation(i + 1, end);
        }
        // `Own(…) {`: its constructor, not a constant.
        if self.word(i) == own && self.word(i + 1) == "(" {
            return false;
        }
        self.word(i) == ";"
            || (self.is_name(i)
                && (i + 1 >= end || matches!(self.word(i + 1), "," | ";" | "(" | "{" | "}")))
    }

    /// An enum's constants from `i` to the `;` after them (or the end of its body).
    fn enum_constants(&mut self, mut i: usize, end: usize, class: Option<&'k Declared>) -> usize {
        let mut at_start = true;
        while i < end {
            match self.word(i) {
                ";" => return i + 1,
                "," => {
                    at_start = true;
                    i += 1;
                }
                "@" => {
                    let past = self.past_annotation(i + 1, end);
                    self.types(i + 1, past);
                    i = past;
                }
                "(" => {
                    let close = self.close(i, end);
                    self.code(i + 1, close.saturating_sub(1), None, &HashSet::new());
                    i = close;
                }
                "{" => {
                    // A constant's own body: an anonymous class's.
                    i = self.unmatched_body(i, end, false);
                }
                w => {
                    if at_start && self.is_name(i) {
                        self.named(i);
                        let m = class.and_then(|c| {
                            unique(
                                c.members
                                    .iter()
                                    .filter(|m| is_field(&m.node) && m.shown == w),
                            )
                        });
                        if let Some(m) = m {
                            self.mark(i, m.node.clone(), true);
                        }
                        at_start = false;
                    }
                    i += 1;
                }
            }
        }
        i
    }

    /// One member (or nested class, or initializer) of class `class` from `from`; gives
    /// the token after it.
    fn member(&mut self, from: usize, end: usize, class: Option<&'k Declared>) -> usize {
        let mut i = from;
        // Annotations and modifiers first.
        loop {
            let w = self.word(i);
            if w == "@" && self.word(i + 1) != "interface" {
                let past = self.past_annotation(i + 1, end);
                self.types(i + 1, past);
                i = past;
            } else if matches!(
                w,
                "public"
                    | "private"
                    | "protected"
                    | "static"
                    | "final"
                    | "abstract"
                    | "native"
                    | "synchronized"
                    | "transient"
                    | "volatile"
                    | "strictfp"
                    | "default"
                    | "sealed"
                    | "non"
                    | "-"
            ) {
                i += 1;
            } else {
                break;
            }
        }
        match self.word(i) {
            "" | ";" | "}" => return i + 1,
            // The file's package (no class), and its imports (each a class's, or a static
            // member's of a class).
            "package" | "import" => {
                let mut j = i + 1;
                while j < end && self.word(j) != ";" {
                    j += 1;
                }
                if self.word(i) == "import" {
                    let from = if self.word(i + 1) == "static" {
                        i + 2
                    } else {
                        i + 1
                    };
                    self.class_use(from);
                }
                return j + 1;
            }
            "{" => {
                // An initializer: code of no method matched.
                let close = self.close(i, end);
                self.code(i + 1, close.saturating_sub(1), None, &HashSet::new());
                return close;
            }
            _ => {}
        }
        let mut k = i;
        while k < end && !matches!(self.word(k), "{" | ";" | "(" | "=") {
            k += 1;
        }
        // A class's header: `class|interface|enum|record|@interface Name … {`.
        let head = (i..k).find(|&j| {
            matches!(self.word(j), "class" | "interface" | "enum" | "record")
                && self.is_ident(j + 1)
        });
        if let Some(h) = head {
            let is_static = (from..h).any(|j| self.word(j) == "static");
            return self.class_decl(h, end, class, is_static);
        }
        if self.word(k) == "(" {
            return self.method(i, k, end, class);
        }
        self.field(i, end, class)
    }

    /// A class declared by the header whose keyword is at `h`, in class `outer` (`static`
    /// or not).
    fn class_decl(
        &mut self,
        h: usize,
        end: usize,
        outer: Option<&'k Declared>,
        is_static: bool,
    ) -> usize {
        let name = self.word(h + 1);
        let is_enum = self.word(h) == "enum";
        // Of the class whose body it is in; at the top, a top-level class (in the body of a
        // class not matched, none).
        let declared =
            match outer {
                Some(o) => self.idx.members_of.get(o.raw.as_str()).and_then(|m| {
                    unique(m.iter().copied().filter(|c| simple_of(&c.shown) == name))
                }),
                None if self.bodies == 0 => unique(
                    self.known
                        .classes
                        .iter()
                        .filter(|c| c.outer.is_none() && simple_of(&c.shown) == name),
                ),
                None => None,
            };
        self.named(h + 1);
        if let Some(c) = declared {
            self.mark(h + 1, Node::Class(c.raw.clone()), true);
            // Its constructors' parameters of the bytecode only: none unless an inner
            // class's (not static, not of an interface) or an enum's.
            let hidden = match self.word(h) {
                "enum" => Hidden::NameAndPlace,
                "interface" | "record" => Hidden::Nothing,
                _ if is_static
                    || outer.is_none_or(|o| self.interfaces.contains(o.raw.as_str())) =>
                {
                    Hidden::Nothing
                }
                _ => Hidden::Outer,
            };
            self.hidden.insert(&c.raw, hidden);
            if self.word(h) == "interface" {
                self.interfaces.insert(&c.raw);
            }
        }
        let mut j = h + 2;
        while j < end && self.word(j) != "{" {
            j += 1;
        }
        // Its type parameters, supertypes, a record's components.
        self.types(h + 2, j);
        if j >= end {
            return end;
        }
        let close = self.close(j, end);
        // An enum's body begins with its constants (one written for a constant's class
        // may begin with its constructor).
        let is_enum = is_enum && self.constants_at(j + 1, close.saturating_sub(1), name);
        if let Some(c) = declared {
            self.scope.push(c);
        }
        self.bodies += 1;
        self.class_level(
            j + 1,
            close.saturating_sub(1),
            Some(Body {
                class: declared,
                is_enum,
            }),
        );
        self.bodies -= 1;
        if declared.is_some() {
            self.scope.pop();
        }
        close
    }

    /// A method or constructor of class `class` whose header is `from..`, its
    /// parameters' `(` at `open`.
    fn method(
        &mut self,
        from: usize,
        open: usize,
        end: usize,
        class: Option<&'k Declared>,
    ) -> usize {
        let name_at = open.saturating_sub(1);
        let name = self.word(name_at).to_string();
        let close = self.close(open, end);
        let inside = close.saturating_sub(1);
        // The parameters, between top-level commas: each one's name its last word; its
        // type's simple name the last word before `<`, `[`, `...` or the name.
        let mut params: Vec<(usize, usize)> = Vec::new();
        let mut start = open + 1;
        let mut depth = 0usize;
        for j in open + 1..inside {
            match self.word(j) {
                "(" | "<" | "[" => depth += 1,
                ")" | ">" | "]" => depth = depth.saturating_sub(1),
                "," if depth == 0 => {
                    params.push((start, j));
                    start = j + 1;
                }
                _ => {}
            }
        }
        if start < inside {
            params.push((start, inside));
        }
        let mut locals = HashSet::new();
        let mut types = Vec::new();
        for &(a, b) in &params {
            let mut j = a;
            while j < b && self.word(j) == "@" {
                j = self.past_annotation(j + 1, b);
            }
            let words: Vec<usize> = (j..b)
                .filter(|&x| self.is_ident(x) && self.word(x) != "final")
                .collect();
            let last = words.last().copied();
            if let Some(l) = last {
                locals.insert(self.word(l).to_string());
            }
            let mut ty = String::new();
            let mut base_done = false;
            let mut depth = 0usize;
            for x in j..b {
                let w = self.word(x);
                if Some(x) == last {
                    break;
                }
                match w {
                    "<" => {
                        depth += 1;
                        base_done = true;
                    }
                    ">" => depth = depth.saturating_sub(1),
                    // Its dimensions (of the type, not of a type argument).
                    "[" if depth == 0 => {
                        base_done = true;
                        ty.push_str("[]");
                    }
                    "..." if depth == 0 => {
                        base_done = true;
                        ty.push_str("[]");
                    }
                    _ if !base_done && depth == 0 && self.is_ident(x) && w != "final" => {
                        ty = w.to_string();
                    }
                    _ => {}
                }
            }
            types.push(ty);
        }
        // A method of a name no member has is one the writing made (a helper), not one
        // to mark.
        if class.is_none_or(|c| c.members.iter().any(|m| m.shown == name)) {
            self.named(name_at);
        }
        // Its own type variables (`<T extends A> int m(T t)`), before its type.
        let own_vars = (from..name_at)
            .find(|&j| self.word(j) == "<")
            .map(|lt| self.bounds_at(lt))
            .unwrap_or_default();
        let node = class.and_then(|c| {
            // A constructor may have parameters of the bytecode's only, first: an inner
            // class's outer instance, an enum's name and place.
            let ctor = name == simple_of(&c.shown);
            let n = params.len();
            let cands: Vec<&Member> = c
                .members
                .iter()
                .filter(|m| {
                    !is_field(&m.node)
                        && m.shown == name
                        && (m.params == n || (ctor && (m.params == n + 1 || m.params == n + 2)))
                })
                .collect();
            // Those left out: none, the outer instance (of the class it is declared in), or
            // an enum's name and place.
            let outer = c
                .outer
                .as_deref()
                .and_then(|o| self.idx.shown_of.get(o))
                .map(|o| simple_of(o));
            let kind = self.hidden.get(c.raw.as_str()).copied();
            let typed = |m: &&&Member| {
                let hidden = m.params - n;
                let (Some(head), Some(tail)) =
                    (m.param_types.get(..hidden), m.param_types.get(hidden..))
                else {
                    return false;
                };
                // (As the class's declaration says; not known, either.)
                let left_out = match head {
                    [] => true,
                    [o] => kind.is_none_or(|k| k == Hidden::Outer) && Some(o.as_str()) == outer,
                    [a, b] => {
                        kind.is_none_or(|k| k == Hidden::NameAndPlace)
                            && a == "String"
                            && b == "int"
                    }
                    _ => false,
                };
                left_out
                    && tail.len() == types.len()
                    && tail
                        .iter()
                        .zip(&types)
                        .all(|(a, b)| self.same_type(a, b, &own_vars))
            };
            match cands.as_slice() {
                // One of that name and count only (none with parameters left out).
                [one] if one.params == n => Some(one.node.clone()),
                many => unique(many.iter().filter(typed)).map(|m| m.node.clone()),
            }
        });
        if let Some(n) = &node {
            self.mark(name_at, n.clone(), true);
        }
        // Its header's types: type parameters, return type, parameters, `throws`.
        self.types(from, name_at);
        for &(a, b) in &params {
            let mut j = a;
            while j < b && self.word(j) == "@" {
                let past = self.past_annotation(j + 1, b);
                self.types(j + 1, past);
                j = past;
            }
            // Not the parameter's name.
            let last = (j..b).rev().find(|&x| self.is_ident(x)).unwrap_or(b);
            self.types(j, last);
        }
        let mut j = close;
        while j < end && !matches!(self.word(j), "{" | ";") {
            j += 1;
        }
        self.types(close, j);
        if j >= end || self.word(j) == ";" {
            return (j + 1).min(end);
        }
        let body_end = self.close(j, end);
        self.code(j + 1, body_end.saturating_sub(1), node.as_ref(), &locals);
        body_end
    }

    /// A field declaration (`Type a = …, b;`) of class `class` from `from`.
    fn field(&mut self, from: usize, end: usize, class: Option<&'k Declared>) -> usize {
        let mut i = from;
        // How deep in a type's arguments (`Map<? extends K, V>`: no names declared there).
        let mut angle = 0usize;
        while i < end {
            match self.word(i) {
                ";" => return i + 1,
                "<" => {
                    angle += 1;
                    i += 1;
                }
                ">" => {
                    angle = angle.saturating_sub(1);
                    i += 1;
                }
                "}" => return i,
                "=" => {
                    // Its value, to the `,` or `;` after it (not one in brackets).
                    let mut j = i + 1;
                    let mut depth = 0usize;
                    while j < end {
                        match self.word(j) {
                            "(" | "[" | "{" => depth += 1,
                            ")" | "]" | "}" if depth > 0 => depth -= 1,
                            "}" => break,
                            "," | ";" if depth == 0 => break,
                            _ => {}
                        }
                        j += 1;
                    }
                    self.code(i + 1, j, None, &HashSet::new());
                    i = j;
                }
                w => {
                    let prev = self.prev(i);
                    let declares = angle == 0
                        && self.is_name(i)
                        && matches!(self.word(i + 1), "=" | ";" | ",")
                        && i > from
                        && ((self.is_ident(i - 1)
                            && (!keyword(prev) || PRIMITIVES.contains(&prev)))
                            || matches!(prev, ">" | "]"));
                    if declares {
                        self.named(i);
                        let m = class.and_then(|c| {
                            unique(
                                c.members
                                    .iter()
                                    .filter(|m| is_field(&m.node) && m.shown == w),
                            )
                        });
                        if let Some(m) = m {
                            self.mark(i, m.node.clone(), true);
                        }
                        i += 1;
                    } else if self.is_name(i) && self.prev(i) != "." && !PRIMITIVES.contains(&w) {
                        i = self.class_use(i);
                    } else {
                        i += 1;
                    }
                }
            }
        }
        end
    }

    /// The locals of the code `from..end`, each with the tokens it is in scope over: a
    /// name after a type (a word or `>` or `]`) and before `=`, `;`, `,`, `:` or `)`, and
    /// a lambda's parameters (`x ->`, `(a, b) ->`). One declared in a block is of the rest
    /// of it; one declared in parentheses (a loop's, a catch's, a lambda's) of the block
    /// after them, else of the rest of the block they are in. Where one is in scope, its
    /// name is not a class's nor a field's (left unmarked, not marked wrongly).
    fn locals(&self, from: usize, end: usize) -> Vec<(&'a str, usize, usize)> {
        // Each bracket's match, and the declarations with the brackets they are in.
        let mut open: Vec<usize> = Vec::new();
        let mut pair: HashMap<usize, usize> = HashMap::new();
        let mut found: Vec<(&'a str, usize, Option<usize>, Option<usize>)> = Vec::new();
        for j in from..end {
            match self.word(j) {
                "{" | "(" => open.push(j),
                "}" | ")" => {
                    if let Some(o) = open.pop() {
                        pair.insert(o, j);
                    }
                }
                _ => {}
            }
            if !self.is_name(j) {
                continue;
            }
            let prev = self.prev(j);
            let next = self.word(j + 1);
            let after_type = j > from
                && ((self.is_ident(j - 1) && (!keyword(prev) || PRIMITIVES.contains(&prev)))
                    || matches!(prev, ">" | "]"));
            let declares = after_type && matches!(next, "=" | ";" | "," | ":" | ")");
            let lambda =
                next == "->" || (matches!(prev, "(" | ",") && self.lambda_params_at(j, end));
            if declares || lambda {
                let block = open.iter().rev().find(|&&o| self.word(o) == "{").copied();
                let paren = open
                    .last()
                    .copied()
                    .filter(|&o| self.word(o) == "(" && block.is_none_or(|b| o > b));
                found.push((self.word(j), j, block, paren));
            }
        }
        let block_end = |b: Option<usize>| b.and_then(|b| pair.get(&b).copied()).unwrap_or(end);
        found
            .into_iter()
            .map(|(name, at, block, paren)| {
                let to = paren
                    .and_then(|p| pair.get(&p).copied())
                    .filter(|&c| self.word(c + 1) == "{")
                    .and_then(|c| pair.get(&(c + 1)).copied())
                    .unwrap_or_else(|| block_end(block));
                (name, at, to)
            })
            .collect()
    }

    /// Whether the name at `j` (after `(` or `,`) is among a lambda's parameters
    /// `(a, b) ->`.
    fn lambda_params_at(&self, j: usize, end: usize) -> bool {
        let mut k = j;
        while k < end && (self.is_ident(k) || self.word(k) == ",") {
            k += 1;
        }
        self.word(k) == ")" && self.word(k + 1) == "->"
    }

    /// The code `from..end` of method `method` (None: of an initializer or a field's
    /// value), `params` its parameters.
    fn code(&mut self, from: usize, end: usize, method: Option<&Node>, params: &HashSet<String>) {
        let mut locals: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for (n, a, b) in self.locals(from, end) {
            locals.entry(n).or_default().push((a, b));
        }
        let local = |w: &str, at: usize| {
            params.contains(w)
                || locals
                    .get(w)
                    .is_some_and(|v| v.iter().any(|&(a, b)| a <= at && at < b))
        };
        // The bodies of anonymous classes (`new X(…) {`), by their `{`.
        let mut anonymous: HashSet<usize> = HashSet::new();
        let mut i = from;
        while i < end {
            if anonymous.contains(&i) {
                i = self.unmatched_body(i, end, false);
                continue;
            }
            let w = self.word(i);
            // A call's type arguments (`x.<b>m()`): types.
            if w == "<"
                && self.prev(i) == "."
                && let Some(past) = self.type_args_end(i, end)
            {
                self.types(i + 1, past - 1);
                i = past;
                continue;
            }
            // A local class (`class L extends B {`): its header's types, its body apart.
            if matches!(w, "class" | "interface" | "enum" | "record")
                && self.prev(i) != "."
                && self.is_ident(i + 1)
                && matches!(self.word(i + 2), "{" | "<" | "(" | "extends" | "implements")
            {
                let mut open = i + 2;
                while open < end && !matches!(self.word(open), "{" | ";") {
                    open += 1;
                }
                self.types(i + 2, open);
                i = if self.word(open) == "{" {
                    let is_enum = w == "enum"
                        && self.constants_at(
                            open + 1,
                            self.close(open, end).saturating_sub(1),
                            self.word(i + 1),
                        );
                    self.unmatched_body(open, end, is_enum)
                } else {
                    open + 1
                };
                continue;
            }
            if !self.is_name(i) || PRIMITIVES.contains(&w) {
                i += 1;
                continue;
            }
            let prev = self.prev(i);
            // A label (`L0005: {`, `break L0005;`).
            if matches!(prev, "break" | "continue")
                || (self.word(i + 1) == ":" && matches!(prev, "" | ";" | "{" | "}"))
            {
                i += 1;
                continue;
            }
            if prev == "." || prev == "::" {
                // A member of what is before: of that class, when it is a class's name
                // (a static member's use).
                let receiver = self.out.marks.last().and_then(|m| {
                    let before = self.toks.get(i.checked_sub(2)?)?;
                    match &m.node {
                        Node::Class(raw) if m.start == before.start && !m.declared => {
                            Some(raw.clone())
                        }
                        _ => None,
                    }
                });
                self.member_use(i, end, method, receiver.as_deref());
                i += 1;
                continue;
            }
            let next = self.word(i + 1);
            if prev == "new" {
                i = self.class_use(i);
                // Its type arguments' classes; past its arguments, a body: an anonymous
                // class's.
                let mut k = i;
                if let Some(past) = (self.word(k) == "<")
                    .then(|| self.type_args_end(k, end))
                    .flatten()
                {
                    self.types(k + 1, past - 1);
                    k = past;
                    i = past;
                }
                if self.word(k) == "(" {
                    let past = self.close(k, end);
                    if self.word(past) == "{" {
                        anonymous.insert(past);
                    }
                }
                continue;
            }
            if next == "(" {
                self.member_use(i, end, method, None);
            } else if !local(w, i) || next == "." {
                // Where only a type goes (past its whole name, `a.b`, and its type
                // arguments, `b<c>`): after `instanceof`; before `.class`, `::new`, a name
                // it declares (`b x`, `b[] x`; with type arguments, one given a value or
                // ending a statement, not `f(a < b, c > d)`); or alone in brackets where a
                // value begins, before a value (a cast `(b) o`; not `if (b) f()`).
                let mut q = i;
                while self.word(q + 1) == "." && self.is_name(q + 2) {
                    q += 2;
                }
                let q = q + 1;
                let args = (self.word(q) == "<")
                    .then(|| self.type_args_end(q, end))
                    .flatten();
                let t = args.unwrap_or(q);
                let (past, after) = (self.word(t), self.word(t + 1));
                let opens_value = |k: Option<usize>| {
                    let Some(k) = k else {
                        return true;
                    };
                    let w = self.word(k);
                    !matches!(w, ")" | "]")
                        && (!self.is_ident(k)
                            || matches!(w, "return" | "throw" | "case" | "yield" | "assert"))
                };
                let typed = prev == "instanceof"
                    || (past == "." && after == "class")
                    || (past == "::" && after == "new")
                    || (self.is_ident(t)
                        && !keyword(past)
                        && (args.is_none() || matches!(self.word(t + 1), "=" | ";" | ":")))
                    || (past == "[" && after == "]")
                    || (prev == "("
                        && past == ")"
                        && opens_value(i.checked_sub(2))
                        && (self.is_ident(t + 1) && !keyword(after)
                            || matches!(after, "(" | "this" | "new" | "null")
                            || self
                                .toks
                                .get(t + 1)
                                .is_some_and(|tok| tok.kind == Kind::Literal)));
                // Elsewhere a local's (nothing marked), else a field's before a dot (a
                // variable comes before a class, and a package, in Java); where only a type
                // goes, a whole name's first part is a package's or a class's, a local of
                // that name or not.
                if !typed && local(w, i) {
                    i += 1;
                    continue;
                }
                if !typed && next == "." && self.is_field_name(w) {
                    self.member_use(i, end, method, None);
                    i += 1;
                    continue;
                }
                // A class (`Foo.bar`, `(Foo) x`, `Foo x`, `new Foo`), else a field; where
                // only a type goes, the rest of its name a type's too; then the classes of
                // its type arguments.
                match self.class_at(i, typed) {
                    Some((at, raw)) => {
                        self.named(at);
                        self.mark(at, Node::Class(raw), false);
                        i = if typed { q.max(at + 1) } else { at + 1 };
                        if let Some(past) = (self.word(i) == "<")
                            .then(|| self.type_args_end(i, end))
                            .flatten()
                        {
                            self.types(i + 1, past - 1);
                            i = past;
                        }
                        continue;
                    }
                    // (A type variable's name is no class's; of a whole name, its last
                    // part.)
                    None if typed => {
                        if q > i + 1 {
                            self.named(q - 1);
                        } else if !self.tvars.contains_key(w) {
                            self.named(i);
                        }
                        i = q;
                        if let Some(past) = args {
                            self.types(q + 1, past - 1);
                            i = past;
                        }
                        continue;
                    }
                    None => self.member_use(i, end, method, None),
                }
            }
            i += 1;
        }
    }

    /// The body opened at `open` of a class matched to none (an anonymous class's, a local
    /// class's, an enum constant's; an enum's when `is_enum`), where an unqualified name
    /// names nothing known; the token after it.
    fn unmatched_body(&mut self, open: usize, end: usize, is_enum: bool) -> usize {
        let close = self.close(open, end);
        self.anonymous += 1;
        self.bodies += 1;
        self.class_level(
            open + 1,
            close.saturating_sub(1),
            Some(Body {
                class: None,
                is_enum,
            }),
        );
        self.bodies -= 1;
        self.anonymous -= 1;
        close
    }

    /// The token after the `>` closing the type arguments opened at `lt` (`<`), when only
    /// type arguments' tokens are between: names, `.`, `,`, `[]`, a wildcard (`?` before
    /// `extends`, `super`, `,` or `>`) and its bound (not `&`: no type argument has one;
    /// `a < b && c > d` is a condition).
    fn type_args_end(&self, lt: usize, end: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut k = lt;
        while k < end {
            let w = self.word(k);
            match w {
                "<" => depth += 1,
                ">" => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(k + 1);
                    }
                }
                "[" if self.word(k + 1) == "]" => {}
                "?" if matches!(self.word(k + 1), "extends" | "super" | "," | ">") => {}
                "." | "," | "]" | "extends" | "super" => {}
                _ if self.is_ident(k) && (!keyword(w) || PRIMITIVES.contains(&w)) => {}
                _ => return None,
            }
            k += 1;
        }
        None
    }

    /// Whether `w` is a field's name: one the file refers to, or one a class whose body
    /// this is in declares.
    fn is_field_name(&self, w: &str) -> bool {
        self.idx.fields.contains_key(w)
            || self.scope.iter().any(|c| {
                self.idx
                    .declared
                    .get(&(c.raw.as_str(), true))
                    .is_some_and(|d| d.contains(w))
            })
    }

    /// The use of a member by the name at `i`: a method's when `(` follows (with its
    /// number of arguments) or `::` is before, else a field's. Matched to what method
    /// `method` refers to by that name first, then to what the file refers to; to a
    /// member of class `receiver` only, when that is known.
    fn member_use(&mut self, i: usize, end: usize, method: Option<&Node>, receiver: Option<&str>) {
        let name = self.word(i);
        let call = self.word(i + 1) == "(";
        let args = call.then(|| self.args(i + 1, end));
        let pool = if call || self.prev(i) == "::" {
            self.idx.methods.get(name)
        } else {
            self.idx.fields.get(name)
        };
        let qualified = matches!(self.prev(i), "." | "::");
        let Some(pool) = pool else {
            // Nothing referred to by that name: a name after a dot counts (but an array's
            // `length`); an unqualified one is a local's or a helper the writing made.
            if qualified && !(name == "length" && !call) {
                self.named(i);
            }
            return;
        };
        self.named(i);
        let maybe = self.under;
        let under = |a: &str, b: &str| maybe(a, b) == Some(true);
        let field = !(call || self.prev(i) == "::");
        let count = |r: &&Referred| args.is_none_or(|n| r.params == n);
        // Unqualified, a member of the innermost class whose body it is in that has one by
        // that name: one referred to of it or of a supertype, or one it declares (then
        // none, when none referred to is that one: a constant inlined), or may have (one
        // referred to of a class it may extend, a supertype of it not known: none). In an
        // anonymous or local class, none (its own, or what it extends, are not known).
        // Else one imported.
        let mut home: Option<Option<&str>> = None;
        if receiver.is_none() && !qualified {
            if self.anonymous > 0 {
                home = Some(None);
            }
            for c in self.scope.iter().rev() {
                if home.is_some() {
                    break;
                }
                let c = c.raw.as_str();
                if pool.iter().any(|r| {
                    count(r) && member_class(&r.node).is_some_and(|k| k == c || under(c, k))
                }) {
                    home = Some(Some(c));
                } else if self
                    .idx
                    .declared
                    .get(&(c, field))
                    .is_some_and(|d| d.contains(name))
                    || pool.iter().any(|r| {
                        count(r) && member_class(&r.node).is_some_and(|k| maybe(c, k).is_none())
                    })
                {
                    home = Some(None);
                }
            }
        }
        let statics: Vec<String> = if home.is_none() {
            self.idx
                .static_from
                .iter()
                .filter_map(|w| self.whole_class(w))
                .collect()
        } else {
            Vec::new()
        };
        let reachable = |class: &str| match home {
            Some(Some(c)) => c == class || under(c, class),
            Some(None) => false,
            None => statics.iter().any(|s| s == class),
        };
        let fits = |r: &&&Referred| {
            args.is_none_or(|n| r.params == n)
                && match receiver {
                    Some(c) => member_class(&r.node) == Some(c),
                    None => qualified || member_class(&r.node).is_some_and(reachable),
                }
        };
        let own = |r: &&&Referred| method.is_some() && r.from.as_ref() == method;
        let mut node = if pool.iter().filter(fits).any(|r| own(&r)) {
            one_node(pool.iter().filter(fits).filter(own).copied())
        } else {
            one_node(pool.iter().filter(fits).copied())
        };
        // Of none of the class before the dot: one referred to through a class it extends
        // or one extending it (a static member called as `Sub.m()` in the bytecode,
        // `Base.m()` written).
        if let Some(c) = receiver
            && node.is_none()
            && !pool.iter().any(|r| fits(&r))
        {
            let any = |r: &&&Referred| {
                args.is_none_or(|n| r.params == n)
                    && member_class(&r.node).is_some_and(|k| under(c, k) || under(k, c))
            };
            node = if pool.iter().filter(any).any(|r| own(&r)) {
                one_node(pool.iter().filter(any).filter(own).copied())
            } else {
                one_node(pool.iter().filter(any).copied())
            };
        }
        if let Some(n) = node.cloned() {
            self.mark(i, n, false);
        }
    }

    /// The number of arguments of the call whose `(` is at `open`.
    fn args(&self, open: usize, end: usize) -> usize {
        let close = self.close(open, end);
        if close <= open + 2 {
            return 0;
        }
        let mut n = 1;
        let mut depth = 0usize;
        for j in open + 1..close - 1 {
            match self.word(j) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                "," if depth == 0 => n += 1,
                _ => {}
            }
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method(class: &str, name: &str, desc: &str) -> Node {
        Node::Method {
            class: class.into(),
            name: name.into(),
            desc: desc.into(),
        }
    }

    fn field(class: &str, name: &str, ty: &str) -> Node {
        Node::Field {
            class: class.into(),
            name: name.into(),
            ty: ty.into(),
        }
    }

    fn member(shown: &str, node: Node, types: &[&str]) -> Member {
        Member {
            shown: shown.into(),
            node,
            params: types.len(),
            param_types: types.iter().map(|t| t.to_string()).collect(),
        }
    }

    fn refer(shown: &str, node: Node, params: usize, from: Option<&Node>) -> Referred {
        Referred {
            shown: shown.into(),
            node,
            params,
            from: from.cloned(),
        }
    }

    /// Each mark as `text@line:node` (`=` for a declaration).
    fn shown(text: &str, meta: &Meta) -> Vec<String> {
        meta.marks
            .iter()
            .map(|m| {
                let line = text[..m.start].matches('\n').count() + 1;
                let node = match &m.node {
                    Node::Class(c) => c.clone(),
                    Node::Field { class, name, .. } => format!("{class}.{name}"),
                    Node::Method { class, name, desc } => format!("{class}.{name}{desc}"),
                };
                format!(
                    "{}@{line}{}{node}",
                    &text[m.start..m.end],
                    if m.declared { "=" } else { ":" }
                )
            })
            .collect()
    }

    const TEXT: &str = "package a;

import b.Other;
import java.util.List;

/* loaded from: classes.dex */
public class Outer {
    private static final int COUNT = 3;
    List<Other> items;

    @Deprecated
    public Outer(int n /* v1 */) {
        super();
        this.items = Other.make(n, \"q(\");
    }

    public int q(String s) {
        return s.length();
    }

    public int q(Object o) {
        int items = 2;
        return q(\"x\") + items + COUNT;
    }

    public static class Inner implements Runnable {
        public final void run() {
            Outer.Inner x = null;
            new Inner();
        }
    }

    enum Kind {
        ONE,
        TWO(2) {
        };
    }
}
";

    fn known() -> Known {
        let q_s = method("a.Outer", "q", "(Ljava/lang/String;)I");
        let q_o = method("a.Outer", "q", "(Ljava/lang/Object;)I");
        let init = method("a.Outer", "<init>", "(I)V");
        let run = method("a.Outer$Inner", "run", "()V");
        Known {
            classes: vec![
                Declared {
                    raw: "a.Outer".into(),
                    shown: "a.Outer".into(),
                    outer: None,
                    members: vec![
                        member("COUNT", field("a.Outer", "COUNT", "I"), &[]),
                        member("items", field("a.Outer", "items", "Ljava/util/List;"), &[]),
                        member("Outer", init.clone(), &["int"]),
                        member("q", q_s.clone(), &["String"]),
                        member("q", q_o.clone(), &["Object"]),
                    ],
                },
                Declared {
                    raw: "a.Outer$Inner".into(),
                    shown: "a.Outer.Inner".into(),
                    outer: Some("a.Outer".into()),
                    members: vec![member("run", run.clone(), &[])],
                },
                Declared {
                    raw: "a.Outer$Kind".into(),
                    shown: "a.Outer.Kind".into(),
                    outer: Some("a.Outer".into()),
                    members: vec![
                        member("ONE", field("a.Outer$Kind", "ONE", "La/Outer$Kind;"), &[]),
                        member("TWO", field("a.Outer$Kind", "TWO", "La/Outer$Kind;"), &[]),
                    ],
                },
            ],
            refs: vec![
                refer("b.Other", Node::Class("b.Other".into()), 0, None),
                refer(
                    "java.lang.String",
                    Node::Class("java.lang.String".into()),
                    0,
                    None,
                ),
                refer(
                    "make",
                    method("b.Other", "make", "(ILjava/lang/String;)Ljava/util/List;"),
                    2,
                    Some(&init),
                ),
                refer(
                    "items",
                    field("a.Outer", "items", "Ljava/util/List;"),
                    0,
                    Some(&init),
                ),
                refer(
                    "length",
                    method("java.lang.String", "length", "()I"),
                    0,
                    Some(&q_s),
                ),
                refer("q", q_s.clone(), 1, Some(&q_o)),
                refer("COUNT", field("a.Outer", "COUNT", "I"), 0, Some(&q_o)),
                // Another `make` of two arguments, from another method: not this one's.
                refer("make", method("c.Third", "make", "(II)V"), 2, Some(&run)),
            ],
        }
    }

    #[test]
    fn declarations_and_uses() {
        let named = |w: &str| (w == "java.util.List").then(|| "java.util.List".to_string());
        let meta = marks(TEXT, &known(), &named, &|a, b| Some(a == b));
        assert_eq!(
            shown(TEXT, &meta),
            [
                "Other@3:b.Other",
                "List@4:java.util.List",
                "Outer@7=a.Outer",
                "COUNT@8=a.Outer.COUNT",
                "List@9:java.util.List",
                "Other@9:b.Other",
                "items@9=a.Outer.items",
                "Outer@12=a.Outer.<init>(I)V",
                "items@14:a.Outer.items",
                "Other@14:b.Other",
                "make@14:b.Other.make(ILjava/lang/String;)Ljava/util/List;",
                "q@17=a.Outer.q(Ljava/lang/String;)I",
                "String@17:java.lang.String",
                "length@18:java.lang.String.length()I",
                "q@21=a.Outer.q(Ljava/lang/Object;)I",
                // `items` here is the local's; `q("x")` the String one, the one this
                // method calls.
                "q@23:a.Outer.q(Ljava/lang/String;)I",
                "COUNT@23:a.Outer.COUNT",
                "Inner@26=a.Outer$Inner",
                "run@27=a.Outer$Inner.run()V",
                // `Outer.Inner`: the nested class, at its own name.
                "Inner@28:a.Outer$Inner",
                "Inner@29:a.Outer$Inner",
                "Kind@33=a.Outer$Kind",
                "ONE@34=a.Outer$Kind.ONE",
                "TWO@35=a.Outer$Kind.TWO",
            ]
        );
    }

    #[test]
    fn type_variables() {
        // A wildcard's bound is no field declared; a method's variable bounded by the
        // class's is erased to that one's bound (and is no class where a type goes). A
        // local is one in its block only.
        let text = "package a;

public class G<K extends Comparable<K>, V> {
                        public Map<? extends K, ? super V> w;
                        public <T extends K> int bound(T t) {
        T u = (T) t;
        return 0;
    }
                        public void run() {
        try {
            a.G.s();
                            } catch (RuntimeException a) {
            a.getMessage();
                            }
    }
}
";
        let run = method("a.G", "run", "()V");
        let s = method("a.G", "s", "()V");
        let known = Known {
            classes: vec![Declared {
                raw: "a.G".into(),
                shown: "a.G".into(),
                outer: None,
                members: vec![
                    member("w", field("a.G", "w", "Ljava/util/Map;"), &[]),
                    member("bound", method("a.G", "bound", "(I)I"), &["int"]),
                    member(
                        "bound",
                        method("a.G", "bound", "(Ljava/lang/Comparable;)I"),
                        &["Comparable"],
                    ),
                    member("run", run.clone(), &[]),
                    member("s", s.clone(), &[]),
                ],
            }],
            refs: vec![refer("s", s, 0, Some(&run))],
        };
        let meta = marks(text, &known, &|_| None, &|a, b| Some(a == b));
        let missed: Vec<&str> = meta.missed.iter().map(|&(a, b)| &text[a..b]).collect();
        assert_eq!(
            shown(text, &meta),
            [
                "G@3=a.G",
                "w@4=a.G.w",
                "bound@5=a.G.bound(Ljava/lang/Comparable;)I",
                "run@9=a.G.run()V",
                "G@11:a.G",
                "s@11:a.G.s()V",
            ]
        );
        // Classes of neither the input nor the platform, a call the bytecode has not.
        assert_eq!(
            missed,
            ["Comparable", "Map", "RuntimeException", "getMessage"]
        );
    }

    #[test]
    fn none_marked_wrongly() {
        // Overloads of one count told apart by nothing but order: none. Constructors with
        // parameters of the bytecode's only: by the others' types. A member of a class
        // neither in scope nor related: none. A field's name before a dot: the field, not
        // a class of that whole name.
        let text = "package a;\n\npublic class O {\n    static d a;\n\n    \
                    public void m() {\n        String s = String.valueOf(String.valueOf(1));\
                    \n        a.b();\n        bar();\n        Other.baz();\n    }\n\n    \
                    public class I {\n        public I() {\n        }\n\n        \
                    public I(int x) {\n        }\n    }\n\n    enum E {\n        A;\n\n        \
                    E() {\n        }\n\n        E(int a, int b) {\n        }\n    }\n}\n";
        let m = method("a.O", "m", "()V");
        let i0 = method("a.O$I", "<init>", "(La/O;)V");
        let i1 = method("a.O$I", "<init>", "(La/O;I)V");
        let e0 = method("a.O$E", "<init>", "(Ljava/lang/String;I)V");
        let e2 = method("a.O$E", "<init>", "(Ljava/lang/String;III)V");
        let declared = |raw: &str, outer: Option<&str>, members| Declared {
            raw: raw.into(),
            shown: raw.replace('$', "."),
            outer: outer.map(Into::into),
            members,
        };
        let known = Known {
            classes: vec![
                declared(
                    "a.O",
                    None,
                    vec![
                        member("a", field("a.O", "a", "La/d;"), &[]),
                        member("m", m.clone(), &[]),
                    ],
                ),
                declared(
                    "a.O$I",
                    Some("a.O"),
                    vec![member("I", i0, &["O"]), member("I", i1, &["O", "int"])],
                ),
                declared(
                    "a.O$E",
                    Some("a.O"),
                    vec![
                        member("A", field("a.O$E", "A", "La/O$E;"), &[]),
                        member("E", e0, &["String", "int"]),
                        member("E", e2, &["String", "int", "int", "int"]),
                    ],
                ),
            ],
            refs: vec![
                refer("a.Other", Node::Class("a.Other".into()), 0, None),
                refer(
                    "valueOf",
                    method("java.lang.String", "valueOf", "(I)S"),
                    1,
                    Some(&m),
                ),
                refer(
                    "valueOf",
                    method("java.lang.String", "valueOf", "(Ljava/lang/Object;)S"),
                    1,
                    Some(&m),
                ),
                refer("a", field("a.O", "a", "La/d;"), 0, Some(&m)),
                refer("b", method("a.d", "b", "()V"), 0, Some(&m)),
                refer("bar", method("a.Other", "bar", "()V"), 0, Some(&m)),
                refer("baz", method("a.Sub", "baz", "()V"), 0, Some(&m)),
            ],
        };
        let named =
            |w: &str| matches!(w, "a.b" | "a.d" | "java.lang.String").then(|| w.to_string());
        let meta = marks(text, &known, &named, &|a, b| Some(a == b));
        assert_eq!(
            shown(text, &meta),
            [
                "O@3=a.O",
                "a@4=a.O.a",
                "m@6=a.O.m()V",
                "String@7:java.lang.String",
                "String@7:java.lang.String",
                "String@7:java.lang.String",
                "a@8:a.O.a",
                "b@8:a.d.b()V",
                "Other@10:a.Other",
                "I@13=a.O$I",
                "I@14=a.O$I.<init>(La/O;)V",
                "I@17=a.O$I.<init>(La/O;I)V",
                "E@21=a.O$E",
                "A@22=a.O$E.A",
                "E@24=a.O$E.<init>(Ljava/lang/String;I)V",
                "E@27=a.O$E.<init>(Ljava/lang/String;III)V",
            ]
        );
    }

    #[test]
    fn scope_and_type_places() {
        // A class named as a field is where a type goes: the class. An inner class's call
        // of a method it inherits: that one, not the outer class's of that name. In an
        // anonymous class, an unqualified name: none.
        let text = "package a;\n\npublic class O {\n    private b b;\n\n    \
                    public void m(Object o) {\n        b bVar = (b) o;\n        b.run();\n        \
                    foo();\n        Runnable r = new Runnable() {\n            \
                    public void run() {\n                foo();\n            }\n        };\n    \
                    }\n\n    public void foo() {\n    }\n\n    class I extends B {\n        \
                    void n() {\n            foo();\n        }\n    }\n}\n";
        let m = method("a.O", "m", "(Ljava/lang/Object;)V");
        let n = method("a.O$I", "n", "()V");
        let foo = method("a.O", "foo", "()V");
        let bfoo = method("a.B", "foo", "()V");
        let known = Known {
            classes: vec![
                Declared {
                    raw: "a.O".into(),
                    shown: "a.O".into(),
                    outer: None,
                    members: vec![
                        member("b", field("a.O", "b", "La/b;"), &[]),
                        member("m", m.clone(), &["Object"]),
                        member("foo", foo.clone(), &[]),
                    ],
                },
                Declared {
                    raw: "a.O$I".into(),
                    shown: "a.O.I".into(),
                    outer: Some("a.O".into()),
                    members: vec![member("n", n.clone(), &[])],
                },
            ],
            refs: vec![
                refer("a.b", Node::Class("a.b".into()), 0, Some(&m)),
                refer("a.B", Node::Class("a.B".into()), 0, None),
                refer("b", field("a.O", "b", "La/b;"), 0, Some(&m)),
                refer("run", method("a.b", "run", "()V"), 0, Some(&m)),
                refer("foo", foo.clone(), 0, Some(&m)),
                refer("foo", bfoo, 0, Some(&n)),
            ],
        };
        let named = |w: &str| matches!(w, "a.b" | "a.B").then(|| w.to_string());
        let under = |a: &str, b: &str| Some(a == b || (a == "a.O$I" && b == "a.B"));
        let meta = marks(text, &known, &named, &under);
        assert_eq!(
            shown(text, &meta),
            [
                "O@3=a.O",
                "b@4:a.b",
                "b@4=a.O.b",
                "m@6=a.O.m(Ljava/lang/Object;)V",
                "b@7:a.b",
                "b@7:a.b",
                "b@8:a.O.b",
                "run@8:a.b.run()V",
                "foo@9:a.O.foo()V",
                "foo@17=a.O.foo()V",
                "I@20=a.O$I",
                "B@20:a.B",
                "n@21=a.O$I.n()V",
                "foo@22:a.B.foo()V",
            ]
        );
    }

    #[test]
    fn hidden_parameters_by_kind() {
        // A static class's constructor has no outer instance; an inner class's has; an
        // enum's has only its name and place first.
        let text = "package a;\n\npublic class O {\n    static class S {\n        \
                    S(int x) {\n        }\n    }\n\n    class I {\n        I(int x) {\n        \
                    }\n    }\n\n    enum E {\n        A(1);\n\n        E(int x) {\n        \
                    }\n    }\n}\n";
        let class = |raw: &str, shown: &str, ctor: &str| Declared {
            raw: raw.into(),
            shown: shown.into(),
            outer: Some("a.O".into()),
            members: vec![member(
                simple_of(shown),
                method(raw, "<init>", ctor),
                &if ctor.contains("String") {
                    vec!["String", "int", "int"]
                } else {
                    vec!["O", "int"]
                },
            )],
        };
        let known = Known {
            classes: vec![
                Declared {
                    raw: "a.O".into(),
                    shown: "a.O".into(),
                    outer: None,
                    members: Vec::new(),
                },
                class("a.O$S", "a.O.S", "(La/O;I)V"),
                class("a.O$I", "a.O.I", "(La/O;I)V"),
                class("a.O$E", "a.O.E", "(La/O;I)V"),
            ],
            refs: Vec::new(),
        };
        let meta = marks(text, &known, &|_| None, &|a, b| Some(a == b));
        assert_eq!(
            shown(text, &meta),
            [
                "O@3=a.O",
                "S@4=a.O$S",
                "I@9=a.O$I",
                "I@10=a.O$I.<init>(La/O;I)V",
                "E@14=a.O$E",
            ]
        );
    }

    #[test]
    fn conditions_type_arguments_and_unmatched_bodies() {
        // A condition in brackets is no cast; a type argument is a type's place; in a local
        // class, an enum constant's body, or a class a supertype of which is not known, an
        // unqualified name: none.
        let text = "package a;\n\npublic class O {\n    static boolean b;\n\n    \
                    public void m(Object o) {\n        if (b) foo();\n        \
                    while (b) this.foo();\n        \
                    java.util.List<b> l = (java.util.List<b>) o;\n        \
                    java.util.List<b> k = new java.util.ArrayList<b>();\n        \
                    class L extends B {\n            void n() {\n                \
                    foo();\n            }\n        }\n    }\n\n    public void foo() {\n    \
                    }\n\n    \
                    enum E {\n        \
                    A {\n            void k() {\n                foo();\n            }\n        \
                    };\n    }\n\n    class I extends X {\n        void n() {\n            \
                    foo();\n        }\n    }\n}\n";
        let m = method("a.O", "m", "(Ljava/lang/Object;)V");
        let foo = method("a.O", "foo", "()V");
        let b = field("a.O", "b", "Z");
        let n = method("a.O$I", "n", "()V");
        let known = Known {
            classes: vec![
                Declared {
                    raw: "a.O".into(),
                    shown: "a.O".into(),
                    outer: None,
                    members: vec![
                        member("b", b.clone(), &[]),
                        member("m", m.clone(), &["Object"]),
                        member("foo", foo.clone(), &[]),
                    ],
                },
                Declared {
                    raw: "a.O$I".into(),
                    shown: "a.O.I".into(),
                    outer: Some("a.O".into()),
                    members: vec![member("n", n.clone(), &[])],
                },
            ],
            refs: vec![
                refer("b", b, 0, Some(&m)),
                refer("foo", foo.clone(), 0, Some(&m)),
                refer("a.b", Node::Class("a.b".into()), 0, Some(&m)),
                refer("foo", method("a.B", "foo", "()V"), 0, None),
                refer("foo", method("a.O$E$1", "foo", "()V"), 0, None),
                refer("foo", method("a.X", "foo", "()V"), 0, Some(&n)),
            ],
        };
        let named = |w: &str| {
            matches!(
                w,
                "a.b" | "a.B" | "a.X" | "java.util.List" | "java.util.ArrayList"
            )
            .then(|| w.to_string())
        };
        let under = |a: &str, b: &str| match (a, b) {
            _ if a == b => Some(true),
            ("a.O$I", _) => None,
            _ => Some(false),
        };
        let meta = marks(text, &known, &named, &under);
        assert_eq!(
            shown(text, &meta),
            [
                "O@3=a.O",
                "b@4=a.O.b",
                "m@6=a.O.m(Ljava/lang/Object;)V",
                "b@7:a.O.b",
                "foo@7:a.O.foo()V",
                "b@8:a.O.b",
                "foo@8:a.O.foo()V",
                "List@9:java.util.List",
                "b@9:a.b",
                "List@9:java.util.List",
                "b@9:a.b",
                "List@10:java.util.List",
                "b@10:a.b",
                "ArrayList@10:java.util.ArrayList",
                "b@10:a.b",
                "B@11:a.B",
                "foo@18=a.O.foo()V",
                "I@29=a.O$I",
                "X@29:a.X",
                "n@30=a.O$I.n()V",
            ]
        );
    }

    #[test]
    fn conditions_calls_type_arguments_and_components() {
        // `a < b && c > d` is a condition (its names fields); a call's type argument, an
        // `instanceof`'s type, a class literal's, a constructor reference's: classes; a
        // record's components: no types.
        let text = "package a;\n\npublic class O {\n    static int a;\n    \
                    static int b;\n    static int c;\n\n    \
                    public boolean m(Object o) {\n        \
                    boolean z = a < b && c > a;\n        \
                    java.util.List<b> l = java.util.Collections.<b>emptyList();\n        \
                    Object k = b.class;\n        \
                    java.util.function.Supplier<b> s = b::new;\n        \
                    return o instanceof b;\n    }\n\n    \
                    record R(b a, int c) {\n    }\n}\n";
        let m = method("a.O", "m", "(Ljava/lang/Object;)Z");
        let fa = field("a.O", "a", "I");
        let fb = field("a.O", "b", "I");
        let fc = field("a.O", "c", "I");
        let known = Known {
            classes: vec![Declared {
                raw: "a.O".into(),
                shown: "a.O".into(),
                outer: None,
                members: vec![
                    member("a", fa.clone(), &[]),
                    member("b", fb.clone(), &[]),
                    member("c", fc.clone(), &[]),
                    member("m", m.clone(), &["Object"]),
                ],
            }],
            refs: vec![
                refer("a", fa, 0, Some(&m)),
                refer("b", fb, 0, Some(&m)),
                refer("c", fc, 0, Some(&m)),
                refer("a.b", Node::Class("a.b".into()), 0, Some(&m)),
            ],
        };
        let named = |w: &str| {
            matches!(
                w,
                "a.a"
                    | "a.b"
                    | "a.c"
                    | "java.util.List"
                    | "java.util.Collections"
                    | "java.util.function.Supplier"
            )
            .then(|| w.to_string())
        };
        let meta = marks(text, &known, &named, &|a, b| Some(a == b));
        assert_eq!(
            shown(text, &meta),
            [
                "O@3=a.O",
                "a@4=a.O.a",
                "b@5=a.O.b",
                "c@6=a.O.c",
                "m@8=a.O.m(Ljava/lang/Object;)Z",
                "a@9:a.O.a",
                "b@9:a.O.b",
                "c@9:a.O.c",
                // (`> a;` read as a local's declaration, `List<X> a;`: none, not wrong.)
                "List@10:java.util.List",
                "b@10:a.b",
                "Collections@10:java.util.Collections",
                "b@10:a.b",
                "b@11:a.b",
                "Supplier@12:java.util.function.Supplier",
                "b@12:a.b",
                "b@12:a.b",
                "b@13:a.b",
                "b@16:a.b",
            ]
        );
    }

    #[test]
    fn whole_names_where_types_go() {
        // A whole name where only a type goes is a class's though its first part is a
        // field's; as one with type arguments before `::new`; after an annotation, a type.
        let text = "package a;\n\npublic class O {\n    static int a;\n    static int b;\n\n    \
                    public void m(Object o) {\n        boolean z = o instanceof a.b;\n        \
                    Object k = a.b.class;\n        Object j = a.b[].class;\n        \
                    java.util.function.Supplier<a.b> s = a.b::new;\n        \
                    a.b y = (a.b) o;\n        Object g = b<O>::new;\n        \
                    int n = a.hashCode();\n    }\n\n    \
                    static class I implements @N b, Runnable {\n    }\n}\n";
        let m = method("a.O", "m", "(Ljava/lang/Object;)V");
        let fa = field("a.O", "a", "I");
        let fb = field("a.O", "b", "I");
        let known = Known {
            classes: vec![Declared {
                raw: "a.O".into(),
                shown: "a.O".into(),
                outer: None,
                members: vec![
                    member("a", fa.clone(), &[]),
                    member("b", fb.clone(), &[]),
                    member("m", m.clone(), &["Object"]),
                ],
            }],
            refs: vec![
                refer("a", fa, 0, Some(&m)),
                refer("b", fb.clone(), 0, Some(&m)),
                refer("a.b", Node::Class("a.b".into()), 0, Some(&m)),
            ],
        };
        let named = |w: &str| {
            matches!(w, "a.b" | "a.O" | "java.util.function.Supplier").then(|| w.to_string())
        };
        let meta = marks(text, &known, &named, &|a, b| Some(a == b));
        let shown = shown(text, &meta);
        let on = |line: &str| -> Vec<String> {
            let at = format!("@{line}");
            shown.iter().filter(|s| s.contains(&at)).cloned().collect()
        };
        for line in ["8", "9", "10", "12"] {
            assert!(
                on(line)
                    .iter()
                    .all(|s| s.starts_with("b@") && s.ends_with(":a.b")),
                "{line}: {:?}",
                on(line)
            );
        }
        assert_eq!(on("8").len(), 1);
        assert_eq!(on("12").len(), 2);
        assert_eq!(
            on("11"),
            [
                "Supplier@11:java.util.function.Supplier",
                "b@11:a.b",
                "b@11:a.b"
            ]
        );
        assert_eq!(on("13"), ["b@13:a.b", "O@13:a.O"]);
        // Not where a type goes: field `a` (its method not referred to: none).
        assert_eq!(on("14"), ["a@14:a.O.a"]);
        assert_eq!(on("17"), ["b@17:a.b"]);
    }

    #[test]
    fn locals_and_packages_where_types_go() {
        // A local's name first in a whole name where only a type goes: still the class's
        // (a type's name is no variable's); a lower-case first part of a whole name no
        // class has: a package's; a varargs component's name: no type.
        let text = "package a;\n\npublic class O {\n    static int b;\n\n    \
                    public void m(Object a) {\n        a.b r = (a.b) a;\n        \
                    a.z q = null;\n        int n = a.hashCode();\n    }\n\n    \
                    record R(b... f) {\n    }\n}\n";
        let m = method("a.O", "m", "(Ljava/lang/Object;)V");
        let fb = field("a.O", "b", "I");
        let known = Known {
            classes: vec![Declared {
                raw: "a.O".into(),
                shown: "a.O".into(),
                outer: None,
                members: vec![
                    member("b", fb.clone(), &[]),
                    member("m", m.clone(), &["Object"]),
                ],
            }],
            refs: vec![
                refer("b", fb, 0, Some(&m)),
                refer("a.b", Node::Class("a.b".into()), 0, Some(&m)),
                refer("a.a", Node::Class("a.a".into()), 0, Some(&m)),
                refer("a.f", Node::Class("a.f".into()), 0, None),
            ],
        };
        let named = |w: &str| matches!(w, "a.b" | "a.a" | "a.f").then(|| w.to_string());
        let meta = marks(text, &known, &named, &|a, b| Some(a == b));
        assert_eq!(
            shown(text, &meta),
            [
                "O@3=a.O",
                "b@4=a.O.b",
                "m@6=a.O.m(Ljava/lang/Object;)V",
                "b@7:a.b",
                "b@7:a.b",
                "b@12:a.b",
            ]
        );
    }

    #[test]
    fn text_block_escapes() {
        let t = "x = \"\"\"\n  a \\\"\"\" b\n  \"\"\"; y";
        let words: Vec<&str> = lex(t).iter().map(|k| &t[k.start..k.end]).collect();
        assert_eq!(
            words,
            ["x", "=", "\"\"\"\n  a \\\"\"\" b\n  \"\"\"", ";", "y"]
        );
    }

    #[test]
    fn lexed_whole() {
        let t = "x = 0x1e+2 + 1e+2 + 'a' + \"b\\\"c\" /* d */ + // e\n f::g -> h... e\u{301}x";
        let words: Vec<&str> = lex(t).iter().map(|k| &t[k.start..k.end]).collect();
        assert_eq!(
            words,
            [
                "x",
                "=",
                "0x1e",
                "+",
                "2",
                "+",
                "1e+2",
                "+",
                "'a'",
                "+",
                "\"b\\\"c\"",
                "+",
                "f",
                "::",
                "g",
                "->",
                "h",
                "...",
                "e\u{301}x"
            ]
        );
    }
}
