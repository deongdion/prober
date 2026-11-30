//! Fallback output: class/field/method declarations with every instruction listed in order.
//!
//! No control-flow or type recovery. Every instruction, branch target, payload and
//! try/catch range of the input is emitted.

use std::fmt::Write;

use super::{escape_java_string, flags as F, notes::Note};
use crate::signature as sig;

pub(crate) mod enums;
mod flow;
pub mod imports;
mod lock;
pub(crate) mod outer;
mod simple;
mod typed;
use crate::{
    Result,
    dex::{
        Annotation, AnnotationsDirectory, ClassDef, DexFile, EncodedMethod, NO_INDEX,
        VISIBILITY_SYSTEM,
        insn::{Insn, Item, Payload},
        mutf8,
        opcode::IndexKind,
        reader::Cursor,
        value::{EncodedValue, read_array_body},
    },
};

/// Puts this thread's state of writing back to its start (after a panic in writing).
pub(crate) fn reset_after_panic() {
    simple::tidy_reset();
}

/// Per-dex lookup context. `types` holds Java names for every type id.
pub struct Ctx<'a> {
    pub dex: &'a DexFile,
    pub types: &'a [Box<str>],
    /// Names before aliasing, for "renamed from" comments.
    pub orig_types: &'a [Box<str>],
    pub hierarchy: &'a crate::hierarchy::Hierarchy,
    pub names: &'a crate::rename::ClassNames,
    pub members: &'a crate::members::MemberNames,
    /// Type variables of enclosing classes with their erasures (raw names), outermost first.
    pub outer_scope: &'a [(String, String)],
    /// Type variables of methods enclosing the class Java does not see where it is
    /// written (simple mode), with the types written for them.
    pub hidden: &'a [(String, sig::Type)],
    /// Dex name and source file of the enclosing class; equal values are not repeated.
    pub outer_origin: Option<(&'a str, Option<&'a str>)>,
    /// Use debug info: parameter names, source lines, local variables.
    pub debug_info: bool,
    /// App resource names, for `R.type.name` comments on resource id literals.
    pub resources: Option<&'a crate::res::Names>,
    /// Method bodies as Java-like statements (`simple` mode) instead of instructions.
    pub simple: bool,
    /// In simple mode, a value read once written where it is read (`restructure` mode).
    pub inline: bool,
    /// Original source files and line numbers from a mapping file.
    pub mapping: Option<&'a crate::mapping::Mapping>,
    /// Most text this class may write (its share of the run's budget); checked as it is
    /// written, so one annotation, field list or method cannot run far past it.
    pub limit: usize,
    /// Most text of one method body; the rest of it is left out with a comment.
    pub method_limit: usize,
    /// Whether the class is written again within a larger limit where it does not fit
    /// this one (a body too large for the class's room fails it then, instead of being
    /// written with `goto`).
    pub larger_limit: bool,
    /// Most work of the passes tidying one method's text (see `simple::tidy_begin`).
    pub tidy_work: u64,
    /// Written as an enum constant's body: its members only, without its constructors
    /// (the enum uses it only when they just hand on to the enum's, see `enums`).
    pub constant_body: bool,
    /// Inner classes written with their outer instance implicit (see `outer`), by raw
    /// name.
    pub outer_this: &'a std::collections::HashMap<Box<str>, outer::OuterThis>,
    /// Classes written nested by their name alone (no InnerClass) to write static, by raw
    /// name: made where no instance of the class they are written in is at hand, or in a
    /// generic class.
    pub bare_static: &'a std::collections::HashSet<Box<str>>,
    /// Enums other classes rely on in a way their constant list would break (see
    /// `enums::shared`), by raw name.
    pub shared_enums: &'a std::collections::HashSet<Box<str>>,
    /// Superclasses given the type arguments their class's interfaces need (simple mode).
    pub generic_supers: &'a std::collections::HashMap<Box<str>, sig::Type>,
    /// Members with a generic signature (restructure mode, see [`generic_members`]).
    pub generic_members: &'a std::collections::HashSet<Box<str>>,
    /// The kinds of declaration annotation types of the app apply to (simple mode, see
    /// [`annotation_targets`]).
    pub annotation_targets: &'a std::collections::HashMap<Box<str>, Box<[Box<str>]>>,
    /// Per method, the parameters a cast `null` does not fit (restructure mode, see
    /// [`var_params`]).
    pub var_params: &'a std::collections::HashMap<Box<str>, crate::clsp::ParamVars>,
    /// Work of the dex's calls looking up the methods they call (see `simple::look`).
    pub lookups: &'a crate::input::Lookups,
}

/// A nested class already written: its raw name, its class def when in the same dex
/// as its outer class, its text, and for a subclass of an enum its text as a constant's
/// body.
pub struct Inner {
    pub raw: Box<str>,
    pub def: Option<u32>,
    pub text: String,
    pub body: Option<String>,
}

/// Type variables in scope: name and erasure (raw Java name).
type ScopeVec = Vec<(String, String)>;

fn scope_refs(s: &ScopeVec) -> Vec<(&str, &str)> {
    s.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect()
}

/// Adds type parameters to `scope`, each with the erasure of its first bound.
pub fn push_type_params(scope: &mut ScopeVec, params: &[sig::TypeParam]) {
    let start = scope.len();
    for p in params {
        scope.push((p.name.clone(), "java.lang.Object".into()));
    }
    for (k, p) in params.iter().enumerate() {
        let e = sig::param_erasure(p, &scope_refs(scope));
        scope[start + k].1 = e;
    }
}

fn type_params_in_scope(params: &[sig::TypeParam], scope: &[(&str, &str)]) -> bool {
    params
        .iter()
        .all(|p| p.bounds.iter().all(|b| b.vars_in_scope(scope)))
}

/// For each descriptor interface, the index of the signature interface with the same erasure.
/// `None` unless the two lists match one to one.
fn interface_order(
    ctx: &Ctx,
    cs: &sig::ClassSig,
    interfaces: &[u32],
    scope: &[(&str, &str)],
) -> Option<Vec<usize>> {
    if cs.interfaces.len() != interfaces.len() {
        return None;
    }
    let mut used = vec![false; interfaces.len()];
    let mut order = Vec::with_capacity(interfaces.len());
    for &i in interfaces {
        let raw = ctx.raw_ty(i);
        let k = (0..cs.interfaces.len())
            .find(|&k| !used[k] && checked(ctx, &cs.interfaces[k], raw, scope).is_some())?;
        used[k] = true;
        order.push(k);
    }
    Some(order)
}

/// Generic type `t` if its erasure is `raw` and every variable is in scope.
fn checked(ctx: &Ctx, t: &sig::Type, raw: &str, scope: &[(&str, &str)]) -> Option<String> {
    (t.vars_in_scope(scope) && t.erasure(scope).as_deref() == Some(raw)).then(|| ctx.render(t))
}

/// Counters accumulated while emitting.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub classes: u64,
    pub fields: u64,
    pub methods: u64,
    pub methods_with_code: u64,
    pub insns: u64,
    pub method_decode_errors: u64,
    pub overrides: u64,
    /// `simple` mode bodies written with variables out of the IR, and those left with
    /// register names; copies of phi arguments written; variables declared `Object`
    /// though a value in them has a type.
    pub typed_methods: u64,
    pub register_methods: u64,
    pub copies: u64,
    pub object_vars: u64,
    /// `simple` bodies with variables written as labeled blocks and loops, and those
    /// keeping `goto`: an irreducible graph, one nested too deep, copies after a branch,
    /// or a body that indented passes the text limit (written as lines, it fits).
    pub structured_methods: u64,
    pub goto_methods: u64,
    /// Plans failing the check that every edge is written (left with `goto`).
    pub flow_mismatches: u64,
    /// `simple` mode: bridge methods left out (each only calls the method it stands
    /// for, which a compiler writes again).
    pub bridges: u64,
    /// `simple` mode: enum classes written with their constants.
    pub enums: u64,
}

impl Stats {
    pub fn add(&mut self, o: &Stats) {
        self.classes += o.classes;
        self.fields += o.fields;
        self.methods += o.methods;
        self.methods_with_code += o.methods_with_code;
        self.insns += o.insns;
        self.method_decode_errors += o.method_decode_errors;
        self.overrides += o.overrides;
        self.typed_methods += o.typed_methods;
        self.register_methods += o.register_methods;
        self.structured_methods += o.structured_methods;
        self.goto_methods += o.goto_methods;
        self.flow_mismatches += o.flow_mismatches;
        self.bridges += o.bridges;
        self.enums += o.enums;
        self.copies += o.copies;
        self.object_vars += o.object_vars;
    }
}

impl Ctx<'_> {
    fn ty(&self, idx: u32) -> &str {
        self.types.get(idx as usize).map(|s| &**s).unwrap_or("?")
    }

    /// `invoke-static@a.B.m(int):void` or `static-get@a.B.f:int`.
    fn method_handle(&self, out: &mut String, idx: u32) {
        match self.dex.method_handle(idx) {
            Ok(h) => {
                let kind = crate::dex::METHOD_HANDLE_KINDS
                    .get(h.kind as usize)
                    .copied()
                    .unwrap_or("kind?");
                let _ = write!(out, "{kind}@");
                if h.is_field() {
                    self.field_ref(out, h.target);
                } else {
                    self.method_ref(out, h.target);
                }
            }
            Err(_) => {
                let _ = write!(out, "method_handle@{idx}");
            }
        }
    }

    /// `call_site@0("name", (int):int, extra...) bootstrap invoke-static@a.B.bsm(...)`.
    fn call_site(&self, out: &mut String, idx: u32) {
        match self.dex.call_site(idx) {
            Ok(items) if items.len() >= 3 => {
                let _ = write!(out, "call_site@{idx}(");
                for (k, v) in items[1..].iter().enumerate() {
                    if k > 0 {
                        out.push_str(", ");
                    }
                    self.value(out, v);
                }
                out.push_str(") bootstrap ");
                self.value(out, &items[0]);
            }
            _ => {
                let _ = write!(out, "call_site@{idx}");
            }
        }
    }

    fn render(&self, t: &sig::Type) -> String {
        let mut s = String::new();
        t.write(&mut s, &|r: &str| self.names.display(r).into_owned());
        s
    }

    fn render_params(&self, params: &[sig::TypeParam]) -> String {
        let mut s = String::new();
        sig::write_params(params, &mut s, &|r: &str| {
            self.names.display(r).into_owned()
        });
        s
    }

    fn raw_ty(&self, idx: u32) -> &str {
        self.orig_types
            .get(idx as usize)
            .map(|s| &**s)
            .unwrap_or("?")
    }

    fn string_lit(&self, out: &mut String, idx: u32) {
        match self.dex.string_bytes(idx) {
            // Printable ASCII without quotes or backslashes needs no escaping or decoding.
            Ok(b)
                if b.iter()
                    .all(|&c| (0x20..=0x7e).contains(&c) && c != b'"' && c != b'\\') =>
            {
                out.push('"');
                // SAFETY: every byte is printable ASCII.
                out.push_str(unsafe { std::str::from_utf8_unchecked(b) });
                out.push('"');
            }
            Ok(b) => escape_java_string(out, &mutf8::to_utf16(b)),
            Err(_) => {
                let _ = write!(out, "string@{idx}");
            }
        }
    }

    fn field_ref(&self, out: &mut String, idx: u32) {
        match self.dex.field(idx) {
            Ok(f) => {
                let name = self.dex.string(f.name).unwrap_or_default();
                let named = self.members.field_within(
                    self.raw_ty(f.class),
                    &name,
                    self.raw_ty(f.type_),
                    &|n| self.lookups.spend(n as u64),
                );
                out.push_str(self.ty(f.class));
                out.push('.');
                let Some(name) = named else {
                    let _ = write!(
                        out,
                        "{} {}:{}",
                        crate::rename::code_ident(&name),
                        Note::NotLookedUp,
                        self.ty(f.type_)
                    );
                    return;
                };
                out.push_str(&crate::rename::code_ident(name));
                out.push(':');
                out.push_str(self.ty(f.type_));
            }
            Err(_) => {
                let _ = write!(out, "field@{idx}");
            }
        }
    }

    fn proto_sig(&self, out: &mut String, proto: u32) {
        match self
            .dex
            .proto(proto)
            .and_then(|p| Ok((p, self.dex.type_list(p.parameters_off)?)))
        {
            Ok((p, params)) => {
                out.push('(');
                for (i, t) in params.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    out.push_str(self.ty(*t));
                }
                out.push_str("):");
                out.push_str(self.ty(p.return_type));
            }
            Err(_) => {
                let _ = write!(out, "proto@{proto}");
            }
        }
    }

    fn method_ref(&self, out: &mut String, idx: u32) {
        match self.dex.method(idx) {
            Ok(m) => {
                let name = self.dex.string(m.name).unwrap_or_default();
                let named = crate::members::renamed_method(
                    self.members,
                    self.dex,
                    self.orig_types,
                    idx,
                    self.raw_ty(m.class),
                    &name,
                    self.lookups,
                );
                out.push_str(self.ty(m.class));
                out.push('.');
                out.push_str(&crate::rename::code_ident(named.unwrap_or(&name)));
                if named.is_none() {
                    let _ = write!(out, " {}", Note::NotLookedUp);
                }
                self.proto_sig(out, m.proto);
            }
            Err(_) => {
                let _ = write!(out, "method@{idx}");
            }
        }
    }

    fn value(&self, out: &mut String, v: &EncodedValue) {
        match v {
            EncodedValue::Byte(x) => {
                let _ = write!(out, "{x}");
            }
            EncodedValue::Short(x) => {
                let _ = write!(out, "{x}");
            }
            EncodedValue::Char(x) => escape_char(out, *x),
            EncodedValue::Int(x) => {
                let _ = write!(out, "{x}");
            }
            EncodedValue::Long(x) => {
                let _ = write!(out, "{x}L");
            }
            // A constant has no way to write other NaN bits than Java's own: those go
            // in a note.
            EncodedValue::Float(x) => {
                float_lit(out, *x as f64, true);
                if x.is_nan() && x.to_bits() != f32::NAN.to_bits() {
                    let _ = write!(out, " {}", Note::NanBits(&x.to_bits()));
                }
            }
            EncodedValue::Double(x) => {
                float_lit(out, *x, false);
                if x.is_nan() && x.to_bits() != f64::NAN.to_bits() {
                    let _ = write!(out, " {}", Note::NanBits(&x.to_bits()));
                }
            }
            EncodedValue::String(i) => self.string_lit(out, *i),
            EncodedValue::Type(i) => {
                let _ = write!(out, "{}.class", self.ty(*i));
            }
            EncodedValue::Field(i) => self.field_ref(out, *i),
            // Java syntax for enum constants: `Type.NAME`.
            EncodedValue::Enum(i) => match self.dex.field(*i) {
                Ok(f) => {
                    let name = self.dex.string(f.name).unwrap_or_default();
                    let name =
                        self.members
                            .field(self.raw_ty(f.class), &name, self.raw_ty(f.type_));
                    let _ = write!(
                        out,
                        "{}.{}",
                        self.ty(f.class),
                        crate::rename::code_ident(name)
                    );
                }
                Err(_) => {
                    let _ = write!(out, "field@{i}");
                }
            },
            EncodedValue::Method(i) => self.method_ref(out, *i),
            EncodedValue::MethodType(i) => self.proto_sig(out, *i),
            EncodedValue::MethodHandle(i) => self.method_handle(out, *i),
            EncodedValue::Array(items) => {
                out.push('{');
                for (k, it) in items.iter().enumerate() {
                    if out.len() > self.limit {
                        let _ = write!(out, " {}", Note::Elided);
                        break;
                    }
                    if k > 0 {
                        out.push_str(", ");
                    }
                    self.value(out, it);
                }
                out.push('}');
            }
            EncodedValue::Annotation { type_, elements } => {
                self.annotation_body(out, *type_, elements)
            }
            EncodedValue::Null => out.push_str("null"),
            EncodedValue::Boolean(b) => {
                let _ = write!(out, "{b}");
            }
        }
    }
}

/// `s` as the text of a one-line comment: control characters escaped, backslashes
/// doubled (javac reads `\u002a` as `*` even in a comment) and `*/` broken, so text from
/// the input cannot end the comment or the line.
pub(crate) fn comment_text(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains(|c: char| c.is_control() || c == '\\') && !s.contains("*/") {
        return std::borrow::Cow::Borrowed(s);
    }
    let mut t = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        if c == '\\' {
            t.push_str("\\\\");
        } else if c.is_control() {
            let _ = write!(t, "\\\\u{:04x}", c as u32);
        } else {
            t.push(c);
        }
    }
    std::borrow::Cow::Owned(t.replace("*/", "*\\/"))
}

/// Code text as the text of a comment. Its literals are escaped already (each backslash
/// doubled), so they are kept as they are. What could still end the comment or the line
/// is written so that javac (which reads unicode escapes even in comments, counting the
/// backslashes they make) cannot: a backslash ending an odd run before `u` or a control
/// character is written as `\u005c`, which starts no escape; a control character is
/// escaped (as `\u005c\u005cuXXXX` after such a backslash); `*/` is broken as `*\/`.
/// Text is not escaped as a whole, so texts that literals never hold (a lone backslash
/// before `/` or a control character) may read the same as others; the comment is
/// still safe.
pub(crate) fn comment_escaped(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains(|c: char| c.is_control() || c == '\\') && !s.contains("*/") {
        return std::borrow::Cow::Borrowed(s);
    }
    let mut t = String::with_capacity(s.len() + 8);
    let mut run = 0usize;
    for (at, c) in s.char_indices() {
        let odd = run % 2 == 1;
        if odd && c == 'u' && harmless_escape(&s[at..]) {
            // A unicode escape of a char that neither ends the comment nor is a control
            // char: kept as written, as the code shows it.
            t.push(c);
            run = 0;
            continue;
        }
        if odd && (c == 'u' || c.is_control()) {
            // `\u` here would start a unicode escape (as would the backslash before an
            // escaped control character): it is written as `\u005c`, which starts none.
            t.pop();
            t.push_str("\\u005c");
        }
        if c.is_control() {
            if odd {
                let _ = write!(t, "\\u005cu{:04x}", c as u32);
            } else {
                let _ = write!(t, "\\\\u{:04x}", c as u32);
            }
        } else {
            t.push(c);
        }
        if c == '\\' {
            run += 1;
        } else {
            run = 0;
        }
    }
    std::borrow::Cow::Owned(t.replace("*/", "*\\/"))
}

/// True if `s` (from the `u` after an escaping backslash) is a unicode escape whose char is
/// harmless in a comment: no `*`, `/`, backslash, control char or surrogate.
fn harmless_escape(s: &str) -> bool {
    let hex = s.trim_start_matches('u');
    let Some(digits) = hex.get(..4) else {
        return false;
    };
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    u32::from_str_radix(digits, 16)
        .ok()
        .and_then(char::from_u32)
        .is_some_and(|c| !c.is_control() && !matches!(c, '*' | '/' | '\\'))
}

fn escape_char(out: &mut String, c: u16) {
    let mut s = String::new();
    escape_java_string(&mut s, &[c]);
    let inner = &s[1..s.len() - 1];
    out.push('\'');
    out.push_str(if inner == "'" {
        "\\'"
    } else if inner == "\\\"" {
        "\""
    } else {
        inner
    });
    out.push('\'');
}

fn float_lit(out: &mut String, v: f64, is_float: bool) {
    let suffix = if is_float { "f" } else { "d" };
    if v.is_nan() {
        let _ = write!(out, "{}.NaN", if is_float { "Float" } else { "Double" });
    } else if v.is_infinite() {
        let sign = if v > 0.0 { "POSITIVE" } else { "NEGATIVE" };
        let _ = write!(
            out,
            "{}.{sign}_INFINITY",
            if is_float { "Float" } else { "Double" }
        );
    } else if is_float {
        let _ = write!(out, "{:?}{suffix}", v as f32);
    } else {
        let _ = write!(out, "{v:?}{suffix}");
    }
}

fn modifiers(out: &mut String, acc: u32, is_method: bool, is_field: bool) {
    let table: &[(u32, &str)] = &[
        (F::PUBLIC, "public "),
        (F::PRIVATE, "private "),
        (F::PROTECTED, "protected "),
        (F::STATIC, "static "),
        (F::FINAL, "final "),
    ];
    for (f, s) in table {
        if acc & f != 0 {
            out.push_str(s);
        }
    }
    if is_method {
        if acc & (F::SYNCHRONIZED | F::DECLARED_SYNCHRONIZED) != 0 {
            out.push_str("synchronized ");
        }
        if acc & F::NATIVE != 0 {
            out.push_str("native ");
        }
        if acc & F::ABSTRACT != 0 {
            out.push_str("abstract ");
        }
        if acc & F::STRICT != 0 {
            out.push_str("strictfp ");
        }
    }
    if is_field {
        if acc & F::VOLATILE != 0 {
            out.push_str("volatile ");
        }
        if acc & F::TRANSIENT != 0 {
            out.push_str("transient ");
        }
    }
}

/// Flags without a Java modifier keyword, emitted as a comment.
fn extra_flags(acc: u32, is_method: bool) -> Vec<&'static str> {
    let mut v = Vec::new();
    if acc & F::SYNTHETIC != 0 {
        v.push("synthetic");
    }
    if is_method {
        if acc & F::BRIDGE != 0 {
            v.push("bridge");
        }
        if acc & F::VARARGS != 0 {
            v.push("varargs");
        }
    }
    v
}

/// Splits `a.b.C` into package and simple name.
pub fn split_class_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) => (&name[..i], &name[i + 1..]),
        None => ("", name),
    }
}

/// System annotations that carry declaration metadata.
#[derive(Default)]
struct SystemInfo {
    signature: Option<String>,
    throws: Vec<String>,
    /// `throws` types as raw names, for signature checks.
    throws_raw: Vec<String>,
    /// `accessFlags` of `dalvik.annotation.InnerClass`.
    inner_flags: Option<u32>,
    /// The class has `dalvik.annotation.EnclosingMethod` (local or anonymous class).
    enclosing_method: bool,
    /// Element defaults of an annotation type (`dalvik.annotation.AnnotationDefault`).
    defaults: Vec<(u32, EncodedValue)>,
}

const SIGNATURE: &str = "dalvik.annotation.Signature";
const THROWS: &str = "dalvik.annotation.Throws";
const INNER_CLASS: &str = "dalvik.annotation.InnerClass";
const ENCLOSING_CLASS: &str = "dalvik.annotation.EnclosingClass";
const ENCLOSING_METHOD: &str = "dalvik.annotation.EnclosingMethod";
const OVERRIDE: &str = "java.lang.Override";
const MEMBER_CLASSES: &str = "dalvik.annotation.MemberClasses";
const ANNOTATION_DEFAULT: &str = "dalvik.annotation.AnnotationDefault";
const ANNOTATION: &str = "java.lang.annotation.Annotation";

impl Ctx<'_> {
    /// Type of an annotation value, where its encoding tells it (picks among annotation
    /// methods that differ in return type only).
    fn value_type(&self, v: &EncodedValue) -> crate::members::ValueType<'_> {
        use crate::members::ValueType as T;
        use std::borrow::Cow;
        let exact = |s: &'static str| T::Exact(Cow::Borrowed(s));
        match v {
            EncodedValue::Byte(_) => exact("byte"),
            EncodedValue::Short(_) => exact("short"),
            EncodedValue::Char(_) => exact("char"),
            EncodedValue::Int(_) => exact("int"),
            EncodedValue::Long(_) => exact("long"),
            EncodedValue::Float(_) => exact("float"),
            EncodedValue::Double(_) => exact("double"),
            EncodedValue::Boolean(_) => exact("boolean"),
            EncodedValue::String(_) => exact("java.lang.String"),
            EncodedValue::Type(_) => exact("java.lang.Class"),
            EncodedValue::Enum(i) => match self.dex.field(*i) {
                Ok(f) => T::Exact(Cow::Borrowed(self.raw_ty(f.type_))),
                Err(_) => T::Unknown,
            },
            EncodedValue::Annotation { type_, .. } => T::Exact(Cow::Borrowed(self.raw_ty(*type_))),
            EncodedValue::Array(items) => match items.first().map(|x| self.value_type(x)) {
                Some(T::Exact(t)) => T::Exact(Cow::Owned(format!("{t}[]"))),
                _ => T::Array,
            },
            EncodedValue::Null => T::Null,
            _ => T::Unknown,
        }
    }

    fn annotation(&self, out: &mut String, a: &Annotation) {
        self.annotation_body(out, a.type_, &a.elements);
    }

    /// `@Type`, `@Type(value)` for a single `value` element, else `@Type(a = 1, b = 2)`.
    fn annotation_body(&self, out: &mut String, type_: u32, elements: &[(u32, EncodedValue)]) {
        let _ = write!(out, "@{}", self.ty(type_));
        if elements.is_empty() {
            return;
        }
        out.push('(');
        // `@Ann(x)` only if the element is still named `value`.
        let work = |n: usize| self.lookups.spend(n as u64);
        let single_value = elements.len() == 1
            && self.dex.string(elements[0].0).is_ok_and(|n| {
                n == "value"
                    && self.members.annotation_element(
                        self.raw_ty(type_),
                        "value",
                        || self.value_type(&elements[0].1),
                        &work,
                    ) == Some("value")
            });
        for (k, (name, v)) in elements.iter().enumerate() {
            if out.len() > self.limit {
                let _ = write!(out, " {}", Note::Elided);
                break;
            }
            if k > 0 {
                out.push_str(", ");
            }
            if !single_value {
                let n = self.dex.string(*name).unwrap_or_default();
                // Past the lookup work, the dex's name, noted.
                match self.members.annotation_element(
                    self.raw_ty(type_),
                    &n,
                    || self.value_type(v),
                    &work,
                ) {
                    Some(a) => {
                        let _ = write!(out, "{} = ", crate::rename::code_ident(a));
                    }
                    None => {
                        let _ = write!(
                            out,
                            "{} {} = ",
                            crate::rename::code_ident(&n),
                            Note::NotLookedUp
                        );
                    }
                }
            }
            self.value(out, v);
        }
        out.push(')');
    }

    /// Writes one annotation per line; returns signature/throws from system annotations.
    /// System annotations named in `hide` are not written (their content is shown structurally).
    /// Whether Java takes annotation `a` on a declaration of a kind among `site`
    /// (`ElementType` names, `TYPE_USE` where its type takes one: see [`type_use`]): its
    /// type declares no `@Target`, or one naming such a kind.
    fn applies(&self, a: &Annotation, site: &[&str]) -> bool {
        self.annotation_targets
            .get(self.raw_ty(a.type_))
            .is_none_or(|ts| ts.iter().any(|t| site.contains(&&**t)))
    }

    /// Writes annotations `anns` of a declaration of a kind among `site` (`ElementType`
    /// names): one Java does not take there (see [`Ctx::applies`]) as a comment.
    fn annotations(
        &self,
        out: &mut String,
        anns: &[Annotation],
        indent: &str,
        hide: &[&str],
        site: &[&str],
    ) -> SystemInfo {
        let mut info = SystemInfo::default();
        for a in anns {
            // The caller fails the class once past its limit.
            if out.len() > self.limit {
                break;
            }
            let ty = self.ty(a.type_);
            if a.visibility == VISIBILITY_SYSTEM && ty == INNER_CLASS {
                for (name, v) in &a.elements {
                    if let (Ok("accessFlags"), EncodedValue::Int(f)) =
                        (self.dex.string(*name).as_deref(), v)
                    {
                        info.inner_flags = Some(*f as u32);
                    }
                }
            }
            if a.visibility == VISIBILITY_SYSTEM && ty == ENCLOSING_METHOD {
                info.enclosing_method = true;
            }
            // A dex-level @Override duplicates the one derived from the hierarchy.
            if ty == OVERRIDE && hide.contains(&OVERRIDE) {
                continue;
            }
            if a.visibility == VISIBILITY_SYSTEM
                && ty == ANNOTATION_DEFAULT
                && let Some((_, EncodedValue::Annotation { elements, .. })) = a.elements.first()
            {
                info.defaults = elements.clone();
                continue;
            }
            if a.visibility == VISIBILITY_SYSTEM && hide.contains(&ty) {
                continue;
            }
            if a.visibility == VISIBILITY_SYSTEM && ty == SIGNATURE {
                let mut sig = String::new();
                if let Some((_, EncodedValue::Array(parts))) = a.elements.first() {
                    for p in parts {
                        if let EncodedValue::String(i) = p {
                            sig.push_str(&self.dex.string(*i).unwrap_or_default());
                        }
                        if sig.len() > self.method_limit {
                            break;
                        }
                    }
                }
                info.signature = Some(sig);
            } else if a.visibility == VISIBILITY_SYSTEM && ty == THROWS {
                if let Some((_, EncodedValue::Array(parts))) = a.elements.first() {
                    let mut len = 0usize;
                    for p in parts {
                        if let EncodedValue::Type(i) = p {
                            len += self.ty(*i).len() + 2;
                            if len > self.limit.min(self.method_limit) {
                                break;
                            }
                            info.throws.push(self.ty(*i).to_string());
                            info.throws_raw.push(self.raw_ty(*i).to_string());
                        }
                    }
                }
            } else if a.visibility == VISIBILITY_SYSTEM || !self.applies(a, site) {
                out.push_str(indent);
                let _ = write!(out, "{}", Note::Start);
                let mut text = String::new();
                self.annotation(&mut text, a);
                out.push_str(&comment_escaped(&text));
                let _ = writeln!(out, "{}", Note::End);
            } else {
                out.push_str(indent);
                self.annotation(out, a);
                out.push('\n');
            }
        }
        info
    }
}

/// Emits one class. Method bodies that fail to decode are reported in `stats` and
/// replaced by a marker comment; declaration-level read errors abort the class.
///
/// `nested` classes get no package line; `inner` holds already written inner classes,
/// placed after the fields.
/// Comment for a body not written in full: left out at its limit, or not decoded.
fn body_failure(out: &mut String, e: &crate::dex::reader::ReadError, stats: &mut Stats) {
    let _ = match e.kind {
        crate::DexErrorKind::BodyTooLarge => writeln!(out, "        {}", Note::BodyBeyondLimit),
        crate::DexErrorKind::SwitchTargetsTooMany => {
            writeln!(out, "        {}", Note::SwitchTargetsTooMany)
        }
        kind => writeln!(out, "        {}", Note::DecodeFailedAt(&kind, &e.offset)),
    };
    stats.method_decode_errors += 1;
}

/// Length of nested class text `cls` once copied into its outer class, indented.
pub(crate) fn nested_len(cls: &str) -> usize {
    1 + cls
        .lines()
        .map(|l| if l.is_empty() { 1 } else { l.len() + 5 })
        .sum::<usize>()
}

pub fn write_class(
    ctx: &Ctx,
    def: &ClassDef,
    nested: bool,
    inner: &[Inner],
    out: &mut String,
    stats: &mut Stats,
) -> Result<()> {
    let dex = ctx.dex;
    let start = out.len();
    let name = ctx.ty(def.class);
    let (pkg, simple) = split_class_name(name);
    if !pkg.is_empty() && !nested {
        let _ = writeln!(out, "package {pkg};\n");
    }
    let orig = ctx.raw_ty(def.class);
    if ctx.names.renamed.contains(orig) {
        let _ = writeln!(out, "{}", Note::RenamedFrom(&comment_text(orig)));
    }
    let source = if def.source_file != NO_INDEX {
        Some(dex.string(def.source_file)?)
    } else {
        None
    };
    let (outer_dex, outer_source) = match ctx.outer_origin {
        Some((d, s)) => (Some(d), s),
        None => (None, None),
    };
    if outer_dex != Some(dex.name()) {
        let _ = writeln!(out, "{}", Note::LoadedFrom(&comment_text(dex.name())));
    }
    if let Some(sf) = source
        .as_deref()
        .filter(|s| !s.is_empty() && Some(*s) != outer_source)
    {
        let sf = ctx
            .mapping
            .and_then(|m| m.source_files.get(ctx.raw_ty(def.class)))
            .map(String::as_str)
            .unwrap_or(sf);
        let _ = writeln!(out, "{}", Note::SourceFile(&comment_text(sf)));
    }
    let annotations = dex.annotations_directory(def.annotations_off)?;
    let mut hide = vec![MEMBER_CLASSES];
    if nested {
        hide.extend([INNER_CLASS, ENCLOSING_CLASS]);
    }
    let site: &[&str] = if def.access_flags & F::ANNOTATION != 0 {
        &["TYPE", "ANNOTATION_TYPE", "TYPE_USE"]
    } else {
        &["TYPE", "TYPE_USE"]
    };
    let sys = ctx.annotations(out, &annotations.class, "", &hide, site);
    // Nested classes take modifiers (static, private, protected) from InnerClass.
    let acc = match (nested, sys.inner_flags) {
        (true, Some(f)) => {
            f | (def.access_flags & (F::INTERFACE | F::ANNOTATION | F::ENUM | F::SYNTHETIC))
        }
        _ => def.access_flags,
    };
    let extra = extra_flags(acc, false);
    if !extra.is_empty() {
        let _ = writeln!(out, "{}", Note::ClassFlags(&extra.join(" ")));
    }
    let kind = if acc & F::ANNOTATION != 0 {
        "@interface"
    } else if acc & F::INTERFACE != 0 {
        "interface"
    } else if acc & F::ENUM != 0 {
        "enum"
    } else {
        "class"
    };
    let interfaces = dex.type_list(def.interfaces_off)?;
    // Generic declaration, used only when it agrees with the descriptor types.
    let mut scope: ScopeVec = ctx.outer_scope.to_vec();
    let fits = |cs: &sig::ClassSig| {
        let mut sc = scope.clone();
        push_type_params(&mut sc, &cs.params);
        let r = scope_refs(&sc);
        let sup_ok = def.superclass == NO_INDEX
            || checked(ctx, &cs.superclass, ctx.raw_ty(def.superclass), &r).is_some();
        let ifs_ok = interface_order(ctx, cs, &interfaces, &r).is_some();
        sup_ok && ifs_ok && type_params_in_scope(&cs.params, &r)
    };
    let written_sig = sys
        .signature
        .as_deref()
        .and_then(|s| sig::parse_class(s).ok())
        .map(|cs| unhide_class(ctx, cs))
        .filter(|cs| fits(cs));
    // The superclass with the type arguments it needs, when that fits as well.
    let class_sig = written_sig.map(|cs| {
        // Computed from the written signatures: with the variables hidden there erased.
        let given = ctx.generic_supers.get(orig).map(|t| sig::ClassSig {
            superclass: unhide(ctx, t, &cs.params, false),
            ..cs.clone()
        });
        given.filter(|g| fits(g)).unwrap_or(cs)
    });
    // Signature interface for each descriptor interface (shrinkers may reorder the list).
    let iface_sig: Vec<usize> = class_sig
        .as_ref()
        .and_then(|cs| {
            let mut sc = ctx.outer_scope.to_vec();
            push_type_params(&mut sc, &cs.params);
            interface_order(ctx, cs, &interfaces, &scope_refs(&sc))
        })
        .unwrap_or_default();
    match (&class_sig, &sys.signature) {
        (Some(cs), _) => push_type_params(&mut scope, &cs.params),
        (None, Some(s)) => {
            let _ = writeln!(out, "{}", Note::Signature(&comment_text(s)));
        }
        (None, None) => {}
    }
    let data = dex.class_data(def.class_data_off)?;
    // Supertypes written with type arguments, by raw name.
    let with_args = |t: &sig::Type| matches!(t, sig::Type::Class { parts, .. } if parts.iter().any(|(_, a)| !a.is_empty()));
    let mut generic_supers: Vec<&str> = match &class_sig {
        Some(cs) => {
            let mut v = Vec::new();
            if def.superclass != NO_INDEX && with_args(&cs.superclass) {
                v.push(ctx.raw_ty(def.superclass));
            }
            for (k, &i) in interfaces.iter().enumerate() {
                if iface_sig
                    .get(k)
                    .and_then(|&j| cs.interfaces.get(j))
                    .is_some_and(with_args)
                {
                    v.push(ctx.raw_ty(i));
                }
            }
            v
        }
        None => Vec::new(),
    };
    // A bridge the output keeps overrides with the erased parameter types, which in Java
    // clash with the method a supertype written with type arguments has (same erasure,
    // neither overriding the other): such a supertype is written raw, where the bridge
    // overrides its method as it does in the bytecode.
    let mut raw_supers: Vec<&str> = Vec::new();
    if ctx.simple {
        let bridges: Vec<&EncodedMethod> = data
            .virtual_methods
            .iter()
            .filter(|m| {
                m.access_flags & (F::BRIDGE | F::SYNTHETIC) == F::BRIDGE | F::SYNTHETIC
                    && m.access_flags & (F::STATIC | F::PRIVATE) == 0
                    && !calls_super(ctx, m)
            })
            .collect();
        // Supertypes sharing a supertype are written raw together (Java inherits a type
        // with one set of type arguments only: `extends Lambda implements Function1`).
        // None of a group is written raw where a method declared with a generic signature
        // overrides through one (its own types would clash with the erased ones), or one
        // is written without type arguments (what it inherits keeps its arguments).
        if !bridges.is_empty() && !generic_supers.is_empty() {
            let ancestors = |c: &str| {
                let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
                let mut todo = vec![c.to_string()];
                while let Some(x) = todo.pop() {
                    if seen.len() > 4096 || x == "java.lang.Object" || !seen.insert(x.clone()) {
                        continue;
                    }
                    todo.extend(
                        ctx.hierarchy
                            .parents(&x)
                            .into_iter()
                            .flatten()
                            .map(|p| p.to_string()),
                    );
                }
                seen
            };
            let supers: Vec<&str> = (def.superclass != NO_INDEX)
                .then(|| ctx.raw_ty(def.superclass))
                .into_iter()
                .chain(interfaces.iter().map(|&i| ctx.raw_ty(i)))
                .collect();
            let anc: Vec<std::collections::HashSet<String>> =
                supers.iter().map(|c| ancestors(c)).collect();
            let group = |g: &str| -> Vec<&str> {
                let mut members: Vec<usize> =
                    supers.iter().position(|&c| c == g).into_iter().collect();
                let mut k = 0;
                while let Some(&i) = members.get(k) {
                    k += 1;
                    for (j, a) in anc.iter().enumerate() {
                        if !members.contains(&j)
                            && anc.get(i).is_some_and(|b| a.iter().any(|x| b.contains(x)))
                        {
                            members.push(j);
                        }
                    }
                }
                members
                    .iter()
                    .filter_map(|&i| supers.get(i).copied())
                    .collect()
            };
            let signed_overrides: Vec<&EncodedMethod> = data
                .virtual_methods
                .iter()
                .filter(|m| {
                    m.access_flags & F::BRIDGE == 0
                        && joined_signature(dex, ctx.orig_types, annotations.method(m.method))
                            .is_some()
                })
                .collect();
            let all = generic_supers.clone();
            // The supertypes some method with a signature overrides through: each method's
            // overrides found once, when first asked.
            let signed = std::cell::OnceCell::new();
            let signed_through = |g: &str| {
                all.contains(&g)
                    && signed
                        .get_or_init(|| {
                            signed_overrides
                                .iter()
                                .flat_map(|m| bridged_supers(ctx, orig, m, &all))
                                .collect::<std::collections::HashSet<&str>>()
                        })
                        .contains(g)
            };
            // The bridges kept with `gens` written with type arguments.
            let kept = |gens: &[&str]| -> Vec<&EncodedMethod> {
                bridges
                    .iter()
                    .copied()
                    .filter(|&m| {
                        let generic = |callee: u32| {
                            data.virtual_methods.iter().any(|v| v.method == callee)
                                && written_generic(ctx, &annotations, &scope, callee)
                                && bridges_generic(ctx, orig, m, gens)
                        };
                        plain_bridge(ctx, m, orig, &generic).is_none()
                    })
                    .collect()
            };
            let mut gens = generic_supers.clone();
            // Writing one raw keeps more bridges: until no more turn raw.
            for _ in 0..8 {
                let before = raw_supers.len();
                for m in kept(&gens) {
                    for g in bridged_supers(ctx, orig, m, &gens) {
                        let grp = group(g);
                        if raw_supers.contains(&g)
                            || grp.iter().any(|&x| !all.contains(&x) || signed_through(x))
                        {
                            continue;
                        }
                        for x in grp {
                            if all.contains(&x) && !raw_supers.contains(&x) {
                                raw_supers.push(x);
                            }
                        }
                    }
                }
                gens.retain(|g| !raw_supers.contains(g));
                if raw_supers.len() == before {
                    break;
                }
            }
            // A bridge left clashing with a supertype written with type arguments: the
            // class does not compile either way, so as declared.
            if kept(&gens)
                .iter()
                .any(|m| !bridged_supers(ctx, orig, m, &gens).is_empty())
            {
                raw_supers.clear();
            } else {
                generic_supers = gens;
            }
        }
    }
    let mut acc = acc;
    // Classes moved out of the default package are used from named packages.
    if !nested && !orig.contains('.') && acc & F::PUBLIC == 0 {
        let _ = writeln!(out, "{}", Note::AccessModifiedFrom("package-private"));
        acc |= F::PUBLIC;
    }
    // A member class whose constructors take no outer instance is static.
    if nested
        && sys.inner_flags.is_some()
        && !sys.enclosing_method
        && acc & (F::STATIC | F::INTERFACE | F::ENUM | F::ANNOTATION) == 0
        && let Some(outer) = ctx.names.outer.get(orig)
    {
        let takes_outer = data.direct_methods.iter().any(|m| {
            dex.method(m.method)
                .and_then(|mid| {
                    if dex.string(mid.name)? != "<init>" {
                        return Ok(false);
                    }
                    let params = dex.type_list(dex.proto(mid.proto)?.parameters_off)?;
                    Ok(params.first().is_some_and(|t| ctx.raw_ty(*t) == &**outer))
                })
                .unwrap_or(true)
        });
        if !takes_outer {
            let _ = writeln!(
                out,
                "{}",
                Note::AccessModifiedFrom("non-static (no outer instance)")
            );
            acc |= F::STATIC;
        }
    }
    // A class written nested by its name alone (no InnerClass) is a class of its own,
    // taking no outer instance: static where Java would need one otherwise (see
    // `bare_static`); elsewhere as the class declares itself.
    if nested
        && sys.inner_flags.is_none()
        && acc & (F::STATIC | F::INTERFACE | F::ENUM | F::ANNOTATION) == 0
        && ctx.bare_static.contains(orig)
    {
        let _ = writeln!(out, "{}", Note::AccessModifiedFrom("top-level"));
        acc |= F::STATIC;
    }
    let class_acc = if acc & F::INTERFACE != 0 {
        acc & !F::ABSTRACT
    } else if ctx.simple && ctx.outer_this.contains_key(orig) {
        // An inner class with its outer instance implicit (see `outer`).
        acc & !F::STATIC
    } else if ctx.simple && acc & F::ENUM != 0 {
        // Java has no `final` or `abstract` for an enum class.
        acc & !(F::FINAL | F::ABSTRACT)
    } else {
        acc
    };
    modifiers(
        out,
        class_acc & (F::PUBLIC | F::PRIVATE | F::PROTECTED | F::STATIC | F::FINAL),
        false,
        false,
    );
    if class_acc & F::ABSTRACT != 0 && acc & F::INTERFACE == 0 {
        out.push_str("abstract ");
    }
    let _ = write!(out, "{kind} {simple}");
    if let Some(cs) = &class_sig {
        out.push_str(&ctx.render_params(&cs.params));
    }
    let is_interface = acc & F::INTERFACE != 0;
    // Enums extend java.lang.Enum implicitly and may not say so.
    let implicit_super = acc & F::ENUM != 0 && ctx.raw_ty(def.superclass) == "java.lang.Enum";
    if def.superclass != NO_INDEX
        && !is_interface
        && !implicit_super
        && ctx.raw_ty(def.superclass) != "java.lang.Object"
    {
        let sup = match &class_sig {
            Some(cs) if !raw_supers.contains(&ctx.raw_ty(def.superclass)) => {
                ctx.render(&cs.superclass)
            }
            _ => ctx.ty(def.superclass).to_string(),
        };
        let _ = write!(out, " extends {sup}");
    }
    // Annotation types extend java.lang.annotation.Annotation implicitly.
    let shown: Vec<usize> = (0..interfaces.len())
        .filter(|&i| !(acc & F::ANNOTATION != 0 && ctx.raw_ty(interfaces[i]) == ANNOTATION))
        .collect();
    if !shown.is_empty() {
        out.push_str(if acc & F::INTERFACE != 0 {
            " extends "
        } else {
            " implements "
        });
        for (k, &i) in shown.iter().enumerate() {
            if k > 0 {
                out.push_str(", ");
            }
            match &class_sig {
                Some(cs) if !raw_supers.contains(&ctx.raw_ty(interfaces[i])) => {
                    out.push_str(&ctx.render(&cs.interfaces[iface_sig[i]]))
                }
                _ => out.push_str(ctx.ty(interfaces[i])),
            }
        }
    }
    out.push_str(" {\n");
    let header_end = out.len();
    let outer_this = if ctx.simple {
        ctx.outer_this.get(orig)
    } else {
        None
    };
    // An enum's constants first, as Java lists them.
    let enum_plan = if ctx.simple {
        enums::plan(ctx, def, &data, inner)
    } else {
        None
    };
    if let Some(p) = &enum_plan {
        stats.enums += 1;
        for (k, (field, args)) in p.constants.iter().enumerate() {
            let fid = dex.field(*field)?;
            let orig = dex.string(fid.name)?;
            // As the output names the field (the name it is made with, see `enums`).
            let name = ctx
                .members
                .field(ctx.raw_ty(def.class), &orig, ctx.raw_ty(fid.type_));
            ctx.annotations(
                out,
                annotations.field(*field),
                "    ",
                &[],
                &["FIELD", "TYPE_USE"],
            );
            let _ = write!(out, "    {name}");
            if !args.is_empty() {
                let _ = write!(out, "({})", args.join(", "));
            }
            // A constant with a body of its own.
            if let Some(body) = p
                .bodies
                .get(field)
                .and_then(|&j| inner.get(j))
                .and_then(|c| c.body.as_deref())
            {
                out.push_str(" {\n");
                for line in body.lines() {
                    if !line.is_empty() {
                        out.push_str("    ");
                        out.push_str(line);
                    }
                    out.push('\n');
                }
                out.push_str("    }");
            }
            out.push_str(if k + 1 == p.constants.len() {
                ";\n"
            } else {
                ",\n"
            });
            if out.len() > ctx.limit {
                return Err(crate::Error::OutputLimit);
            }
        }
    }

    let static_values = if def.static_values_off != 0 {
        let mut c = Cursor::new(dex.data(), def.static_values_off as usize);
        read_array_body(&mut c).map_err(|e| dex.error(e))?
    } else {
        Vec::new()
    };

    // Static fields `<clinit>` may assign; None when it cannot be read.
    let clinit_puts = if ctx.simple {
        static_puts(ctx, &data.direct_methods, ctx.raw_ty(def.class))
    } else {
        None
    };
    for (i, f) in data
        .static_fields
        .iter()
        .chain(&data.instance_fields)
        .enumerate()
    {
        if enum_plan
            .as_ref()
            .is_some_and(|p| p.fields.contains(&f.field))
        {
            continue;
        }
        let fid = dex.field(f.field)?;
        let orig_name = dex.string(fid.name)?;
        // The outer instance's field: Java's own.
        if outer_this.is_some_and(|o| {
            f.access_flags & F::STATIC == 0
                && *o.field == *orig_name
                && ctx.raw_ty(fid.type_) == &*o.outer
        }) {
            continue;
        }
        let fname = ctx
            .members
            .field(ctx.raw_ty(def.class), &orig_name, ctx.raw_ty(fid.type_));
        if fname != orig_name {
            let _ = writeln!(out, "    {}", Note::RenamedFrom(&comment_text(&orig_name)));
        }
        let site = type_use(ctx, &["FIELD"], ctx.raw_ty(fid.type_));
        let fsys = ctx.annotations(out, annotations.field(f.field), "    ", &[], &site);
        let raw_fty = ctx.raw_ty(fid.type_);
        let fty = match fsys.signature.as_deref() {
            None => None,
            Some(s) => {
                let g = sig::parse_field(s)
                    .ok()
                    .map(|t| unhide(ctx, &t, &[], true))
                    .and_then(|t| checked(ctx, &t, raw_fty, &scope_refs(&scope)));
                if g.is_none() {
                    let _ = writeln!(out, "    {}", Note::Signature(&comment_text(s)));
                }
                g
            }
        };
        out.push_str("    ");
        let extra = extra_flags(f.access_flags, false);
        if !extra.is_empty() {
            let _ = write!(out, "{} ", Note::Flags(&extra.join(" ")));
        }
        modifiers(out, f.access_flags, false, true);
        let _ = write!(
            out,
            "{} {}",
            fty.as_deref().unwrap_or(ctx.ty(fid.type_)),
            fname
        );
        let assigned = clinit_puts
            .as_ref()
            .is_some_and(|p| p.contains(&(fid.name, fid.type_)));
        if i < data.static_fields.len()
            && let Some(v) = static_values.get(i)
            // A final static `<clinit>` assigns may have no initializer too: one of the
            // default value (listed only for a later value) is what it holds anyway.
            && !(f.access_flags & F::FINAL != 0 && assigned && is_default(v))
        {
            out.push_str(" = ");
            ctx.value(out, v);
        } else if i < data.static_fields.len()
            && f.access_flags & F::FINAL != 0
            && clinit_puts
                .as_ref()
                .is_some_and(|p| !p.contains(&(fid.name, fid.type_)))
        {
            // A final static the class never assigns holds its default value, which
            // Java wants written.
            let _ = write!(out, " = {}", default_value(raw_fty));
        }
        out.push_str(";\n");
        stats.fields += 1;
        if out.len() > ctx.limit {
            return Err(crate::Error::OutputLimit);
        }
    }

    // As counted by `nested_len`.
    for (j, cls) in inner.iter().enumerate() {
        // Written as a constant's body.
        if enum_plan
            .as_ref()
            .is_some_and(|p| p.bodies.values().any(|&b| b == j))
        {
            continue;
        }
        out.push('\n');
        for line in cls.text.lines() {
            if !line.is_empty() {
                out.push_str("    ");
                out.push_str(line);
            }
            out.push('\n');
        }
        if out.len() > ctx.limit {
            return Err(crate::Error::OutputLimit);
        }
    }

    // Element defaults go to element methods `name()` (abstract, not static), one each; see
    // `assign_defaults` for several of one name. Methods and values are grouped by name
    // once, so the work is linear in their number.
    let mut defaults: std::collections::HashMap<u32, &EncodedValue> = Default::default();
    if !sys.defaults.is_empty() {
        type Cands<'a> = Vec<(&'a str, u32)>;
        let mut methods: std::collections::HashMap<std::borrow::Cow<str>, Cands> =
            Default::default();
        for m in &data.virtual_methods {
            if m.access_flags & (F::ABSTRACT | F::STATIC) != F::ABSTRACT {
                continue;
            }
            let Ok(mid) = ctx.dex.method(m.method) else {
                continue;
            };
            let Ok(proto) = ctx.dex.proto(mid.proto) else {
                continue;
            };
            if !ctx
                .dex
                .type_list(proto.parameters_off)
                .is_ok_and(|l| l.is_empty())
            {
                continue;
            }
            let Ok(name) = ctx.dex.string(mid.name) else {
                continue;
            };
            let ret = ctx.raw_ty(proto.return_type);
            methods.entry(name).or_default().push((ret, m.method));
        }
        let mut order: std::collections::HashMap<std::borrow::Cow<str>, usize> = Default::default();
        let mut groups: Vec<(std::borrow::Cow<str>, Vec<&EncodedValue>)> = Vec::new();
        for (n, v) in &sys.defaults {
            let Ok(n) = ctx.dex.string(*n) else { continue };
            match order.get(&n) {
                Some(&g) => groups[g].1.push(v),
                None => {
                    order.insert(n.clone(), groups.len());
                    groups.push((n, vec![v]));
                }
            }
        }
        let vt = |v: &EncodedValue| ctx.value_type(v);
        for (n, values) in &groups {
            let cands = methods.remove(n).unwrap_or_default();
            let placed = assign_defaults(
                cands,
                values.len(),
                |i, r| ctx.value_type(values[i]).accepts(r),
                |i, r| converts(values[i], r, &vt),
                |i| targets(values[i], &vt),
            );
            for (v, m) in values.iter().zip(placed) {
                if let Some(m) = m {
                    defaults.insert(m, v);
                }
            }
        }
    }
    let helpers = std::cell::RefCell::new(Vec::new());
    let mut ctor_arities = std::collections::HashMap::new();
    for m in &data.direct_methods {
        let arity = (|| {
            let mid = dex.method(m.method).ok()?;
            if &*dex.string(mid.name).ok()? != "<init>" {
                return None;
            }
            let proto = dex.proto(mid.proto).ok()?;
            Some(dex.type_list(proto.parameters_off).ok()?.len())
        })();
        if let Some(a) = arity {
            *ctor_arities.entry(a).or_insert(0usize) += 1;
        }
    }
    let (var_slots, var_fields) = if ctx.simple {
        // The class's own type variables bounded by `Object` alone: a cast to one chooses
        // the methods a cast to `Object` would.
        let plain: Vec<&str> = class_sig
            .as_ref()
            .map(|cs| {
                cs.params
                    .iter()
                    .filter(|p| {
                        p.bounds
                            .iter()
                            .all(|b| b.raw_class().as_deref() == Some("java.lang.Object"))
                    })
                    .map(|p| p.name.as_str())
                    .collect()
            })
            .unwrap_or_default();
        var_uses(
            ctx,
            &data,
            &annotations,
            &scope,
            &plain,
            ctx.raw_ty(def.class),
        )
    } else {
        Default::default()
    };
    // Static fields by their names as written (members left implicit name only these).
    let static_names: std::collections::HashSet<String> = data
        .static_fields
        .iter()
        .map(|f| simple::own_field_name(ctx, f.field))
        .collect();
    // Names that may name an instance method of the class (its own, or any when its
    // superclass is not `Object` or it implements an interface, which may give it a
    // default one): calls of its static methods by them stay qualified in instance
    // methods, where Java could take an instance one instead.
    let plain_super = (def.superclass == crate::dex::NO_INDEX
        || ctx.raw_ty(def.superclass) == "java.lang.Object")
        && interfaces.is_empty();
    let instance_names: Option<std::collections::HashSet<String>> = plain_super.then(|| {
        data.direct_methods
            .iter()
            .chain(&data.virtual_methods)
            .filter(|m| m.access_flags & F::STATIC == 0)
            .map(|m| simple::own_method_name(ctx, m.method))
            .collect()
    });
    // Fields whose reads a test may skip, and those it may not (volatile).
    let plain_fields = simple::PlainFields {
        own: data
            .instance_fields
            .iter()
            .map(|f| simple::own_field_name(ctx, f.field))
            .collect(),
        volatile: data
            .static_fields
            .iter()
            .chain(&data.instance_fields)
            .filter(|f| f.access_flags & F::VOLATILE != 0)
            .map(|f| simple::own_field_name(ctx, f.field))
            .collect(),
    };
    // The bridges left out (simple mode), each by the method it calls: that one overrides
    // what they override (the reference merges them, the bridge's overrides kept).
    let mut bridged: std::collections::HashMap<u32, Vec<&EncodedMethod>> =
        std::collections::HashMap::new();
    if ctx.simple {
        for m in data.direct_methods.iter().chain(&data.virtual_methods) {
            if enum_plan
                .as_ref()
                .is_some_and(|p| p.methods.contains(&m.method))
            {
                continue;
            }
            let generic = |callee: u32| {
                data.virtual_methods.iter().any(|v| v.method == callee)
                    && written_generic(ctx, &annotations, &scope, callee)
                    && bridges_generic(ctx, ctx.raw_ty(def.class), m, &generic_supers)
            };
            if let Some(called) = plain_bridge(ctx, m, ctx.raw_ty(def.class), &generic) {
                bridged.entry(called).or_default().push(m);
            }
        }
        // A bridge calling another left out: its overrides go on to the method that one
        // calls (a few steps at most).
        for _ in 0..8 {
            let chained: Vec<u32> = bridged
                .keys()
                .copied()
                .filter(|k| bridged.values().flatten().any(|b| b.method == *k))
                .collect();
            if chained.is_empty() {
                break;
            }
            for k in chained {
                let Some(those) = bridged.remove(&k) else {
                    continue;
                };
                let next = bridged
                    .iter()
                    .find(|(_, v)| v.iter().any(|b| b.method == k))
                    .map(|(&t, _)| t);
                match next {
                    Some(t) => bridged.entry(t).or_default().extend(those),
                    None => {
                        bridged.insert(k, those);
                    }
                }
            }
        }
    }
    let class = ClassInfo {
        bridged: &bridged,
        raw: ctx.raw_ty(def.class),
        super_raw: (def.superclass != crate::dex::NO_INDEX).then(|| ctx.raw_ty(def.superclass)),
        simple,
        defaults: &defaults,
        is_interface: acc & F::INTERFACE != 0,
        is_annotation: acc & F::ANNOTATION != 0,
        scope: &scope,
        enum_plan: enum_plan.as_ref(),
        outer_this,
        helpers: &helpers,
        ctor_arities: &ctor_arities,
        var_slots: &var_slots,
        var_fields: &var_fields,
        static_names: &static_names,
        instance_names: instance_names.as_ref(),
        plain_fields: &plain_fields,
    };
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        if enum_plan
            .as_ref()
            .is_some_and(|p| p.methods.contains(&m.method))
        {
            continue;
        }
        if bridged.values().flatten().any(|b| b.method == m.method) {
            stats.bridges += 1;
            continue;
        }
        if ctx.constant_body
            && dex
                .method(m.method)
                .ok()
                .and_then(|x| dex.string(x.name).ok())
                .is_some_and(|n| n == "<init>")
        {
            continue;
        }
        out.push('\n');
        write_method(ctx, m, &class, &annotations, out, stats)?;
        if out.len() > ctx.limit {
            return Err(crate::Error::OutputLimit);
        }
    }
    if ctx.constant_body {
        // Members only: the declaration and the closing brace are the constant's.
        if let Some(members) = out.get(header_end..).map(str::to_string) {
            out.truncate(start);
            out.push_str(members.trim_start_matches('\n'));
        }
        return Ok(());
    }
    // An interface's static block (which Java does not allow there) in a nested class.
    if ctx.simple
        && acc & F::INTERFACE != 0
        && let Some(m) = out
            .get(header_end..)
            .and_then(|m| simple::interface_init(m, ctx.ty(def.class)))
    {
        out.truncate(header_end);
        out.push_str(&m);
    }
    for m in helpers.borrow().iter() {
        out.push('\n');
        out.push_str(m);
    }
    out.push_str("}\n");
    stats.classes += 1;
    Ok(())
}

/// True if Java takes `v` as the default of a method returning `ret` (JLS 9.6.2, 5.2): of
/// its own type, widened, an integer constant narrowed to byte, short or char that keeps
/// its value, or as the one element of an array; an array value element by element.
/// (Byte, short and int values are written as int literals, chars as char literals.)
fn converts<'v>(
    v: &EncodedValue,
    ret: &str,
    value_type: &dyn Fn(&EncodedValue) -> crate::members::ValueType<'v>,
) -> bool {
    let int = match *v {
        EncodedValue::Byte(x) => Some(i64::from(x)),
        EncodedValue::Short(x) => Some(i64::from(x)),
        EncodedValue::Char(x) => Some(i64::from(x)),
        EncodedValue::Int(x) => Some(i64::from(x)),
        _ => None,
    };
    let direct = match (v, int) {
        (_, Some(n)) => match ret {
            "byte" => i8::try_from(n).is_ok(),
            "short" => i16::try_from(n).is_ok(),
            "char" => u16::try_from(n).is_ok(),
            "int" | "long" | "float" | "double" => true,
            _ => false,
        },
        (EncodedValue::Long(_), _) => matches!(ret, "long" | "float" | "double"),
        (EncodedValue::Float(_), _) => matches!(ret, "float" | "double"),
        (EncodedValue::Array(items), _) => {
            return ret
                .strip_suffix("[]")
                .is_some_and(|e| items.iter().all(|x| converts(x, e, value_type)));
        }
        _ => value_type(v).accepts(ret),
    };
    direct
        || ret
            .strip_suffix("[]")
            .is_some_and(|e| !e.ends_with("[]") && converts(v, e, value_type))
}

/// The return types a value may go to: a superset of those `converts` takes it for, but
/// for untyped non-empty arrays (`{null}`, `{{}}`), which `converts` may take for some
/// array types and Java for none, so they go nowhere. Large inputs then need not test
/// every value against every method.
enum Targets {
    Types(Vec<String>),
    /// Array types: every one (`all`: an empty array), or none (an untyped non-empty
    /// array, which Java takes nowhere).
    Arrays {
        all: bool,
    },
    /// Any reference type (`null`).
    References,
}

fn targets<'v>(
    v: &EncodedValue,
    value_type: &dyn Fn(&EncodedValue) -> crate::members::ValueType<'v>,
) -> Targets {
    const NUMERIC: [&str; 7] = ["byte", "short", "char", "int", "long", "float", "double"];
    let base: Vec<String> = match v {
        EncodedValue::Byte(_)
        | EncodedValue::Short(_)
        | EncodedValue::Char(_)
        | EncodedValue::Int(_)
        | EncodedValue::Long(_)
        | EncodedValue::Float(_)
        | EncodedValue::Double(_) => NUMERIC.iter().map(|t| t.to_string()).collect(),
        EncodedValue::Array(items) => {
            return match items.first().map(|x| targets(x, value_type)) {
                // An element of no known type (an enum whose field cannot be read, say)
                // types the array no better than `{null}` (review 25 N52).
                Some(Targets::Types(ts)) if !ts.is_empty() => {
                    Targets::Types(ts.into_iter().map(|t| t + "[]").collect())
                }
                _ => Targets::Arrays {
                    all: items.is_empty(),
                },
            };
        }
        EncodedValue::Null => return Targets::References,
        _ => match value_type(v) {
            crate::members::ValueType::Exact(t) => vec![t.into_owned()],
            _ => Vec::new(),
        },
    };
    let arrays: Vec<String> = base.iter().map(|t| format!("{t}[]")).collect();
    Targets::Types(base.into_iter().chain(arrays).collect())
}

/// Edges of one kind between the defaults of one name and the methods.
type Edge<'e> = &'e dyn Fn(usize, &str) -> bool;

/// Up to this many value-method pairs, the defaults of one name are matched by testing
/// every pair (but for untyped non-empty arrays, which get none); above it, through the
/// return types each value may go to (`targets`).
const MATCH_LIMIT: usize = 4096;

/// Work allowed for the defaults of one name (pairs tested, moves tried); past it, values
/// only take free methods. Keeps hostile inputs linear.
const MATCH_BUDGET: usize = 1 << 22;

/// Longest chain of moves tried to place one value. Below `MATCH_LIMIT` no chain is
/// longer (it visits distinct methods and values, at most 64 of the fewer).
const MATCH_DEPTH: usize = 64;

/// The methods `(return type, id)` the `n` defaults of one element name (in dex order) go
/// to, one each. As many values as may be go to methods returning their type (`exact`),
/// then as many more as may be to methods Java takes them for (`converts`): a maximum
/// matching, so as many defaults as may be compile. A value placed on a method of its type
/// may move to another method it fits when that makes room (review 21 K1: `5` leaves
/// `int` for `byte` so that `300` takes `int`); moves prefer free methods, so values keep
/// their types where they can, though the number on their own types is not maximized.
/// The rest go to methods left over. Earlier values and methods earlier by return type
/// are tried first. Values the encoding cannot tell apart (several int literals, say) are
/// paired in that order, which need not be the original pairing; each still compiles.
/// Arrays whose first element has no known type (null, a non-array value of unknown
/// type, or an untyped array, `{}` included), which Java takes nowhere, get no method of
/// their own.
/// Above `MATCH_LIMIT` pairs, the edges come from `targets`, and the matching stops
/// looking for moves past `MATCH_BUDGET` steps or `MATCH_DEPTH` moves: then values only
/// take free methods.
fn assign_defaults(
    mut cands: Vec<(&str, u32)>,
    n: usize,
    exact: impl Fn(usize, &str) -> bool,
    converts: impl Fn(usize, &str) -> bool,
    targets: impl Fn(usize) -> Targets,
) -> Vec<Option<u32>> {
    cands.sort();
    let m = cands.len();
    let small = n.saturating_mul(m) <= MATCH_LIMIT;
    let kinds: Vec<Targets> = (0..n).map(&targets).collect();
    let mut by_ret: std::collections::HashMap<&str, Vec<usize>> = Default::default();
    let (mut arrays, mut refs) = (Vec::new(), Vec::new());
    if !small {
        for (k, (r, _)) in cands.iter().enumerate() {
            by_ret.entry(r).or_default().push(k);
            if r.ends_with("[]") {
                arrays.push(k);
            }
            // What `null` fits (`ValueType::Null`): no primitive and no `void`.
            if crate::members::ValueType::Null.accepts(r) {
                refs.push(k);
            }
        }
    }
    let mut mt = Matcher {
        adj: Vec::new(),
        owner: vec![None; m],
        out: vec![None; n],
        cursor: [0, 0],
        own_at: vec![0; n],
        seen: vec![0; m],
        stamp: 0,
        budget: MATCH_BUDGET,
    };
    for edge in [&exact as Edge, &converts] {
        let mut budget = mt.budget;
        let mut adj = Vec::with_capacity(n);
        for (i, kind) in kinds.iter().enumerate() {
            let mut test = |ks: &mut dyn Iterator<Item = usize>| -> Vec<usize> {
                let mut v = Vec::new();
                for k in ks {
                    if budget == 0 {
                        break;
                    }
                    budget -= 1;
                    if edge(i, cands[k].0) {
                        v.push(k);
                    }
                }
                v
            };
            adj.push(match kind {
                // Arrays whose first element has no known type (null, a non-array value of
                // unknown type, or an untyped array, `{}` included): Java takes them
                // nowhere, so they go to methods left over rather than take one a value
                // that compiles could have (review 24 N48).
                Targets::Arrays { all: false } => Adj::Own(Vec::new()),
                // Below the limit every pair is tested.
                _ if small => Adj::Own(test(&mut (0..m))),
                Targets::Types(ts) => {
                    let mut v: Vec<usize> = ts
                        .iter()
                        .filter(|t| edge(i, t))
                        .filter_map(|t| by_ret.get(t.as_str()))
                        .flatten()
                        .copied()
                        .collect();
                    v.sort_unstable();
                    v.dedup();
                    Adj::Own(v)
                }
                // Empty arrays and nulls fit every array or reference type, under `exact`
                // (`ValueType::Array`, `ValueType::Null`) and `converts` alike: one list
                // serves them all.
                Targets::Arrays { all: true } => Adj::Shared(&arrays, 0),
                Targets::References => Adj::Shared(&refs, 1),
            });
        }
        mt.budget = budget;
        mt.adj = adj;
        mt.own_at.fill(0);
        for i in 0..n {
            if mt.out[i].is_none() {
                mt.place(i);
            }
        }
    }
    let Matcher {
        mut owner, mut out, ..
    } = mt;
    let mut next = 0;
    for slot in out.iter_mut().filter(|o| o.is_none()) {
        while next < owner.len() && owner[next].is_some() {
            next += 1;
        }
        if next == owner.len() {
            break;
        }
        owner[next] = Some(usize::MAX);
        *slot = Some(next);
    }
    out.into_iter().map(|k| k.map(|k| cands[k].1)).collect()
}

/// Methods one value may go to: its own list, or one shared by many values with a cursor
/// (`Matcher::cursor`) past the methods already taken.
enum Adj<'a> {
    Own(Vec<usize>),
    Shared(&'a [usize], usize),
}

impl Adj<'_> {
    fn list(&self) -> &[usize] {
        match self {
            Adj::Own(v) => v,
            Adj::Shared(l, _) => l,
        }
    }
}

/// A matching of values to methods. A method once taken stays taken (moves only change
/// which value holds it), so cursors over lists of methods only advance.
struct Matcher<'a> {
    adj: Vec<Adj<'a>>,
    owner: Vec<Option<usize>>,
    out: Vec<Option<usize>>,
    cursor: [usize; 2],
    /// Per value, how far its own list is known to be taken.
    own_at: Vec<usize>,
    /// Methods visited in the current search, by `stamp`.
    seen: Vec<u32>,
    stamp: u32,
    budget: usize,
}

impl Matcher<'_> {
    fn take(&mut self, i: usize, k: usize) {
        self.owner[k] = Some(i);
        self.out[i] = Some(k);
    }

    /// The first free method value `i` may go to.
    fn first_free(&mut self, i: usize) -> Option<usize> {
        match &self.adj[i] {
            Adj::Own(list) => {
                let at = &mut self.own_at[i];
                while *at < list.len() && self.owner[list[*at]].is_some() {
                    *at += 1;
                }
                list.get(*at).copied()
            }
            Adj::Shared(list, c) => {
                let at = &mut self.cursor[*c];
                while *at < list.len() && self.owner[list[*at]].is_some() {
                    *at += 1;
                }
                list.get(*at).copied()
            }
        }
    }

    /// Places value `i`: on a free method, else by moving others (an augmenting path).
    fn place(&mut self, i: usize) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.seen.fill(0);
            self.stamp = 1;
        }
        self.augment(i, 0);
    }

    fn augment(&mut self, i: usize, depth: usize) -> bool {
        // A free method ends the path without moving anyone.
        if let Some(k) = self.first_free(i) {
            self.take(i, k);
            return true;
        }
        if depth >= MATCH_DEPTH {
            return false;
        }
        for idx in 0..self.adj[i].list().len() {
            if self.budget == 0 {
                return false;
            }
            self.budget -= 1;
            let k = self.adj[i].list()[idx];
            if self.seen[k] == self.stamp {
                continue;
            }
            self.seen[k] = self.stamp;
            if let Some(j) = self.owner[k]
                && self.augment(j, depth + 1)
            {
                self.take(i, k);
                return true;
            }
        }
        false
    }
}

fn is_wide(ty: &str) -> bool {
    ty == "long" || ty == "double"
}

/// What a method declaration needs from its class.
struct ClassInfo<'a> {
    raw: &'a str,
    super_raw: Option<&'a str>,
    simple: &'a str,
    /// Element defaults of an annotation type, by method.
    defaults: &'a std::collections::HashMap<u32, &'a EncodedValue>,
    is_interface: bool,
    /// Only annotation types may declare element defaults.
    is_annotation: bool,
    /// Type variables in scope in the class body.
    scope: &'a ScopeVec,
    /// How an enum's constants are written, in simple mode.
    enum_plan: Option<&'a enums::EnumPlan>,
    /// The outer instance left implicit, in simple mode.
    outer_this: Option<&'a outer::OuterThis>,
    /// Methods the class's bodies need written with it (simple mode).
    helpers: &'a std::cell::RefCell<Vec<String>>,
    /// How many constructors take each number of parameters.
    ctor_arities: &'a std::collections::HashMap<usize, usize>,
    /// The class's methods by name and number of parameters, with the parameters of a
    /// class type variable erased to `Object` (simple mode).
    var_slots: &'a simple::VarSlots,
    /// The class's instance fields of a class type variable erased to `Object`, by name.
    var_fields: &'a std::collections::HashMap<String, Option<String>>,
    /// The class's static fields, by their names as written.
    static_names: &'a std::collections::HashSet<String>,
    /// Names of the class's instance methods; `None` when its superclass may add some.
    instance_names: Option<&'a std::collections::HashSet<String>>,
    /// Fields whose reads a test may skip (see [`simple::PlainFields`]).
    plain_fields: &'a simple::PlainFields,
    /// The bridges left out (simple mode), by the method each calls.
    bridged: &'a std::collections::HashMap<u32, Vec<&'a EncodedMethod>>,
}

/// The fields of class `raw` (name and type index) `<clinit>` among `methods` stores
/// to with `sput*` (empty without one); None when its code cannot be read. A reference
/// naming a subclass, or a class whose superclasses are not known, may mean a field of
/// `raw`: it counts.
fn static_puts(
    ctx: &Ctx,
    methods: &[EncodedMethod],
    raw: &str,
) -> Option<std::collections::HashSet<(u32, u32)>> {
    let mut puts = std::collections::HashSet::new();
    for m in methods {
        let mid = ctx.dex.method(m.method).ok()?;
        if ctx.dex.string(mid.name).ok()? != "<clinit>" || m.code_off == 0 {
            continue;
        }
        for item in ctx.dex.code_item(m.code_off).ok()?.insns.iter() {
            match item {
                Ok(crate::dex::insn::Item::Insn(i)) if (0x67..=0x6d).contains(&i.opcode) => {
                    let field = ctx.dex.field(i.index).ok()?;
                    if may_extend(ctx, ctx.raw_ty(field.class), raw) {
                        puts.insert((field.name, field.type_));
                    }
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }
    Some(puts)
}

/// Whether class `sub` is `sup` or has it among its supertypes (a static field of an
/// interface may be named through an implementing class), or has supertypes not known.
fn may_extend(ctx: &Ctx, sub: &str, sup: &str) -> bool {
    ctx.hierarchy.may_extend(sub, sup)
}

/// Whether `v` is the default value of its type (`-0.0` is not).
fn is_default(v: &EncodedValue) -> bool {
    match v {
        EncodedValue::Byte(x) => *x == 0,
        EncodedValue::Short(x) => *x == 0,
        EncodedValue::Char(x) => *x == 0,
        EncodedValue::Int(x) => *x == 0,
        EncodedValue::Long(x) => *x == 0,
        EncodedValue::Float(x) => x.to_bits() == 0,
        EncodedValue::Double(x) => x.to_bits() == 0,
        EncodedValue::Boolean(x) => !*x,
        EncodedValue::Null => true,
        _ => false,
    }
}

/// Java text of the default value of raw type `ty`.
fn default_value(ty: &str) -> &'static str {
    match ty {
        "boolean" => "false",
        "long" => "0L",
        "float" => "0.0f",
        "double" => "0.0d",
        "byte" | "short" | "char" | "int" => "0",
        _ => "null",
    }
}

/// The method `m` calls when it is a bridge a compiler writes again from what the output
/// declares:
/// synthetic, flagged a bridge, its code only the call of a method of the same name in
/// class `raw` (with moves, casts, the result and a return around it), taking the same
/// parameter types (only the return type differs) or as many when `generic` accepts the
/// method called: the method is the class's own, written with the types its generic
/// signature gives (if any), and the bridge overrides only methods of supertypes the
/// class is declared with type arguments for (see `bridges_generic`). The bridge then
/// stands for the supertype's generic method, which the declaration makes a compiler
/// bridge again. Otherwise a bridge taking other parameter types stands for
/// a generic signature the output does not have: it stays.
fn plain_bridge(
    ctx: &Ctx,
    m: &EncodedMethod,
    raw: &str,
    generic: &dyn Fn(u32) -> bool,
) -> Option<u32> {
    // An instance method, not private (a bridge overrides), calling another method.
    if m.access_flags & (F::BRIDGE | F::SYNTHETIC) != F::BRIDGE | F::SYNTHETIC
        || m.access_flags & (F::STATIC | F::PRIVATE) != 0
        || m.code_off == 0
    {
        return None;
    }
    let (Ok(own), Ok(code)) = (ctx.dex.method(m.method), ctx.dex.code_item(m.code_off)) else {
        return None;
    };
    let mut calls = 0;
    let mut called = 0;
    for item in code.insns.iter() {
        let insn = match item {
            Ok(crate::dex::insn::Item::Insn(i)) => i,
            Ok(crate::dex::insn::Item::Payload(..)) => continue,
            Err(_) => return None,
        };
        match insn.opcode {
            0x01..=0x0c | 0x0e..=0x11 | 0x1f => {}
            // invoke-virtual or -interface (the method it stands for is overridable).
            0x6e | 0x72 | 0x74 | 0x78 => {
                let Ok(callee) = ctx.dex.method(insn.index) else {
                    return None;
                };
                if insn.index == m.method
                    || callee.name != own.name
                    || ctx.raw_ty(callee.class) != raw
                {
                    return None;
                }
                let params = |proto: u32| {
                    ctx.dex
                        .proto(proto)
                        .and_then(|p| ctx.dex.type_list(p.parameters_off))
                        .ok()
                };
                match (params(own.proto), params(callee.proto)) {
                    (Some(a), Some(b)) if a == b || (a.len() == b.len() && generic(insn.index)) => {
                    }
                    _ => return None,
                }
                calls += 1;
                called = insn.index;
            }
            _ => return None,
        }
    }
    (calls == 1).then_some(called)
}

fn write_method(
    ctx: &Ctx,
    m: &EncodedMethod,
    class: &ClassInfo,
    annotations: &AnnotationsDirectory,
    out: &mut String,
    stats: &mut Stats,
) -> Result<()> {
    let (class_simple, defaults, scope) = (class.simple, class.defaults, class.scope);
    let dex = ctx.dex;
    let mid = dex.method(m.method)?;
    let proto = dex.proto(mid.proto)?;
    let params = dex.type_list(proto.parameters_off)?;
    let name = dex.string(mid.name)?;
    let mut acc = m.access_flags;
    let is_static = acc & F::STATIC != 0;
    stats.methods += 1;

    let code = if m.code_off != 0 {
        Some(dex.code_item(m.code_off)?)
    } else {
        None
    };
    // Parameter registers: the last `ins` registers; `this` first for instance methods.
    let mut reg = code
        .as_ref()
        .map(|c| c.registers.saturating_sub(c.ins) as u32)
        .unwrap_or(0);
    let named_by_reg = code.is_some();
    if !is_static {
        reg += 1;
    }
    // Debug info: a broken item only loses the extra names and comments.
    let mut debug = code
        .as_ref()
        .filter(|c| ctx.debug_info && c.debug_info_off != 0)
        .and_then(|c| dex.debug_info(c.debug_info_off).ok());
    // Lines of an obfuscated build back to the original source lines.
    if let (Some(d), Some(map)) = (&mut debug, ctx.mapping)
        && let Some(desc) = crate::members::method_descriptor(dex, ctx.orig_types, m.method)
        && let Some(ranges) =
            map.lines
                .get(&(ctx.raw_ty(mid.class).to_string(), name.to_string(), desc))
    {
        for (_, e) in &mut d.events {
            if let crate::dex::debug::Event::Line(n) = e {
                *n = crate::mapping::map_line(ranges, *n);
            }
        }
    }
    let param_names: Vec<Option<String>> = {
        let mut seen: Vec<String> = Vec::new();
        // A parameter without a name in the header may be named by a local that starts
        // at address 0 in its register (d8 does this for generic parameters).
        let mut param_reg = reg;
        let regs: Vec<u32> = params
            .iter()
            .map(|t| {
                let r = param_reg;
                param_reg += if is_wide(ctx.ty(*t)) { 2 } else { 1 };
                r
            })
            .collect();
        (0..params.len())
            .map(|i| {
                let d = debug.as_ref()?;
                let idx = d.params.get(i).copied().flatten().or_else(|| {
                    d.events
                        .iter()
                        .take_while(|(a, _)| *a == 0)
                        .find_map(|(_, e)| match e {
                            crate::dex::debug::Event::StartLocal { reg, name, .. }
                                if *reg == regs[i] =>
                            {
                                *name
                            }
                            _ => None,
                        })
                })?;
                let n = dex.string(idx).ok()?.into_owned();
                // Valid, unique, and not shadowing `this`.
                // Register-like names (`v3`, `p1`) would be confused with registers.
                let register_like = n.len() > 1
                    && n.starts_with(['v', 'p'])
                    && n[1..].bytes().all(|b| b.is_ascii_digit());
                if !crate::rename::is_valid_identifier(&n)
                    || seen.contains(&n)
                    || n == "this"
                    || register_like
                {
                    return None;
                }
                seen.push(n.clone());
                Some(n)
            })
            .collect()
    };

    let mut hide: &[&str] = &[];
    if let Some((key, ret)) = crate::hierarchy::method_key(dex, ctx.orig_types, m.method) {
        let mut ov = ctx
            .hierarchy
            .overridden_in(ctx.raw_ty(mid.class), &key, &ret, acc);
        // And what the bridges left out for it override.
        for b in class.bridged.get(&m.method).into_iter().flatten() {
            if let Some((key, ret)) = crate::hierarchy::method_key(dex, ctx.orig_types, b.method) {
                ov.merge(ctx.hierarchy.overridden_in(
                    ctx.raw_ty(mid.class),
                    &key,
                    &ret,
                    b.access_flags,
                ));
            }
        }
        if !ov.is_empty() {
            let owners: Vec<_> = ov.owners.iter().map(|o| ctx.names.display(o)).collect();
            let _ = writeln!(
                out,
                "    @Override {}",
                Note::LineText(&comment_text(&owners.join(", ")))
            );
            stats.overrides += 1;
            hide = &[OVERRIDE];
            // An override may not narrow access.
            use crate::hierarchy::access_rank;
            if access_rank(ov.access) > access_rank(acc) {
                let was = match acc & (F::PUBLIC | F::PROTECTED | F::PRIVATE) {
                    F::PROTECTED => "protected",
                    F::PRIVATE => "private",
                    _ => "package-private",
                };
                let _ = writeln!(out, "    {}", Note::AccessModifiedFrom(was));
                acc = (acc & !(F::PUBLIC | F::PROTECTED | F::PRIVATE)) | ov.access;
            }
        }
    }
    let desc = crate::members::method_descriptor(dex, ctx.orig_types, m.method).unwrap_or_default();
    let mname = ctx.members.method(ctx.raw_ty(mid.class), &name, &desc);
    if mname != name {
        let _ = writeln!(out, "    {}", Note::RenamedFrom(&comment_text(&name)));
    }
    let site = if name == "<init>" {
        vec!["CONSTRUCTOR", "TYPE_USE"]
    } else {
        type_use(ctx, &["METHOD"], ctx.raw_ty(proto.return_type))
    };
    let sys = ctx.annotations(out, annotations.method(m.method), "    ", hide, &site);
    let param_anns = annotations.parameters(m.method);

    // Generic signature: every part is checked against the descriptor; unchecked parts
    // keep their descriptor type and the raw signature is left as a comment.
    let mut type_params = String::new();
    let mut gen_ret: Option<String> = None;
    // The generic return type is a type variable (or an array of one).
    let mut ret_var = false;
    let mut gen_params: Vec<Option<String>> = vec![None; params.len()];
    let mut gen_throws: Option<Vec<String>> = None;
    // The method's own type variables; None when its signature cannot be read.
    let mut own_vars: Option<Vec<String>> = Some(Vec::new());
    if let Some(s) = sys.signature.as_deref() {
        let mut complete = false;
        own_vars = None;
        if let Ok(ms) = sig::parse_method(s).map(|ms| unhide_method(ctx, ms, name == "<init>")) {
            own_vars = Some(ms.params.iter().map(|p| p.name.clone()).collect());
            let mut mscope = scope.clone();
            push_type_params(&mut mscope, &ms.params);
            let r = scope_refs(&mscope);
            if type_params_in_scope(&ms.params, &r) {
                if !ms.params.is_empty() {
                    type_params = ctx.render_params(&ms.params);
                    type_params.push(' ');
                }
                gen_ret = checked(ctx, &ms.ret, ctx.raw_ty(proto.return_type), &r);
                let mut base = &ms.ret;
                while let sig::Type::Array(e) = base {
                    base = e;
                }
                ret_var = matches!(base, sig::Type::Var(_));
                // Leading synthetic parameters (outer instance, enum name and ordinal) have
                // no generic counterpart: align from the end for constructors.
                let n = params.len();
                let skip = if ms.args.len() == n {
                    Some(0)
                } else if name == "<init>" && ms.args.len() < n {
                    Some(n - ms.args.len())
                } else {
                    None
                };
                if let Some(skip) = skip {
                    let own = ctx.raw_ty(mid.class);
                    for (k, t) in ms.args.iter().enumerate() {
                        // A constructor's parameter of a type bounded by its own class
                        // (`C<? super Self>`), as a compiler writes for one handed on to a
                        // superclass taking `C<Object>`: the descriptor's type, which both
                        // the call and the callers can pass. The shape stands for that
                        // mismatch, which the class alone does not show. Only for the
                        // one constructor of its number of parameters: a raw type could
                        // make a call match two.
                        let alone = class.ctor_arities.get(&n) == Some(&1);
                        gen_params[skip + k] = if name == "<init>" && alone && wildcard_of(t, own) {
                            None
                        } else {
                            checked(ctx, t, ctx.raw_ty(params[skip + k]), &r)
                        };
                    }
                }
                if !ms.throws.is_empty() && ms.throws.len() == sys.throws_raw.len() {
                    gen_throws = ms
                        .throws
                        .iter()
                        .zip(&sys.throws_raw)
                        .map(|(t, raw)| checked(ctx, t, raw, &r))
                        .collect();
                }
                complete = skip == Some(0)
                    && (gen_ret.is_some() || name == "<init>" || name == "<clinit>")
                    && gen_params.iter().all(Option::is_some)
                    && (ms.throws.is_empty() || gen_throws.is_some());
            }
        }
        if !complete {
            let _ = writeln!(out, "    {}", Note::Signature(&comment_text(s)));
        }
    }
    // Where the method's header starts (restructure mode names its parameters).
    let header_at = out.len();
    out.push_str("    ");
    let extra = extra_flags(acc, true);
    if !extra.is_empty() {
        let _ = write!(out, "{} ", Note::Flags(&extra.join(" ")));
    }
    if name == "<clinit>" {
        out.push_str("static");
    } else {
        // An enum constructor may be private at most (a shrinker may have opened it).
        let shown = if class
            .enum_plan
            .is_some_and(|p| p.ctors.contains_key(&m.method))
        {
            acc & !(F::PUBLIC | F::PROTECTED)
        } else {
            acc
        };
        // An interface's method cannot be `synchronized` in Java: its code's own lock
        // instructions (kept) are what lock it.
        let shown = if class.is_interface {
            shown & !(F::SYNCHRONIZED | F::DECLARED_SYNCHRONIZED)
        } else {
            shown
        };
        modifiers(out, shown, true, false);
        // Instance interface methods with code are default methods.
        if class.is_interface
            && code_present(m)
            && acc & (F::STATIC | F::PRIVATE | F::ABSTRACT) == 0
            && name != "<init>"
        {
            out.push_str("default ");
        }
        out.push_str(&type_params);
        if name == "<init>" {
            out.push_str(class_simple);
        } else {
            let ret = gen_ret.as_deref().unwrap_or(ctx.ty(proto.return_type));
            let _ = write!(out, "{ret} {mname}");
        }
        out.push('(');
        // An enum constructor's name and ordinal are Java's own.
        let hidden = if class
            .enum_plan
            .is_some_and(|p| p.ctors.contains_key(&m.method))
        {
            2
        } else if class.outer_this.is_some() && name == "<init>" {
            // An inner class's outer instance is Java's own.
            1
        } else {
            0
        };
        for (i, t) in params.iter().enumerate() {
            if out.len() > ctx.limit {
                return Err(crate::Error::OutputLimit);
            }
            if i < hidden {
                reg += if is_wide(ctx.ty(*t)) { 2 } else { 1 };
                continue;
            }
            if i > hidden {
                out.push_str(", ");
            }
            let ty = ctx.ty(*t);
            let shown = gen_params[i].as_deref().unwrap_or(ty);
            for a in param_anns.get(i).map(|v| v.as_slice()).unwrap_or(&[]) {
                if out.len() > ctx.limit {
                    return Err(crate::Error::OutputLimit);
                }
                if a.visibility == VISIBILITY_SYSTEM {
                } else if ctx.applies(a, &type_use(ctx, &["PARAMETER"], ctx.raw_ty(*t))) {
                    ctx.annotation(out, a);
                    out.push(' ');
                } else {
                    let mut text = String::new();
                    ctx.annotation(&mut text, a);
                    let _ = write!(
                        out,
                        "{}{}{} ",
                        Note::Start,
                        comment_escaped(&text),
                        Note::End
                    );
                }
            }
            if let Some(n) = &param_names[i] {
                if named_by_reg {
                    let _ = write!(out, "{shown} {n} {}", Note::Register(&reg));
                } else {
                    let _ = write!(out, "{shown} {n}");
                }
            } else if named_by_reg {
                let _ = write!(out, "{shown} v{reg}");
            } else {
                let _ = write!(out, "{shown} p{i}");
            }
            reg += if is_wide(ty) { 2 } else { 1 };
        }
        out.push(')');
        // Only throwable types may appear in a throws clause; others, and
        // types whose hierarchy is unknown, stay visible in a comment.
        let shown = gen_throws.as_ref().unwrap_or(&sys.throws);
        let (mut ok, mut bad) = (Vec::new(), Vec::new());
        for (t, raw) in shown.iter().zip(&sys.throws_raw) {
            if ctx.hierarchy.is_throwable(raw) == Some(false) || raw.ends_with(']') {
                bad.push(t.as_str());
            } else {
                ok.push(t.as_str());
            }
        }
        if !ok.is_empty() {
            let _ = write!(out, " throws {}", ok.join(", "));
        }
        if !bad.is_empty() {
            let _ = write!(
                out,
                " {}",
                Note::ThrowsNotThrowable(&comment_text(&bad.join(", ")))
            );
        }
    }

    let Some(code) = code else {
        if let Some(v) = defaults.get(&m.method) {
            if class.is_annotation {
                out.push_str(" default ");
                ctx.value(out, v);
            } else {
                // Not an annotation type: Java has no default here; shown, not declared.
                // Rendered in place, so the class limit counts it, then escaped.
                let _ = write!(out, " {}", Note::DefaultStart);
                let start = out.len();
                ctx.value(out, v);
                let text = out.split_off(start);
                out.push_str(&comment_escaped(&text));
                let _ = write!(out, "{}", Note::End);
            }
        }
        out.push_str(";\n");
        return Ok(());
    };
    stats.methods_with_code += 1;
    // A synchronized method's lock on `this` (its class, for a static one), taken by its
    // instructions for the whole call: Java's for the method, left out.
    let owner = if is_static {
        lock::Owner::Class(mid.class)
    } else {
        lock::Owner::This(u32::from(code.registers.saturating_sub(code.ins)))
    };
    let unlocked = (ctx.simple
        && !class.is_interface
        && acc & (F::SYNCHRONIZED | F::DECLARED_SYNCHRONIZED) != 0)
        .then(|| lock::without_own_lock(&code, owner))
        .flatten();
    let code = match &unlocked {
        Some(u) => u.code(&code),
        None => code,
    };
    out.push_str(" {\n");
    let this = code.registers.saturating_sub(code.ins);
    let note = Note::Registers {
        registers: &code.registers,
        ins: &code.ins,
        outs: &code.outs,
        this: (!is_static).then_some(&this as &dyn std::fmt::Display),
    };
    let _ = writeln!(out, "        {note}");

    let mut body = String::new();
    let mut count = 0u64;
    let mut failed = None;
    let events = debug.as_ref().map(|d| d.events.as_slice()).unwrap_or(&[]);
    // A body stopped by the class's limit, not its own, fails the class (which may be
    // written again within a larger limit) instead of being cut short.
    let class_bound = ctx.limit.saturating_sub(out.len()) < ctx.method_limit;
    let cut_by_class = |f: &Option<crate::dex::reader::ReadError>| {
        class_bound && f.is_some_and(|e| e.kind == crate::DexErrorKind::BodyTooLarge)
    };
    if ctx.simple {
        let this_reg = (!is_static).then(|| code.registers.saturating_sub(code.ins) as u32);
        // Parameter registers by the names the declaration gives them.
        let mut names: Vec<(u32, String)> = Vec::new();
        let mut r = code.registers.saturating_sub(code.ins) as u32;
        if let Some(t) = this_reg {
            names.push((t, "this".to_string()));
            r += 1;
        }
        for (i, t) in params.iter().enumerate() {
            let n = match (param_names.get(i), class.outer_this) {
                // An inner class's outer instance, its constructor's first parameter.
                (_, Some(o)) if i == 0 && name == "<init>" => {
                    format!("{}.this", ctx.names.display(&o.outer))
                }
                (Some(Some(n)), _) => n.clone(),
                _ => format!("v{r}"),
            };
            names.push((r, n));
            r += if is_wide(ctx.ty(*t)) { 2 } else { 1 };
        }
        // Instructions an enum's constants and constructors leave out.
        let edit = class.enum_plan.and_then(|p| {
            if let Some(&(at, delegates)) = p.ctors.get(&m.method) {
                Some(if delegates {
                    simple::Edit {
                        drop_two: Some(at),
                        ..Default::default()
                    }
                } else {
                    simple::Edit {
                        skip: std::iter::once(at).collect(),
                        ..Default::default()
                    }
                })
            } else if name == "<clinit>" {
                Some(simple::Edit {
                    skip: p.skip.clone(),
                    values_at: p.values_at.clone(),
                    loads: p.loads.clone(),
                    ..Default::default()
                })
            } else {
                None
            }
        });
        // Uses of an inner class's outer instance.
        let edit = edit.or_else(|| {
            class.outer_this.map(|o| simple::Edit {
                outer: Some((
                    o.field.clone(),
                    ctx.names.display(&o.outer).into_owned(),
                    o.outer.clone(),
                )),
                ..Default::default()
            })
        });
        let start = out.len();
        let mut thrown = Vec::new();
        let mut renames = Vec::new();
        let mut debug = std::collections::HashSet::new();
        // Helpers this method adds (statements moved out of it) get what its body gets.
        let helpers_before = class.helpers.borrow().len();
        let (count, failed) = simple::write_body(
            ctx,
            &code,
            m.method,
            &names,
            this_reg,
            class.raw,
            // `this` of the class as written: no type variable in scope.
            scope
                .is_empty()
                .then(|| ctx.dex.method(m.method).ok().map(|mid| ctx.ty(mid.class)))
                .flatten(),
            class.super_raw,
            events,
            edit.as_ref(),
            (!ctx.constant_body).then_some(class.helpers),
            &mut thrown,
            gen_ret.is_some(),
            &mut renames,
            &mut debug,
            out,
            stats,
        );
        if cut_by_class(&failed) {
            return Err(crate::Error::OutputLimit);
        }
        // A local of the erased type returned as a type variable: cast to it.
        // The parameters as the header declares them (none when it cannot be read).
        let (names, types) = out
            .get(..start)
            .and_then(simple::named_params)
            .map(|(n, t, _)| (n, t))
            .unwrap_or_default();
        if let Some(rt) = gen_ret.as_deref().filter(|_| ret_var && failed.is_none())
            && let Some(b) = out.get(start..).and_then(|b| {
                // A compiler checks the cast against the erasure where the local's type
                // is not that or below it. To a class the instructions return only what
                // it takes, as the verifier checks (one it cannot resolve aside, whose
                // code then does not compile either), so that check passes. To an
                // interface the verifier lets any reference through, and the check could
                // throw where the instructions did not; an array of one it checks, but
                // treated alike here (fewer casts only): from a type known to take it.
                let erased = ctx.raw_ty(proto.return_type);
                let class =
                    ctx.hierarchy.is_interface(erased.trim_end_matches("[]")) == Some(false);
                // A local's type as written: a nested class with dots (`a.B.C` for
                // `a.B$C`); each reading of its last dots tried.
                let fits = |d: &str| {
                    let (base, dims) = match d.find("[]") {
                        Some(k) => d.split_at(k),
                        None => (d, ""),
                    };
                    let mut raw = base.to_string();
                    for _ in 0..4 {
                        // Past the lookup work, cast through `Object`: Java takes that
                        // whatever the types.
                        match ctx.hierarchy.assignable_within(
                            &format!("{raw}{dims}"),
                            erased,
                            &|n| ctx.lookups.spend(n as u64),
                        ) {
                            Some(true) => return Some(""),
                            None if ctx.lookups.refused() => return Some("(java.lang.Object) "),
                            _ => {}
                        }
                        match raw.rfind('.') {
                            Some(k) => raw.replace_range(k..=k, "$"),
                            None => break,
                        }
                    }
                    class.then_some("")
                };
                simple::cast_returns(b, rt, &names, &types, &fits)
            })
        {
            out.truncate(start);
            out.push_str(&b);
        }
        // A local of the erased type passed to a parameter or field of a class type
        // variable: cast to it.
        if ctx.simple
            && !is_static
            && failed.is_none()
            && let Some(shadowed) = own_vars.as_deref()
            && let Some((names, types, _)) = out.get(..start).and_then(simple::named_params)
            && let Some(b) = out.get(start..).and_then(|b| {
                simple::cast_uses(
                    b,
                    &names,
                    &types,
                    class.var_slots,
                    class.var_fields,
                    shadowed,
                )
            })
        {
            out.truncate(start);
            out.push_str(&b);
        }
        // Checked exceptions thrown and not declared (a language not checking them wrote
        // the method): thrown through a static method that leaves them unchecked.
        const SNEAKY: &str = simple::SNEAKY;
        // A static initializer declares no parameter and nothing thrown.
        let static_block = |o: &str| {
            // The last line opening a block, past comments written after it.
            let header = o
                .trim_end()
                .rsplit('\n')
                .take(4)
                .map(str::trim)
                .find(|l| l.ends_with('{'));
            (header == Some("static {")).then(|| (Vec::new(), Vec::new(), String::new()))
        };
        if ctx.simple
            && failed.is_none()
            && !ctx.constant_body
            && let Some((names, types, throws)) = out
                .get(..start)
                .and_then(|o| simple::declared_params(o).or_else(|| static_block(o)))
        {
            // The raw name of a class written `d` (nested at `$`, maybe renamed), as the
            // hierarchy knows it.
            let raw_of = |d: &str| -> Option<String> {
                if let Some(r) = ctx.names.app_raw(d) {
                    return Some(r.to_string());
                }
                let mut c = d.to_string();
                for _ in 0..8 {
                    if ctx.hierarchy.parents(&c).is_some() && ctx.names.display(&c) == d {
                        return Some(c);
                    }
                    let at = c.rfind('.')?;
                    c.replace_range(at..=at, "$");
                }
                None
            };
            // The classes declared thrown by a `throws` clause (a type variable,
            // unqualified, covers none of what is thrown as a class).
            let declared_of = |throws: &str| -> Vec<Option<String>> {
                throws
                    .strip_prefix(" throws ")
                    .map(|t| {
                        t.split(", ")
                            .filter(|d| d.contains('.'))
                            .map(raw_of)
                            .collect()
                    })
                    .unwrap_or_default()
            };
            // A type a `catch` may take whatever its `try` throws: an unchecked one,
            // `Exception` or `Throwable`.
            let free = |t: &str| {
                matches!(t, "java.lang.Exception" | "java.lang.Throwable")
                    || raw_of(t).is_some_and(|t| ctx.hierarchy.is_checked(&t) == Some(false))
            };
            // Only where a method of the class or its supertypes is not named so.
            let free_name = !named_up(ctx, class.raw, SNEAKY);
            // A `catch` of a checked type its `try` may not throw as Java sees it.
            let caught = |t: &str| {
                !matches!(t, "java.lang.Exception" | "java.lang.Throwable")
                    && raw_of(t).is_some_and(|t| ctx.hierarchy.is_checked(&t) == Some(true))
            };
            // A body of parameters `names` of types `types` with `throws` clause `throws`,
            // checked exceptions it throws undeclared made unchecked and `catch`es Java
            // sees nothing throw to taken out; and whether the helper doing so is needed.
            let finish = |b: &str, names: &[String], types: &[String], throws: &str| {
                let declared = declared_of(throws);
                // A checked exception none declared covers (an unknown one may).
                let checked = |t: &str| {
                    raw_of(t).is_some_and(|t| {
                        ctx.hierarchy.is_checked(&t) == Some(true)
                            && !declared.iter().any(|d| {
                                d.as_ref()
                                    .is_none_or(|d| ctx.hierarchy.extends(&t, d) != Some(false))
                            })
                    })
                };
                let untidy = b;
                let mut b = b.to_string();
                let mut sneaked = false;
                // Their work bounded: out of it, the body is left as written.
                let work_before = simple::tidy_begin(ctx.tidy_work);
                if free_name {
                    // A `catch` of a known checked type is taken too (not rethrowing):
                    // `catchable` below has its `try` seen to throw it.
                    if let Some(x) =
                        simple::sneaky_throws(&b, names, types, &checked, &free, &caught, SNEAKY)
                    {
                        b = x;
                        sneaked = true;
                    }
                    // Calls of methods declaring such an exception thrown.
                    if let Some(x) = simple::checked_calls(&b, &thrown, &checked, SNEAKY) {
                        b = x;
                        sneaked = true;
                    }
                }
                if let Some(x) = simple::catchable(&b, &caught) {
                    b = x;
                }
                if simple::tidy_end(work_before) {
                    return (untidy.to_string(), false);
                }
                (b, sneaked)
            };
            let mut sneaked = false;
            if let Some(b) = out.get(start..) {
                let (b, s) = finish(b, &names, &types, &throws);
                out.truncate(start);
                out.push_str(&b);
                sneaked |= s;
                // (Its calls may be written longer.)
                if out.len() > ctx.limit {
                    return Err(crate::Error::OutputLimit);
                }
            }
            // Each helper added: its header, body and closing line.
            let added: Vec<(usize, String)> = class
                .helpers
                .borrow()
                .iter()
                .enumerate()
                .skip(helpers_before)
                .map(|(k, h)| (k, h.clone()))
                .collect();
            for (k, h) in added {
                let Some((header, rest)) = h.split_once('\n') else {
                    continue;
                };
                let (Some(body), Some((names, types, throws))) = (
                    rest.strip_suffix("    }\n"),
                    simple::declared_params(header),
                ) else {
                    continue;
                };
                let (b, s) = finish(body, &names, &types, &throws);
                sneaked |= s;
                if let Some(slot) = class.helpers.borrow_mut().get_mut(k) {
                    *slot = format!("{header}\n{b}    }}\n");
                }
            }
            if sneaked {
                let method = simple::sneaky_method(SNEAKY);
                if !class.helpers.borrow().contains(&method) {
                    class.helpers.borrow_mut().push(method);
                }
            }
        }
        // Restructure mode: booleans chosen by a test written as the test, and variables
        // (and parameters) named, in the header and body.
        if failed.is_none()
            && (ctx.inline || !renames.is_empty())
            && let Some(m) = out.get(header_at..)
        {
            // As in `finish`: out of work, the method is left as written.
            let work_before = simple::tidy_begin(ctx.tidy_work);
            // Named first: debug names are what tell kept variables.
            let (m, kept) = simple::renamed_keeping(m, &renames, &debug);
            let m = if ctx.inline {
                let own = ctx.names.display(class.raw);
                let none = std::collections::HashSet::new();
                let m = simple::bare_values(&simple::logical_tests(
                    &simple::inline_single_use(
                        &simple::declare_at_assign(&simple::fold_booleans(&m)),
                        &kept,
                    ),
                    class.plain_fields,
                ));
                let m = simple::for_loops(&simple::compound_assigns(&simple::switch_breaks(
                    &simple::loop_tails(&simple::else_chains(&simple::unlabel_jumps(&m))),
                )));
                let m = simple::array_for_each(&m);
                let m = if iterators_iterable(ctx, &code) {
                    simple::typed_for_each(&simple::iterable_for_each(&m))
                } else {
                    m
                };
                let m = simple::implicit_receivers(
                    &m,
                    &own,
                    class.static_names,
                    // In a static method no instance method can be taken.
                    if is_static {
                        Some(&none)
                    } else {
                        class.instance_names
                    },
                );
                simple::name_catches(&m, &kept)
            } else {
                m
            };
            if !simple::tidy_end(work_before) {
                out.truncate(header_at);
                out.push_str(&m);
            }
            if out.len() > ctx.limit {
                return Err(crate::Error::OutputLimit);
            }
        }
        if let Some(e) = failed {
            body_failure(out, &e, stats);
        }
        stats.insns += count;
        out.push_str("    }\n");
        return Ok(());
    }
    let mut next_event = 0;
    let mut line: Option<u32> = None;
    // Text this body may take: checked before each instruction and debug event, as one
    // can write a long signature or name.
    let room = ctx.method_limit.min(ctx.limit.saturating_sub(out.len()));
    'insns: for item in code.insns.iter() {
        match item {
            Ok(Item::Insn(insn)) => {
                while let Some((addr, ev)) = events.get(next_event) {
                    if *addr > insn.offset {
                        break;
                    }
                    if body.len() >= room {
                        failed = Some(crate::dex::reader::ReadError {
                            offset: code.insns.file_offset + insn.offset as usize * 2,
                            kind: crate::DexErrorKind::BodyTooLarge,
                        });
                        break 'insns;
                    }
                    next_event += 1;
                    debug_event(ctx, ev, &mut line, &mut body);
                }
                if body.len() >= room {
                    failed = Some(crate::dex::reader::ReadError {
                        offset: code.insns.file_offset + insn.offset as usize * 2,
                        kind: crate::DexErrorKind::BodyTooLarge,
                    });
                    break;
                }
                write_insn(ctx, &code.insns, &insn, &mut body);
                count += 1;
            }
            Ok(Item::Payload(at, units)) => {
                let _ = writeln!(body, "        {at:04x}: {}", Note::Payload(&units));
            }
            Err(e) => {
                failed = Some(e);
                break;
            }
        }
    }
    out.push_str(&body);
    'tries: for t in &code.tries {
        let end = t.start.saturating_add(u32::from(t.count));
        for h in t.handlers.iter() {
            // Past the limit the class fails; stop writing.
            if out.len() > ctx.limit {
                break 'tries;
            }
            let ty = h.type_.map(|i| ctx.ty(i)).unwrap_or("*");
            let _ = writeln!(
                out,
                "        catch {ty} {{{:04x}..{end:04x}}} -> {:04x}",
                t.start, h.addr
            );
        }
    }
    if cut_by_class(&failed) {
        return Err(crate::Error::OutputLimit);
    }
    if let Some(e) = failed {
        body_failure(out, &e, stats);
    }
    stats.insns += count;
    out.push_str("    }\n");
    Ok(())
}

/// One debug event as a comment line before the instruction it applies to.
fn debug_event(ctx: &Ctx, ev: &crate::dex::debug::Event, line: &mut Option<u32>, out: &mut String) {
    use crate::dex::debug::Event;
    let s = |i: Option<u32>| {
        i.and_then(|i| ctx.dex.string(i).ok())
            .map(|c| c.into_owned())
    };
    match ev {
        // Line 0 is no line (R8 maps synthesized code there).
        Event::Line(0) => {}
        Event::Line(n) => {
            if *line != Some(*n) {
                *line = Some(*n);
                let _ = writeln!(out, "        {}", Note::Line(n));
            }
        }
        Event::StartLocal {
            reg,
            name,
            ty,
            signature,
        } => {
            let name = s(*name).unwrap_or_else(|| "?".into());
            let ty = ty
                .map(|t| ctx.ty(t).to_string())
                .unwrap_or_else(|| "?".into());
            let local = format!("{ty} {name}");
            let text = comment_text(&local);
            let _ = write!(out, "        {}", Note::Local(reg, &text));
            if let Some(sig) = s(*signature) {
                let _ = write!(out, " {}", Note::Signature(&comment_text(&sig)));
            }
            out.push('\n');
        }
        Event::EndLocal(reg) => {
            let _ = writeln!(out, "        {}", Note::EndLocal(reg));
        }
        Event::RestartLocal(reg) => {
            let _ = writeln!(out, "        {}", Note::RestartLocal(reg));
        }
    }
}

/// Whether each call of an `iterator` method in `code` is an instance call (not of
/// `super`) taking nothing and giving a `java.util.Iterator`, on a class known to be an
/// `Iterable`: what lets a loop over its iterator be written as a `for` over its receiver
/// (see [`simple::iterable_for_each`]). False where an instruction is not read.
fn iterators_iterable(ctx: &Ctx, code: &crate::dex::CodeItem) -> bool {
    for item in code.insns.iter() {
        let insn = match item {
            Ok(Item::Insn(i)) => i,
            Ok(Item::Payload(..)) => continue,
            Err(_) => return false,
        };
        if !matches!(insn.opcode, 0x6e..=0x72 | 0x74..=0x78) {
            continue;
        }
        let Ok(callee) = ctx.dex.method(insn.index) else {
            return false;
        };
        if ctx.dex.string(callee.name).ok().as_deref() != Some("iterator") {
            continue;
        }
        let Ok(proto) = ctx.dex.proto(callee.proto) else {
            return false;
        };
        let instance = matches!(insn.opcode, 0x6e | 0x72 | 0x74 | 0x78);
        let iterable = ctx
            .hierarchy
            .assignable(ctx.raw_ty(callee.class), "java.lang.Iterable");
        let gives = ctx.raw_ty(proto.return_type) == "java.util.Iterator";
        if !instance || proto.parameters_off != 0 || !gives || iterable != Some(true) {
            return false;
        }
    }
    true
}

fn write_insn(ctx: &Ctx, insns: &crate::dex::insn::Insns, insn: &Insn, out: &mut String) {
    let info = insn.info();
    out.push_str("        ");
    push_hex4(out, insn.offset);
    out.push_str(": ");
    out.push_str(info.name);
    let mut first = true;
    let mut sep = |out: &mut String| {
        out.push_str(if first { " " } else { ", " });
        first = false;
    };
    if let Some((start, count)) = insn.range {
        sep(out);
        if count == 0 {
            out.push_str("{}");
        } else {
            out.push_str("{v");
            push_dec(out, start as u64);
            out.push_str(" .. v");
            push_dec(out, (start + count as u32 - 1) as u64);
            out.push('}');
        }
    } else if matches!(
        info.format,
        crate::dex::opcode::Format::F35c | crate::dex::opcode::Format::F45cc
    ) {
        sep(out);
        out.push('{');
        for (i, r) in insn.regs().iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push('v');
            push_dec(out, *r as u64);
        }
        out.push('}');
    } else {
        for r in insn.regs() {
            sep(out);
            out.push('v');
            push_dec(out, *r as u64);
        }
    }
    use crate::dex::opcode::Format::*;
    match info.format {
        F11n | F21s | F21h | F31i | F22b | F22s | F51l => {
            sep(out);
            // Non-wide literals are 32-bit values.
            let wide = matches!(insn.opcode, 0x16..=0x19);
            // `{:#x}` of a negative integer prints its two's complement at its width.
            out.push_str("0x");
            if wide {
                push_hex(out, insn.literal as u64);
            } else {
                push_hex(out, insn.literal as i32 as u32 as u64);
            }
            // Resource ids of the app (package 0x7f and up) are named.
            let as_id = insn.literal as i32 as u32;
            if !wide
                && as_id >> 24 >= 0x7f
                && let Some(r) = ctx.resources.and_then(|n| n.r_field(as_id))
            {
                let _ = write!(out, " {}", Note::Text(&comment_text(&r)));
            } else if insn.literal < 0 || insn.literal > 9 {
                let _ = write!(out, " {}", Note::Start);
                if insn.literal < 0 {
                    out.push('-');
                }
                push_dec(out, insn.literal.unsigned_abs());
                let _ = write!(out, "{}", Note::End);
            }
        }
        F10t | F20t | F30t | F21t | F22t => {
            sep(out);
            push_hex4(out, insn.target_offset());
        }
        F31t => {
            sep(out);
            let at = insn.target_offset();
            push_hex4(out, at);
            match insns.payload(at) {
                Ok(Payload::PackedSwitch { first_key, targets }) => {
                    out.push_str(" {");
                    for (k, t) in targets.iter().enumerate() {
                        let target = (insn.offset as i64 + *t as i64) as u32;
                        let _ = write!(
                            out,
                            "{}{} -> {target:04x}",
                            if k > 0 { ", " } else { " " },
                            first_key as i64 + k as i64
                        );
                    }
                    out.push_str(" }");
                }
                Ok(Payload::SparseSwitch { keys, targets }) => {
                    out.push_str(" {");
                    for (k, (key, t)) in keys.iter().zip(&targets).enumerate() {
                        let target = (insn.offset as i64 + *t as i64) as u32;
                        let _ = write!(
                            out,
                            "{}{key} -> {target:04x}",
                            if k > 0 { ", " } else { " " }
                        );
                    }
                    out.push_str(" }");
                }
                Ok(Payload::FillArrayData {
                    element_width,
                    count,
                    data,
                }) => {
                    let _ = write!(out, " {} {{", Note::ArrayData(&element_width, &count));
                    for (k, chunk) in data.chunks(element_width.max(1) as usize).enumerate() {
                        let v = chunk.iter().rev().fold(0u64, |a, &b| (a << 8) | b as u64);
                        let _ = write!(out, "{}{v:#x}", if k > 0 { ", " } else { " " });
                    }
                    out.push_str(" }");
                }
                Err(e) => {
                    let _ = write!(out, " {}", Note::BadPayload(Some(&e.kind)));
                }
            }
        }
        _ => {}
    }
    match info.index {
        IndexKind::None => {}
        IndexKind::String => {
            sep(out);
            ctx.string_lit(out, insn.index);
        }
        IndexKind::Type => {
            sep(out);
            out.push_str(ctx.ty(insn.index));
        }
        IndexKind::Field => {
            sep(out);
            ctx.field_ref(out, insn.index);
        }
        IndexKind::Method => {
            sep(out);
            ctx.method_ref(out, insn.index);
        }
        IndexKind::MethodProto => {
            sep(out);
            ctx.method_ref(out, insn.index);
            out.push_str(", ");
            ctx.proto_sig(out, insn.index2);
        }
        IndexKind::CallSite => {
            sep(out);
            ctx.call_site(out, insn.index);
        }
        IndexKind::MethodHandle => {
            sep(out);
            ctx.method_handle(out, insn.index);
        }
        IndexKind::Proto => {
            sep(out);
            ctx.proto_sig(out, insn.index);
        }
    }
    out.push('\n');
}

/// Joined `dalvik.annotation.Signature` value of a class, if any. `types` holds raw names.
pub fn class_signature(dex: &DexFile, types: &[Box<str>], def_idx: u32) -> Option<String> {
    let def = dex.class_def(def_idx).ok()?;
    let dir = dex.annotations_directory(def.annotations_off).ok()?;
    joined_signature(dex, types, &dir.class)
}

/// Type `t` with the type variables `ctx.hidden` names (not one of `own`, declared
/// nearer) written as their erasure, and with `raw` a parameterized type mentioning one
/// written raw: a raw type takes every parameterization of its class (with no other
/// one could the enclosing method still pass its values, of its own variables, to a
/// field or constructor). A method keeps the erasure in place: what it overrides is
/// declared so in the class's supertypes.
fn unhide(ctx: &Ctx, t: &sig::Type, own: &[sig::TypeParam], raw: bool) -> sig::Type {
    if ctx.hidden.is_empty() {
        return t.clone();
    }
    let map: std::collections::HashMap<&str, &sig::Type> = ctx
        .hidden
        .iter()
        .filter(|(n, _)| own.iter().all(|p| p.name != *n))
        .map(|(n, t)| (n.as_str(), t))
        .collect();
    if raw {
        hide_in(t, &map)
    } else {
        sig::substitute(t, &map)
    }
}

/// Type `t` with the variables of `map` as their values, a class type whose type
/// arguments mention one raw.
fn hide_in(t: &sig::Type, map: &std::collections::HashMap<&str, &sig::Type>) -> sig::Type {
    match t {
        sig::Type::Var(v) => map
            .get(v.as_str())
            .map_or_else(|| t.clone(), |x| (*x).clone()),
        sig::Type::Array(e) => sig::Type::Array(Box::new(hide_in(e, map))),
        sig::Type::Primitive(_) => t.clone(),
        sig::Type::Class { package, parts } => {
            if parts
                .iter()
                .any(|(_, args)| args.iter().any(|a| arg_mentions(a, map)))
            {
                sig::Type::Class {
                    package: package.clone(),
                    parts: parts.iter().map(|(n, _)| (n.clone(), Vec::new())).collect(),
                }
            } else {
                t.clone()
            }
        }
    }
}

/// True if type argument `a` mentions a variable of `map`.
fn arg_mentions(a: &sig::Arg, map: &std::collections::HashMap<&str, &sig::Type>) -> bool {
    match a {
        sig::Arg::Any => false,
        sig::Arg::Exact(t) | sig::Arg::Extends(t) | sig::Arg::Super(t) => mentions_var(t, map),
    }
}

/// True if type `t` mentions a variable of `map`.
fn mentions_var(t: &sig::Type, map: &std::collections::HashMap<&str, &sig::Type>) -> bool {
    match t {
        sig::Type::Var(v) => map.contains_key(v.as_str()),
        sig::Type::Array(e) => mentions_var(e, map),
        sig::Type::Primitive(_) => false,
        sig::Type::Class { parts, .. } => parts
            .iter()
            .any(|(_, args)| args.iter().any(|a| arg_mentions(a, map))),
    }
}

/// The type parameters `params` with their bounds through [`unhide`] (`own` declared
/// nearer).
fn unhide_params(
    ctx: &Ctx,
    params: Vec<sig::TypeParam>,
    own: &[sig::TypeParam],
    raw: bool,
) -> Vec<sig::TypeParam> {
    params
        .into_iter()
        .map(|p| sig::TypeParam {
            bounds: p.bounds.iter().map(|b| unhide(ctx, b, own, raw)).collect(),
            name: p.name,
        })
        .collect()
}

/// Class signature `cs` with the variables `ctx.hidden` names as their erasure.
fn unhide_class(ctx: &Ctx, cs: sig::ClassSig) -> sig::ClassSig {
    if ctx.hidden.is_empty() {
        return cs;
    }
    // The supertypes as their erasure in place, not raw: a raw one and a parameterized
    // one of the same interface cannot both be inherited.
    let map: std::collections::HashMap<&str, &sig::Type> = ctx
        .hidden
        .iter()
        .filter(|(n, _)| cs.params.iter().all(|p| p.name != *n))
        .map(|(n, t)| (n.as_str(), t))
        .collect();
    let own = cs.params.clone();
    sig::ClassSig {
        superclass: sig::substitute(&cs.superclass, &map),
        interfaces: cs
            .interfaces
            .iter()
            .map(|t| sig::substitute(t, &map))
            .collect(),
        params: unhide_params(ctx, cs.params, &own, false),
    }
}

/// Method signature `ms` through [`unhide`] (its own type variables hide those of the
/// same name; `raw` for a constructor).
fn unhide_method(ctx: &Ctx, ms: sig::MethodSig, raw: bool) -> sig::MethodSig {
    if ctx.hidden.is_empty() {
        return ms;
    }
    let own = ms.params.clone();
    sig::MethodSig {
        args: ms.args.iter().map(|t| unhide(ctx, t, &own, raw)).collect(),
        ret: unhide(ctx, &ms.ret, &own, raw),
        throws: ms
            .throws
            .iter()
            .map(|t| unhide(ctx, t, &own, raw))
            .collect(),
        params: unhide_params(ctx, ms.params, &own, raw),
    }
}

/// Method index from the class's `dalvik.annotation.EnclosingMethod`, if any.
pub fn enclosing_method(dex: &DexFile, types: &[Box<str>], def_idx: u32) -> Option<u32> {
    let def = dex.class_def(def_idx).ok()?;
    let dir = dex.annotations_directory(def.annotations_off).ok()?;
    let a = dir.class.iter().find(|a| {
        a.visibility == VISIBILITY_SYSTEM
            && types.get(a.type_ as usize).map(|s| &**s) == Some(ENCLOSING_METHOD)
    })?;
    match a.elements.first() {
        Some((_, EncodedValue::Method(m))) => Some(*m),
        _ => None,
    }
}

/// Whether type `t` has a wildcard argument bounded by class `raw` (`C<? super raw>`,
/// `C<? extends raw>`), at any depth, arrays too. It stands for a parameter a
/// superclass's constructor takes with another type argument; an exact `C<raw>` would
/// mismatch the same way, but no compiler writes it so.
fn wildcard_of(t: &sig::Type, raw: &str) -> bool {
    let parts = match t {
        sig::Type::Class { parts, .. } => parts,
        sig::Type::Array(e) => return wildcard_of(e, raw),
        _ => return false,
    };
    parts.iter().flat_map(|(_, args)| args).any(|a| match a {
        sig::Arg::Super(b) | sig::Arg::Extends(b) => {
            b.raw_class().as_deref() == Some(raw) || wildcard_of(b, raw)
        }
        sig::Arg::Exact(b) => wildcard_of(b, raw),
        sig::Arg::Any => false,
    })
}

/// Joined signature of method `method_idx` declared by class `owner_def` of the same dex.
pub fn method_signature(
    dex: &DexFile,
    types: &[Box<str>],
    owner_def: u32,
    method_idx: u32,
) -> Option<String> {
    let def = dex.class_def(owner_def).ok()?;
    let dir = dex.annotations_directory(def.annotations_off).ok()?;
    joined_signature(dex, types, dir.method(method_idx))
}

/// Whether bridge `m` of class `raw` overrides only methods of supertypes `generic` (written
/// with type arguments) or of their supertypes, so that the declaration makes a compiler
/// write it again; not when it overrides nothing known.
fn bridges_generic(ctx: &Ctx, raw: &str, m: &EncodedMethod, generic: &[&str]) -> bool {
    if generic.is_empty() {
        return false;
    }
    let Some((key, ret)) = crate::hierarchy::method_key(ctx.dex, ctx.orig_types, m.method) else {
        return false;
    };
    let owners = ctx
        .hierarchy
        .overridden_in(raw, &key, &ret, m.access_flags)
        .owners;
    // A type between written raw would leave the method its own erased type, but the
    // hierarchy keeps no signatures to see that; requiring a method declared right in
    // such a supertype instead loses the common case of one a shrinker left out there.
    // Each of `generic`'s supertypes taken once, the owners it is below marked.
    let mut below = vec![false; owners.len()];
    for g in generic {
        for i in ctx.hierarchy.ups_among(g, &owners) {
            if let Some(b) = below.get_mut(i) {
                *b = true;
            }
        }
    }
    !owners.is_empty() && below.iter().all(|&b| b)
}

/// The supertypes among `generic` (of class `raw`) through which bridge `m` overrides a
/// method: those that are, or are below, a class declaring a method it overrides.
fn bridged_supers<'a>(
    ctx: &Ctx,
    raw: &str,
    m: &EncodedMethod,
    generic: &[&'a str],
) -> Vec<&'a str> {
    let Some((key, ret)) = crate::hierarchy::method_key(ctx.dex, ctx.orig_types, m.method) else {
        return Vec::new();
    };
    let owners = ctx
        .hierarchy
        .overridden_in(raw, &key, &ret, m.access_flags)
        .owners;
    generic
        .iter()
        .copied()
        .filter(|g| !ctx.hierarchy.ups_among(g, &owners).is_empty())
        .collect()
}

/// Whether bridge `m` only makes an inherited method visible where no type argument
/// changes its types: its code's one call is an `invoke-super` of the method of its own
/// descriptor, with no cast, and the nearest app class declaring that method up from the
/// class called (by its key and kind of return type) declares it without a generic
/// signature. Not known where
/// members' signatures are not gathered (outside restructure mode), the method is
/// declared by a class the app does not have, or the code is unreadable.
fn calls_super(ctx: &Ctx, m: &EncodedMethod) -> bool {
    if !ctx.inline {
        return false;
    }
    let (Ok(own), Ok(code)) = (ctx.dex.method(m.method), ctx.dex.code_item(m.code_off)) else {
        return false;
    };
    let mut callee = None;
    let mut calls = 0;
    for item in code.insns.iter() {
        let insn = match item {
            Ok(crate::dex::insn::Item::Insn(i)) => i,
            Ok(crate::dex::insn::Item::Payload(..)) => continue,
            Err(_) => return false,
        };
        match insn.opcode {
            // A cast: the bridge takes another type than the method it calls.
            0x1f => return false,
            0x6f | 0x75 => {
                calls += 1;
                callee = Some(insn.index);
            }
            0x6e..=0x72 | 0x74..=0x78 | 0xfa..=0xfd => calls += 1,
            _ => {}
        }
    }
    let Some((idx, mid)) = callee
        .filter(|_| calls == 1)
        .and_then(|i| Some((i, ctx.dex.method(i).ok()?)))
    else {
        return false;
    };
    if mid.proto != own.proto || mid.name != own.name {
        return false;
    }
    let Some((key, ret)) = crate::hierarchy::method_key(ctx.dex, ctx.orig_types, idx) else {
        return false;
    };
    let Ok(name) = ctx.dex.string(mid.name) else {
        return false;
    };
    let mut c = ctx.raw_ty(mid.class).to_string();
    for _ in 0..64 {
        if ctx.hierarchy.access(&c).is_none() {
            return false;
        }
        if ctx.hierarchy.declares_instance(&c, &key, &ret) {
            return !ctx.generic_members.contains(format!("{c}.{name}").as_str());
        }
        match ctx
            .hierarchy
            .parents(&c)
            .and_then(|ps| ps.first().map(|p| p.to_string()))
        {
            Some(p) => c = p,
            None => return false,
        }
    }
    false
}

/// Whether class `raw` or one of its supertypes (of the app: superclasses and interfaces)
/// declares a method called `name`; true past the supertypes a class lists or at a class
/// neither knows.
fn named_up(ctx: &Ctx, raw: &str, name: &str) -> bool {
    ctx.hierarchy.may_have_method_named_up(raw, name)
}

/// The methods of class `raw` (`data`) by written name and number of parameters, each
/// with the type variable of the class each parameter takes in its signature when that is
/// one of `plain` (its own, bounded by `Object` alone: a cast to another could choose
/// another method of the name, inherited), when the method is written with it; two
/// methods of a name and number, static ones too (a call on `this` may choose either):
/// None. Its constructors under the name `this` (a call `this(..)`), unless the class
/// is written with an implicit outer instance (a constructor of it takes a parameter its
/// calls do not write; an enum's take two, but it has no type variable to cast to). And
/// its instance fields written of a class type variable, by written name.
fn var_uses(
    ctx: &Ctx,
    data: &crate::dex::ClassData,
    annotations: &AnnotationsDirectory,
    scope: &ScopeVec,
    plain: &[&str],
    raw: &str,
) -> (
    simple::VarSlots,
    std::collections::HashMap<String, Option<String>>,
) {
    let dex = ctx.dex;
    let ctors = !ctx.outer_this.contains_key(raw);
    let mut methods: simple::VarSlots = std::collections::HashMap::new();
    for m in data.direct_methods.iter().chain(&data.virtual_methods) {
        let Some((key, slots)) = (|| {
            let mid = dex.method(m.method).ok()?;
            let name = dex.string(mid.name).ok()?;
            let ctor = name == "<init>";
            if name.starts_with('<') && !(ctor && ctors) {
                return None;
            }
            let proto = dex.proto(mid.proto).ok()?;
            let params = dex.type_list(proto.parameters_off).ok()?;
            let desc = crate::members::method_descriptor(dex, ctx.orig_types, m.method)?;
            let written = if ctor {
                "this"
            } else {
                ctx.members.method(raw, &name, &desc)
            };
            let slots = (|| {
                if !written_generic(ctx, annotations, scope, m.method) {
                    return None;
                }
                let s = joined_signature(dex, ctx.orig_types, annotations.method(m.method))?;
                let ms = unhide_method(ctx, sig::parse_method(&s).ok()?, false);
                Some(
                    ms.args
                        .iter()
                        .map(|t| match t {
                            sig::Type::Var(v)
                                if !ms.params.iter().any(|q| q.name == *v)
                                    && plain.contains(&v.as_str()) =>
                            {
                                Some(v.clone())
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                )
            })();
            Some(((written.to_string(), params.len()), slots))
        })() else {
            continue;
        };
        methods
            .entry(key)
            .and_modify(|e| *e = None)
            .or_insert(slots);
    }
    let mut fields: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    for f in &data.instance_fields {
        let Some((name, var)) = (|| {
            let fid = dex.field(f.field).ok()?;
            let orig = dex.string(fid.name).ok()?;
            let raw_fty = ctx.raw_ty(fid.type_);
            let written = ctx.members.field(raw, &orig, raw_fty).to_string();
            let var = joined_signature(dex, ctx.orig_types, annotations.field(f.field))
                .and_then(|s| sig::parse_field(&s).ok())
                .map(|t| unhide(ctx, &t, &[], true))
                // Written with it: a variable in scope.
                .filter(|t| checked(ctx, t, raw_fty, &scope_refs(scope)).is_some())
                .and_then(|t| match t {
                    sig::Type::Var(v) => Some(v),
                    _ => None,
                });
            Some((written, var))
        })() else {
            continue;
        };
        fields.entry(name).and_modify(|e| *e = None).or_insert(var);
    }
    (methods, fields)
}

/// Whether method `idx` (annotations `annotations`, type variables of its class `scope`)
/// is written with the parameter and return types its generic signature gives, or has
/// none (its descriptor types are written).
fn written_generic(
    ctx: &Ctx,
    annotations: &AnnotationsDirectory,
    scope: &ScopeVec,
    idx: u32,
) -> bool {
    let Some(s) = joined_signature(ctx.dex, ctx.orig_types, annotations.method(idx)) else {
        return true;
    };
    let Ok(ms) = sig::parse_method(&s).map(|ms| unhide_method(ctx, ms, false)) else {
        return false;
    };
    let Ok(mid) = ctx.dex.method(idx) else {
        return false;
    };
    let mut sc = scope.clone();
    let Ok(proto) = ctx.dex.proto(mid.proto) else {
        return false;
    };
    let Ok(params) = ctx.dex.type_list(proto.parameters_off) else {
        return false;
    };
    push_type_params(&mut sc, &ms.params);
    let r = scope_refs(&sc);
    type_params_in_scope(&ms.params, &r)
        && ms.args.len() == params.len()
        && checked(ctx, &ms.ret, ctx.raw_ty(proto.return_type), &r).is_some()
        && ms
            .args
            .iter()
            .zip(params.iter())
            .all(|(t, p)| checked(ctx, t, ctx.raw_ty(*p), &r).is_some())
}

/// Declaration kinds `kinds` with `TYPE_USE` where an annotation written before a type of
/// raw name `raw` is one of that type: not `void`, and written without a qualifier (Java
/// takes a type annotation on a qualified name only before its last part): a primitive,
/// or in restructure mode (names written short) a top-level class outside the default
/// package (a class of the default package is written qualified wherever its short name
/// is taken, common with obfuscated names, so a type annotation before it is always a
/// comment).
fn type_use<'a>(ctx: &Ctx, kinds: &[&'a str], raw: &str) -> Vec<&'a str> {
    let mut v = kinds.to_vec();
    let element = raw.trim_end_matches("[]");
    let primitive = crate::hierarchy::is_primitive(element);
    let short = ctx.inline && element.contains('.') && !element.contains('$');
    if primitive || short {
        v.push("TYPE_USE");
    }
    v
}

/// An annotation type's raw name with the kinds of declaration it applies to.
pub type AnnotationTargets = (Box<str>, Box<[Box<str>]>);

/// The annotation types of dex `dex` declared with `java.lang.annotation.Target`, by raw
/// name, with the kinds of declaration (`ElementType` constant names) it lists.
pub fn annotation_targets(dex: &DexFile, types: &[Box<str>]) -> Vec<AnnotationTargets> {
    let mut out = Vec::new();
    for d in 0..dex.class_def_count() {
        let Ok(def) = dex.class_def(d) else {
            continue;
        };
        if def.access_flags & F::ANNOTATION == 0 {
            continue;
        }
        let Ok(dir) = dex.annotations_directory(def.annotations_off) else {
            continue;
        };
        let (Some(owner), Some(a)) = (
            types.get(def.class as usize),
            dir.class.iter().find(|a| {
                types
                    .get(a.type_ as usize)
                    .is_some_and(|t| &**t == "java.lang.annotation.Target")
            }),
        ) else {
            continue;
        };
        let Some((_, EncodedValue::Array(vs))) = a.elements.first() else {
            continue;
        };
        let kinds: Option<Vec<Box<str>>> = vs
            .iter()
            .map(|v| match v {
                EncodedValue::Enum(f) => dex
                    .field(*f)
                    .ok()
                    .and_then(|f| dex.string(f.name).ok())
                    .map(|n| n.into_owned().into_boxed_str()),
                _ => None,
            })
            .collect();
        if let Some(k) = kinds {
            out.push((owner.clone(), k.into_boxed_slice()));
        }
    }
    out
}

/// Fields and methods of dex `dex` declared with a generic signature, each as
/// `owner.name` (its class as written in the dex, raw): the ones whose value Java types
/// by that signature, not as the instructions do.
pub fn generic_members(dex: &DexFile, types: &[Box<str>]) -> Vec<Box<str>> {
    let mut out = Vec::new();
    let key = |class: u32, name: u32| -> Option<Box<str>> {
        let owner = types.get(class as usize)?;
        let name = dex.string(name).ok()?;
        Some(format!("{owner}.{name}").into())
    };
    for d in 0..dex.class_def_count() {
        let Ok(def) = dex.class_def(d) else {
            continue;
        };
        let Ok(dir) = dex.annotations_directory(def.annotations_off) else {
            continue;
        };
        for (idx, anns) in &dir.fields {
            if joined_signature(dex, types, anns).is_some()
                && let Ok(f) = dex.field(*idx)
                && let Some(k) = key(f.class, f.name)
            {
                out.push(k);
            }
        }
        for (idx, anns) in &dir.methods {
            if joined_signature(dex, types, anns).is_some()
                && let Ok(m) = dex.method(*idx)
                && let Some(k) = key(m.class, m.name)
            {
                out.push(k);
            }
        }
    }
    out
}

/// The methods of dex `dex` taking a type variable Java does not take the erasure of,
/// each as `owner.name(param,types)` (its class and parameters as written in the dex,
/// raw) with which parameters do (bit `k` for parameter `k`, the first 64): one of their
/// class (or an array of one, or one of their own bounded first by one, directly or by way
/// of others), or one of their own another parameter's type names too, or the bounds of
/// one of their own it names (Java infers it from that argument: the erasure may not fit
/// it). Java cannot be made to pick them by casting `null` there to the parameter's
/// erasure. Also, those taking one of their own with more than one bound (or bounded
/// first by one, by way of others), each a class (not an array of one): `null` is cast
/// to them all (see [`crate::clsp::ParamVars`]).
pub fn var_params(dex: &DexFile, types: &[Box<str>]) -> Vec<(Box<str>, crate::clsp::ParamVars)> {
    let mut out = Vec::new();
    for d in 0..dex.class_def_count() {
        let Ok(def) = dex.class_def(d) else {
            continue;
        };
        let Ok(dir) = dex.annotations_directory(def.annotations_off) else {
            continue;
        };
        for (idx, anns) in &dir.methods {
            let Some(ms) =
                joined_signature(dex, types, anns).and_then(|s| sig::parse_method(&s).ok())
            else {
                continue;
            };
            // The type variables each parameter's type names, and each type variable
            // of the method's bounds.
            let named: Vec<Vec<crate::clsp::Named>> = ms
                .args
                .iter()
                .map(|t| {
                    let mut v = Vec::new();
                    var_names(t, true, &mut v);
                    v
                })
                .collect();
            let bound_names: Vec<(&str, Vec<crate::clsp::Named>)> = ms
                .params
                .iter()
                .map(|p| {
                    let mut v = Vec::new();
                    for b in &p.bounds {
                        var_names(b, true, &mut v);
                    }
                    (p.name.as_str(), v)
                })
                .collect();
            let args: Vec<&[crate::clsp::Named]> = named.iter().map(Vec::as_slice).collect();
            let bounds: Vec<(&str, &[crate::clsp::Named])> = bound_names
                .iter()
                .map(|(w, n)| (*w, n.as_slice()))
                .collect();
            let elsewhere = |k: usize, v: &str| crate::clsp::inferred(k, v, &args, &bounds);
            let taken = |k: usize, t: &sig::Type| {
                let mut t = t;
                while let sig::Type::Array(e) = t {
                    t = e;
                }
                // A method type variable is erased to its first bound: one that is (by
                // way of others) a class type variable stands for it.
                for _ in 0..=ms.params.len() {
                    let sig::Type::Var(v) = t else {
                        return false;
                    };
                    let Some(p) = ms.params.iter().find(|p| p.name == *v) else {
                        return true;
                    };
                    if elsewhere(k, v) {
                        return true;
                    }
                    match p.bounds.first() {
                        Some(b) => t = b,
                        None => return false,
                    }
                }
                false
            };
            let mut vars = crate::clsp::ParamVars::default();
            for (k, t) in ms.args.iter().enumerate().take(64) {
                if taken(k, t) {
                    vars.bits |= 1 << k;
                } else if let sig::Type::Var(v) = t
                    && let Some(p) = own_erased(&ms.params, v)
                    && p.bounds.len() > 1
                    && let Some(cs) = p
                        .bounds
                        .iter()
                        .map(|b| match b {
                            sig::Type::Class { .. } => b.raw_class().map(Into::into),
                            _ => None,
                        })
                        .collect::<Option<Box<[_]>>>()
                {
                    vars.bounds.push((k, cs));
                }
            }
            if !vars.is_empty()
                && let Ok(m) = dex.method(*idx)
                && let Some(owner) = types.get(m.class as usize)
                && let Some((key, _)) = crate::hierarchy::method_key(dex, types, *idx)
            {
                out.push((format!("{owner}.{key}").into(), vars));
            }
        }
    }
    out
}

/// Type parameter `v` of `params`, or the one its first bound is, by way of others: the
/// one whose bounds give its erasure. None when not among them.
fn own_erased<'a>(params: &'a [sig::TypeParam], v: &str) -> Option<&'a sig::TypeParam> {
    let mut p = params.iter().find(|p| p.name == v)?;
    for _ in 0..params.len() {
        match p.bounds.first() {
            Some(sig::Type::Var(next)) => p = params.iter().find(|p| p.name == *next)?,
            _ => break,
        }
    }
    Some(p)
}

/// Pushes to `out` the type variables type `t` names (in its type arguments too), each
/// with whether only as a lower bound of what Java infers for it (`lower`: `t` is in
/// such a place; see [`crate::clsp::Named`]).
fn var_names(t: &sig::Type, lower: bool, out: &mut Vec<crate::clsp::Named>) {
    match t {
        sig::Type::Var(v) => out.push((v.clone(), lower)),
        sig::Type::Array(e) => var_names(e, lower, out),
        sig::Type::Class { parts, .. } => {
            for (_, args) in parts {
                for a in args {
                    match a {
                        sig::Arg::Extends(x) => var_names(x, true, out),
                        sig::Arg::Super(x) | sig::Arg::Exact(x) => var_names(x, false, out),
                        sig::Arg::Any => {}
                    }
                }
            }
        }
        sig::Type::Primitive(_) => {}
    }
}

pub(crate) fn joined_signature(
    dex: &DexFile,
    types: &[Box<str>],
    anns: &[Annotation],
) -> Option<String> {
    let a = anns.iter().find(|a| {
        a.visibility == VISIBILITY_SYSTEM
            && types.get(a.type_ as usize).map(|s| &**s) == Some(SIGNATURE)
    })?;
    let mut sig = String::new();
    if let Some((_, EncodedValue::Array(parts))) = a.elements.first() {
        for p in parts {
            if let EncodedValue::String(i) = p {
                sig.push_str(&dex.string(*i).ok()?);
            }
        }
    }
    Some(sig)
}

/// Simple name from the class's `dalvik.annotation.InnerClass` (absent for anonymous classes).
pub fn inner_class_name(dex: &DexFile, types: &[Box<str>], def_idx: u32) -> Option<String> {
    let def = dex.class_def(def_idx).ok()?;
    let dir = dex.annotations_directory(def.annotations_off).ok()?;
    let a = dir.class.iter().find(|a| {
        a.visibility == VISIBILITY_SYSTEM
            && types.get(a.type_ as usize).map(|s| &**s) == Some(INNER_CLASS)
    })?;
    a.elements.iter().find_map(|(name, v)| match v {
        EncodedValue::String(i) if dex.string(*name).ok()? == "name" => {
            dex.string(*i).ok().map(|s| s.into_owned())
        }
        _ => None,
    })
}

fn code_present(m: &EncodedMethod) -> bool {
    m.code_off != 0
}

/// `v` as at least four lowercase hex digits, like `{:04x}`.
fn push_hex4(out: &mut String, v: u32) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digits = ((32 - v.leading_zeros()).div_ceil(4)).max(4) as usize;
    let mut buf = [0u8; 8];
    for (k, b) in buf[..digits].iter_mut().enumerate() {
        *b = HEX[((v >> (4 * (digits - 1 - k))) & 0xf) as usize];
    }
    // SAFETY: only ASCII hex digits were written.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[..digits]) });
}

/// `v` in lowercase hex without padding, like `{:x}`.
fn push_hex(out: &mut String, v: u64) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digits = ((64 - v.leading_zeros()).div_ceil(4)).max(1) as usize;
    let mut buf = [0u8; 16];
    for (k, b) in buf[..digits].iter_mut().enumerate() {
        *b = HEX[((v >> (4 * (digits - 1 - k))) & 0xf) as usize];
    }
    // SAFETY: only ASCII hex digits were written.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[..digits]) });
}

/// `v` in decimal, like `{}`.
fn push_dec(out: &mut String, mut v: u64) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    // SAFETY: only ASCII digits were written.
    out.push_str(unsafe { std::str::from_utf8_unchecked(&buf[i..]) });
}

#[cfg(test)]
mod default_tests {
    use super::{assign_defaults, converts, targets};
    use crate::dex::value::EncodedValue as V;
    use crate::members::ValueType;

    fn exact(t: &'static str) -> ValueType<'static> {
        ValueType::Exact(t.into())
    }

    fn vt(v: &V) -> ValueType<'static> {
        match v {
            V::String(_) => exact("java.lang.String"),
            V::Boolean(_) => exact("boolean"),
            V::Null => ValueType::Null,
            _ => ValueType::Unknown,
        }
    }

    /// Where the values go among methods of these return types, by return type.
    fn place<'a>(rets: &[&'a str], values: &[V]) -> Vec<Option<&'a str>> {
        let cands: Vec<(&str, u32)> = rets.iter().zip(0..).map(|(&r, i)| (r, i)).collect();
        // As `Ctx::value_type`: an array has its first element's type, if that has one
        // (scalars as `vt`, so enums, classes and annotations are of no known type here).
        fn tag(v: &V) -> ValueType<'static> {
            match v {
                V::Byte(_) => exact("byte"),
                V::Short(_) => exact("short"),
                V::Char(_) => exact("char"),
                V::Int(_) => exact("int"),
                V::Long(_) => exact("long"),
                V::Float(_) => exact("float"),
                V::Double(_) => exact("double"),
                V::Array(x) => match x.first().map(tag) {
                    Some(ValueType::Exact(t)) => ValueType::Exact(format!("{t}[]").into()),
                    _ => ValueType::Array,
                },
                v => vt(v),
            }
        }
        assign_defaults(
            cands,
            values.len(),
            |i, r| tag(&values[i]).accepts(r),
            |i, r| converts(&values[i], r, &vt),
            |i| targets(&values[i], &vt),
        )
        .into_iter()
        .map(|m| m.map(|m| rets[m as usize]))
        .collect()
    }

    #[test]
    fn defaults_go_to_the_methods_that_hold_them() {
        let rets = ["long", "int", "java.lang.String"];
        assert_eq!(place(&rets, &[V::Long(1)]), [Some("long")]);
        // Nothing fits or converts: the first by return type.
        assert_eq!(place(&rets, &[V::Boolean(true)]), [Some("int")]);
        assert_eq!(place(&rets, &[V::Null]), [Some("java.lang.String")]);
        // Several int literals: one each, in order.
        assert_eq!(
            place(
                &["short", "long", "int"],
                &[V::Int(8), V::Int(9), V::Int(7)]
            ),
            [Some("int"), Some("long"), Some("short")]
        );
        // Review 19 G1: an int literal first, then an exact `int[]`.
        let pair = [V::Int(7), V::Array(vec![V::Int(1), V::Int(2)])];
        assert_eq!(
            place(&["long", "int[]"], &pair),
            [Some("long"), Some("int[]")]
        );
        // Review 20 K1, K1r, K7: an int that fits no byte or char goes to `int`.
        for v in [[V::Int(5), V::Int(300)], [V::Int(300), V::Int(5)]] {
            let want = if matches!(v[0], V::Int(5)) {
                ["byte", "int"]
            } else {
                ["int", "byte"]
            };
            assert_eq!(place(&["byte", "int"], &v), want.map(Some));
        }
        assert_eq!(
            place(&["char", "int"], &[V::Int(65), V::Int(70000)]),
            [Some("char"), Some("int")]
        );
        // K6: -1 is no char.
        assert_eq!(place(&["char", "short"], &[V::Int(-1)]), [Some("short")]);
        // K2: the long goes to `double`, the int to `int[]`.
        assert_eq!(
            place(&["int[]", "double"], &[V::Int(7), V::Long(9)]),
            [Some("int[]"), Some("double")]
        );
        // K3, K4, K5: byte to short, an int array to long[], a char to byte.
        assert_eq!(place(&["boolean", "short"], &[V::Byte(5)]), [Some("short")]);
        let ints = V::Array(vec![V::Int(1), V::Int(2)]);
        assert_eq!(place(&["boolean", "long[]"], &[ints]), [Some("long[]")]);
        assert_eq!(place(&["boolean", "byte"], &[V::Char(97)]), [Some("byte")]);
        // More values than methods.
        assert_eq!(
            place(&["int"], &[V::Int(1), V::Int(2)]),
            [Some("int"), None]
        );
        // Values of their own types stay on them when nothing needs the room.
        assert_eq!(
            place(&["int", "long"], &[V::Int(5), V::Long(7)]),
            [Some("int"), Some("long")]
        );
        // Exact values move only as far as needed (review 22 N41): five stay on their types.
        assert_eq!(
            place(
                &["byte", "double", "float", "int", "long", "short"],
                &[
                    V::Byte(1),
                    V::Double(1.0),
                    V::Float(1.0),
                    V::Long(1),
                    V::Int(5),
                    V::Int(70000)
                ]
            ),
            ["byte", "double", "float", "long", "short", "int"].map(Some)
        );
        // Past the limit, a null on `int[]` moves to make room (review 22 N39).
        let many: Vec<String> = (0..70).map(|k| format!("p.T{k:02}")).collect();
        let mut rets: Vec<&str> = many.iter().map(String::as_str).collect();
        rets.push("int[]");
        let mut values = vec![V::Null; 70];
        values.push(V::Int(1));
        let got = place(&rets, &values);
        assert_eq!(got[70], Some("int[]"));
        assert!(
            got[..70]
                .iter()
                .all(|r| r.is_some_and(|r| r.starts_with("p.T")))
        );
        // An array of a value of no known type takes no method either (review 26 N56).
        // Only this small case pins the guard in `targets`; above the limit such a value
        // gets no edges with or without it, and the case below checks the result only.
        let mt = || V::Array(vec![V::MethodType(0)]);
        assert_eq!(
            place(&["int[]"], &[mt(), V::Array(vec![V::Int(1)])]),
            [None, Some("int[]")]
        );
        let mut rets: Vec<&str> = many.iter().map(String::as_str).take(69).collect();
        rets.push("int[]");
        let mut values: Vec<V> = (0..70).map(|_| mt()).collect();
        values.push(V::Array(vec![V::Int(1)]));
        let got = place(&rets, &values);
        assert_eq!(got[70], Some("int[]"));
        assert!(got[..70].iter().all(|r| r != &Some("int[]")));
        // `{null}` takes no method from a value that compiles (review 24 N48).
        assert_eq!(
            place(
                &["int", "java.lang.String[]"],
                &[V::Array(vec![V::Null]), V::Array(vec![])]
            ),
            [Some("int"), Some("java.lang.String[]")]
        );
        // Past the limit, nulls never go to `void` (review 23 N43).
        let mut rets: Vec<&str> = many.iter().map(String::as_str).collect();
        rets.truncate(69);
        rets.extend(["void", "z.Z"]);
        let got = place(&rets, &vec![V::Null; 70]);
        assert!(got.iter().all(|r| r.is_some_and(|r| r != "void")));
        // `targets` covers every type `converts` takes, arrays of arrays too (N40).
        let one = V::Array(vec![V::Int(1)]);
        assert!(converts(&one, "int[][]", &vt));
        assert!(
            matches!(targets(&one, &vt), super::Targets::Types(t) if t.iter().any(|t| t == "int[][]"))
        );
        // Above MATCH_LIMIT the values still go by type (review 21 N35).
        let many: Vec<String> = (0..70).map(|k| format!("p.T{k:02}")).collect();
        let mut rets: Vec<&str> = many.iter().map(String::as_str).collect();
        rets.extend(["long", "int[]", "short"]);
        let mut values = vec![V::Null; 70];
        values.extend([V::Int(300), V::Array(vec![V::Int(1)]), V::Long(2)]);
        let got = place(&rets, &values);
        assert_eq!(&got[70..], [Some("short"), Some("int[]"), Some("long")]);
        assert!(
            got[..70]
                .iter()
                .all(|r| r.is_some_and(|r| r.starts_with("p.T")))
        );
        assert!(!converts(&V::Long(1), "int", &vt));
        assert!(!converts(&V::Int(1), "int[][]", &vt));
        assert!(converts(&V::String(0), "java.lang.String[]", &vt));
        assert!(!converts(&V::Array(vec![V::Int(128)]), "byte[]", &vt));
        assert!(!ValueType::Null.accepts("void"));
        assert!(ValueType::Array.accepts("int[][]"));
    }
}

#[cfg(test)]
mod comment_tests {
    use super::{comment_escaped, comment_text};

    #[test]
    fn comment_text_cannot_end_comment_or_line() {
        assert_eq!(comment_text("A.java"), "A.java");
        assert_eq!(comment_text("*/ class X {} /*"), r"*\/ class X {} /*");
        assert_eq!(comment_text("a\r\nb"), r"a\\u000d\\u000ab");
        // javac reads a unicode escape as its character even in a comment: the
        // backslash is doubled.
        assert_eq!(comment_text(r"\u002a/"), r"\\u002a/");
    }

    #[test]
    fn comment_escaped_keeps_escaped_literals() {
        // A literal's escapes (backslashes doubled already) are kept as they are.
        assert_eq!(comment_escaped(r#""a\\u0041\nb""#), r#""a\\u0041\nb""#);
        // A unicode escape (odd run of backslashes) is written with its backslash as
        // `\u005c`: javac reads that as a backslash starting no escape, so the comment
        // shows the text, and a literal holding `\u` (escaped as `\\u`) stays different.
        assert_eq!(comment_escaped(r"x.\u002a/"), r"x.\u005cu002a/");
        assert_eq!(comment_escaped(r#""\u0001""#), r#""\u005cu0001""#);
        assert_eq!(comment_escaped(r#""\\u0001""#), r#""\\u0001""#);
        assert_eq!(comment_escaped(r"\\\u0001"), r"\\\u005cu0001");
        // A control character after an odd run cannot join it into an escape.
        assert_eq!(comment_escaped("a\\\n"), r"a\u005c\u005cu000a");
        assert_eq!(comment_escaped("a\\\\\n"), r"a\\\\u000a");
        // `*/` is broken; a backslash before `/` starts nothing and is kept.
        assert_eq!(comment_escaped("*/"), r"*\/");
        // Escapes of harmless chars stay as the code writes them (review 20 N34).
        assert_eq!(
            comment_escaped(r#""l\u2028\uu0041""#),
            r#""l\u2028\uu0041""#
        );
        assert_eq!(
            comment_escaped(r"\u002f\u005c\u000a\u12"),
            r"\u005cu002f\u005cu005c\u005cu000a\u005cu12"
        );
        assert_eq!(comment_escaped(r"*\/"), r"*\/");
        assert_eq!(comment_escaped("x\ny"), r"x\\u000ay");
        assert_eq!(comment_escaped(r#""*/""#), r#""*\/""#);
    }
}

#[cfg(test)]
mod fast_fmt_tests {
    #[test]
    fn matches_std_formatting() {
        for v in [
            0u32,
            1,
            9,
            10,
            0xf,
            0x10,
            0xfff,
            0x1000,
            0xffff,
            0x10000,
            0xabcdef,
            u32::MAX,
        ] {
            let mut s = String::new();
            super::push_hex4(&mut s, v);
            assert_eq!(s, format!("{v:04x}"));
        }
        for v in [0u64, 1, 0xf, 0x10, 0xabc, 1 << 40, u64::MAX] {
            let mut s = String::new();
            super::push_hex(&mut s, v);
            assert_eq!(s, format!("{v:x}"));
        }
        for v in [-1i32, i32::MIN, 5] {
            let mut s = String::from("0x");
            super::push_hex(&mut s, v as u32 as u64);
            assert_eq!(s, format!("{v:#x}"));
        }
        for v in [0u64, 7, 10, 99, 100, 65535, 1 << 40, u64::MAX] {
            let mut s = String::new();
            super::push_dec(&mut s, v);
            assert_eq!(s, v.to_string());
        }
    }
}

#[cfg(test)]
mod wildcard_tests {
    use super::wildcard_of;

    #[test]
    fn wildcards_of_a_class() {
        let t = |s: &str| crate::signature::parse_method(s).unwrap().args.remove(0);
        assert!(wildcard_of(&t("(Ljava/util/List<-La/B;>;)V"), "a.B"));
        assert!(wildcard_of(&t("(Ljava/util/List<+La/B;>;)V"), "a.B"));
        assert!(wildcard_of(
            &t("(Ljava/util/Map<La/C;Ljava/util/List<-La/B;>;>;)V"),
            "a.B"
        ));
        assert!(wildcard_of(
            &t("(Ljava/util/List<-Ljava/util/List<-La/B;>;>;)V"),
            "a.B"
        ));
        assert!(wildcard_of(&t("(Lx/C<-La/B$c$1;>;)V"), "a.B$c$1"));
        assert!(wildcard_of(&t("([Ljava/util/List<-La/B;>;)V"), "a.B"));
        assert!(wildcard_of(
            &t("(Ljava/util/List<[Ljava/util/List<+La/B;>;>;)V"),
            "a.B"
        ));
        assert!(!wildcard_of(&t("(Ljava/util/List<La/B;>;)V"), "a.B"));
        assert!(!wildcard_of(&t("(Ljava/util/List<-La/C;>;)V"), "a.B"));
        assert!(!wildcard_of(&t("(Ljava/util/List<*>;)V"), "a.B"));
        assert!(!wildcard_of(&t("(TT;)V"), "a.B"));
    }
}
