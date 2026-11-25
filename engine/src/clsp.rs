//! Platform classpath (Android SDK classes) loaded from the bundled `core.jcst` data.

use std::collections::HashMap;

use crate::{Error, Result};

static CORE_JCST: &[u8] = include_bytes!("../data/core.jcst");

/// One platform class: direct parents (erased, superclass first) and methods by key
/// `name(param,types)` with their access flags, the exceptions those declaring any
/// declare thrown (a type variable as its erasure), and for those taking a type variable
/// (of the class or the method, or an array of one) which parameters do (bit `k` for
/// parameter `k`, the first 64).
#[derive(Debug, Default)]
pub struct ClspClass {
    pub name: Box<str>,
    pub parents: Vec<Box<str>>,
    pub methods: HashMap<Box<str>, u32>,
    pub throws: HashMap<Box<str>, Box<[Box<str>]>>,
    pub var_params: HashMap<Box<str>, u64>,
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

    /// Whether the type at the reader is a type variable or an array of one.
    fn at_var(&self) -> bool {
        let mut p = self.p;
        loop {
            match self.d.get(p).map(|&b| b as i8) {
                Some(2) => return true,
                Some(5) => p += 1,
                _ => return false,
            }
        }
    }

    /// A list of types as [`Self::arg_list`] reads it: which are type variables (or
    /// arrays of ones), bit `k` for entry `k`.
    fn var_list(&mut self, names: &[Box<str>]) -> Result<u64> {
        let n = self.i8()?;
        let mut vars = 0u64;
        for k in 0..n.max(0) {
            if self.at_var() && k < 64 {
                vars |= 1 << k;
            }
            self.arg_type(names)?;
        }
        Ok(vars)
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
    for _ in 0..count {
        r.i32()?; // access flags
        r.u8()?; // source
        names.push(r.string()?.into_boxed_str());
    }
    let mut classes = Vec::with_capacity(count);
    for name in &names {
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
            let vars = r.var_list(&names)?; // generic args
            r.arg_type(&names)?; // generic return
            r.arg_list(&names)?; // type parameters
            let flags = r.i32()? as u32;
            // A type variable thrown is stored erased (as Java counts it on a raw type).
            let thrown = r.arg_list(&names)?;
            let key: Box<str> = format!("{mname}({})", args.join(",")).into();
            if !thrown.is_empty() {
                throws.insert(key.clone(), thrown.into_iter().map(Into::into).collect());
            }
            if vars != 0 {
                var_params.insert(key.clone(), vars);
            }
            methods.insert(key, flags);
        }
        classes.push(ClspClass {
            name: name.clone(),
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
        // Parameters taking a type variable: of the class (`K`, `V`, `E`, `T`), of the
        // method (`<T> T[] toArray(T[])`, an array of one); none in a class without.
        let em = cp.get("java.util.EnumMap").unwrap();
        assert_eq!(
            em.var_params.get("put(java.lang.Enum,java.lang.Object)"),
            Some(&0b11)
        );
        let en = cp.get("java.lang.Enum").unwrap();
        assert_eq!(en.var_params.get("compareTo(java.lang.Enum)"), Some(&1));
        let cmp = cp.get("java.lang.Comparable").unwrap();
        assert_eq!(cmp.var_params.get("compareTo(java.lang.Object)"), Some(&1));
        assert_eq!(al.var_params.get("toArray(java.lang.Object[])"), Some(&1));
        assert_eq!(al.var_params.get("get(int)"), None);
        let file = cp.get("java.io.File").unwrap();
        assert!(file.var_params.is_empty());
    }
}
