//! Server of tools for AI agents (Model Context Protocol, over stdio): an agent opens an
//! input and reads its classes through the same session the desktop app uses.
//!
//! Messages are JSON-RPC 2.0, one per line on stdin and stdout; anything else this
//! writes goes to stderr. `mcp [input]` opens `input` first.

mod protocol;
mod tools;

use std::io::{BufRead, Write};

fn main() -> anyhow::Result<()> {
    let mut server = tools::Server::default();
    if let Some(input) = std::env::args_os().nth(1)
        && let Err(e) = server.open(std::path::PathBuf::from(input))
    {
        eprintln!("could not open the input named: {e}");
    }
    let stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    for line in stdin.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(answer) = protocol::answer(&mut server, &line) {
            writeln!(stdout, "{answer}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
