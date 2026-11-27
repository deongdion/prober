//! Searches an input's code through a session:
//! `session_search <input> <text> [regex] [threads=N] [ask] [cancel]`. Prints each hit as
//! `file:line:start:text` (restructure mode), then how it went; with `ask`, asks for a
//! class at each hit and tells how long it took (answered while the search runs); with
//! `cancel`, cancels the search at its first hit.

use std::sync::atomic::Ordering::Relaxed;

use engine::search::Query;
use engine::session::{SearchEvent, Session};

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(text)) = (args.first(), args.get(1)) else {
        eprintln!("usage: session_search <input> <text> [regex] [threads=N] [ask] [cancel]");
        return std::process::ExitCode::from(2);
    };
    let flag = |f: &str| args.iter().skip(2).any(|a| a == f);
    let mut opts = Session::options(true);
    opts.threads = args
        .iter()
        .find_map(|a| a.strip_prefix("threads="))
        .and_then(|n| n.parse().ok());
    let (session, opened) = match Session::open(vec![input.into()], opts) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("open failed: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    let file_of: std::collections::HashMap<&str, String> = opened
        .classes
        .iter()
        .map(|c| (c.raw.as_str(), c.file.to_string_lossy().replace('\\', "/")))
        .collect();
    let t = std::time::Instant::now();
    let search = match session.search(Query {
        text: text.clone(),
        regex: flag("regex"),
        ignore_case: false,
        limit: usize::MAX,
    }) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("search failed: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    for event in search.events() {
        match event {
            SearchEvent::Hit(h) => {
                let file = file_of.get(h.class.as_str()).map_or("?", |f| f.as_str());
                println!("{file}:{}:{}:{}", h.line, h.start, h.text);
                if flag("ask") {
                    let other = opened
                        .classes
                        .last()
                        .map(|c| c.raw.clone())
                        .unwrap_or_default();
                    let asked = std::time::Instant::now();
                    let got = session.class_text(&other);
                    eprintln!(
                        "class asked during the search: {} in {} ms",
                        got.is_ok(),
                        asked.elapsed().as_millis()
                    );
                }
                if flag("cancel") {
                    search.cancel();
                }
            }
            SearchEvent::Done(r) => {
                eprintln!(
                    "{r:?} in {} ms ({} of {} classes)",
                    t.elapsed().as_millis(),
                    search.progress.done.load(Relaxed),
                    search.progress.total.load(Relaxed)
                );
                break;
            }
        }
    }
    std::process::ExitCode::SUCCESS
}
