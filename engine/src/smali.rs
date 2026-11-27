//! Smali text of a class, as the reference's smali view shows it: each class written as
//! the usual disassembler writes it with its default options (registers of parameters as
//! `pN`, debug info shown, labels named by address, no register analysis).
//!
//! The text is the same, line for line, as that disassembler's (lines end with `\n`
//! here). Where it gives up on a class (a malformed type, a try past the code, a
//! debug item naming no string) this gives an error.

use std::collections::{HashMap, HashSet};

use crate::dex::{
    self, DexFile,
    insn::{Insn, Payload},
    mutf8,
    opcode::{Format, IndexKind},
    reader::Cursor,
    value::EncodedValue,
};
use crate::{Error, Result};

/// The smali of the class defined at `def_idx` in `dex`. Where the disassembler gives up
/// on it, what is written up to there, then `Error generating smali code: ` and why (as
/// the reference shows it, but for the stack trace).
pub fn class(dex: &DexFile, def_idx: u32) -> String {
    let def = match dex.class_def(def_idx) {
        Ok(d) => d,
        Err(e) => return failed(String::new(), &e),
    };
    let mut w = ClassWriter {
        dex,
        def,
        out: Out::default(),
        opcodes: Opcodes::of(dex),
    };
    match w.class() {
        Ok(()) => w.out.s,
        Err(e) => failed(w.out.s, &e),
    }
}

fn failed(mut text: String, e: &Error) -> String {
    text.push_str("Error generating smali code: ");
    match e {
        Error::Disassembly(why) => text.push_str(why),
        e => text.push_str(&e.to_string()),
    }
    text
}

/// An error of the text (what the disassembler would stop on).
fn bad(what: impl Into<String>) -> Error {
    Error::Disassembly(what.into())
}

// ---------------------------------------------------------------------------
// Output: lines indented as the disassembler's writer does (an empty line is left
// empty), and parts commented out (each line then starts with `# `).

#[derive(Default)]
struct Out {
    s: String,
    indent: usize,
    /// What each line starts with before its indent: the indents and `# ` of the
    /// writers a commenting one is over.
    lead: String,
    /// At the start of a line (nothing written on it yet).
    mid: bool,
}

impl Out {
    fn w(&mut self, t: &str) {
        let mut first = true;
        for part in t.split('\n') {
            if !first {
                self.s.push('\n');
                self.mid = false;
            }
            first = false;
            if !part.is_empty() {
                if !self.mid {
                    self.s.push_str(&self.lead);
                    for _ in 0..self.indent {
                        self.s.push(' ');
                    }
                    self.mid = true;
                }
                self.s.push_str(part);
            }
        }
    }

    fn c(&mut self, c: char) {
        let mut b = [0u8; 4];
        self.w(c.encode_utf8(&mut b));
    }

    fn indent(&mut self, n: usize) {
        self.indent += n;
    }

    fn deindent(&mut self, n: usize) {
        self.indent = self.indent.saturating_sub(n);
    }

    /// Runs `f` with what it writes commented out (a writer of its own over this one:
    /// its indent starts at nothing, each of its lines after this one's indent and `# `).
    fn commented<T>(&mut self, f: impl FnOnce(&mut Out) -> T) -> T {
        let lead = self.lead.clone();
        let indent = self.indent;
        let mut l = lead.clone();
        for _ in 0..indent {
            l.push(' ');
        }
        l.push_str("# ");
        self.lead = l;
        self.indent = 0;
        // (Always begun at a line's start, as the disassembler does.)
        let r = f(self);
        self.lead = lead;
        self.indent = indent;
        r
    }

    /// `value` as the disassembler writes an unsigned hex number (no `0x`).
    fn hex(&mut self, value: u64) {
        self.w(&format!("{value:x}"));
    }

    /// A literal: `0x…` or `-0x…`, `L` after one beyond an `int`.
    fn int_or_long(&mut self, v: i64) {
        if v < 0 {
            self.w("-0x");
            self.hex(v.unsigned_abs());
            if v < i64::from(i32::MIN) {
                self.c('L');
            }
        } else {
            self.w("0x");
            self.hex(v as u64);
            if v > i64::from(i32::MAX) {
                self.c('L');
            }
        }
    }

    /// An encoded integral value: `0x…` or `-0x…`, then its suffix.
    fn integral(&mut self, v: i64, suffix: Option<char>) {
        if v < 0 {
            self.w("-0x");
            self.hex(v.unsigned_abs());
        } else {
            self.w("0x");
            self.hex(v as u64);
        }
        if let Some(s) = suffix {
            self.c(s);
        }
    }

    /// A string in quotes (of UTF-16 units, as the reference language's strings are):
    /// printable ASCII as is (`'`, `"`, `\` escaped), `\t` `\n` `\r`, else `\uXXXX`.
    fn quoted(&mut self, units: &[u16]) {
        let mut t = String::with_capacity(units.len() + 2);
        t.push('"');
        for &u in units {
            match u {
                0x20..=0x7e => {
                    let c = char::from(u as u8);
                    if c == '\'' || c == '"' || c == '\\' {
                        t.push('\\');
                    }
                    t.push(c);
                }
                0x09 => t.push_str("\\t"),
                0x0a => t.push_str("\\n"),
                0x0d => t.push_str("\\r"),
                _ => t.push_str(&format!("\\u{u:04x}")),
            }
        }
        t.push('"');
        self.w(&t);
    }

    fn quoted_str(&mut self, s: &str) {
        let units: Vec<u16> = s.encode_utf16().collect();
        self.quoted(&units);
    }

    /// A member's or a package's name: in backquotes when it holds a space separator.
    fn simple(&mut self, name: &str) {
        if name.chars().any(space_separator) {
            self.c('`');
            self.w(name);
            self.c('`');
        } else {
            self.w(name);
        }
    }

    /// A type descriptor (each name of a class's in backquotes when it holds a space
    /// separator). An error when it is no descriptor.
    fn ty(&mut self, desc: &str) -> Result<()> {
        let invalid = || bad(format!("Invalid type string: {desc}"));
        for (i, c) in desc.char_indices() {
            match c {
                '[' => self.c('['),
                'L' => return self.class_name(desc.get(i..).ok_or_else(invalid)?, desc),
                'Z' | 'B' | 'S' | 'C' | 'I' | 'J' | 'F' | 'D' | 'V' => {
                    self.c(c);
                    return if i + 1 == desc.len() {
                        Ok(())
                    } else {
                        Err(invalid())
                    };
                }
                _ => return Err(invalid()),
            }
        }
        Err(invalid())
    }

    fn class_name(&mut self, t: &str, whole: &str) -> Result<()> {
        let invalid = || bad(format!("Invalid type string: {whole}"));
        self.c('L');
        let body = t.get(1..).ok_or_else(invalid)?;
        let mut start = 0;
        for (i, c) in body.char_indices() {
            if c == '/' || c == ';' {
                if i == start {
                    return Err(invalid());
                }
                self.simple(body.get(start..i).ok_or_else(invalid)?);
                self.c(c);
                if c == ';' {
                    return if i + 1 == body.len() {
                        Ok(())
                    } else {
                        Err(invalid())
                    };
                }
                start = i + 1;
            }
        }
        Err(invalid())
    }
}

/// A space separator (Unicode `Zs`), which names are put in backquotes for.
fn space_separator(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200a}' | '\u{202f}' | '\u{205f}' | '\u{3000}'
    )
}

// ---------------------------------------------------------------------------
// Numbers as the reference language's library writes them.

/// The decimal digits the reference library writes a value with (`digits`, no dot or
/// sign, and the power of ten of the first): as few as read back as the value (at
/// least two when one would do), the closest of those, the one ending in an even digit
/// of two as close. `exact(n)` is the value to `n` digits, correctly rounded with ties
/// to even (`{:.*e}`), `reads_back` whether a decimal reads back as the value.
fn digits_of(
    shortest: &str,
    exact: impl Fn(usize) -> String,
    reads_back: impl Fn(&str) -> bool,
) -> (String, i32) {
    let split = |s: &str| -> (String, i32) {
        let (m, x) = s.split_once('e').unwrap_or((s, "0"));
        let d: String = m.chars().filter(char::is_ascii_digit).collect();
        (d, x.parse().unwrap_or(0))
    };
    let (d, x) = split(shortest);
    let n = d.len().max(2);
    let closest = exact(n);
    if !reads_back(&closest) {
        return (d, x);
    }
    let (mut c, cx) = split(&closest);
    while c.len() > 1 && c.ends_with('0') {
        c.pop();
    }
    (c, cx)
}

/// `digits` (power of ten `exp` of the first) as the reference library writes a
/// floating value: plain from 10^-3 up to 10^7, else `d.dddE±n`.
fn java_decimal(neg: bool, digits: &str, exp: i32, plain: bool) -> String {
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    if plain {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            for k in 0..int_len {
                s.push(digits.as_bytes().get(k).map_or('0', |&b| char::from(b)));
            }
            s.push('.');
            match digits.get(int_len..) {
                Some(f) if !f.is_empty() => s.push_str(f),
                _ => s.push('0'),
            }
        } else {
            s.push_str("0.");
            for _ in 0..(-exp - 1) {
                s.push('0');
            }
            s.push_str(digits);
        }
    } else {
        s.push_str(digits.get(..1).unwrap_or("0"));
        s.push('.');
        match digits.get(1..) {
            Some(f) if !f.is_empty() => s.push_str(f),
            _ => s.push('0'),
        }
        s.push('E');
        s.push_str(&exp.to_string());
    }
    s
}

fn java_double(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let a = x.abs();
    let (d, e) = digits_of(
        &format!("{a:e}"),
        |n| format!("{a:.*e}", n - 1),
        |s| s.parse::<f64>().is_ok_and(|v| v == a),
    );
    java_decimal(x < 0.0, &d, e, (1e-3..1e7).contains(&a))
}

fn java_float(x: f32) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let a = x.abs();
    let (d, e) = digits_of(
        &format!("{a:e}"),
        |n| format!("{a:.*e}", n - 1),
        |s| s.parse::<f32>().is_ok_and(|v| v == a),
    );
    java_decimal(x < 0.0, &d, e, (1e-3..1e7).contains(&a))
}

/// A value as the library's `0.####################E0` format writes it.
fn sci(neg: bool, digits: &str, exp: i32) -> String {
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(digits.get(..1).unwrap_or("0"));
    if let Some(f) = digits.get(1..).filter(|f| !f.is_empty()) {
        s.push('.');
        s.push_str(f);
    }
    s.push('E');
    s.push_str(&exp.to_string());
    s
}

fn sci_long(v: i64) -> String {
    let mut d = v.unsigned_abs().to_string();
    let exp = d.len() as i32 - 1;
    while d.len() > 1 && d.ends_with('0') {
        d.pop();
    }
    sci(v < 0, &d, exp)
}

fn sci_double(x: f64) -> String {
    if x == 0.0 {
        return sci(x.is_sign_negative(), "0", 0);
    }
    let e = format!("{:e}", x.abs());
    let (m, p) = e.split_once('e').unwrap_or((&e, "0"));
    let mut d: String = m.chars().filter(char::is_ascii_digit).collect();
    while d.len() > 1 && d.ends_with('0') {
        d.pop();
    }
    sci(x < 0.0, &d, p.parse().unwrap_or(0))
}

/// Whether the value written as a float or double is shorter than as an integer (the
/// disassembler's guess that a constant is one), with `000…` and `999…` runs cut.
fn shorter(as_int: &str, as_float: &str) -> bool {
    let find = |s: &str, p: &str| s.find(p).map_or(-1, |i| i as i64);
    let dp = find(as_float, ".");
    let ex = find(as_float, "E");
    let cut = |at: i64| -> String {
        let (a, b) = (at as usize, ex.max(0) as usize);
        format!(
            "{}{}",
            as_float.get(..a).unwrap_or(""),
            as_float.get(b..).unwrap_or("")
        )
    };
    let zeros = find(as_float, "000");
    let f = if zeros > dp && zeros < ex {
        cut(zeros)
    } else {
        let nines = find(as_float, "999");
        if nines > dp && nines < ex {
            cut(nines)
        } else {
            as_float.to_string()
        }
    };
    f.len() < as_int.len()
}

const FLOAT_NAN: u32 = 0x7fc0_0000;
const FLOAT_MAX: u32 = 0x7f7f_ffff;
const FLOAT_PI: u32 = 0x4049_0fdb;
const FLOAT_E: u32 = 0x402d_f854;
const DOUBLE_NAN: u64 = 0x7ff8_0000_0000_0000;
const DOUBLE_MAX: u64 = 0x7fef_ffff_ffff_ffff;
const DOUBLE_PI: u64 = 0x4009_21fb_5444_2d18;
const DOUBLE_E: u64 = 0x4005_bf0a_8b14_5769;

fn likely_float(v: i32) -> bool {
    let bits = v as u32;
    if bits == FLOAT_NAN || bits == FLOAT_MAX || bits == FLOAT_PI || bits == FLOAT_E {
        return true;
    }
    if v == i32::MAX || v == i32::MIN {
        return false;
    }
    let package = v >> 24;
    let kind = (v >> 16) & 0xff;
    let id = v & 0xffff;
    if (package == 0x7f || package == 1) && kind < 0x1f && id < 0xfff {
        return false;
    }
    let f = f32::from_bits(bits);
    if f.is_nan() {
        return false;
    }
    shorter(&sci_long(i64::from(v)), &sci_double(f64::from(f)))
}

fn likely_double(v: i64) -> bool {
    let bits = v as u64;
    if bits == DOUBLE_NAN || bits == DOUBLE_MAX || bits == DOUBLE_PI || bits == DOUBLE_E {
        return true;
    }
    if v == i64::MAX || v == i64::MIN {
        return false;
    }
    let d = f64::from_bits(bits);
    if d.is_nan() {
        return false;
    }
    shorter(&sci_long(v), &sci_double(d))
}

fn float_comment(o: &mut Out, v: i32) {
    if !likely_float(v) {
        return;
    }
    o.w("    # ");
    let f = f32::from_bits(v as u32);
    if f == f32::INFINITY {
        o.w("Float.POSITIVE_INFINITY");
    } else if f == f32::NEG_INFINITY {
        o.w("Float.NEGATIVE_INFINITY");
    } else if f.is_nan() {
        o.w("Float.NaN");
    } else if f == f32::MAX {
        o.w("Float.MAX_VALUE");
    } else if f.to_bits() == FLOAT_PI {
        o.w("(float)Math.PI");
    } else if f.to_bits() == FLOAT_E {
        o.w("(float)Math.E");
    } else {
        o.w(&java_float(f));
        o.c('f');
    }
}

fn double_comment(o: &mut Out, v: i64) {
    if !likely_double(v) {
        return;
    }
    o.w("    # ");
    let d = f64::from_bits(v as u64);
    if d == f64::INFINITY {
        o.w("Double.POSITIVE_INFINITY");
    } else if d == f64::NEG_INFINITY {
        o.w("Double.NEGATIVE_INFINITY");
    } else if d.is_nan() {
        o.w("Double.NaN");
    } else if d == f64::MAX {
        o.w("Double.MAX_VALUE");
    } else if d.to_bits() == DOUBLE_PI {
        o.w("Math.PI");
    } else if d.to_bits() == DOUBLE_E {
        o.w("Math.E");
    } else {
        o.w(&java_double(d));
    }
}

// ---------------------------------------------------------------------------
// Access flags, in the disassembler's order, each for the members it is shown for.

const FLAGS: [(u32, &str, bool, bool, bool); 19] = [
    // (value, name, of a class, of a method, of a field)
    (0x1, "public", true, true, true),
    (0x2, "private", true, true, true),
    (0x4, "protected", true, true, true),
    (0x8, "static", true, true, true),
    (0x10, "final", true, true, true),
    (0x20, "synchronized", false, true, false),
    (0x40, "volatile", false, false, true),
    (0x40, "bridge", false, true, false),
    (0x80, "transient", false, false, true),
    (0x80, "varargs", false, true, false),
    (0x100, "native", false, true, false),
    (0x200, "interface", true, false, false),
    (0x400, "abstract", true, true, false),
    (0x800, "strictfp", false, true, false),
    (0x1000, "synthetic", true, true, true),
    (0x2000, "annotation", true, false, false),
    (0x4000, "enum", true, false, true),
    (0x1_0000, "constructor", false, true, false),
    (0x2_0000, "declared-synchronized", false, true, false),
];

#[derive(Clone, Copy)]
enum Of {
    Class,
    Method,
    Field,
}

fn flags(o: &mut Out, value: u32, of: Of) {
    for (v, name, c, m, f) in FLAGS {
        let shown = match of {
            Of::Class => c,
            Of::Method => m,
            Of::Field => f,
        };
        if shown && value & v != 0 {
            o.w(name);
            o.c(' ');
        }
    }
}

// ---------------------------------------------------------------------------
// The opcodes of the file's version: those it does not know are unknown ones.

struct Opcodes {
    /// Version 038 on: `invoke-polymorphic` and `invoke-custom`.
    v38: bool,
    /// Version 039 on: `const-method-handle` and `const-method-type`.
    v39: bool,
}

impl Opcodes {
    fn of(dex: &DexFile) -> Opcodes {
        let v = dex
            .data()
            .get(dex.base() + 4..dex.base() + 7)
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(35);
        Opcodes {
            v38: v >= 38,
            v39: v >= 39,
        }
    }

    fn known(&self, op: u8) -> bool {
        match op {
            0x3e..=0x43 | 0x73 | 0x79 | 0x7a | 0xe3..=0xf9 => false,
            0xfa..=0xfd => self.v38,
            0xfe | 0xff => self.v39,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------------------
// The class.

struct ClassWriter<'d> {
    dex: &'d DexFile,
    def: dex::ClassDef,
    out: Out,
    opcodes: Opcodes,
}

/// A member's name and type (the disassembler's short descriptor), for duplicates.
type Short = (String, String);

const NO_INDEX: u32 = u32::MAX;

impl ClassWriter<'_> {
    fn string_units(&self, idx: u32) -> Result<Vec<u16>> {
        Ok(mutf8::to_utf16(self.dex.string_bytes(idx)?))
    }

    fn string(&self, idx: u32) -> Result<String> {
        Ok(self.dex.string(idx)?.into_owned())
    }

    fn type_desc(&self, idx: u32) -> Result<String> {
        Ok(self.dex.type_descriptor(idx)?.into_owned())
    }

    fn ty(&mut self, idx: u32) -> Result<()> {
        let d = self.type_desc(idx)?;
        self.out.ty(&d)
    }

    fn quoted_string(&mut self, idx: u32) -> Result<()> {
        let u = self.string_units(idx)?;
        self.out.quoted(&u);
        Ok(())
    }

    fn proto_types(&self, proto: u32) -> Result<(Vec<String>, String)> {
        let p = self.dex.proto(proto)?;
        let params = if p.parameters_off == 0 {
            Vec::new()
        } else {
            self.dex
                .type_list(p.parameters_off)?
                .into_iter()
                .map(|t| self.type_desc(t))
                .collect::<Result<_>>()?
        };
        Ok((params, self.type_desc(p.return_type)?))
    }

    fn proto(&mut self, proto: u32) -> Result<()> {
        let (params, ret) = self.proto_types(proto)?;
        self.out.c('(');
        for p in &params {
            self.out.ty(p)?;
        }
        self.out.c(')');
        self.out.ty(&ret)
    }

    fn field_ref(&mut self, idx: u32) -> Result<()> {
        let f = self.dex.field(idx)?;
        self.ty(f.class)?;
        self.out.w("->");
        let name = self.string(f.name)?;
        self.out.simple(&name);
        self.out.c(':');
        self.ty(f.type_)
    }

    fn method_ref(&mut self, idx: u32) -> Result<()> {
        let m = self.dex.method(idx)?;
        self.ty(m.class)?;
        self.out.w("->");
        let name = self.string(m.name)?;
        self.out.simple(&name);
        self.proto(m.proto)
    }

    fn method_handle(&mut self, idx: u32) -> Result<()> {
        let h = self.dex.method_handle(idx)?;
        let kind = dex::METHOD_HANDLE_KINDS
            .get(h.kind as usize)
            .ok_or_else(|| bad(format!("Invalid method handle type: {}", h.kind)))?;
        self.out.w(kind);
        self.out.c('@');
        if h.is_field() {
            self.field_ref(h.target)
        } else {
            self.method_ref(h.target)
        }
    }

    fn call_site(&mut self, idx: u32) -> Result<()> {
        let values = self.dex.call_site(idx)?;
        let malformed = || bad(format!("Invalid call site: {idx}"));
        let mut it = values.iter();
        let (
            Some(EncodedValue::MethodHandle(h)),
            Some(EncodedValue::String(name)),
            Some(EncodedValue::MethodType(proto)),
        ) = (it.next(), it.next(), it.next())
        else {
            return Err(malformed());
        };
        self.out.w(&format!("call_site_{idx}"));
        self.out.c('(');
        self.quoted_string(*name)?;
        self.out.w(", ");
        self.proto(*proto)?;
        for v in it {
            self.out.w(", ");
            self.value(v)?;
        }
        self.out.w(")@");
        let handle = self.dex.method_handle(*h)?;
        if handle.kind != 4 {
            return Err(bad(
                "The linker method handle for a call site must be of type invoke-static",
            ));
        }
        self.method_ref(handle.target)
    }

    /// An encoded value, as the disassembler writes one.
    fn value(&mut self, v: &EncodedValue) -> Result<()> {
        match v {
            EncodedValue::Byte(b) => self.out.integral(i64::from(*b), Some('t')),
            EncodedValue::Short(s) => self.out.integral(i64::from(*s), Some('s')),
            EncodedValue::Char(c) => {
                let t = match *c {
                    0x20..=0x7e => {
                        let ch = char::from(*c as u8);
                        if ch == '\'' || ch == '"' || ch == '\\' {
                            format!("'\\{ch}'")
                        } else {
                            format!("'{ch}'")
                        }
                    }
                    0x0a => "'\\n'".into(),
                    0x0d => "'\\r'".into(),
                    0x09 => "'\\t'".into(),
                    u => format!("'\\u{u:04x}'"),
                };
                self.out.w(&t);
            }
            EncodedValue::Int(i) => self.out.integral(i64::from(*i), None),
            EncodedValue::Long(l) => self.out.integral(*l, Some('L')),
            EncodedValue::Float(f) => {
                self.out.w(&java_float(*f));
                self.out.c('f');
            }
            EncodedValue::Double(d) => self.out.w(&java_double(*d)),
            EncodedValue::MethodType(p) => self.proto(*p)?,
            EncodedValue::MethodHandle(h) => self.method_handle(*h)?,
            EncodedValue::String(s) => self.quoted_string(*s)?,
            EncodedValue::Type(t) => self.ty(*t)?,
            EncodedValue::Field(f) => self.field_ref(*f)?,
            EncodedValue::Method(m) => self.method_ref(*m)?,
            EncodedValue::Enum(f) => {
                self.out.w(".enum ");
                self.field_ref(*f)?;
            }
            EncodedValue::Array(items) => {
                self.out.c('{');
                if items.is_empty() {
                    self.out.c('}');
                } else {
                    self.out.c('\n');
                    self.out.indent(4);
                    for (k, item) in items.iter().enumerate() {
                        if k > 0 {
                            self.out.w(",\n");
                        }
                        self.value(item)?;
                    }
                    self.out.deindent(4);
                    self.out.w("\n}");
                }
            }
            EncodedValue::Annotation { type_, elements } => {
                self.out.w(".subannotation ");
                self.ty(*type_)?;
                self.out.c('\n');
                self.elements(elements)?;
                self.out.w(".end subannotation");
            }
            EncodedValue::Null => self.out.w("null"),
            EncodedValue::Boolean(b) => self.out.w(if *b { "true" } else { "false" }),
        }
        Ok(())
    }

    fn elements(&mut self, elements: &[(u32, EncodedValue)]) -> Result<()> {
        self.out.indent(4);
        for (name, v) in elements {
            let n = self.string(*name)?;
            self.out.simple(&n);
            self.out.w(" = ");
            self.value(v)?;
            self.out.c('\n');
        }
        self.out.deindent(4);
        Ok(())
    }

    /// Annotations, a blank line between each two.
    fn annotations(&mut self, set: &[dex::Annotation]) -> Result<()> {
        for (k, a) in set.iter().enumerate() {
            if k > 0 {
                self.out.c('\n');
            }
            self.out.w(".annotation ");
            let vis = match a.visibility {
                dex::VISIBILITY_BUILD => "build",
                dex::VISIBILITY_RUNTIME => "runtime",
                dex::VISIBILITY_SYSTEM => "system",
                v => return Err(bad(format!("Invalid annotation visibility {v}"))),
            };
            self.out.w(vis);
            self.out.c(' ');
            // (The type as it is, not checked.)
            let t = self.type_desc(a.type_)?;
            self.out.w(&t);
            self.out.c('\n');
            self.elements(&a.elements)?;
            self.out.w(".end annotation\n");
        }
        Ok(())
    }

    fn class(&mut self) -> Result<()> {
        let def = self.def;
        let dir = self.dex.annotations_directory(def.annotations_off)?;
        let data = self.dex.class_data(def.class_data_off)?;
        let class_desc = self.type_desc(def.class)?;

        self.out.w(".class ");
        flags(&mut self.out, def.access_flags, Of::Class);
        self.out.ty(&class_desc)?;
        self.out.c('\n');
        if def.superclass != NO_INDEX {
            self.out.w(".super ");
            self.ty(def.superclass)?;
            self.out.c('\n');
        }
        if def.source_file != NO_INDEX {
            self.out.w(".source ");
            self.quoted_string(def.source_file)?;
            self.out.c('\n');
        }
        let interfaces = if def.interfaces_off == 0 {
            Vec::new()
        } else {
            self.dex.type_list(def.interfaces_off)?
        };
        if !interfaces.is_empty() {
            self.out.c('\n');
            self.out.w("# interfaces\n");
            for i in interfaces {
                self.out.w(".implements ");
                self.ty(i)?;
                self.out.c('\n');
            }
        }
        if !dir.class.is_empty() {
            self.out.w("\n\n");
            self.out.w("# annotations\n");
            self.annotations(&dir.class)?;
        }

        // Static fields, with their values and whether the static initializer sets them.
        let values = if def.static_values_off == 0 {
            Vec::new()
        } else {
            let mut c = Cursor::new(self.dex.data(), def.static_values_off as usize);
            dex::value::read_array_body(&mut c).map_err(|e| self.dex.error(e))?
        };
        let set_in_clinit = self.set_in_clinit(&data, &class_desc)?;
        let mut statics: HashSet<Short> = HashSet::new();
        for (k, f) in data.static_fields.iter().enumerate() {
            if k == 0 {
                self.out.w("\n\n");
                self.out.w("# static fields");
            }
            self.out.c('\n');
            let short = self.field_short(f.field)?;
            let fresh = statics.insert(short.clone());
            let init = values.get(k);
            let set = fresh && set_in_clinit.contains(&short);
            let annotations = dir.field(f.field);
            if fresh {
                self.field(f, init, set, annotations)?;
            } else {
                self.out.w("# duplicate field ignored\n");
                self.commented(|w| w.field(f, init, false, annotations))?;
            }
        }
        let mut instances: HashSet<Short> = HashSet::new();
        for (k, f) in data.instance_fields.iter().enumerate() {
            if k == 0 {
                self.out.w("\n\n");
                self.out.w("# instance fields");
            }
            self.out.c('\n');
            let short = self.field_short(f.field)?;
            let annotations = dir.field(f.field);
            if !instances.insert(short.clone()) {
                self.out.w("# duplicate field ignored\n");
                self.commented(|w| w.field(f, None, false, annotations))?;
            } else {
                if statics.contains(&short) {
                    self.out.w(
                        "# There is both a static and instance field with this signature.\n\
                         # You will need to rename one of these fields, including all references.\n",
                    );
                }
                self.field(f, None, false, annotations)?;
            }
        }

        let direct = self.methods(&data.direct_methods, "# direct methods", None, &dir)?;
        self.methods(
            &data.virtual_methods,
            "# virtual methods",
            Some(&direct),
            &dir,
        )?;
        Ok(())
    }

    /// Runs `f` with what it writes commented out.
    fn commented<T>(&mut self, f: impl FnOnce(&mut Self) -> T) -> T {
        let mut o = std::mem::take(&mut self.out);
        let r = o.commented(|inner| {
            std::mem::swap(inner, &mut self.out);
            let r = f(self);
            std::mem::swap(inner, &mut self.out);
            r
        });
        self.out = o;
        r
    }

    fn field_short(&self, idx: u32) -> Result<Short> {
        let f = self.dex.field(idx)?;
        Ok((self.string(f.name)?, self.type_desc(f.type_)?))
    }

    /// The fields of this class its static initializers (`<clinit>`) set (`sput…`).
    fn set_in_clinit(&self, data: &dex::ClassData, class_desc: &str) -> Result<HashSet<Short>> {
        let mut set = HashSet::new();
        for m in &data.direct_methods {
            if m.code_off == 0 {
                continue;
            }
            let id = self.dex.method(m.method)?;
            if self.dex.string(id.name)? != "<clinit>" {
                continue;
            }
            let code = self.dex.code_item(m.code_off)?;
            for item in code.insns.iter() {
                let item = item.map_err(|e| self.dex.error(e))?;
                if let dex::insn::Item::Insn(i) = item
                    && (0x67..=0x6d).contains(&i.opcode)
                {
                    // (A reference to no field is passed over.)
                    if let Ok(f) = self.dex.field(i.index)
                        && self
                            .dex
                            .type_descriptor(f.class)
                            .is_ok_and(|c| c == class_desc)
                    {
                        set.insert((self.string(f.name)?, self.type_desc(f.type_)?));
                    }
                }
            }
        }
        Ok(set)
    }

    fn field(
        &mut self,
        f: &dex::EncodedField,
        init: Option<&EncodedValue>,
        set_in_clinit: bool,
        annotations: &[dex::Annotation],
    ) -> Result<()> {
        let mut init = init;
        let flags_v = f.access_flags;
        if set_in_clinit
            && flags_v & 0x8 != 0
            && flags_v & 0x10 != 0
            && let Some(v) = init
        {
            if default_value(v) {
                init = None;
            } else {
                self.out.w(
                    "# The value of this static final field might be set in the static constructor\n",
                );
            }
        }
        let id = self.dex.field(f.field)?;
        self.out.w(".field ");
        flags(&mut self.out, flags_v, Of::Field);
        let name = self.string(id.name)?;
        self.out.simple(&name);
        self.out.c(':');
        self.ty(id.type_)?;
        if let Some(v) = init {
            self.out.w(" = ");
            self.value(v)?;
        }
        self.out.c('\n');
        if !annotations.is_empty() {
            self.out.indent(4);
            self.annotations(annotations)?;
            self.out.deindent(4);
            self.out.w(".end field\n");
        }
        Ok(())
    }

    /// The methods of one list (`header` above them), each a duplicate of one before it
    /// commented out; noted when one is of the same signature as one of `direct`.
    fn methods(
        &mut self,
        list: &[dex::EncodedMethod],
        header: &str,
        direct: Option<&HashSet<Short>>,
        dir: &dex::AnnotationsDirectory,
    ) -> Result<HashSet<Short>> {
        let mut written: HashSet<Short> = HashSet::new();
        for (k, m) in list.iter().enumerate() {
            if k == 0 {
                self.out.w("\n\n");
                self.out.w(header);
            }
            self.out.c('\n');
            let id = self.dex.method(m.method)?;
            let short = (
                self.string(id.name)?,
                format!("{:?}", self.proto_types(id.proto)?),
            );
            let annotations = dir.method(m.method);
            let params = dir.parameters(m.method);
            if !written.insert(short.clone()) {
                self.out.w("# duplicate method ignored\n");
                self.commented(|w| w.method(m, annotations, params))?;
            } else {
                if direct.is_some_and(|d| d.contains(&short)) {
                    self.out.w(
                        "# There is both a direct and virtual method with this signature.\n\
                         # You will need to rename one of these methods, including all references.\n",
                    );
                }
                self.method(m, annotations, params)?;
            }
        }
        Ok(written)
    }

    fn method(
        &mut self,
        m: &dex::EncodedMethod,
        annotations: &[dex::Annotation],
        param_annotations: &[Vec<dex::Annotation>],
    ) -> Result<()> {
        let id = self.dex.method(m.method)?;
        let name = self.string(id.name)?;
        let (params, ret) = self.proto_types(id.proto)?;
        let is_static = m.access_flags & 0x8 != 0;
        if m.code_off == 0 {
            self.out.w(".method ");
            flags(&mut self.out, m.access_flags, Of::Method);
            // (Its name and return type as they are, not checked.)
            self.out.w(&name);
            self.out.c('(');
            for p in &params {
                self.out.ty(p)?;
            }
            self.out.c(')');
            self.out.w(&ret);
            self.out.c('\n');
            self.out.indent(4);
            self.parameters(is_static, &params, &[], param_annotations)?;
            self.annotations(annotations)?;
            self.out.deindent(4);
            self.out.w(".end method\n");
            return Ok(());
        }
        let code = self.dex.code_item(m.code_off)?;
        // (Its instructions and switches read before anything of it is written.)
        let mut body = Body::new(self, &code)?;
        self.out.w(".method ");
        flags(&mut self.out, m.access_flags, Of::Method);
        self.out.simple(&name);
        self.out.c('(');
        let mut param_regs = u32::from(!is_static);
        for p in &params {
            self.out.ty(p)?;
            param_regs += if p == "J" || p == "D" { 2 } else { 1 };
        }
        self.out.c(')');
        self.out.ty(&ret)?;
        self.out.c('\n');
        self.out.indent(4);
        self.out.w(".registers ");
        self.out.w(&code.registers.to_string());
        self.out.c('\n');
        let debug = self.debug_offset(code.debug_info_off);
        let names = match debug {
            Some(off) => self.parameter_names(off)?,
            None => Vec::new(),
        };
        self.parameters(is_static, &params, &names, param_annotations)?;
        let regs = Regs {
            count: u32::from(code.registers),
            params: param_regs,
        };
        self.annotations(annotations)?;
        self.out.c('\n');
        let class_desc = self.type_desc(self.def.class)?;
        body.items(
            self,
            &code,
            debug,
            &regs,
            Params {
                is_static,
                types: &params,
                names: &names,
                annotations: param_annotations,
            },
            &class_desc,
        )?;
        body.write(self, &regs)?;
        self.out.deindent(4);
        self.out.w(".end method\n");
        Ok(())
    }

    /// The debug info offset of a code item, if it has one the disassembler reads.
    fn debug_offset(&self, off: u32) -> Option<u32> {
        if off == 0 || off == u32::MAX || off as i32 <= 0 {
            return None;
        }
        (self.dex.base().saturating_add(off as usize) < self.dex.data().len()).then_some(off)
    }

    /// The parameter names of the debug info at `off` (None for no name).
    fn parameter_names(&self, off: u32) -> Result<Vec<Option<String>>> {
        let mut c = Cursor::new(self.dex.data(), off as usize);
        let err = |e| self.dex.error(e);
        c.uleb128().map_err(err)?;
        let n = c.uleb128().map_err(err)?;
        let mut names = Vec::new();
        for _ in 0..n {
            let idx = c.uleb128().map_err(err)?;
            names.push(match idx.checked_sub(1) {
                Some(i) => Some(self.string(i)?),
                None => None,
            });
        }
        Ok(names)
    }

    fn parameters(
        &mut self,
        is_static: bool,
        params: &[String],
        names: &[Option<String>],
        annotations: &[Vec<dex::Annotation>],
    ) -> Result<()> {
        let mut reg = u32::from(!is_static);
        for (k, ty) in params.iter().enumerate() {
            let name = names.get(k).and_then(Option::as_ref);
            let anns = annotations.get(k).map_or(&[][..], Vec::as_slice);
            if name.is_some() || !anns.is_empty() {
                self.out.w(".param p");
                self.out.w(&reg.to_string());
                if let Some(n) = name {
                    self.out.w(", ");
                    self.out.quoted_str(n);
                }
                self.out.w("    # ");
                self.out.ty(ty)?;
                self.out.c('\n');
                if !anns.is_empty() {
                    self.out.indent(4);
                    self.annotations(anns)?;
                    self.out.deindent(4);
                    self.out.w(".end param\n");
                }
            }
            reg += if ty == "J" || ty == "D" { 2 } else { 1 };
        }
        Ok(())
    }
}

/// Whether an encoded value is its type's default (a static final field set in the
/// static initializer then shows none).
fn default_value(v: &EncodedValue) -> bool {
    match v {
        EncodedValue::Byte(b) => *b == 0,
        EncodedValue::Short(s) => *s == 0,
        EncodedValue::Char(c) => *c == 0,
        EncodedValue::Int(i) => *i == 0,
        EncodedValue::Long(l) => *l == 0,
        EncodedValue::Float(f) => *f == 0.0,
        EncodedValue::Double(d) => *d == 0.0,
        EncodedValue::Null => true,
        EncodedValue::Boolean(b) => !*b,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// A method's body: its instructions, labels, catches and debug items, in order.

struct Regs {
    count: u32,
    params: u32,
}

impl Regs {
    fn write(&self, o: &mut Out, r: u32) {
        let first_param = i64::from(self.count) - i64::from(self.params);
        if i64::from(r) >= first_param {
            o.w(&format!("p{}", i64::from(r) - first_param));
        } else {
            o.w(&format!("v{r}"));
        }
    }

    fn range(&self, o: &mut Out, start: u32, count: u16) {
        if count == 0 {
            o.w("{}");
            return;
        }
        let last = i64::from(start) + i64::from(count) - 1;
        let first_param = i64::from(self.count) - i64::from(self.params);
        if i64::from(start) >= first_param {
            o.w(&format!(
                "{{p{} .. p{}}}",
                i64::from(start) - first_param,
                last - first_param
            ));
        } else {
            o.w(&format!("{{v{start} .. v{last}}}"));
        }
    }
}

#[derive(Clone)]
enum Op<'a> {
    Insn(Insn),
    /// A payload (its units).
    Payload(Payload<'a>, u32),
    /// An opcode the file's version does not have (its first unit).
    Unknown(u16),
}

impl Op<'_> {
    fn units(&self) -> u32 {
        match self {
            Op::Insn(i) => i.info().format.units(),
            Op::Payload(_, n) => *n,
            Op::Unknown(_) => 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PayloadKind {
    Packed,
    Sparse,
    Array,
}

fn kind_of(op: &Op) -> Option<PayloadKind> {
    match op {
        Op::Payload(Payload::PackedSwitch { .. }, _) => Some(PayloadKind::Packed),
        Op::Payload(Payload::SparseSwitch { .. }, _) => Some(PayloadKind::Sparse),
        Op::Payload(Payload::FillArrayData { .. }, _) => Some(PayloadKind::Array),
        _ => None,
    }
}

/// A label: where it is shown, how it sorts there, its name's prefix, and the address
/// its name gives (a try's end is shown after its last instruction, named by its end).
#[derive(Clone, PartialEq, Eq, Hash)]
struct LabelKey {
    at: i32,
    order: i32,
    prefix: &'static str,
}

#[derive(Default)]
struct Labels {
    named: HashMap<LabelKey, i32>,
}

impl Labels {
    /// The label (the first of the same place and prefix kept), its name's address.
    fn intern(&mut self, at: i32, order: i32, prefix: &'static str, named: i32) -> i32 {
        *self
            .named
            .entry(LabelKey { at, order, prefix })
            .or_insert(named)
    }
}

fn label(o: &mut Out, prefix: &str, at: i32) {
    o.c(':');
    o.w(prefix);
    // (An address as an `int`, widened with its sign.)
    o.hex(i64::from(at) as u64);
}

/// What a line of a body is.
enum Line {
    /// The instruction at that place of the effective ones.
    Insn(usize),
    Blank,
    Catch {
        ty: Option<u32>,
        start: i32,
        end_named: i32,
        handler: i32,
    },
    Label(&'static str, i32),
    Debug(Debug),
}

enum Debug {
    Line(u32),
    StartLocal(u32, Local),
    EndLocal(u32, Local),
    RestartLocal(u32, Local),
    Prologue,
    SourceFile(Option<u32>),
}

#[derive(Clone, Default)]
struct Local {
    name: Option<Vec<u16>>,
    ty: Option<String>,
    signature: Option<Vec<u16>>,
}

/// A register's entry of the debug info's table of locals.
#[derive(Clone)]
enum Slot {
    Empty,
    Live(Local),
    Ended(Local),
}

struct Item {
    at: i32,
    order: i32,
    prefix: &'static str,
    line: Line,
}

struct Effective<'a> {
    op: Op<'a>,
    /// Its branch or payload offset, when moved (a switch to a payload another uses).
    target: Option<i32>,
}

struct Body<'a> {
    eff: Vec<Effective<'a>>,
    /// Where each effective instruction is.
    at: Vec<i32>,
    items: Vec<Item>,
    labels: Labels,
    packed: HashMap<i32, i32>,
    sparse: HashMap<i32, i32>,
    /// The original instructions' places, and the payloads each `fill-array-data`
    /// may name.
    starts: Vec<u32>,
    ops: Vec<Op<'a>>,
    /// The code's units, and where its last instruction starts.
    code_size: u32,
    last_start: u32,
}

/// A method's parameters, for its debug info.
#[derive(Clone, Copy)]
struct Params<'p> {
    is_static: bool,
    types: &'p [String],
    names: &'p [Option<String>],
    annotations: &'p [Vec<dex::Annotation>],
}

impl<'a> Body<'a> {
    /// The instructions of `code` as the disassembler reads them, and the payload each
    /// switch names.
    fn new(w: &ClassWriter<'_>, code: &dex::CodeItem<'a>) -> Result<Body<'a>> {
        let err = |e| w.dex.error(e);
        // The instructions, as the disassembler reads them.
        let mut ops: Vec<Op<'a>> = Vec::new();
        let mut starts: Vec<u32> = Vec::new();
        // (Each opcode the file's version has not, and each first unit `0x..00` no
        // payload starts with, one unit: what follows is read on from the next.)
        let len = code.insns.len_units();
        let mut at = 0u32;
        while at < len {
            starts.push(at);
            let unit = code
                .insns
                .bytes
                .get(at as usize * 2..at as usize * 2 + 2)
                .and_then(|b| <[u8; 2]>::try_from(b).ok())
                .map_or(0, u16::from_le_bytes);
            let op = if let Some(n) = code.insns.payload_units(at).map_err(err)? {
                Op::Payload(code.insns.payload(at).map_err(err)?, n)
            } else if (unit & 0xff == 0 && unit != 0) || !w.opcodes.known(unit as u8) {
                Op::Unknown(if unit & 0xff == 0 { unit } else { unit & 0xff })
            } else {
                Op::Insn(code.insns.decode(at).map_err(err)?)
            };
            let units = op.units();
            if u64::from(at) + u64::from(units) > u64::from(len) {
                return Err(bad("The last instruction of a method is truncated"));
            }
            ops.push(op);
            at += units;
        }
        let (Some(&last_start), Some(last_op)) = (starts.last(), ops.last()) else {
            return Err(bad("Instruction index out of bounds: -1"));
        };
        let code_size = last_start + last_op.units();

        let mut body = Body {
            eff: ops
                .iter()
                .map(|op| Effective {
                    op: op.clone(),
                    target: None,
                })
                .collect(),
            at: Vec::new(),
            items: Vec::new(),
            labels: Labels::default(),
            packed: HashMap::new(),
            sparse: HashMap::new(),
            starts,
            ops,
            code_size,
            last_start,
        };

        // Switches: the payload each names; one named again is written again at the end.
        let mut end = code_size as i32;
        for i in 0..body.ops.len() {
            let Some(Op::Insn(insn)) = body.ops.get(i).cloned() else {
                continue;
            };
            let kind = match insn.opcode {
                0x2b => PayloadKind::Packed,
                0x2c => PayloadKind::Sparse,
                _ => continue,
            };
            let at = insn.offset as i32;
            let Some(mut target) = body.payload_at(at.wrapping_add(insn.target), kind) else {
                continue;
            };
            let map = if kind == PayloadKind::Packed {
                &body.packed
            } else {
                &body.sparse
            };
            if map.contains_key(&target) {
                let idx = body
                    .index_at(target)
                    .ok_or_else(|| bad(format!("No switch payload at offset: {target}")))?;
                let payload = body.ops.get(idx).cloned().ok_or_else(|| bad("payload"))?;
                target = end;
                if let Some(e) = body.eff.get_mut(i) {
                    e.target = Some(target.wrapping_sub(at));
                }
                end = end.wrapping_add(payload.units() as i32);
                body.eff.push(Effective {
                    op: payload,
                    target: None,
                });
            }
            let map = if kind == PayloadKind::Packed {
                &mut body.packed
            } else {
                &mut body.sparse
            };
            map.insert(target, at);
        }

        Ok(body)
    }

    /// The lines of the body: its instructions, labels, catches and debug items (an
    /// error where the disassembler gives up on them), in order.
    fn items(
        &mut self,
        w: &ClassWriter<'_>,
        code: &dex::CodeItem<'a>,
        debug: Option<u32>,
        regs: &Regs,
        params: Params<'_>,
        class_desc: &str,
    ) -> Result<()> {
        // The instructions' lines, each but the last with a blank one after it.
        let mut cur: i32 = 0;
        let n = self.eff.len();
        for k in 0..n {
            self.at.push(cur);
            self.items.push(Item {
                at: cur,
                order: 100,
                prefix: "",
                line: Line::Insn(k),
            });
            self.labels_of(k, cur);
            if k + 1 != n {
                self.items.push(Item {
                    at: cur,
                    order: i32::MAX,
                    prefix: "",
                    line: Line::Blank,
                });
            }
            let units = self.eff.get(k).map_or(1, |e| e.op.units());
            cur = cur.wrapping_add(units as i32);
        }

        // Catches.
        for t in &code.tries {
            let start = t.start;
            let end_addr = start as u64 + u64::from(t.count);
            if start >= self.code_size {
                return Err(bad(format!(
                    "Try start offset {start} is past the end of the code block."
                )));
            }
            if end_addr > u64::from(self.code_size) {
                return Err(bad(format!(
                    "Try end offset {end_addr} is past the end of the code block."
                )));
            }
            let last = (end_addr as i64) - 1;
            let covered = self
                .starts
                .partition_point(|&s| i64::from(s) <= last)
                .checked_sub(1)
                .and_then(|k| self.starts.get(k))
                .copied()
                .ok_or_else(|| bad(format!("Invalid instruction offset: {last}")))?;
            for h in t.handlers.iter() {
                if h.addr >= self.code_size {
                    return Err(bad(format!(
                        "Exception handler offset {} is past the end of the code block.",
                        h.addr
                    )));
                }
                let covered = covered as i32;
                let start_i = start as i32;
                let end_i = end_addr as i32;
                let handler = h.addr as i32;
                self.labels.intern(start_i, 0, "try_start_", start_i);
                let end_named = self.labels.intern(covered, 101, "try_end_", end_i);
                let prefix = if h.type_.is_some() {
                    "catch_"
                } else {
                    "catchall_"
                };
                self.labels.intern(handler, 0, prefix, handler);
                self.items.push(Item {
                    at: covered,
                    order: 102,
                    prefix: "",
                    line: Line::Catch {
                        ty: h.type_,
                        start: start_i,
                        end_named,
                        handler,
                    },
                });
            }
        }

        // Debug items.
        if let Some(off) = debug {
            let last_at = self.last_start as i32;
            self.debug(w, off, regs, &params, class_desc, last_at)?;
        }

        // Labels.
        let mut labels: Vec<(LabelKey, i32)> = self
            .labels
            .named
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        labels
            .sort_by(|a, b| (a.0.at, a.0.order, a.0.prefix).cmp(&(b.0.at, b.0.order, b.0.prefix)));
        for (k, named) in labels {
            self.items.push(Item {
                at: k.at,
                order: k.order,
                prefix: k.prefix,
                line: Line::Label(k.prefix, named),
            });
        }
        // (Stable: items of one place and order in the order they were made.)
        self.items
            .sort_by(|a, b| (a.at, a.order, a.prefix).cmp(&(b.at, b.order, b.prefix)));
        Ok(())
    }

    /// The original instruction at `at` (an instruction's start).
    fn index_at(&self, at: i32) -> Option<usize> {
        let at = u32::try_from(at).ok()?;
        self.starts.binary_search(&at).ok()
    }

    /// The payload of `kind` a switch or `fill-array-data` at `target` names: there, or
    /// after a `nop` there.
    fn payload_at(&self, target: i32, kind: PayloadKind) -> Option<i32> {
        let k = self.index_at(target)?;
        let op = self.ops.get(k)?;
        if kind_of(op) == Some(kind) {
            return Some(target);
        }
        if matches!(op, Op::Insn(i) if i.opcode == 0) {
            let next = self.ops.get(k + 1)?;
            if kind_of(next) == Some(kind) {
                return self.starts.get(k + 1).map(|&s| s as i32);
            }
        }
        None
    }

    fn target_of(&self, k: usize) -> i32 {
        match self.eff.get(k) {
            Some(Effective {
                target: Some(t), ..
            }) => *t,
            Some(Effective {
                op: Op::Insn(i), ..
            }) => i.target,
            _ => 0,
        }
    }

    /// The labels the effective instruction `k` at `at` names.
    fn labels_of(&mut self, k: usize, at: i32) {
        let Some(e) = self.eff.get(k) else {
            return;
        };
        match &e.op {
            Op::Insn(i) => {
                let prefix = match i.info().format {
                    Format::F10t | Format::F20t | Format::F30t => "goto_",
                    Format::F21t | Format::F22t => "cond_",
                    Format::F31t => match i.opcode {
                        0x26 => "array_",
                        0x2b => "pswitch_data_",
                        _ => "sswitch_data_",
                    },
                    _ => return,
                };
                let t = at.wrapping_add(self.target_of(k));
                self.labels.intern(t, 0, prefix, t);
            }
            Op::Payload(Payload::PackedSwitch { targets, .. }, _) => {
                if let Some(&base) = self.packed.get(&at) {
                    for &t in targets.clone().iter() {
                        let l = base.wrapping_add(t);
                        self.labels.intern(l, 0, "pswitch_", l);
                    }
                }
            }
            Op::Payload(Payload::SparseSwitch { targets, .. }, _) => {
                if let Some(&base) = self.sparse.get(&at) {
                    for &t in targets.clone().iter() {
                        let l = base.wrapping_add(t);
                        self.labels.intern(l, 0, "sswitch_", l);
                    }
                }
            }
            _ => {}
        }
    }

    fn debug(
        &mut self,
        w: &ClassWriter<'_>,
        off: u32,
        regs: &Regs,
        params: &Params<'_>,
        class_desc: &str,
        last_at: i32,
    ) -> Result<()> {
        let Params {
            is_static,
            types: params,
            names,
            annotations: param_annotations,
        } = *params;
        let err = |e| w.dex.error(e);
        let string = |c: &mut Cursor| -> Result<Option<Vec<u16>>> {
            let idx = c.uleb128().map_err(err)?;
            match idx.checked_sub(1) {
                Some(i) => Ok(Some(w.string_units(i)?)),
                None => Ok(None),
            }
        };
        let ty = |c: &mut Cursor| -> Result<Option<String>> {
            let idx = c.uleb128().map_err(err)?;
            match idx.checked_sub(1) {
                Some(i) => Ok(Some(w.type_desc(i)?)),
                None => Ok(None),
            }
        };
        let mut c = Cursor::new(w.dex.data(), off as usize);
        let mut line = c.uleb128().map_err(err)? as i32;
        // (The names are passed over one for each parameter only: past as many as the
        // method has, what follows them is read as the events, as the disassembler does.)
        let n = c.uleb128().map_err(err)?;
        for _ in 0..(n as usize).min(params.len()) {
            c.uleb128().map_err(err)?;
        }

        // The table of locals: `this` and the parameters first, moved up to the
        // registers they come in.
        let count = regs.count as usize;
        let mut locals: Vec<Slot> = vec![Slot::Empty; count];
        let mut k = 0usize;
        let set = |locals: &mut Vec<Slot>, at: usize, s: Slot| -> Result<()> {
            let slot = locals
                .get_mut(at)
                .ok_or_else(|| bad(format!("Register {at} out of the method's registers")))?;
            *slot = s;
            Ok(())
        };
        if !is_static {
            set(
                &mut locals,
                0,
                Slot::Live(Local {
                    name: Some("this".encode_utf16().collect()),
                    ty: Some(class_desc.to_string()),
                    signature: None,
                }),
            )?;
            k = 1;
        }
        for (p, t) in params.iter().enumerate() {
            let name = names
                .get(p)
                .and_then(Option::as_ref)
                .map(|s| s.encode_utf16().collect());
            let signature = param_annotations
                .get(p)
                .and_then(|anns| w.signature_of(anns));
            set(
                &mut locals,
                k,
                Slot::Live(Local {
                    name,
                    ty: Some(t.clone()),
                    signature,
                }),
            )?;
            k += 1;
        }
        if k < count {
            let mut local = count as i64 - 1;
            let mut p = k as i64;
            loop {
                p -= 1;
                if p <= -1 {
                    break;
                }
                let cur = locals.get(p as usize).cloned().unwrap_or(Slot::Empty);
                let wide = matches!(&cur, Slot::Live(l) if l.ty.as_deref().is_some_and(|t| t == "J" || t == "D"));
                if wide {
                    local -= 1;
                    if local == p {
                        break;
                    }
                }
                let to = usize::try_from(local).map_err(|_| bad("Register out of range"))?;
                set(&mut locals, to, cur)?;
                set(&mut locals, p as usize, Slot::Empty)?;
                local -= 1;
            }
        }

        let info = |s: Option<&Slot>| -> Local {
            match s {
                Some(Slot::Live(l) | Slot::Ended(l)) => l.clone(),
                _ => Local::default(),
            }
        };
        let mut addr: i32 = 0;
        let push = |items: &mut Vec<Item>, at: i32, order: i32, d: Debug| {
            items.push(Item {
                at,
                order,
                prefix: "",
                line: Line::Debug(d),
            });
        };
        while addr <= last_at {
            let op = c.u8().map_err(err)?;
            match op {
                0x00 => break,
                0x01 => addr = addr.wrapping_add(c.uleb128().map_err(err)? as i32),
                0x02 => line = line.wrapping_add(c.sleb128().map_err(err)?),
                0x03 | 0x04 => {
                    let reg = c.uleb128().map_err(err)?;
                    let name = string(&mut c)?;
                    let t = ty(&mut c)?;
                    let signature = if op == 0x04 { string(&mut c)? } else { None };
                    let l = Local {
                        name,
                        ty: t,
                        signature,
                    };
                    if let Some(s) = locals.get_mut(reg as usize) {
                        *s = Slot::Live(l.clone());
                    }
                    push(&mut self.items, addr, -1, Debug::StartLocal(reg, l));
                }
                0x05 => {
                    let reg = c.uleb128().map_err(err)?;
                    let slot = locals.get(reg as usize);
                    let (l, replace) = match slot {
                        None => (Local::default(), false),
                        Some(Slot::Ended(_)) => (Local::default(), false),
                        s => (info(s), true),
                    };
                    if replace && let Some(s) = locals.get_mut(reg as usize) {
                        *s = Slot::Ended(l.clone());
                    }
                    push(&mut self.items, addr, -1, Debug::EndLocal(reg, l));
                }
                0x06 => {
                    let reg = c.uleb128().map_err(err)?;
                    let l = info(locals.get(reg as usize));
                    if let Some(s) = locals.get_mut(reg as usize) {
                        *s = Slot::Live(l.clone());
                    }
                    push(&mut self.items, addr, -1, Debug::RestartLocal(reg, l));
                }
                0x07 | 0x08 => push(&mut self.items, addr, -4, Debug::Prologue),
                0x09 => {
                    let idx = c.uleb128().map_err(err)?;
                    push(
                        &mut self.items,
                        addr,
                        -3,
                        Debug::SourceFile(idx.checked_sub(1)),
                    );
                }
                special => {
                    let adjusted = i32::from(special) - 10;
                    addr = addr.wrapping_add(adjusted / 15);
                    line = line.wrapping_add(adjusted % 15 - 4);
                    if addr > last_at {
                        break;
                    }
                    push(&mut self.items, addr, -2, Debug::Line(line as u32));
                }
            }
        }
        Ok(())
    }

    fn write(&self, w: &mut ClassWriter<'_>, regs: &Regs) -> Result<()> {
        for item in &self.items {
            match &item.line {
                Line::Insn(k) => self.insn(w, regs, *k)?,
                Line::Blank => {}
                Line::Label(prefix, named) => label(&mut w.out, prefix, *named),
                Line::Catch {
                    ty,
                    start,
                    end_named,
                    handler,
                    ..
                } => {
                    match ty {
                        Some(t) => {
                            w.out.w(".catch ");
                            let d = w.type_desc(*t)?;
                            w.out.w(&d);
                        }
                        None => w.out.w(".catchall"),
                    }
                    w.out.w(" {");
                    label(&mut w.out, "try_start_", *start);
                    w.out.w(" .. ");
                    label(&mut w.out, "try_end_", *end_named);
                    w.out.w("} ");
                    label(
                        &mut w.out,
                        if ty.is_some() { "catch_" } else { "catchall_" },
                        *handler,
                    );
                }
                Line::Debug(d) => w.debug_item(d, regs)?,
            }
            w.out.c('\n');
        }
        Ok(())
    }

    fn insn(&self, w: &mut ClassWriter<'_>, regs: &Regs, k: usize) -> Result<()> {
        let at = self.at.get(k).copied().unwrap_or(0);
        let Some(e) = self.eff.get(k) else {
            return Ok(());
        };
        match &e.op {
            Op::Unknown(v) => {
                w.out.w("#unknown opcode: 0x");
                w.out.hex(u64::from(*v));
                w.out.c('\n');
                w.out.w("nop");
                Ok(())
            }
            Op::Payload(p, _) => self.payload(w, p, at),
            Op::Insn(i) => {
                let target = self.target_of(k);
                // A payload named by no switch it can be: commented out.
                let mut commented = false;
                if i.info().format == Format::F31t {
                    let t = at.wrapping_add(target);
                    let valid = match i.opcode {
                        0x2b => self.packed.contains_key(&t),
                        0x2c => self.sparse.contains_key(&t),
                        _ => self.payload_at(t, PayloadKind::Array).is_some(),
                    };
                    if !valid {
                        w.out.w("#invalid payload reference\n");
                        commented = true;
                    }
                }
                if commented {
                    w.out.c('#');
                }
                w.insn(i, regs, at.wrapping_add(target))?;
                if commented {
                    w.out.w("\nnop");
                }
                Ok(())
            }
        }
    }

    fn payload(&self, w: &mut ClassWriter<'_>, p: &Payload<'_>, at: i32) -> Result<()> {
        match p {
            Payload::PackedSwitch { first_key, targets } => {
                let base = self.packed.get(&at).copied();
                let write = |o: &mut Out| {
                    o.w(".packed-switch ");
                    o.integral(i64::from(*first_key), None);
                    o.indent(4);
                    o.c('\n');
                    for &t in targets {
                        match base {
                            Some(b) => label(o, "pswitch_", b.wrapping_add(t)),
                            None => offset(o, t),
                        }
                        o.c('\n');
                    }
                    o.deindent(4);
                    o.w(".end packed-switch");
                };
                if base.is_some() {
                    write(&mut w.out);
                } else {
                    w.out.commented(write);
                }
            }
            Payload::SparseSwitch { keys, targets } => {
                let base = self.sparse.get(&at).copied();
                let write = |o: &mut Out| {
                    o.w(".sparse-switch\n");
                    o.indent(4);
                    for (key, &t) in keys.iter().zip(targets.iter()) {
                        o.integral(i64::from(*key), None);
                        o.w(" -> ");
                        match base {
                            Some(b) => label(o, "sswitch_", b.wrapping_add(t)),
                            None => offset(o, t),
                        }
                        o.c('\n');
                    }
                    o.deindent(4);
                    o.w(".end sparse-switch");
                };
                if base.is_some() {
                    write(&mut w.out);
                } else {
                    w.out.commented(write);
                }
            }
            Payload::FillArrayData {
                element_width,
                count,
                data,
            } => {
                let width = if *element_width == 0 {
                    1
                } else {
                    u32::from(*element_width)
                };
                let count = if *element_width == 0 { 0 } else { *count };
                if count > 0 && !matches!(width, 1 | 2 | 4 | 8) {
                    return Err(bad(format!("Invalid element width: {width}")));
                }
                let o = &mut w.out;
                o.w(".array-data ");
                o.w(&width.to_string());
                o.c('\n');
                o.indent(4);
                let suffix = match width {
                    1 => "t",
                    2 => "s",
                    _ => "",
                };
                for k in 0..count as usize {
                    let at = k * width as usize;
                    let b = data
                        .get(at..at + width as usize)
                        .ok_or_else(|| bad("Truncated array payload"))?;
                    let v: i64 = match b {
                        [x] => i64::from(*x as i8),
                        [x, y] => i64::from(i16::from_le_bytes([*x, *y])),
                        [a, b2, c, d] => i64::from(i32::from_le_bytes([*a, *b2, *c, *d])),
                        [a, b2, c, d, e, f, g, h] => {
                            i64::from_le_bytes([*a, *b2, *c, *d, *e, *f, *g, *h])
                        }
                        _ => 0,
                    };
                    o.int_or_long(v);
                    o.w(suffix);
                    if width == 8 {
                        double_comment(o, v);
                    } else if width == 4 {
                        float_comment(o, v as i32);
                    }
                    o.c('\n');
                }
                o.deindent(4);
                o.w(".end array-data");
            }
        }
        Ok(())
    }
}

/// A switch's target not of any switch: its offset, signed.
fn offset(o: &mut Out, t: i32) {
    if t >= 0 {
        o.c('+');
    }
    o.w(&t.to_string());
}

impl ClassWriter<'_> {
    /// The generic signature a parameter's annotations give (its `Signature`'s
    /// strings, joined).
    fn signature_of(&self, anns: &[dex::Annotation]) -> Option<Vec<u16>> {
        for a in anns {
            if self.dex.type_descriptor(a.type_).ok()?.as_ref() != "Ldalvik/annotation/Signature;" {
                continue;
            }
            for (name, v) in &a.elements {
                if self.dex.string(*name).ok()?.as_ref() != "value" {
                    continue;
                }
                if let EncodedValue::Array(items) = v {
                    let mut s = Vec::new();
                    for item in items {
                        if let EncodedValue::String(i) = item {
                            s.extend(self.string_units(*i).ok()?);
                        }
                    }
                    return Some(s);
                }
            }
        }
        None
    }

    fn local(&mut self, l: &Local) -> Result<()> {
        match &l.name {
            Some(n) => self.out.quoted(n),
            None => self.out.w("null"),
        }
        self.out.c(':');
        match &l.ty {
            Some(t) => self.out.ty(t)?,
            None => self.out.c('V'),
        }
        if let Some(s) = &l.signature {
            self.out.w(", ");
            self.out.quoted(s);
        }
        Ok(())
    }

    fn debug_item(&mut self, d: &Debug, regs: &Regs) -> Result<()> {
        match d {
            Debug::Line(n) => {
                self.out.w(".line ");
                self.out.w(&n.to_string());
            }
            Debug::StartLocal(r, l) => {
                self.out.w(".local ");
                regs.write(&mut self.out, *r);
                if l.name.is_some() || l.ty.is_some() || l.signature.is_some() {
                    self.out.w(", ");
                    self.local(l)?;
                }
            }
            Debug::EndLocal(r, l) | Debug::RestartLocal(r, l) => {
                self.out.w(if matches!(d, Debug::EndLocal(..)) {
                    ".end local "
                } else {
                    ".restart local "
                });
                regs.write(&mut self.out, *r);
                if l.name.is_some() || l.ty.is_some() || l.signature.is_some() {
                    self.out.w("    # ");
                    self.local(l)?;
                }
            }
            Debug::Prologue => self.out.w(".prologue"),
            Debug::SourceFile(s) => {
                self.out.w(".source");
                if let Some(i) = s {
                    self.out.c(' ');
                    self.quoted_string(*i)?;
                }
            }
        }
        Ok(())
    }

    /// The reference an instruction's index names.
    fn reference(&mut self, kind: IndexKind, idx: u32) -> Result<()> {
        match kind {
            IndexKind::String => self.quoted_string(idx),
            IndexKind::Type => self.ty(idx),
            IndexKind::Field => self.field_ref(idx),
            IndexKind::Method | IndexKind::MethodProto => self.method_ref(idx),
            IndexKind::CallSite => self.call_site(idx),
            IndexKind::MethodHandle => self.method_handle(idx),
            IndexKind::Proto => self.proto(idx),
            IndexKind::None => Ok(()),
        }
    }

    /// An instruction (its branch or payload target at `target`).
    fn insn(&mut self, i: &Insn, regs: &Regs, target: i32) -> Result<()> {
        let info = i.info();
        let reg = |w: &mut Self, k: usize| {
            let r = i.regs.get(k).copied().unwrap_or(0);
            regs.write(&mut w.out, r);
        };
        let target_label = |w: &mut Self| {
            let prefix = match info.format {
                Format::F10t | Format::F20t | Format::F30t => "goto_",
                Format::F21t | Format::F22t => "cond_",
                _ => match i.opcode {
                    0x26 => "array_",
                    0x2b => "pswitch_data_",
                    _ => "sswitch_data_",
                },
            };
            label(&mut w.out, prefix, target);
        };
        self.out.w(info.name);
        match info.format {
            Format::F10x => {}
            Format::F10t | Format::F20t | Format::F30t => {
                self.out.c(' ');
                target_label(self);
            }
            Format::F11n => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                self.out.int_or_long(i.literal);
            }
            Format::F11x => {
                self.out.c(' ');
                reg(self, 0);
            }
            Format::F12x | Format::F22x | Format::F32x => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                reg(self, 1);
            }
            Format::F21c | Format::F31c => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                self.reference(info.index, i.index)?;
            }
            Format::F21h | Format::F21s | Format::F31i | Format::F51l => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                self.out.int_or_long(i.literal);
                if (0x16..=0x19).contains(&i.opcode) {
                    double_comment(&mut self.out, i.literal);
                } else {
                    float_comment(&mut self.out, i.literal as i32);
                }
            }
            Format::F21t | Format::F31t => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                target_label(self);
            }
            Format::F22b | Format::F22s => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                reg(self, 1);
                self.out.w(", ");
                self.out.int_or_long(i.literal);
            }
            Format::F22c => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                reg(self, 1);
                self.out.w(", ");
                self.reference(info.index, i.index)?;
            }
            Format::F22t => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                reg(self, 1);
                self.out.w(", ");
                target_label(self);
            }
            Format::F23x => {
                self.out.c(' ');
                reg(self, 0);
                self.out.w(", ");
                reg(self, 1);
                self.out.w(", ");
                reg(self, 2);
            }
            Format::F35c | Format::F45cc => {
                self.out.w(" {");
                for (k, r) in i.regs().iter().enumerate() {
                    if k > 0 {
                        self.out.w(", ");
                    }
                    regs.write(&mut self.out, *r);
                }
                self.out.w("}, ");
                self.reference(info.index, i.index)?;
                if info.format == Format::F45cc {
                    self.out.w(", ");
                    self.proto(i.index2)?;
                }
            }
            Format::F3rc | Format::F4rcc => {
                self.out.c(' ');
                let (start, count) = i.range.unwrap_or((0, 0));
                regs.range(&mut self.out, start, count);
                self.out.w(", ");
                self.reference(info.index, i.index)?;
                if info.format == Format::F4rcc {
                    self.out.w(", ");
                    self.proto(i.index2)?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_text() {
        // Plain from 10^-3 up to 10^7; the closest of the fewest digits, ties to even; two
        // digits where one would be farther.
        assert_eq!(java_float(f32::from_bits(0x4693_8020)), "18880.062");
        assert_eq!(java_float(3.0), "3.0");
        assert_eq!(java_float(1e7), "1.0E7");
        assert_eq!(java_float(9_999_999.0), "9999999.0");
        assert_eq!(java_float(0.001), "0.001");
        assert_eq!(java_float(1e-4), "1.0E-4");
        assert_eq!(java_float(f32::from_bits(1)), "1.4E-45");
        assert_eq!(java_float(-0.0), "-0.0");
        assert_eq!(java_double(f64::from_bits(1)), "4.9E-324");
        assert_eq!(java_double(123_456.789), "123456.789");
        assert_eq!(java_double(1e23), "1.0E23");
        assert_eq!(java_double(f64::MAX), "1.7976931348623157E308");
        assert_eq!(java_double(100.0), "100.0");
        assert_eq!(java_double(0.1), "0.1");
    }

    #[test]
    fn likely_constants() {
        // 3.0f, and a resource id (not a float); 2.0 as a long.
        assert!(likely_float(0x4040_0000));
        assert!(!likely_float(0x7f01_0001));
        assert!(!likely_float(5));
        assert!(likely_double(0x4000_0000_0000_0000));
        assert!(!likely_double(0x7fff_ffff));
    }

    #[test]
    fn commented_lines() {
        let mut o = Out::default();
        o.indent(4);
        o.w("a\n");
        o.commented(|o| {
            o.w("b\n");
            o.indent(4);
            o.w("c\n\nd");
        });
        o.w("\ne");
        assert_eq!(o.s, "    a\n    # b\n    #     c\n\n    #     d\n    e");
    }
}
