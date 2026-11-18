//! `resources.arsc`: resource ids, names and values per configuration.

use std::{borrow::Cow, collections::HashMap};

use super::pool::{Chunk, Pool, STRING_POOL, u16_at, u32_at};

const TABLE: u16 = 0x0002;
const PACKAGE: u16 = 0x0200;
const TYPE: u16 = 0x0201;
const TYPE_SPEC: u16 = 0x0202;
const LIBRARY: u16 = 0x0203;

/// `ResTable_entry` flags.
const FLAG_COMPLEX: u16 = 0x0001;
const FLAG_COMPACT: u16 = 0x0008;
/// `ResTable_type` flags.
const TYPE_SPARSE: u8 = 0x01;
const TYPE_OFFSET16: u8 = 0x02;
const NO_ENTRY: u32 = 0xffff_ffff;

/// `Res_value`: data type and data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Value {
    pub ty: u8,
    pub data: u32,
}

#[derive(Debug, Clone)]
pub enum EntryValue {
    Simple(Value),
    /// Style, attr, array, plurals...: parent and (name id, value) items.
    Bag {
        parent: u32,
        items: Vec<(u32, Value)>,
    },
}

/// One value of resource `id` in one configuration.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: u32,
    pub value: EntryValue,
}

/// All entries of one type in one configuration.
pub struct TypeChunk {
    pub type_id: u8,
    /// Qualifier suffix such as `-en-rUS`, `""` for the default.
    pub qualifiers: String,
    pub entries: Vec<Entry>,
}

pub struct Package<'a> {
    pub id: u32,
    pub name: String,
    pub types: Pool<'a>,
    pub keys: Pool<'a>,
    pub chunks: Vec<TypeChunk>,
    /// Key string index per resource id.
    pub key_of: HashMap<u32, u32>,
}

pub struct Table<'a> {
    pub strings: Pool<'a>,
    pub packages: Vec<Package<'a>>,
}

impl<'a> Table<'a> {
    /// Parses a resource table; `None` if the outer header is not a table. Broken inner
    /// chunks end the walk of their parent and keep what was read before them.
    pub fn parse(d: &'a [u8]) -> Option<Table<'a>> {
        let top = Chunk::at(d, 0)?;
        if top.ty != TABLE {
            return None;
        }
        let mut t = Table {
            strings: Pool::default(),
            packages: Vec::new(),
        };
        let mut o = top.header;
        while let Some(c) = Chunk::at(d, o) {
            match c.ty {
                STRING_POOL => {
                    if let Some(p) = Pool::parse(d, o) {
                        t.strings = p;
                    }
                }
                PACKAGE => {
                    if let Some(p) = parse_package(d, o, c) {
                        t.packages.push(p);
                    }
                }
                _ => {}
            }
            o += c.size;
            if o >= top.size {
                break;
            }
        }
        Some(t)
    }

    /// Type name of `type_id` in package `pkg`.
    pub fn type_name(&self, pkg: &Package<'a>, type_id: u8) -> Cow<'a, str> {
        pkg.types
            .get((type_id as u32).wrapping_sub(1))
            .unwrap_or(Cow::Owned(format!("type{type_id:02x}")))
    }
}

fn parse_package<'a>(d: &'a [u8], o: usize, c: Chunk) -> Option<Package<'a>> {
    let id = u32_at(d, o + 8)?;
    // Package name: 128 UTF-16 units, zero-terminated.
    let units: Vec<u16> = (0..128)
        .map_while(|k| u16_at(d, o + 12 + k * 2).filter(|&u| u != 0))
        .collect();
    let name = String::from_utf16_lossy(&units);
    let type_strings = u32_at(d, o + 268)? as usize;
    let key_strings = u32_at(d, o + 276)? as usize;
    let mut p = Package {
        id,
        name,
        types: Pool::parse(d, o + type_strings).unwrap_or_default(),
        keys: Pool::parse(d, o + key_strings).unwrap_or_default(),
        chunks: Vec::new(),
        key_of: HashMap::new(),
    };
    let end = o + c.size;
    let mut at = o + c.header;
    while at < end {
        let Some(k) = Chunk::at(d, at) else { break };
        match k.ty {
            TYPE => {
                if let Some(t) = parse_type(d, at, k, id, &mut p.key_of) {
                    p.chunks.push(t);
                }
            }
            TYPE_SPEC | LIBRARY | STRING_POOL => {}
            _ => {}
        }
        at += k.size;
    }
    Some(p)
}

fn parse_type(
    d: &[u8],
    o: usize,
    c: Chunk,
    pkg: u32,
    key_of: &mut HashMap<u32, u32>,
) -> Option<TypeChunk> {
    let type_id = *d.get(o + 8)?;
    let flags = *d.get(o + 9)?;
    let count = u32_at(d, o + 12)? as usize;
    let entries_start = u32_at(d, o + 16)? as usize;
    let qualifiers = super::config::qualifiers(d, o + 20);
    let chunk = &d[o..o + c.size];
    let index = c.header;
    // (entry index, offset from entries_start) pairs.
    let mut slots: Vec<(u32, usize)> = Vec::new();
    if flags & TYPE_SPARSE != 0 {
        for k in 0..count {
            let (Some(idx), Some(off)) = (
                u16_at(chunk, index + k * 4),
                u16_at(chunk, index + k * 4 + 2),
            ) else {
                break;
            };
            slots.push((idx as u32, off as usize * 4));
        }
    } else if flags & TYPE_OFFSET16 != 0 {
        for k in 0..count {
            let Some(off) = u16_at(chunk, index + k * 2) else {
                break;
            };
            if off != 0xffff {
                slots.push((k as u32, off as usize * 4));
            }
        }
    } else {
        for k in 0..count {
            let Some(off) = u32_at(chunk, index + k * 4) else {
                break;
            };
            if off != NO_ENTRY {
                slots.push((k as u32, off as usize));
            }
        }
    }
    let mut entries = Vec::with_capacity(slots.len());
    // Entry indexes are 16 bits of the id.
    for (idx, off) in slots.into_iter().filter(|&(idx, _)| idx <= 0xffff) {
        let at = entries_start.saturating_add(off);
        let id = (pkg << 24) | ((type_id as u32) << 16) | idx;
        if let Some((key, value)) = parse_entry(chunk, at) {
            key_of.entry(id).or_insert(key);
            entries.push(Entry { id, value });
        }
    }
    Some(TypeChunk {
        type_id,
        qualifiers,
        entries,
    })
}

fn parse_entry(c: &[u8], at: usize) -> Option<(u32, EntryValue)> {
    let size = u16_at(c, at)?;
    let flags = u16_at(c, at + 2)?;
    if flags & FLAG_COMPACT != 0 {
        // Compact entry: key in the size field, data type in the high flag byte.
        let value = Value {
            ty: (flags >> 8) as u8,
            data: u32_at(c, at + 4)?,
        };
        return Some((size as u32, EntryValue::Simple(value)));
    }
    let key = u32_at(c, at + 4)?;
    let body = at + size as usize;
    if flags & FLAG_COMPLEX == 0 {
        let value = Value {
            ty: *c.get(body + 3)?,
            data: u32_at(c, body + 4)?,
        };
        return Some((key, EntryValue::Simple(value)));
    }
    let parent = u32_at(c, at + 8)?;
    let count = u32_at(c, at + 12)? as usize;
    let mut items = Vec::with_capacity(count.min(4096));
    let mut p = body;
    for _ in 0..count {
        let (Some(name), Some(ty), Some(data)) =
            (u32_at(c, p), c.get(p + 7).copied(), u32_at(c, p + 8))
        else {
            break;
        };
        items.push((name, Value { ty, data }));
        p += 12;
    }
    Some((key, EntryValue::Bag { parent, items }))
}
