//! Server of tools for AI agents (Model Context Protocol, over stdio): an agent opens an
//! input and reads its classes through the same session the desktop app uses.
//!
//! Messages are JSON-RPC 2.0, one per line on stdin and stdout; anything else this
//! writes goes to stderr. `mcp [input]` opens `input` first. Lines are read on a thread
//! of their own, so while a tool runs (a search) the server still takes its cancelling,
//! answers pings and tells its progress; other requests wait for it, in order (a
//! request of a batch may be cancelled before its turn too). The input closing is the
//! client shutting down (the protocol's way for stdio): a tool running then stops
//! unanswered, none is called after it (even of lines read before), and the server
//! ends; a client keeps its input open until it has its answers.

mod protocol;
mod tools;

use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Least time between two progress notifications of a request.
const PROGRESS_EVERY: Duration = Duration::from_secs(1);

/// The lines read (as bytes: one not UTF-8 is answered as unreadable), those put off
/// while a tool ran, whether the input closed while one ran, and where answers go.
struct Io {
    lines: mpsc::Receiver<Vec<u8>>,
    held: VecDeque<Vec<u8>>,
    /// Requests cancelled while the line being answered is (ids), not among the held:
    /// of its batch, if it is one (forgotten with it).
    cancels: Vec<Value>,
    closed: bool,
    out: std::io::Stdout,
    /// The progress last told of the request running, and when.
    progressed: Option<(Instant, usize)>,
}

impl Io {
    /// The next line to answer: put off ones first; none once the input closed while a
    /// tool ran (the client shutting down, as the protocol has it for stdio: what was
    /// put off is dropped).
    fn next(&mut self) -> Option<Vec<u8>> {
        if self.closed {
            return None;
        }
        self.cancels.clear();
        self.held.pop_front().or_else(|| self.lines.recv().ok())
    }

    /// Takes the lines come while request `id` is answered: whether it is cancelled (or
    /// the input closed).
    fn take(&mut self, id: &Value) -> bool {
        let mut cancelled = false;
        loop {
            let line = match self.lines.try_recv() {
                Ok(l) => l,
                Err(mpsc::TryRecvError::Empty) => break,
                // Input closed: the client shuts down, nothing to run for.
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.closed = true;
                    cancelled = true;
                    break;
                }
            };
            match protocol::seen(&line, id) {
                protocol::Seen::Cancel => cancelled = true,
                // A request put off, cancelled: dropped (it takes no answer). One not put
                // off may be of the batch being answered; else it was answered already
                // (or never sent): nothing to do.
                protocol::Seen::CancelOther(other) => {
                    match self
                        .held
                        .iter()
                        .position(|l| protocol::request_id(l).as_ref() == Some(&other))
                    {
                        Some(at) => {
                            self.held.remove(at);
                        }
                        None => self.cancels.push(other),
                    }
                }
                // Its writing failing, the client is gone: nothing to run for.
                protocol::Seen::Answer(a) => cancelled |= self.write(&a).is_err(),
                protocol::Seen::Later => self.held.push_back(line),
            }
        }
        cancelled || self.closed
    }

    fn write(&mut self, text: &str) -> std::io::Result<()> {
        let mut out = self.out.lock();
        writeln!(out, "{text}")?;
        out.flush()
    }
}

impl protocol::Meanwhile for Io {
    fn dropped(&mut self, id: &Value) -> bool {
        let gone = self.take(id);
        match self.cancels.iter().position(|c| c == id) {
            Some(at) => {
                self.cancels.remove(at);
                true
            }
            None => gone,
        }
    }

    fn check(&mut self, id: &Value, token: Option<&Value>, done: usize, total: usize) -> bool {
        let mut cancelled = self.take(id);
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
        cancels: Vec::new(),
        closed: false,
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
