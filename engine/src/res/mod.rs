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
    io::Read,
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
#[derive(Debug)]
#[non_exhaustive]
pub enum ResWarning {
    /// The table could not be parsed; files keep their archive paths and references
    /// show as ids.
    BadTable,
    /// An app bundle (`.aab`) stores resources as protocol buffers, which are copied as is.
    ProtoResources,
}

pub struct Resources {
    bytes: Bytes,
    /// Name of the APK inside a bundle, if any (for messages).
    pub apk: Option<String>,
    pub names: std::sync::Arc<Names>,
    values: Vec<values::ValuesFile>,
    files: Vec<(String, Source)>,
    pub warnings: Vec<ResWarning>,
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
        {
            let archive =
                zip::ZipArchive::new(std::io::Cursor::new(bytes.get())).map_err(zip_err(path))?;
            let has = |n: &str| archive.index_for_name(n).is_some();
            if !has("AndroidManifest.xml") && !has("resources.arsc") {
                if has("base/manifest/AndroidManifest.xml") {
                    warnings.push(ResWarning::ProtoResources);
                } else {
                    // A split bundle: use the base APK.
                    let base = archive
                        .file_names()
                        .filter_map(|n| n.ok().map(|n| n.into_owned()))
                        .filter(|n| n.ends_with(".apk"))
                        .min_by_key(|n| {
                            let f = n.rsplit('/').next().unwrap_or(n);
                            (
                                !(f == "base.apk" || f.starts_with("base-master")),
                                n.clone(),
                            )
                        });
                    let Some(base) = base else {
                        return Ok(None);
                    };
                    let mut archive = archive.clone();
                    let mut e = archive.by_name(&base).map_err(zip_err(path))?;
                    let mut v = Vec::with_capacity(e.size().min(1 << 31) as usize);
                    e.read_to_end(&mut v).map_err(|source| Error::Io {
                        path: path.to_path_buf(),
                        source,
                    })?;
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
            let mut buf = Vec::new();
            if let Ok(mut e) = a.by_index(i) {
                let _ = e.read_to_end(&mut buf);
            }
            match table::Table::parse(&buf) {
                Some(t) => {
                    names = Names::new(&t);
                    values = values::files(&t, &names);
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
                                // Keep the extension (`.9.png` included).
                                let base = file.rsplit('/').next().unwrap_or(&file);
                                let ext = base
                                    .strip_suffix(".9.png")
                                    .map(|_| ".9.png".to_string())
                                    .or_else(|| base.rfind('.').map(|k| base[k..].to_string()))
                                    .unwrap_or_default();
                                renamed.entry(file.into_owned()).or_insert_with(|| {
                                    format!("res/{ty}{}/{name}{ext}", chunk.qualifiers)
                                });
                            }
                        }
                    }
                }
                None => warnings.push(ResWarning::BadTable),
            }
        }

        // Output paths: unique ignoring case, values files first so they keep their names.
        let mut files: Vec<(String, Source)> = Vec::new();
        let mut used: HashSet<String> = HashSet::new();
        let mut claim = |p: String| -> String {
            let mut candidate = p.clone();
            let mut n = 1;
            while !used.insert(candidate.to_lowercase()) {
                candidate = match p.rsplit_once('.') {
                    Some((stem, ext)) if !stem.ends_with('/') && !stem.is_empty() => {
                        format!("{stem}_{n}.{ext}")
                    }
                    _ => format!("{p}_{n}"),
                };
                n += 1;
            }
            candidate
        };
        for (k, v) in values.iter().enumerate() {
            let p = claim(format!("res/{}", v.path));
            files.push((p, Source::Values(k)));
        }
        for (i, name) in entries {
            if is_code(&name) {
                continue;
            }
            let target = renamed.get(&name).cloned().unwrap_or(name);
            let Some(p) = safe_path(&target, sanitize) else {
                continue;
            };
            files.push((claim(p), Source::Entry(i)));
        }
        Ok(Some(Resources {
            bytes,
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
                let mut buf = Vec::with_capacity(e.size().min(1 << 31) as usize);
                e.read_to_end(&mut buf)?;
                if axml::is_binary_xml(&buf)
                    && let Some(text) = axml::decode(&buf, &self.names)
                {
                    return Ok(text.into_bytes());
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
    pub fn archive(&self) -> zip::ZipArchive<std::io::Cursor<&[u8]>> {
        zip::ZipArchive::new(std::io::Cursor::new(self.bytes.get())).expect("archive opened before")
    }
}
