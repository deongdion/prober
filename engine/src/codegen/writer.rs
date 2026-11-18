//! Shared formatting helpers.

use std::fmt::Write;

/// Dex access flags.
pub mod flags {
    pub const PUBLIC: u32 = 0x1;
    pub const PRIVATE: u32 = 0x2;
    pub const PROTECTED: u32 = 0x4;
    pub const STATIC: u32 = 0x8;
    pub const FINAL: u32 = 0x10;
    pub const SYNCHRONIZED: u32 = 0x20;
    pub const VOLATILE: u32 = 0x40;
    pub const BRIDGE: u32 = 0x40;
    pub const TRANSIENT: u32 = 0x80;
    pub const VARARGS: u32 = 0x80;
    pub const NATIVE: u32 = 0x100;
    pub const INTERFACE: u32 = 0x200;
    pub const ABSTRACT: u32 = 0x400;
    pub const STRICT: u32 = 0x800;
    pub const SYNTHETIC: u32 = 0x1000;
    pub const ANNOTATION: u32 = 0x2000;
    pub const ENUM: u32 = 0x4000;
    pub const CONSTRUCTOR: u32 = 0x10000;
    pub const DECLARED_SYNCHRONIZED: u32 = 0x20000;
}

/// Writes a Java string literal (with quotes) from UTF-16 code units.
pub fn escape_java_string(out: &mut String, units: &[u16]) {
    out.push('"');
    let mut i = 0;
    while i < units.len() {
        let u = units[i];
        match u {
            0x22 => out.push_str("\\\""),
            0x5c => out.push_str("\\\\"),
            0x0a => out.push_str("\\n"),
            0x0d => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0c => out.push_str("\\f"),
            0x20..=0x7e => out.push(u as u8 as char),
            0xd800..=0xdbff if i + 1 < units.len() && (0xdc00..=0xdfff).contains(&units[i + 1]) => {
                let c = 0x10000 + (((u as u32) - 0xd800) << 10) + (units[i + 1] as u32 - 0xdc00);
                match char::from_u32(c).filter(|&c| is_visible(c)) {
                    Some(c) => out.push(c),
                    None => {
                        let _ = write!(out, "\\u{:04x}\\u{:04x}", u, units[i + 1]);
                    }
                }
                i += 1;
            }
            _ => match char::from_u32(u as u32) {
                Some(c) if !(0xd800..=0xdfff).contains(&u) && is_visible(c) => out.push(c),
                _ => {
                    let _ = write!(out, "\\u{:04x}", u);
                }
            },
        }
        i += 1;
    }
    out.push('"');
}

/// False for characters that would be invisible or confusing in a literal: controls,
/// separators and spaces other than U+0020, format characters, private use, noncharacters
/// and the unassigned specials block (jadx #1195). Unassigned code points elsewhere are not
/// detected (that needs the Unicode tables).
pub fn is_visible(c: char) -> bool {
    let u = c as u32;
    if c.is_control() || (c.is_whitespace() && c != ' ') {
        return false;
    }
    !matches!(u,
        0x00a0 | 0x00ad | 0x034f | 0x061c | 0x115f | 0x1160 | 0x1680 | 0x17b4 | 0x17b5 | 0x180e | 0x3164 | 0xffa0
        | 0x0600..=0x0605 | 0x06dd | 0x070f | 0x0890..=0x0891 | 0x08e2
        | 0x180b..=0x180f | 0x2000..=0x200f | 0x2028..=0x202f | 0x205f..=0x206f
        | 0xd7c7..=0xd7ca | 0xd7fc..=0xd7ff
        | 0xe000..=0xf8ff | 0xfdd0..=0xfdef | 0xfe00..=0xfe0f | 0xfeff | 0xfff0..=0xfffb | 0xfffe | 0xffff
        | 0x110bd | 0x110cd | 0x13430..=0x1343f | 0x1bca0..=0x1bca3 | 0x1d173..=0x1d17a
        | 0xe0000..=0xe0fff | 0xf0000..)
        && (u & 0xfffe) != 0xfffe
}
