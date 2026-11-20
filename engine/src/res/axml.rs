//! Binary XML (`AndroidManifest.xml`, `res/**/*.xml` in an APK) to text XML.

use std::{
    collections::{HashMap, HashSet},
    fmt::Write,
};

use super::{
    names::Names,
    pool::{Chunk, Pool, STRING_POOL, u16_at, u32_at},
    table::Value,
};

const XML: u16 = 0x0003;
const RESOURCE_MAP: u16 = 0x0180;
const START_NAMESPACE: u16 = 0x0100;
const END_NAMESPACE: u16 = 0x0101;
const START_ELEMENT: u16 = 0x0102;
const END_ELEMENT: u16 = 0x0103;
const CDATA: u16 = 0x0104;
const NONE: u32 = 0xffff_ffff;

const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";
const AUTO_NS: &str = "http://schemas.android.com/apk/res-auto";
/// Element nesting written; deeper elements end the document (as malformed input).
const MAX_DEPTH: usize = 256;
/// Decoded text size; a larger document is not decoded (the input is written as is).
const MAX_TEXT: usize = 64 << 20;

/// True if `d` starts like a binary XML document.
pub fn is_binary_xml(d: &[u8]) -> bool {
    u16_at(d, 0) == Some(XML) && u16_at(d, 2) == Some(8)
}

/// Decodes a binary XML document; `None` if it is not one. Malformed nodes end the
/// document early; open elements are closed so the text stays well-formed.
pub fn decode(d: &[u8], names: &Names) -> Option<String> {
    decode_within(d, names, &mut |_| true)
}

/// [`decode`], asking `grow` for every 4 KiB of text as it is written (and the rest at
/// the end); `None` once it refuses.
pub fn decode_within(
    d: &[u8],
    names: &Names,
    grow: &mut dyn FnMut(usize) -> bool,
) -> Option<String> {
    let mut granted = 0usize;
    let mut within = |len: usize, grow: &mut dyn FnMut(usize) -> bool| -> bool {
        if len <= granted + (4 << 10) {
            return true;
        }
        let ok = grow(len - granted);
        granted = len;
        ok
    };
    let top = Chunk::at(d, 0)?;
    if top.ty != XML {
        return None;
    }
    let mut strings = Pool::default();
    let mut res_ids: Vec<u32> = Vec::new();
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    // Namespace declarations waiting for the next element: (prefix, uri).
    let mut pending_ns: Vec<(String, String)> = Vec::new();
    // uri -> prefix, and the uri of every prefix declared so far.
    let mut prefixes: HashMap<String, String> = HashMap::new();
    let mut declared: HashMap<String, String> = HashMap::new();
    // Where the root element's namespace declarations go, and prefixes used without one.
    let mut root_at: Option<usize> = None;
    let mut used: Vec<String> = Vec::new();
    // Namespaces declared after the root element started: declared on the root at the end.
    let mut late_ns: Vec<(String, String)> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    // Whether the innermost open element has children (decides `/>`).
    let mut open_tag = false;
    let mut had_text = false;
    let mut o = top.header;
    let s = |pool: &Pool, i: u32| -> String {
        if i == NONE {
            String::new()
        } else {
            pool.get(i).map(|s| s.into_owned()).unwrap_or_default()
        }
    };
    while o < top.size {
        let Some(c) = Chunk::at(d, o) else { break };
        if out.len() > MAX_TEXT || !within(out.len(), grow) {
            return None;
        }
        let ext = o + c.header;
        let end = o + c.size;
        match c.ty {
            STRING_POOL => {
                if let Some(p) = Pool::parse(d, o) {
                    strings = p;
                }
            }
            RESOURCE_MAP => {
                res_ids = (0..(c.size - c.header) / 4)
                    .filter_map(|k| u32_at(d, ext + k * 4))
                    .collect();
            }
            START_NAMESPACE => {
                let prefix = s(&strings, u32_at(d, ext)?);
                let uri = s(&strings, u32_at(d, ext + 4)?);
                // A URI keeps the prefix it got first; every declaration is written on the
                // root element, so a redeclaration on a later sibling needs nothing.
                if prefixes.contains_key(&uri) {
                    o += c.size;
                    continue;
                }
                // `xml`, `xmlns` are reserved; `android` is kept for the Android namespace.
                let reserved = prefix.eq_ignore_ascii_case("xml")
                    || prefix.eq_ignore_ascii_case("xmlns")
                    || prefix == "android";
                let mut prefix = if uri == ANDROID_NS {
                    "android".to_string()
                } else if prefix.is_empty()
                    || !is_xml_name(&prefix)
                    || prefix.contains(':')
                    || reserved
                {
                    format!("ns{}", prefixes.len())
                } else {
                    prefix
                };
                // One prefix for two URIs would declare it twice.
                let base = prefix.clone();
                let mut n = 1;
                while declared.get(&prefix).is_some_and(|u| *u != uri) {
                    prefix = format!("{base}{n}");
                    n += 1;
                }
                declared.insert(prefix.clone(), uri.clone());
                prefixes.insert(uri.clone(), prefix.clone());
                if root_at.is_none() {
                    pending_ns.push((prefix, uri));
                } else {
                    late_ns.push((prefix, uri));
                }
            }
            END_NAMESPACE => {}
            START_ELEMENT => {
                if stack.len() >= MAX_DEPTH {
                    break;
                }
                if open_tag {
                    out.push_str(">\n");
                }
                let ns = u32_at(d, ext)?;
                let name = element_name(
                    &s(&strings, ns),
                    &s(&strings, u32_at(d, ext + 4)?),
                    &prefixes,
                );
                let attr_start = u16_at(d, ext + 8)? as usize;
                let attr_size = (u16_at(d, ext + 10)? as usize).max(20);
                let attr_count = u16_at(d, ext + 12)? as usize;
                // Right after text, indentation would become part of it.
                if !had_text {
                    indent(&mut out, stack.len());
                }
                out.push('<');
                out.push_str(&name);
                if root_at.is_none() {
                    root_at = Some(out.len());
                }
                if let Some((p, _)) = name.split_once(':') {
                    used.push(p.to_string());
                }
                for (prefix, uri) in pending_ns.drain(..) {
                    out.push('\n');
                    indent(&mut out, stack.len() + 1);
                    let _ = write!(out, "xmlns:{prefix}=\"{}\"", escape_attr(&uri));
                }
                let mut seen: HashSet<String> = HashSet::new();
                let mut next_suffix: HashMap<String, usize> = HashMap::new();
                for k in 0..attr_count {
                    if out.len() > MAX_TEXT || !within(out.len(), grow) {
                        return None;
                    }
                    // Attributes are inside this chunk.
                    let a = ext + attr_start + k * attr_size;
                    if a + 20 > end {
                        break;
                    }
                    let (Some(ans), Some(aname), Some(raw), Some(ty), Some(data)) = (
                        u32_at(d, a),
                        u32_at(d, a + 4),
                        u32_at(d, a + 8),
                        d.get(a + 15).copied(),
                        u32_at(d, a + 16),
                    ) else {
                        break;
                    };
                    let mut qname = attr_name(
                        &s(&strings, ans),
                        &s(&strings, aname),
                        res_ids.get(aname as usize).copied(),
                        names,
                        &prefixes,
                    );
                    // Duplicate names (obfuscators add them) would make the XML invalid.
                    if seen.contains(&qname) {
                        let base = qname.clone();
                        let n = next_suffix.entry(base.clone()).or_insert(1);
                        while seen.contains(&qname) {
                            qname = format!("{base}_{n}");
                            *n += 1;
                        }
                    }
                    seen.insert(qname.clone());
                    if let Some((p, _)) = qname.split_once(':') {
                        used.push(p.to_string());
                    }
                    let value = if raw != NONE {
                        let text = s(&strings, raw);
                        // A literal string starting like a reference keeps a backslash.
                        if ty == 0x03 && text.starts_with(['@', '?']) {
                            format!("\\{text}")
                        } else {
                            text
                        }
                    } else {
                        let v = Value { ty, data };
                        let named = matches!(ty, 0x10 | 0x11)
                            .then(|| names.attr_values(&qname).and_then(|a| a.decode(data)))
                            .flatten();
                        named
                            .or_else(|| names.value(v, &strings))
                            .unwrap_or_default()
                    };
                    out.push('\n');
                    indent(&mut out, stack.len() + 1);
                    let _ = write!(out, "{qname}=\"{}\"", escape_attr(&value));
                }
                stack.push(name);
                open_tag = true;
                had_text = false;
            }
            END_ELEMENT => {
                let Some(name) = stack.pop() else { break };
                if open_tag {
                    out.push_str("/>\n");
                } else {
                    if !had_text {
                        indent(&mut out, stack.len());
                    }
                    let _ = writeln!(out, "</{name}>");
                }
                open_tag = false;
                had_text = false;
            }
            CDATA => {
                let text = s(&strings, u32_at(d, ext)?);
                if open_tag {
                    out.push('>');
                    open_tag = false;
                } else if out.ends_with('\n') {
                    // Text right after a child element: the line break added after the child
                    // would become part of it.
                    out.pop();
                }
                out.push_str(&escape_text(&text));
                had_text = true;
            }
            _ => {}
        }
        o += c.size;
    }
    if open_tag {
        out.push_str("/>\n");
        stack.pop();
    }
    while let Some(name) = stack.pop() {
        indent(&mut out, stack.len());
        let _ = writeln!(out, "</{name}>");
    }
    // Prefixes used without a declaration (a stripped namespace chunk): declare them on
    // the root so the XML is well-formed.
    if let Some(at) = root_at {
        let mut extra = String::new();
        for (p, uri) in &late_ns {
            let _ = write!(extra, "\n    xmlns:{p}=\"{}\"", escape_attr(uri));
        }
        let mut done: HashSet<&str> = HashSet::new();
        for p in &used {
            if p == "xmlns" || declared.contains_key(p) || !done.insert(p) {
                continue;
            }
            let uri = match p.as_str() {
                "android" => ANDROID_NS.to_string(),
                "app" => AUTO_NS.to_string(),
                other => format!("urn:undeclared:{other}"),
            };
            let _ = write!(extra, "\n    xmlns:{p}=\"{}\"", escape_attr(&uri));
        }
        out.insert_str(at, &extra);
    }
    (out.len() <= granted || grow(out.len() - granted)).then_some(out)
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("    ");
    }
}

fn element_name(ns: &str, name: &str, prefixes: &HashMap<String, String>) -> String {
    let name = if is_xml_name(name) {
        name.to_string()
    } else {
        // Obfuscated or empty element names.
        format!("element_{}", name.len())
    };
    match prefixes.get(ns) {
        Some(p) if !ns.is_empty() => format!("{p}:{name}"),
        _ => name,
    }
}

/// `prefix:name`: the name from the resource map wins over the string (obfuscators blank
/// or rename attribute strings; Android itself only uses the id).
fn attr_name(
    ns: &str,
    name: &str,
    res_id: Option<u32>,
    names: &Names,
    prefixes: &HashMap<String, String>,
) -> String {
    if let Some(id) = res_id.filter(|&id| id != 0)
        && let Some(full) = names.name(id)
        && let Some(attr) = full.strip_prefix("android:attr/")
    {
        return format!("android:{attr}");
    } else if let Some(id) = res_id.filter(|&id| id != 0)
        && let Some((t, n)) = names.app.get(&id)
        && &**t == "attr"
    {
        let p = prefixes.get(ns).map(String::as_str).unwrap_or("app");
        return format!("{p}:{n}");
    }
    let name = if is_xml_name(name) {
        name.to_string()
    } else {
        format!(
            "attr_{}",
            res_id.map(|i| format!("{i:08x}")).unwrap_or_default()
        )
    };
    match prefixes.get(ns) {
        Some(p) if !ns.is_empty() => format!("{p}:{name}"),
        _ if ns == ANDROID_NS => format!("android:{name}"),
        _ => name,
    }
}

pub(crate) fn is_xml_name(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(f) if f.is_alphabetic() || f == '_')
        && c.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

/// XML attribute value escaping; control characters as character references.
pub fn escape_attr(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            '\t' => o.push_str("&#9;"),
            '\r' => o.push_str("&#13;"),
            c if (c as u32) < 0x20 || matches!(c, '\u{fffe}' | '\u{ffff}') => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o
}

/// XML text escaping.
pub fn escape_text(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            c if ((c as u32) < 0x20 && !matches!(c, '\n' | '\t' | '\r'))
                || matches!(c, '\u{fffe}' | '\u{ffff}') =>
            {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o
}
