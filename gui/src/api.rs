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
}

/// What opening an input found.
#[derive(Serialize)]
pub struct Opened {
    path: String,
    classes: Vec<ClassEntry>,
    warnings: Vec<String>,
    failures: Vec<Failure>,
    ms: f64,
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

/// Options of the session: restructure mode, everything else as a run's defaults.
fn options() -> engine::driver::Options {
    engine::driver::Options {
        output_dir: Default::default(),
        zip: None,
        zip_level: 6,
        index: true,
        threads: None,
        classes: Vec::new(),
        sources: true,
        resources: false,
        debug_info: true,
        mapping: None,
        deobf: None,
        kotlin_names: true,
        simple: true,
        inline: true,
        progress: None,
        text_limits: engine::driver::TextLimits::default(),
    }
}

fn failures(fs: &[engine::driver::ClassFailure]) -> Vec<Failure> {
    fs.iter()
        .map(|f| Failure {
            class: f.class.clone(),
            error: error_text(&f.error),
        })
        .collect()
}

/// An engine error and its causes, as one line.
fn error_text(e: &(dyn std::error::Error + 'static)) -> String {
    let mut s = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        s.push_str(": ");
        s.push_str(&c.to_string());
        cause = c.source();
    }
    s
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
    let (session, opened) =
        tauri::async_runtime::spawn_blocking(move || Session::open(vec![input], options()))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| error_text(&e))?;
    let before = {
        let mut slot = state.session.lock().map_err(|e| e.to_string())?;
        slot.replace(Arc::new(session))
    };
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
    })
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
        .map_err(|e| error_text(&e))?;
    Ok(text.map(|t| ClassText {
        failures: failures(&t.failures),
        text: t.text,
        lookups_out: t.lookups_out,
    }))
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
