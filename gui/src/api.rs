//! What the window may ask of the engine: each command a typed request and answer.
//!
//! The window sees only these shapes (serialized), never engine types, so the engine can
//! change underneath while they stay. New abilities come as new commands; a shape that
//! must change gets a new command beside the old one.

use std::sync::{Arc, Mutex};

use engine::session::Session;
use serde::Serialize;
use tauri::State;

/// The input open in the window, if any.
#[derive(Default)]
pub struct Open {
    session: Mutex<Option<Arc<Session>>>,
    /// The path of the input open, made absolute (links followed) where it can be.
    path: Mutex<Option<std::path::PathBuf>>,
    /// The progress (and cancel flag) of the search running, if any.
    search: Mutex<Option<Arc<engine::search::Progress>>>,
}

impl Open {
    /// The path of the input open, if any.
    pub fn input_path(&self) -> Option<std::path::PathBuf> {
        self.path.lock().ok()?.clone()
    }
}

/// A place a search found.
#[derive(Serialize)]
pub struct SearchHit {
    /// Raw name of the top-level class whose file it is in.
    class: String,
    /// Line from 1; the match's start and end on it, in characters.
    line: usize,
    start: usize,
    end: usize,
    /// The line, or a part of a long one, and where that starts on it (in characters).
    text: String,
    text_start: usize,
}

/// What a search sends the window while it runs.
#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SearchMessage {
    /// Hits found since the last message (in order), and classes searched so far.
    Hits {
        hits: Vec<SearchHit>,
        done: usize,
        total: usize,
    },
    /// The end: how it went, or why it could not run.
    Done {
        classes: usize,
        failed: usize,
        hits: usize,
        stopped: bool,
        error: Option<String>,
        ms: f64,
    },
}

/// A class of the input open.
#[derive(Serialize)]
pub struct ClassEntry {
    /// As in the input, with `$` (what other commands take).
    raw: String,
    /// As written in the output.
    display: String,
    /// File of its top-level class, `/`-separated.
    file: String,
    /// Dex it was read from (empty for a class file).
    dex: String,
    /// Raw name of the top-level class whose file it is written in; None for a
    /// top-level class (one with a file of its own).
    top_class: Option<String>,
    /// Raw names of its direct supertypes (superclass first).
    supers: Vec<String>,
    /// A member class declared `private` (not inherited).
    private_member: bool,
}

/// What opening an input found.
#[derive(Serialize)]
pub struct Opened {
    path: String,
    classes: Vec<ClassEntry>,
    warnings: Vec<String>,
    failures: Vec<Failure>,
    ms: f64,
    /// How the store of written code went: its files found, or why there is none.
    store: String,
}

#[derive(Serialize)]
pub struct Failure {
    class: String,
    error: String,
}

/// A class's file as written.
#[derive(Serialize)]
pub struct ClassText {
    text: String,
    failures: Vec<Failure>,
    lookups_out: bool,
}

/// A class's file as written, and where it names a class, field or method.
#[derive(Serialize)]
pub struct ClassCode {
    text: String,
    failures: Vec<Failure>,
    lookups_out: bool,
    /// In order of place, none overlapping.
    marks: Vec<CodeMark>,
    /// Marking the text failed (it has no marks).
    unmarked: bool,
}

/// A name in a file and what it names.
#[derive(Serialize)]
pub struct CodeMark {
    /// Its place in the text, in UTF-16 units (as the window's strings count).
    start: usize,
    end: usize,
    /// Where that is declared, not used.
    declared: bool,
    /// `class`, `field` or `method`.
    kind: &'static str,
    /// Raw name of the class it is (`class`) or is of.
    class: String,
    /// What it names, the same for every place naming it: `c:<class>`,
    /// `f:<class>.<name>:<type>` or `m:<class>.<name><descriptor>` (raw, as in the dex).
    key: String,
}

/// The marks of `text` (places in bytes) with places in UTF-16 units, in order; one
/// before the end of the one before it, of no characters, or not on the text's characters,
/// left out.
fn code_marks(text: &str, mut marks: Vec<engine::meta::Mark>) -> Vec<CodeMark> {
    use engine::meta::Node;
    marks.sort_by_key(|m| m.start);
    let mut out = Vec::with_capacity(marks.len());
    // Bytes and units counted so far, along the text once.
    let (mut byte, mut unit) = (0usize, 0usize);
    for m in marks {
        let (Some(before), Some(name)) = (text.get(byte..m.start), text.get(m.start..m.end)) else {
            continue;
        };
        // (One of no characters names nothing; the window tells marks apart by their ends.)
        if name.is_empty() {
            continue;
        }
        let start = unit + before.encode_utf16().count();
        let end = start + name.encode_utf16().count();
        (byte, unit) = (m.end, end);
        let (kind, class, key) = match m.node {
            Node::Class(c) => ("class", c.clone(), format!("c:{c}")),
            Node::Field { class, name, ty } => {
                let key = format!("f:{class}.{name}:{ty}");
                ("field", class, key)
            }
            Node::Method { class, name, desc } => {
                let key = format!("m:{class}.{name}{desc}");
                ("method", class, key)
            }
        };
        out.push(CodeMark {
            start,
            end,
            declared: m.declared,
            kind,
            class,
            key,
        });
    }
    out
}

/// The smali of a class's file, and the line (from 0) heading each class in it.
#[derive(Serialize)]
pub struct Smali {
    text: String,
    heads: Vec<SmaliHead>,
}

#[derive(Serialize)]
pub struct SmaliHead {
    raw: String,
    line: usize,
}

fn failures(fs: &[engine::driver::ClassFailure]) -> Vec<Failure> {
    fs.iter()
        .map(|f| Failure {
            class: f.class.clone(),
            error: engine::error_chain(&f.error),
        })
        .collect()
}

/// Asks for an input file; None when none is chosen.
#[tauri::command]
pub async fn pick_input(app: tauri::AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    let file = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .add_filter(
                "Android code",
                &["apk", "apks", "xapk", "aab", "dex", "jar", "class", "zip"],
            )
            .blocking_pick_file()
    })
    .await
    .ok()??;
    file.into_path().ok().map(|p| p.display().to_string())
}

/// Opens input `path` (the one open before is closed).
#[tauri::command]
pub async fn open(state: State<'_, Open>, path: String) -> Result<Opened, String> {
    let input = std::path::PathBuf::from(&path);
    let t = std::time::Instant::now();
    // The same input opened again: the one open closed first, so that its store (held
    // while it is open) is found. Another input: the one open kept until this one is.
    let opened_path = std::fs::canonicalize(&input).unwrap_or_else(|_| input.clone());
    let same = state.path.lock().map_err(|e| e.to_string())?.as_ref() == Some(&opened_path);
    if same {
        // Its search stopped, and the requests running on it let finish (each holds the
        // session), so that it is closed here and not by the last of them later.
        if let Some(p) = state.search.lock().map_err(|e| e.to_string())?.take() {
            p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        *state.path.lock().map_err(|e| e.to_string())? = None;
        let old = state.session.lock().map_err(|e| e.to_string())?.take();
        if let Some(old) = old {
            let _ = tauri::async_runtime::spawn_blocking(move || close(old)).await;
        }
    }
    let (session, opened) =
        tauri::async_runtime::spawn_blocking(move || match engine::cache::default_root() {
            Some(root) => Session::open_cached(
                vec![input],
                Session::options(true),
                &root,
                engine::cache::DEFAULT_SIZE,
            ),
            None => Session::open(vec![input], Session::options(true)),
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| engine::error_chain(&e))?;
    let before = {
        let mut slot = state.session.lock().map_err(|e| e.to_string())?;
        slot.replace(Arc::new(session))
    };
    *state.path.lock().map_err(|e| e.to_string())? = Some(opened_path);
    // The one before freed off this thread (its worker joined).
    if let Some(old) = before {
        tauri::async_runtime::spawn_blocking(move || drop(old));
    }
    Ok(Opened {
        path,
        classes: opened
            .classes
            .into_iter()
            .map(|c| ClassEntry {
                raw: c.raw,
                display: c.display,
                file: c.file.to_string_lossy().replace('\\', "/"),
                dex: c.dex,
                top_class: c.top,
                supers: c.supers,
                private_member: c.private_member,
            })
            .collect(),
        warnings: opened
            .report
            .warnings
            .iter()
            .map(|w| format!("{w:?}"))
            .collect(),
        failures: failures(&opened.report.failures),
        ms: t.elapsed().as_secs_f64() * 1000.0,
        store: store_text(&opened.store),
    })
}

/// Closes `session` once no request holds it any more (waiting a few seconds at most;
/// after that, it is closed by the last request holding it).
fn close(mut session: Arc<Session>) {
    for _ in 0..100 {
        match Arc::try_unwrap(session) {
            Ok(s) => return drop(s),
            Err(held) => session = held,
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Whether an input is open (one that failed to open again after it was closed is not).
#[tauri::command]
pub fn is_open(state: State<'_, Open>) -> Result<bool, String> {
    Ok(state.session.lock().map_err(|e| e.to_string())?.is_some())
}

/// What a user is told of an input's store of written code.
fn store_text(store: &engine::session::Store) -> String {
    use engine::session::Store;
    match store {
        Store::Off => String::new(),
        Store::Busy => "no code stored: another window has this input open".into(),
        Store::Failed(e) => format!("no code stored: {}", engine::error_chain(e)),
        Store::Changed => "no code stored: the input changed while it was opened".into(),
        Store::Open { classes: 0, .. } => "code stored as it is written".into(),
        Store::Open { classes, .. } => format!("{classes} files stored"),
    }
}

/// The file written for class `raw` of the input open; None when it has no such class.
#[tauri::command]
pub async fn class_text(state: State<'_, Open>, raw: String) -> Result<Option<ClassText>, String> {
    let session = state
        .session
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or("no input open")?;
    let text = tauri::async_runtime::spawn_blocking(move || session.class_text(&raw))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| engine::error_chain(&e))?;
    Ok(text.map(|t| ClassText {
        failures: failures(&t.failures),
        text: t.text,
        lookups_out: t.lookups_out,
    }))
}

/// The file written for class `raw` of the input open and where it names what; None when
/// it has no such class.
#[tauri::command]
pub async fn class_code(state: State<'_, Open>, raw: String) -> Result<Option<ClassCode>, String> {
    let session = state
        .session
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or("no input open")?;
    let code = tauri::async_runtime::spawn_blocking(move || session.class_meta(&raw))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| engine::error_chain(&e))?;
    Ok(code.map(|(t, meta)| ClassCode {
        failures: failures(&t.failures),
        unmarked: meta.is_none(),
        marks: meta.map_or_else(Vec::new, |m| code_marks(&t.text, m.marks)),
        text: t.text,
        lookups_out: t.lookups_out,
    }))
}

/// The smali of the file of class `raw` of the input open (its top-level class's, then
/// those nested in it); None when it has no such class or it was read from a class file.
#[tauri::command]
pub async fn class_smali(state: State<'_, Open>, raw: String) -> Result<Option<Smali>, String> {
    let session = state
        .session
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or("no input open")?;
    let smali = tauri::async_runtime::spawn_blocking(move || session.class_smali(&raw))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| engine::error_chain(&e))?;
    Ok(smali.map(|s| Smali {
        text: s.text,
        heads: s
            .heads
            .into_iter()
            .map(|(raw, line)| SmaliHead { raw, line })
            .collect(),
    }))
}

/// Searches the code of the input open (the search before is cancelled), sending its
/// hits and progress to `on_event` about every 100 ms, then how it went.
#[tauri::command]
pub async fn search(
    state: State<'_, Open>,
    text: String,
    regex: bool,
    ignore_case: bool,
    limit: usize,
    on_event: tauri::ipc::Channel<SearchMessage>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering::Relaxed;
    use std::sync::mpsc::RecvTimeoutError;
    let session = state
        .session
        .lock()
        .map_err(|e| e.to_string())?
        .clone()
        .ok_or("no input open")?;
    // Started and noted under one lock, so of two asked at once the later one runs.
    let search = {
        let mut running = state.search.lock().map_err(|e| e.to_string())?;
        let search = session
            .search(engine::search::Query {
                text,
                regex,
                ignore_case,
                limit,
            })
            .map_err(|e| engine::error_chain(&e))?;
        if let Some(before) = running.replace(Arc::clone(&search.progress)) {
            before.cancel.store(true, Relaxed);
        }
        search
    };
    let progress = Arc::clone(&search.progress);
    let t = std::time::Instant::now();
    tauri::async_runtime::spawn_blocking(move || {
        let mut hits = Vec::new();
        let mut sent = std::time::Instant::now();
        loop {
            let event = search
                .events()
                .recv_timeout(std::time::Duration::from_millis(50));
            let end = match event {
                // Hits sent before a cancel was seen are dropped: none shows after Stop.
                Ok(engine::session::SearchEvent::Hit(_)) if progress.cancel.load(Relaxed) => None,
                Ok(engine::session::SearchEvent::Hit(h)) => {
                    hits.push(SearchHit {
                        class: h.class,
                        line: h.line,
                        start: h.start,
                        end: h.end,
                        text: h.text,
                        text_start: h.text_start,
                    });
                    None
                }
                Ok(engine::session::SearchEvent::Done(r)) => {
                    Some(r.map_err(|e| engine::error_chain(&e)))
                }
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => Some(Err("input closed".to_string())),
            };
            if end.is_some() || sent.elapsed().as_millis() >= 100 {
                let batch = SearchMessage::Hits {
                    hits: std::mem::take(&mut hits),
                    done: progress.done.load(Relaxed),
                    total: progress.total.load(Relaxed),
                };
                if on_event.send(batch).is_err() {
                    // The window is gone.
                    search.cancel();
                }
                sent = std::time::Instant::now();
            }
            if let Some(r) = end {
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let done = match r {
                    Ok(s) => SearchMessage::Done {
                        classes: s.classes,
                        failed: s.failed,
                        hits: s.hits,
                        stopped: s.stopped,
                        error: None,
                        ms,
                    },
                    Err(e) => SearchMessage::Done {
                        classes: 0,
                        failed: 0,
                        hits: 0,
                        stopped: true,
                        error: Some(e),
                        ms,
                    },
                };
                let _ = on_event.send(done);
                return;
            }
        }
    });
    Ok(())
}

/// Stops the search running, if any (its end is still sent).
#[tauri::command]
pub fn cancel_search(state: State<'_, Open>) -> Result<(), String> {
    if let Some(p) = state.search.lock().map_err(|e| e.to_string())?.as_ref() {
        p.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(())
}

/// Name and version of the app, for its title.
#[tauri::command]
pub fn about() -> (String, String) {
    (engine::brand::NAME.to_string(), engine::VERSION.to_string())
}

/// The input named when the app was started (`gui <file>`), to open first.
#[tauri::command]
pub fn startup_input() -> Option<String> {
    std::env::args_os()
        .nth(1)
        .map(|a| std::path::PathBuf::from(a).display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::meta::{Mark, Node};

    #[test]
    fn marks_in_utf16_units() {
        // `é` two bytes, one unit; `😀` four bytes, two units.
        let text = "é 😀 Ab cd";
        let mark = |start, end, node| Mark {
            start,
            end,
            node,
            declared: false,
        };
        let a = text.find("Ab").unwrap();
        let c = text.find("cd").unwrap();
        let marks = code_marks(
            text,
            vec![
                mark(a, a + 2, Node::Class("p.Ab".into())),
                mark(
                    c,
                    c + 2,
                    Node::Method {
                        class: "p.Ab".into(),
                        name: "cd".into(),
                        desc: "()V".into(),
                    },
                ),
            ],
        );
        let units: Vec<(usize, usize, &str)> = marks
            .iter()
            .map(|m| (m.start, m.end, m.key.as_str()))
            .collect();
        assert_eq!(units, [(5, 7, "c:p.Ab"), (8, 10, "m:p.Ab.cd()V")]);
        // Out of order: sorted. Overlapping, or inside a character: left out.
        let e = text.find('é').unwrap();
        let marks = code_marks(
            text,
            vec![
                mark(c, c + 2, Node::Class("p.Cd".into())),
                mark(a, a + 2, Node::Class("p.Ab".into())),
                mark(a + 1, a + 2, Node::Class("p.B".into())),
                mark(e + 1, e + 2, Node::Class("p.E".into())),
                mark(c + 2, c + 2, Node::Class("p.Z".into())),
            ],
        );
        let keys: Vec<&str> = marks.iter().map(|m| m.key.as_str()).collect();
        assert_eq!(keys, ["c:p.Ab", "c:p.Cd"]);
    }
}
