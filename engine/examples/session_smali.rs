//! Writes the smali view of every top-level class through a session:
//! `session_smali <input> <out>` gives `<out>/<raw name>.smali` (to compare with the
//! reference's smali view), telling of any whose class heads are not where said.

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(input), Some(out)) = (args.first(), args.get(1)) else {
        eprintln!("usage: session_smali <input> <out>");
        std::process::exit(2);
    };
    let out = std::path::Path::new(out);
    std::fs::create_dir_all(out)?;
    let opts = engine::session::Session::options(true);
    let (session, opened) = engine::session::Session::open(vec![input.into()], opts)?;
    let t = std::time::Instant::now();
    let mut n = 0;
    for c in opened.classes.iter().filter(|c| c.top.is_none()) {
        if let Some(smali) = session.class_smali(&c.raw)? {
            // Each head said is at its line, and the text has no other.
            let lines: Vec<&str> = smali.text.split('\n').collect();
            let heads = lines
                .iter()
                .filter(|l| l.starts_with("###### Class "))
                .count();
            let placed = smali.heads.iter().all(|(raw, at)| {
                lines.get(*at).is_some_and(|l| {
                    l.starts_with("###### Class ") && l.ends_with(&format!(" ({raw})"))
                })
            });
            if !placed || heads != smali.heads.len() {
                eprintln!("heads misplaced in {}", c.raw);
            }
            std::fs::write(out.join(format!("{}.smali", c.raw)), smali.text)?;
            n += 1;
        }
    }
    eprintln!(
        "{n} classes in {:.0} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}
