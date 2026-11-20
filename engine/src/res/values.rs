//! `res/values*/*.xml` from a resource table.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write,
};

use super::{
    axml::{escape_attr, escape_text},
    names::{
        ATTR_L10N, ATTR_MAX, ATTR_MIN, ATTR_QUANTITIES, ATTR_TYPE, FORMAT_ENUM, FORMAT_FLAGS, Names,
    },
    table::{EntryValue, Table, Value},
};

/// One generated file: path under `res/` and its text.
pub struct ValuesFile {
    pub path: String,
    pub text: String,
}

/// A value that names a file of the archive (`res/drawable/a.png`): written as that
/// file, not as a value. Strings are always values.
pub fn is_file_value(t: &Table, ty: &str, v: &EntryValue, is_file: &dyn Fn(&str) -> bool) -> bool {
    ty != "string"
        && matches!(v, EntryValue::Simple(Value { ty: 0x03, data })
            if t.strings.get(*data).is_some_and(|s| s.starts_with("res/") && is_file(&s)))
}

/// A type name or qualifier string from the table as one path segment: no separators.
pub fn path_part(s: &str) -> String {
    s.replace(['/', '\\'], "_")
}

/// Values files of the app packages, one per (qualifiers, type), entries in id order.
/// `is_file` tells whether an archive entry exists.
pub fn files(t: &Table, names: &Names, is_file: &dyn Fn(&str) -> bool) -> Values {
    // (qualifiers, type name) -> lines.
    let mut groups: BTreeMap<(String, String), String> = BTreeMap::new();
    // Each entry once per file, although a malformed table may repeat it.
    let mut seen: HashSet<(String, String, u32)> = HashSet::new();
    let mut styled_cache: HashMap<u32, String> = HashMap::new();
    let mut total = 0usize;
    for pkg in &t.packages {
        for chunk in &pkg.chunks {
            let ty = t.type_name(pkg, chunk.type_id).into_owned();
            for e in &chunk.entries {
                if is_file_value(t, &ty, &e.value, is_file) {
                    continue;
                }
                let Some((_, name)) = names.app.get(&e.id) else {
                    continue;
                };
                if !seen.insert((chunk.qualifiers.clone(), ty.clone(), e.id)) {
                    continue;
                }
                let line = entry_xml(t, names, &ty, name, &e.value, &mut styled_cache);
                if line.is_empty() {
                    continue;
                }
                // A table that expands far beyond any real one is malformed: stop there.
                total += line.len();
                if total > MAX_VALUES_TEXT {
                    return out_of(groups, true);
                }
                groups
                    .entry((
                        chunk.qualifiers.clone(),
                        file_type(&ty, &e.value).to_string(),
                    ))
                    .or_default()
                    .push_str(&line);
            }
        }
    }
    out_of(groups, false)
}

/// Generated values text, in all files, beyond which the table is not decoded further.
pub const MAX_VALUES_TEXT: usize = 64 << 20;

fn out_of(groups: BTreeMap<(String, String), String>, truncated: bool) -> Values {
    let files = groups
        .into_iter()
        .map(|((q, ty), body)| ValuesFile {
            path: format!("values{}/{}.xml", path_part(&q), path_part(&file_name(&ty))),
            text: format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n{body}</resources>\n"
            ),
        })
        .collect();
    Values { files, truncated }
}

/// Values files, and whether generation stopped at [`MAX_VALUES_TEXT`].
pub struct Values {
    pub files: Vec<ValuesFile>,
    pub truncated: bool,
}

fn file_type<'a>(ty: &'a str, _v: &EntryValue) -> &'a str {
    ty
}

fn file_name(ty: &str) -> String {
    match ty {
        "plurals" => "plurals".into(),
        t if t.ends_with('s') => t.into(),
        t => format!("{t}s"),
    }
}

/// True if a value of data type `vt` can be written in the short element for `ty`
/// (`<dimen>` needs a dimension, `<integer>` an integer, ...); references always can.
fn fits_element(ty: &str, vt: u8) -> bool {
    matches!(vt, 0x01 | 0x02 | 0x07 | 0x08)
        || match ty {
            "string" => vt == 0x03,
            "bool" => vt == 0x12,
            "color" => (0x1c..=0x1f).contains(&vt),
            "dimen" => vt == 0x05,
            "integer" => matches!(vt, 0x10 | 0x11),
            "fraction" => vt == 0x06,
            "drawable" => (0x1c..=0x1f).contains(&vt),
            _ => false,
        }
}

fn entry_xml(
    t: &Table,
    names: &Names,
    ty: &str,
    name: &str,
    v: &EntryValue,
    cache: &mut HashMap<u32, String>,
) -> String {
    let mut o = String::new();
    let name = escape_attr(name);
    let ty_attr = escape_attr(ty);
    match v {
        EntryValue::Simple(value) => {
            let text = match value.ty {
                0x03 => cache
                    .entry(value.data)
                    .or_insert_with(|| styled(t, value.data))
                    .clone(),
                _ => match names.value(*value, &t.strings) {
                    Some(s) => escape_text(&s),
                    None => String::new(),
                },
            };
            match ty {
                // An id is empty (a boolean false), or names another resource.
                "id" if matches!(value.ty, 0x01 | 0x07) => {
                    let _ = writeln!(o, "    <item type=\"id\" name=\"{name}\">{text}</item>");
                }
                "id" => {
                    let _ = writeln!(o, "    <item type=\"id\" name=\"{name}\" />");
                }
                "string" | "bool" | "color" | "dimen" | "integer" | "fraction" | "drawable"
                    if fits_element(ty, value.ty) =>
                {
                    let _ = writeln!(o, "    <{ty} name=\"{name}\">{text}</{ty}>");
                }
                _ => {
                    // The value's own format, so that it compiles back to the same type.
                    let format = match value.ty {
                        0x04 => " format=\"float\"",
                        0x10 | 0x11 => " format=\"integer\"",
                        0x12 => " format=\"boolean\"",
                        0x05 => " format=\"dimension\"",
                        0x06 => " format=\"fraction\"",
                        0x1c..=0x1f => " format=\"color\"",
                        0x03 => " format=\"string\"",
                        _ => "",
                    };
                    let _ = writeln!(
                        o,
                        "    <item type=\"{ty_attr}\" name=\"{name}\"{format}>{text}</item>"
                    );
                }
            }
        }
        EntryValue::Bag { parent, items } => match ty {
            "attr" => attr_xml(&mut o, names, &name, items),
            "style" => {
                let _ = write!(o, "    <style name=\"{name}\"");
                if *parent != 0 {
                    let p = names
                        .name(*parent)
                        .unwrap_or_else(|| format!("0x{parent:08x}"));
                    let _ = write!(o, " parent=\"@{}\"", escape_attr(&p));
                }
                if items.is_empty() {
                    o.push_str(" />\n");
                } else {
                    o.push_str(">\n");
                    for (key, value) in items {
                        if o.len() > MAX_VALUES_TEXT {
                            break;
                        }
                        let key_name = names
                            .name(*key)
                            .map(|n| n.replacen("attr/", "", 1))
                            .unwrap_or_else(|| format!("0x{key:08x}"));
                        let named = matches!(value.ty, 0x10 | 0x11)
                            .then(|| {
                                names
                                    .attr_values(&key_name)
                                    .and_then(|a| a.decode(value.data))
                            })
                            .flatten();
                        let text = match named {
                            Some(n) => escape_text(&n),
                            None if value.ty == 0x03 => cache
                                .entry(value.data)
                                .or_insert_with(|| styled(t, value.data))
                                .clone(),
                            None => escape_text(
                                &names
                                    .value(*value, &t.strings)
                                    .unwrap_or_else(|| "@null".into()),
                            ),
                        };
                        let _ = writeln!(
                            o,
                            "        <item name=\"{}\">{text}</item>",
                            escape_attr(&key_name),
                        );
                    }
                    o.push_str("    </style>\n");
                }
            }
            "plurals" => {
                let _ = writeln!(o, "    <plurals name=\"{name}\">");
                for (key, value) in items {
                    if o.len() > MAX_VALUES_TEXT {
                        break;
                    }
                    let q = key
                        .checked_sub(0x0100_0004)
                        .and_then(|i| ATTR_QUANTITIES.get(i as usize))
                        .copied()
                        .unwrap_or("other");
                    let text = if value.ty == 0x03 {
                        cache
                            .entry(value.data)
                            .or_insert_with(|| styled(t, value.data))
                            .clone()
                    } else {
                        escape_text(&names.value(*value, &t.strings).unwrap_or_default())
                    };
                    let _ = writeln!(o, "        <item quantity=\"{q}\">{text}</item>");
                }
                o.push_str("    </plurals>\n");
            }
            "array" => {
                let kind = if items.iter().all(|(_, v)| v.ty == 0x03) && !items.is_empty() {
                    "string-array"
                } else if items.iter().all(|(_, v)| matches!(v.ty, 0x10 | 0x11))
                    && !items.is_empty()
                {
                    "integer-array"
                } else {
                    "array"
                };
                let _ = writeln!(o, "    <{kind} name=\"{name}\">");
                for (_, value) in items {
                    let text = if value.ty == 0x03 {
                        cache
                            .entry(value.data)
                            .or_insert_with(|| styled(t, value.data))
                            .clone()
                    } else {
                        escape_text(
                            &names
                                .value(*value, &t.strings)
                                .unwrap_or_else(|| "@null".into()),
                        )
                    };
                    let _ = writeln!(o, "        <item>{text}</item>");
                }
                let _ = writeln!(o, "    </{kind}>");
            }
            _ => {
                // Other bags (rare): keep every key and value.
                let _ = writeln!(o, "    <item type=\"{ty_attr}\" name=\"{name}\">");
                for (key, value) in items {
                    if o.len() > MAX_VALUES_TEXT {
                        break;
                    }
                    let key_name = names.name(*key).unwrap_or_else(|| format!("0x{key:08x}"));
                    let text = if value.ty == 0x03 {
                        cache
                            .entry(value.data)
                            .or_insert_with(|| styled(t, value.data))
                            .clone()
                    } else {
                        escape_text(&names.value(*value, &t.strings).unwrap_or_default())
                    };
                    let _ = writeln!(
                        o,
                        "        <item name=\"{}\">{text}</item>",
                        escape_attr(&key_name),
                    );
                }
                o.push_str("    </item>\n");
            }
        },
    }
    o
}

const FORMATS: [(u32, &str); 8] = [
    (0x01, "reference"),
    (0x02, "string"),
    (0x04, "integer"),
    (0x08, "boolean"),
    (0x10, "color"),
    (0x20, "float"),
    (0x40, "dimension"),
    (0x80, "fraction"),
];

fn attr_xml(o: &mut String, names: &Names, name: &str, items: &[(u32, Value)]) {
    let mut format = 0;
    let mut extra = String::new();
    let mut values = Vec::new();
    for (key, v) in items {
        match *key {
            ATTR_TYPE => format = v.data,
            ATTR_MIN => {
                let _ = write!(extra, " min=\"{}\"", v.data as i32);
            }
            ATTR_MAX => {
                let _ = write!(extra, " max=\"{}\"", v.data as i32);
            }
            ATTR_L10N => {}
            k => values.push((k, v.data)),
        }
    }
    let formats: Vec<&str> = FORMATS
        .iter()
        .filter(|(bit, _)| format & bit != 0 && format != 0xffff)
        .map(|(_, n)| *n)
        .collect();
    let _ = write!(o, "    <attr name=\"{name}\"");
    if !formats.is_empty() {
        let _ = write!(o, " format=\"{}\"", formats.join("|"));
    }
    o.push_str(&extra);
    let tag = if format & FORMAT_FLAGS != 0 {
        "flag"
    } else if format & FORMAT_ENUM != 0 {
        "enum"
    } else {
        ""
    };
    if values.is_empty() || tag.is_empty() {
        o.push_str(" />\n");
        return;
    }
    o.push_str(">\n");
    for (key, data) in values {
        let n = names
            .app
            .get(&key)
            .map(|(_, n)| n.to_string())
            .or_else(|| names.name(key))
            .unwrap_or_else(|| format!("0x{key:08x}"));
        let value = if tag == "flag" {
            format!("0x{data:08x}")
        } else {
            (data as i32).to_string()
        };
        let _ = writeln!(
            o,
            "        <{tag} name=\"{}\" value=\"{value}\" />",
            escape_attr(&n)
        );
    }
    o.push_str("    </attr>\n");
}

/// A string value with its style spans as tags, escaped for a resource file.
fn styled(t: &Table, idx: u32) -> String {
    let text = t
        .strings
        .get(idx)
        .map(|s| s.into_owned())
        .unwrap_or_default();
    let spans = t.strings.spans(idx);
    if spans.is_empty() {
        return android_escape(&text);
    }
    // Quoting and the leading `@`/`?` escape apply to the whole text, not to each piece.
    let quote = needs_quotes(&text);
    // Span bounds are UTF-16 indexes.
    let units: Vec<u16> = text.encode_utf16().collect();
    // (first, end) and tag, open text per span; ends are exclusive.
    // Spans in order; closing tags at one position close the latest opened first. Spans
    // outside the text, and more than a few per character, are malformed.
    let most = units.len().saturating_mul(4) + 16;
    let valid = spans
        .iter()
        // An empty span (`a<b></b>c`) ends just before it starts.
        .filter(|sp| {
            (sp.first <= sp.last && (sp.last as usize) < units.len())
                || (sp.last.wrapping_add(1) == sp.first && (sp.first as usize) <= units.len())
        })
        .take(most);
    // Crossing spans are closed and opened again at each bound, which grows with their
    // number squared: beyond this the string is written without its styles.
    let most_out = units.len().saturating_mul(16).saturating_add(64 << 10);
    let mut tags_len = 0usize;
    let mut list: Vec<(u32, u32, String, String)> = Vec::new();
    for sp in valid {
        let raw = t
            .strings
            .get(sp.name)
            .map(|s| s.into_owned())
            .unwrap_or_default();
        // `font;color=red;size=3` -> <font color="red" size="3">.
        let mut parts = raw.split(';');
        let tag = parts
            .next()
            .filter(|t| super::axml::is_xml_name(t))
            .unwrap_or("span")
            .to_string();
        let mut open = tag.clone();
        let mut keys: HashSet<&str> = HashSet::new();
        for p in parts {
            if let Some((k, v)) = p.split_once('=')
                && super::axml::is_xml_name(k)
                && keys.insert(k)
            {
                let _ = write!(open, " {k}=\"{}\"", escape_attr(v));
            }
        }
        // Each span writes its tags at least once.
        tags_len += tag.len() + open.len() + 5;
        if tags_len > most_out {
            return android_escape(&text);
        }
        list.push((sp.first, sp.last.wrapping_add(1), tag, open));
    }
    // Outer spans first: by start, then longest.
    list.sort_by_key(|s| (s.0, std::cmp::Reverse(s.1)));
    let mut bounds: Vec<u32> = list.iter().flat_map(|s| [s.0, s.1]).collect();
    bounds.sort_unstable();
    bounds.dedup();
    let mut o = String::new();
    let mut start = 0usize;
    // Open spans, innermost last: (end, index into `list`).
    let mut stack: Vec<(u32, usize)> = Vec::new();
    let mut next = 0;
    for b in bounds {
        if o.len() > most_out {
            return android_escape(&text);
        }
        let bu = (b as usize).min(units.len());
        if bu > start {
            let piece = String::from_utf16_lossy(&units[start..bu]);
            o.push_str(&escape_chars(&piece, start == 0));
            start = bu;
        }
        // Close every span ending here; spans opened inside one and still running (they
        // cross it) are closed too and opened again.
        if stack.iter().any(|&(end, _)| end <= b) {
            let mut reopen = Vec::new();
            while stack.iter().any(|&(end, _)| end <= b) {
                if o.len() > most_out {
                    return android_escape(&text);
                }
                let Some((end, i)) = stack.pop() else { break };
                let _ = write!(o, "</{}>", list[i].2);
                if end > b {
                    reopen.push((end, i));
                }
            }
            for (end, i) in reopen.into_iter().rev() {
                let _ = write!(o, "<{}>", list[i].3);
                stack.push((end, i));
            }
        }
        while next < list.len() && list[next].0 == b {
            let _ = write!(o, "<{}>", list[next].3);
            if list[next].1 == b {
                let _ = write!(o, "</{}>", list[next].2);
            } else {
                stack.push((list[next].1, next));
            }
            next += 1;
        }
    }
    while let Some((_, i)) = stack.pop() {
        let _ = write!(o, "</{}>", list[i].2);
    }
    if start < units.len() {
        let piece = String::from_utf16_lossy(&units[start..]);
        o.push_str(&escape_chars(&piece, start == 0));
    }
    if quote { format!("\"{o}\"") } else { o }
}

/// Text with spaces that `aapt` would collapse (leading, trailing or repeated).
fn needs_quotes(s: &str) -> bool {
    s.starts_with(' ') || s.ends_with(' ') || s.contains("  ")
}

/// Escaping for string resources: XML plus `aapt`'s backslash rules. Text with spaces
/// that `aapt` would collapse (leading, trailing or repeated) is quoted.
fn android_escape(s: &str) -> String {
    let o = escape_chars(s, true);
    if needs_quotes(s) {
        format!("\"{o}\"")
    } else {
        o
    }
}

/// [`android_escape`] without quoting; `at_start` if `s` starts the string.
fn escape_chars(s: &str, at_start: bool) -> String {
    let mut o = String::with_capacity(s.len());
    for (i, ch) in s.chars().enumerate() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '\\' => o.push_str("\\\\"),
            '\'' => o.push_str("\\'"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '@' | '?' if i == 0 && at_start => {
                o.push('\\');
                o.push(ch);
            }
            c if (c as u32) < 0x20 || matches!(c, '\u{fffe}' | '\u{ffff}') => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o
}
