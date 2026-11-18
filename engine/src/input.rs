//! Loading dex files from APK/zip containers or raw `.dex` files.
//!
//! App code is the root entries `classes.dex`, `classes2.dex`, `classes3.dex`, ... (the
//! names ART loads). Every such entry is loaded in numeric order even across gaps, which
//! ART would stop at; gaps are reported. A broken entry is reported and skipped.

use std::{fs, io::Read, path::Path};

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
}

pub struct Loaded {
    pub dexes: Vec<DexFile>,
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
    let header = dex.header_file_size();
    if header as usize != dex.data().len() {
        out.push(Warning::FileSize {
            dex: dex.name().to_string(),
            header,
            actual: dex.data().len(),
        });
    }
}

/// Loads every dex in `path`, in Android class-loading order.
pub fn load(path: &Path) -> Result<Loaded> {
    let file = fs::File::open(path).map_err(io(path))?;
    // SAFETY: the input file is treated as read-only and not modified while mapped.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(io(path))?;
    let file_name = || {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let mut warnings = Vec::new();

    let single = |warnings: &mut Vec<Warning>| -> Result<Loaded> {
        let dex = DexFile::parse(file_name(), map.to_vec().into_boxed_slice())?;
        header_warnings(&dex, warnings);
        Ok(Loaded {
            dexes: vec![dex],
            warnings: std::mem::take(warnings),
        })
    };
    if map.starts_with(b"dex\n") {
        return single(&mut warnings);
    }
    let archive = match zip::ZipArchive::new(std::io::Cursor::new(&map[..])) {
        Ok(a) => a,
        // Not a zip: report it as a dex unless it looks like a broken zip.
        Err(source) if map.starts_with(b"PK") => {
            return Err(Error::Zip {
                path: path.to_path_buf(),
                source,
            });
        }
        Err(_) => return single(&mut warnings),
    };
    let zip_err = |source| Error::Zip {
        path: path.to_path_buf(),
        source,
    };
    let mut entries: Vec<(u32, usize, String)> = (0..archive.len())
        .filter_map(|i| {
            let name = archive.name_for_index(i)?.ok()?.to_string();
            dex_order(&name).map(|order| (order, i, name))
        })
        .collect();
    entries.sort();
    entries.dedup_by_key(|e| e.0);
    for (k, e) in entries.iter().enumerate() {
        if e.0 != k as u32 + 1 {
            warnings.push(Warning::MultidexGap {
                missing: k as u32 + 1,
            });
            break;
        }
    }

    let results: Vec<Result<DexFile>> = entries
        .into_par_iter()
        .map(|(_, index, name)| {
            let mut archive = archive.clone();
            let mut entry = archive.by_index(index).map_err(zip_err)?;
            let mut buf = Vec::with_capacity(entry.size().min(1 << 30) as usize);
            entry.read_to_end(&mut buf).map_err(io(path))?;
            DexFile::parse(name, buf.into_boxed_slice())
        })
        .collect();
    let mut dexes = Vec::new();
    for r in results {
        match r {
            Ok(dex) => {
                header_warnings(&dex, &mut warnings);
                dexes.push(dex);
            }
            Err(error) => warnings.push(Warning::SkippedEntry { error }),
        }
    }
    if dexes.is_empty() {
        // Surface the first entry error, if any, instead of a bare "no dex".
        return Err(
            match warnings.into_iter().find_map(|w| match w {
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
    Ok(Loaded { dexes, warnings })
}

#[cfg(test)]
mod tests {
    use super::dex_order;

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
}
