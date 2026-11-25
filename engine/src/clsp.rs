//! Platform classpath (Android SDK classes) loaded from the bundled `core.jcst` data.

use std::collections::HashMap;

use crate::{Error, Result};

static CORE_JCST: &[u8] = include_bytes!("../data/core.jcst");

/// One platform class: direct parents (erased, superclass first) and methods by key
/// `name(param,types)` with their access flags, the exceptions those declaring any
/// declare thrown (a type variable as its erasure), and for those taking a type variable
/// whose erasure a cast `null` cannot take there, which parameters do (see
/// [`class_vars`]).
#[derive(Debug, Default)]
pub struct ClspClass {
    pub name: Box<str>,
    /// Access flags.
    pub flags: u32,
    pub parents: Vec<Box<str>>,
    pub methods: HashMap<Box<str>, u32>,
    pub throws: HashMap<Box<str>, Box<[Box<str>]>>,
    pub var_params: HashMap<Box<str>, ParamVars>,
}

/// A method's parameters taking a type variable whose erasure a cast `null` cannot take
/// there (so that Java picks the method among its overloads).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ParamVars {
    /// Those Java does not take the erasure of at all (bit `k` for parameter `k`, the
    /// first 64): a bare `null` there.
    pub bits: u64,
    /// Those taking one of the method's own with more than one bound, each a class: the
    /// erasure is the first, which may not meet the others; the bounds' classes (raw)
    /// together (an intersection) do.
    pub bounds: Vec<(usize, Box<[Box<str>]>)>,
}

impl ParamVars {
    pub fn is_empty(&self) -> bool {
        self.bits == 0 && self.bounds.is_empty()
    }
}

#[derive(Debug, Default)]
pub struct Classpath {
    pub classes: Vec<ClspClass>,
    by_name: HashMap<Box<str>, u32>,
}

impl Classpath {
    pub fn get(&self, name: &str) -> Option<&ClspClass> {
        self.by_name.get(name).map(|&i| &self.classes[i as usize])
    }

    /// Parses the bundled platform classpath.
    pub fn core() -> Result<Self> {
        parse(CORE_JCST)
    }
}

/// Erased argument type as a Java name; `None` for null entries.
enum Ty {
    Null,
    Name(String),
}

/// A type variable read (or an array of one): its name and that of the type variable
/// its first bound is, if one; `None` for another type.
type VarAt = Option<(String, Option<String>)>;

/// A type as [`R::var_list`] reads it.
#[derive(Debug, Default, Clone, PartialEq)]
struct VarArg {
    /// As [`R::arg_var`] gives.
    at: VarAt,
    /// The type variables it names.
    named: Vec<Named>,
    /// An array.
    array: bool,
    /// A type parameter read with its bounds: each bound's class (raw; None for another
    /// kind of type).
    classes: Vec<Option<Box<str>>>,
}

/// A type variable a type names, and whether only as a lower bound of what Java infers
/// for it there (the type itself, an array of it, `? extends` it: the erasure of it
/// fits; see [`inferred`]).
pub(crate) type Named = (String, bool);

struct R<'a> {
    d: &'a [u8],
    p: usize,
}

const HEADER: &[u8] = b"clsp-cst";
const VERSION: u8 = 5;

fn bad(p: usize) -> Error {
    Error::InvalidClasspath { offset: p }
}

impl R<'_> {
    fn u8(&mut self) -> Result<u8> {
        let v = *self.d.get(self.p).ok_or_else(|| bad(self.p))?;
        self.p += 1;
        Ok(v)
    }
    fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }
    fn i16(&mut self) -> Result<i16> {
        let b = self.d.get(self.p..self.p + 2).ok_or_else(|| bad(self.p))?;
        self.p += 2;
        Ok(i16::from_be_bytes([b[0], b[1]]))
    }
    fn i32(&mut self) -> Result<i32> {
        let b = self.d.get(self.p..self.p + 4).ok_or_else(|| bad(self.p))?;
        self.p += 4;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn string(&mut self) -> Result<String> {
        let len = self.u8()? as usize;
        let b = self
            .d
            .get(self.p..self.p + len)
            .ok_or_else(|| bad(self.p))?;
        self.p += len;
        Ok(String::from_utf8_lossy(b).into_owned())
    }

    fn arg_type(&mut self, names: &[Box<str>]) -> Result<Ty> {
        let ord = self.i8()?;
        let name = |i: i32| {
            names
                .get(i as usize)
                .map(|s| s.to_string())
                .unwrap_or_default()
        };
        Ok(match ord {
            -1 => Ty::Null,
            // WILDCARD: bound, then bound type unless unbound.
            0 => {
                let bound = self.i8()?;
                if bound != 0 {
                    self.arg_type(names)?;
                }
                Ty::Name("java.lang.Object".into())
            }
            // GENERIC: class index + type arguments; erased to the class.
            1 => {
                let n = name(self.i32()?);
                self.arg_list(names)?;
                Ty::Name(n)
            }
            // GENERIC_TYPE_VARIABLE: name + bounds; erased to first bound or Object.
            2 => {
                self.string()?;
                let bounds = self.arg_list(names)?;
                Ty::Name(
                    bounds
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| "java.lang.Object".into()),
                )
            }
            // OUTER_GENERIC: outer, inner; erased to inner.
            3 => {
                self.arg_type(names)?;
                self.arg_type(names)?
            }
            4 => Ty::Name(name(self.i32()?)),
            5 => match self.arg_type(names)? {
                Ty::Name(n) => Ty::Name(n + "[]"),
                Ty::Null => Ty::Null,
            },
            6 => Ty::Name(
                match self.u8()? {
                    b'Z' => "boolean",
                    b'B' => "byte",
                    b'S' => "short",
                    b'C' => "char",
                    b'I' => "int",
                    b'J' => "long",
                    b'F' => "float",
                    b'D' => "double",
                    _ => "void",
                }
                .into(),
            ),
            _ => return Err(bad(self.p)),
        })
    }

    /// The type at the reader, read (as [`Self::arg_type`] reads it): for a type variable
    /// (or an array of one) its name and the name of the type variable its first bound
    /// is, if one. Pushes to `named` the type variables it names (in its type arguments
    /// too; in a type variable's bounds only where `bounds`, for the type variable
    /// itself), each with whether only as a lower bound (`lower`: the type at the reader
    /// is in such a place). Where `bounds`, pushes to `classes` each bound's class.
    fn arg_var(
        &mut self,
        names: &[Box<str>],
        named: &mut Vec<Named>,
        bounds: bool,
        lower: bool,
        classes: &mut Vec<Option<Box<str>>>,
    ) -> Result<VarAt> {
        match self.d.get(self.p).map(|&b| b as i8) {
            // TYPE_VARIABLE: name + bounds.
            Some(2) => {
                self.p += 1;
                let name = self.string()?;
                named.push((name.clone(), lower));
                let n = self.i8()?;
                let mut first = None;
                let mut skipped = Vec::new();
                for j in 0..n.max(0) {
                    if bounds {
                        classes.push(self.class_at(names));
                    }
                    let into = if bounds { &mut *named } else { &mut skipped };
                    let v = self.arg_var(names, into, false, true, &mut Vec::new())?;
                    if j == 0 {
                        first = v.map(|(b, _)| b);
                    }
                }
                Ok(Some((name, first)))
            }
            // ARRAY: element.
            Some(5) => {
                self.p += 1;
                self.arg_var(names, named, false, lower, &mut Vec::new())
            }
            // WILDCARD: bound (1 `extends`, -1 `super`), then bound type unless unbound.
            Some(0) => {
                self.p += 1;
                let bound = self.i8()?;
                if bound != 0 {
                    self.arg_var(names, named, false, bound == 1, &mut Vec::new())?;
                }
                Ok(None)
            }
            // GENERIC: class index + type arguments.
            Some(1) => {
                self.p += 1;
                self.i32()?;
                let n = self.i8()?;
                for _ in 0..n.max(0) {
                    self.arg_var(names, named, false, false, &mut Vec::new())?;
                }
                Ok(None)
            }
            // OUTER_GENERIC: outer, inner.
            Some(3) => {
                self.p += 1;
                self.arg_var(names, named, false, false, &mut Vec::new())?;
                self.arg_var(names, named, false, false, &mut Vec::new())?;
                Ok(None)
            }
            _ => self.arg_type(names).map(|_| None),
        }
    }

    /// The class of the type at the reader (raw), not read: a class, a generic one, or an
    /// inner one of a generic one.
    fn class_at(&self, names: &[Box<str>]) -> Option<Box<str>> {
        match self.d.get(self.p) {
            Some(1 | 3 | 4) => {
                let mut r = R {
                    d: self.d,
                    p: self.p,
                };
                match r.arg_type(names).ok()? {
                    Ty::Name(n) if !n.is_empty() && !n.ends_with("[]") => Some(n.into()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A list of types as [`Self::arg_list`] reads it, each as [`Self::arg_var`] gives,
    /// with the type variables it names (`bounds`: a type variable's bounds' too, and
    /// their classes).
    fn var_list(&mut self, names: &[Box<str>], bounds: bool) -> Result<Vec<VarArg>> {
        let n = self.i8()?;
        (0..n.max(0))
            .map(|_| {
                let mut v = VarArg {
                    array: self.d.get(self.p) == Some(&5),
                    ..VarArg::default()
                };
                v.at = self.arg_var(names, &mut v.named, bounds, true, &mut v.classes)?;
                Ok(v)
            })
            .collect()
    }

    fn arg_list(&mut self, names: &[Box<str>]) -> Result<Vec<String>> {
        let n = self.i8()?;
        let mut v = Vec::new();
        for _ in 0..n.max(0) {
            if let Ty::Name(s) = self.arg_type(names)? {
                v.push(s);
            }
        }
        Ok(v)
    }
}

/// Whether Java infers a method's type variable `v` from an argument other than parameter
/// `k` in a way its erasure may not fit: a parameter type (`args`, the type variables each
/// names) other than `k`'s names it, or the bounds of a type variable of the method
/// (`bounds`, the type variables each one's names) one names, by way of others; not only
/// as a lower bound (its erasure fits that). Its own bounds count once it is named: as
/// `E extends Enum<E>`, whose erasure does not meet them.
pub(crate) fn inferred<'a>(
    k: usize,
    v: &str,
    args: &[&'a [Named]],
    bounds: &[(&str, &'a [Named])],
) -> bool {
    let mut seen: Vec<&'a Named> = args
        .iter()
        .enumerate()
        .filter(|&(j, _)| j != k)
        .flat_map(|(_, a)| a.iter())
        .collect();
    let mut done = vec![false; bounds.len()];
    loop {
        let mut grew = false;
        for ((w, n), d) in bounds.iter().zip(done.iter_mut()) {
            if !*d && seen.iter().any(|(x, _)| x == w) {
                *d = true;
                seen.extend(n.iter());
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    seen.iter().any(|(x, lower)| x == v && !lower)
}

/// Which of a method's parameters (`generic`, as [`R::var_list`] reads them) take a type
/// variable Java does not take the erasure of there (the first 64): one of its class (not
/// among the method's own, `own`, as [`R::var_list`] reads them with their bounds), or
/// one of those whose first bound is such (directly or by way of others), or one of those
/// Java infers from another argument (see [`inferred`]). One of its own otherwise is
/// erased as the method's type is, unless it (or the type variable its first bound is, by
/// way of others) has more than one bound (see [`ParamVars::bounds`]; not an array of
/// one: no cast names one).
fn class_vars(generic: &[VarArg], own: &[VarArg]) -> ParamVars {
    let param = |v: &str| {
        own.iter()
            .find(|o| o.at.as_ref().is_some_and(|(n, _)| n == v))
    };
    let bound = |v: &str| {
        param(v)
            .and_then(|o| o.at.as_ref())
            .map(|(_, b)| b.as_deref())
    };
    let args: Vec<&[Named]> = generic.iter().map(|g| g.named.as_slice()).collect();
    // Each type parameter's names: itself first, then its bounds'.
    let bounds: Vec<(&str, &[Named])> = own
        .iter()
        .filter_map(|o| {
            let (w, _) = o.at.as_ref()?;
            Some((w.as_str(), o.named.get(1..).unwrap_or_default()))
        })
        .collect();
    let elsewhere = |k: usize, v: &str| inferred(k, v, &args, &bounds);
    let mut vars = ParamVars::default();
    for (k, g) in generic.iter().enumerate().take(64) {
        let Some((first, _)) = &g.at else {
            continue;
        };
        let mut v = first.as_str();
        for _ in 0..=own.len() {
            let b = bound(v);
            // The class's, or inferred from another argument.
            if b.is_none() || elsewhere(k, v) {
                vars.bits |= 1 << k;
                break;
            }
            match b {
                Some(Some(next)) => v = next,
                _ => break,
            }
        }
        // Erased as the type variable its first bound is, by way of others.
        let mut o = param(first);
        for _ in 0..own.len() {
            match o
                .and_then(|o| o.at.as_ref())
                .and_then(|(_, b)| b.as_deref())
            {
                Some(next) => o = param(next),
                None => break,
            }
        }
        if vars.bits & 1 << k == 0
            && !g.array
            && let Some(o) = o
            && o.classes.len() > 1
            && let Some(cs) = o.classes.iter().cloned().collect::<Option<Box<[_]>>>()
        {
            vars.bounds.push((k, cs));
        }
    }
    vars
}

fn parse(d: &[u8]) -> Result<Classpath> {
    if !d.starts_with(HEADER) {
        return Err(bad(0));
    }
    let mut r = R { d, p: HEADER.len() };
    if r.u8()? != VERSION {
        return Err(bad(HEADER.len()));
    }
    r.i32()?; // android api level
    let count = r.i32()?.max(0) as usize;
    let mut names = Vec::with_capacity(count);
    let mut class_flags = Vec::with_capacity(count);
    for _ in 0..count {
        class_flags.push(r.i32()? as u32);
        r.u8()?; // source
        names.push(r.string()?.into_boxed_str());
    }
    let mut classes = Vec::with_capacity(count);
    for (name, &flags) in names.iter().zip(&class_flags) {
        let parents = match r.i8()? {
            -1 => Vec::new(),
            -2 => vec!["java.lang.Object".into()],
            n => {
                let mut v = Vec::new();
                for _ in 0..n.max(0) {
                    if let Ty::Name(s) = r.arg_type(&names)? {
                        v.push(s.into_boxed_str());
                    }
                }
                v
            }
        };
        r.arg_list(&names)?; // type parameters
        let mcount = r.i16()?.max(0);
        let mut methods = HashMap::with_capacity(mcount as usize);
        let mut throws = HashMap::new();
        let mut var_params = HashMap::new();
        for _ in 0..mcount {
            let mname = r.string()?;
            let args = r.arg_list(&names)?;
            r.arg_type(&names)?; // return
            let generic = r.var_list(&names, false)?; // generic args
            r.arg_type(&names)?; // generic return
            let own = r.var_list(&names, true)?; // type parameters
            let vars = class_vars(&generic, &own);
            let flags = r.i32()? as u32;
            // A type variable thrown is stored erased (as Java counts it on a raw type).
            let thrown = r.arg_list(&names)?;
            let key: Box<str> = format!("{mname}({})", args.join(",")).into();
            if !thrown.is_empty() {
                throws.insert(key.clone(), thrown.into_iter().map(Into::into).collect());
            }
            if !vars.is_empty() {
                var_params.insert(key.clone(), vars);
            }
            methods.insert(key, flags);
        }
        classes.push(ClspClass {
            name: name.clone(),
            flags,
            parents,
            methods,
            throws,
            var_params,
        });
    }
    let by_name = classes
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.clone(), i as u32))
        .collect();
    Ok(Classpath { classes, by_name })
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_core() {
        let cp = super::Classpath::core().unwrap();
        let obj = cp.get("java.lang.Object").unwrap();
        assert!(obj.methods.contains_key("toString()"));
        assert_eq!(
            obj.methods["clone()"] & 0x4,
            0x4,
            "Object.clone is protected"
        );
        let io = cp.get("java.io.InputStream").unwrap();
        assert_eq!(
            io.throws.get("read()").map(|t| &*t[0]),
            Some("java.io.IOException")
        );
        assert!(!io.throws.contains_key("markSupported()"));
        // `<X extends Throwable> T orElseThrow(Supplier<? extends X>) throws X`: erased.
        let opt = cp.get("java.util.Optional").unwrap();
        assert_eq!(
            opt.throws
                .get("orElseThrow(java.util.function.Supplier)")
                .map(|t| &*t[0]),
            Some("java.lang.Throwable")
        );
        let al = cp.get("java.util.ArrayList").unwrap();
        assert!(al.parents.iter().any(|p| &**p == "java.util.AbstractList"));
        // Parameters taking a type variable of the class (`K`, `V`, `E`, `T`); not one
        // of the method's own (`<T> T[] toArray(T[])`); none in a class without.
        let em = cp.get("java.util.EnumMap").unwrap();
        assert_eq!(
            em.var_params
                .get("put(java.lang.Enum,java.lang.Object)")
                .map(|p| p.bits),
            Some(0b11)
        );
        let en = cp.get("java.lang.Enum").unwrap();
        assert_eq!(
            en.var_params
                .get("compareTo(java.lang.Enum)")
                .map(|p| p.bits),
            Some(1)
        );
        let cmp = cp.get("java.lang.Comparable").unwrap();
        assert_ne!(cmp.flags & 0x200, 0, "Comparable is an interface");
        assert_eq!(al.flags & 0x200, 0);
        assert_eq!(
            cmp.var_params
                .get("compareTo(java.lang.Object)")
                .map(|p| p.bits),
            Some(1)
        );
        assert_eq!(
            al.var_params
                .get("toArray(java.lang.Object[])")
                .map(|p| p.bits),
            None
        );
        assert_eq!(al.var_params.get("get(int)").map(|p| p.bits), None);
        // Inferred from another argument too: `<E extends Enum<E>> of(E, E...)`,
        // `<T extends Comparable<? super T>> compare(T[], T[])`; `<T> of(T)` erased.
        let es = cp.get("java.util.EnumSet").unwrap();
        assert_eq!(
            es.var_params
                .get("of(java.lang.Enum,java.lang.Enum[])")
                .map(|p| p.bits),
            Some(0b11)
        );
        let arrays = cp.get("java.util.Arrays").unwrap();
        assert_eq!(
            arrays
                .var_params
                .get("compare(java.lang.Comparable[],java.lang.Comparable[])")
                .map(|p| p.bits),
            Some(0b11)
        );
        let stream = cp.get("java.util.stream.Stream").unwrap();
        assert_eq!(
            stream
                .var_params
                .get("of(java.lang.Object)")
                .map(|p| p.bits),
            None
        );
        // `<T> addAll(Collection<? super T>, T...)`: `T` inferred from the collection;
        // `<T> requireNonNullElse(T, T)`: a lower bound only, its erasure fits.
        let colls = cp.get("java.util.Collections").unwrap();
        assert_eq!(
            colls
                .var_params
                .get("addAll(java.util.Collection,java.lang.Object[])")
                .map(|p| p.bits),
            Some(0b10)
        );
        let objects = cp.get("java.util.Objects").unwrap();
        assert_eq!(
            objects
                .var_params
                .get("requireNonNullElse(java.lang.Object,java.lang.Object)")
                .map(|p| p.bits),
            None
        );
        assert!(
            objects
                .methods
                .keys()
                .any(|m| m.starts_with("requireNonNullElse("))
        );
        let file = cp.get("java.io.File").unwrap();
        assert!(file.var_params.is_empty());
    }

    #[test]
    fn arg_vars() {
        let names: Vec<Box<str>> = vec!["java.lang.Number".into()];
        let read_with = |d: &[u8], bounds: bool| {
            let mut r = super::R { d, p: 0 };
            let mut named = Vec::new();
            let mut classes = Vec::new();
            let v = r
                .arg_var(&names, &mut named, bounds, true, &mut classes)
                .unwrap();
            assert_eq!(r.p, d.len(), "{d:?}");
            assert!(bounds || classes.is_empty());
            (v, named, classes)
        };
        let read = |d: &[u8]| {
            let (v, n, _) = read_with(d, false);
            (v, n)
        };
        let some = |n: &str, b: Option<&str>| Some((n.to_string(), b.map(str::to_string)));
        let t = |n: &[(&str, bool)]| {
            n.iter()
                .map(|&(x, l)| (x.to_string(), l))
                .collect::<Vec<_>>()
        };
        // `T extends E & Number`: its first bound a type variable; the bounds name none.
        assert_eq!(
            read(&[2, 1, b'T', 2, 2, 1, b'E', 0, 4, 0, 0, 0, 0]),
            (some("T", Some("E")), t(&[("T", true)]))
        );
        // `T extends Number & E`: its first bound a class.
        assert_eq!(
            read(&[2, 1, b'T', 2, 4, 0, 0, 0, 0, 2, 1, b'E', 0]),
            (some("T", None), t(&[("T", true)]))
        );
        // `E[][]`, and a class.
        assert_eq!(
            read(&[5, 5, 2, 1, b'E', 0]),
            (some("E", None), t(&[("E", true)]))
        );
        assert_eq!(read(&[4, 0, 0, 0, 0]), (None, t(&[])));
        // `Number<? super T, U[]>`: names both, not as lower bounds; `?` unbounded; an
        // outer one's too.
        assert_eq!(
            read(&[1, 0, 0, 0, 0, 2, 0, 0xff, 2, 1, b'T', 0, 5, 2, 1, b'U', 0]),
            (None, t(&[("T", false), ("U", false)]))
        );
        assert_eq!(read(&[0, 0]), (None, t(&[])));
        // `Number<? extends T>`: only as a lower bound.
        assert_eq!(
            read(&[1, 0, 0, 0, 0, 1, 0, 1, 2, 1, b'T', 0]),
            (None, t(&[("T", true)]))
        );
        assert_eq!(
            read(&[3, 1, 0, 0, 0, 0, 1, 2, 1, b'A', 0, 4, 0, 0, 0, 0]),
            (None, t(&[("A", false)]))
        );
        // Type parameters read with their bounds: `T extends Number<E>` names `E`, `T
        // extends E` names it only as a lower bound.
        assert_eq!(
            read_with(&[2, 1, b'T', 1, 1, 0, 0, 0, 0, 1, 2, 1, b'E', 0], true).1,
            t(&[("T", true), ("E", false)])
        );
        assert_eq!(
            read_with(&[2, 1, b'T', 1, 2, 1, b'E', 0], true).1,
            t(&[("T", true), ("E", true)])
        );
        // `T extends Number & E`, with its bounds: the first a class, the second not.
        assert_eq!(
            read_with(&[2, 1, b'T', 2, 4, 0, 0, 0, 0, 2, 1, b'E', 0], true).2,
            vec![Some("java.lang.Number".into()), None]
        );
        // `T extends Number.Number<?>`: an inner one of a generic class.
        assert_eq!(
            read_with(
                &[2, 1, b'T', 1, 3, 4, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0],
                true
            )
            .2,
            vec![Some("java.lang.Number".into())]
        );
        // `T extends Number<E>`: a generic class.
        assert_eq!(
            read_with(&[2, 1, b'T', 1, 1, 0, 0, 0, 0, 1, 2, 1, b'E', 0], true).2,
            vec![Some("java.lang.Number".into())]
        );
        // Read without: the bounds name none.
        assert_eq!(
            read_with(&[2, 1, b'T', 1, 1, 0, 0, 0, 0, 1, 2, 1, b'E', 0], false).1,
            t(&[("T", true)])
        );
    }

    #[test]
    fn class_vars() {
        let named = |n: &[(&str, bool)]| {
            n.iter()
                .map(|&(x, l)| (x.to_string(), l))
                .collect::<Vec<_>>()
        };
        let v = |n: &str, b: Option<&str>, ns: &[(&str, bool)]| super::VarArg {
            at: Some((n.to_string(), b.map(str::to_string))),
            named: named(ns),
            ..super::VarArg::default()
        };
        let other = |ns: &[(&str, bool)]| super::VarArg {
            named: named(ns),
            ..super::VarArg::default()
        };
        let cv = |g: &[super::VarArg], o: &[super::VarArg]| super::class_vars(g, o).bits;
        // `<T extends E, U extends T, X extends Number> m(E, T, U, X, int, X[])`: `X` in
        // two parameters only as a lower bound (its erasure fits).
        let own = [
            v("T", Some("E"), &[("T", true), ("E", true)]),
            v("U", Some("T"), &[("U", true), ("T", true)]),
            v("X", None, &[("X", true)]),
        ];
        let generic = [
            v("E", None, &[("E", true)]),
            v("T", Some("E"), &[("T", true)]),
            v("U", Some("T"), &[("U", true)]),
            v("X", None, &[("X", true)]),
            other(&[]),
            v("X", None, &[("X", true)]),
        ];
        assert_eq!(cv(&generic, &own), 0b111);
        // `X extends Comparable<X>` instead: its erasure does not meet its bound.
        let own = [
            v("T", Some("E"), &[("T", true), ("E", true)]),
            v("U", Some("T"), &[("U", true), ("T", true)]),
            v("X", None, &[("X", true), ("X", false)]),
        ];
        assert_eq!(cv(&generic, &own), 0b101111);
        // `<T> m(T, List<T>)`: inferred; `<T> m(T, int)`: its erasure; `<T, U extends T>
        // m(U, List<T>)`: by way of its bound.
        let own = [v("T", None, &[("T", true)])];
        assert_eq!(
            cv(
                &[v("T", None, &[("T", true)]), other(&[("T", false)])],
                &own
            ),
            0b1
        );
        assert_eq!(cv(&[v("T", None, &[("T", true)]), other(&[])], &own), 0);
        let own = [
            v("T", None, &[("T", true)]),
            v("U", Some("T"), &[("U", true), ("T", true)]),
        ];
        assert_eq!(
            cv(
                &[v("U", Some("T"), &[("U", true)]), other(&[("T", false)])],
                &own
            ),
            0b1
        );
        // `<T, U extends T> m(T, U)`: `U` gives `T` a lower bound only: its erasure.
        assert_eq!(
            cv(
                &[
                    v("T", None, &[("T", true)]),
                    v("U", Some("T"), &[("U", true)])
                ],
                &own
            ),
            0
        );
        // `<T, U extends List<T>> m(T, U)`: `T` named by the bound of `U` (inferred);
        // `U extends List<? extends T>`: a lower bound only.
        let generic = [v("T", None, &[("T", true)]), v("U", None, &[("U", true)])];
        let own = [
            v("T", None, &[("T", true)]),
            v("U", None, &[("U", true), ("T", false)]),
        ];
        assert_eq!(cv(&generic, &own), 0b1);
        let own = [
            v("T", None, &[("T", true)]),
            v("U", None, &[("U", true), ("T", true)]),
        ];
        assert_eq!(cv(&generic, &own), 0);
        // Bounds in a cycle: not the class's.
        let own = [v("A", Some("B"), &[]), v("B", Some("A"), &[])];
        assert_eq!(cv(&[v("A", Some("B"), &[("A", true)])], &own), 0);
        // `<T extends Number & Runnable> m(T, T[], T)`: erased to `Number`, which does not
        // meet `Runnable`: both (not for the array); none once inferred, or where a bound
        // is not a class.
        let classes = |c: &[Option<&str>]| c.iter().map(|x| x.map(Into::into)).collect();
        let t = super::VarArg {
            classes: classes(&[Some("java.lang.Number"), Some("java.lang.Runnable")]),
            ..v("T", None, &[("T", true)])
        };
        let array = super::VarArg {
            array: true,
            ..v("T", None, &[("T", true)])
        };
        let generic = [
            v("T", None, &[("T", true)]),
            array,
            v("T", None, &[("T", true)]),
        ];
        let both: Box<[Box<str>]> = ["java.lang.Number".into(), "java.lang.Runnable".into()].into();
        assert_eq!(
            super::class_vars(&generic, std::slice::from_ref(&t)),
            super::ParamVars {
                bits: 0,
                bounds: vec![(0, both.clone()), (2, both)],
            }
        );
        let generic = [v("T", None, &[("T", true)]), other(&[("T", false)])];
        assert_eq!(
            super::class_vars(&generic, std::slice::from_ref(&t)),
            super::ParamVars {
                bits: 0b1,
                bounds: Vec::new(),
            }
        );
        let t = super::VarArg {
            classes: classes(&[Some("java.lang.Number"), None]),
            ..t
        };
        assert!(super::class_vars(&[v("T", None, &[("T", true)])], &[t]).is_empty());
        // `<U extends Number & Runnable, T extends U> m(T)`: `U`'s bounds.
        let u = super::VarArg {
            classes: classes(&[Some("java.lang.Number"), Some("java.lang.Runnable")]),
            ..v("U", None, &[("U", true)])
        };
        let own = [u, v("T", Some("U"), &[("T", true), ("U", true)])];
        assert_eq!(
            super::class_vars(&[v("T", Some("U"), &[("T", true)])], &own).bounds,
            vec![(
                0,
                ["java.lang.Number".into(), "java.lang.Runnable".into()].into()
            )]
        );
        // One bound: its erasure.
        let t = super::VarArg {
            classes: classes(&[Some("java.lang.Number")]),
            ..v("T", None, &[("T", true)])
        };
        assert!(super::class_vars(&[v("T", None, &[("T", true)])], &[t]).is_empty());
        // Read: `(T[], T)`, the first an array.
        let names: Vec<Box<str>> = Vec::new();
        let mut r = super::R {
            d: &[2, 5, 2, 1, b'T', 0, 2, 1, b'T', 0],
            p: 0,
        };
        let read = r.var_list(&names, false).unwrap();
        assert_eq!(
            read.iter().map(|a| a.array).collect::<Vec<_>>(),
            [true, false]
        );
    }
}
