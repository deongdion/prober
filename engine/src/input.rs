//! Loading dex files from APK/zip containers or raw `.dex` files.

use std::{fs, io::Read, path::Path};

use rayon::prelude::*;

use crate::{Error, Result, dex::DexFile};

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
    move |source| Error::Io { path: path.to_path_buf(), source }
}

/// Order key for `classes.dex`, `classes2.dex`, ... (Android load order).
fn dex_order(name: &str) -> Option<u32> {
    let stem = name.strip_prefix("classes")?.strip_suffix(".dex")?;
    if stem.is_empty() { Some(1) } else { stem.parse().ok() }
}

/// Loads every dex in `path`, in Android class-loading order.
pub fn load(path: &Path) -> Result<Vec<DexFile>> {
    let file = fs::File::open(path).map_err(io(path))?;
    // SAFETY: the input file is treated as read-only and not modified while mapped.
    let map = unsafe { memmap2::Mmap::map(&file) }.map_err(io(path))?;

    if map.starts_with(b"dex\n") {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        return Ok(vec![DexFile::parse(name, map.to_vec().into_boxed_slice())?]);
    }

    let zip_err = |source| Error::Zip { path: path.to_path_buf(), source };
    let archive = zip::ZipArchive::new(std::io::Cursor::new(&map[..])).map_err(zip_err)?;
    let mut entries: Vec<(u32, usize, String)> = (0..archive.len())
        .filter_map(|i| {
            let name = archive.name_for_index(i)?.ok()?.to_string();
            dex_order(&name).map(|order| (order, i, name))
        })
        .collect();
    if entries.is_empty() {
        return Err(Error::NoDex { path: path.to_path_buf() });
    }
    entries.sort();

    entries
        .into_par_iter()
        .map(|(_, index, name)| {
            let mut archive = archive.clone();
            let mut entry = archive.by_index(index).map_err(zip_err)?;
            let mut buf = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut buf).map_err(io(path))?;
            DexFile::parse(name, buf.into_boxed_slice())
        })
        .collect()
}
