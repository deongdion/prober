//! What a file's code is matched to (see [`crate::meta`]): the classes written in it with
//! their members, and what their bytecode refers to.

use std::collections::HashSet;

use crate::dex::{DexFile, opcode::IndexKind};
use crate::meta::{Declared, Known, Member, Node, Referred};

use super::Program;

/// Work a file's lookups of inherited members' names may take (past it, a member is
/// known by its name in the dex).
const LOOKUP_WORK: usize = 1 << 20;

const PRIMITIVES: &[&str] = &[
    "boolean", "byte", "char", "short", "int", "long", "float", "double", "void",
];

/// Collects one file's [`Known`].
struct Collect<'p, 'q> {
    prog: &'q Program<'p>,
    known: Known,
    /// Each class and field referred to, once from each method (a method's every call,
    /// in order: see [`Referred`]).
    seen: HashSet<(Node, Option<Node>)>,
    /// Work left for looking up the names of members referred to through a class that
    /// inherits them (see [`crate::members::MemberNames::field_within`]).
    work: std::cell::Cell<usize>,
}

impl Collect<'_, '_> {
    /// Takes `n` of the work left; false when there is not that much.
    fn take(&self, n: usize) -> bool {
        let left = self.work.get();
        self.work.set(left.saturating_sub(n));
        left >= n
    }

    /// The name field `name` (of type `ty`, raw) referred to through class `class` is
    /// written by: the one of the class declaring it (`class` or a supertype).
    fn field_shown(&self, class: &str, name: &str, ty: &str) -> String {
        let n = self
            .prog
            .members
            .field_within(class, name, ty, &|n| self.take(n))
            .unwrap_or(name);
        crate::rename::code_ident(n).into_owned()
    }

    /// As [`Collect::field_shown`], of method `name` with Java signature `sig`.
    fn method_shown(&self, class: &str, name: &str, sig: &str) -> String {
        let n = self
            .prog
            .members
            .method_within(class, name, || Some(sig.to_string()), &|n| self.take(n))
            .unwrap_or(name);
        crate::rename::code_ident(n).into_owned()
    }

    /// The class (raw) of type `raw` (an array's element's), if not a primitive.
    fn class_of(raw: &str) -> Option<&str> {
        let base = raw.trim_end_matches("[]");
        (!PRIMITIVES.contains(&base) && !base.is_empty()).then_some(base)
    }

    /// The simple name type `raw` is written by, with an array's `[]`s.
    fn simple(&self, raw: &str) -> String {
        let base = raw.trim_end_matches("[]");
        let dims = &raw[base.len()..];
        format!("{}{dims}", self.simple_base(base))
    }

    /// The simple name class `base` is written by.
    fn simple_base(&self, base: &str) -> String {
        let shown = self.prog.names.display(base);
        shown
            .rsplit(['.', '$'])
            .next()
            .unwrap_or(&shown)
            .to_string()
    }

    fn refer(&mut self, shown: String, node: Node, params: usize, from: Option<&Node>) {
        let every = matches!(node, Node::Method { .. }) && from.is_some();
        if every || self.seen.insert((node.clone(), from.cloned())) {
            self.known.refs.push(Referred {
                shown,
                node,
                params,
                from: from.cloned(),
            });
        }
    }

    /// Type `raw` as a class referred to (an array's element's; none for a primitive).
    fn refer_type(&mut self, raw: &str, from: Option<&Node>) {
        if let Some(c) = Self::class_of(raw) {
            let shown = self.prog.names.display(c).into_owned();
            self.refer(shown, Node::Class(c.to_string()), 0, from);
        }
    }
}

/// The descriptor of method `idx`'s proto (`(Ljava/lang/String;)I`), and the raw names of
/// its parameters' types and its return type.
fn proto(
    dex: &DexFile,
    types: &[Box<str>],
    proto_idx: u32,
) -> Option<(String, Vec<String>, String)> {
    let p = dex.proto(proto_idx).ok()?;
    let params = dex.type_list(p.parameters_off).ok()?;
    let mut desc = String::from("(");
    let mut raws = Vec::with_capacity(params.len());
    for &t in &params {
        desc.push_str(&dex.type_descriptor(t).ok()?);
        raws.push(types.get(t as usize)?.to_string());
    }
    desc.push(')');
    desc.push_str(&dex.type_descriptor(p.return_type).ok()?);
    Some((desc, raws, types.get(p.return_type as usize)?.to_string()))
}

impl Program<'_> {
    /// What the file of top-level class `top` (raw) is matched to.
    pub(super) fn known(&self, top: &str) -> Known {
        let mut c = Collect {
            prog: self,
            known: Known::default(),
            seen: HashSet::new(),
            work: std::cell::Cell::new(LOOKUP_WORK),
        };
        let Some(&first) = self.first.get(top) else {
            return c.known;
        };
        // Each class with the one it is written in (None for the top-level one).
        let mut todo: Vec<(super::ClassRef, Option<String>)> = vec![(first, None)];
        let mut done = HashSet::new();
        while let Some(((di, def_idx), outer)) = todo.pop() {
            if !done.insert((di, def_idx)) {
                continue;
            }
            let (Some(dex), Some(types)) = (self.dexes.get(di), self.orig_types.get(di)) else {
                continue;
            };
            let Ok(def) = dex.class_def(def_idx) else {
                continue;
            };
            let ty = |i: u32| types.get(i as usize).map_or("", |s| &**s);
            let raw = ty(def.class).to_string();
            if let Some(nested) = self.inner.get(raw.as_str()) {
                todo.extend(nested.iter().map(|&r| (r, Some(raw.clone()))));
            }
            class(&mut c, dex, types, &def, &raw, outer);
        }
        c.known
    }
}

/// Class `raw` (defined by `def`) of the file of `top`: declared, with its members, and
/// what its bytecode refers to.
fn class(
    c: &mut Collect,
    dex: &DexFile,
    types: &[Box<str>],
    def: &crate::dex::ClassDef,
    raw: &str,
    outer: Option<String>,
) {
    let ty = |i: u32| types.get(i as usize).map_or("", |s| &**s);
    let shown = c.prog.names.display(raw).into_owned();
    let simple = shown.rsplit(['.']).next().unwrap_or(&shown).to_string();
    let mut members = Vec::new();
    // Its own types: supertypes.
    if def.superclass != crate::dex::NO_INDEX {
        c.refer_type(ty(def.superclass), None);
    }
    for i in dex.type_list(def.interfaces_off).unwrap_or_default() {
        c.refer_type(ty(i), None);
    }
    let data = dex.class_data(def.class_data_off).unwrap_or_default();
    for f in data.static_fields.iter().chain(&data.instance_fields) {
        let Ok(fid) = dex.field(f.field) else {
            continue;
        };
        let (Ok(name), Ok(desc)) = (dex.string(fid.name), dex.type_descriptor(fid.type_)) else {
            continue;
        };
        let shown =
            crate::rename::code_ident(c.prog.members.field(raw, &name, ty(fid.type_))).into_owned();
        c.refer_type(ty(fid.type_), None);
        members.push(Member {
            shown,
            node: Node::Field {
                class: raw.to_string(),
                name: name.into_owned(),
                ty: desc.into_owned(),
            },
            params: 0,
            param_types: Vec::new(),
        });
    }
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        let Ok(mid) = dex.method(m.method) else {
            continue;
        };
        let Ok(name) = dex.string(mid.name) else {
            continue;
        };
        if name == "<clinit>" {
            code(c, dex, types, m.code_off, None);
            continue;
        }
        let Some((desc, params, ret)) = proto(dex, types, mid.proto) else {
            continue;
        };
        let sig = crate::members::method_descriptor(dex, types, m.method).unwrap_or_default();
        let written = if name == "<init>" {
            simple.clone()
        } else {
            crate::rename::code_ident(c.prog.members.method(raw, &name, &sig)).into_owned()
        };
        for p in &params {
            c.refer_type(p, None);
        }
        c.refer_type(&ret, None);
        let node = Node::Method {
            class: raw.to_string(),
            name: name.into_owned(),
            desc,
        };
        code(c, dex, types, m.code_off, Some(&node));
        members.push(Member {
            shown: written,
            node,
            params: params.len(),
            param_types: params.iter().map(|p| c.simple(p)).collect(),
        });
    }
    c.known.classes.push(Declared {
        raw: raw.to_string(),
        shown,
        outer,
        members,
    });
}

/// What the code at `code_off` (of method `from`) refers to: classes, fields, methods.
fn code(c: &mut Collect, dex: &DexFile, types: &[Box<str>], code_off: u32, from: Option<&Node>) {
    if code_off == 0 {
        return;
    }
    let Ok(item) = dex.code_item(code_off) else {
        return;
    };
    let ty = |i: u32| types.get(i as usize).map_or("", |s| &**s);
    for t in &item.tries {
        for h in t.handlers.iter() {
            // A catch of all is written as one of `Throwable`.
            match h.type_ {
                Some(e) => c.refer_type(ty(e), from),
                None => c.refer_type("java.lang.Throwable", from),
            }
        }
    }
    for insn in item.insns.iter() {
        let Ok(crate::dex::insn::Item::Insn(i)) = insn else {
            continue;
        };
        match i.info().index {
            IndexKind::Type => c.refer_type(ty(i.index), from),
            IndexKind::Field => field(c, dex, types, i.index, from),
            IndexKind::Method | IndexKind::MethodProto => method(c, dex, types, i.index, from),
            // A method handle's target, and those a call site's arguments name (a lambda's
            // method, a reference `A::m`).
            IndexKind::MethodHandle => handle(c, dex, types, i.index, from),
            IndexKind::CallSite => {
                for v in dex.call_site(i.index).unwrap_or_default() {
                    if let crate::dex::value::EncodedValue::MethodHandle(h) = v {
                        handle(c, dex, types, h, from);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Refers to field `index` from `from`.
fn field(c: &mut Collect, dex: &DexFile, types: &[Box<str>], index: u32, from: Option<&Node>) {
    let ty = |i: u32| types.get(i as usize).map_or("", |s| &**s);
    let Ok(f) = dex.field(index) else {
        return;
    };
    let (Ok(name), Ok(desc)) = (dex.string(f.name), dex.type_descriptor(f.type_)) else {
        return;
    };
    let class = ty(f.class);
    c.refer_type(class, from);
    let shown = c.field_shown(class, &name, ty(f.type_));
    c.refer(
        shown,
        Node::Field {
            class: class.to_string(),
            name: name.into_owned(),
            ty: desc.into_owned(),
        },
        0,
        from,
    );
}

/// Refers to method `index` from `from`.
fn method(c: &mut Collect, dex: &DexFile, types: &[Box<str>], index: u32, from: Option<&Node>) {
    let ty = |i: u32| types.get(i as usize).map_or("", |s| &**s);
    let Ok(m) = dex.method(index) else {
        return;
    };
    let (Ok(name), Some((desc, params, ret))) = (dex.string(m.name), proto(dex, types, m.proto))
    else {
        return;
    };
    let class = ty(m.class);
    c.refer_type(class, from);
    for p in &params {
        c.refer_type(p, from);
    }
    c.refer_type(&ret, from);
    let sig = crate::members::method_descriptor(dex, types, index).unwrap_or_default();
    let shown = if name == "<init>" {
        c.simple(class)
    } else {
        c.method_shown(class, &name, &sig)
    };
    c.refer(
        shown,
        Node::Method {
            class: class.to_string(),
            name: name.into_owned(),
            desc,
        },
        params.len(),
        from,
    );
}

/// Refers to what method handle `index` names from `from`.
fn handle(c: &mut Collect, dex: &DexFile, types: &[Box<str>], index: u32, from: Option<&Node>) {
    let Ok(h) = dex.method_handle(index) else {
        return;
    };
    if h.is_field() {
        field(c, dex, types, h.target, from);
    } else {
        method(c, dex, types, h.target, from);
    }
}
