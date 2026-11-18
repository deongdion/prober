//! `res/values*/*.xml` from a resource table.

use std::{collections::BTreeMap, fmt::Write};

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

/// Types whose simple values are file paths (`res/...`), written as files, not values.
fn is_file_value(t: &Table, v: &EntryValue) -> bool {
    matches!(v, EntryValue::Simple(Value { ty: 0x03, data }) if t.strings.get(*data).is_some_and(|s| s.starts_with("res/")))
}

/// Values files of the app packages, one per (qualifiers, type), entries in id order.
pub fn files(t: &Table, names: &Names) -> Vec<ValuesFile> {
    // (qualifiers, type name) -> lines.
    let mut groups: BTreeMap<(String, String), String> = BTreeMap::new();
    for pkg in &t.packages {
        for chunk in &pkg.chunks {
            let ty = t.type_name(pkg, chunk.type_id).into_owned();
            for e in &chunk.entries {
                if is_file_value(t, &e.value) {
                    continue;
                }
                let Some((_, name)) = names.app.get(&e.id) else {
                    continue;
                };
                let line = entry_xml(t, names, &ty, name, &e.value);
                if line.is_empty() {
                    continue;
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
    groups
        .into_iter()
        .map(|((q, ty), body)| ValuesFile {
            path: format!("values{q}/{}.xml", file_name(&ty)),
            text: format!(
                "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<resources>\n{body}</resources>\n"
            ),
        })
        .collect()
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

fn entry_xml(t: &Table, names: &Names, ty: &str, name: &str, v: &EntryValue) -> String {
    let mut o = String::new();
    let name = escape_attr(name);
    match v {
        EntryValue::Simple(value) => {
            let text = match value.ty {
                0x03 => styled(t, value.data),
                _ => match names.value(*value, &t.strings) {
                    Some(s) => escape_text(&s),
                    None => String::new(),
                },
            };
            match ty {
                "id" => {
                    let _ = writeln!(o, "    <item type=\"id\" name=\"{name}\" />");
                }
                "string" | "bool" | "color" | "dimen" | "integer" | "fraction" | "drawable" => {
                    let _ = writeln!(o, "    <{ty} name=\"{name}\">{text}</{ty}>");
                }
                _ => {
                    let _ = writeln!(o, "    <item type=\"{ty}\" name=\"{name}\">{text}</item>");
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
                        let key_name = names
                            .name(*key)
                            .map(|n| n.replacen("attr/", "", 1))
                            .unwrap_or_else(|| format!("0x{key:08x}"));
                        let text = names
                            .value(*value, &t.strings)
                            .unwrap_or_else(|| "@null".into());
                        let _ = writeln!(
                            o,
                            "        <item name=\"{}\">{}</item>",
                            escape_attr(&key_name),
                            escape_text(&text)
                        );
                    }
                    o.push_str("    </style>\n");
                }
            }
            "plurals" => {
                let _ = writeln!(o, "    <plurals name=\"{name}\">");
                for (key, value) in items {
                    let q = key
                        .checked_sub(0x0100_0004)
                        .and_then(|i| ATTR_QUANTITIES.get(i as usize))
                        .copied()
                        .unwrap_or("other");
                    let text = if value.ty == 0x03 {
                        styled(t, value.data)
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
                        styled(t, value.data)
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
                let _ = writeln!(o, "    <item type=\"{ty}\" name=\"{name}\">");
                for (key, value) in items {
                    let key_name = names.name(*key).unwrap_or_else(|| format!("0x{key:08x}"));
                    let text = names.value(*value, &t.strings).unwrap_or_default();
                    let _ = writeln!(
                        o,
                        "        <item name=\"{}\">{}</item>",
                        escape_attr(&key_name),
                        escape_text(&text)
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
    // Span bounds are UTF-16 indexes.
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut opens: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut closes: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for sp in spans.iter().rev() {
        let raw = t
            .strings
            .get(sp.name)
            .map(|s| s.into_owned())
            .unwrap_or_default();
        // `font;color=red;size=3` -> <font color="red" size="3">.
        let mut parts = raw.split(';');
        let tag = parts.next().unwrap_or("span").to_string();
        let mut open = tag.clone();
        for p in parts {
            if let Some((k, v)) = p.split_once('=') {
                let _ = write!(open, " {k}=\"{}\"", escape_attr(v));
            }
        }
        opens.entry(sp.first).or_default().push(open);
        closes.entry(sp.last + 1).or_default().insert(0, tag);
    }
    let mut o = String::new();
    let mut start = 0usize;
    let bounds: std::collections::BTreeSet<u32> =
        opens.keys().chain(closes.keys()).copied().collect();
    for b in bounds {
        let b = (b as usize).min(units.len());
        if b > start {
            o.push_str(&android_escape(&String::from_utf16_lossy(&units[start..b])));
            start = b;
        }
        if let Some(c) = closes.get(&(b as u32)) {
            for tag in c {
                let _ = write!(o, "</{tag}>");
            }
        }
        if let Some(op) = opens.get(&(b as u32)) {
            for tag in op.iter().rev() {
                let _ = write!(o, "<{tag}>");
            }
        }
    }
    if start < units.len() {
        o.push_str(&android_escape(&String::from_utf16_lossy(&units[start..])));
    }
    o
}

/// Escaping for string resources: XML plus `aapt`'s backslash rules.
fn android_escape(s: &str) -> String {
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
            '@' | '?' if i == 0 => {
                o.push('\\');
                o.push(ch);
            }
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o
}
