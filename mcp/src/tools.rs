//! The tools an agent may call, over one input kept open in a session.
//!
//! Each tool takes JSON arguments and gives text (JSON for lists), or an error text the
//! agent reads. New abilities come as new tools; a tool's arguments only ever gain
//! optional ones.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use engine::driver::ClassIndex;
use engine::session::Session;
use serde_json::{Value, json};

/// How to use the tools, given to the agent when it connects.
pub const INSTRUCTIONS: &str = "Decompiles Android apps (apk, apks, xapk, aab, dex, jar, class) to Java for \
static analysis. Call open_input with a file's path first; then list_packages and list_classes to find \
classes, and class_source to read one (a nested class gives its top-level class's file), class_smali to read \
its smali (the bytecode as disassembled from the dex); search_code finds text or a regular expression in all \
the code (it decompiles every class, so it takes a while on a big app). \
Classes are named as in the output (a.b.C.D for a nested class D) or as in the input (a.b.C$D).";

/// Most lines of a class's file given when no range is asked for.
const LINES: usize = 1500;
/// Most classes one listing gives.
const LISTED: usize = 1000;
/// Hits one search gives unless asked for another number, and the most it gives.
const HITS: usize = 100;
const MOST_HITS: usize = 1000;
/// Seconds one search runs unless asked for another number, and the most it may.
const SECONDS: u64 = 50;
const MOST_SECONDS: u64 = 600;

/// The input open (if any) and how to find its classes.
#[derive(Default)]
pub struct Server {
    open: Option<Input>,
}

struct Input {
    path: PathBuf,
    session: Session,
    classes: Vec<ClassIndex>,
    /// Output and input names -> position.
    by_name: HashMap<String, usize>,
}

/// The tools, as listed to the agent.
pub fn list() -> Value {
    json!([
        {
            "name": "open_input",
            "description": "Opens an input to decompile (the one open before is closed): an apk, apks, xapk, \
    aab, dex, jar or class file. Gives its number of classes and what loading it reported.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string", "description": "Path of the file" } },
                "required": ["path"]
            }
        },
        {
            "name": "list_packages",
            "description": "Packages of the input open, each with its number of top-level classes, sorted.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prefix": { "type": "string", "description": "Only packages starting with this" }
                }
            }
        },
        {
            "name": "list_classes",
            "description": "Classes of the input open, by their output names, sorted: top-level ones unless \
    nested is true. At most 1000 at a time; total gives how many matched.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "package": { "type": "string", "description": "Only classes directly in this package" },
                    "filter": { "type": "string", "description": "Only names containing this (any case)" },
                    "nested": { "type": "boolean", "description": "Nested classes too" },
                    "offset": { "type": "integer", "minimum": 0 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000 }
                }
            }
        },
        {
            "name": "class_source",
            "description": "The Java file decompiled for a class (for a nested class, its top-level class's \
    file). At most 1500 lines unless a range is given; the first line tells which lines of how many.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Output name (a.b.C.D) or input name (a.b.C$D)" },
                    "start_line": { "type": "integer", "minimum": 1 },
                    "end_line": { "type": "integer", "minimum": 1 }
                },
                "required": ["name"]
            }
        },
        {
            "name": "class_smali",
            "description": "The smali of a class's file (of a class read from dex; for a nested class, its \
    top-level class's file): of the top-level class, then of each class nested in it, each after a line \
    `###### Class <output name> (<input name>)`. At most 1500 lines unless a range is given; the first \
    line tells which lines of how many.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Output name (a.b.C.D) or input name (a.b.C$D)" },
                    "start_line": { "type": "integer", "minimum": 1 },
                    "end_line": { "type": "integer", "minimum": 1 }
                },
                "required": ["name"]
            }
        },
        {
            "name": "search_code",
            "description": "Finds text (or a regular expression) in the Java decompiled for the input open, \
    every class's file in order of file name. Gives each hit's class, line (from 1), column on that line \
    (from 1) and the line's text (trimmed; of a long line, a part around the hit), with the column it \
    starts at. Each class is decompiled \
    to search it, so a big app takes a while (tens of seconds to minutes): it stops at limit hits (100 \
    unless asked, up to 1000) or after seconds (50 unless asked, up to 600), giving what it found; stopped \
    tells why (limit: more may be found after the hits given; time: classes_searched of classes_in_all \
    were; cancelled), or is null when all were searched. Progress is notified when asked for.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Text to find, or a regular expression if regex is true" },
                    "regex": { "type": "boolean", "description": "query is a regular expression (Rust regex syntax)" },
                    "ignore_case": { "type": "boolean", "description": "Any case matches" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000 },
                    "seconds": { "type": "integer", "minimum": 1, "maximum": 600 }
                },
                "required": ["query"]
            }
        }
    ])
}

impl Server {
    /// Answers a call of tool `name`: its text or an error text; None for no such tool.
    /// A long one calls `meanwhile` with its progress (done, of in all) now and then,
    /// and stops when it gives true (cancelled).
    pub fn call(
        &mut self,
        name: &str,
        args: &Value,
        meanwhile: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Option<Result<String, String>> {
        Some(match name {
            "open_input" => match string(args, "path") {
                Some(p) => self.open(PathBuf::from(p)),
                None => Err("path is needed".into()),
            },
            "list_packages" => self.input().map(|i| i.packages(string(args, "prefix"))),
            "list_classes" => self.input().map(|i| i.classes(args)),
            "class_source" => self.input().and_then(|i| i.source(args)),
            "class_smali" => self.input().and_then(|i| i.smali(args)),
            "search_code" => self.input().and_then(|i| i.search(args, meanwhile)),
            _ => return None,
        })
    }

    /// Opens `path` (closing the input open before), and tells what was found.
    pub fn open(&mut self, path: PathBuf) -> Result<String, String> {
        // The one before freed first: two inputs in memory at once may not fit.
        let before = self.open.take().map(|i| i.path);
        let opts = Session::options(true);
        let opening = match engine::cache::default_root() {
            Some(root) => {
                Session::open_cached(vec![path.clone()], opts, &root, engine::cache::DEFAULT_SIZE)
            }
            None => Session::open(vec![path.clone()], opts),
        };
        let (session, opened) = opening.map_err(|e| {
            let mut text = engine::error_chain(&e);
            if let Some(b) = before {
                text.push_str(&format!(
                    " (the input open before, {}, was closed: open it again to go on with it)",
                    b.display()
                ));
            }
            text
        })?;
        let classes = opened.classes;
        let mut by_name = HashMap::new();
        for (i, c) in classes.iter().enumerate() {
            by_name.entry(c.raw.clone()).or_insert(i);
            by_name.entry(c.display.clone()).or_insert(i);
        }
        let warnings: Vec<String> = opened
            .report
            .warnings
            .iter()
            .map(|w| format!("{w:?}"))
            .collect();
        let failures: Vec<Value> = opened
            .report
            .failures
            .iter()
            .map(|f| json!({ "class": f.class, "error": engine::error_chain(&f.error) }))
            .collect();
        let text = json!({
            "path": path.display().to_string(),
            "classes": classes.len(),
            "top_level_classes": classes.iter().filter(|c| c.top.is_none()).count(),
            "warnings": warnings.iter().take(20).collect::<Vec<_>>(),
            "warnings_in_all": warnings.len(),
            "failures": failures.iter().take(20).collect::<Vec<_>>(),
            "failures_in_all": failures.len(),
            "stored_files": match &opened.store {
                engine::session::Store::Open { classes, .. } => json!(classes),
                engine::session::Store::Failed(e) => json!(format!("none: {}", engine::error_chain(e))),
                engine::session::Store::Busy => json!("none: another session has this input open"),
                engine::session::Store::Changed => json!("none: the input changed while it was opened"),
                engine::session::Store::Off => json!("none"),
            },
        })
        .to_string();
        self.open = Some(Input {
            path,
            session,
            classes,
            by_name,
        });
        Ok(text)
    }

    fn input(&self) -> Result<&Input, String> {
        self.open
            .as_ref()
            .ok_or_else(|| "no input open: call open_input first".to_string())
    }
}

impl Input {
    fn packages(&self, prefix: Option<&str>) -> String {
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for c in self.classes.iter().filter(|c| c.top.is_none()) {
            let pkg = package(&c.display);
            if prefix.is_none_or(|p| pkg.starts_with(p)) {
                *count.entry(pkg).or_default() += 1;
            }
        }
        let packages: Vec<Value> = count
            .into_iter()
            .map(|(p, n)| json!({ "package": p, "classes": n }))
            .collect();
        json!({ "input": self.path.display().to_string(), "packages": packages }).to_string()
    }

    fn classes(&self, args: &Value) -> String {
        let pkg = string(args, "package");
        let filter = string(args, "filter").map(str::to_lowercase);
        let nested = args.get("nested").and_then(Value::as_bool).unwrap_or(false);
        let offset = number(args, "offset").unwrap_or(0);
        let limit = number(args, "limit").unwrap_or(LISTED).clamp(1, LISTED);
        let mut names: Vec<&str> = self
            .classes
            .iter()
            .filter(|c| {
                (nested || c.top.is_none())
                    && pkg.is_none_or(|p| package(&c.display) == p)
                    && filter
                        .as_deref()
                        .is_none_or(|f| c.display.to_lowercase().contains(f))
            })
            .map(|c| c.display.as_str())
            .collect();
        names.sort_unstable();
        let total = names.len();
        let shown: Vec<&str> = names.into_iter().skip(offset).take(limit).collect();
        json!({ "total": total, "offset": offset, "classes": shown }).to_string()
    }

    /// The class named by argument `name`.
    fn class(&self, args: &Value) -> Result<&ClassIndex, String> {
        let name = string(args, "name").ok_or("name is needed")?;
        self.by_name
            .get(name)
            .and_then(|i| self.classes.get(*i))
            .ok_or_else(|| format!("no class {name} in the input (list_classes finds names)"))
    }

    fn source(&self, args: &Value) -> Result<String, String> {
        let class = self.class(args)?;
        let text = self
            .session
            .class_text(&class.raw)
            .map_err(|e| engine::error_chain(&e))?
            .ok_or_else(|| format!("no class {} in the input", class.display))?;
        let file = class.file.to_string_lossy().replace('\\', "/");
        let mut notes = Vec::new();
        if text.lookups_out {
            notes.push("[some calls are written without their targets' types: the input's budget for looking them up ran out]".to_string());
        }
        for f in &text.failures {
            notes.push(format!(
                "[class {} failed: {}]",
                f.class,
                engine::error_chain(&f.error)
            ));
        }
        lines_of(&text.text, &file, &notes, args)
    }

    fn smali(&self, args: &Value) -> Result<String, String> {
        let class = self.class(args)?;
        let text = self
            .session
            .class_smali(&class.raw)
            .map_err(|e| engine::error_chain(&e))?
            .ok_or_else(|| {
                format!(
                    "no smali of {}: it was read from a class file, not from dex",
                    class.display
                )
            })?;
        let top = class.top.as_deref().unwrap_or(&class.raw);
        lines_of(&text.text, &format!("the smali of {top}"), &[], args)
    }
}

/// Lines `start_line` to `end_line` of `text` (by default, the first [`LINES`] from
/// `start_line`), after a line telling which of how many in `file`, then `notes`.
fn lines_of(text: &str, file: &str, notes: &[String], args: &Value) -> Result<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    let first = number(args, "start_line").unwrap_or(1).max(1);
    let last = number(args, "end_line")
        .unwrap_or(first.saturating_add(LINES - 1))
        .min(lines.len());
    if first > last && first <= lines.len() {
        return Err(format!("end_line {last} is before start_line {first}"));
    }
    let mut out = if first > last {
        format!("[no line {first} in {file}: it has {}]\n", lines.len())
    } else {
        format!("[lines {first}-{last} of {} in {file}]\n", lines.len())
    };
    for n in notes {
        out.push_str(n);
        out.push('\n');
    }
    for line in lines.iter().take(last).skip(first - 1) {
        out.push_str(line);
        out.push('\n');
    }
    Ok(out)
}

impl Input {
    fn search(
        &self,
        args: &Value,
        meanwhile: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<String, String> {
        use engine::session::SearchEvent;
        use std::sync::atomic::Ordering::Relaxed;
        use std::sync::mpsc::RecvTimeoutError;
        use std::time::{Duration, Instant};
        let text = string(args, "query").ok_or("query is needed")?;
        let flag = |k: &str| args.get(k).and_then(Value::as_bool).unwrap_or(false);
        let limit = number(args, "limit").unwrap_or(HITS).clamp(1, MOST_HITS);
        let seconds = args
            .get("seconds")
            .and_then(Value::as_u64)
            .unwrap_or(SECONDS)
            .clamp(1, MOST_SECONDS);
        let until = Instant::now() + Duration::from_secs(seconds);
        let search = self
            .session
            .search(engine::search::Query {
                text: text.to_string(),
                regex: flag("regex"),
                ignore_case: flag("ignore_case"),
                limit,
            })
            .map_err(|e| engine::error_chain(&e))?;
        let mut hits = Vec::new();
        // Why it stopped short, if it did of itself or was cancelled.
        let mut why: Option<&str> = None;
        let mut checked = Instant::now();
        loop {
            let event = search.events().recv_timeout(Duration::from_millis(100));
            if why.is_none() && checked.elapsed() >= Duration::from_millis(100) {
                checked = Instant::now();
                let p = &search.progress;
                if meanwhile(p.done.load(Relaxed), p.total.load(Relaxed)) {
                    why = Some("cancelled");
                } else if Instant::now() >= until {
                    why = Some("time");
                }
                if why.is_some() {
                    search.cancel();
                }
            }
            let event = match event {
                Ok(e) => e,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("the search ended without an answer (the input was closed)".into());
                }
            };
            match event {
                SearchEvent::Hit(h) => {
                    let class = self
                        .by_name
                        .get(&h.class)
                        .and_then(|i| self.classes.get(*i));
                    hits.push(json!({
                        "class": class.map_or(h.class.as_str(), |c| c.display.as_str()),
                        "file": class.map(|c| c.file.to_string_lossy().replace('\\', "/")),
                        "line": h.line,
                        "column": h.start + 1,
                        "text": h.text.trim(),
                        "text_column": h.text_start
                            + h.text.chars().take_while(|c| c.is_whitespace()).count()
                            + 1,
                    }));
                }
                SearchEvent::Done(r) => {
                    let done = r.map_err(|e| engine::error_chain(&e))?;
                    // (All searched, it did not stop, whatever was asked meanwhile.)
                    let stopped = if done.stopped {
                        why.or((done.hits >= limit).then_some("limit"))
                    } else {
                        None
                    };
                    return Ok(json!({
                        "hits": hits,
                        "classes_searched": done.classes,
                        "classes_in_all": search.progress.total.load(Relaxed),
                        "classes_failed": done.failed,
                        "stopped": stopped,
                    })
                    .to_string());
                }
            }
        }
    }
}

/// The package of a top-level class's output name (empty for the default package).
fn package(display: &str) -> &str {
    display.rsplit_once('.').map(|(p, _)| p).unwrap_or("")
}

fn string<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn number(args: &Value, key: &str) -> Option<usize> {
    args.get(key)
        .and_then(Value::as_u64)
        .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_of_names() {
        assert_eq!(package("a.b.C"), "a.b");
        assert_eq!(package("C"), "");
    }

    #[test]
    fn no_input_open() {
        let mut s = Server::default();
        let args = json!({ "name": "a.B" });
        let mut quiet = |_: usize, _: usize| false;
        assert!(
            matches!(s.call("class_source", &args, &mut quiet), Some(Err(e)) if e.contains("open_input"))
        );
        assert!(
            matches!(s.call("class_smali", &args, &mut quiet), Some(Err(e)) if e.contains("open_input"))
        );
        assert!(s.call("nope", &args, &mut quiet).is_none());
        assert!(matches!(
            s.call("open_input", &json!({}), &mut quiet),
            Some(Err(_))
        ));
    }
}
