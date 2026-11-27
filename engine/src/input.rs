//! Loading dex files from APK/zip containers or raw `.dex` files.
//!
//! In an APK, app code is the root entries `classes.dex`, `classes2.dex`, ... (the names
//! ART loads). Every such entry is loaded in numeric order even across gaps, which ART
//! would stop at; gaps are reported. Other dex data in the archive (any entry that is named
//! `*.dex` or starts with the dex magic, such as payloads in `assets/`) is loaded after it
//! and reported, because Android itself would not load it.
//!
//! Containers are opened recursively: split APK bundles (`.apks`, `.xapk`, `.apkm`) hold
//! APKs, an Android App Bundle (`.aab`) holds `<module>/dex/classes*.dex`, and any zip entry
//! may itself be a zip (a jar or apk holding more dex). A version 041 dex file holds several
//! dex files. A broken entry is reported and skipped.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

use rayon::prelude::*;

use crate::{Error, Result, dex::DexFile};

/// Problems that do not stop loading.
#[derive(Debug)]
#[non_exhaustive]
pub enum Warning {
    /// Header checksum does not match the content.
    BadChecksum { dex: String },
    /// Header `file_size` differs from the actual size.
    FileSize {
        dex: String,
        header: u32,
        actual: usize,
    },
    /// `classes<N>.dex` numbering has a gap; ART stops loading at `missing`.
    MultidexGap { missing: u32 },
    /// A dex entry could not be read or parsed and was skipped.
    SkippedEntry { error: Error },
    /// Dex data outside the entries Android loads (root `classes*.dex` of an APK or
    /// `<module>/dex/classes*.dex` of a bundle); it is decompiled after them.
    ExtraDex { dex: String },
    /// The work the dex's calls may do looking up the methods they call ran out (see
    /// [`TextBudget::lookups`]): calls written after it as of methods not known (no
    /// casts picking among overloads, no exceptions they declare, no `@Override`),
    /// members renamed somewhere written by their names in the dex, each with a note (it
    /// may be another member's name), casts and array stores through `Object` and
    /// generic returns cast (Java takes those whatever the types); which ones depending
    /// on the order classes were written in.
    LookupsOut { dex: String },
}

#[derive(Default)]
pub struct Loaded {
    pub dexes: Vec<DexFile>,
    /// Java class files (from jars, aars or `.class` inputs): (entry name, bytes).
    pub classes: Vec<(String, Vec<u8>)>,
    /// Bytes of the input the class files took (less than their size when compressed).
    pub class_weight: u64,
    pub warnings: Vec<Warning>,
}

/// Bytes of the input `len` bytes took, read at `cost` input bytes per byte.
fn weigh(len: usize, cost: f64) -> u64 {
    (len as f64 * cost).ceil() as u64
}

/// Where entries' data may end in an archive of `len` bytes: every local header, the
/// central directory and the end, sorted.
pub(crate) fn data_bounds<R: Read + std::io::Seek + Clone>(
    archive: &zip::ZipArchive<R>,
    len: u64,
) -> Vec<u64> {
    let mut bounds: Vec<u64> = (0..archive.len())
        .filter_map(|i| {
            archive
                .clone()
                .by_index_raw(i)
                .ok()
                .map(|e| e.header_start())
        })
        .collect();
    bounds.push(archive.central_directory_start());
    bounds.push(len);
    bounds.sort_unstable();
    bounds.dedup();
    bounds
}

/// Compressed size of an opened entry as the archive holds it: what its header says, but
/// no more than the bytes up to the next header (a header may claim more than it has, and
/// inflating stops at the end of the stream).
pub(crate) fn held_size<R: Read>(entry: &zip::read::ZipFile<'_, R>, bounds: &[u64]) -> u64 {
    let claimed = entry.compressed_size();
    let Some(start) = entry.data_start() else {
        return claimed;
    };
    let end = bounds
        .get(bounds.partition_point(|&b| b <= start))
        .copied()
        .unwrap_or(start);
    claimed.min(end.saturating_sub(start))
}

/// Input bytes per byte of an entry, in an archive read at `cost`: its compressed size
/// as held over its size, never more than the archive's own.
fn entry_cost<R: Read>(entry: &zip::read::ZipFile<'_, R>, cost: f64, bounds: &[u64]) -> f64 {
    let size = entry.size();
    if size == 0 {
        return cost;
    }
    cost * (held_size(entry, bounds) as f64 / size as f64).min(1.0)
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Largest archive entry read into memory.
const MAX_ENTRY: u64 = 1 << 30;
/// Entries larger than this must not expand more than [`MAX_RATIO`] times (zip bombs).
const RATIO_FROM: u64 = 64 << 20;
const MAX_RATIO: u64 = 200;
/// Memory reserved up front for an entry; the header's size is not trusted beyond this.
const MAX_RESERVE: u64 = 64 << 20;

/// What the entries of one input may expand to in total: [`BUDGET_BASE`] bytes plus
/// [`BUDGET_RATIO`] times the input's size.
const BUDGET_BASE: u64 = 64 << 20;
const BUDGET_RATIO: u64 = 64;

/// Bytes of names looked up per byte of text a unit of code may write.
const LOOKUPS_PER_TEXT: u64 = 4;

/// Source text a unit of code (one dex, or all class files) may write: what written
/// classes take, and apart from it what attempts that fail take. Each unit has its own,
/// none shared: a unit that writes far beyond its size uses up only its own, and its
/// classes fail, not those of the others.
#[derive(Debug)]
pub(crate) struct TextBudget {
    written: Budget,
    wasted: Budget,
    /// Work its calls may do looking up the methods they call (see [`Self::lookups`]).
    lookups: Lookups,
}

impl TextBudget {
    /// `base` plus 64 times the `code` bytes, for each (real dex files write at most
    /// 8.2 times their size); `lookups` (else by the text) for [`Self::lookups`].
    pub(crate) fn new(base: u64, code: u64, lookups: Option<u64>) -> TextBudget {
        let total = base.saturating_add(code.saturating_mul(64));
        TextBudget {
            written: Budget::new(total),
            wasted: Budget::new(total),
            lookups: Lookups {
                budget: Budget::new(match lookups {
                    // 0: no limit.
                    Some(0) => u64::MAX,
                    Some(n) => n,
                    None => total.saturating_mul(LOOKUPS_PER_TEXT),
                }),
                refused: std::sync::atomic::AtomicBool::new(false),
            },
        }
    }

    /// Bytes of names its method bodies may go over looking up the members they name
    /// (methods' keys and descriptors, overloads, the supertypes declaring them or
    /// renaming them, the supertypes a cast or a store checks): [`LOOKUPS_PER_TEXT`]
    /// times the text, or as given (0: no limit). Real code goes over about a key a call,
    /// under the text it writes.
    pub(crate) fn lookups(&self) -> &Lookups {
        &self.lookups
    }

    /// Text a class may still write.
    pub(crate) fn left(&self) -> usize {
        usize::try_from(self.written.left()).unwrap_or(usize::MAX)
    }

    /// Spends text written; `false` if it went beyond the budget.
    pub(crate) fn spend(&self, n: u64) -> bool {
        self.written.spend(n)
    }

    /// Spends text of a failed attempt; `true` if another attempt may still be made.
    pub(crate) fn waste(&self, n: u64) -> bool {
        self.wasted.spend(n) && self.wasted.left() > 0
    }
}

/// Bytes the entries read from one input may still take. Entries that overlap in the
/// archive, or many entries each under the per-entry limits, are refused beyond it.
#[derive(Debug)]
pub struct Budget(std::sync::atomic::AtomicU64);

/// Work looking up members (see [`TextBudget::lookups`]): a [`Budget`], and whether it
/// refused some.
#[derive(Debug)]
pub struct Lookups {
    budget: Budget,
    refused: std::sync::atomic::AtomicBool,
}

impl Lookups {
    pub(crate) fn left(&self) -> u64 {
        self.budget.left()
    }

    /// Spends `n` bytes of work done: all that is left if fewer, refused then (`false`).
    pub(crate) fn spend(&self, n: u64) -> bool {
        let ok = self.budget.spend(n);
        if !ok {
            self.refused
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        ok
    }

    /// Refuses work beyond all that is left (as [`Self::spend`] of more than that).
    pub(crate) fn refuse(&self) {
        self.budget.spend(self.left());
        self.refused
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether it refused some work.
    pub(crate) fn refused(&self) -> bool {
        self.refused.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl Budget {
    /// A budget of `total` bytes.
    pub(crate) fn new(total: u64) -> Budget {
        Budget(std::sync::atomic::AtomicU64::new(total))
    }

    pub(crate) fn for_input(len: u64) -> Budget {
        Budget(std::sync::atomic::AtomicU64::new(
            BUDGET_BASE.saturating_add(len.saturating_mul(BUDGET_RATIO)),
        ))
    }

    pub(crate) fn left(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Takes `n` bytes; `false` (taking nothing) if fewer are left.
    pub(crate) fn take(&self, n: u64) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        self.0
            .fetch_update(Relaxed, Relaxed, |left| left.checked_sub(n))
            .is_ok()
    }

    /// Spends `n` bytes of work already done: all that is left if fewer; `false` then.
    pub(crate) fn spend(&self, n: u64) -> bool {
        use std::sync::atomic::Ordering::Relaxed;
        let before = self
            .0
            .fetch_update(Relaxed, Relaxed, |left| Some(left.saturating_sub(n)))
            .unwrap_or(0);
        before >= n
    }

    /// Gives back `n` bytes taken for memory that was freed.
    pub(crate) fn give(&self, n: u64) {
        self.0.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Reads a whole archive entry after `prefix` (bytes already read from it). Entries over
/// [`MAX_ENTRY`], or compressed entries that expand more than [`MAX_RATIO`] times beyond
/// [`RATIO_FROM`] bytes, are refused; reading stops at the limit whatever the header says.
pub(crate) fn read_entry<R: Read>(
    entry: &mut zip::read::ZipFile<'_, R>,
    path: &Path,
    prefix: &[u8],
    budget: &Budget,
) -> Result<Vec<u8>> {
    let compressed = entry.compressed_size();
    // The entry's own limit; past what the input may still expand to, it is left out
    // for that reason instead.
    let limit = if entry.compression() == zip::CompressionMethod::Stored {
        MAX_ENTRY
    } else {
        MAX_ENTRY.min(RATIO_FROM.max(compressed.saturating_mul(MAX_RATIO)))
    };
    let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
    let too_large = |size: u64| Error::EntryTooLarge {
        path: path.to_path_buf(),
        entry: name.clone(),
        size,
        compressed,
    };
    let spent = || Error::InputExpanded {
        path: path.to_path_buf(),
        entry: name.clone(),
    };
    if entry.size() > limit {
        return Err(too_large(entry.size()));
    }
    if entry.size() > budget.left() {
        return Err(spent());
    }
    // Memory is taken from the budget as it is used, so entries read at once cannot
    // together go beyond it.
    let cap = entry.size().min(MAX_RESERVE).max(prefix.len() as u64);
    if !budget.take(cap) {
        return Err(spent());
    }
    let mut charged = cap;
    let mut buf = Vec::with_capacity(cap as usize);
    buf.extend_from_slice(prefix);
    let mut reader = (&mut *entry).take(limit + 1 - prefix.len() as u64);
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => {
                budget.give(charged);
                return Err(io(path)(e));
            }
        };
        let need = (buf.len() + n) as u64;
        if need > limit {
            budget.give(charged);
            return Err(too_large(need));
        }
        if need > charged && !budget.take(need - charged) {
            budget.give(charged);
            return Err(spent());
        }
        charged = charged.max(need);
        buf.extend_from_slice(&chunk[..n]);
    }
    // Keep what the entry holds charged; give back the unused reservation.
    budget.give(charged - buf.len() as u64);
    Ok(buf)
}

/// Package name in a bundle's `manifest.json` (XAPK: `"package_name": "..."`).
pub(crate) fn bundle_package(json: &[u8]) -> Option<String> {
    const KEY: &str = "\"package_name\"";
    let text = std::str::from_utf8(json).ok()?;
    let rest = &text[text.find(KEY)? + KEY.len()..];
    let rest = rest
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let name = &rest[..rest.find('"')?];
    (!name.is_empty()).then(|| name.to_string())
}

/// Sort key of an APK in a bundle: the base APK first (`base.apk`, `base-master*.apk`, or
/// `<package>.apk` of an XAPK), then APKs not named as splits, then splits (`split_*`,
/// `config.*`); by name within each group.
pub(crate) fn bundle_rank<'n>(name: &'n str, package: Option<&str>) -> (u8, &'n str) {
    let file = name.rsplit('/').next().unwrap_or(name);
    let rank = if file == "base.apk" || file.starts_with("base-master") {
        0
    } else if package.is_some_and(|p| file.strip_suffix(".apk") == Some(p)) {
        1
    } else if file.starts_with("split_") || file.starts_with("config.") {
        3
    } else {
        2
    };
    (rank, name)
}

/// Load order for root `classes.dex` (1), `classes2.dex` (2), ...; `None` for other entries.
pub fn dex_order(name: &str) -> Option<u32> {
    let stem = name.strip_prefix("classes")?.strip_suffix(".dex")?;
    if stem.is_empty() {
        return Some(1);
    }
    // Exactly `%d` with n >= 2: no sign, no leading zero.
    if !stem.bytes().all(|b| b.is_ascii_digit()) || stem.starts_with('0') {
        return None;
    }
    stem.parse().ok().filter(|&n| n >= 2)
}

fn header_warnings(dex: &DexFile, out: &mut Vec<Warning>) {
    if !dex.checksum_ok() {
        out.push(Warning::BadChecksum {
            dex: dex.name().to_string(),
        });
    }
    // Sub-dexes of a container are checked by their checksum only.
    if dex.base() != 0 {
        return;
    }
    // A container's size covers all its sub-dexes.
    let header = dex
        .container_size()
        .unwrap_or_else(|| dex.header_file_size());
    if header as usize != dex.data().len() {
        out.push(Warning::FileSize {
            dex: dex.name().to_string(),
            header,
            actual: dex.data().len(),
        });
    }
}

/// Nesting limit for archives inside archives.
const MAX_DEPTH: u32 = 4;

/// Extensions that never hold dex or zip data; their entries are not opened to sniff.
const SKIP_EXT: &[&str] = &[
    "png",
    "jpg",
    "jpeg",
    "webp",
    "gif",
    "xml",
    "arsc",
    "so",
    "ogg",
    "mp3",
    "mp4",
    "wav",
    "ttf",
    "otf",
    "json",
    "txt",
    "properties",
    "html",
    "css",
    "js",
    "kotlin_builtins",
    "kotlin_module",
    "version",
    "mf",
    "sf",
    "rsa",
    "dsa",
    "ec",
    "proto",
    "pb",
    "bin_pb",
    "class",
    "tflite",
    "md",
    "license",
    "pro",
    "svg",
    "9.png",
    "flac",
    "bmp",
    "ico",
];

fn skip_by_name(name: &str) -> bool {
    if name.ends_with('/') || name.starts_with("META-INF/") || name.starts_with("res/") {
        return true;
    }
    let file = name.rsplit('/').next().unwrap_or(name);
    match file.rsplit_once('.') {
        Some((_, ext)) => SKIP_EXT.iter().any(|e| ext.eq_ignore_ascii_case(e)),
        None => false,
    }
}

/// Where a dex sits in an archive, in loading order.
#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Debug)]
enum Slot {
    /// Root `classes<N>.dex`.
    Root(u32),
    /// Bundle module `<module>/dex/classes<N>.dex`: `base` first, then modules by name.
    Module(bool, String, u32),
    /// Any other entry, by name.
    Other,
}

fn slot(name: &str) -> Slot {
    if let Some(n) = dex_order(name) {
        return Slot::Root(n);
    }
    let mut parts = name.split('/');
    if let (Some(module), Some("dex"), Some(file), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
        && let Some(n) = dex_order(file)
    {
        return Slot::Module(module != "base", module.to_string(), n);
    }
    Slot::Other
}

struct Scan<'p> {
    path: &'p Path,
    budget: std::sync::Arc<Budget>,
    dexes: Vec<DexFile>,
    classes: Vec<(String, Vec<u8>)>,
    class_weight: u64,
    warnings: Vec<Warning>,
}

impl Scan<'_> {
    /// Adds parsed dex files read at `cost` input bytes per byte.
    fn add(&mut self, results: Vec<Result<DexFile>>, extra: bool, cost: f64) {
        for r in results {
            match r {
                Ok(mut dex) => {
                    dex.set_weight(weigh(dex.byte_len(), cost));
                    header_warnings(&dex, &mut self.warnings);
                    if extra {
                        self.warnings.push(Warning::ExtraDex {
                            dex: dex.name().to_string(),
                        });
                    }
                    self.dexes.push(dex);
                }
                Err(error) => self.warnings.push(Warning::SkippedEntry { error }),
            }
        }
    }

    /// Loads every dex in the zip `bytes`, whose entries are shown as `prefix` + name;
    /// each of its bytes took `cost` bytes of the input.
    fn zip(&mut self, bytes: &[u8], prefix: &str, depth: u32, cost: f64) -> Result<()> {
        let path = self.path;
        let zip_err = |source| Error::Zip {
            path: path.to_path_buf(),
            source,
        };
        let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(zip_err)?;
        let bounds = data_bounds(&archive, bytes.len() as u64);
        let names: Vec<(usize, String)> = (0..archive.len())
            .filter_map(|i| Some((i, archive.name_for_index(i)?.ok()?.to_string())))
            .collect();

        // Standard dex entries, by name; the rest is sniffed by content.
        let mut standard: Vec<(Slot, usize, String)> = Vec::new();
        let mut sniff: Vec<(usize, &str)> = Vec::new();
        let mut class_entries: Vec<(usize, &str)> = Vec::new();
        for (i, name) in &names {
            if name.ends_with(".class") && !name.starts_with("META-INF/") {
                class_entries.push((*i, name));
                continue;
            }
            match slot(name) {
                Slot::Other => {
                    if !skip_by_name(name) {
                        sniff.push((*i, name));
                    }
                }
                s => standard.push((s, *i, name.clone())),
            }
        }
        standard.sort();
        standard.dedup_by(|a, b| a.0 == b.0);
        let roots: Vec<u32> = standard
            .iter()
            .filter_map(|e| match e.0 {
                Slot::Root(n) => Some(n),
                _ => None,
            })
            .collect();
        if let Some(k) = roots
            .iter()
            .enumerate()
            .position(|(k, &n)| n != k as u32 + 1)
        {
            self.warnings.push(Warning::MultidexGap {
                missing: k as u32 + 1,
            });
        }

        let budget = self.budget.clone();
        // An entry's bytes, with the input bytes each of them took.
        let read_weighed = |index: usize| -> Result<(Vec<u8>, f64)> {
            let mut archive = archive.clone();
            let mut entry = archive.by_index(index).map_err(zip_err)?;
            let c = entry_cost(&entry, cost, &bounds);
            Ok((read_entry(&mut entry, path, &[], &budget)?, c))
        };
        let read = |index: usize| read_weighed(index).map(|(b, _)| b);
        let results: Vec<(Vec<Result<DexFile>>, f64)> = standard
            .par_iter()
            .map(|(_, index, name)| match read_weighed(*index) {
                Ok((buf, c)) => (DexFile::parse_all(format!("{prefix}{name}"), buf.into()), c),
                Err(e) => (vec![Err(e)], cost),
            })
            .collect();
        for (r, c) in results {
            self.add(r, false, c);
        }
        let classes: Vec<Result<(String, Vec<u8>, f64)>> = class_entries
            .par_iter()
            .map(|&(index, name)| {
                let (buf, c) = read_weighed(index)?;
                Ok((format!("{prefix}{name}"), buf, c))
            })
            .collect();
        for c in classes {
            match c {
                Ok((name, buf, c)) => {
                    self.class_weight += weigh(buf.len(), c);
                    self.classes.push((name, buf));
                }
                Err(error) => self.warnings.push(Warning::SkippedEntry { error }),
            }
        }

        // Other entries: dex by magic or `.dex` name, zips (nested APKs, jars) recursively.
        type Sniffed<'n> = (usize, &'n str, f64, Option<Result<Vec<u8>>>);
        let sniffed: Vec<Sniffed> = sniff
            .par_iter()
            .map(|&(index, name)| {
                let mut archive = archive.clone();
                let Ok(mut entry) = archive.by_index(index) else {
                    return (index, name, cost, None);
                };
                let c = entry_cost(&entry, cost, &bounds);
                let mut magic = [0u8; 4];
                let n = entry.read(&mut magic).unwrap_or(0);
                let dex = n == 4 && &magic == b"dex\n" || name.ends_with(".dex");
                let zip = n == 4 && &magic == b"PK\x03\x04" && depth < MAX_DEPTH;
                if !(dex || zip) {
                    return (index, name, c, None);
                }
                (
                    index,
                    name,
                    c,
                    Some(read_entry(&mut entry, path, &magic[..n], &budget)),
                )
            })
            .collect();
        let mut extra: Vec<(&str, Vec<u8>, f64)> = Vec::new();
        let mut nested: Vec<(&str, Vec<u8>, f64)> = Vec::new();
        for (_, name, c, buf) in sniffed {
            let buf = match buf {
                Some(Ok(buf)) => buf,
                Some(Err(error)) => {
                    self.warnings.push(Warning::SkippedEntry { error });
                    continue;
                }
                None => continue,
            };
            if buf.starts_with(b"PK\x03\x04") {
                nested.push((name, buf, c));
            } else {
                extra.push((name, buf, c));
            }
        }
        // Nested APKs of a bundle (a zip without its own app code) are app code; the base
        // APK goes first. Anything else nested is extra code, like a dex in assets.
        let bundle = roots.is_empty() && !names.iter().any(|(_, n)| n == "AndroidManifest.xml");
        let package = names
            .iter()
            .find(|(_, n)| n == "manifest.json")
            .and_then(|&(i, _)| read(i).ok())
            .and_then(|j| bundle_package(&j));
        nested.sort_by(|a, b| {
            bundle_rank(a.0, package.as_deref()).cmp(&bundle_rank(b.0, package.as_deref()))
        });
        for (name, buf, c) in nested {
            let inner = format!("{prefix}{name}!");
            let before = self.dexes.len();
            if let Err(error) = self.zip(&buf, &inner, depth + 1, c) {
                self.warnings.push(Warning::SkippedEntry { error });
            }
            if !(bundle && name.ends_with(".apk")) {
                for d in &self.dexes[before..] {
                    if !self
                        .warnings
                        .iter()
                        .any(|w| matches!(w, Warning::ExtraDex { dex } if dex == d.name()))
                    {
                        self.warnings.push(Warning::ExtraDex {
                            dex: d.name().to_string(),
                        });
                    }
                }
            }
        }
        for (name, buf, c) in extra {
            let r = DexFile::parse_all(format!("{prefix}{name}"), buf.into());
            self.add(r, true, c);
        }
        Ok(())
    }
}

/// Loads every dex in `path`, in Android class-loading order.
pub fn load(path: &Path) -> Result<Loaded> {
    load_all(std::slice::from_ref(&path.to_path_buf()))
}

/// Loads every dex in `paths`, in order: a class defined in several inputs is taken from
/// the first one.
pub fn load_all(paths: &[PathBuf]) -> Result<Loaded> {
    let mut all = Loaded {
        dexes: Vec::new(),
        classes: Vec::new(),
        class_weight: 0,
        warnings: Vec::new(),
    };
    for path in paths {
        let loaded = load_one(path)?;
        all.dexes.extend(loaded.dexes);
        all.classes.extend(loaded.classes);
        all.class_weight += loaded.class_weight;
        all.warnings.extend(loaded.warnings);
    }
    Ok(all)
}

fn load_one(path: &Path) -> Result<Loaded> {
    let file = fs::File::open(path).map_err(io(path))?;
    // SAFETY: the input file is treated as read-only and not modified while mapped.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(io(path))?;
    let file_name = || {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut scan = Scan {
        path,
        budget: std::sync::Arc::new(Budget::for_input(map.len() as u64)),
        dexes: Vec::new(),
        classes: Vec::new(),
        class_weight: 0,
        warnings: Vec::new(),
    };
    let single = |mut scan: Scan| -> Result<Loaded> {
        let mut results = DexFile::parse_all(file_name(), Arc::from(&map[..]));
        match results.pop() {
            Some(only) if results.is_empty() => {
                let dex = only?;
                header_warnings(&dex, &mut scan.warnings);
                scan.dexes.push(dex);
            }
            last => {
                results.extend(last);
                scan.add(results, false, 1.0);
            }
        }
        Ok(Loaded {
            dexes: scan.dexes,
            classes: scan.classes,
            class_weight: scan.class_weight,
            warnings: scan.warnings,
        })
    };
    if map.starts_with(b"dex\n") {
        return single(scan);
    }
    if map.starts_with(&[0xca, 0xfe, 0xba, 0xbe]) {
        scan.classes.push((file_name(), map.to_vec()));
        scan.class_weight = map.len() as u64;
        return Ok(Loaded {
            dexes: scan.dexes,
            classes: scan.classes,
            class_weight: scan.class_weight,
            warnings: scan.warnings,
        });
    }
    if let Err(error) = scan.zip(&map, "", 0, 1.0) {
        // Not a zip: report it as a dex unless it looks like a broken zip.
        if !map.starts_with(b"PK") {
            return single(scan);
        }
        return Err(error);
    }
    if scan.dexes.is_empty() && scan.classes.is_empty() {
        // Surface the first entry error, if any, instead of a bare "no dex".
        return Err(
            match scan.warnings.into_iter().find_map(|w| match w {
                Warning::SkippedEntry { error } => Some(error),
                _ => None,
            }) {
                Some(e) => e,
                None => Error::NoDex {
                    path: path.to_path_buf(),
                },
            },
        );
    }
    Ok(Loaded {
        dexes: scan.dexes,
        classes: scan.classes,
        class_weight: scan.class_weight,
        warnings: scan.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::{Slot, TextBudget, dex_order, slot};

    #[test]
    fn lookups_refused() {
        // All of it spent, nothing more asked: not refused.
        let t = TextBudget::new(0, 0, Some(10));
        let l = t.lookups();
        assert!(l.spend(10));
        assert_eq!(l.left(), 0);
        assert!(l.spend(0));
        assert!(!l.refused());
        assert!(!l.spend(1));
        assert!(l.refused());
        // Refused outright: all of it gone.
        let t = TextBudget::new(0, 0, Some(5));
        t.lookups().refuse();
        assert!(t.lookups().refused());
        assert_eq!(t.lookups().left(), 0);
        // More than is left: what is left spent, refused.
        let t = TextBudget::new(0, 0, Some(5));
        assert!(!t.lookups().spend(6));
        assert_eq!(t.lookups().left(), 0);
        // 0: no limit; none given: four times the text.
        assert_eq!(TextBudget::new(0, 0, Some(0)).lookups().left(), u64::MAX);
        // Refused with no limit: refused all the same.
        let t = TextBudget::new(0, 0, Some(0));
        t.lookups().refuse();
        assert!(t.lookups().refused());
        assert_eq!(TextBudget::new(1, 1, None).lookups().left(), 65 * 4);
    }

    #[test]
    fn dex_entry_names() {
        assert_eq!(dex_order("classes.dex"), Some(1));
        assert_eq!(dex_order("classes2.dex"), Some(2));
        assert_eq!(dex_order("classes10.dex"), Some(10));
        assert_eq!(dex_order("classes1.dex"), None);
        assert_eq!(dex_order("classes02.dex"), None);
        assert_eq!(dex_order("classes+2.dex"), None);
        assert_eq!(dex_order("Classes2.dex"), None);
        assert_eq!(dex_order("lib/classes.dex"), None);
    }

    #[test]
    fn bundle_slots() {
        assert!(slot("classes2.dex") == Slot::Root(2));
        assert!(slot("base/dex/classes.dex") == Slot::Module(false, "base".into(), 1));
        assert!(slot("feature/dex/classes3.dex") == Slot::Module(true, "feature".into(), 3));
        // Modules do not collide, and each keeps its own numbering.
        let mut v = vec![
            slot("featB/dex/classes.dex"),
            slot("featA/dex/classes2.dex"),
            slot("featA/dex/classes.dex"),
            slot("base/dex/classes.dex"),
        ];
        v.sort();
        v.dedup();
        assert_eq!(
            v,
            [
                Slot::Module(false, "base".into(), 1),
                Slot::Module(true, "featA".into(), 1),
                Slot::Module(true, "featA".into(), 2),
                Slot::Module(true, "featB".into(), 1),
            ]
        );
    }

    #[test]
    fn bundle_base_first() {
        use super::{bundle_package, bundle_rank};
        let pkg = bundle_package(br#"{"xapk_version": 2, "package_name" : "tv.app", "x": 1}"#);
        assert_eq!(pkg.as_deref(), Some("tv.app"));
        let mut v = vec![
            "split_feature.apk",
            "config.arm64_v8a.apk",
            "tv.app.apk",
            "zz.apk",
        ];
        v.sort_by_key(|n| bundle_rank(n, pkg.as_deref()));
        assert_eq!(
            v,
            [
                "tv.app.apk",
                "zz.apk",
                "config.arm64_v8a.apk",
                "split_feature.apk"
            ]
        );
        assert!(slot("assets/x.dex") == Slot::Other);
        assert!(slot("a/b/dex/classes.dex") == Slot::Other);
    }
}
