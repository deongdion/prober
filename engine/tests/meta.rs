//! Where a written file names what: for every top-level class of the test inputs, the
//! marks are in order, apart, on the file's characters and its names; a member's mark is
//! at its name (a constructor's at its class's); each class's file declares it; and most
//! names are marked.

use std::path::PathBuf;

use engine::meta::Node;
use engine::session::Session;

fn inputs() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/smali");
    ["edge.dex", "edge2.dex", "edge3.dex", "nest.dex"]
        .iter()
        .map(|n| dir.join(n))
        .collect()
}

fn is_name(w: &str) -> bool {
    w.chars().next().is_some_and(|c| !c.is_ascii_digit())
        && w.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '$' || !c.is_ascii())
}

#[test]
fn marks_where_names_are() {
    let (mut names, mut marked) = (0usize, 0usize);
    for input in inputs() {
        let (session, opened) = Session::open(vec![input.clone()], Session::options(true))
            .unwrap_or_else(|e| panic!("{}: {e}", input.display()));
        for c in opened.classes.iter().filter(|c| c.top.is_none()) {
            let Some((written, meta)) = session.class_meta(&c.raw).unwrap() else {
                continue;
            };
            let meta = meta.expect("marked");
            let text = &written.text;
            let mut last = 0;
            for m in &meta.marks {
                assert!(last <= m.start && m.start < m.end && m.end <= text.len());
                last = m.end;
                let w = text.get(m.start..m.end).expect("on characters");
                assert!(is_name(w), "{}: {w:?}", c.raw);
                match &m.node {
                    Node::Method { name, .. } if name == "<init>" => {}
                    // (One no name in code, `a b`, is written otherwise.)
                    Node::Method { name, .. } | Node::Field { name, .. } if is_name(name) => {
                        assert_eq!(w, name, "{}", c.raw)
                    }
                    Node::Method { .. } | Node::Field { .. } => {}
                    Node::Class(_) => {}
                }
            }
            for &(a, b) in &meta.missed {
                assert!(!meta.marks.iter().any(|m| m.start < b && a < m.end));
            }
            assert!(
                meta.marks
                    .iter()
                    .any(|m| m.declared && m.node == Node::Class(c.raw.clone())),
                "{} not declared",
                c.raw
            );
            names += meta.names;
            marked += meta.marks.len();
        }
    }
    assert!(marked * 100 >= names * 80, "{marked} of {names} marked");
}
