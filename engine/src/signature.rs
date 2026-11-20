//! Generic signatures (`dalvik.annotation.Signature`, JVMS 4.7.9.1 grammar).
//!
//! The parser never loops without consuming input and rejects anything outside the
//! grammar; callers fall back to the descriptor types on error. Every generic type is
//! checked against the descriptor through its erasure before it is used.

/// A reference or primitive type in a signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// `B C D F I J S Z V`, as a Java keyword.
    Primitive(&'static str),
    /// Type variable `T`.
    Var(String),
    Array(Box<Type>),
    /// Class type; `parts` are the outer-to-inner segments `Outer<..>.Inner<..>`.
    Class {
        package: String,
        parts: Vec<(String, Vec<Arg>)>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Any,
    Extends(Type),
    Super(Type),
    Exact(Type),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeParam {
    pub name: String,
    /// Class bound (absent for `T::I`) followed by interface bounds.
    pub bounds: Vec<Type>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassSig {
    pub params: Vec<TypeParam>,
    pub superclass: Type,
    pub interfaces: Vec<Type>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodSig {
    pub params: Vec<TypeParam>,
    pub args: Vec<Type>,
    pub ret: Type,
    pub throws: Vec<Type>,
}

/// Parse failure; carries the byte offset only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SigError(pub usize);

struct P<'a> {
    s: &'a [u8],
    i: usize,
}

type R<T> = Result<T, SigError>;

impl<'a> P<'a> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, c: u8) -> R<()> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(SigError(self.i))
        }
    }
    fn err<T>(&self) -> R<T> {
        Err(SigError(self.i))
    }
    /// Identifier up to one of the JVMS terminators; must be non-empty.
    fn ident(&mut self) -> R<String> {
        let start = self.i;
        while let Some(c) = self.peek() {
            if matches!(c, b'.' | b';' | b'[' | b'/' | b'<' | b'>' | b':') {
                break;
            }
            self.i += 1;
        }
        if self.i == start {
            return self.err();
        }
        let s = std::str::from_utf8(&self.s[start..self.i]).map_err(|_| SigError(start))?;
        // A name the code may show: no spaces, braces, backslashes or control characters
        // (ART does not check signatures; one that names more is not used).
        if crate::rename::code_ident(s) != s {
            return Err(SigError(start));
        }
        Ok(s.to_string())
    }

    fn type_params(&mut self) -> R<Vec<TypeParam>> {
        let mut out = Vec::new();
        if !self.eat(b'<') {
            return Ok(out);
        }
        while !self.eat(b'>') {
            let name = self.ident()?;
            self.expect(b':')?;
            let mut bounds = Vec::new();
            // Class bound is optional (`T::Ljava/lang/Comparable;`); what follows may also be the
            // next parameter's name, which can start with `L` or `T` too.
            if matches!(self.peek(), Some(b'L' | b'T' | b'[')) {
                let save = self.i;
                match self.field_type() {
                    Ok(t) => bounds.push(t),
                    Err(e) => {
                        self.i = save;
                        if !self.at_param_name() {
                            return Err(e);
                        }
                    }
                }
            }
            while self.eat(b':') {
                bounds.push(self.field_type()?);
            }
            out.push(TypeParam { name, bounds });
            if self.peek().is_none() {
                return self.err();
            }
        }
        if out.is_empty() {
            return self.err();
        }
        Ok(out)
    }

    /// True if the input continues with `Identifier:` (a type parameter).
    fn at_param_name(&self) -> bool {
        let rest = &self.s[self.i..];
        let n = rest
            .iter()
            .take_while(|c| !matches!(c, b'.' | b';' | b'[' | b'/' | b'<' | b'>' | b':'))
            .count();
        n > 0 && rest.get(n) == Some(&b':')
    }

    fn field_type(&mut self) -> R<Type> {
        match self.peek() {
            Some(b'L') => self.class_type(),
            Some(b'T') => {
                self.i += 1;
                let n = self.ident()?;
                self.expect(b';')?;
                Ok(Type::Var(n))
            }
            Some(b'[') => {
                self.i += 1;
                Ok(Type::Array(Box::new(self.java_type()?)))
            }
            _ => self.err(),
        }
    }

    fn java_type(&mut self) -> R<Type> {
        let prim = match self.peek() {
            Some(b'B') => "byte",
            Some(b'C') => "char",
            Some(b'D') => "double",
            Some(b'F') => "float",
            Some(b'I') => "int",
            Some(b'J') => "long",
            Some(b'S') => "short",
            Some(b'Z') => "boolean",
            _ => return self.field_type(),
        };
        self.i += 1;
        Ok(Type::Primitive(prim))
    }

    fn class_type(&mut self) -> R<Type> {
        self.expect(b'L')?;
        let mut segs = vec![self.ident()?];
        while self.eat(b'/') {
            segs.push(self.ident()?);
        }
        let Some(first) = segs.pop() else {
            return self.err();
        };
        let package = segs.join(".");
        let mut parts = vec![(first, self.type_args()?)];
        while self.eat(b'.') {
            let n = self.ident()?;
            parts.push((n, self.type_args()?));
        }
        self.expect(b';')?;
        Ok(Type::Class { package, parts })
    }

    fn type_args(&mut self) -> R<Vec<Arg>> {
        let mut out = Vec::new();
        if !self.eat(b'<') {
            return Ok(out);
        }
        while !self.eat(b'>') {
            let a = match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    Arg::Any
                }
                Some(b'+') => {
                    self.i += 1;
                    Arg::Extends(self.field_type()?)
                }
                Some(b'-') => {
                    self.i += 1;
                    Arg::Super(self.field_type()?)
                }
                Some(_) => Arg::Exact(self.field_type()?),
                None => return self.err(),
            };
            out.push(a);
        }
        if out.is_empty() {
            return self.err();
        }
        Ok(out)
    }

    fn end(&self) -> R<()> {
        if self.i == self.s.len() {
            Ok(())
        } else {
            self.err()
        }
    }
}

pub fn parse_class(s: &str) -> Result<ClassSig, SigError> {
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
    };
    let params = p.type_params()?;
    let superclass = p.class_type()?;
    let mut interfaces = Vec::new();
    while p.peek().is_some() {
        interfaces.push(p.class_type()?);
    }
    p.end()?;
    Ok(ClassSig {
        params,
        superclass,
        interfaces,
    })
}

pub fn parse_field(s: &str) -> Result<Type, SigError> {
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
    };
    let t = p.field_type()?;
    p.end()?;
    Ok(t)
}

pub fn parse_method(s: &str) -> Result<MethodSig, SigError> {
    let mut p = P {
        s: s.as_bytes(),
        i: 0,
    };
    let params = p.type_params()?;
    p.expect(b'(')?;
    let mut args = Vec::new();
    while !p.eat(b')') {
        if p.peek().is_none() {
            return p.err();
        }
        args.push(p.java_type()?);
    }
    let ret = if p.eat(b'V') {
        Type::Primitive("void")
    } else {
        p.java_type()?
    };
    let mut throws = Vec::new();
    while p.eat(b'^') {
        throws.push(p.field_type()?);
    }
    p.end()?;
    Ok(MethodSig {
        params,
        args,
        ret,
        throws,
    })
}

/// Type variables in scope with their erasures (raw Java names), innermost last.
pub type Scope<'a> = [(&'a str, &'a str)];

impl Type {
    /// Raw class name of a class type (`a.b.Outer$Inner`).
    pub fn raw_class(&self) -> Option<String> {
        match self {
            Type::Class { package, parts } => {
                let mut s = package.clone();
                if !s.is_empty() {
                    s.push('.');
                }
                for (k, (n, _)) in parts.iter().enumerate() {
                    if k > 0 {
                        s.push('$');
                    }
                    s.push_str(n);
                }
                Some(s)
            }
            _ => None,
        }
    }

    /// Erasure as a raw Java type name; `None` if a type variable is not in `scope`.
    pub fn erasure(&self, scope: &Scope) -> Option<String> {
        match self {
            Type::Primitive(p) => Some(p.to_string()),
            Type::Var(v) => scope
                .iter()
                .rev()
                .find(|(n, _)| n == v)
                .map(|(_, e)| e.to_string()),
            Type::Array(t) => t.erasure(scope).map(|e| format!("{e}[]")),
            Type::Class { .. } => self.raw_class(),
        }
    }

    /// Writes the type in Java syntax; class names go through `display` (raw -> output name).
    pub fn write(&self, out: &mut String, display: &dyn Fn(&str) -> String) {
        match self {
            Type::Primitive(p) => out.push_str(p),
            Type::Var(v) => out.push_str(v),
            Type::Array(t) => {
                t.write(out, display);
                out.push_str("[]");
            }
            Type::Class { package, parts } => {
                let mut raw = package.clone();
                let mut prev_display = String::new();
                for (k, (n, args)) in parts.iter().enumerate() {
                    if k == 0 {
                        if !raw.is_empty() {
                            raw.push('.');
                        }
                    } else {
                        raw.push('$');
                    }
                    raw.push_str(n);
                    let d = display(&raw);
                    if k == 0 {
                        out.push_str(&d);
                    } else {
                        // Only the inner simple name; the outer part is already written.
                        let simple = d
                            .strip_prefix(&prev_display)
                            .and_then(|s| s.strip_prefix('.'))
                            .unwrap_or(n);
                        out.push('.');
                        out.push_str(simple);
                    }
                    prev_display = d;
                    if !args.is_empty() {
                        out.push('<');
                        for (i, a) in args.iter().enumerate() {
                            if i > 0 {
                                out.push_str(", ");
                            }
                            match a {
                                Arg::Any => out.push('?'),
                                Arg::Extends(t) => {
                                    out.push_str("? extends ");
                                    t.write(out, display);
                                }
                                Arg::Super(t) => {
                                    out.push_str("? super ");
                                    t.write(out, display);
                                }
                                Arg::Exact(t) => t.write(out, display),
                            }
                        }
                        out.push('>');
                    }
                }
            }
        }
    }

    /// True if every type variable used is in `scope`.
    pub fn vars_in_scope(&self, scope: &Scope) -> bool {
        match self {
            Type::Primitive(_) => true,
            Type::Var(v) => scope.iter().any(|(n, _)| n == v),
            Type::Array(t) => t.vars_in_scope(scope),
            Type::Class { parts, .. } => parts.iter().all(|(_, args)| {
                args.iter().all(|a| match a {
                    Arg::Any => true,
                    Arg::Extends(t) | Arg::Super(t) | Arg::Exact(t) => t.vars_in_scope(scope),
                })
            }),
        }
    }
}

/// Erasure of a type parameter: its first bound, or `java.lang.Object`.
pub fn param_erasure(p: &TypeParam, scope: &Scope) -> String {
    p.bounds
        .first()
        .and_then(|b| b.erasure(scope))
        .unwrap_or_else(|| "java.lang.Object".to_string())
}

/// Writes `<A, B extends X & Y>`; bounds equal to `java.lang.Object` alone are omitted.
pub fn write_params(params: &[TypeParam], out: &mut String, display: &dyn Fn(&str) -> String) {
    if params.is_empty() {
        return;
    }
    out.push('<');
    for (i, p) in params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&p.name);
        let only_object =
            p.bounds.len() == 1 && p.bounds[0].raw_class().as_deref() == Some("java.lang.Object");
        if !p.bounds.is_empty() && !only_object {
            out.push_str(" extends ");
            for (k, b) in p.bounds.iter().enumerate() {
                if k > 0 {
                    out.push_str(" & ");
                }
                b.write(out, display);
            }
        }
    }
    out.push('>');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(t: &Type) -> String {
        let mut s = String::new();
        t.write(&mut s, &|r: &str| r.replace('$', "."));
        s
    }

    #[test]
    fn class_signature() {
        let c = parse_class(
            "<K::Ljava/lang/Comparable<TK;>;V:Ljava/lang/Number;:Ljava/io/Serializable;>Ljava/util/ArrayList<Ljava/util/Map<TK;Ljava/util/List<TV;>;>;>;Ljava/util/function/Function<TK;TV;>;",
        )
        .unwrap();
        let mut s = String::new();
        write_params(&c.params, &mut s, &|r: &str| r.to_string());
        assert_eq!(
            s,
            "<K extends java.lang.Comparable<K>, V extends java.lang.Number & java.io.Serializable>"
        );
        assert_eq!(
            show(&c.superclass),
            "java.util.ArrayList<java.util.Map<K, java.util.List<V>>>"
        );
        assert_eq!(show(&c.interfaces[0]), "java.util.function.Function<K, V>");
    }

    #[test]
    fn method_and_inner() {
        let m = parse_method("<R:Ljava/lang/Object;E:Ljava/lang/Exception;>(Ljava/util/function/Function<-TV;+TR;>;TV;)TR;^TE;").unwrap();
        assert_eq!(m.args.len(), 2);
        assert_eq!(
            show(&m.args[0]),
            "java.util.function.Function<? super V, ? extends R>"
        );
        assert_eq!(m.throws, vec![Type::Var("E".into())]);
        let t = parse_field("Lt/gen/Generics<TK;TV;>.Node<TV;>;").unwrap();
        assert_eq!(t.raw_class().as_deref(), Some("t.gen.Generics$Node"));
        assert_eq!(show(&t), "t.gen.Generics<K, V>.Node<V>");
        assert_eq!(
            show(&parse_field("[Ljava/util/List<*>;").unwrap()),
            "java.util.List<?>[]"
        );
    }

    #[test]
    fn malformed_signatures_fail_fast() {
        for s in [
            "Ljava/lang/Object;Ljava/lang/Runnable<",
            "<>Ljava/lang/Object;",
            "Ljava/util/List<>;",
            "(I",
            "TT",
            "L;",
            "<T>Ljava/lang/Object;",
            "",
        ] {
            assert!(
                parse_class(s).is_err() || parse_field(s).is_err() || parse_method(s).is_err(),
                "{s}"
            );
        }
        assert!(parse_class("Ljava/lang/Object;Ljava/lang/Runnable<TT;").is_err());
        assert!(parse_method("()TU;").is_ok());
        let p =
            parse_class("<T::Ljava/lang/Comparable<TT;>;L:Ljava/lang/Object;>Ljava/lang/Object;")
                .unwrap()
                .params;
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].name, "L");
        assert_eq!(parse_method("()TU;").unwrap().ret.erasure(&[]), None);
    }
}
