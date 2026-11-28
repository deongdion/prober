//! The agent panel's model: the local Claude Code CLI (`claude`), run once a question in
//! print mode, given this app's tool server (the `mcp` binary, the input open opened in
//! it) as its only tools, apart from the user's and any project's settings. Its output
//! (JSON lines) is told to the window as [`AgentEvent`]s, of this app's shape, so another
//! model could be put behind the panel unchanged.

use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use tauri::{Manager, State};

use crate::api::Open;

/// The longest text of a tool's result told to the window (the rest cut).
const RESULT_MAX: usize = 4000;

/// How often an agent's process is looked at, once its output ended, until it exits.
const WAIT_EVERY: Duration = Duration::from_millis(20);

/// How old a file left behind (by an app that ended at once, not closed) is when removed:
/// older than any agent's run (another app's may be using it), as the app starts and as
/// one is asked.
const LIST_KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// The start of a sign-in file's name.
const AUTH: &str = "auth-";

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
    /// It was stopped (asked to, or by a question asked after it) before it ended.
    Stopped,
    /// It could not be run or ended without telling how (why).
    Failed { message: String },
}

/// The agent running, if any (one at a time).
#[derive(Default)]
pub struct Agent {
    shared: Arc<Shared>,
}

impl Agent {
    /// Stops the agent running, if any, and any asked after (the app closing).
    pub fn stop(&self) {
        self.shared.cancel(u64::MAX);
        // The files made for agents removed now, those of one starting too (their threads
        // may not come to it before the app ends), and none made after.
        FILES.close();
    }
}

/// Removes the files the agent's left in the app data (by an app that ended at once), as
/// the app starts.
pub fn tidy(app: &tauri::AppHandle) {
    if let Ok(base) = app.path().app_local_data_dir() {
        std::thread::spawn(move || remove_old(&Dirs::under(&base).lists));
    }
}

/// The agent running, and which questions are stopped. Each question has a ticket, larger
/// than those asked before it; a stop is of every ticket up to one, so it holds whether it
/// comes before the agent asked started, or after.
#[derive(Default)]
struct Shared {
    kept: Mutex<Option<Arc<Run>>>,
    /// The largest ticket stopped.
    cancelled: AtomicU64,
    /// The largest ticket a window asked or stopped (a window reloaded asks above it).
    seen: AtomicU64,
}

impl Shared {
    /// Stops the questions of tickets up to `upto`: the one running, and any to start.
    fn cancel(&self, upto: u64) {
        self.cancelled.fetch_max(upto, Ordering::SeqCst);
        if let Ok(kept) = self.kept.lock()
            && let Some(run) = kept.as_ref()
            && run.ticket <= upto
        {
            run.stop();
        }
    }

    fn cancelled(&self, ticket: u64) -> bool {
        ticket <= self.cancelled.load(Ordering::SeqCst)
    }

    /// Keeps `run` as the agent running, unless it was stopped (then stopped now): one
    /// kept before is of a smaller ticket (a larger one stops it), and stopped.
    fn keep(&self, run: &Arc<Run>) {
        match self.kept.lock() {
            Ok(mut kept) if !self.cancelled(run.ticket) => {
                if let Some(before) = kept.replace(Arc::clone(run)) {
                    before.stop();
                }
            }
            _ => run.stop(),
        }
    }

    /// No longer keeps `run` (unless another took its place).
    fn forget(&self, run: &Arc<Run>) {
        if let Ok(mut kept) = self.kept.lock()
            && kept.as_ref().is_some_and(|k| Arc::ptr_eq(k, run))
        {
            *kept = None;
        }
    }
}

/// An agent's process, its question's ticket, and whether it was stopped.
struct Run {
    child: Mutex<Child>,
    ticket: u64,
    stopped: AtomicBool,
    /// Its process and those it starts (the tool server), ended together.
    #[cfg(windows)]
    job: job::Job,
}

impl Run {
    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        #[cfg(windows)]
        self.job.terminate();
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
        }
    }
}

/// Where the agent works: the folder it runs in (no files nor settings of a project's;
/// the same each time, its conversations kept by it), and where its server lists go.
struct Dirs {
    home: PathBuf,
    lists: PathBuf,
}

impl Dirs {
    fn under(base: &Path) -> Dirs {
        Dirs {
            home: base.join("agent"),
            lists: base.join("agent-lists"),
        }
    }
}

/// Asks the agent `prompt` about the input open, going on with conversation `session`
/// when given; its events go to `on_event` as it runs, ending with `Done`, `Stopped` or
/// `Failed`. `ticket` is larger than any asked before; those are stopped.
#[tauri::command]
pub async fn agent_ask(
    app: tauri::AppHandle,
    open: State<'_, Open>,
    agent: State<'_, Agent>,
    prompt: String,
    session: Option<String>,
    ticket: u64,
    on_event: tauri::ipc::Channel<AgentEvent>,
) -> Result<(), String> {
    agent.shared.seen.fetch_max(ticket, Ordering::SeqCst);
    agent.shared.cancel(ticket.saturating_sub(1));
    let input = open.input_path().ok_or("no input open")?;
    // The user's own (not a shared temporary folder another could have made first).
    let dirs = Dirs::under(&app.path().app_local_data_dir().map_err(|e| e.to_string())?);
    let shared = Arc::clone(&agent.shared);
    tauri::async_runtime::spawn_blocking(move || {
        let ask = Ask {
            input: &input,
            prompt: &prompt,
            session: session.as_deref(),
            ticket,
        };
        run(&ask, &dirs, &shared, &|e| {
            let _ = on_event.send(e);
        });
    })
    .await
    .map_err(|e| e.to_string())
}

/// A question: about input `input`, going on with conversation `session` if any.
struct Ask<'a> {
    input: &'a Path,
    prompt: &'a str,
    session: Option<&'a str>,
    ticket: u64,
}

/// Runs the agent on `ask` (see [`agent_ask`]) to its end, kept in `shared` meanwhile,
/// each event given to `send`.
fn run(ask: &Ask, dirs: &Dirs, shared: &Shared, send: &dyn Fn(AgentEvent)) {
    let failed = |message: String| send(AgentEvent::Failed { message });
    if shared.cancelled(ask.ticket) {
        return send(AgentEvent::Stopped);
    }
    let config = match mcp_config(&dirs.lists, ask.input) {
        Ok(c) => c,
        Err(message) => return failed(message),
    };
    if let Err(e) = std::fs::create_dir_all(&dirs.home) {
        return failed(format!("Could not make {}: {e}", dirs.home.display()));
    }
    let Some(mut cmd) = cli_command() else {
        return failed(format!(
            "Claude Code (`claude`) was not found. Install it and sign in, or set {} to it.",
            cli_var()
        ));
    };
    // How the user signs in: its environment the process's (not on its command line, seen
    // by any; a `PATH` in it is then where the CLI is looked for too, as the user's
    // settings would have it), the rest in a file of its own.
    let auth = user_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok())
        .map(|t| auth_settings(&t))
        .unwrap_or_default();
    let settings = match auth
        .settings
        .as_deref()
        .map(|s| new_file(&dirs.lists, AUTH, s))
    {
        Some(Ok(f)) => Some(f),
        Some(Err(message)) => return failed(message),
        None => None,
    };
    let settings_path = settings.as_ref().map(|f| f.path.as_path());
    cmd.args(args(&config.path, ask, settings_path))
        .envs(auth.env.iter().map(|(k, v)| (k, v)))
        .current_dir(&dirs.home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window of its own; held until put in its job (nothing it starts
        // outside it).
        cmd.creation_flags(0x0800_0000 | job::SUSPENDED);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return failed(format!(
                "Claude Code (`{}`) was not found. Install it and sign in, or set {} to it.",
                cmd.get_program().to_string_lossy(),
                cli_var()
            ));
        }
        Err(e) => return failed(format!("Could not start Claude Code: {e}")),
    };
    let end = |mut child: Child, message: &str| {
        let _ = child.kill();
        let _ = child.wait();
        failed(message.to_string());
    };
    #[cfg(windows)]
    let job = match job::Job::of(&child) {
        Some(j) if job::resume(child.id()) => j,
        Some(j) => {
            j.terminate();
            return end(child, "Could not start Claude Code (its thread held)");
        }
        None => return end(child, "Could not hold Claude Code's processes together"),
    };
    let (Some(mut stdin), Some(stdout), Some(mut stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return end(child, "Claude Code started without its pipes");
    };
    let run = Arc::new(Run {
        child: Mutex::new(child),
        ticket: ask.ticket,
        stopped: AtomicBool::new(false),
        #[cfg(windows)]
        job,
    });
    shared.keep(&run);
    // Its error output read, and the question written then closed, beside its output
    // (none of the three blocking the others).
    let errors = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let question = ask.prompt.to_string();
    std::thread::spawn(move || {
        let _ = stdin.write_all(question.as_bytes());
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
    // Waited for without holding it (a stop may come meanwhile).
    let status = loop {
        match run.child.lock().map(|mut c| c.try_wait()) {
            Ok(Ok(Some(s))) => break Some(s),
            Ok(Ok(None)) => std::thread::sleep(WAIT_EVERY),
            _ => break None,
        }
    };
    let errors = errors.join().unwrap_or_default();
    shared.forget(&run);
    drop(config);
    drop(settings);
    if done {
        return;
    }
    if run.stopped.load(Ordering::Acquire) {
        return send(AgentEvent::Stopped);
    }
    let why = errors.trim();
    failed(match status {
        Some(s) if s.success() => "Claude Code ended without an answer".to_string(),
        Some(s) if why.is_empty() => format!("Claude Code stopped ({s})"),
        Some(_) => format!("Claude Code stopped: {why}"),
        None => "Claude Code stopped".to_string(),
    });
}

/// Stops the questions of tickets up to `upto` (the one running, or about to); their end
/// is still told.
#[tauri::command]
pub async fn agent_cancel(agent: State<'_, Agent>, upto: u64) -> Result<(), String> {
    agent.shared.seen.fetch_max(upto, Ordering::SeqCst);
    agent.shared.cancel(upto);
    Ok(())
}

/// The largest ticket asked or stopped yet: a window's tickets are above it (its clock,
/// which they are of, may have been set back since one before it asked).
#[tauri::command]
pub fn agent_floor(agent: State<'_, Agent>) -> u64 {
    agent.shared.seen.load(Ordering::SeqCst)
}

/// The environment variable naming the CLI to run (else `claude`, on the path).
fn cli_var() -> String {
    format!("{}_AGENT_CLI", engine::brand::ID.to_uppercase())
}

/// The command running the CLI: the one `<ID>_AGENT_CLI` names; else `claude` on the
/// path (on Windows its `.exe`, or the script an npm install made run by `node`).
fn cli_command() -> Option<Command> {
    if let Some(p) = std::env::var_os(cli_var()) {
        return Some(Command::new(p));
    }
    if !cfg!(windows) {
        return Some(Command::new("claude"));
    }
    let dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    match find_cli(&dirs)? {
        Cli::Exe(p) => Some(Command::new(p)),
        Cli::Script { node, js } => {
            let mut c = Command::new(node);
            c.arg(js);
            Some(c)
        }
    }
}

/// Where the CLI is found on Windows.
#[derive(Debug, PartialEq)]
enum Cli {
    /// `claude.exe`.
    Exe(PathBuf),
    /// The script an npm install's `claude.cmd` runs, by the `node` it runs (the one
    /// beside it, else that on the path): a batch file's arguments are not passed safely.
    Script { node: PathBuf, js: PathBuf },
}

/// The CLI in the first of `dirs` that has it.
fn find_cli(dirs: &[PathBuf]) -> Option<Cli> {
    dirs.iter().find_map(|d| {
        let exe = d.join("claude.exe");
        if exe.is_file() {
            return Some(Cli::Exe(exe));
        }
        let js = d.join("node_modules/@anthropic-ai/claude-code/cli.js");
        if !(d.join("claude.cmd").is_file() && js.is_file()) {
            return None;
        }
        let node = d.join("node.exe");
        let node = if node.is_file() {
            node
        } else {
            PathBuf::from("node")
        };
        Some(Cli::Script { node, js })
    })
}

/// The CLI's folder of the user's: `CLAUDE_CONFIG_DIR`, else `.claude` in their home.
fn user_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Some(d.into());
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".claude"))
}

/// How the user signs in, of their settings: the environment it is run with, and the
/// commands giving its keys (settings of their own, JSON; none when there are none).
#[derive(Debug, Default, PartialEq)]
struct Auth {
    env: Vec<(String, String)>,
    settings: Option<String>,
}

/// Of the user's settings (`text`), those it signs in and reaches the model by (see
/// [`Auth`]). The rest (hooks, instructions, permissions) is not taken.
fn auth_settings(text: &str) -> Auth {
    const KEYS: [&str; 3] = ["apiKeyHelper", "awsAuthRefresh", "awsCredentialExport"];
    let Ok(all) = serde_json::from_str::<Value>(text) else {
        return Auth::default();
    };
    let env = all
        .get("env")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    // A string as it is, a number or a truth as written; null (unset) and
                    // what no process's environment can hold (a name empty or with `=`,
                    // either with NUL) left out, not failing every start.
                    let v = match v {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => number(n),
                        Value::Bool(b) => b.to_string(),
                        _ => return None,
                    };
                    let bad = k.is_empty() || k.contains(['=', '\0']) || v.contains('\0');
                    (!bad).then(|| (k.clone(), v))
                })
                .collect()
        })
        .unwrap_or_default();
    let taken: serde_json::Map<String, Value> = KEYS
        .iter()
        .filter_map(|k| Some((k.to_string(), all.get(k)?.clone())))
        .collect();
    let settings = (!taken.is_empty()).then(|| Value::Object(taken).to_string());
    Auth { env, settings }
}

/// Number `n` as JavaScript writes it (its settings' reader; ECMAScript's
/// Number::toString): as the nearest double, its shortest digits, plain from 1e-6 up to
/// 1e21, else with an exponent (`1.0` as `1`, `1e3` as `1000`, `-0` as `0`, `1e21` as
/// `1e+21`).
fn number(n: &serde_json::Number) -> String {
    let Some(f) = n.as_f64() else {
        return n.to_string();
    };
    if f == 0.0 {
        return "0".into();
    }
    if !f.is_finite() {
        return n.to_string();
    }
    // The shortest digits that read back as it, and where its point goes (`n` of the spec:
    // the value is 0.digits * 10^n).
    let e = format!("{:e}", f.abs());
    let Some((mantissa, exp)) = e.split_once('e') else {
        return n.to_string();
    };
    let Ok(exp) = exp.parse::<i64>() else {
        return n.to_string();
    };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let k = i64::try_from(digits.len()).unwrap_or(i64::MAX);
    let point = exp + 1;
    let zeros = |n: i64| "0".repeat(usize::try_from(n).unwrap_or(0));
    let body = if k <= point && point <= 21 {
        format!("{digits}{}", zeros(point - k))
    } else if 0 < point && point <= 21 {
        let (a, b) = digits.split_at(usize::try_from(point).unwrap_or(0).min(digits.len()));
        format!("{a}.{b}")
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", zeros(-point))
    } else {
        let (a, b) = digits.split_at(1.min(digits.len()));
        let frac = if b.is_empty() {
            String::new()
        } else {
            format!(".{b}")
        };
        let sign = if point > 0 { "+" } else { "-" };
        format!("{a}{frac}e{sign}{}", (point - 1).abs())
    };
    if f < 0.0 { format!("-{body}") } else { body }
}

/// The name the tool server is given (its tools are `mcp__<name>__<tool>`).
fn server() -> &'static str {
    engine::brand::ID
}

/// The CLI's arguments: print mode, JSON lines out, this app's server its only tools (no
/// built-in ones: it reads the input through them only), no settings of the user's or a
/// project's (their hooks, instructions, commands) but those in file `settings` (how it
/// signs in), told what the input is.
fn args(config: &Path, ask: &Ask, settings: Option<&Path>) -> Vec<std::ffi::OsString> {
    let system = format!(
        "You are the assistant of {name}, a desktop app for the static analysis of Android \
         apps (APK, dex, jar). The input open is {input}; it is open in the tools of server \
         `{server}` already (do not open another). Read its classes with them (list \
         packages and classes, read a class's Java or smali, search the code) and answer \
         from what they show, in the language of the question. Name classes by their \
         whole names (as `a.b.C`).",
        name = engine::brand::NAME,
        input = ask.input.display(),
        server = server(),
    );
    let mut a: Vec<std::ffi::OsString> = [
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--setting-sources",
        "",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--mcp-config",
    ]
    .iter()
    .map(Into::into)
    .collect();
    a.push(config.into());
    if let Some(s) = settings {
        a.push("--settings".into());
        a.push(s.into());
    }
    for s in ["--tools", "", "--allowedTools"] {
        a.push(s.into());
    }
    a.push(format!("mcp__{}", server()).into());
    a.push("--append-system-prompt".into());
    a.push(system.into());
    if let Some(s) = ask.session {
        a.push("--resume".into());
        a.push(s.into());
    }
    a
}

/// A file removed when dropped (or as the app closes: [`Files::close`]).
struct TempFile {
    path: PathBuf,
    files: &'static Files,
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let mut live = self.files.lock();
        live.paths.retain(|p| p != &self.path);
        // Kept to try again (as the next is made, and as the app closes) if it could not
        // be removed.
        if !removed(&self.path) {
            live.stuck.push(self.path.clone());
        }
    }
}

/// The files made for agents and not yet removed, and whether the app is closing (none
/// made then: one made after it closed would be left).
struct Files {
    live: Mutex<Live>,
}

struct Live {
    closing: bool,
    paths: Vec<PathBuf>,
    /// Those dropped that could not be removed then.
    stuck: Vec<PathBuf>,
}

impl Live {
    /// Removes those that could not be removed before, if they can be now.
    fn retry(&mut self) {
        self.stuck.retain(|p| !removed(p));
    }
}

/// Removes file `path`: whether it is gone (or was).
fn removed(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The app's.
static FILES: Files = Files::new();

impl Files {
    const fn new() -> Files {
        Files {
            live: Mutex::new(Live {
                closing: false,
                paths: Vec::new(),
                stuck: Vec::new(),
            }),
        }
    }

    /// Its list (kept through a thread's panic: no list is left half changed). Held while
    /// files are made and removed; no [`TempFile`] is dropped while it is held (its drop
    /// takes it: a deadlock).
    fn lock(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A new file in `dir` holding `text`, its name starting `prefix`, removed when
    /// dropped: made new (never one there already, of another's making), by a name not
    /// taken, read by its user only (on Windows, as the user's app data is). Made and
    /// listed at once (none made unlisted, nor after the app closed).
    fn make(&'static self, dir: &Path, prefix: &str, text: &str) -> Result<TempFile, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let mut live = self.lock();
        if live.closing {
            return Err("The app is closing".into());
        }
        live.retry();
        for _ in 0..16 {
            let path = dir.join(format!(
                "{prefix}{}-{}-{nanos:09}.json",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            match options.open(&path) {
                Ok(mut f) => {
                    if let Err(e) = f.write_all(text.as_bytes()) {
                        drop(f);
                        let _ = std::fs::remove_file(&path);
                        return Err(format!("Could not write {}: {e}", path.display()));
                    }
                    live.paths.push(path.clone());
                    return Ok(TempFile { path, files: self });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("Could not make {}: {e}", path.display())),
            }
        }
        Err(format!(
            "Could not make a file in {} (names taken)",
            dir.display()
        ))
    }

    /// Removes every file listed, none made after (the app closing).
    fn close(&self) {
        let mut live = self.lock();
        live.closing = true;
        for p in &live.paths {
            let _ = std::fs::remove_file(p);
        }
        live.retry();
    }
}

/// A new file of the app's (see [`Files::make`]).
fn new_file(dir: &Path, prefix: &str, text: &str) -> Result<TempFile, String> {
    FILES.make(dir, prefix, text)
}

/// The CLI's server list: this app's tool server (the `mcp` binary beside this one, or
/// named by `<ID>_MCP`) opening `input`, in a new file of its own in `dir` (those left
/// there long ago removed).
fn mcp_config(dir: &Path, input: &Path) -> Result<TempFile, String> {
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
    std::fs::create_dir_all(dir).map_err(|e| format!("Could not make {}: {e}", dir.display()))?;
    remove_old(dir);
    let config = serde_json::json!({
        "mcpServers": {
            server(): {
                "command": mcp.to_string_lossy(),
                "args": [input.to_string_lossy()],
            }
        }
    });
    new_file(dir, "", &config.to_string())
}

/// Removes the files in `dir` an app ended before removing, older than [`LIST_KEPT`].
fn remove_old(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let path = e.path();
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > LIST_KEPT);
        if old && path.extension().is_some_and(|x| x == "json") {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A Windows job: the processes put in it end when it is ended or closed.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    /// The flag starting a process held (its thread not running until resumed).
    pub const SUSPENDED: u32 = CREATE_SUSPENDED;

    /// A handle closed when dropped.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: owned, closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub struct Job(Owned);

    // SAFETY: a job's handle may be used from any thread.
    unsafe impl Send for Job {}
    // SAFETY: as above; the calls made through it are the system's, safe at once.
    unsafe impl Sync for Job {}

    impl Job {
        /// A job holding `child` (and what it starts after), ended when closed; None
        /// when one cannot be made.
        pub fn of(child: &std::process::Child) -> Option<Job> {
            // SAFETY: no attributes nor name; the handle is checked and owned by `Job`.
            let h = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if h.is_null() {
                return None;
            }
            let job = Job(Owned(h));
            // SAFETY: zeroed is a valid value of this plain C struct.
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).ok()?;
            // SAFETY: `info` lives through the call and `size` is its size.
            let set = unsafe {
                SetInformationJobObject(
                    job.0.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size,
                )
            };
            // SAFETY: the child's handle is open while `child` lives.
            let put = set != 0
                && unsafe { AssignProcessToJobObject(job.0.0, child.as_raw_handle()) } != 0;
            put.then_some(job)
        }

        /// Ends every process in it.
        pub fn terminate(&self) {
            // SAFETY: the handle is open while `self` lives.
            unsafe { TerminateJobObject(self.0.0, 1) };
        }
    }

    /// Resumes the threads of process `pid` (started held: its one); whether it had one
    /// and each was resumed.
    pub fn resume(pid: u32) -> bool {
        // SAFETY: a snapshot of the system's threads; checked, then owned.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return false;
        }
        let snap = Owned(snap);
        // SAFETY: zeroed is a valid value of this plain C struct; its size set as asked.
        let mut t: THREADENTRY32 = unsafe { std::mem::zeroed() };
        let Ok(size) = u32::try_from(size_of::<THREADENTRY32>()) else {
            return false;
        };
        t.dwSize = size;
        let (mut any, mut all) = (false, true);
        // SAFETY: `t` lives through the calls, its size set.
        let mut more = unsafe { Thread32First(snap.0, &raw mut t) } != 0;
        while more {
            if t.th32OwnerProcessID == pid {
                any = true;
                // SAFETY: a thread's handle by its id, checked, then owned.
                let h = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, t.th32ThreadID) };
                if h.is_null() {
                    all = false;
                } else {
                    let h = Owned(h);
                    // SAFETY: the handle is open, with the right to resume.
                    all &= unsafe { ResumeThread(h.0) } != u32::MAX;
                }
            }
            // SAFETY: as above.
            more = unsafe { Thread32Next(snap.0, &raw mut t) } != 0;
        }
        any && all
    }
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
        let shared = Shared::default();
        let events = Mutex::new(Vec::new());
        let send = |e: AgentEvent| events.lock().unwrap().push(e);
        let ask = Ask {
            input: &input,
            prompt: "How many top-level packages does the input have? One line.",
            session: None,
            ticket: 1,
        };
        let base = test_dir("agent-test");
        run(&ask, &Dirs::under(&base), &shared, &send);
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
        assert!(shared.kept.lock().unwrap().is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A temporary folder of this test process's own (another running the tests at once
    /// has its own), begun empty and removed when dropped (a test failing too).
    fn test_dir(name: &str) -> TestDir {
        let id = std::process::id();
        let path = std::env::temp_dir().join(format!("{}-{name}-{id}", engine::brand::ID));
        let _ = std::fs::remove_dir_all(&path);
        TestDir(path)
    }

    struct TestDir(PathBuf);

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for TestDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for TestDir {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    #[test]
    fn cli_found_on_the_path() {
        // The first directory having it: its `.exe`, else an npm install's script.
        let root = test_dir("find-cli");
        let _ = std::fs::remove_dir_all(&root);
        let (a, b, c) = (root.join("a"), root.join("b"), root.join("c"));
        let js = b.join("node_modules/@anthropic-ai/claude-code/cli.js");
        std::fs::create_dir_all(js.parent().unwrap()).unwrap();
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&c).unwrap();
        std::fs::write(b.join("claude.cmd"), "").unwrap();
        std::fs::write(&js, "").unwrap();
        std::fs::write(c.join("claude.exe"), "").unwrap();
        assert_eq!(find_cli(std::slice::from_ref(&a)), None);
        assert_eq!(
            find_cli(&[a.clone(), b.clone(), c.clone()]),
            Some(Cli::Script {
                node: "node".into(),
                js: js.clone()
            })
        );
        assert_eq!(
            find_cli(&[c.clone(), b.clone()]),
            Some(Cli::Exe(c.join("claude.exe")))
        );
        // The `node` beside it, when there.
        std::fs::write(b.join("node.exe"), "").unwrap();
        assert_eq!(
            find_cli(std::slice::from_ref(&b)),
            Some(Cli::Script {
                node: b.join("node.exe"),
                js
            })
        );
        // A `.cmd` without its script: not that.
        std::fs::write(a.join("claude.cmd"), "").unwrap();
        assert_eq!(find_cli(&[a]), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn config_files_new_and_removed() {
        let dir = test_dir("agent-lists-test");
        // Begun empty (what a run failed before left, a folder below too, gone).
        let _ = std::fs::remove_dir_all(&dir);
        // One left long ago: removed when another is made; one of now: kept.
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new) = (dir.join("old.json"), dir.join("new.json"));
        // A sign-in file as old: removed too; one an hour old (another app's run): kept.
        let (auth, recent) = (
            dir.join(format!("{AUTH}1.json")),
            dir.join(format!("{AUTH}2.json")),
        );
        let now = std::time::SystemTime::now();
        let at = |p: &Path, t| {
            std::fs::write(p, "").unwrap();
            std::fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(t)
                .unwrap();
        };
        at(&old, now - LIST_KEPT - Duration::from_secs(60));
        at(&new, now);
        at(&auth, now - LIST_KEPT - Duration::from_secs(60));
        at(&recent, now - Duration::from_secs(2 * 60 * 60));
        // Two lists made at once: two files; each removed when dropped.
        let exe = std::env::current_exe().unwrap();
        // SAFETY: set before any thread of this test reads the environment.
        unsafe { std::env::set_var(format!("{}_MCP", engine::brand::ID.to_uppercase()), &exe) };
        let (x, y) = (
            mcp_config(&dir, Path::new("in.apk")).unwrap(),
            mcp_config(&dir, Path::new("in.apk")).unwrap(),
        );
        assert_ne!(x.path, y.path);
        let text = std::fs::read_to_string(&x.path).unwrap();
        assert!(text.contains("in.apk"), "{text}");
        let path = x.path.clone();
        drop(x);
        assert!(!path.exists());
        assert!(!old.exists() && new.exists());
        assert!(!auth.exists() && recent.exists());
        // A sign-in file's name, and (on Unix) only its user's.
        let a = new_file(&dir, AUTH, "{}").unwrap();
        assert!(
            a.path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with(AUTH)
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&a.path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop((a, y));
        // Those not yet removed, removed at once as the app closes (a list of this test's
        // own: the app's is not closed), and none made after.
        static MINE: Files = Files::new();
        let (b, c) = (
            MINE.make(&dir, AUTH, "{}").unwrap(),
            MINE.make(&dir, "", "{}").unwrap(),
        );
        let (pb, pc) = (b.path.clone(), c.path.clone());
        MINE.close();
        assert!(!pb.exists() && !pc.exists());
        assert!(MINE.make(&dir, AUTH, "{}").is_err());
        drop((b, c));
        assert!(MINE.lock().paths.is_empty());
        // One that could not be removed as dropped (a folder in its place): kept, and
        // removed as the next is made once it can be.
        static STUCK: Files = Files::new();
        let f = STUCK.make(&dir, "", "{}").unwrap();
        let at = f.path.clone();
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir(&at).unwrap();
        drop(f);
        assert_eq!(STUCK.lock().stuck, std::slice::from_ref(&at));
        assert!(STUCK.lock().paths.is_empty());
        std::fs::remove_dir(&at).unwrap();
        std::fs::write(&at, "").unwrap();
        let g = STUCK.make(&dir, "", "{}").unwrap();
        assert!(!at.exists() && STUCK.lock().stuck.is_empty());
        drop(g);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbers_as_javascript_writes_them() {
        // As node's `String(n)` gives them.
        let cases = [
            ("1.0", "1"),
            ("1e3", "1000"),
            ("1.5", "1.5"),
            ("-3", "-3"),
            ("-0", "0"),
            ("-0.0", "0"),
            ("0.000001", "0.000001"),
            ("1.5e-6", "0.0000015"),
            ("1e-7", "1e-7"),
            ("123e-20", "1.23e-18"),
            ("1e20", "100000000000000000000"),
            ("1e21", "1e+21"),
            ("1e300", "1e+300"),
            ("1.2345678901234567e20", "123456789012345670000"),
            ("1152921504606846976", "1152921504606847000"),
            ("12345.678", "12345.678"),
            ("-2.5e-7", "-2.5e-7"),
            ("5e-324", "5e-324"),
            ("1.7976931348623157e308", "1.7976931348623157e+308"),
            ("123456789012345678901234567890", "1.2345678901234568e+29"),
            ("9007199254740993", "9007199254740992"),
            ("9.999999999999999e-7", "0.000001"),
        ];
        for (text, want) in cases {
            let v: Value = serde_json::from_str(text).unwrap();
            let Value::Number(n) = v else {
                panic!("{text}")
            };
            assert_eq!(number(&n), want, "{text}");
        }
    }

    #[test]
    fn only_how_it_signs_in_taken() {
        let text = r#"{"env":{"A":"1","N":2,"T":true,"U":null,"":"x","B=C":"y","D":"z\u0000",
            "O":{},"E":1e3,"F":1.0,"H":1.5,"I":-3},
            "apiKeyHelper":"k","hooks":{"Stop":[]},"model":"m"}"#;
        let auth = auth_settings(text);
        let env: Vec<(&str, &str)> = auth.env.iter().map(|(k, v)| (&**k, &**v)).collect();
        // Numbers as JavaScript writes them.
        let want = [
            ("A", "1"),
            ("E", "1000"),
            ("F", "1"),
            ("H", "1.5"),
            ("I", "-3"),
        ];
        assert_eq!(env[..5], want);
        assert_eq!(env[5..], [("N", "2"), ("T", "true")]);
        let v: Value = serde_json::from_str(auth.settings.as_deref().unwrap()).unwrap();
        assert_eq!(v, serde_json::json!({"apiKeyHelper": "k"}));
        assert_eq!(auth_settings(r#"{"hooks":{}}"#), Auth::default());
        assert_eq!(auth_settings("not json"), Auth::default());
    }

    #[test]
    fn stops_before_and_after_start() {
        // A stop of tickets up to 2 coming before 2 started: 2 stopped when it starts, 3 not.
        let shared = Shared::default();
        shared.cancel(2);
        assert!(shared.cancelled(1) && shared.cancelled(2) && !shared.cancelled(3));
        let events = Mutex::new(Vec::new());
        let send = |e: AgentEvent| events.lock().unwrap().push(e);
        let ask = Ask {
            input: Path::new("in.apk"),
            prompt: "",
            session: None,
            ticket: 2,
        };
        let base = test_dir("agent-stop-test");
        run(&ask, &Dirs::under(&base), &shared, &send);
        assert_eq!(events.into_inner().unwrap(), [AgentEvent::Stopped]);
        // Stops only grow (one asked late does not undo a larger).
        shared.cancel(1);
        assert!(shared.cancelled(2));
    }

    #[test]
    fn resumed_and_only_its_tools() {
        let ask = Ask {
            input: Path::new("in.apk"),
            prompt: "",
            session: Some("s1"),
            ticket: 1,
        };
        let a = args(Path::new("c.json"), &ask, Some(Path::new("s.json")));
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
        assert!(a.contains(&"--disable-slash-commands".to_string()));
        assert_eq!(at("--setting-sources").as_deref(), Some(""));
        assert_eq!(at("--settings").as_deref(), Some("s.json"));
        assert!(!args(Path::new("c.json"), &ask, None).contains(&"--settings".into()));
        assert!(at("--append-system-prompt").is_some_and(|s| s.contains("in.apk")));
    }
}
