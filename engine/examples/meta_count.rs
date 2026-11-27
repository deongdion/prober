//! Counts what [`engine::meta`] marks in every top-level class of an input:
//! `meta_count <input> [missed|marks]`; with `missed`, prints each name left unmarked
//! with its line, with `marks` each mark (to see what is missed, and what is marked).

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(input) = args.first() else {
        eprintln!("usage: meta_count <input> [missed|marks]");
        std::process::exit(2);
    };
    let show = args.get(1).map_or("", String::as_str);
    let t = std::time::Instant::now();
    let (session, opened) = engine::session::Session::open(
        vec![input.into()],
        engine::session::Session::options(true),
    )?;
    let (mut names, mut marks, mut declared, mut classes, mut files) = (0, 0, 0, 0, 0);
    for c in opened.classes.iter().filter(|c| c.top.is_none()) {
        let Ok(Some((written, Some(meta)))) = session.class_meta(&c.raw) else {
            continue;
        };
        let text = &written.text;
        files += 1;
        names += meta.names;
        marks += meta.marks.len();
        declared += meta.marks.iter().filter(|m| m.declared).count();
        classes += meta
            .marks
            .iter()
            .filter(|m| matches!(m.node, engine::meta::Node::Class(_)))
            .count();
        let line_of = |start: usize, end: usize| {
            let from = text[..start].rfind('\n').map_or(0, |n| n + 1);
            let to = text[end..].find('\n').map_or(text.len(), |n| end + n);
            (
                text[..start].matches('\n').count() + 1,
                text[from..to].trim(),
            )
        };
        if show == "missed" {
            for &(start, end) in &meta.missed {
                let (n, line) = line_of(start, end);
                println!("{}:{n}: {} | {line}", c.raw, &text[start..end]);
            }
        } else if show == "marks" {
            for m in &meta.marks {
                let (n, line) = line_of(m.start, m.end);
                println!(
                    "{}:{n}: {} {:?} | {line}",
                    c.raw,
                    &text[m.start..m.end],
                    m.node
                );
            }
        }
    }
    let share = 100.0 * marks as f64 / names.max(1) as f64;
    print!("{files} files, {names} names, {marks} marked ({share:.1}%), ");
    println!(
        "{declared} declarations, {classes} classes, {:.1} s",
        t.elapsed().as_secs_f64()
    );
    Ok(())
}
