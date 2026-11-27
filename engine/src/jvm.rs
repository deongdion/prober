//! Java class files (`.class`, in jars and aars): declarations plus a bytecode listing per
//! method, in the same style as the dex fallback output.

use crate::codegen::notes::Note;
use std::{collections::HashMap, fmt::Write};

/// A problem in a class file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClassErrorKind {
    BadMagic,
    Truncated,
    BadConstant,
    /// The class's text grows beyond the class limit.
    OutputLimit,
    /// Class files had written all the text they may.
    TextBudget,
    /// Its members and interfaces name far more text than the file holds (one long
    /// constant named again and again).
    NamesTooLarge,
}

#[derive(Debug, Clone)]
enum Const {
    None,
    Utf8(String),
    Int(i32),
    Float(f32),
    Long(i64),
    Double(f64),
    Class(u16),
    Str(u16),
    Ref {
        kind: u8,
        class: u16,
        nat: u16,
    },
    NameType {
        name: u16,
        desc: u16,
    },
    Handle {
        kind: u8,
        reference: u16,
    },
    MethodType(u16),
    Dynamic {
        bootstrap: u16,
        nat: u16,
    },
    /// Module and package constants (tags 19, 20): no use in code.
    Other,
}

struct R<'a> {
    d: &'a [u8],
    p: usize,
}

type Res<T> = Result<T, ClassErrorKind>;

impl<'a> R<'a> {
    fn u1(&mut self) -> Res<u8> {
        let v = *self.d.get(self.p).ok_or(ClassErrorKind::Truncated)?;
        self.p += 1;
        Ok(v)
    }
    fn u2(&mut self) -> Res<u16> {
        Ok(((self.u1()? as u16) << 8) | self.u1()? as u16)
    }
    fn u4(&mut self) -> Res<u32> {
        Ok(((self.u2()? as u32) << 16) | self.u2()? as u32)
    }
    fn bytes(&mut self, n: usize) -> Res<&'a [u8]> {
        let s = self
            .d
            .get(self.p..self.p.checked_add(n).ok_or(ClassErrorKind::Truncated)?)
            .ok_or(ClassErrorKind::Truncated)?;
        self.p += n;
        Ok(s)
    }
}

struct Attr<'a> {
    name: String,
    data: &'a [u8],
}

struct Member<'a> {
    access: u16,
    name: String,
    desc: String,
    attrs: Vec<Attr<'a>>,
}

pub struct ClassFile<'a> {
    pool: Vec<Const>,
    pub access: u16,
    /// Internal name, `a/b/C$D`.
    pub name: String,
    pub super_name: Option<String>,
    pub interfaces: Vec<String>,
    fields: Vec<Member<'a>>,
    methods: Vec<Member<'a>>,
    attrs: Vec<Attr<'a>>,
    pub major: u16,
}

fn attrs<'a>(r: &mut R<'a>, pool: &[Const]) -> Res<Vec<Attr<'a>>> {
    let n = r.u2()?;
    let mut v = Vec::with_capacity(n as usize);
    for _ in 0..n {
        // Attributes are looked up by short names only: a long one (copied for every
        // attribute naming it) is left empty.
        let name = match pool.get(r.u2()? as usize) {
            Some(Const::Utf8(s)) if s.len() <= 64 => s.clone(),
            _ => String::new(),
        };
        let len = r.u4()? as usize;
        v.push(Attr {
            name,
            data: r.bytes(len)?,
        });
    }
    Ok(v)
}

fn utf8(pool: &[Const], i: u16) -> Option<String> {
    match pool.get(i as usize)? {
        Const::Utf8(s) => Some(s.clone()),
        _ => None,
    }
}

impl<'a> ClassFile<'a> {
    pub fn parse(d: &'a [u8]) -> Result<ClassFile<'a>, ClassErrorKind> {
        let mut r = R { d, p: 0 };
        if r.u4()? != 0xCAFE_BABE {
            return Err(ClassErrorKind::BadMagic);
        }
        let _minor = r.u2()?;
        let major = r.u2()?;
        let count = r.u2()? as usize;
        let mut pool = vec![Const::None; count.max(1)];
        let mut i = 1;
        while i < count {
            let tag = r.u1()?;
            let c = match tag {
                1 => {
                    let len = r.u2()? as usize;
                    let b = r.bytes(len)?;
                    Const::Utf8(match std::str::from_utf8(b) {
                        Ok(s) if !b.contains(&0xc0) => s.to_string(),
                        _ => String::from_utf16_lossy(&crate::dex::mutf8::to_utf16(b)),
                    })
                }
                3 => Const::Int(r.u4()? as i32),
                4 => Const::Float(f32::from_bits(r.u4()?)),
                5 => Const::Long((((r.u4()? as u64) << 32) | r.u4()? as u64) as i64),
                6 => Const::Double(f64::from_bits(((r.u4()? as u64) << 32) | r.u4()? as u64)),
                7 => Const::Class(r.u2()?),
                8 => Const::Str(r.u2()?),
                9..=11 => Const::Ref {
                    kind: tag,
                    class: r.u2()?,
                    nat: r.u2()?,
                },
                12 => Const::NameType {
                    name: r.u2()?,
                    desc: r.u2()?,
                },
                15 => Const::Handle {
                    kind: r.u1()?,
                    reference: r.u2()?,
                },
                16 => Const::MethodType(r.u2()?),
                17 | 18 => Const::Dynamic {
                    bootstrap: r.u2()?,
                    nat: r.u2()?,
                },
                19 | 20 => {
                    r.u2()?;
                    Const::Other
                }
                _ => return Err(ClassErrorKind::BadConstant),
            };
            let wide = matches!(c, Const::Long(_) | Const::Double(_));
            pool[i] = c;
            i += if wide { 2 } else { 1 };
        }
        let access = r.u2()?;
        let this = r.u2()?;
        let sup = r.u2()?;
        let mut cf = ClassFile {
            access,
            name: String::new(),
            super_name: None,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            attrs: Vec::new(),
            major,
            pool,
        };
        cf.name = cf
            .class_name(this)
            .unwrap_or_else(|| format!("class@{this}"));
        cf.super_name = (sup != 0).then(|| cf.class_name(sup)).flatten();
        // Names are copied for every use: their total is bounded by the file's size.
        let most = d.len().saturating_mul(16).saturating_add(1 << 20);
        let mut copied = 0usize;
        let mut count = |s: &str| -> Result<(), ClassErrorKind> {
            copied += s.len();
            if copied > most {
                return Err(ClassErrorKind::NamesTooLarge);
            }
            Ok(())
        };
        let n = r.u2()?;
        for _ in 0..n {
            let i = r.u2()?;
            let name = cf.class_name(i).unwrap_or_else(|| format!("class@{i}"));
            count(&name)?;
            cf.interfaces.push(name);
        }
        for k in 0..2 {
            let n = r.u2()?;
            for _ in 0..n {
                let access = r.u2()?;
                let name = utf8(&cf.pool, r.u2()?).unwrap_or_default();
                let desc = utf8(&cf.pool, r.u2()?).unwrap_or_default();
                count(&name)?;
                count(&desc)?;
                let a = attrs(&mut r, &cf.pool)?;
                let m = Member {
                    access,
                    name,
                    desc,
                    attrs: a,
                };
                if k == 0 {
                    cf.fields.push(m);
                } else {
                    cf.methods.push(m);
                }
            }
        }
        cf.attrs = attrs(&mut r, &cf.pool)?;
        Ok(cf)
    }

    fn class_name(&self, i: u16) -> Option<String> {
        match self.pool.get(i as usize)? {
            Const::Class(n) => utf8(&self.pool, *n),
            _ => None,
        }
    }

    fn attr(list: &[Attr<'a>], name: &str) -> Option<&'a [u8]> {
        list.iter().find(|a| a.name == name).map(|a| a.data)
    }

    /// Outer class (internal name) and simple name if this is a member class, from the
    /// `InnerClasses` attribute.
    pub fn outer(&self) -> Option<(String, String)> {
        let d = Self::attr(&self.attrs, "InnerClasses")?;
        let mut r = R { d, p: 0 };
        let n = r.u2().ok()?;
        for _ in 0..n {
            let (inner, outer, name, _flags) =
                (r.u2().ok()?, r.u2().ok()?, r.u2().ok()?, r.u2().ok()?);
            if self.class_name(inner).as_deref() == Some(&self.name) && outer != 0 {
                return Some((
                    self.class_name(outer)?,
                    utf8(&self.pool, name).unwrap_or_default(),
                ));
            }
        }
        None
    }

    /// Flags from the `InnerClasses` entry of this class, which hold `static` and
    /// `private`/`protected` of member classes.
    fn inner_flags(&self) -> Option<u16> {
        let d = Self::attr(&self.attrs, "InnerClasses")?;
        let mut r = R { d, p: 0 };
        let n = r.u2().ok()?;
        for _ in 0..n {
            let (inner, _outer, _name, flags) =
                (r.u2().ok()?, r.u2().ok()?, r.u2().ok()?, r.u2().ok()?);
            if self.class_name(inner).as_deref() == Some(&self.name) {
                return Some(flags);
            }
        }
        None
    }

    /// True if constant `i` is one a `ConstantValue` may name: a number or a string.
    fn is_literal(&self, i: u16) -> bool {
        matches!(
            self.pool.get(i as usize),
            Some(
                Const::Int(_) | Const::Float(_) | Const::Long(_) | Const::Double(_) | Const::Str(_)
            )
        )
    }

    fn const_text(&self, i: u16) -> String {
        match self.pool.get(i as usize) {
            Some(Const::Int(v)) => v.to_string(),
            Some(Const::Float(v)) => java_float(*v as f64, true),
            Some(Const::Long(v)) => format!("{v}L"),
            Some(Const::Double(v)) => java_float(*v, false),
            Some(Const::Str(s)) => {
                let mut o = String::new();
                let text = utf8(&self.pool, *s).unwrap_or_default();
                let units: Vec<u16> = text.encode_utf16().collect();
                crate::codegen::escape_java_string(&mut o, &units);
                o
            }
            Some(Const::Class(_)) => {
                // Array classes are named by descriptor: `[I` is `int[].class`.
                let n = self.class_name(i).unwrap_or_default();
                let t = if n.starts_with('[') {
                    desc_type(&n)
                } else {
                    java_name(&n)
                };
                format!("{t}.class")
            }
            Some(Const::MethodType(d)) => {
                format!(
                    "MethodType{}",
                    method_desc(&utf8(&self.pool, *d).unwrap_or_default())
                )
            }
            Some(Const::Handle { kind, reference }) => {
                format!(
                    "{}@{}",
                    HANDLE_KINDS.get(*kind as usize).unwrap_or(&"?"),
                    self.ref_text(*reference)
                )
            }
            Some(Const::Dynamic { bootstrap, nat, .. }) => {
                let (n, d) = self.nat(*nat);
                format!(
                    "dynamic#{bootstrap}:{}:{}",
                    crate::rename::code_ident(&n),
                    // invokedynamic names a method descriptor, a dynamic constant a field's.
                    if d.starts_with('(') {
                        method_desc(&d)
                    } else {
                        desc_type(&d)
                    }
                )
            }
            _ => format!("#{i}"),
        }
    }

    fn nat(&self, i: u16) -> (String, String) {
        match self.pool.get(i as usize) {
            Some(Const::NameType { name, desc }) => (
                utf8(&self.pool, *name).unwrap_or_default(),
                utf8(&self.pool, *desc).unwrap_or_default(),
            ),
            _ => (format!("#{i}"), String::new()),
        }
    }

    /// `a.B.name:type` for fields, `a.B.name(args):ret` for methods.
    fn ref_text(&self, i: u16) -> String {
        match self.pool.get(i as usize) {
            Some(Const::Ref { kind, class, nat }) => {
                let owner = java_name(&self.class_name(*class).unwrap_or_default());
                let (n, d) = self.nat(*nat);
                let n = crate::rename::code_ident(&n);
                if *kind == 9 {
                    format!("{owner}.{n}:{}", desc_type(&d))
                } else {
                    format!("{owner}.{n}{}", method_desc(&d))
                }
            }
            _ => format!("#{i}"),
        }
    }
}

const HANDLE_KINDS: [&str; 10] = [
    "?",
    "getField",
    "getStatic",
    "putField",
    "putStatic",
    "invokeVirtual",
    "invokeStatic",
    "invokeSpecial",
    "newInvokeSpecial",
    "invokeInterface",
];

/// `a/b/C$D` -> `a.b.C$D`.
/// Internal class name to a Java one; characters that are no part of a name (class files
/// allow spaces, braces and line breaks in names) are written as `_`.
pub fn java_name(internal: &str) -> String {
    internal
        .split('/')
        .map(crate::rename::code_ident)
        .collect::<Vec<_>>()
        .join(".")
}

/// Field descriptor to a Java type.
pub fn desc_type(d: &str) -> String {
    let dims = d.bytes().take_while(|&b| b == b'[').count();
    let base = &d[dims..];
    let t = match base.as_bytes().first() {
        Some(b'Z') => "boolean".to_string(),
        Some(b'B') => "byte".into(),
        Some(b'C') => "char".into(),
        Some(b'S') => "short".into(),
        Some(b'I') => "int".into(),
        Some(b'J') => "long".into(),
        Some(b'F') => "float".into(),
        Some(b'D') => "double".into(),
        Some(b'V') => "void".into(),
        Some(b'L') => java_name(base.trim_start_matches('L').trim_end_matches(';')),
        _ => crate::rename::code_ident(base).into_owned(),
    };
    format!("{t}{}", "[]".repeat(dims))
}

/// Splits a method descriptor into parameter descriptors and the return descriptor.
fn split_method(d: &str) -> (Vec<String>, String) {
    let mut params = Vec::new();
    let Some(inner) = d.strip_prefix('(') else {
        return (params, d.to_string());
    };
    let Some((args, ret)) = inner.split_once(')') else {
        return (params, d.to_string());
    };
    let b = args.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i] == b'[' {
            i += 1;
        }
        if i < b.len() && b[i] == b'L' {
            while i < b.len() && b[i] != b';' {
                i += 1;
            }
            i += 1;
        } else {
            // One character; a malformed descriptor may hold a non-ASCII one.
            i += args[i.min(args.len())..]
                .chars()
                .next()
                .map_or(1, char::len_utf8);
        }
        params.push(
            args.get(start..i.min(args.len()))
                .unwrap_or_default()
                .to_string(),
        );
    }
    (params, ret.to_string())
}

fn method_desc(d: &str) -> String {
    let (p, r) = split_method(d);
    format!(
        "({}):{}",
        p.iter()
            .map(|t| desc_type(t))
            .collect::<Vec<_>>()
            .join(", "),
        desc_type(&r)
    )
}

fn java_float(v: f64, float: bool) -> String {
    let suffix = if float { "f" } else { "" };
    if v.is_nan() {
        return format!("{}.NaN", if float { "Float" } else { "Double" });
    }
    if v.is_infinite() {
        let s = if v > 0.0 { "POSITIVE" } else { "NEGATIVE" };
        return format!("{}.{s}_INFINITY", if float { "Float" } else { "Double" });
    }
    let mut s = if float {
        format!("{}", v as f32)
    } else {
        format!("{v}")
    };
    if !s.contains(['.', 'e', 'E']) {
        s.push_str(".0");
    }
    format!("{s}{suffix}")
}

/// Access modifiers for a class (`class`), field or method, in Java order.
fn modifiers(acc: u16, kind: u8) -> String {
    let mut m = Vec::new();
    if acc & 0x0001 != 0 {
        m.push("public");
    }
    if acc & 0x0004 != 0 {
        m.push("protected");
    }
    if acc & 0x0002 != 0 {
        m.push("private");
    }
    // Interfaces are implicitly abstract.
    if acc & 0x0400 != 0 && !(kind == 0 && acc & 0x0200 != 0) {
        m.push("abstract");
    }
    if acc & 0x0008 != 0 {
        m.push("static");
    }
    if acc & 0x0010 != 0 && !(kind == 0 && acc & 0x4000 != 0) {
        m.push("final");
    }
    match kind {
        1 => {
            if acc & 0x0040 != 0 {
                m.push("volatile");
            }
            if acc & 0x0080 != 0 {
                m.push("transient");
            }
        }
        2 => {
            if acc & 0x0020 != 0 {
                m.push("synchronized");
            }
            if acc & 0x0100 != 0 {
                m.push("native");
            }
            if acc & 0x0800 != 0 {
                m.push("strictfp");
            }
        }
        _ => {}
    }
    let mut s = m.join(" ");
    let mut extra = Vec::new();
    if acc & 0x1000 != 0 {
        extra.push("synthetic");
    }
    if kind == 2 && acc & 0x0040 != 0 {
        extra.push("bridge");
    }
    if kind == 2 && acc & 0x0080 != 0 {
        extra.push("varargs");
    }
    if !extra.is_empty() {
        s = format!("{} {s}", Note::Flags(&extra.join(" ")));
    }
    if !s.is_empty() {
        s.push(' ');
    }
    s
}

/// JVM opcode names, by opcode; operand layout is handled in [`write_code`].
const OPS: [&str; 202] = [
    "nop",
    "aconst_null",
    "iconst_m1",
    "iconst_0",
    "iconst_1",
    "iconst_2",
    "iconst_3",
    "iconst_4",
    "iconst_5",
    "lconst_0",
    "lconst_1",
    "fconst_0",
    "fconst_1",
    "fconst_2",
    "dconst_0",
    "dconst_1",
    "bipush",
    "sipush",
    "ldc",
    "ldc_w",
    "ldc2_w",
    "iload",
    "lload",
    "fload",
    "dload",
    "aload",
    "iload_0",
    "iload_1",
    "iload_2",
    "iload_3",
    "lload_0",
    "lload_1",
    "lload_2",
    "lload_3",
    "fload_0",
    "fload_1",
    "fload_2",
    "fload_3",
    "dload_0",
    "dload_1",
    "dload_2",
    "dload_3",
    "aload_0",
    "aload_1",
    "aload_2",
    "aload_3",
    "iaload",
    "laload",
    "faload",
    "daload",
    "aaload",
    "baload",
    "caload",
    "saload",
    "istore",
    "lstore",
    "fstore",
    "dstore",
    "astore",
    "istore_0",
    "istore_1",
    "istore_2",
    "istore_3",
    "lstore_0",
    "lstore_1",
    "lstore_2",
    "lstore_3",
    "fstore_0",
    "fstore_1",
    "fstore_2",
    "fstore_3",
    "dstore_0",
    "dstore_1",
    "dstore_2",
    "dstore_3",
    "astore_0",
    "astore_1",
    "astore_2",
    "astore_3",
    "iastore",
    "lastore",
    "fastore",
    "dastore",
    "aastore",
    "bastore",
    "castore",
    "sastore",
    "pop",
    "pop2",
    "dup",
    "dup_x1",
    "dup_x2",
    "dup2",
    "dup2_x1",
    "dup2_x2",
    "swap",
    "iadd",
    "ladd",
    "fadd",
    "dadd",
    "isub",
    "lsub",
    "fsub",
    "dsub",
    "imul",
    "lmul",
    "fmul",
    "dmul",
    "idiv",
    "ldiv",
    "fdiv",
    "ddiv",
    "irem",
    "lrem",
    "frem",
    "drem",
    "ineg",
    "lneg",
    "fneg",
    "dneg",
    "ishl",
    "lshl",
    "ishr",
    "lshr",
    "iushr",
    "lushr",
    "iand",
    "land",
    "ior",
    "lor",
    "ixor",
    "lxor",
    "iinc",
    "i2l",
    "i2f",
    "i2d",
    "l2i",
    "l2f",
    "l2d",
    "f2i",
    "f2l",
    "f2d",
    "d2i",
    "d2l",
    "d2f",
    "i2b",
    "i2c",
    "i2s",
    "lcmp",
    "fcmpl",
    "fcmpg",
    "dcmpl",
    "dcmpg",
    "ifeq",
    "ifne",
    "iflt",
    "ifge",
    "ifgt",
    "ifle",
    "if_icmpeq",
    "if_icmpne",
    "if_icmplt",
    "if_icmpge",
    "if_icmpgt",
    "if_icmple",
    "if_acmpeq",
    "if_acmpne",
    "goto",
    "jsr",
    "ret",
    "tableswitch",
    "lookupswitch",
    "ireturn",
    "lreturn",
    "freturn",
    "dreturn",
    "areturn",
    "return",
    "getstatic",
    "putstatic",
    "getfield",
    "putfield",
    "invokevirtual",
    "invokespecial",
    "invokestatic",
    "invokeinterface",
    "invokedynamic",
    "new",
    "newarray",
    "anewarray",
    "arraylength",
    "athrow",
    "checkcast",
    "instanceof",
    "monitorenter",
    "monitorexit",
    "wide",
    "multianewarray",
    "ifnull",
    "ifnonnull",
    "goto_w",
    "jsr_w",
];

const NEWARRAY: [&str; 12] = [
    "?", "?", "?", "?", "boolean", "char", "float", "double", "byte", "short", "int", "long",
];

/// Writes the code of a method; past `room` bytes of text the rest is left out.
fn write_code(cf: &ClassFile, code: &[u8], room: usize, out: &mut String) -> Res<()> {
    let mut r = R { d: code, p: 0 };
    let max_stack = r.u2()?;
    let max_locals = r.u2()?;
    let len = r.u4()? as usize;
    let bc = r.bytes(len)?;
    let _ = writeln!(out, "        {}", Note::MaxStack(&max_stack, &max_locals));
    // Line numbers and local variables from the code's own attributes.
    let ex_n = r.u2()?;
    let mut handlers = Vec::new();
    for _ in 0..ex_n {
        let (s, e, h, t) = (r.u2()?, r.u2()?, r.u2()?, r.u2()?);
        handlers.push((s, e, h, t));
    }
    let code_attrs = attrs(&mut r, &cf.pool)?;
    let mut lines: HashMap<u32, u16> = HashMap::new();
    for a in code_attrs.iter().filter(|a| a.name == "LineNumberTable") {
        let mut lr = R { d: a.data, p: 0 };
        let n = lr.u2()?;
        for _ in 0..n {
            let (pc, line) = (lr.u2()?, lr.u2()?);
            lines.entry(pc as u32).or_insert(line);
        }
    }
    let mut locals: Vec<(u32, String)> = Vec::new();
    for a in code_attrs.iter().filter(|a| a.name == "LocalVariableTable") {
        let mut lr = R { d: a.data, p: 0 };
        let n = lr.u2()?;
        for _ in 0..n {
            let (pc, _len, name, desc, idx) = (lr.u2()?, lr.u2()?, lr.u2()?, lr.u2()?, lr.u2()?);
            locals.push((
                pc as u32,
                format!(
                    "local {idx}: {} {}",
                    desc_type(&utf8(&cf.pool, desc).unwrap_or_default()),
                    utf8(&cf.pool, name).unwrap_or_default()
                ),
            ));
        }
    }
    locals.sort();
    let mut li = 0;

    let mut b = R { d: bc, p: 0 };
    while b.p < bc.len() {
        if out.len() > room {
            let _ = writeln!(out, "        {}", Note::CodeBeyondLimit);
            return Ok(());
        }
        let pc = b.p as u32;
        if let Some(line) = lines.get(&pc) {
            let _ = writeln!(out, "        {}", Note::Line(line));
        }
        while li < locals.len() && locals[li].0 <= pc {
            let _ = writeln!(
                out,
                "        {}",
                Note::LineText(&crate::codegen::fallback::comment_text(&locals[li].1))
            );
            li += 1;
        }
        let op = b.u1()?;
        let name = OPS.get(op as usize).copied().unwrap_or("unknown");
        let _ = write!(out, "        {pc:04x}: {name}");
        let rel = |o: i32| (pc as i64 + o as i64) as u32;
        match op {
            0x10 => {
                let _ = write!(out, " {}", b.u1()? as i8);
            }
            0x11 => {
                let _ = write!(out, " {}", b.u2()? as i16);
            }
            0x12 => {
                let i = b.u1()? as u16;
                let _ = write!(out, " {}", cf.const_text(i));
            }
            0x13 | 0x14 => {
                let i = b.u2()?;
                let _ = write!(out, " {}", cf.const_text(i));
            }
            0x15..=0x19 | 0x36..=0x3a | 0xa9 => {
                let _ = write!(out, " {}", b.u1()?);
            }
            0x84 => {
                let (i, c) = (b.u1()?, b.u1()? as i8);
                let _ = write!(out, " {i}, {c}");
            }
            0x99..=0xa8 | 0xc6 | 0xc7 => {
                let o = b.u2()? as i16 as i32;
                let _ = write!(out, " {:04x}", rel(o));
            }
            0xc8 | 0xc9 => {
                let o = b.u4()? as i32;
                let _ = write!(out, " {:04x}", rel(o));
            }
            0xaa | 0xab => {
                // Operands start at the next 4-byte boundary of the code.
                while !b.p.is_multiple_of(4) {
                    b.u1()?;
                }
                let default = b.u4()? as i32;
                out.push_str(" {");
                if op == 0xaa {
                    let low = b.u4()? as i32;
                    let high = b.u4()? as i32;
                    let n = high as i64 - low as i64 + 1;
                    // More cases than the code could hold: the rest is not instructions.
                    if !(0..=1 << 16).contains(&n) {
                        return Err(ClassErrorKind::Truncated);
                    }
                    for k in 0..n {
                        let o = b.u4()? as i32;
                        let _ = write!(out, " {} -> {:04x},", low as i64 + k, rel(o));
                    }
                } else {
                    let n = b.u4()? as i32;
                    if !(0..=1 << 16).contains(&n) {
                        return Err(ClassErrorKind::Truncated);
                    }
                    for _ in 0..n {
                        let (k, o) = (b.u4()? as i32, b.u4()? as i32);
                        let _ = write!(out, " {k} -> {:04x},", rel(o));
                    }
                }
                let _ = write!(out, " default -> {:04x} }}", rel(default));
            }
            0xb2..=0xb8 => {
                let i = b.u2()?;
                let _ = write!(out, " {}", cf.ref_text(i));
            }
            0xb9 => {
                let i = b.u2()?;
                let (_count, _zero) = (b.u1()?, b.u1()?);
                let _ = write!(out, " {}", cf.ref_text(i));
            }
            0xba => {
                let i = b.u2()?;
                b.u2()?;
                let _ = write!(out, " {}", cf.const_text(i));
            }
            0xbb | 0xbd | 0xc0 | 0xc1 => {
                let i = b.u2()?;
                let n = cf.class_name(i).unwrap_or_default();
                let t = if n.starts_with('[') {
                    desc_type(&n)
                } else {
                    java_name(&n)
                };
                let _ = write!(out, " {t}");
            }
            0xbc => {
                let t = b.u1()?;
                let _ = write!(out, " {}", NEWARRAY.get(t as usize).unwrap_or(&"?"));
            }
            0xc5 => {
                let i = b.u2()?;
                let dims = b.u1()?;
                let _ = write!(
                    out,
                    " {}, {dims}",
                    desc_type(&cf.class_name(i).unwrap_or_default())
                );
            }
            0xc4 => {
                let wop = b.u1()?;
                let idx = b.u2()?;
                let _ = write!(out, " {} {idx}", OPS.get(wop as usize).unwrap_or(&"?"));
                if wop == 0x84 {
                    let _ = write!(out, ", {}", b.u2()? as i16);
                }
            }
            _ => {}
        }
        out.push('\n');
    }
    for (s, e, h, t) in handlers {
        if out.len() > room {
            let _ = writeln!(out, "        {}", Note::CodeBeyondLimit);
            return Ok(());
        }
        let ty = if t == 0 {
            "*".to_string()
        } else {
            java_name(&cf.class_name(t).unwrap_or_default())
        };
        let _ = writeln!(out, "        catch {ty} {{{s:04x}..{e:04x}}} -> {h:04x}");
    }
    Ok(())
}

/// Member classes by outer class internal name.
pub type Children<'c, 'a> = HashMap<String, Vec<&'c ClassFile<'a>>>;

/// Renders class `cf` with its member classes nested inside it, as Java-like text;
/// `false` once the text grows past `limit`.
pub fn render(
    cf: &ClassFile,
    children: &Children,
    indent: usize,
    limit: usize,
    method_limit: usize,
    out: &mut String,
) -> bool {
    let pad = "    ".repeat(indent);
    let flags = if indent > 0 {
        cf.inner_flags().unwrap_or(cf.access)
    } else {
        cf.access
    };
    let simple = simple_name(cf);
    if indent == 0
        && let Some((pkg, _)) = java_name(&cf.name).rsplit_once('.')
    {
        let _ = writeln!(out, "package {pkg};\n");
    }
    if let Some(s) = ClassFile::attr(&cf.attrs, "SourceFile")
        .and_then(|d| utf8(&cf.pool, u16::from_be_bytes([*d.first()?, *d.get(1)?])))
    {
        let _ = writeln!(
            out,
            "{pad}{}",
            Note::SourceFile(&crate::codegen::fallback::comment_text(&s))
        );
    }
    if indent == 0 {
        let _ = writeln!(out, "{pad}{}", Note::ClassFileVersion(&cf.major));
    }
    if let Some(sig) = ClassFile::attr(&cf.attrs, "Signature")
        .and_then(|d| utf8(&cf.pool, u16::from_be_bytes([*d.first()?, *d.get(1)?])))
    {
        let _ = writeln!(
            out,
            "{pad}{}",
            Note::Signature(&crate::codegen::fallback::comment_text(&sig))
        );
    }
    let kind = if flags & 0x2000 != 0 {
        "@interface"
    } else if flags & 0x0200 != 0 {
        "interface"
    } else if flags & 0x4000 != 0 {
        "enum"
    } else {
        "class"
    };
    let _ = write!(out, "{pad}{}{kind} {simple}", modifiers(flags & !0x0020, 0));
    if let Some(s) = &cf.super_name
        && s != "java/lang/Object"
        && !(kind == "enum" && s == "java/lang/Enum")
    {
        let _ = write!(out, " extends {}", java_name(s));
    }
    let mut ifaces: Vec<String> = Vec::new();
    let mut len = out.len();
    for i in cf
        .interfaces
        .iter()
        .filter(|i| !(kind == "@interface" && *i == "java/lang/annotation/Annotation"))
    {
        len += i.len() + 2;
        if len > limit {
            return false;
        }
        ifaces.push(java_name(i));
    }
    if !ifaces.is_empty() {
        let kw = if kind == "interface" || kind == "@interface" {
            "extends"
        } else {
            "implements"
        };
        let _ = write!(out, " {kw} {}", ifaces.join(", "));
    }
    out.push_str(" {\n");
    for f in &cf.fields {
        let _ = write!(
            out,
            "{pad}    {}{} {}",
            modifiers(f.access, 1),
            desc_type(&f.desc),
            crate::rename::code_ident(&f.name)
        );
        if let Some(d) = ClassFile::attr(&f.attrs, "ConstantValue")
            && d.len() >= 2
        {
            let i = u16::from_be_bytes([d[0], d[1]]);
            let text = cf.const_text(i);
            if cf.is_literal(i) {
                let _ = write!(out, " = {text}");
            } else {
                // Not a constant a field may hold: shown, not used.
                let _ = write!(
                    out,
                    " {}",
                    Note::ConstantValue(&crate::codegen::fallback::comment_text(&text))
                );
            }
        }
        out.push_str(";\n");
        if out.len() > limit {
            return false;
        }
    }
    for m in &cf.methods {
        out.push('\n');
        if let Some(sig) = ClassFile::attr(&m.attrs, "Signature")
            .and_then(|d| utf8(&cf.pool, u16::from_be_bytes([*d.first()?, *d.get(1)?])))
        {
            let _ = writeln!(
                out,
                "{pad}    {}",
                Note::Signature(&crate::codegen::fallback::comment_text(&sig))
            );
        }
        let (params, ret) = split_method(&m.desc);
        // Parameter names from MethodParameters, when present.
        let mut pnames: Vec<Option<String>> = vec![None; params.len()];
        if let Some(d) = ClassFile::attr(&m.attrs, "MethodParameters") {
            let mut r = R { d, p: 0 };
            // Names only when there is one per parameter of the descriptor.
            if let Ok(n) = r.u1()
                && n as usize == params.len()
            {
                for k in 0..n as usize {
                    let (Ok(name), Ok(_f)) = (r.u2(), r.u2()) else {
                        break;
                    };
                    if let Some(slot) = pnames.get_mut(k) {
                        *slot =
                            utf8(&cf.pool, name).filter(|n| crate::rename::is_valid_identifier(n));
                    }
                }
            }
        }
        let args: Vec<String> = params
            .iter()
            .enumerate()
            .map(|(k, p)| {
                let n = pnames[k].clone().unwrap_or_else(|| format!("p{k}"));
                format!("{} {n}", desc_type(p))
            })
            .collect();
        let head = match &*crate::rename::code_ident(&m.name) {
            "<clinit>" => "static".to_string(),
            "<init>" => format!("{}{simple}({})", modifiers(m.access, 2), args.join(", ")),
            n => format!(
                "{}{} {n}({})",
                modifiers(m.access, 2),
                desc_type(&ret),
                args.join(", ")
            ),
        };
        let _ = write!(out, "{pad}    {head}");
        if let Some(d) = ClassFile::attr(&m.attrs, "Exceptions") {
            let mut r = R { d, p: 0 };
            if let Ok(n) = r.u2() {
                let mut list: Vec<String> = Vec::new();
                let mut len = out.len();
                for i in (0..n).filter_map(|_| r.u2().ok()) {
                    let name = java_name(&cf.class_name(i).unwrap_or_default());
                    len += name.len() + 2;
                    if len > limit {
                        return false;
                    }
                    list.push(name);
                }
                if !list.is_empty() {
                    let _ = write!(out, " throws {}", list.join(", "));
                }
            }
        }
        match ClassFile::attr(&m.attrs, "Code") {
            Some(code) => {
                out.push_str(" {\n");
                let mut body = String::new();
                let room = method_limit.min(limit.saturating_sub(out.len()));
                if let Err(e) = write_code(cf, code, room, &mut body) {
                    let _ = writeln!(body, "        {}", Note::DecodeFailed(&e));
                }
                for line in body.lines() {
                    let _ = writeln!(out, "{pad}{line}");
                }
                let _ = writeln!(out, "{pad}    }}");
            }
            None => out.push_str(";\n"),
        }
        if out.len() > limit {
            return false;
        }
    }
    for n in children.get(&cf.name).map(|v| v.as_slice()).unwrap_or(&[]) {
        out.push('\n');
        if !render(n, children, indent + 1, limit, method_limit, out) {
            return false;
        }
    }
    let _ = writeln!(out, "{pad}}}");
    out.len() <= limit
}

/// One output file per top-level class, and the classes that fail to parse (entry name,
/// error).
pub type Rendered = (Vec<RenderedFile>, Vec<(String, ClassErrorKind)>);

/// A top-level class rendered with the classes nested in it.
pub struct RenderedFile {
    /// Dotted name of the top-level class, as in the input (not as written in code): it
    /// matches dex classes, `--class` and the index.
    pub name: String,
    /// The classes nested in it, at any depth, each after the one it is a member of.
    pub nested: Vec<NestedClass>,
    /// Dotted names of its direct supertypes (superclass first).
    pub supers: Vec<String>,
    pub text: String,
}

/// A class written inside another's file.
pub struct NestedClass {
    /// Dotted binary name (`a.B$C`), as in the input.
    pub name: String,
    /// Name as written in the output: its outer class's, a dot, and its simple name as
    /// its head writes it (an outer class found by `InnerClasses`, not by the name).
    pub display: String,
    /// Dotted names of its direct supertypes (superclass first).
    pub supers: Vec<String>,
    /// Declared `private` (by its `InnerClasses` entry).
    pub private_member: bool,
}

/// Dotted names of a class's direct supertypes (superclass first).
fn supers(cf: &ClassFile<'_>) -> Vec<String> {
    cf.super_name
        .iter()
        .chain(&cf.interfaces)
        .map(|n| n.replace('/', "."))
        .collect()
}

/// The simple name a class's head writes: from `InnerClasses` for a member class, else
/// the last part of its name.
fn simple_name(cf: &ClassFile<'_>) -> String {
    match cf.outer() {
        Some((_, s)) if !s.is_empty() => crate::rename::code_ident(&s).into_owned(),
        _ => java_name(&cf.name)
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_string(),
    }
}

/// Renders every top-level class with its nested ones; each takes its text from `budget`.
pub(crate) fn render_all(
    classes: &[(String, Vec<u8>)],
    texts: &crate::input::TextBudget,
    limits: crate::driver::TextLimits,
) -> Rendered {
    use rayon::prelude::*;
    let mut failed = Vec::new();
    let mut parsed: Vec<ClassFile> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (entry, data) in classes {
        match ClassFile::parse(data) {
            // The first definition of a name wins, as for dex classes.
            Ok(cf) => {
                if seen.insert(cf.name.clone()) {
                    parsed.push(cf);
                }
            }
            Err(e) => failed.push((entry.clone(), e)),
        }
    }
    let names: std::collections::HashSet<&str> = parsed.iter().map(|c| c.name.as_str()).collect();
    let outer_of: HashMap<&str, String> = parsed
        .iter()
        .filter_map(|cf| Some((cf.name.as_str(), cf.outer()?.0)))
        .collect();
    // Nested only if the chain of outer classes ends at a present top-level class within
    // `MAX_NESTING` steps; classes in a cycle or a deeper chain are written on their own.
    const MAX_NESTING: usize = 64;
    let nests = |name: &str| -> bool {
        let mut cur = name;
        for _ in 0..MAX_NESTING {
            match outer_of.get(cur) {
                // Back at the start: a cycle.
                Some(o) if o == name => return false,
                Some(o) if names.contains(o.as_str()) => cur = o.as_str(),
                _ => return cur != name,
            }
        }
        false
    };
    let mut children: Children = HashMap::new();
    let mut tops = Vec::new();
    for cf in &parsed {
        match cf.outer() {
            Some((outer, _)) if names.contains(outer.as_str()) && nests(&cf.name) => {
                children.entry(outer).or_default().push(cf)
            }
            _ => tops.push(cf),
        }
    }
    let rendered: Vec<Result<RenderedFile, (String, ClassErrorKind)>> = tops
        .par_iter()
        .map(|cf| {
            let mut out = String::new();
            // As for dex classes: a small first attempt, then the full limit while failed
            // attempts have budget left; they do not take from the run's budget.
            let left = texts.left();
            let by_budget = left < limits.class;
            let full = limits.class.min(left);
            let mut limit = full.min(256 << 10);
            let spent = || Err((cf.name.clone(), ClassErrorKind::TextBudget));
            loop {
                out.clear();
                if render(cf, &children, 0, limit, limits.method, &mut out) {
                    if !texts.spend(out.len() as u64) {
                        return spent();
                    }
                    break;
                }
                let again = texts.waste(out.len() as u64);
                if limit < full {
                    if !again {
                        return spent();
                    }
                    limit = full;
                    continue;
                }
                if by_budget {
                    return spent();
                }
                return Err((cf.name.clone(), ClassErrorKind::OutputLimit));
            }
            let mut nested = Vec::new();
            let mut stack = vec![(cf.name.as_str(), cf.name.replace('/', "."))];
            while let Some((n, display)) = stack.pop() {
                for c in children.get(n).map(|v| v.as_slice()).unwrap_or(&[]) {
                    let d = format!("{display}.{}", simple_name(c));
                    nested.push(NestedClass {
                        name: c.name.replace('/', "."),
                        display: d.clone(),
                        supers: supers(c),
                        private_member: c.inner_flags().is_some_and(|f| f & 0x0002 != 0),
                    });
                    stack.push((&c.name, d));
                }
            }
            Ok(RenderedFile {
                name: cf.name.replace('/', "."),
                nested,
                supers: supers(cf),
                text: out,
            })
        })
        .collect();
    let mut files = Vec::new();
    for r in rendered {
        match r {
            Ok(f) => files.push(f),
            Err(e) => failed.push(e),
        }
    }
    (files, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invokedynamic_names_a_method_descriptor() {
        // Pool: 1 "accept", 2 "(La/B;)Lc/D;", 3 NameAndType, 4 InvokeDynamic, 5 "T",
        // 6 Class T, 7 "java/lang/Object", 8 Class Object.
        let mut d = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52, 0, 9];
        let utf8 = |d: &mut Vec<u8>, s: &str| {
            d.push(1);
            d.extend_from_slice(&(s.len() as u16).to_be_bytes());
            d.extend_from_slice(s.as_bytes());
        };
        utf8(&mut d, "accept");
        utf8(&mut d, "(La/B;)Lc/D;");
        d.extend_from_slice(&[12, 0, 1, 0, 2]);
        d.extend_from_slice(&[18, 0, 0, 0, 3]);
        utf8(&mut d, "T");
        d.extend_from_slice(&[7, 0, 5]);
        utf8(&mut d, "java/lang/Object");
        d.extend_from_slice(&[7, 0, 7]);
        d.extend_from_slice(&[0, 0x21, 0, 6, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0]);
        let cf = ClassFile::parse(&d).unwrap();
        assert_eq!(cf.const_text(4), "dynamic#0:accept:(a.B):c.D");
    }

    #[test]
    fn descriptors() {
        assert_eq!(desc_type("[[Ljava/lang/String;"), "java.lang.String[][]");
        assert_eq!(method_desc("(IJ[BLa/B;)V"), "(int, long, byte[], a.B):void");
        assert_eq!(java_float(1.0, true), "1.0f");
        assert_eq!(java_float(0.5, false), "0.5");
        // Malformed descriptors with non-ASCII characters split without panicking.
        assert_eq!(split_method("(\u{e9}I)V").0, vec!["\u{e9}", "I"]);
        assert_eq!(split_method("(La/\u{e9})V").0, vec!["La/\u{e9}"]);
    }
}
