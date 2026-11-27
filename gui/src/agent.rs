//! The agent panel's model: the local Claude Code CLI (`claude`), run once a question in
//! print mode, given this app's tool server (the `mcp` binary, the input open opened in
//! it) as its only tools. Its output (JSON lines) is told to the window as [`AgentEvent`]s,
//! of this app's shape, so another model could be put behind the panel unchanged.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;
use tauri::State;

use crate::api::Open;

/// The longest text of a tool's result told to the window (the rest cut).
const RESULT_MAX: usize = 4000;

/// What the agent did, in order.
#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentEvent {
    /// It started: its conversation, to go on with (`session`).
    Started { session: String },
    /// Text it wrote.
    Text { text: String },
    /// A tool it called: its id, name (this app's, without the server's prefix), and
    /// arguments (JSON).
    Tool {
        id: String,
        name: String,
        input: String,
    },
    /// What a tool it called answered.
    ToolResult {
        id: String,
        text: String,
        is_error: bool,
    },
    /// It ended: its conversation, its error if it failed, what it cost (USD) and took.
    Done {
        session: String,
        error: Option<String>,
        cost: f64,
        ms: f64,
    },
    /// It could not be run or ended without telling how (why).
    Failed { message: String },
}

/// The agent running, if any (one at a time).
#[derive(Default)]
pub struct Agent {
    child: Running,
}

/// Where the agent running is kept, to stop it.
type Running = Arc<Mutex<Option<Arc<Mutex<Child>>>>>;

/// Asks the agent `prompt` about the input open, going on with conversation `session`
/// when given; its events go to `on_event` as it runs, ending with `Done` or `Failed`.
/// The agent asked before is stopped.
#[tauri::command]
pub async fn agent_ask(
    open: State<'_, Open>,
    agent: State<'_, Agent>,
    prompt: String,
    session: Option<String>,
    on_event: tauri::ipc::Channel<AgentEvent>,
) -> Result<(), String> {
    let input = open.input_path().ok_or("no input open")?;
    let running = Arc::clone(&agent.child);
    tauri::async_runtime::spawn_blocking(move || {
        run(&input, &prompt, session.as_deref(), &running, &|e| {
            let _ = on_event.send(e);
        });
    })
    .await
    .map_err(|e| e.to_string())
}

/// Runs the agent on `prompt` about input `input` (see [`agent_ask`]) to its end, kept in
/// `running` meanwhile (the one kept before stopped), each event given to `send`.
fn run(
    input: &Path,
    prompt: &str,
    session: Option<&str>,
    running: &Running,
    send: &dyn Fn(AgentEvent),
) {
    let failed = |message: String| send(AgentEvent::Failed { message });
    let config = match mcp_config(input) {
        Ok(c) => c,
        Err(message) => return failed(message),
    };
    let mut cmd = Command::new(cli());
    cmd.args(args(&config.path, input, session))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window of its own.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return failed(format!(
                "Claude Code (`{}`) was not found. Install it and sign in, or set {} to it.",
                cli().display(),
                cli_var()
            ));
        }
        Err(e) => return failed(format!("Could not start Claude Code: {e}")),
    };
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        let _ = child.kill();
        return failed("Claude Code started without its pipes".into());
    };
    let child = Arc::new(Mutex::new(child));
    if let Ok(mut kept) = running.lock()
        && let Some(before) = kept.replace(Arc::clone(&child))
        && let Ok(mut b) = before.lock()
    {
        let _ = b.kill();
    }
    // The question on its input, then that closed.
    let _ = stdin.write_all(prompt.as_bytes());
    drop(stdin);
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let mut done = false;
    for line in std::io::BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        for e in events_of(&v) {
            done |= matches!(e, AgentEvent::Done { .. });
            send(e);
        }
    }
    let status = child.lock().ok().and_then(|mut c| c.wait().ok());
    let errors = errors.join().unwrap_or_default();
    // No longer kept (unless another took its place).
    if let Ok(mut kept) = running.lock()
        && kept.as_ref().is_some_and(|k| Arc::ptr_eq(k, &child))
    {
        *kept = None;
    }
    drop(config);
    if !done {
        let why = errors.trim();
        failed(match status {
            Some(s) if s.success() => "Claude Code ended without an answer".to_string(),
            Some(s) if why.is_empty() => format!("Claude Code stopped ({s})"),
            Some(_) => format!("Claude Code stopped: {why}"),
            None => "Claude Code stopped".to_string(),
        });
    }
}

/// Stops the agent running, if any (its end is still told).
#[tauri::command]
pub fn agent_cancel(agent: State<'_, Agent>) -> Result<(), String> {
    if let Some(c) = agent.child.lock().map_err(|e| e.to_string())?.as_ref()
        && let Ok(mut c) = c.lock()
    {
        let _ = c.kill();
    }
    Ok(())
}

/// The environment variable naming the CLI to run (else `claude`, on the path).
fn cli_var() -> String {
    format!("{}_AGENT_CLI", engine::brand::ID.to_uppercase())
}

fn cli() -> PathBuf {
    std::env::var_os(cli_var()).map_or_else(|| PathBuf::from("claude"), PathBuf::from)
}

/// The name the tool server is given (its tools are `mcp__<name>__<tool>`).
fn server() -> &'static str {
    engine::brand::ID
}

/// The CLI's arguments: print mode, JSON lines out, this app's server its only tools (no
/// built-in ones: it reads the input through them only), told what the input is.
fn args(config: &Path, input: &Path, session: Option<&str>) -> Vec<std::ffi::OsString> {
    let system = format!(
        "You are the assistant of {name}, a desktop app for the static analysis of Android \
         apps (APK, dex, jar). The input open is {input}; it is open in the tools of server \
         `{server}` already (do not open another). Read its classes with them (list \
         packages and classes, read a class's Java or smali, search the code) and answer \
         from what they show. Name classes by their whole names (as `a.b.C`).",
        name = engine::brand::NAME,
        input = input.display(),
        server = server(),
    );
    let mut a: Vec<std::ffi::OsString> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--strict-mcp-config",
        "--mcp-config",
    ]
    .iter()
    .map(Into::into)
    .collect();
    a.push(config.into());
    for s in ["--tools", "", "--allowedTools"] {
        a.push(s.into());
    }
    a.push(format!("mcp__{}", server()).into());
    a.push("--append-system-prompt".into());
    a.push(system.into());
    if let Some(s) = session {
        a.push("--resume".into());
        a.push(s.into());
    }
    a
}

/// A file removed when dropped.
struct TempFile {
    path: PathBuf,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The CLI's server list: this app's tool server (the `mcp` binary beside this one, or
/// named by `<ID>_MCP`) opening `input`, in a file of its own.
fn mcp_config(input: &Path) -> Result<TempFile, String> {
    static N: AtomicU64 = AtomicU64::new(0);
    let var = format!("{}_MCP", engine::brand::ID.to_uppercase());
    let mcp = match std::env::var_os(&var) {
        Some(p) => PathBuf::from(p),
        None => std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name(format!("mcp{}", std::env::consts::EXE_SUFFIX)),
    };
    if !mcp.is_file() {
        return Err(format!(
            "The tool server ({}) is not there; build it (`cargo build -p mcp`) or set {var}.",
            mcp.display()
        ));
    }
    let config = serde_json::json!({
        "mcpServers": {
            server(): {
                "command": mcp.to_string_lossy(),
                "args": [input.to_string_lossy()],
            }
        }
    });
    let path = std::env::temp_dir().join(format!(
        "{}-agent-{}-{}.json",
        engine::brand::ID,
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, config.to_string()).map_err(|e| e.to_string())?;
    Ok(TempFile { path })
}

/// The events one line of the CLI's output tells (none for those of no interest).
fn events_of(v: &Value) -> Vec<AgentEvent> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let content = || {
        v.get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    match v.get("type").and_then(Value::as_str) {
        Some("system") if s(v, "subtype") == "init" => vec![AgentEvent::Started {
            session: s(v, "session_id"),
        }],
        Some("assistant") => content()
            .iter()
            .filter_map(|c| match c.get("type").and_then(Value::as_str) {
                Some("text") => Some(AgentEvent::Text { text: s(c, "text") }),
                Some("tool_use") => {
                    let name = s(c, "name");
                    let prefix = format!("mcp__{}__", server());
                    Some(AgentEvent::Tool {
                        id: s(c, "id"),
                        name: name.strip_prefix(&prefix).unwrap_or(&name).to_string(),
                        input: c.get("input").map_or_else(String::new, Value::to_string),
                    })
                }
                _ => None,
            })
            .collect(),
        Some("user") => content()
            .iter()
            .filter(|c| c.get("type").and_then(Value::as_str) == Some("tool_result"))
            .map(|c| AgentEvent::ToolResult {
                id: s(c, "tool_use_id"),
                text: cut(&result_text(c.get("content"))),
                is_error: c.get("is_error").and_then(Value::as_bool).unwrap_or(false),
            })
            .collect(),
        Some("result") => {
            let failed = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
            vec![AgentEvent::Done {
                session: s(v, "session_id"),
                error: failed.then(|| {
                    let r = s(v, "result");
                    if r.is_empty() { s(v, "subtype") } else { r }
                }),
                cost: v
                    .get("total_cost_usd")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0),
                ms: v.get("duration_ms").and_then(Value::as_f64).unwrap_or(0.0),
            }]
        }
        _ => Vec::new(),
    }
}

/// A tool result's text: a string, or its parts' texts.
fn result_text(c: Option<&Value>) -> String {
    match c {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// `text` cut to [`RESULT_MAX`] bytes (at a character), marked so when it is.
fn cut(text: &str) -> String {
    if text.len() <= RESULT_MAX {
        return text.to_string();
    }
    let mut end = RESULT_MAX;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let kept = text.get(..end).unwrap_or_default();
    format!("{kept}\n… ({} bytes more)", text.len() - end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lines_told() {
        let tool = format!("mcp__{}__class_source", server());
        let lines = [
            json!({"type": "system", "subtype": "init", "session_id": "s1"}),
            json!({"type": "assistant", "message": {"content": [
                {"type": "text", "text": "Looking."},
                {"type": "tool_use", "id": "t1", "name": tool, "input": {"name": "a.B"}},
            ]}}),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "t1",
                 "content": [{"type": "text", "text": "class B {}"}]},
            ]}}),
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "t2", "content": "no", "is_error": true},
            ]}}),
            json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok",
                   "session_id": "s1", "total_cost_usd": 0.5, "duration_ms": 1200.0}),
            json!({"type": "result", "subtype": "error_max_turns", "is_error": true,
                   "session_id": "s1"}),
            json!({"type": "stream_event"}),
        ];
        let events: Vec<AgentEvent> = lines.iter().flat_map(events_of).collect();
        assert_eq!(
            events,
            [
                AgentEvent::Started {
                    session: "s1".into()
                },
                AgentEvent::Text {
                    text: "Looking.".into()
                },
                AgentEvent::Tool {
                    id: "t1".into(),
                    name: "class_source".into(),
                    input: r#"{"name":"a.B"}"#.into()
                },
                AgentEvent::ToolResult {
                    id: "t1".into(),
                    text: "class B {}".into(),
                    is_error: false
                },
                AgentEvent::ToolResult {
                    id: "t2".into(),
                    text: "no".into(),
                    is_error: true
                },
                AgentEvent::Done {
                    session: "s1".into(),
                    error: None,
                    cost: 0.5,
                    ms: 1200.0
                },
                AgentEvent::Done {
                    session: "s1".into(),
                    error: Some("error_max_turns".into()),
                    cost: 0.0,
                    ms: 0.0
                },
            ]
        );
    }

    #[test]
    fn long_results_cut() {
        let text = "é".repeat(RESULT_MAX);
        let c = cut(&text);
        assert!(c.len() < text.len());
        assert!(c.ends_with(&format!("({} bytes more)", text.len() - RESULT_MAX)));
        assert_eq!(cut("short"), "short");
    }

    #[test]
    #[ignore = "runs the local Claude Code CLI (a model's use); `cargo test -- --ignored`"]
    fn asked_through_the_cli() {
        // The tool server built beside the tests (`cargo build -p mcp`) on testapp's input.
        let exe = std::env::current_exe().unwrap();
        let dir = exe.parent().and_then(Path::parent).unwrap();
        let mcp = dir.join(format!("mcp{}", std::env::consts::EXE_SUFFIX));
        // SAFETY: set before any thread of this test reads the environment.
        unsafe { std::env::set_var(format!("{}_MCP", engine::brand::ID.to_uppercase()), mcp) };
        let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testapp/out/all.apk");
        let running = Running::default();
        let events = Mutex::new(Vec::new());
        let send = |e: AgentEvent| events.lock().unwrap().push(e);
        run(
            &input,
            "How many top-level packages does the input have? One line.",
            None,
            &running,
            &send,
        );
        let events = events.into_inner().unwrap();
        assert!(
            matches!(events.first(), Some(AgentEvent::Started { .. })),
            "{events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AgentEvent::Tool { name, .. } if name == "list_packages"))
        );
        assert!(
            matches!(events.last(), Some(AgentEvent::Done { error: None, .. })),
            "{events:?}"
        );
        assert!(running.lock().unwrap().is_none());
    }

    #[test]
    fn resumed_and_only_its_tools() {
        let a = args(Path::new("c.json"), Path::new("in.apk"), Some("s1"));
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().into_owned()).collect();
        let at = |k: &str| {
            a.iter()
                .position(|x| x == k)
                .and_then(|i| a.get(i + 1))
                .cloned()
        };
        assert_eq!(at("--tools").as_deref(), Some(""));
        assert_eq!(at("--allowedTools"), Some(format!("mcp__{}", server())));
        assert_eq!(at("--mcp-config").as_deref(), Some("c.json"));
        assert_eq!(at("--resume").as_deref(), Some("s1"));
        assert!(a.contains(&"--strict-mcp-config".to_string()));
        assert!(at("--append-system-prompt").is_some_and(|s| s.contains("in.apk")));
    }
}
