//! Server of tools for AI agents (Model Context Protocol, over stdio): an agent opens an
//! input and reads its classes through the same session the desktop app uses.
//!
//! Messages are JSON-RPC 2.0, one per line on stdin and stdout; anything else this
//! writes goes to stderr. `mcp [input]` opens `input` first. Lines are read on a thread
//! of their own, so while a tool runs (a search) the server still takes its cancelling,
//! answers pings and tells its progress; other requests wait for it, in order.

mod protocol;
mod tools;

use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Least time between two progress notifications of a request.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

/// The lines read (as bytes: one not UTF-8 is answered as unreadable), those put off
/// while a tool ran, the requests cancelled before they ran (ids as JSON text), and
/// where answers go.
struct Io {
    lines: mpsc::Receiver<Vec<u8>>,
    held: VecDeque<Vec<u8>>,
    cancelled: HashSet<String>,
    out: std::io::Stdout,
    /// The progress last told of the request running, and when.
    progressed: Option<(Instant, usize)>,
}

impl Io {
    /// The next line to answer: put off ones first; a request cancelled before it ran
    /// is passed over (it takes no answer).
    fn next(&mut self) -> Option<Vec<u8>> {
        loop {
            let line = self.held.pop_front().or_else(|| self.lines.recv().ok())?;
            match protocol::request_id(&line) {
                Some(id) if self.cancelled.remove(&id.to_string()) => {}
                _ => return Some(line),
            }
        }
    }

    fn write(&mut self, text: &str) -> std::io::Result<()> {
        let mut out = self.out.lock();
        writeln!(out, "{text}")?;
        out.flush()
    }
}

impl protocol::Meanwhile for Io {
    fn check(&mut self, id: &Value, token: Option<&Value>, done: usize, total: usize) -> bool {
        let mut cancelled = false;
        loop {
            let line = match self.lines.try_recv() {
                Ok(l) => l,
                Err(mpsc::TryRecvError::Empty) => break,
                // Input closed: the client is gone, nothing to run for.
                Err(mpsc::TryRecvError::Disconnected) => {
                    cancelled = true;
                    break;
                }
            };
            match protocol::seen(&line, id) {
                protocol::Seen::Cancel => cancelled = true,
                protocol::Seen::CancelOther(other) => {
                    self.cancelled.insert(other.to_string());
                }
                // Its writing failing, the client is gone: nothing to run for.
                protocol::Seen::Answer(a) => cancelled |= self.write(&a).is_err(),
                protocol::Seen::Later => self.held.push_back(line),
            }
        }
        // Progress told each second, when it went on (it only ever grows).
        if let Some(token) = token
            && self
                .progressed
                .is_none_or(|(t, told)| t.elapsed() >= PROGRESS_EVERY && done > told)
        {
            self.progressed = Some((Instant::now(), done));
            cancelled |= self.write(&protocol::progress(token, done, total)).is_err();
        }
        cancelled
    }
}

fn main() -> anyhow::Result<()> {
    let mut server = tools::Server::default();
    if let Some(input) = std::env::args_os().nth(1)
        && let Err(e) = server.open(std::path::PathBuf::from(input))
    {
        eprintln!("could not open the input named: {e}");
    }
    let (send, lines) = mpsc::channel();
    std::thread::Builder::new()
        .name("stdin".into())
        .spawn(move || {
            let mut stdin = std::io::stdin().lock();
            loop {
                let mut line = Vec::new();
                match stdin.read_until(b'\n', &mut line) {
                    Ok(0) => break,
                    Ok(_) if line.trim_ascii().is_empty() => {}
                    Ok(_) => {
                        if send.send(line).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        eprintln!("stdin could not be read: {e}");
                        break;
                    }
                }
            }
        })?;
    let mut io = Io {
        lines,
        held: VecDeque::new(),
        cancelled: HashSet::new(),
        out: std::io::stdout(),
        progressed: None,
    };
    while let Some(line) = io.next() {
        io.progressed = None;
        if let Some(answer) = protocol::answer(&mut server, &line, &mut io) {
            io.write(&answer)?;
        }
    }
    Ok(())
}
