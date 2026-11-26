//! Zero-copy dex file access.

pub mod debug;
pub mod insn;
pub mod mutf8;
pub mod opcode;
pub mod reader;
pub mod value;

use std::{borrow::Cow, sync::Arc};

use reader::{Cursor, ReadError, ReadResult, u16_at, u32_at};

use crate::{DexErrorKind, Error, Result, Section};

pub const NO_INDEX: u32 = 0xffff_ffff;

#[derive(Debug, Clone, Copy, Default)]
struct Range {
    size: u32,
    off: u32,
}

/// One parsed dex file. Owns its bytes; all accessors read lazily from them.
pub struct DexFile {
    name: String,
    /// The whole file. For a v41 container it is shared by every sub-dex, and all offsets
    /// (including those in the header) are relative to its start.
    data: Arc<[u8]>,
    /// Offset of this dex's header in `data`; 0 except for later sub-dexes of a container.
    base: usize,
    /// Bytes of the input this file took: its size, or less when it came compressed
    /// from an archive (zeros padded onto a dex cost next to nothing).
    weight: u64,
    strings: Range,
    types: Range,
    protos: Range,
    fields: Range,
    methods: Range,
    class_defs: Range,
    /// From the map list; empty when absent or out of bounds.
    call_sites: Range,
    method_handles: Range,
}

/// `method_handle_item`: kind (0..=8, see `METHOD_HANDLE_KINDS`) and field or method index.
#[derive(Debug, Clone, Copy)]
pub struct MethodHandleItem {
    pub kind: u16,
    pub target: u32,
}

/// Names of method handle kinds, indexed by `MethodHandleItem::kind`.
pub const METHOD_HANDLE_KINDS: [&str; 9] = [
    "static-put",
    "static-get",
    "instance-put",
    "instance-get",
    "invoke-static",
    "invoke-instance",
    "invoke-constructor",
    "invoke-direct",
    "invoke-interface",
];

impl MethodHandleItem {
    /// True if `target` is a field index (kinds 0..=3), else a method index.
    pub fn is_field(&self) -> bool {
        self.kind <= 3
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProtoId {
    pub shorty: u32,
    pub return_type: u32,
    pub parameters_off: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct FieldId {
    pub class: u32,
    pub type_: u32,
    pub name: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct MethodId {
    pub class: u32,
    pub proto: u32,
    pub name: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct ClassDef {
    pub class: u32,
    pub access_flags: u32,
    pub superclass: u32,
    pub interfaces_off: u32,
    pub source_file: u32,
    pub annotations_off: u32,
    pub class_data_off: u32,
    pub static_values_off: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct EncodedField {
    pub field: u32,
    pub access_flags: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct EncodedMethod {
    pub method: u32,
    pub access_flags: u32,
    pub code_off: u32,
}

#[derive(Debug, Default)]
pub struct ClassData {
    pub static_fields: Vec<EncodedField>,
    pub instance_fields: Vec<EncodedField>,
    pub direct_methods: Vec<EncodedMethod>,
    pub virtual_methods: Vec<EncodedMethod>,
}

#[derive(Debug, Clone)]
pub struct CatchHandler {
    /// Exception type index; `None` for catch-all.
    pub type_: Option<u32>,
    pub addr: u32,
}

#[derive(Debug, Clone)]
pub struct TryBlock {
    pub start: u32,
    pub count: u16,
    /// Shared by the try items naming the same list.
    pub handlers: Arc<[CatchHandler]>,
}

/// The try item whose range holds an offset, the first in order as a search of them all
/// finds: by a binary search when the ranges holding anything do not overlap (as in
/// valid code); by that search among a few that do; none among many that do.
pub struct TryIndex {
    /// Indices of the try items holding anything, by start.
    order: Vec<usize>,
    /// Whether those overlap.
    overlap: bool,
}

/// Most try items gone over one by one for an offset (their ranges overlapping).
const TRIES_SEARCHED: usize = 256;

impl TryIndex {
    pub fn new(tries: &[TryBlock]) -> TryIndex {
        let mut order: Vec<usize> = (0..tries.len())
            .filter(|&k| tries.get(k).is_some_and(|t| t.count > 0))
            .collect();
        order.sort_by_key(|&k| tries.get(k).map_or(0, |t| t.start));
        let end = |k: usize| {
            tries
                .get(k)
                .map_or(0, |t| t.start as u64 + u64::from(t.count))
        };
        let start = |k: usize| tries.get(k).map_or(0, |t| t.start as u64);
        let overlap = order
            .windows(2)
            .any(|w| matches!(w, [a, b] if end(*a) > start(*b)));
        TryIndex { order, overlap }
    }

    /// Whether ranges holding anything overlap (code ART does not load).
    pub fn overlapping(&self) -> bool {
        self.overlap
    }

    /// The index in `tries` (the items this was made from) of the one holding `off`.
    pub fn find(&self, tries: &[TryBlock], off: u32) -> Option<usize> {
        let holds = |k: usize| {
            tries
                .get(k)
                .is_some_and(|t| off >= t.start && off - t.start < u32::from(t.count))
        };
        if self.overlap {
            return (tries.len() <= TRIES_SEARCHED)
                .then(|| (0..tries.len()).find(|&k| holds(k)))
                .flatten();
        }
        let n = self
            .order
            .partition_point(|&k| tries.get(k).is_some_and(|t| t.start <= off));
        let k = *self.order.get(n.checked_sub(1)?)?;
        holds(k).then_some(k)
    }
}

pub struct CodeItem<'a> {
    pub registers: u16,
    pub ins: u16,
    pub outs: u16,
    pub debug_info_off: u32,
    pub insns: insn::Insns<'a>,
    pub tries: Vec<TryBlock>,
}

/// Annotation visibility values.
pub const VISIBILITY_BUILD: u8 = 0;
pub const VISIBILITY_RUNTIME: u8 = 1;
pub const VISIBILITY_SYSTEM: u8 = 2;

#[derive(Debug, Clone)]
pub struct Annotation {
    pub visibility: u8,
    pub type_: u32,
    pub elements: Vec<(u32, value::EncodedValue)>,
}

/// Annotations attached to a class and its members.
#[derive(Debug, Default)]
pub struct AnnotationsDirectory {
    pub class: Vec<Annotation>,
    pub fields: Vec<(u32, Vec<Annotation>)>,
    pub methods: Vec<(u32, Vec<Annotation>)>,
    /// Per method: one annotation set per parameter.
    pub parameters: Vec<(u32, Vec<Vec<Annotation>>)>,
}

impl AnnotationsDirectory {
    pub fn field(&self, idx: u32) -> &[Annotation] {
        self.fields
            .iter()
            .find(|(i, _)| *i == idx)
            .map(|(_, a)| a.as_slice())
            .unwrap_or(&[])
    }
    pub fn method(&self, idx: u32) -> &[Annotation] {
        self.methods
            .iter()
            .find(|(i, _)| *i == idx)
            .map(|(_, a)| a.as_slice())
            .unwrap_or(&[])
    }
    pub fn parameters(&self, idx: u32) -> &[Vec<Annotation>] {
        self.parameters
            .iter()
            .find(|(i, _)| *i == idx)
            .map(|(_, a)| a.as_slice())
            .unwrap_or(&[])
    }
}

const HEADER_SIZE: usize = 0x70;
/// Header size from dex version 041 on: adds `container_size` and `header_offset`.
const HEADER_SIZE_V41: u32 = 0x78;
const ENDIAN_CONSTANT: u32 = 0x1234_5678;

impl DexFile {
    /// Parses the header and validates the id section bounds.
    pub fn parse(name: String, data: Arc<[u8]>) -> Result<Self> {
        Self::parse_at(name, data, 0)
    }

    /// Every dex in `data`: the file itself, or each sub-dex of a version 041 container
    /// (headers follow each other, each `file_size` long). A broken sub-dex is returned as
    /// an error in its place; the walk stops there because the next offset is unknown.
    pub fn parse_all(name: String, data: Arc<[u8]>) -> Vec<Result<Self>> {
        let first = match Self::parse_at(name.clone(), data.clone(), 0) {
            Ok(d) => d,
            Err(e) => return vec![Err(e)],
        };
        let Some(container) = first.container_size() else {
            return vec![Ok(first)];
        };
        let limit = (container as usize).min(data.len());
        let mut next = first.header_file_size() as usize;
        let mut out = vec![Ok(first)];
        while next != 0 && next < limit {
            match Self::parse_at(format!("{name}@{next:#x}"), data.clone(), next) {
                Ok(d) => {
                    let size = d.header_file_size() as usize;
                    out.push(Ok(d));
                    if size == 0 {
                        break;
                    }
                    next += size;
                }
                Err(e) => {
                    out.push(Err(e));
                    break;
                }
            }
        }
        out
    }

    /// `container_size` if this is a version 041 container header.
    pub fn container_size(&self) -> Option<u32> {
        let header_size = u32_at(&self.data, self.base + 0x24).ok()?;
        // Version `041` or later; older headers never describe a container.
        let version = self.data.get(self.base + 4..self.base + 7)?;
        let v41 = version.iter().all(u8::is_ascii_digit) && version >= b"041".as_slice();
        (v41 && header_size >= HEADER_SIZE_V41)
            .then(|| u32_at(&self.data, self.base + 0x70).ok())
            .flatten()
    }

    fn parse_at(name: String, data: Arc<[u8]>, base: usize) -> Result<Self> {
        let err = |offset: usize, kind: DexErrorKind| Error::InvalidDex {
            dex: name.clone(),
            offset,
            kind,
        };
        let head = data.get(base..).unwrap_or(&[]);
        if head.len() < 4 && b"dex\n".starts_with(head) {
            return Err(err(data.len(), DexErrorKind::Truncated));
        }
        if head.get(0..4) != Some(&b"dex\n"[..]) {
            return Err(err(base, DexErrorKind::BadMagic));
        }
        if head.len() < HEADER_SIZE {
            return Err(err(data.len(), DexErrorKind::Truncated));
        }
        if u32_at(&data, base + 0x28).ok() != Some(ENDIAN_CONSTANT) {
            return Err(err(base + 0x28, DexErrorKind::BadEndian));
        }
        let r = |off: usize| -> Result<Range> {
            let size = u32_at(&data, base + off).map_err(|e| err(e.offset, e.kind))?;
            let o = u32_at(&data, base + off + 4).map_err(|e| err(e.offset, e.kind))?;
            Ok(Range { size, off: o })
        };
        let dex = DexFile {
            strings: r(0x38)?,
            types: r(0x40)?,
            protos: r(0x48)?,
            fields: r(0x50)?,
            methods: r(0x58)?,
            class_defs: r(0x60)?,
            call_sites: Range { size: 0, off: 0 },
            method_handles: Range { size: 0, off: 0 },
            name: name.clone(),
            weight: data.len() as u64,
            data,
            base,
        };
        let checks = [
            (dex.strings, 4usize),
            (dex.types, 4),
            (dex.protos, 12),
            (dex.fields, 8),
            (dex.methods, 8),
            (dex.class_defs, 32),
        ];
        for (range, item) in checks {
            let end = (range.off as u64).saturating_add(range.size as u64 * item as u64);
            if range.size > 0 && end > dex.data.len() as u64 {
                return Err(err(range.off as usize, DexErrorKind::Truncated));
            }
        }
        // Every reference to a type list is read and written out again (a method's
        // parameters at each use of the method): their total is bounded by the file's
        // size, as lists are shared by few references.
        let list_len = |at: usize| -> u64 {
            match u32_at(&dex.data, at).unwrap_or(0) {
                0 => 0,
                off => u32_at(&dex.data, off as usize).unwrap_or(0) as u64,
            }
        };
        let params: Vec<u64> = (0..dex.protos.size as usize)
            .map(|i| list_len(dex.protos.off as usize + i * 12 + 8))
            .collect();
        let mut total: u64 = params.iter().sum();
        for i in 0..dex.class_defs.size as usize {
            total += list_len(dex.class_defs.off as usize + i * 32 + 12);
        }
        for i in 0..dex.methods.size as usize {
            let at = dex.methods.off as usize + i * 8 + 2;
            let proto = dex
                .data
                .get(at..at + 2)
                .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            total += params.get(proto as usize).copied().unwrap_or(0);
        }
        // Real files refer to far fewer entries than they have bytes (densest dex of GitHub,
        // rapym and Direct: one per 52 bytes, under 4% of this bound).
        if total > dex.data.len() as u64 / 2 + (1 << 16) {
            return Err(err(
                dex.protos.off as usize,
                DexErrorKind::TypeListsTooLarge,
            ));
        }
        // Each reference writes out the names it holds: a type list read at every method
        // reference, with long type names, can hold far more text than the file. The
        // weight is names' lengths summed over the references. Real apps hold 1.3 per byte
        // of file; a valid dex of interfaces with many long parameter lists, about 11.
        let weight = dex.reference_weight(&params_offsets(&dex));
        if weight
            > (dex.data.len() as u64)
                .saturating_mul(64)
                .saturating_add(16 << 20)
        {
            return Err(err(
                dex.protos.off as usize,
                DexErrorKind::TypeListsTooLarge,
            ));
        }
        let mut dex = dex;
        dex.read_map();
        Ok(dex)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Names' lengths (in UTF-16 units, plus 2 per name) summed over the method, field
    /// and class references.
    fn reference_weight(&self, params_off: &[u32]) -> u64 {
        let d = &self.data;
        // Bytes up to the terminating NUL, as strings are read (the declared length is
        // not trusted). Strings may start inside one another: their starts are taken from
        // the last down, each scan stopping at the next start, so the data is read once.
        let data_start = |i: usize| -> Option<usize> {
            let mut o = u32_at(d, self.strings.off as usize + i * 4).ok()? as usize;
            // A uleb128 length: at most 5 bytes.
            let mut k = 0;
            while k < 4 && d.get(o).is_some_and(|&b| b >= 0x80) {
                o += 1;
                k += 1;
            }
            Some(o + 1)
        };
        let ids: Vec<Option<usize>> = (0..self.strings.size as usize).map(data_start).collect();
        let mut starts: Vec<usize> = ids.iter().flatten().copied().collect();
        starts.sort_unstable();
        starts.dedup();
        let mut nul_at = vec![0usize; starts.len()];
        let (mut next_start, mut next_nul) = (d.len(), d.len());
        for k in (0..starts.len()).rev() {
            let o = starts[k].min(d.len());
            let end = next_start.max(o);
            nul_at[k] = match d[o..end].iter().position(|&b| b == 0) {
                Some(p) => o + p,
                None => next_nul,
            };
            next_start = o;
            next_nul = nul_at[k];
        }
        let string_len = |i: u32| -> u64 {
            let Some(Some(o)) = ids.get(i as usize) else {
                return 0;
            };
            let k = starts.partition_point(|&x| x < *o);
            nul_at.get(k).map_or(0, |&n| n.saturating_sub(*o) as u64)
        };
        let type_len: Vec<u64> = (0..self.types.size as usize)
            .map(|t| u32_at(d, self.types.off as usize + t * 4).map_or(0, |s| string_len(s) + 2))
            .collect();
        let ty = |t: u32| type_len.get(t as usize).copied().unwrap_or(0);
        // Every type name is decoded once, referenced or not.
        let mut w: u64 = type_len.iter().sum();
        let u16_at_ = |o: usize| {
            d.get(o..o + 2)
                .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
        };
        let list = |off: u32| -> u64 {
            if off == 0 {
                return 0;
            }
            let n = u32_at(d, off as usize).unwrap_or(0) as usize;
            (0..n)
                .map(|k| ty(u16_at_(off as usize + 4 + k * 2) as u32))
                .sum()
        };
        let protos: Vec<u64> = (0..self.protos.size as usize)
            .map(|i| {
                let o = self.protos.off as usize + i * 12;
                ty(u32_at(d, o + 4).unwrap_or(u32::MAX)) + list(params_off[i])
            })
            .collect();
        for i in 0..self.methods.size as usize {
            let o = self.methods.off as usize + i * 8;
            w += ty(u16_at_(o) as u32)
                + protos.get(u16_at_(o + 2) as usize).copied().unwrap_or(0)
                + string_len(u32_at(d, o + 4).unwrap_or(u32::MAX));
        }
        for i in 0..self.fields.size as usize {
            let o = self.fields.off as usize + i * 8;
            w += ty(u16_at_(o) as u32)
                + ty(u16_at_(o + 2) as u32)
                + string_len(u32_at(d, o + 4).unwrap_or(u32::MAX));
        }
        for i in 0..self.class_defs.size as usize {
            let o = self.class_defs.off as usize + i * 32;
            w += ty(u32_at(d, o).unwrap_or(u32::MAX)) + list(u32_at(d, o + 12).unwrap_or(0));
        }
        w
    }

    /// Size of the file holding this dex (the whole container for a v41 container dex).
    pub fn byte_len(&self) -> usize {
        self.data.len()
    }

    /// Bytes of the input this file took (see [`DexFile::set_weight`]).
    pub fn weight(&self) -> u64 {
        self.weight
    }

    /// Sets the bytes of the input this file took, at most its size.
    pub fn set_weight(&mut self, weight: u64) {
        self.weight = weight.min(self.data.len() as u64);
    }

    /// Whether `other` is read from the same file (sub-dexes of one v41 container).
    pub fn same_file(&self, other: &DexFile) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
    }

    /// Reads call site and method handle sections from the map list. A missing or broken
    /// map only leaves those sections empty: they are not needed to read anything else.
    fn read_map(&mut self) {
        const CALL_SITE_ID: u16 = 0x0007;
        const METHOD_HANDLE: u16 = 0x0008;
        let Ok(map_off) = u32_at(&self.data, self.base + 0x34) else {
            return;
        };
        let Ok(count) = u32_at(&self.data, map_off as usize) else {
            return;
        };
        for k in 0..count.min(64) as usize {
            let o = map_off as usize + 4 + k * 12;
            let (Ok(ty), Ok(size), Ok(off)) = (
                u16_at(&self.data, o),
                u32_at(&self.data, o + 4),
                u32_at(&self.data, o + 8),
            ) else {
                return;
            };
            let item = match ty {
                CALL_SITE_ID => 4u64,
                METHOD_HANDLE => 8,
                _ => continue,
            };
            if (off as u64).saturating_add(size as u64 * item) > self.data.len() as u64 {
                continue;
            }
            let range = Range { size, off };
            if ty == CALL_SITE_ID {
                self.call_sites = range;
            } else {
                self.method_handles = range;
            }
        }
    }

    pub fn method_handle(&self, idx: u32) -> Result<MethodHandleItem> {
        if idx >= self.method_handles.size {
            return Err(self.index_err(Section::MethodHandles, idx));
        }
        let o = self.method_handles.off as usize + idx as usize * 8;
        let r = (|| -> ReadResult<MethodHandleItem> {
            Ok(MethodHandleItem {
                kind: u16_at(&self.data, o)?,
                target: u16_at(&self.data, o + 4)? as u32,
            })
        })();
        r.map_err(|e| self.error(e))
    }

    /// Call site: bootstrap method handle, method name, method type, then extra arguments.
    pub fn call_site(&self, idx: u32) -> Result<Vec<value::EncodedValue>> {
        if idx >= self.call_sites.size {
            return Err(self.index_err(Section::CallSiteIds, idx));
        }
        let r = (|| -> ReadResult<Vec<value::EncodedValue>> {
            let off = u32_at(&self.data, self.call_sites.off as usize + idx as usize * 4)?;
            value::read_array_body(&mut Cursor::new(&self.data, off as usize))
        })();
        r.map_err(|e| self.error(e))
    }

    /// True if the header checksum (Adler-32 over everything after it) matches.
    pub fn checksum_ok(&self) -> bool {
        let stored = u32_at(&self.data, self.base + 8).unwrap_or(0);
        // A container sub-dex covers `file_size` bytes from its header.
        let end = if self.container_size().is_some() {
            (self.base + self.header_file_size() as usize).min(self.data.len())
        } else {
            self.data.len()
        };
        adler32(self.data.get(self.base + 12..end).unwrap_or(&[])) == stored
    }

    /// `file_size` from the header.
    pub fn header_file_size(&self) -> u32 {
        u32_at(&self.data, self.base + 0x20).unwrap_or(0)
    }

    /// Offset of this dex's header in [`data`](Self::data).
    pub fn base(&self) -> usize {
        self.base
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Converts a low-level read error into an engine error for this file.
    pub fn error(&self, e: ReadError) -> Error {
        Error::InvalidDex {
            dex: self.name.clone(),
            offset: e.offset,
            kind: e.kind,
        }
    }

    fn index_err(&self, section: Section, index: u32) -> Error {
        Error::InvalidDex {
            dex: self.name.clone(),
            offset: 0,
            kind: DexErrorKind::IndexOutOfRange { section, index },
        }
    }

    pub fn string_count(&self) -> u32 {
        self.strings.size
    }
    pub fn type_count(&self) -> u32 {
        self.types.size
    }
    pub fn class_def_count(&self) -> u32 {
        self.class_defs.size
    }

    /// Raw MUTF-8 bytes of a string.
    pub fn string_bytes(&self, idx: u32) -> Result<&[u8]> {
        if idx >= self.strings.size {
            return Err(self.index_err(Section::StringIds, idx));
        }
        let r = (|| -> ReadResult<&[u8]> {
            let off = u32_at(&self.data, self.strings.off as usize + idx as usize * 4)? as usize;
            let mut c = Cursor::new(&self.data, off);
            c.uleb128()?;
            let start = c.pos;
            let len = self.data[start..]
                .iter()
                .position(|&b| b == 0)
                .ok_or(ReadError {
                    offset: start,
                    kind: DexErrorKind::Truncated,
                })?;
            Ok(&self.data[start..start + len])
        })();
        r.map_err(|e| self.error(e))
    }

    pub fn string(&self, idx: u32) -> Result<Cow<'_, str>> {
        Ok(mutf8::to_str(self.string_bytes(idx)?))
    }

    /// Type descriptor string index.
    pub fn type_string_idx(&self, idx: u32) -> Result<u32> {
        if idx >= self.types.size {
            return Err(self.index_err(Section::TypeIds, idx));
        }
        u32_at(&self.data, self.types.off as usize + idx as usize * 4).map_err(|e| self.error(e))
    }

    pub fn type_descriptor(&self, idx: u32) -> Result<Cow<'_, str>> {
        self.string(self.type_string_idx(idx)?)
    }

    /// Byte `at` of the descriptor of type `idx` (MUTF-8), read without going over the
    /// rest of it; `None` past its end. Only the bytes up to `at` are looked at: a
    /// descriptor that runs to the file's end with no NUL still gives those (where
    /// reading it whole is an error).
    pub fn type_descriptor_byte(&self, idx: u32, at: usize) -> Result<Option<u8>> {
        let s = self.type_string_idx(idx)?;
        if s >= self.strings.size {
            return Err(self.index_err(Section::StringIds, s));
        }
        let r = (|| -> ReadResult<Option<u8>> {
            let off = u32_at(&self.data, self.strings.off as usize + s as usize * 4)? as usize;
            let mut c = Cursor::new(&self.data, off);
            c.uleb128()?;
            for k in 0..=at {
                let b = *self.data.get(c.pos + k).ok_or(ReadError {
                    offset: c.pos + k,
                    kind: DexErrorKind::Truncated,
                })?;
                if b == 0 {
                    return Ok(None);
                }
                if k == at {
                    return Ok(Some(b));
                }
            }
            Ok(None)
        })();
        r.map_err(|e| self.error(e))
    }

    pub fn proto(&self, idx: u32) -> Result<ProtoId> {
        if idx >= self.protos.size {
            return Err(self.index_err(Section::ProtoIds, idx));
        }
        let o = self.protos.off as usize + idx as usize * 12;
        let r = (|| -> ReadResult<ProtoId> {
            let p = ProtoId {
                shorty: u32_at(&self.data, o)?,
                return_type: u32_at(&self.data, o + 4)?,
                parameters_off: u32_at(&self.data, o + 8)?,
            };
            // Parameters take one register or more each, of at most 65535.
            if p.parameters_off != 0 && u32_at(&self.data, p.parameters_off as usize)? > 0xffff {
                return Err(ReadError {
                    offset: p.parameters_off as usize,
                    kind: DexErrorKind::TooManyParameters,
                });
            }
            Ok(p)
        })();
        r.map_err(|e| self.error(e))
    }

    pub fn field(&self, idx: u32) -> Result<FieldId> {
        if idx >= self.fields.size {
            return Err(self.index_err(Section::FieldIds, idx));
        }
        let o = self.fields.off as usize + idx as usize * 8;
        let r = (|| -> ReadResult<FieldId> {
            Ok(FieldId {
                class: u16_at(&self.data, o)? as u32,
                type_: u16_at(&self.data, o + 2)? as u32,
                name: u32_at(&self.data, o + 4)?,
            })
        })();
        r.map_err(|e| self.error(e))
    }

    pub fn method(&self, idx: u32) -> Result<MethodId> {
        if idx >= self.methods.size {
            return Err(self.index_err(Section::MethodIds, idx));
        }
        let o = self.methods.off as usize + idx as usize * 8;
        let r = (|| -> ReadResult<MethodId> {
            Ok(MethodId {
                class: u16_at(&self.data, o)? as u32,
                proto: u16_at(&self.data, o + 2)? as u32,
                name: u32_at(&self.data, o + 4)?,
            })
        })();
        r.map_err(|e| self.error(e))
    }

    /// Type index list at `off` (interfaces, parameters). Offset 0 means empty.
    pub fn type_list(&self, off: u32) -> Result<Vec<u32>> {
        self.type_list_head(off, usize::MAX)
    }

    /// The first `most` entries of the type list at `off` (the whole list checked to be in
    /// the file, but only those read).
    pub fn type_list_head(&self, off: u32, most: usize) -> Result<Vec<u32>> {
        if off == 0 {
            return Ok(Vec::new());
        }
        let r = (|| -> ReadResult<Vec<u32>> {
            let size = u32_at(&self.data, off as usize)?;
            // The whole list must be in the file before anything is read.
            let end = (off as usize)
                .checked_add(4)
                .and_then(|o| o.checked_add(size as usize * 2));
            if end.is_none_or(|e| e > self.data.len()) {
                return Err(ReadError {
                    offset: off as usize,
                    kind: DexErrorKind::Truncated,
                });
            }
            (0..size)
                .take(most)
                .map(|i| {
                    let at = off as usize + 4 + i as usize * 2;
                    let t = u16_at(&self.data, at)? as u32;
                    // Each entry is a type id: a list read from unrelated data is refused.
                    if t >= self.types.size {
                        return Err(ReadError {
                            offset: at,
                            kind: DexErrorKind::IndexOutOfRange {
                                section: Section::TypeIds,
                                index: t,
                            },
                        });
                    }
                    Ok(t)
                })
                .collect()
        })();
        r.map_err(|e| self.error(e))
    }

    pub fn class_def(&self, idx: u32) -> Result<ClassDef> {
        if idx >= self.class_defs.size {
            return Err(self.index_err(Section::ClassDefs, idx));
        }
        let o = self.class_defs.off as usize + idx as usize * 32;
        let w = |k: usize| u32_at(&self.data, o + k * 4).map_err(|e| self.error(e));
        Ok(ClassDef {
            class: w(0)?,
            access_flags: w(1)?,
            superclass: w(2)?,
            interfaces_off: w(3)?,
            source_file: w(4)?,
            annotations_off: w(5)?,
            class_data_off: w(6)?,
            static_values_off: w(7)?,
        })
    }

    pub fn class_data(&self, off: u32) -> Result<ClassData> {
        if off == 0 {
            return Ok(ClassData::default());
        }
        let r = (|| -> ReadResult<ClassData> {
            let mut c = Cursor::new(&self.data, off as usize);
            let (sf, inf, dm, vm) = (c.uleb128()?, c.uleb128()?, c.uleb128()?, c.uleb128()?);
            let fields = |c: &mut Cursor, n: u32| -> ReadResult<Vec<EncodedField>> {
                let mut idx = 0u32;
                (0..n)
                    .map(|_| {
                        idx = idx.wrapping_add(c.uleb128()?);
                        Ok(EncodedField {
                            field: idx,
                            access_flags: c.uleb128()?,
                        })
                    })
                    .collect()
            };
            let methods = |c: &mut Cursor, n: u32| -> ReadResult<Vec<EncodedMethod>> {
                let mut idx = 0u32;
                (0..n)
                    .map(|_| {
                        idx = idx.wrapping_add(c.uleb128()?);
                        Ok(EncodedMethod {
                            method: idx,
                            access_flags: c.uleb128()?,
                            code_off: c.uleb128()?,
                        })
                    })
                    .collect()
            };
            Ok(ClassData {
                static_fields: fields(&mut c, sf)?,
                instance_fields: fields(&mut c, inf)?,
                direct_methods: methods(&mut c, dm)?,
                virtual_methods: methods(&mut c, vm)?,
            })
        })();
        r.map_err(|e| self.error(e))
    }

    fn annotation_set_raw(&self, off: u32) -> ReadResult<Vec<Annotation>> {
        if off == 0 {
            return Ok(Vec::new());
        }
        let size = u32_at(&self.data, off as usize)?;
        (0..size)
            .map(|i| {
                let item = u32_at(&self.data, off as usize + 4 + i as usize * 4)?;
                let mut c = Cursor::new(&self.data, item as usize);
                let visibility = c.u8()?;
                let (type_, elements) = value::read_annotation_body(&mut c)?;
                Ok(Annotation {
                    visibility,
                    type_,
                    elements,
                })
            })
            .collect()
    }

    pub fn annotations_directory(&self, off: u32) -> Result<AnnotationsDirectory> {
        if off == 0 {
            return Ok(AnnotationsDirectory::default());
        }
        let r = (|| -> ReadResult<AnnotationsDirectory> {
            let o = off as usize;
            let class_off = u32_at(&self.data, o)?;
            let nf = u32_at(&self.data, o + 4)? as usize;
            let nm = u32_at(&self.data, o + 8)? as usize;
            let np = u32_at(&self.data, o + 12)? as usize;
            let mut p = o + 16;
            let mut pairs = |n: usize| -> ReadResult<Vec<(u32, u32)>> {
                let v = (0..n)
                    .map(|k| {
                        Ok((
                            u32_at(&self.data, p + k * 8)?,
                            u32_at(&self.data, p + k * 8 + 4)?,
                        ))
                    })
                    .collect::<ReadResult<Vec<_>>>()?;
                p += n * 8;
                Ok(v)
            };
            let (f, m, pa) = (pairs(nf)?, pairs(nm)?, pairs(np)?);
            let mut dir = AnnotationsDirectory {
                class: self.annotation_set_raw(class_off)?,
                ..Default::default()
            };
            for (idx, off) in f {
                dir.fields.push((idx, self.annotation_set_raw(off)?));
            }
            for (idx, off) in m {
                dir.methods.push((idx, self.annotation_set_raw(off)?));
            }
            for (idx, off) in pa {
                let size = u32_at(&self.data, off as usize)?;
                let sets = (0..size)
                    .map(|k| {
                        self.annotation_set_raw(u32_at(
                            &self.data,
                            off as usize + 4 + k as usize * 4,
                        )?)
                    })
                    .collect::<ReadResult<Vec<_>>>()?;
                dir.parameters.push((idx, sets));
            }
            Ok(dir)
        })();
        r.map_err(|e| self.error(e))
    }

    /// The debug info item at `off` (from a code item).
    pub fn debug_info(&self, off: u32) -> Result<debug::DebugInfo> {
        debug::read(&self.data, off as usize).map_err(|e| self.error(e))
    }

    pub fn code_item(&self, off: u32) -> Result<CodeItem<'_>> {
        let r = (|| -> ReadResult<CodeItem<'_>> {
            let o = off as usize;
            let registers = u16_at(&self.data, o)?;
            let ins = u16_at(&self.data, o + 2)?;
            let outs = u16_at(&self.data, o + 4)?;
            let tries_size = u16_at(&self.data, o + 6)?;
            let debug_info_off = u32_at(&self.data, o + 8)?;
            let insns_size = u32_at(&self.data, o + 12)? as usize;
            let start = o + 16;
            let bytes = self
                .data
                .get(start..start + insns_size * 2)
                .ok_or(ReadError {
                    offset: start,
                    kind: DexErrorKind::Truncated,
                })?;
            let mut tries_off = start + insns_size * 2;
            if insns_size % 2 == 1 {
                tries_off += 2;
            }
            let tries = read_tries(&self.data, tries_off, tries_size, insns_size)?;
            Ok(CodeItem {
                registers,
                ins,
                outs,
                debug_info_off,
                insns: insn::Insns {
                    bytes,
                    file_offset: start,
                },
                tries,
            })
        })();
        r.map_err(|e| self.error(e))
    }
}

/// Converts a type descriptor to Java source form (`Lcom/a/B;` -> `com.a.B`, `[I` -> `int[]`).
pub fn descriptor_to_java(desc: &str) -> Cow<'_, str> {
    let dims = desc.bytes().take_while(|&b| b == b'[').count();
    let base = &desc[dims..];
    let name: Cow<str> = match base.as_bytes().first() {
        Some(b'V') if base.len() == 1 => "void".into(),
        Some(b'Z') if base.len() == 1 => "boolean".into(),
        Some(b'B') if base.len() == 1 => "byte".into(),
        Some(b'S') if base.len() == 1 => "short".into(),
        Some(b'C') if base.len() == 1 => "char".into(),
        Some(b'I') if base.len() == 1 => "int".into(),
        Some(b'J') if base.len() == 1 => "long".into(),
        Some(b'F') if base.len() == 1 => "float".into(),
        Some(b'D') if base.len() == 1 => "double".into(),
        Some(b'L') if base.ends_with(';') => base[1..base.len() - 1].replace('/', ".").into(),
        _ => base.into(),
    };
    if dims == 0 {
        name
    } else {
        let mut s = name.into_owned();
        for _ in 0..dims {
            s.push_str("[]");
        }
        s.into()
    }
}

/// Adler-32 as used by the dex header checksum.
fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    // 5552 is the largest block whose sums cannot overflow u32 before reduction.
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            b += a;
        }
        a %= MOD;
        b %= MOD;
    }
    (b << 16) | a
}

/// `parameters_off` of every prototype (0 where unreadable).
fn params_offsets(dex: &DexFile) -> Vec<u32> {
    (0..dex.protos.size as usize)
        .map(|i| u32_at(&dex.data, dex.protos.off as usize + i * 12 + 8).unwrap_or(0))
        .collect()
}

/// The `tries_size` try items at `tries_off` with their handlers (the handler lists
/// right after them). Try items may share one list (each refers to it by offset): read
/// for each, the handlers in all are bounded like type lists (half the file plus 65536),
/// or one long list shared by every try of a small file would take far more memory
/// than the file (`HandlersTooMany`).
fn read_tries(
    data: &[u8],
    tries_off: usize,
    tries_size: u16,
    insns_size: usize,
) -> ReadResult<Vec<TryBlock>> {
    // Each list is read once, for all the try items naming it; the handlers of each try
    // item count, though (each is gone over for its item): at most so many in all, far
    // more than any compiler writes for its code.
    let limit = (1usize << 16)
        .saturating_add(insns_size.saturating_mul(16))
        .min(data.len() / 2 + (1 << 16));
    let mut total = 0usize;
    let mut lists: std::collections::HashMap<usize, Arc<[CatchHandler]>> =
        std::collections::HashMap::new();
    let mut tries = Vec::with_capacity(tries_size as usize);
    let handlers_off = tries_off + tries_size as usize * 8;
    for t in 0..tries_size as usize {
        let p = tries_off + t * 8;
        let start = u32_at(data, p)?;
        let count = u16_at(data, p + 4)?;
        let handler_off = u16_at(data, p + 6)? as usize;
        let off = handlers_off + handler_off;
        let room = limit.saturating_sub(total);
        let handlers = match lists.get(&handler_off) {
            Some(l) => l.clone(),
            None => {
                let l = read_handlers(data, off, room)?;
                lists.insert(handler_off, l.clone());
                l
            }
        };
        total += handlers.len();
        if total > limit {
            return Err(ReadError {
                offset: off,
                kind: DexErrorKind::HandlersTooMany,
            });
        }
        tries.push(TryBlock {
            start,
            count,
            handlers,
        });
    }
    Ok(tries)
}

/// Most handlers in one list: far more than the catches any try is written with (a
/// list is gone over for each instruction its try holds, in places).
const MAX_LIST: usize = 1 << 10;

/// The catch handler list at `off`: an error when it holds more than `room` handlers (or
/// [`MAX_LIST`]).
fn read_handlers(data: &[u8], off: usize, room: usize) -> ReadResult<Arc<[CatchHandler]>> {
    let mut c = Cursor::new(data, off);
    let size = c.sleb128()?;
    let n = size.unsigned_abs() as usize + usize::from(size <= 0);
    if n > room.min(MAX_LIST) {
        return Err(ReadError {
            offset: off,
            kind: DexErrorKind::HandlersTooMany,
        });
    }
    let mut handlers = Vec::with_capacity(n.min(64));
    for _ in 0..size.unsigned_abs() {
        let type_ = c.uleb128()?;
        let addr = c.uleb128()?;
        handlers.push(CatchHandler {
            type_: Some(type_),
            addr,
        });
    }
    if size <= 0 {
        handlers.push(CatchHandler {
            type_: None,
            addr: c.uleb128()?,
        });
    }
    Ok(handlers.into())
}

#[cfg(test)]
mod tries_tests {
    use super::{CatchHandler, TryBlock, TryIndex, read_tries};
    use crate::DexErrorKind;

    fn tr(start: u32, count: u16) -> TryBlock {
        TryBlock {
            start,
            count,
            handlers: vec![CatchHandler {
                type_: None,
                addr: 0,
            }]
            .into(),
        }
    }

    #[test]
    fn try_index() {
        // Out of order, one holding nothing: found by a search, as one by one.
        let t = vec![tr(10, 5), tr(0, 4), tr(4, 0), tr(20, 1)];
        let ix = TryIndex::new(&t);
        let found: Vec<_> = (0..25).map(|o| ix.find(&t, o)).collect();
        let one_by_one: Vec<_> = (0..25)
            .map(|o| {
                (0..t.len()).find(|&k| o >= t[k].start && o - t[k].start < u32::from(t[k].count))
            })
            .collect();
        assert_eq!(found, one_by_one);
        assert_eq!(ix.find(&t, 3), Some(1));
        assert_eq!(ix.find(&t, 4), None);
        assert_eq!(ix.find(&t, 14), Some(0));
        // Overlapping: the first, among a few; none among many.
        let t = vec![tr(0, 10), tr(5, 10)];
        assert_eq!(TryIndex::new(&t).find(&t, 7), Some(0));
        assert_eq!(TryIndex::new(&t).find(&t, 12), Some(1));
        let t: Vec<TryBlock> = (0..300).map(|k| tr(k, 10)).collect();
        assert_eq!(TryIndex::new(&t).find(&t, 7), None);
        // Many holding nothing, within another's range: not taken as overlapping.
        let mut t: Vec<TryBlock> = (0..300).map(|k| tr(k, 0)).collect();
        t.push(tr(0, 400));
        assert_eq!(TryIndex::new(&t).find(&t, 150), Some(300));
    }

    /// `n` try items all sharing one list of `size` catch-all-free handlers.
    fn shared(n: u16, size: u8) -> Vec<u8> {
        let mut d = Vec::new();
        for t in 0..u32::from(n) {
            d.extend_from_slice(&t.to_le_bytes());
            d.extend_from_slice(&1u16.to_le_bytes());
            d.extend_from_slice(&0u16.to_le_bytes());
        }
        d.push(size);
        for _ in 0..size {
            d.extend_from_slice(&[0, 0]);
        }
        d
    }

    #[test]
    fn shared_lists() {
        // A few tries sharing a list: read once, for all.
        let t = read_tries(&shared(3, 2), 0, 3, 8).ok();
        assert_eq!(t.as_ref().map(Vec::len), Some(3));
        assert!(
            t.as_ref()
                .is_some_and(|t| t.iter().all(|t| t.handlers.len() == 2))
        );
        assert!(t.is_some_and(|t| t.windows(2).all(|w| match w {
            [a, b] => std::sync::Arc::ptr_eq(&a.handlers, &b.handlers),
            _ => false,
        })));
        // Every try of a file sharing a long list: refused for a short method, read for
        // one with code enough.
        let d = shared(u16::MAX, 60);
        assert_eq!(
            read_tries(&d, 0, u16::MAX, 8).err().map(|e| e.kind),
            Some(DexErrorKind::HandlersTooMany)
        );
        assert!(read_tries(&shared(1000, 60), 0, 1000, 8000).is_ok());
        // Each try naming a list of its own, overlapping in the bytes, far more handlers
        // than the method's code calls for: refused, not read.
        let n: u16 = 1500;
        let mut d = Vec::new();
        for t in 0..n {
            d.extend_from_slice(&u32::from(t).to_le_bytes());
            d.extend_from_slice(&1u16.to_le_bytes());
            d.extend_from_slice(&(t * 2).to_le_bytes());
        }
        d.extend(std::iter::repeat_n(0x3c, 60_000));
        assert_eq!(
            read_tries(&d, 0, n, 8).err().map(|e| e.kind),
            Some(DexErrorKind::HandlersTooMany)
        );
        // The same with the code long enough: read.
        assert!(read_tries(&d, 0, n, 8000).is_ok());
        // One list of 2000 handlers, with code enough for them: refused (too long a list).
        let mut d = vec![0, 0, 0, 0, 1, 0, 0, 0, 0xd0, 0x0f];
        d.extend(std::iter::repeat_n(0, 4000));
        assert_eq!(
            read_tries(&d, 0, 1, 100_000).err().map(|e| e.kind),
            Some(DexErrorKind::HandlersTooMany)
        );
        // One list saying it holds a million handlers: refused before it is read.
        let mut d = vec![0, 0, 0, 0, 1, 0, 0, 0];
        d.extend_from_slice(&[0xc0, 0x84, 0x3d]);
        assert_eq!(
            read_tries(&d, 0, 1, 8).err().map(|e| e.kind),
            Some(DexErrorKind::HandlersTooMany)
        );
    }
}

/// A dex of `strings` (each as written in the file: its length and bytes, the last one
/// at the file's end), `types` (string indexes), `protos` (return type and parameter
/// types) and `methods` (class, proto and name indexes).
#[cfg(test)]
pub(crate) fn test_dex(
    strings: &[&[u8]],
    types: &[u32],
    protos: &[(u32, &[u16])],
    methods: &[(u16, u16, u32)],
) -> DexFile {
    let mut d = vec![0u8; HEADER_SIZE];
    let put = |d: &mut Vec<u8>, at: usize, v: u32| {
        if let Some(b) = d.get_mut(at..at + 4) {
            b.copy_from_slice(&v.to_le_bytes());
        }
    };
    d[..8].copy_from_slice(b"dex\n035\0");
    put(&mut d, 0x24, HEADER_SIZE as u32);
    put(&mut d, 0x28, ENDIAN_CONSTANT);
    let ids = |d: &mut Vec<u8>, at: usize, n: usize, item: usize| {
        let off = d.len();
        put(d, at, n as u32);
        put(d, at + 4, if n == 0 { 0 } else { off as u32 });
        d.resize(off + n * item, 0);
        off
    };
    let s_off = ids(&mut d, 0x38, strings.len(), 4);
    let t_off = ids(&mut d, 0x40, types.len(), 4);
    let p_off = ids(&mut d, 0x48, protos.len(), 12);
    let m_off = ids(&mut d, 0x58, methods.len(), 8);
    for (i, &t) in types.iter().enumerate() {
        put(&mut d, t_off + i * 4, t);
    }
    for (i, (ret, params)) in protos.iter().enumerate() {
        put(&mut d, p_off + i * 12 + 4, *ret);
        if !params.is_empty() {
            while !d.len().is_multiple_of(4) {
                d.push(0);
            }
            let off = d.len();
            d.extend((params.len() as u32).to_le_bytes());
            for p in *params {
                d.extend(p.to_le_bytes());
            }
            put(&mut d, p_off + i * 12 + 8, off as u32);
        }
    }
    for (i, &(class, proto, name)) in methods.iter().enumerate() {
        let at = m_off + i * 8;
        d[at..at + 2].copy_from_slice(&class.to_le_bytes());
        d[at + 2..at + 4].copy_from_slice(&proto.to_le_bytes());
        put(&mut d, at + 4, name);
    }
    for (i, s) in strings.iter().enumerate() {
        let off = d.len() as u32;
        put(&mut d, s_off + i * 4, off);
        d.extend_from_slice(s);
    }
    let n = d.len() as u32;
    put(&mut d, 0x20, n);
    DexFile::parse("test".into(), d.into()).expect("test dex")
}

#[cfg(test)]
mod descriptor_tests {
    use super::test_dex;

    #[test]
    fn descriptor_bytes() {
        // `LA;`, the empty name, `[I`, and `Z` with no NUL at the file's end.
        let dex = test_dex(
            &[b"\x03LA;\0", b"\0\0", b"\x02[I\0", b"\x01Z"],
            &[0, 1, 2, 3],
            &[],
            &[],
        );
        let at = |t, k| dex.type_descriptor_byte(t, k).ok();
        assert_eq!(at(0, 0), Some(Some(b'L')));
        assert_eq!(at(0, 2), Some(Some(b';')));
        assert_eq!(at(0, 3), Some(None));
        assert_eq!(at(0, 9), Some(None));
        assert_eq!(at(1, 0), Some(None));
        assert_eq!(at(2, 1), Some(Some(b'I')));
        // Read only up to the byte asked for: the end is not looked for.
        assert_eq!(at(3, 0), Some(Some(b'Z')));
        assert_eq!(at(3, 1), None);
        assert_eq!(at(4, 0), None);
    }

    #[test]
    fn type_list_heads() {
        let dex = test_dex(&[b"\x01I\0"], &[0], &[(0, &[0, 0, 0]), (0, &[])], &[]);
        let off = dex.proto(0).expect("proto").parameters_off;
        assert_eq!(dex.type_list(off).ok(), Some(vec![0, 0, 0]));
        assert_eq!(dex.type_list_head(off, 2).ok(), Some(vec![0, 0]));
        assert_eq!(dex.type_list_head(off, 0).ok(), Some(vec![]));
        assert_eq!(dex.type_list_head(0, 5).ok(), Some(vec![]));
        // A list running past the file (its size the last string's bytes) is not read,
        // however few of its entries are asked for.
        let last = dex.data.len() as u32 - 4;
        assert!(dex.type_list_head(last, 1).is_err());
        assert!(dex.type_list_head(last, 0).is_err());
    }
}

#[cfg(test)]
mod adler_tests {
    #[test]
    fn known_value() {
        assert_eq!(super::adler32(b"Wikipedia"), 0x11E6_0398);
    }
}
