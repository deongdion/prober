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
    /// The line, or of a long one (over [`LINE_TEXT`] bytes) a part around the match,
    /// cut at characters.
    pub text: String,
    /// Where `text` starts on the line, in characters from 0 (0 unless it is a part).
    pub text_start: usize,
}

/// How a search went.
#[derive(Debug, Clone, Default)]
pub struct Searched {
    /// Top-level classes whose files were searched.
    pub classes: usize,
    /// Top-level classes that could not be written (not searched).
    pub failed: usize,
    pub hits: usize,
    /// Whether it stopped before the end: at its limit of hits (more may be found
    /// after them; it stops when they are given and classes are left), or cancelled.
    pub stopped: bool,
}

/// Most bytes of a line given with a hit, and most of them before the match on a long
/// line.
pub const LINE_TEXT: usize = 400;
const BEFORE: usize = 80;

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
        // Characters counted from the last place asked for (on, or back a little to a
        // part's start), so a line is counted about once.
        let (mut at, mut count) = (0, 0);
        let mut chars = |b: usize| {
            if b >= at {
                count += line.get(at..b).map_or(0, |s| s.chars().count());
            } else {
                count -= line.get(b..at).map_or(0, |s| s.chars().count());
            }
            at = b;
            count
        };
        for m in re.find_iter(line) {
            if m.start() == m.end() {
                continue;
            }
            if out.len() >= most {
                return out;
            }
            let floor = |mut b: usize| {
                while !line.is_char_boundary(b) {
                    b -= 1;
                }
                b
            };
            // The whole line, or a part of a long one from a little before the match (from
            // the match when that would leave its end out; as long as it may be near the
            // line's end).
            let ceil = |mut b: usize| {
                while b < line.len() && !line.is_char_boundary(b) {
                    b += 1;
                }
                b
            };
            let (from, to) = if line.len() <= LINE_TEXT {
                (0, line.len())
            } else {
                // (At a character first, so the lengths below are the part's.)
                let mut from = floor(m.start().saturating_sub(BEFORE));
                if m.end() > from + LINE_TEXT {
                    from = m.start();
                }
                if from + LINE_TEXT >= line.len() {
                    // To the line's end, its start rounded up to a character's.
                    (ceil(line.len() - LINE_TEXT), line.len())
                } else {
                    (from, floor(from + LINE_TEXT))
                }
            };
            let text_start = chars(from);
            let start = chars(m.start());
            let end = chars(m.end());
            out.push(Hit {
                class: class.to_string(),
                line: n + 1,
                start,
                end,
                text: line.get(from..to).unwrap_or_default().to_string(),
                text_start,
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

    #[test]
    fn long_lines() {
        // A match far into a long line: a part around it, and where that part starts.
        let line = format!(
            "{}é{}needle{}",
            "a".repeat(500),
            "b".repeat(300),
            "c".repeat(500)
        );
        let re = matcher(&query("needle", false, false, 10)).unwrap();
        let h = find_in(&format!("x\n{line}"), &re, "a.B", 10);
        assert_eq!((h[0].line, h[0].start, h[0].end), (2, 801, 807));
        assert!(h[0].text.len() <= LINE_TEXT);
        let part: Vec<char> = h[0].text.chars().collect();
        let s = h[0].start - h[0].text_start;
        assert_eq!(part[s..s + 6].iter().collect::<String>(), "needle");
        assert_eq!(h[0].text_start, 801 - BEFORE);
        // Two matches close on a long line: the second's part starts before the first's
        // end, its columns still right.
        let line = format!("{}needle é needle{}", "a".repeat(500), "c".repeat(500));
        let h = find_in(&line, &re, "a.B", 10);
        let cols: Vec<(usize, usize, usize)> =
            h.iter().map(|h| (h.start, h.end, h.text_start)).collect();
        assert_eq!(cols, [(500, 506, 420), (509, 515, 430)]);
        // Near the line's end: a part as long as may be, the match in it.
        let line = format!("{}needle!", "a".repeat(1000));
        let h = find_in(&line, &re, "a.B", 10);
        assert_eq!(
            (h[0].text.len(), h[0].text_start),
            (LINE_TEXT, 1007 - LINE_TEXT)
        );
        assert!(h[0].text.contains("needle!"));
        // Near the end of a line of wide characters: the last one in, the part no longer
        // than LINE_TEXT bytes.
        let wide = matcher(&query("한", false, false, 1000)).unwrap();
        let h = find_in(&"한".repeat(200), &wide, "a.B", 1000);
        let last = h.last().unwrap();
        assert!(last.text.ends_with('한') && last.text.len() <= LINE_TEXT);
        let part: Vec<char> = last.text.chars().collect();
        assert_eq!(part[last.start - last.text_start], '한');
        assert_eq!(last.text_start + part.len(), 200);
        // Wide characters before a match nearly as long as the part after BEFORE: the
        // part still holds all of it.
        let near = matcher(&query("ax{320}b", true, false, 10)).unwrap();
        let line = format!(
            "{}a{}b{}",
            "é".repeat(100),
            "x".repeat(320),
            "b".repeat(100)
        );
        let h = find_in(&line, &near, "a.B", 10);
        let part = h[0].text.chars().count();
        assert!(h[0].text_start <= h[0].start && h[0].end <= h[0].text_start + part);
        // A match longer than the part after BEFORE: the part starts at it.
        let long = matcher(&query("x{350}", true, false, 10)).unwrap();
        let line = format!("{}{}", "a".repeat(600), "x".repeat(350));
        let h = find_in(&format!("{line}{}", "b".repeat(600)), &long, "a.B", 10);
        assert_eq!((h[0].start, h[0].end, h[0].text_start), (600, 950, 600));
        // A short line whole.
        let h = find_in("int needle;", &re, "a.B", 10);
        assert_eq!((h[0].text.as_str(), h[0].text_start), ("int needle;", 0));
    }
}
