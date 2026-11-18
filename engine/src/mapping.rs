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
        let Some(p) = p else { return };
        // Methods of other classes (`a.B.m`) appear only as inlined frames.
        if p.name.contains('.') {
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
        for (n, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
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
                let next = Pending {
                    range: range_text.to_string(),
                    key: (cls.to_string(), obf.to_string(), desc),
                    name: name.to_string(),
                    lines,
                };
                // An outer frame of the same stack replaces the inlined one.
                let same_stack = !range_text.is_empty()
                    && pending
                        .as_ref()
                        .is_some_and(|p| p.range == range_text && p.key.1 == obf);
                if !same_stack {
                    m.commit(pending.take());
                }
                pending = Some(next);
            } else {
                m.commit(pending.take());
                let name = decl.trim();
                if name.contains('.') {
                    continue;
                }
                m.fields.insert(
                    (cls.to_string(), obf.to_string(), obf_type(ty)),
                    name.to_string(),
                );
            }
        }
        m.commit(pending.take());
        (m, bad)
    }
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
    }
}
