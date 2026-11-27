//! Checks a session against a run: `session_diff <input> <sources dir> [restructure]`
//! opens the input as a session, writes every top-level class through it and compares
//! each with the file a run wrote under `<sources dir>` (the same options). Prints the
//! classes that differ and a count; exits 1 when any does.

use std::path::PathBuf;

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(dir)) = (args.first(), args.get(1)) else {
        eprintln!("usage: session_diff <input> <sources dir> [restructure]");
        return std::process::ExitCode::from(2);
    };
    let restructure = args.get(2).is_some_and(|a| a == "restructure");
    let opts = engine::driver::Options {
        output_dir: PathBuf::new(),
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
        simple: restructure,
        inline: restructure,
        progress: None,
        text_limits: engine::driver::TextLimits::default(),
    };
    let t = std::time::Instant::now();
    let (session, opened) = match engine::session::Session::open(vec![input.into()], opts) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("open failed: {e}");
            return std::process::ExitCode::from(2);
        }
    };
    eprintln!(
        "opened: {} classes in {:.0} ms",
        opened.classes.len(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    let mut seen = std::collections::HashSet::new();
    let (mut same, mut differ, mut missing) = (0u32, 0u32, 0u32);
    let t = std::time::Instant::now();
    for c in &opened.classes {
        if !seen.insert(c.file.clone()) {
            continue;
        }
        let want = std::fs::read_to_string(std::path::Path::new(dir).join(&c.file)).ok();
        let got = session.class_text(&c.raw);
        match (want, got) {
            (Some(w), Ok(Some(g))) if w == g.text => same += 1,
            (None, _) => missing += 1,
            (_, got) => {
                differ += 1;
                if differ <= 20 {
                    println!("differs: {} ({})", c.raw, c.file.display());
                    if let Err(e) = got {
                        println!("  error: {e}");
                    }
                }
            }
        }
    }
    eprintln!(
        "same {same}, differ {differ}, missing {missing} in {:.0} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    if differ > 0 {
        std::process::ExitCode::from(1)
    } else {
        std::process::ExitCode::SUCCESS
    }
}
