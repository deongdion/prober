//! Android resources: `AndroidManifest.xml`, binary XML under `res/`, `resources.arsc`
//! values, and every other non-code file of an APK (assets, native libraries, ...).
//!
//! Output paths are relative to the resources root. Files that the resource table names
//! (`res/xy.xml` in a shrunk APK) are placed at `res/<type><qualifiers>/<name>.<ext>`.

pub mod axml;
pub mod config;
pub mod names;
pub mod pool;
pub mod table;
pub mod values;

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use crate::{Error, Result};
pub use names::Names;

/// The bytes of an APK: the input file, or an APK read out of a bundle.
enum Bytes {
    Map(memmap2::Mmap),
    Owned(Vec<u8>),
}

impl Bytes {
    fn get(&self) -> &[u8] {
        match self {
            Bytes::Map(m) => m,
            Bytes::Owned(v) => v,
        }
    }
}

/// What a resource output file is made from.
enum Source {
    /// A zip entry: decoded if it is binary XML, else copied.
    Entry(usize),
    /// A generated `values*/*.xml` file (index into `values`).
    Values(usize),
}

/// Problems with resources that do not stop decompilation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResWarning {
    /// The table could not be parsed; files keep their archive paths and references
    /// show as ids.
    BadTable,
    /// An app bundle (`.aab`) stores resources as protocol buffers, which are copied as is.
    ProtoResources,
    /// The resource table expands to more values text than any real app has; values
    /// files are written up to that size.
    ValuesTruncated,
}

pub struct Resources {
    bytes: Bytes,
    /// The input file (for messages).
    input: std::path::PathBuf,
    /// Name of the APK inside a bundle, if any (for messages).
    pub apk: Option<String>,
    pub names: std::sync::Arc<Names>,
    values: Vec<values::ValuesFile>,
    files: Vec<(String, Source)>,
    pub warnings: Vec<ResWarning>,
    /// What entries of the input may still expand to.
    budget: crate::input::Budget,
    /// Where entries' data may end in the archive (see `input::data_bounds`).
    bounds: Vec<u64>,
}

fn zip_err(path: &Path) -> impl Fn(zip::result::ZipError) -> Error + '_ {
    move |source| Error::Zip {
        path: path.to_path_buf(),
        source,
    }
}

/// Paths and file kinds that are code, not resources.
fn is_code(name: &str) -> bool {
    name.ends_with(".dex") || name == "resources.arsc"
}

/// A relative path with only normal components (no root, `.`, `..` or empty parts) and
/// file-system-safe segments.
fn safe_path(name: &str, sanitize: &dyn Fn(&str) -> String) -> Option<String> {
    let parts: Vec<String> = name
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .map(sanitize)
        .collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Output paths in use, case-folded: files, and the directories that hold them.
#[derive(Default)]
struct Claimed {
    files: HashSet<String>,
    dirs: HashSet<String>,
    suffixes: crate::rename::Suffixes,
}

impl Claimed {
    /// A path like `p` that is neither a claimed file or directory, nor below a claimed
    /// file (`a/b` after a file `A`): the colliding segment gets a `_n` suffix.
    fn claim(&mut self, p: String) -> String {
        let mut parts: Vec<String> = p.split('/').map(str::to_string).collect();
        let last = parts.len() - 1;
        'retry: loop {
            // Directories: none may be a file.
            for i in 0..last {
                let dir = crate::rename::fold(&parts[..=i].join("/"));
                if self.files.contains(&dir) {
                    parts[i] = self.free(&parts[..i], &parts[i], false);
                    continue 'retry;
                }
            }
            let full = crate::rename::fold(&parts.join("/"));
            if self.files.contains(&full) || self.dirs.contains(&full) {
                parts[last] = self.free(&parts[..last], &parts[last], true);
                continue 'retry;
            }
            break;
        }
        for i in 0..last {
            self.dirs
                .insert(crate::rename::fold(&parts[..=i].join("/")));
        }
        let out = parts.join("/");
        self.files.insert(crate::rename::fold(&out));
        out
    }

    /// `name` with the first `_n` suffix (before the extension for a file) that is free
    /// in directory `parent`.
    fn free(&mut self, parent: &[String], name: &str, file: bool) -> String {
        let prefix = if parent.is_empty() {
            String::new()
        } else {
            format!("{}/", parent.join("/"))
        };
        let (stem, ext) = match name.split_once('.') {
            Some((s, e)) if file && !s.is_empty() => (s, format!(".{e}")),
            _ => (name, String::new()),
        };
        let Claimed {
            files,
            dirs,
            suffixes,
        } = self;
        // Files (`a_1.b`) and directories (`a.b_1`) of one name try different names.
        let key = crate::rename::fold(&format!("{}\0{prefix}{stem}{ext}", u8::from(file)));
        let n = suffixes.first_free(&key, |n| {
            let k = crate::rename::fold(&format!("{prefix}{stem}_{n}{ext}"));
            files.contains(&k) || dirs.contains(&k)
        });
        format!("{stem}_{n}{ext}")
    }
}

impl Resources {
    /// Resources of the APK at `path` (or of the base APK of a split bundle); `None` if the
    /// input has none (a dex file, a jar). `sanitize` makes one path segment safe.
    pub fn open(path: &Path, sanitize: &dyn Fn(&str) -> String) -> Result<Option<Resources>> {
        let file = std::fs::File::open(path).map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        // SAFETY: the input file is treated as read-only and not modified while mapped.
        let map = unsafe { memmap2::Mmap::map(&file) }.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })?;
        if !map.starts_with(b"PK") {
            return Ok(None);
        }
        let mut bytes = Bytes::Map(map);
        let mut apk = None;
        let mut warnings = Vec::new();
        let budget = crate::input::Budget::for_input(bytes.get().len() as u64);
        {
            let archive =
                zip::ZipArchive::new(std::io::Cursor::new(bytes.get())).map_err(zip_err(path))?;
            let has = |n: &str| archive.index_for_name(n).is_some();
            if !has("AndroidManifest.xml") && !has("resources.arsc") {
                if has("base/manifest/AndroidManifest.xml") {
                    warnings.push(ResWarning::ProtoResources);
                } else {
                    // A split bundle: use the base APK, chosen as the code loader does.
                    let package =
                        archive
                            .clone()
                            .by_name("manifest.json")
                            .ok()
                            .and_then(|mut e| {
                                crate::input::read_entry(&mut e, path, &[], &budget)
                                    .ok()
                                    .and_then(|j| crate::input::bundle_package(&j))
                            });
                    let base = archive
                        .file_names()
                        .filter_map(|n| n.ok().map(|n| n.into_owned()))
                        .filter(|n| n.ends_with(".apk"))
                        .min_by(|a, b| {
                            crate::input::bundle_rank(a, package.as_deref())
                                .cmp(&crate::input::bundle_rank(b, package.as_deref()))
                        });
                    let Some(base) = base else {
                        return Ok(None);
                    };
                    let mut archive = archive.clone();
                    let mut e = archive.by_name(&base).map_err(zip_err(path))?;
                    let v = crate::input::read_entry(&mut e, path, &[], &budget)?;
                    drop(e);
                    apk = Some(base);
                    bytes = Bytes::Owned(v);
                }
            }
        }
        let data = bytes.get();
        let archive = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(zip_err(path))?;
        let entries: Vec<(usize, String)> = (0..archive.len())
            .filter_map(|i| Some((i, archive.name_for_index(i)?.ok()?.to_string())))
            .filter(|(_, n)| !n.ends_with('/'))
            .collect();

        // The resource table: names, values, and the real paths of renamed files.
        let mut names = Names::default();
        let mut values = Vec::new();
        let mut renamed: HashMap<String, String> = HashMap::new();
        if let Some(i) = archive.index_for_name("resources.arsc") {
            let mut a = archive.clone();
            let buf = a
                .by_index(i)
                .ok()
                .and_then(|mut e| crate::input::read_entry(&mut e, path, &[], &budget).ok())
                .unwrap_or_default();
            match table::Table::parse(&buf) {
                Some(t) => {
                    names = Names::new(&t);
                    let is_file = |p: &str| archive.index_for_name(p).is_some();
                    let v = values::files(&t, &names, &is_file);
                    if v.truncated {
                        warnings.push(ResWarning::ValuesTruncated);
                    }
                    values = v.files;
                    for pkg in &t.packages {
                        for chunk in &pkg.chunks {
                            for e in &chunk.entries {
                                let table::EntryValue::Simple(table::Value { ty: 0x03, data }) =
                                    e.value
                                else {
                                    continue;
                                };
                                let Some(file) = t.strings.get(data) else {
                                    continue;
                                };
                                let Some((ty, name)) = names.app.get(&e.id) else {
                                    continue;
                                };
                                if &**ty == "string" {
                                    continue;
                                }
                                // Keep the extension (`.9.png` included).
                                let base = file.rsplit('/').next().unwrap_or(&file);
                                let ext = base
                                    .strip_suffix(".9.png")
                                    .map(|_| ".9.png".to_string())
                                    .or_else(|| base.rfind('.').map(|k| base[k..].to_string()))
                                    .unwrap_or_default();
                                renamed.entry(file.into_owned()).or_insert_with(|| {
                                    format!(
                                        "res/{}{}/{name}{ext}",
                                        values::path_part(ty),
                                        values::path_part(&chunk.qualifiers)
                                    )
                                });
                            }
                        }
                    }
                }
                None => warnings.push(ResWarning::BadTable),
            }
        }

        let bounds = crate::input::data_bounds(&archive, data.len() as u64);
        // Output paths: unique ignoring case, values files first so they keep their names.
        let mut files: Vec<(String, Source)> = Vec::new();
        let mut paths = Claimed::default();
        for (k, v) in values.iter().enumerate() {
            let Some(p) = safe_path(&format!("res/{}", v.path), sanitize) else {
                continue;
            };
            files.push((paths.claim(p), Source::Values(k)));
        }
        for (i, name) in entries {
            if is_code(&name) {
                continue;
            }
            let target = renamed.get(&name).cloned().unwrap_or(name);
            let Some(p) = safe_path(&target, sanitize) else {
                continue;
            };
            files.push((paths.claim(p), Source::Entry(i)));
        }
        Ok(Some(Resources {
            budget,
            bounds,
            bytes,
            input: path.to_path_buf(),
            apk,
            names: std::sync::Arc::new(names),
            values,
            files,
            warnings,
        }))
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Output path of file `i`, relative to the resources root.
    pub fn path(&self, i: usize) -> &str {
        &self.files[i].0
    }

    /// Contents of file `i`. Binary XML is decoded; a file that fails to decode is
    /// written as is.
    pub fn render(
        &self,
        i: usize,
        archive: &zip::ZipArchive<std::io::Cursor<&[u8]>>,
    ) -> std::io::Result<Vec<u8>> {
        match &self.files[i].1 {
            Source::Values(k) => Ok(self.values[*k].text.clone().into_bytes()),
            Source::Entry(index) => {
                let mut a = archive.clone();
                let mut e = a.by_index(*index).map_err(std::io::Error::other)?;
                let input = match &self.apk {
                    Some(apk) => self.input.join(apk),
                    None => self.input.clone(),
                };
                let compressed = crate::input::held_size(&e, &self.bounds);
                let buf = crate::input::read_entry(&mut e, &input, &[], &self.budget)
                    .map_err(std::io::Error::other)?;
                if axml::is_binary_xml(&buf) {
                    // Decoded text can be much larger than the entry. Each document may
                    // write 4 KiB plus 64 times its compressed size or 8 times its size,
                    // whichever is less (real ones: at most 13.8 and 2.3 times), whatever
                    // the others write: a document past its own is refused in any order.
                    // The input's budget bounds them all besides; once it is spent, which
                    // documents are left out depends on the order they are written.
                    let own = (4u64 << 10).saturating_add(
                        compressed
                            .saturating_mul(64)
                            .min((buf.len() as u64).saturating_mul(8)),
                    );
                    let (mut refused, mut over_own, mut taken) = (false, false, 0u64);
                    let text = axml::decode_within(&buf, &self.names, &mut |n| {
                        over_own = taken.saturating_add(n as u64) > own;
                        refused = over_own || !self.budget.take(n as u64);
                        if !refused {
                            taken += n as u64;
                        }
                        !refused
                    });
                    // A document refused or not decoded keeps none of what it took.
                    if refused || text.is_none() {
                        self.budget.give(taken);
                    }
                    // Past its own budget a document is refused whatever the others did;
                    // past the input's, only once the others have taken it (which depends
                    // on their order).
                    if refused {
                        let why = if over_own {
                            "beyond its own budget (64 times its compressed size)"
                        } else {
                            "beyond what the whole input may expand to"
                        };
                        return Err(std::io::Error::other(format!(
                            "{}: decoded XML {why}",
                            self.files[i].0
                        )));
                    }
                    if let Some(text) = text {
                        return Ok(text.into_bytes());
                    }
                }
                Ok(buf)
            }
        }
    }

    /// Uncompressed size of file `i` before rendering (0 if unknown).
    pub fn size_hint(&self, i: usize, archive: &zip::ZipArchive<std::io::Cursor<&[u8]>>) -> u64 {
        match &self.files[i].1 {
            Source::Values(k) => self.values[*k].text.len() as u64,
            Source::Entry(index) => {
                let mut a = archive.clone();
                a.by_index_raw(*index).map(|e| e.size()).unwrap_or(0)
            }
        }
    }

    /// The archive to pass to [`render`](Self::render).
    pub fn archive(&self) -> Result<zip::ZipArchive<std::io::Cursor<&[u8]>>> {
        zip::ZipArchive::new(std::io::Cursor::new(self.bytes.get())).map_err(zip_err(&self.input))
    }
}
