//! Name hints: original names from a ProGuard/R8 `mapping.txt`, and readable aliases for
//! short obfuscated names (`--deobf`).
//!
//! Hints are keyed by the names in the dex (raw Java names with `$`). Member signatures use
//! the same format as [`crate::members`]: field type, or `(p1,p2)ret`.

use std::collections::HashMap;

/// Original names by obfuscated name.
#[derive(Default, Debug, Clone)]
pub struct Mapping {
    /// Obfuscated class -> original class (raw Java names).
    pub classes: HashMap<String, String>,
    /// (obfuscated class, obfuscated name, obfuscated type) -> original name.
    pub fields: HashMap<(String, String, String), String>,
    /// (obfuscated class, obfuscated name, obfuscated descriptor) -> original name.
    pub methods: HashMap<(String, String, String), String>,
    /// Source line ranges of methods, keyed like `methods`.
    pub lines: HashMap<(String, String, String), Vec<LineRange>>,
    /// Obfuscated class -> original source file name (R8 `sourceFile` metadata).
    pub source_files: HashMap<String, String>,
}

/// Lines `start..=end` of the dex map to original lines `orig_start..=orig_end`; a single
/// original line takes the whole range (code inlined from another line).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineRange {
    pub start: u32,
    pub end: u32,
    pub orig_start: u32,
    pub orig_end: u32,
}

impl LineRange {
    fn map(&self, line: u32) -> Option<u32> {
        if line < self.start || line > self.end {
            return None;
        }
        if self.orig_end == self.orig_start {
            return Some(self.orig_start);
        }
        Some(
            self.orig_start
                .saturating_add(line - self.start)
                .min(self.orig_end),
        )
    }
}

/// Original line of `line` in a method with these ranges (unchanged if none covers it).
pub fn map_line(ranges: &[LineRange], line: u32) -> u32 {
    ranges.iter().find_map(|r| r.map(line)).unwrap_or(line)
}

/// A method line of a mapping file, kept until the next line shows whether it was an
/// inlined frame.
struct Pending {
    range: String,
    key: (String, String, String),
    name: String,
    lines: Option<LineRange>,
}

/// A line of a mapping file that could not be read: (line number, text).
#[derive(Debug)]
pub struct BadLine(pub usize, pub String);

impl Mapping {
    fn commit(&mut self, p: Option<Pending>) {
        let Some(mut p) = p else { return };
        // The outermost frame holds the code. A class-qualified name (`a.B.m`) is a method
        // moved here from another class (merging, outlining): its simple name applies.
        if let Some((_, simple)) = p.name.rsplit_once('.') {
            p.name = simple.to_string();
        }
        if p.name.is_empty() {
            return;
        }
        if let Some(r) = p.lines {
            self.lines.entry(p.key.clone()).or_default().push(r);
        }
        self.methods.entry(p.key).or_insert(p.name);
    }

    /// Parses ProGuard/R8 mapping text. Unreadable lines are returned, not fatal.
    pub fn parse_proguard(text: &str) -> (Mapping, Vec<BadLine>) {
        // First pass: classes, so member types can be translated to obfuscated names.
        let mut orig_to_obf: HashMap<&str, &str> = HashMap::new();
        let mut m = Mapping::default();
        let mut bad = Vec::new();
        for line in text.lines() {
            if line.starts_with([' ', '\t', '#']) || line.trim().is_empty() {
                continue;
            }
            if let Some((orig, obf)) = line
                .trim_end()
                .strip_suffix(':')
                .and_then(|l| l.split_once(" -> "))
            {
                orig_to_obf.insert(orig.trim(), obf.trim());
                m.classes
                    .insert(obf.trim().to_string(), orig.trim().to_string());
            }
        }
        let obf_type = |t: &str| -> String {
            let base = t.trim_end_matches("[]");
            let dims = &t[base.len()..];
            format!("{}{dims}", orig_to_obf.get(base).copied().unwrap_or(base))
        };
        let mut class: Option<&str> = None;
        // A method line waiting for the next line: consecutive lines with the same line
        // range and obfuscated name are one inline stack, innermost first, and only the
        // last one is the method that holds the code.
        let mut pending: Option<Pending> = None;
        // The last field line, and descriptors replaced by R8 `residualsignature` metadata:
        // (class, obfuscated name, descriptor from the original signature) -> residual.
        let mut last_field: Option<(String, String, String)> = None;
        let mut residual: HashMap<(String, String, String), String> = HashMap::new();
        for (n, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                // `# {"id":"com.android.tools.r8.residualsignature","signature":"(I)I"}` after
                // a member: its descriptor in the dex differs from the original signature.
                if trimmed.contains("\"id\":\"com.android.tools.r8.residualsignature\"")
                    && let Some(rest) = trimmed.split("\"signature\":\"").nth(1)
                    && let Some(desc) = rest.split('"').next()
                {
                    if let Some(p) = &mut pending
                        && let Some(sig) = jvm_method_sig(desc)
                    {
                        residual.insert(p.key.clone(), sig.clone());
                        p.key.2 = sig;
                    } else if let Some(f) = last_field.take()
                        && let Some(ty) = jvm_type(desc)
                        && let Some(name) = m.fields.remove(&f)
                    {
                        m.fields.insert((f.0, f.1, ty), name);
                    }
                }
                // R8 metadata after a class line: `# {"id":"sourceFile","fileName":"A.java"}`.
                if let Some(cls) = class
                    && trimmed.contains("\"id\":\"sourceFile\"")
                    && let Some(rest) = trimmed.split("\"fileName\":\"").nth(1)
                    && let Some(file) = rest.split('"').next()
                    && !file.is_empty()
                {
                    m.source_files.insert(cls.to_string(), file.to_string());
                }
                continue;
            }
            if trimmed.is_empty() {
                continue;
            }
            last_field = None;
            if !line.starts_with([' ', '\t']) {
                m.commit(pending.take());
                class = trimmed
                    .strip_suffix(':')
                    .and_then(|l| l.split_once(" -> "))
                    .map(|(_, obf)| obf.trim());
                if class.is_none() {
                    bad.push(BadLine(n + 1, line.to_string()));
                }
                continue;
            }
            let Some(cls) = class else { continue };
            let Some((left, obf_name)) = trimmed.split_once(" -> ") else {
                bad.push(BadLine(n + 1, line.to_string()));
                continue;
            };
            let obf = obf_name.trim();
            // `start:end:` line range before the member.
            let mut rest = left;
            let mut range: Vec<u32> = Vec::new();
            while let Some((head, tail)) = rest.split_once(':') {
                match head.parse() {
                    Ok(v) if !head.is_empty() && head.bytes().all(|b| b.is_ascii_digit()) => {
                        range.push(v);
                        rest = tail;
                    }
                    _ => break,
                }
            }
            let range_text = &left[..left.len() - rest.len()];
            // Original lines after a method: `...):c` or `...):c:d`.
            let mut orig: Vec<u32> = Vec::new();
            let member = match rest.rfind(')') {
                Some(close) => {
                    for p in rest[close + 1..].split(':').skip(1) {
                        match p.parse() {
                            Ok(v) => orig.push(v),
                            Err(_) => break,
                        }
                    }
                    &rest[..close + 1]
                }
                None => rest,
            };
            let Some((ty, decl)) = member.split_once(' ') else {
                bad.push(BadLine(n + 1, line.to_string()));
                continue;
            };
            if let Some(open) = decl.find('(') {
                let name = &decl[..open];
                let Some(close) = decl.find(')') else {
                    bad.push(BadLine(n + 1, line.to_string()));
                    continue;
                };
                let args: Vec<String> = decl[open + 1..close]
                    .split(',')
                    .filter(|a| !a.is_empty())
                    .map(|a| obf_type(a.trim()))
                    .collect();
                let desc = format!("({}){}", args.join(","), obf_type(ty));
                let lines = match range[..] {
                    [start, end] => {
                        let (orig_start, orig_end) = match orig[..] {
                            [c] => (c, c),
                            [c, d, ..] => (c, d),
                            _ => (start, end),
                        };
                        Some(LineRange {
                            start,
                            end,
                            orig_start,
                            orig_end,
                        })
                    }
                    _ => None,
                };
                let mut key = (cls.to_string(), obf.to_string(), desc);
                if let Some(r) = residual.get(&key) {
                    key.2 = r.clone();
                }
                let mut next = Pending {
                    range: range_text.to_string(),
                    key,
                    name: name.to_string(),
                    lines,
                };
                // An outer frame of the same stack replaces the inlined one.
                let same_stack = !range_text.is_empty()
                    && pending
                        .as_ref()
                        .is_some_and(|p| p.range == range_text && p.key.1 == obf);
                if same_stack {
                    // A synthesized outer frame has no line (`:0`): the inner frame's lines
                    // are the source lines of this code.
                    if let Some(prev) = &pending
                        && next
                            .lines
                            .is_some_and(|l| l.orig_start == 0 && l.orig_end == 0)
                        && prev.lines.is_some_and(|l| l.orig_start != 0)
                    {
                        next.lines = prev.lines;
                    }
                } else {
                    m.commit(pending.take());
                }
                pending = Some(next);
            } else {
                m.commit(pending.take());
                let name = decl.trim();
                if name.contains('.') {
                    continue;
                }
                let k = (cls.to_string(), obf.to_string(), obf_type(ty));
                m.fields.insert(k.clone(), name.to_string());
                last_field = Some(k);
            }
        }
        m.commit(pending.take());
        (m, bad)
    }
}

/// A JVM type descriptor (`I`, `[Ljava/lang/String;`) as a raw Java name.
fn jvm_type(d: &str) -> Option<String> {
    let dims = d.bytes().take_while(|&b| b == b'[').count();
    let base = match &d[dims..] {
        "Z" => "boolean".to_string(),
        "B" => "byte".to_string(),
        "S" => "short".to_string(),
        "C" => "char".to_string(),
        "I" => "int".to_string(),
        "J" => "long".to_string(),
        "F" => "float".to_string(),
        "D" => "double".to_string(),
        "V" => "void".to_string(),
        o => o.strip_prefix('L')?.strip_suffix(';')?.replace('/', "."),
    };
    Some(format!("{base}{}", "[]".repeat(dims)))
}

/// A JVM method descriptor `(ILa/B;)V` in the format of [`Mapping::methods`] keys.
fn jvm_method_sig(d: &str) -> Option<String> {
    let rest = d.strip_prefix('(')?;
    let (params, ret) = rest.split_once(')')?;
    let mut out = Vec::new();
    let b = params.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let start = i;
        while i < b.len() && b[i] == b'[' {
            i += 1;
        }
        if i < b.len() && b[i] == b'L' {
            i += params[i..].find(';')? + 1;
        } else {
            i += 1;
        }
        out.push(jvm_type(params.get(start..i)?)?);
    }
    Some(format!("({}){}", out.join(","), jvm_type(ret)?))
}

/// Settings for readable aliases of short names (`--deobf`), as in jadx: names shorter than
/// `min` or longer than `max` characters are renamed with a counter and their old name.
#[derive(Debug, Clone, Copy)]
pub struct Deobf {
    pub min: usize,
    pub max: usize,
}

impl Default for Deobf {
    fn default() -> Self {
        Deobf { min: 3, max: 64 }
    }
}

impl Deobf {
    pub fn wants(&self, name: &str) -> bool {
        let n = name.chars().count();
        n < self.min || n > self.max
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proguard_mapping() {
        let text = "\
# compiler: R8
com.example.Foo -> a.b:
# {\"id\":\"sourceFile\",\"fileName\":\"Foo.java\"}
    int count -> a
    1:5:void run(com.example.Foo,int[]):10:14 -> b
    6:6:void com.other.Inlined.x():3:3 -> b
    6:6:void run(com.example.Foo,int[]):15 -> b
    7:7:void helper():40:40 -> b
    7:7:void run(com.example.Foo,int[]):16:16 -> b
    java.lang.String name() -> c
com.example.Foo$Bar -> a.c:
";
        let (m, bad) = Mapping::parse_proguard(text);
        assert!(bad.is_empty(), "{bad:?}");
        assert_eq!(m.classes["a.b"], "com.example.Foo");
        assert_eq!(m.classes["a.c"], "com.example.Foo$Bar");
        assert_eq!(m.fields[&("a.b".into(), "a".into(), "int".into())], "count");
        assert_eq!(
            m.methods[&("a.b".into(), "b".into(), "(a.b,int[])void".into())],
            "run"
        );
        assert_eq!(
            m.methods[&("a.b".into(), "c".into(), "()java.lang.String".into())],
            "name"
        );
        assert_eq!(m.source_files["a.b"], "Foo.java");
        // Inlined frames (other class, or a method of this class) are not methods named `b`.
        assert!(
            !m.methods
                .contains_key(&("a.b".into(), "b".into(), "()void".into()))
        );
        let lines = &m.lines[&("a.b".into(), "b".into(), "(a.b,int[])void".into())];
        assert_eq!(map_line(lines, 3), 12);
        assert_eq!(map_line(lines, 6), 15);
        assert_eq!(map_line(lines, 7), 16);
        assert_eq!(map_line(lines, 99), 99);
        assert_eq!(
            jvm_method_sig("(I[Ljava/lang/String;J)V").as_deref(),
            Some("(int,java.lang.String[],long)void")
        );
        let (m, _) = Mapping::parse_proguard(
            "t.R -> a:\n    1:1:int first(int,int):5:5 -> a\n      # {\"id\":\"com.android.tools.r8.residualsignature\",\"signature\":\"(I)I\"}\n    2:2:int first(int,int):6:6 -> a\n    t.R$Color color -> b\n      # {\"id\":\"com.android.tools.r8.residualsignature\",\"signature\":\"I\"}\n    3:4:java.lang.String compute(java.lang.String):19:20 -> c\n    3:4:java.lang.String t.Alpha.compute(java.lang.String):0 -> c\n",
        );
        let k = ("a".to_string(), "a".to_string(), "(int)int".to_string());
        assert_eq!(m.methods[&k], "first");
        assert_eq!(map_line(&m.lines[&k], 2), 6);
        assert_eq!(m.fields[&("a".into(), "b".into(), "int".into())], "color");
        let k = (
            "a".to_string(),
            "c".to_string(),
            "(java.lang.String)java.lang.String".to_string(),
        );
        assert_eq!(m.methods[&k], "compute");
        assert_eq!(map_line(&m.lines[&k], 4), 20);
    }
}
