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
    let mut stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    // Lines as bytes: one not UTF-8 is answered as unreadable, the server going on.
    let mut line = Vec::new();
    loop {
        line.clear();
        if stdin.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.trim_ascii().is_empty() {
            continue;
        }
        if let Some(answer) = protocol::answer(&mut server, &line) {
            writeln!(stdout, "{answer}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
