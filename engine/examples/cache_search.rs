//! Opens an input with a store of written code and searches it, telling how long each
//! took: `cache_search <input> <store root> <text> [times]` (each time a session of its
//! own, so the times after the first find what the first stored). Each search's hits
//! are written to `<store root>/hits-<n>.txt` (to compare with a search without a store).

use std::io::Write;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(root), Some(text)) = (args.first(), args.get(1), args.get(2)) else {
        eprintln!("usage: cache_search <input> <store root> <text> [times]");
        std::process::exit(2);
    };
    let times: usize = args.get(3).map_or(Ok(2), |t| t.parse())?;
    let root = std::path::Path::new(root);
    for n in 0..times {
        let t = std::time::Instant::now();
        let opts = engine::session::Session::options(true);
        let (session, opened) = engine::session::Session::open_cached(
            vec![input.into()],
            opts,
            root,
            engine::cache::DEFAULT_SIZE,
        )?;
        let opened_ms = t.elapsed().as_secs_f64() * 1000.0;
        let t = std::time::Instant::now();
        let search = session.search(engine::search::Query {
            text: text.clone(),
            regex: false,
            ignore_case: false,
            limit: usize::MAX,
        })?;
        let mut out =
            std::io::BufWriter::new(std::fs::File::create(root.join(format!("hits-{n}.txt")))?);
        let mut hits = 0;
        for e in search.events() {
            match e {
                engine::session::SearchEvent::Hit(h) => {
                    hits += 1;
                    writeln!(out, "{}:{}:{}:{}", h.class, h.line, h.start, h.text)?;
                }
                engine::session::SearchEvent::Done(r) => {
                    let r = r?;
                    eprintln!(
                        "run {n}: store {:?}; opened in {opened_ms:.0} ms; {hits} hits in {} classes ({} failed) in {:.0} ms",
                        opened.store,
                        r.classes,
                        r.failed,
                        t.elapsed().as_secs_f64() * 1000.0
                    );
                    break;
                }
            }
        }
    }
    Ok(())
}
