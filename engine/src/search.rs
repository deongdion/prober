//! Searching the code written for an input's classes: what to look for, what is found,
//! and the matching of one class's text (see [`crate::driver::Classes::search`]).

use std::sync::atomic::{AtomicBool, AtomicUsize};

use crate::{Error, Result};

/// What a code search looks for.
#[derive(Debug, Clone)]
pub struct Query {
    /// Text to find, or a regular expression when `regex`.
    pub text: String,
    pub regex: bool,
    pub ignore_case: bool,
    /// Most hits given; the search stops at them.
    pub limit: usize,
}

/// One place found: a match on a line of a class's file.
#[derive(Debug, Clone)]
pub struct Hit {
    /// Raw name of the top-level class whose file it is in.
    pub class: String,
    /// Line, from 1.
    pub line: usize,
    /// Where the match starts and ends on the line, in characters from 0.
    pub start: usize,
    pub end: usize,
    /// The line (at most [`LINE_TEXT`] bytes of it, cut at a character).
    pub text: String,
}

/// How a search went.
#[derive(Debug, Clone, Default)]
pub struct Searched {
    /// Top-level classes whose files were searched.
    pub classes: usize,
    /// Top-level classes that could not be written (not searched).
    pub failed: usize,
    pub hits: usize,
    /// Whether it stopped before the end: at its limit of hits, or cancelled.
    pub stopped: bool,
}

/// Most bytes of a line given with a hit.
pub const LINE_TEXT: usize = 400;

/// A search's state, shared by the threads doing it and whoever started it.
#[derive(Debug, Default)]
pub struct Progress {
    /// Set to stop the search (it stops after the classes being written).
    pub cancel: AtomicBool,
    /// Top-level classes searched so far, and in all.
    pub done: AtomicUsize,
    pub total: AtomicUsize,
    /// Hits given so far.
    pub hits: AtomicUsize,
}

/// The matcher of a query (nothing to find, or a bad regular expression, is an error).
pub fn matcher(q: &Query) -> Result<regex::Regex> {
    if q.text.is_empty() {
        return Err(Error::Pattern("nothing to find".into()));
    }
    let pattern = if q.regex {
        q.text.clone()
    } else {
        regex::escape(&q.text)
    };
    regex::RegexBuilder::new(&pattern)
        .case_insensitive(q.ignore_case)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| Error::Pattern(e.to_string()))
}

/// The hits of `re` in `text` (the file of top-level class `class`), at most `most`.
pub fn find_in(text: &str, re: &regex::Regex, class: &str, most: usize) -> Vec<Hit> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        for m in re.find_iter(line) {
            if m.start() == m.end() {
                continue;
            }
            if out.len() >= most {
                return out;
            }
            let chars = |b: usize| line.get(..b).map_or(0, |s| s.chars().count());
            let mut cut = line.len().min(LINE_TEXT);
            while !line.is_char_boundary(cut) {
                cut -= 1;
            }
            out.push(Hit {
                class: class.to_string(),
                line: n + 1,
                start: chars(m.start()),
                end: chars(m.end()),
                text: line.get(..cut).unwrap_or_default().to_string(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(text: &str, q: &Query) -> Vec<(usize, usize, usize)> {
        let re = matcher(q).unwrap();
        find_in(text, &re, "a.B", q.limit)
            .into_iter()
            .map(|h| (h.line, h.start, h.end))
            .collect()
    }

    fn query(text: &str, regex: bool, ignore_case: bool, limit: usize) -> Query {
        Query {
            text: text.into(),
            regex,
            ignore_case,
            limit,
        }
    }

    #[test]
    fn plain_and_regex() {
        let text = "int a = f(1);\n// é F(2)\nf(f(3));";
        assert_eq!(
            hits(text, &query("f(", false, false, 10)),
            [(1, 8, 10), (3, 0, 2), (3, 2, 4)]
        );
        assert_eq!(hits(text, &query("f(", false, true, 10)).len(), 4);
        // Columns count characters (`é` is two bytes).
        assert_eq!(
            hits(text, &query("F\\(\\d\\)", true, false, 10)),
            [(2, 5, 9)]
        );
        assert_eq!(hits(text, &query("f(", false, false, 2)).len(), 2);
        assert!(matcher(&query("(", true, false, 1)).is_err());
        assert!(matcher(&query("", false, false, 1)).is_err());
        // Empty matches are no hits.
        assert!(hits(text, &query("x*", true, false, 10)).is_empty());
    }
}
