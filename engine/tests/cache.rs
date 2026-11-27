//! A session with a store of written code: what it gives from the store is what it
//! wrote, a second session of the same input finds it, and one of the same input open
//! meanwhile goes without.

use std::path::PathBuf;

use engine::session::{SearchEvent, Session, Store};

fn input() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/smali/edge.dex")
}

fn open(root: &std::path::Path) -> (Session, engine::session::Opened) {
    Session::open_cached(
        vec![input()],
        Session::options(true),
        root,
        engine::cache::DEFAULT_SIZE,
    )
    .unwrap()
}

fn hits(s: &Session, text: &str) -> Vec<String> {
    let search = s
        .search(engine::search::Query {
            text: text.into(),
            regex: false,
            ignore_case: false,
            limit: 1000,
        })
        .unwrap();
    let mut out = Vec::new();
    for e in search.events() {
        match e {
            SearchEvent::Hit(h) => out.push(format!("{}:{}:{}", h.class, h.line, h.text)),
            SearchEvent::Done(r) => {
                r.unwrap();
                break;
            }
        }
    }
    out
}

#[test]
fn stored_texts_are_the_written_ones() {
    let root = std::env::temp_dir().join(format!("code-cache-session-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (plain, _) = Session::open(vec![input()], Session::options(true)).unwrap();
    let want = plain.class_text("e.Edge").unwrap().unwrap().text;
    let want_hits = hits(&plain, "return");
    drop(plain);

    let (first, opened) = open(&root);
    assert!(
        matches!(opened.store, Store::Open { classes: 0, .. }),
        "{:?}",
        opened.store
    );
    assert_eq!(first.class_text("e.Edge").unwrap().unwrap().text, want);
    // The same input open meanwhile: no store.
    let (busy, opened) = open(&root);
    assert!(matches!(opened.store, Store::Busy), "{:?}", opened.store);
    assert_eq!(hits(&busy, "return"), want_hits);
    drop(busy);
    assert_eq!(hits(&first, "return"), want_hits);
    drop(first);

    let (again, opened) = open(&root);
    let Store::Open { classes, .. } = opened.store else {
        panic!("{:?}", opened.store)
    };
    assert_eq!(classes, 2);
    assert_eq!(again.class_text("e.Edge").unwrap().unwrap().text, want);
    assert_eq!(hits(&again, "return"), want_hits);
    drop(again);
    let _ = std::fs::remove_dir_all(&root);
}
