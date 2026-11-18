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
}

#[derive(Default)]
pub struct Loaded {
    pub dexes: Vec<DexFile>,
    /// Java class files (from jars, aars or `.class` inputs): (entry name, bytes).
    pub classes: Vec<(String, Vec<u8>)>,
    pub warnings: Vec<Warning>,
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_path_buf(),
        source,
    }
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
#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
enum Slot {
    /// Root `classes<N>.dex`.
    Root(u32),
    /// Bundle module `<module>/dex/classes<N>.dex`; `base` first.
    Module(bool, u32),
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
        return Slot::Module(module != "base", n);
    }
    Slot::Other
}

/// Sort key of a nested APK in a bundle: the base APK first, then by name.
fn nested_rank(name: &str) -> (bool, &str) {
    let file = name.rsplit('/').next().unwrap_or(name);
    let base = file == "base.apk" || file.starts_with("base-master") || file == "base-master.apk";
    (!base, name)
}

struct Scan<'p> {
    path: &'p Path,
    dexes: Vec<DexFile>,
    classes: Vec<(String, Vec<u8>)>,
    warnings: Vec<Warning>,
}

impl Scan<'_> {
    fn add(&mut self, results: Vec<Result<DexFile>>, extra: bool) {
        for r in results {
            match r {
                Ok(dex) => {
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

    /// Loads every dex in the zip `bytes`, whose entries are shown as `prefix` + name.
    fn zip(&mut self, bytes: &[u8], prefix: &str, depth: u32) -> Result<()> {
        let path = self.path;
        let zip_err = |source| Error::Zip {
            path: path.to_path_buf(),
            source,
        };
        let archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(zip_err)?;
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
        standard.dedup_by_key(|e| e.0);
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

        let read = |index: usize| -> Result<Vec<u8>> {
            let mut archive = archive.clone();
            let mut entry = archive.by_index(index).map_err(zip_err)?;
            let mut buf = Vec::with_capacity(entry.size().min(1 << 30) as usize);
            entry.read_to_end(&mut buf).map_err(io(path))?;
            Ok(buf)
        };
        let results: Vec<Vec<Result<DexFile>>> = standard
            .par_iter()
            .map(|(_, index, name)| match read(*index) {
                Ok(buf) => DexFile::parse_all(format!("{prefix}{name}"), buf.into_boxed_slice()),
                Err(e) => vec![Err(e)],
            })
            .collect();
        for r in results {
            self.add(r, false);
        }
        let classes: Vec<Result<(String, Vec<u8>)>> = class_entries
            .par_iter()
            .map(|&(index, name)| Ok((format!("{prefix}{name}"), read(index)?)))
            .collect();
        for c in classes {
            match c {
                Ok(c) => self.classes.push(c),
                Err(error) => self.warnings.push(Warning::SkippedEntry { error }),
            }
        }

        // Other entries: dex by magic or `.dex` name, zips (nested APKs, jars) recursively.
        let sniffed: Vec<(usize, &str, Option<Vec<u8>>)> = sniff
            .par_iter()
            .map(|&(index, name)| {
                let mut archive = archive.clone();
                let Ok(mut entry) = archive.by_index(index) else {
                    return (index, name, None);
                };
                let mut magic = [0u8; 4];
                let n = entry.read(&mut magic).unwrap_or(0);
                let dex = n == 4 && &magic == b"dex\n" || name.ends_with(".dex");
                let zip = n == 4 && &magic == b"PK\x03\x04" && depth < MAX_DEPTH;
                if !(dex || zip) {
                    return (index, name, None);
                }
                let mut buf = Vec::with_capacity(entry.size().min(1 << 30) as usize);
                buf.extend_from_slice(&magic[..n]);
                if entry.read_to_end(&mut buf).is_err() {
                    return (index, name, None);
                }
                (index, name, Some(buf))
            })
            .collect();
        let mut extra: Vec<(&str, Vec<u8>)> = Vec::new();
        let mut nested: Vec<(&str, Vec<u8>)> = Vec::new();
        for (_, name, buf) in sniffed {
            let Some(buf) = buf else { continue };
            if buf.starts_with(b"PK\x03\x04") {
                nested.push((name, buf));
            } else {
                extra.push((name, buf));
            }
        }
        // Nested APKs of a bundle (a zip without its own app code) are app code; the base
        // APK goes first. Anything else nested is extra code, like a dex in assets.
        let bundle = roots.is_empty() && !names.iter().any(|(_, n)| n == "AndroidManifest.xml");
        nested.sort_by(|a, b| nested_rank(a.0).cmp(&nested_rank(b.0)));
        for (name, buf) in nested {
            let inner = format!("{prefix}{name}!");
            let before = self.dexes.len();
            if let Err(error) = self.zip(&buf, &inner, depth + 1) {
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
        for (name, buf) in extra {
            let r = DexFile::parse_all(format!("{prefix}{name}"), buf.into_boxed_slice());
            self.add(r, true);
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
        warnings: Vec::new(),
    };
    for path in paths {
        let loaded = load_one(path)?;
        all.dexes.extend(loaded.dexes);
        all.classes.extend(loaded.classes);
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
        dexes: Vec::new(),
        classes: Vec::new(),
        warnings: Vec::new(),
    };
    let single = |mut scan: Scan| -> Result<Loaded> {
        let mut results = DexFile::parse_all(file_name(), map.to_vec().into_boxed_slice());
        if results.len() == 1 {
            let dex = results.pop().expect("one result")?;
            header_warnings(&dex, &mut scan.warnings);
            scan.dexes.push(dex);
        } else {
            scan.add(results, false);
        }
        Ok(Loaded {
            dexes: scan.dexes,
            classes: scan.classes,
            warnings: scan.warnings,
        })
    };
    if map.starts_with(b"dex\n") {
        return single(scan);
    }
    if map.starts_with(&[0xca, 0xfe, 0xba, 0xbe]) {
        scan.classes.push((file_name(), map.to_vec()));
        return Ok(Loaded {
            dexes: scan.dexes,
            classes: scan.classes,
            warnings: scan.warnings,
        });
    }
    if let Err(error) = scan.zip(&map, "", 0) {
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
        warnings: scan.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::{Slot, dex_order, slot};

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
        assert!(slot("base/dex/classes.dex") == Slot::Module(false, 1));
        assert!(slot("feature/dex/classes3.dex") == Slot::Module(true, 3));
        assert!(slot("assets/x.dex") == Slot::Other);
        assert!(slot("a/b/dex/classes.dex") == Slot::Other);
    }
}
