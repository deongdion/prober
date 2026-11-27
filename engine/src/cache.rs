//! A store on disk of the files written for an input's classes, so that opening the same
//! input again (with the same options, by the same build of the engine) shows and
//! searches them without writing them anew.
//!
//! Each input has a directory under a root, named by its key: a hash of the store's
//! format, the engine's build, the options that change what is written, and the bytes of
//! every input file. In it, `code.bin` holds texts one after another and `index.bin`
//! records, in the order written, each top-level class's place in `code.bin` with
//! checksums. A record is written after its text, and each is checked when read, so a
//! store cut short (a crash, a full disk) loses only what was being written, and a text
//! that does not match its record is written anew. One session at a time holds a
//! directory (a lock on its `lock` file); another opening the same input goes without.
//! Stores not used lately (directories named by a key, holding an index of this format
//! and a lock no one holds; nothing else under the root) are emptied to keep the root
//! under its size (their directory and `lock` left, so that no session holds a lock no
//! one else can see), and a store grows no further than what the others leave of it
//! (looked at again as it grows).

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};

use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// The engine's build: a hash of its sources, made when it is compiled.
pub const BUILD: &str = env!("ENGINE_BUILD");
/// The store's format; another one is another key.
const FORMAT: &str = "1";
/// The first bytes of `index.bin`.
const MAGIC: &[u8; 8] = b"CODEIDX\x01";
/// Most bytes of `index.bin` read (some 2 KiB a class would be far past any app).
const MOST_INDEX: u64 = 256 << 20;
/// Size of the root a session opens unless asked for another: past it, the directories
/// used least lately are removed, and a store stops growing.
pub const DEFAULT_SIZE: u64 = 1 << 30;

/// A text found in the store: as [`crate::driver::ClassText`] had it, its failures as
/// their messages.
#[derive(Debug, Clone)]
pub struct Stored {
    pub text: String,
    pub lookups_out: bool,
    /// Nested classes left out, and why.
    pub failures: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
struct Entry {
    offset: u64,
    len: u32,
    crc: u32,
    lookups_out: bool,
    failures: Vec<(String, String)>,
}

#[derive(Debug)]
struct Writer {
    code: File,
    index: File,
    /// Where the next text and the next record go.
    code_end: u64,
    index_end: u64,
    /// A write failed (a full disk): nothing more is written.
    broken: bool,
    /// Most bytes of `code.bin` and `index.bin` together: what the other stores left of
    /// the root's size when last looked at.
    budget: u64,
    /// The bytes of both, and when, at that look.
    looked: (u64, std::time::Instant),
}

/// Growth of a store, or time with a text not stored for want of room, after which what
/// the other stores leave is looked at again (they may have been emptied or grown).
/// Also the room a store is given past its own bytes when the others are emptied for it.
const LOOK_AGAIN_BYTES: u64 = if cfg!(test) { 64 } else { 32 << 20 };
/// How long a directory emptied of its store is left (its `lock` only) before it is
/// removed.
const EMPTIED_KEPT: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);
const LOOK_AGAIN_TIME: std::time::Duration = std::time::Duration::from_secs(30);

/// One input's store, held by one session (see the module).
#[derive(Debug)]
pub struct CodeCache {
    dir: PathBuf,
    /// Held locked while the store is open.
    _lock: File,
    reader: File,
    entries: RwLock<HashMap<String, Entry>>,
    writer: Mutex<Writer>,
    /// The root and key it was opened with, and the most bytes of the root's stores.
    root: PathBuf,
    key: String,
    size: u64,
    /// Set when the store is not to be used any more (see [`CodeCache::disable`]).
    off: AtomicBool,
    /// Classes found in the store when it was opened.
    found: usize,
}

/// The key of `inputs` written with options `options` (see [`crate::driver::Options`]
/// for the text of those that change what is written): a hash of the format, the build
/// and, of every input file in order, its name (written into the code, as where a class
/// was loaded from) and its bytes.
pub fn key(inputs: &[PathBuf], options: &str) -> Result<String> {
    let mut h = Sha256::new();
    for part in [FORMAT, BUILD, options] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    h.update((inputs.len() as u64).to_le_bytes());
    let mut buf = vec![0u8; 1 << 20];
    for p in inputs {
        let io = |source| Error::Io {
            path: p.clone(),
            source,
        };
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default();
        h.update((name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
        let mut f = File::open(p).map_err(io)?;
        let len = f.metadata().map_err(io)?.len();
        h.update(len.to_le_bytes());
        let mut read = 0u64;
        loop {
            let n = f.read(&mut buf).map_err(io)?;
            let Some(part) = buf.get(..n) else { break };
            if n == 0 {
                break;
            }
            h.update(part);
            read += n as u64;
        }
        // A file that changed while read is no input to key.
        if read != len {
            return Err(io(std::io::Error::other("input changed while read")));
        }
    }
    let digest = h.finalize();
    Ok(digest.iter().take(16).map(|b| format!("{b:02x}")).collect())
}

/// What each input file is when looked at (its length and when it was last changed), to
/// tell whether one changed between two looks (as between [`key`] and loading it).
pub fn stamps(inputs: &[PathBuf]) -> Vec<Option<(u64, std::time::SystemTime)>> {
    inputs
        .iter()
        .map(|p| {
            let m = fs::metadata(p).ok()?;
            Some((m.len(), m.modified().ok()?))
        })
        .collect()
}

/// The environment variable that, set to `off`, keeps apps from storing written code
/// (see [`default_root`]): `<product id>_CODE_CACHE`, upper-case.
pub fn switch() -> String {
    format!("{}_CODE_CACHE", crate::brand::ID)
        .to_uppercase()
        .replace(|c: char| !c.is_ascii_alphanumeric(), "_")
}

/// Where an app keeps its stores unless told otherwise: the user's cache directory. None
/// when there is none, or storing is switched off (see [`switch`]).
pub fn default_root() -> Option<PathBuf> {
    if std::env::var_os(switch()).is_some_and(|v| v.eq_ignore_ascii_case("off")) {
        return None;
    }
    let env = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        env("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|h| h.join("Library").join("Caches"))
    } else {
        env("XDG_CACHE_HOME").or_else(|| env("HOME").map(|h| h.join(".cache")))
    }?;
    Some(base.join(crate::brand::ID).join("code"))
}

impl CodeCache {
    /// Opens (or makes) the store of key `key` under `root`, first emptying the stores
    /// used least lately while they and this one (with room to grow) are over `size`
    /// bytes; the store grows no further than the others leave of `size`. None when
    /// another session holds it.
    pub fn open(root: &Path, key: &str, size: u64) -> Result<Option<CodeCache>> {
        let dir = root.join(key);
        let io = |path: &Path| {
            let path = path.to_path_buf();
            move |source| Error::Io { path, source }
        };
        let lock_path = dir.join("lock");
        let Some(lock) = lock_store(&dir, &lock_path, &mut || {})? else {
            return Ok(None);
        };
        let code_path = dir.join("code.bin");
        let index_path = dir.join("index.bin");
        let open = |p: &Path| {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(p)
                .map_err(io(p))
        };
        let code = open(&code_path)?;
        let mut index = open(&index_path)?;
        let code_len = code.metadata().map_err(io(&code_path))?.len();
        let (entries, index_end, code_end) = read_index(&mut index, code_len);
        // What follows the last good record (or its text) was cut short: dropped.
        index.set_len(index_end).map_err(io(&index_path))?;
        code.set_len(code_end).map_err(io(&code_path))?;
        if index_end == 0 {
            index
                .seek(SeekFrom::Start(0))
                .and_then(|_| index.write_all(MAGIC))
                .map_err(io(&index_path))?;
        }
        // Used now (the least lately used go first).
        let _ = index.set_modified(std::time::SystemTime::now());
        let index_end = index_end.max(MAGIC.len() as u64);
        let own = code_end + index_end;
        // (None emptied for size when this one alone is past it: that gives no room.)
        let target = if own >= size {
            u64::MAX
        } else {
            size.saturating_sub(own.saturating_add(LOOK_AGAIN_BYTES))
        };
        let budget = size.saturating_sub(evict(root, key, target));
        let reader = File::open(&code_path).map_err(io(&code_path))?;
        let found = entries.len();
        Ok(Some(CodeCache {
            dir,
            _lock: lock,
            reader,
            entries: RwLock::new(entries),
            writer: Mutex::new(Writer {
                code,
                index,
                code_end,
                index_end,
                broken: false,
                budget,
                looked: (own, std::time::Instant::now()),
            }),
            root: root.to_path_buf(),
            key: key.to_string(),
            size,
            off: AtomicBool::new(false),
            found,
        }))
    }

    /// Neither gives nor takes texts any more (the input changed while it was opened, so
    /// what is written may not be of the key the store has).
    pub fn disable(&self) {
        self.off.store(true, Ordering::Relaxed);
    }

    /// The directory of the store.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Classes found in the store when it was opened.
    pub fn found(&self) -> usize {
        self.found
    }

    /// The text stored for top-level class `raw`; None when there is none, or it does
    /// not match its record (it is then written anew).
    pub fn get(&self, raw: &str) -> Option<Stored> {
        if self.off.load(Ordering::Relaxed) {
            return None;
        }
        let e = self.entries.read().ok()?.get(raw)?.clone();
        let mut buf = vec![0u8; e.len as usize];
        read_at(&self.reader, &mut buf, e.offset).ok()?;
        if crc32fast::hash(&buf) != e.crc {
            return None;
        }
        Some(Stored {
            text: String::from_utf8(buf).ok()?,
            lookups_out: e.lookups_out,
            failures: e.failures,
        })
    }

    /// Stores `text` for top-level class `raw` (written with its dex's lookups out when
    /// `lookups_out`, its nested classes `failures` left out). Nothing is stored past the
    /// store's size, or once a write failed.
    pub fn put(&self, raw: &str, text: &str, lookups_out: bool, failures: &[(String, String)]) {
        let Ok(len) = u32::try_from(text.len()) else {
            return;
        };
        if self.off.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut w) = self.writer.lock() else {
            return;
        };
        if w.broken {
            return;
        }
        let e = Entry {
            offset: w.code_end,
            len,
            crc: crc32fast::hash(text.as_bytes()),
            lookups_out,
            failures: failures.to_vec(),
        };
        let Some(record) = record(raw, &e) else {
            return;
        };
        let (code_end, index_end) = (w.code_end, w.index_end);
        let now = code_end.saturating_add(index_end);
        let grown = now
            .saturating_add(u64::from(len))
            .saturating_add(record.len() as u64);
        // What the others leave, looked at again: after growing a while (another store
        // may be growing beside this one), or when it is short and was looked at a while
        // ago (another may have been emptied or closed and removed).
        let (at, when) = w.looked;
        // (Not when this one alone is past the size: emptying the others gives no room.)
        if grown <= self.size
            && (now.saturating_sub(at) >= LOOK_AGAIN_BYTES
                || (grown > w.budget && when.elapsed() >= LOOK_AGAIN_TIME))
        {
            // The others emptied down to what leaves this one room past this text.
            let others = self
                .size
                .saturating_sub(grown.saturating_add(LOOK_AGAIN_BYTES));
            w.budget = self
                .size
                .saturating_sub(evict(&self.root, &self.key, others));
            w.looked = (now, std::time::Instant::now());
        }
        if grown > w.budget {
            return;
        }
        let written = (|| -> std::io::Result<()> {
            w.code.seek(SeekFrom::Start(code_end))?;
            w.code.write_all(text.as_bytes())?;
            w.index.seek(SeekFrom::Start(index_end))?;
            w.index.write_all(&record)?;
            Ok(())
        })();
        if written.is_err() {
            w.broken = true;
            return;
        }
        w.code_end = code_end + u64::from(len);
        w.index_end = index_end + record.len() as u64;
        drop(w);
        if let Ok(mut entries) = self.entries.write() {
            entries.insert(raw.to_string(), e);
        }
    }
}

/// The record of `raw`'s text `e`: its length, its fields, a checksum of them. None
/// when a field is too long for its length.
fn record(raw: &str, e: &Entry) -> Option<Vec<u8>> {
    let mut p = Vec::with_capacity(raw.len() + 32);
    p.extend(u16::try_from(raw.len()).ok()?.to_le_bytes());
    p.extend(raw.as_bytes());
    p.extend(e.offset.to_le_bytes());
    p.extend(e.len.to_le_bytes());
    p.extend(e.crc.to_le_bytes());
    p.push(u8::from(e.lookups_out));
    p.extend(u16::try_from(e.failures.len()).ok()?.to_le_bytes());
    for (class, why) in &e.failures {
        p.extend(u16::try_from(class.len()).ok()?.to_le_bytes());
        p.extend(class.as_bytes());
        p.extend(u32::try_from(why.len()).ok()?.to_le_bytes());
        p.extend(why.as_bytes());
    }
    let mut out = Vec::with_capacity(p.len() + 8);
    out.extend(u32::try_from(p.len()).ok()?.to_le_bytes());
    out.extend(crc32fast::hash(&p).to_le_bytes());
    out.extend(p);
    Some(out)
}

/// The lock of store directory `dir` (`lock_path`), opened (see [`open_lock`]) and locked;
/// once more when not its own (an emptying marked and removed it between opening and
/// locking it: a new one may be there). None when another session holds it. `before_take`
/// runs before each locking (a test's emptying).
fn lock_store(dir: &Path, lock_path: &Path, before_take: &mut dyn FnMut()) -> Result<Option<File>> {
    for _ in 0..2 {
        let lock = open_lock(dir, lock_path, &mut || Ok(()))?;
        before_take();
        let taken = take_lock(lock, lock_path).map_err(|source| Error::Io {
            path: lock_path.to_path_buf(),
            source,
        })?;
        if taken.is_some() {
            return Ok(taken);
        }
    }
    Ok(None)
}

/// The lock file `lock_path` of store directory `dir`, both made if need be: the directory,
/// then the lock; made again (three times at most) when the directory is gone between the
/// two (an emptying removed it, left empty long), or is being removed (where a removal
/// waits for others' handles, making a file in it is denied meanwhile: a moment later).
/// `between` runs between the two (a test's emptying; its error taken for the lock's).
fn open_lock(
    dir: &Path,
    lock_path: &Path,
    between: &mut dyn FnMut() -> std::io::Result<()>,
) -> Result<File> {
    use std::io::ErrorKind::{NotFound, PermissionDenied};
    let mut tries: u64 = 0;
    loop {
        let made = fs::create_dir_all(dir).map_err(|e| (dir, e));
        let opened = made.and_then(|()| {
            between().map_err(|e| (lock_path, e))?;
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(lock_path)
                .map_err(|e| (lock_path, e))
        });
        match opened {
            Ok(lock) => return Ok(lock),
            Err((_, e)) if tries < 3 && matches!(e.kind(), NotFound | PermissionDenied) => {
                if e.kind() == PermissionDenied {
                    std::thread::sleep(std::time::Duration::from_millis(20 * (tries + 1)));
                }
                tries += 1;
            }
            Err((path, source)) => {
                return Err(Error::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        }
    }
}

/// The entries of an index (a later record of a class over an earlier one), where its
/// good records end, and where the texts they name end in a `code.bin` of `code_len`
/// bytes. A record cut short, not matching its checksum, or naming text past `code_len`
/// ends it; an index of another format is empty.
fn read_index(index: &mut File, code_len: u64) -> (HashMap<String, Entry>, u64, u64) {
    let mut entries = HashMap::new();
    let mut data = Vec::new();
    let read = index
        .seek(SeekFrom::Start(0))
        .and_then(|_| Read::by_ref(index).take(MOST_INDEX).read_to_end(&mut data));
    if read.is_err() || data.get(..MAGIC.len()) != Some(MAGIC.as_slice()) {
        return (entries, 0, 0);
    }
    let mut at = MAGIC.len();
    let mut code_end = 0u64;
    while let Some((e, raw, next)) = parse(&data, at, code_len) {
        code_end = code_end.max(e.offset + u64::from(e.len));
        entries.insert(raw, e);
        at = next;
    }
    (entries, at as u64, code_end)
}

/// The record at `at` of `data`, its class and where the next starts.
fn parse(data: &[u8], at: usize, code_len: u64) -> Option<(Entry, String, usize)> {
    let mut r = Bytes { data, at };
    let len = r.u32()? as usize;
    let crc = r.u32()?;
    let payload = r.take(len)?;
    if crc32fast::hash(payload) != crc {
        return None;
    }
    let next = r.at;
    let mut p = Bytes {
        data: payload,
        at: 0,
    };
    let n = p.u16()? as usize;
    let raw = String::from_utf8(p.take(n)?.to_vec()).ok()?;
    let offset = p.u64()?;
    let text_len = p.u32()?;
    let text_crc = p.u32()?;
    let lookups_out = p.take(1)? != [0];
    let mut failures = Vec::new();
    for _ in 0..p.u16()? {
        let n = p.u16()? as usize;
        let class = String::from_utf8(p.take(n)?.to_vec()).ok()?;
        let n = p.u32()? as usize;
        let why = String::from_utf8(p.take(n)?.to_vec()).ok()?;
        failures.push((class, why));
    }
    if offset.checked_add(u64::from(text_len))? > code_len || p.at != payload.len() {
        return None;
    }
    let e = Entry {
        offset,
        len: text_len,
        crc: text_crc,
        lookups_out,
        failures,
    };
    Some((e, raw, next))
}

struct Bytes<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.data.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// What a lock is marked with before it is removed (see [`evict`]): a session that took
/// it meanwhile holds a file no one else will.
const GONE: &[u8] = b"gone";

/// Whether lock `file` (held) was marked [`GONE`].
fn gone(file: &File) -> bool {
    let mut buf = [0u8; 4];
    let mut f = file;
    f.seek(SeekFrom::Start(0)).is_ok() && f.read_exact(&mut buf).is_ok() && buf == GONE
}

/// Whether lock `held` (held, marked [`GONE`]) is the file at `path` now, left marked:
/// `held` made a byte longer than the file there, that file is seen that long (one made
/// there since, held or not, is not changed by it); `held` is then as it was. Its bytes
/// are not read through the path: a lock held keeps other handles from reading them, on
/// some systems.
fn left_gone(held: &File, path: &Path) -> bool {
    let marked = GONE.len() as u64;
    let Ok(there) = fs::metadata(path) else {
        return false;
    };
    let probe = there.len().max(marked).saturating_add(1);
    if held.set_len(probe).is_err() {
        return false;
    }
    let same = fs::metadata(path).is_ok_and(|m| m.len() == probe);
    let _ = held.set_len(marked);
    same
}

/// Whether lock `held` (just locked) at `path` is the one the name has, for this session
/// alone: not marked [`GONE`], or marked and left so (its remover failed or died), then
/// unmarked. Not when marked and removed (a directory emptied long ago, removed meanwhile):
/// another session may lock a new one there.
fn own_lock(held: &File, path: &Path) -> std::io::Result<bool> {
    if !gone(held) {
        return Ok(true);
    }
    if !left_gone(held, path) {
        return Ok(false);
    }
    held.set_len(0)?;
    Ok(true)
}

/// Lock `lock` (a handle of the file at `path`, opened before) taken for this session:
/// None when another session holds it, or when it is no longer the file there (marked
/// and removed by an emptying meanwhile: another session may lock a new one there).
fn take_lock(lock: File, path: &Path) -> std::io::Result<Option<File>> {
    match lock.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => return Ok(None),
        Err(fs::TryLockError::Error(e)) => return Err(e),
    }
    Ok(own_lock(&lock, path)?.then_some(lock))
}

/// Marks lock `lock` (held) [`GONE`]: those bytes only, wherever it was read to.
fn mark(lock: &mut File) -> std::io::Result<()> {
    lock.set_len(0)?;
    lock.seek(SeekFrom::Start(0))?;
    lock.write_all(GONE)
}

/// Removes directory `dir`, a store's emptied long ago ([`emptied_long_ago`]), through
/// `lock`, a handle of its lock opened before: once it is locked, while the directory is
/// still so and the lock [`removable`], the lock is marked and removed (unmarked when
/// that fails, so the key is not kept from its store), then the directory.
fn remove_emptied(dir: &Path, mut lock: File) {
    let path = dir.join("lock");
    if lock.try_lock().is_err()
        || !emptied_long_ago(dir)
        || !removable(&lock, &path)
        || mark(&mut lock).is_err()
    {
        return;
    }
    if fs::remove_file(&path).is_ok() {
        drop(lock);
        let _ = fs::remove_dir(dir);
    } else {
        let _ = lock.set_len(0);
    }
}

/// Whether directory `path` is empty, changed longer ago than [`EMPTIED_KEPT`] (one left
/// by a removal cut short between its lock and itself).
fn empty_long_ago(path: &Path) -> bool {
    fs::read_dir(path).is_ok_and(|mut e| e.next().is_none())
        && fs::symlink_metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= EMPTIED_KEPT)
}

/// Whether lock `held` (held) at `path` may be marked [`GONE`] and removed: not marked,
/// or marked and left so (its remover failed or died: [`left_gone`]). One marked and
/// removed by another meanwhile (this handle opened before) may not: the name may be a
/// new lock another session holds.
fn removable(held: &File, path: &Path) -> bool {
    !gone(held) || left_gone(held, path)
}

/// Whether directory `path` holds a `lock` only, changed longer ago than
/// [`EMPTIED_KEPT`].
fn emptied_long_ago(path: &Path) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };
    let names: Vec<std::ffi::OsString> = entries.flatten().take(2).map(|e| e.file_name()).collect();
    names == ["lock"]
        && fs::symlink_metadata(path.join("lock"))
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= EMPTIED_KEPT)
}

/// Empties stores of `root` other than `keep`, those used least lately first, while
/// they are over `size` bytes (or more than `MOST_STORES`); gives the bytes of those
/// left. Directories left of stores emptied a while ago ([`EMPTIED_KEPT`] since: a
/// `lock` only, marked [`GONE`] or not: see [`removable`]) are removed, their lock held
/// (a session opening one meanwhile finds the lock it holds gone and goes without). A
/// store is a directory (not a link) named as a key, with a `lock` and an `index.bin` of
/// this format; nothing else is touched. One whose lock another session holds (or that
/// cannot be opened) is left; one held by no one is emptied while this holds its lock
/// (its directory and `lock` left: removing a lock another session may have taken since
/// would let a third take the store beside it). A key's directory left empty that long
/// (a removal cut short) is removed.
fn evict(root: &Path, keep: &str, size: u64) -> u64 {
    const MOST_STORES: usize = 16;
    let Ok(dirs) = fs::read_dir(root) else {
        return 0;
    };
    let mut stores: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for d in dirs.flatten() {
        let name = d.file_name();
        let is_key = name.len() == 32
            && name.to_str().is_some_and(|n| {
                n.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            });
        // The entry's own type: a link (or junction) to a directory is no store.
        if !is_key || name == keep || !d.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let path = d.path();
        if emptied_long_ago(&path) {
            if let Ok(lock) = OpenOptions::new()
                .read(true)
                .write(true)
                .open(path.join("lock"))
            {
                remove_emptied(&path, lock);
            }
            continue;
        }
        if empty_long_ago(&path) {
            // (A session making it anew meanwhile fails to make its lock: no store.)
            let _ = fs::remove_dir(&path);
            continue;
        }
        let mut magic = [0u8; 8];
        let ours = File::open(path.join("index.bin"))
            .and_then(|mut f| f.read_exact(&mut magic))
            .is_ok_and(|()| &magic == MAGIC);
        if !ours || !path.join("lock").is_file() {
            continue;
        }
        let len = |f: &str| fs::symlink_metadata(path.join(f)).map_or(0, |m| m.len());
        let bytes = len("code.bin") + len("index.bin");
        total += bytes;
        let used = fs::symlink_metadata(path.join("index.bin"))
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        stores.push((used, bytes, path));
    }
    stores.sort();
    let mut count = stores.len() + 1;
    for (_, bytes, path) in stores {
        if total <= size && count <= MOST_STORES {
            break;
        }
        let Ok(lock) = OpenOptions::new().write(true).open(path.join("lock")) else {
            continue;
        };
        if lock.try_lock().is_err() {
            continue;
        }
        // Emptied while held, so a session opening it meanwhile goes without it (and one
        // opening it later finds it empty). A file already gone is as removed.
        let emptied =
            ["code.bin", "index.bin"]
                .iter()
                .all(|f| match fs::remove_file(path.join(f)) {
                    Ok(()) => true,
                    Err(e) => e.kind() == std::io::ErrorKind::NotFound,
                });
        // When it was emptied (its directory removed that long after).
        if emptied {
            let _ = lock.set_modified(std::time::SystemTime::now());
        }
        drop(lock);
        if emptied {
            total = total.saturating_sub(bytes);
            count -= 1;
        }
    }
    total
}

/// Reads `buf.len()` bytes of `f` at `at`, whoever else reads it meanwhile.
#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(f, buf, at)
}

/// Reads `buf.len()` bytes of `f` at `at`, whoever else reads it meanwhile.
#[cfg(windows)]
fn read_at(f: &File, mut buf: &mut [u8], mut at: u64) -> std::io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = f.seek_read(buf, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buf = buf.get_mut(n..).ok_or(std::io::ErrorKind::InvalidData)?;
        at += n as u64;
    }
    Ok(())
}

/// Reads `buf.len()` bytes of `f` at `at` (through a handle of its own).
#[cfg(not(any(unix, windows)))]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    let mut f = f.try_clone()?;
    f.seek(SeekFrom::Start(at))?;
    f.read_exact(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("code-cache-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&r);
        r
    }

    #[test]
    fn stored_and_found_again() {
        let r = root("again");
        {
            let c = CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().unwrap();
            assert!(c.get("a.B").is_none());
            c.put("a.B", "class B {}\n", false, &[]);
            c.put(
                "a.C",
                "class C {}\n",
                true,
                &[("a.C$D".into(), "too big".into())],
            );
            c.put("a.B", "class B { int x; }\n", false, &[]);
            assert_eq!(c.get("a.B").unwrap().text, "class B { int x; }\n");
            // Held: another session goes without.
            assert!(CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().is_none());
        }
        let c = CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().unwrap();
        assert_eq!(c.found(), 2);
        assert_eq!(c.get("a.B").unwrap().text, "class B { int x; }\n");
        let s = c.get("a.C").unwrap();
        assert!(s.lookups_out);
        assert_eq!(
            s.failures,
            vec![("a.C$D".to_string(), "too big".to_string())]
        );
        drop(c);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn cut_short_and_damaged() {
        let r = root("cut");
        {
            let c = CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().unwrap();
            c.put("a.B", "class B {}\n", false, &[]);
            c.put("a.C", "class C {}\n", false, &[]);
        }
        // The last record cut short: it is dropped, the one before kept.
        let index = r.join("k").join("index.bin");
        let len = fs::metadata(&index).unwrap().len();
        OpenOptions::new()
            .write(true)
            .open(&index)
            .unwrap()
            .set_len(len - 3)
            .unwrap();
        {
            let c = CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().unwrap();
            assert_eq!(c.found(), 1);
            assert!(c.get("a.C").is_none());
            // Written again after the text kept, not after the one cut off.
            c.put("a.C", "class C2 {}\n", false, &[]);
            assert_eq!(c.get("a.C").unwrap().text, "class C2 {}\n");
            assert_eq!(c.get("a.B").unwrap().text, "class B {}\n");
        }
        // A text changed under its record: not given.
        let code = r.join("k").join("code.bin");
        let mut bytes = fs::read(&code).unwrap();
        if let Some(b) = bytes.first_mut() {
            *b = b'X';
        }
        fs::write(&code, bytes).unwrap();
        {
            let c = CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().unwrap();
            assert!(c.get("a.B").is_none());
            assert_eq!(c.get("a.C").unwrap().text, "class C2 {}\n");
        }
        // An index of another format: the store starts empty.
        fs::write(&index, b"something else").unwrap();
        let c = CodeCache::open(&r, "k", DEFAULT_SIZE).unwrap().unwrap();
        assert_eq!(c.found(), 0);
        assert_eq!(fs::metadata(&code).unwrap().len(), 0);
        drop(c);
        let _ = fs::remove_dir_all(&r);
    }

    const OLD: &str = "00000000000000000000000000000001";
    const HELD: &str = "00000000000000000000000000000002";
    const NEW: &str = "00000000000000000000000000000003";

    #[test]
    fn size_kept() {
        let r = root("size");
        {
            let c = CodeCache::open(&r, OLD, 120).unwrap().unwrap();
            c.put("a.B", &"x".repeat(40), false, &[]);
            // Past the size (texts and index together): not stored.
            c.put("a.C", &"y".repeat(40), false, &[]);
            assert!(c.get("a.B").is_some());
            assert!(c.get("a.C").is_none());
        }
        // Not stores: a directory not named as a key, one so named without a store's
        // index, a file; none touched, nor counted.
        fs::create_dir_all(r.join("mine")).unwrap();
        fs::write(r.join("mine").join("lock"), b"").unwrap();
        fs::create_dir_all(r.join("0123456789abcdef0123456789abcdef")).unwrap();
        fs::write(r.join("0123456789abcdef0123456789abcdef").join("lock"), b"").unwrap();
        fs::write(r.join("file"), b"x").unwrap();
        {
            // Another store held (opened with room beside the old one): left, though
            // the root is over the new one's size; the new one grows no further than it
            // leaves (a text and its record: 80 bytes of the 120, with 80 held).
            let held = CodeCache::open(&r, HELD, 200).unwrap().unwrap();
            held.put("a.B", &"z".repeat(40), false, &[]);
            assert!(held.get("a.B").is_some());
            let new = CodeCache::open(&r, NEW, 120).unwrap().unwrap();
            assert!(!r.join(OLD).join("index.bin").exists());
            assert!(!r.join(OLD).join("code.bin").exists());
            assert!(r.join(OLD).join("lock").exists());
            assert!(r.join(HELD).join("index.bin").exists());
            new.put("a.B", &"w".repeat(40), false, &[]);
            assert!(new.get("a.B").is_none());
        }
        assert!(r.join("mine").join("lock").exists());
        assert!(r.join("0123456789abcdef0123456789abcdef").exists());
        assert!(r.join("file").exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn full_store_emptied_for_another() {
        // One full and closed: the next opened empties it to have room (not none).
        let r = root("full");
        {
            let a = CodeCache::open(&r, OLD, 200).unwrap().unwrap();
            a.put("a.B", &"x".repeat(40), false, &[]);
            a.put("a.C", &"x".repeat(40), false, &[]);
            assert!(a.get("a.C").is_some());
        }
        let b = CodeCache::open(&r, NEW, 200).unwrap().unwrap();
        b.put("a.B", &"y".repeat(40), false, &[]);
        assert!(b.get("a.B").is_some());
        assert!(!r.join(OLD).join("index.bin").exists());
        drop(b);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn others_looked_at_again_as_it_grows() {
        // One small enough to be left when the next opens, emptied once that one grows.
        let r = root("grows");
        {
            let a = CodeCache::open(&r, OLD, 200).unwrap().unwrap();
            a.put("a.B", &"x".repeat(40), false, &[]);
        }
        let b = CodeCache::open(&r, NEW, 200).unwrap().unwrap();
        assert!(r.join(OLD).join("index.bin").exists());
        b.put("a.B", &"y".repeat(40), false, &[]);
        b.put("a.C", &"y".repeat(40), false, &[]);
        assert!(b.get("a.C").is_some());
        assert!(!r.join(OLD).join("index.bin").exists());
        drop(b);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn emptied_long_ago_dir_removed() {
        let r = root("dirgone");
        let old = r.join(OLD);
        fs::create_dir_all(&old).unwrap();
        let lock = File::create(old.join("lock")).unwrap();
        lock.set_modified(std::time::SystemTime::now() - EMPTIED_KEPT * 2)
            .unwrap();
        drop(lock);
        drop(CodeCache::open(&r, NEW, DEFAULT_SIZE).unwrap().unwrap());
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn marked_dir_left_removed() {
        // A lock-only directory emptied long ago, its lock marked and left so (its
        // remover died): removed all the same, not kept for a key never opened again.
        let r = root("marked");
        let old = r.join(OLD);
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("lock"), GONE).unwrap();
        let lock = OpenOptions::new()
            .write(true)
            .open(old.join("lock"))
            .unwrap();
        lock.set_modified(std::time::SystemTime::now() - EMPTIED_KEPT * 2)
            .unwrap();
        drop(lock);
        drop(CodeCache::open(&r, NEW, DEFAULT_SIZE).unwrap().unwrap());
        assert!(!old.exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn lock_made_again_when_dir_removed() {
        // The directory removed between making it and opening the lock: made again, up to
        // three times more; removed every time, an error.
        let r = root("lock-again");
        let dir = r.join("0123456789abcdef0123456789abcdef");
        let lock = dir.join("lock");
        let mut removed = 0;
        let mut remove = || {
            if removed < 3 {
                removed += 1;
                fs::remove_dir(&dir).unwrap();
            }
            Ok(())
        };
        assert!(open_lock(&dir, &lock, &mut remove).is_ok());
        assert_eq!(removed, 3);
        assert!(lock.exists());
        fs::remove_file(&lock).unwrap();
        let mut calls = 0;
        let mut always = || {
            calls += 1;
            fs::remove_dir(&dir).unwrap();
            Ok(())
        };
        assert!(open_lock(&dir, &lock, &mut always).is_err());
        assert_eq!(calls, 4);
        // Denied (a directory being removed) three times: then made; four times: that
        // error.
        let denied = || std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let mut n = 0;
        let mut thrice = || {
            n += 1;
            if n <= 3 { Err(denied()) } else { Ok(()) }
        };
        assert!(open_lock(&dir, &lock, &mut thrice).is_ok());
        assert_eq!(n, 4);
        let mut n = 0;
        let mut ever = || {
            n += 1;
            Err(denied())
        };
        let Err(Error::Io { path, source }) = open_lock(&dir, &lock, &mut ever) else {
            panic!("denied");
        };
        assert_eq!(
            (path, source.kind(), n),
            (lock.clone(), std::io::ErrorKind::PermissionDenied, 4)
        );
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn lock_taken_again_when_replaced() {
        // The lock removed and made again between opening and locking it (an emptying's
        // mark, then another session's making): the new one locked.
        let r = root("lock-replaced");
        let dir = r.join("0123456789abcdef0123456789abcdef");
        let lock = dir.join("lock");
        let mut first = true;
        let mut replace = || {
            if std::mem::take(&mut first) {
                fs::remove_file(&lock).unwrap();
                fs::write(&lock, b"").unwrap();
            }
        };
        let taken = lock_store(&dir, &lock, &mut replace).unwrap();
        assert!(taken.is_some());
        assert!(!first);
        drop(taken);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn own_lock_told() {
        // Unmarked: its own. Marked and left: its own, unmarked. Marked and removed, a
        // new one made there: not.
        let r = root("own");
        let path = r.join(OLD).join("lock");
        fs::create_dir_all(r.join(OLD)).unwrap();
        let open = || {
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&path)
                .unwrap()
        };
        let held = open();
        held.try_lock().unwrap();
        assert!(own_lock(&held, &path).unwrap());
        let mut h = &held;
        h.write_all(GONE).unwrap();
        assert!(gone(&held));
        assert!(own_lock(&held, &path).unwrap());
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
        h.seek(SeekFrom::Start(0)).unwrap();
        h.write_all(GONE).unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"").unwrap();
        assert!(!own_lock(&held, &path).unwrap());
        // One there as long as a mark and a byte (one left by a look cut short).
        fs::write(&path, b"gone ").unwrap();
        assert!(!own_lock(&held, &path).unwrap());
        drop(held);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn marked_from_where_read() {
        // A lock read (its mark seen) and marked again: the mark alone, from its start.
        let r = root("mark");
        fs::create_dir_all(&r).unwrap();
        let path = r.join("lock");
        fs::write(&path, GONE).unwrap();
        let mut lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        assert!(gone(&lock));
        mark(&mut lock).unwrap();
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), GONE);
        let _ = fs::remove_dir_all(&r);
    }

    fn aged(path: &Path) {
        let f = OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(std::time::SystemTime::now() - EMPTIED_KEPT * 2)
            .unwrap();
    }

    #[test]
    fn removed_lock_not_removed_again() {
        // A handle opened before another removed the lock, a new one made there since
        // (marked, as aged): the new one and its directory are left.
        let r = root("again2");
        let dir = r.join(OLD);
        let path = dir.join("lock");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, GONE).unwrap();
        let before = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        fs::remove_file(&path).unwrap();
        fs::write(&path, GONE).unwrap();
        aged(&path);
        remove_emptied(&dir, before);
        assert_eq!(fs::read(&path).unwrap(), GONE);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn used_since_looked_at_left() {
        // Taken and emptied again after it was seen old (its lock changed since): left.
        let r = root("since");
        let dir = r.join(OLD);
        let path = dir.join("lock");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        remove_emptied(&dir, lock);
        assert!(path.exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[cfg(windows)]
    #[test]
    fn mark_undone_when_not_removed() {
        use std::os::windows::fs::OpenOptionsExt;
        // Its lock open by another without leave to delete it: not removed, unmarked.
        let r = root("undo");
        let dir = r.join(OLD);
        let path = dir.join("lock");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"").unwrap();
        aged(&path);
        // FILE_SHARE_READ | FILE_SHARE_WRITE, not FILE_SHARE_DELETE.
        let keeper = OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(&path)
            .unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        remove_emptied(&dir, lock);
        drop(keeper);
        assert_eq!(fs::read(&path).unwrap(), b"");
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn empty_dir_long_ago_removed() {
        // A key's directory left empty (a removal cut short): removed once old; one made
        // lately left.
        let r = root("emptydir");
        fs::create_dir_all(r.join(OLD)).unwrap();
        fs::create_dir_all(r.join(HELD)).unwrap();
        age_dir(&r.join(OLD));
        drop(CodeCache::open(&r, NEW, DEFAULT_SIZE).unwrap().unwrap());
        assert!(!r.join(OLD).exists());
        assert!(r.join(HELD).exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn lock_taken_only_when_its_own() {
        // A handle opened before an emptying marked and removed the lock, a new one made
        // there: not taken. One held by another: not taken. The file there: taken.
        let r = root("take");
        let dir = r.join(OLD);
        let path = dir.join("lock");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"").unwrap();
        let open = || {
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .unwrap()
        };
        let before = open();
        let mut remover = open();
        remover.try_lock().unwrap();
        mark(&mut remover).unwrap();
        fs::remove_file(&path).unwrap();
        drop(remover);
        fs::write(&path, b"").unwrap();
        assert!(take_lock(before, &path).unwrap().is_none());
        let holder = open();
        holder.try_lock().unwrap();
        assert!(take_lock(open(), &path).unwrap().is_none());
        drop(holder);
        assert!(take_lock(open(), &path).unwrap().is_some());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn held_lock_not_removed() {
        // A directory seen emptied long ago whose lock a session took since: left.
        let r = root("heldold");
        let dir = r.join(OLD);
        let path = dir.join("lock");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, b"").unwrap();
        aged(&path);
        let holder = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        holder.try_lock().unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        remove_emptied(&dir, lock);
        drop(holder);
        assert_eq!(fs::read(&path).unwrap(), b"");
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn store_of_old_directory_counted() {
        // A store whose directory has not changed long (its files written to since): a
        // store still, emptied for another's room, not taken for one left empty.
        let r = root("olddir");
        {
            let a = CodeCache::open(&r, OLD, 200).unwrap().unwrap();
            a.put("a.B", &"x".repeat(40), false, &[]);
            a.put("a.C", &"x".repeat(40), false, &[]);
        }
        age_dir(&r.join(OLD));
        let b = CodeCache::open(&r, NEW, 200).unwrap().unwrap();
        drop(b);
        assert!(r.join(OLD).join("lock").exists());
        assert!(!r.join(OLD).join("index.bin").exists());
        let _ = fs::remove_dir_all(&r);
    }

    fn age_dir(path: &Path) {
        let mut dir = OpenOptions::new();
        dir.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_BACKUP_SEMANTICS: a directory's handle; written to, for its time.
            dir.write(true).custom_flags(0x0200_0000);
        }
        dir.open(path)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - EMPTIED_KEPT * 2)
            .unwrap();
    }

    #[test]
    fn removable_lock() {
        // Unmarked, or marked and left: removable; marked and removed by another, a new
        // lock made there since: not (whether that one is marked and held or not).
        let r = root("removable");
        let path = r.join(OLD).join("lock");
        fs::create_dir_all(r.join(OLD)).unwrap();
        let mut held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        held.try_lock().unwrap();
        assert!(removable(&held, &path));
        held.write_all(GONE).unwrap();
        assert!(removable(&held, &path));
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"").unwrap();
        assert!(!removable(&held, &path));
        fs::remove_file(&path).unwrap();
        fs::write(&path, GONE).unwrap();
        let other = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        other.try_lock().unwrap();
        assert!(!removable(&held, &path));
        drop(other);
        drop(held);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn none_emptied_when_own_past_size() {
        // A store opened with a size it alone is past: others are left (emptying them
        // gives it no room).
        let r = root("ownpast");
        {
            let a = CodeCache::open(&r, OLD, 200).unwrap().unwrap();
            a.put("a.B", &"x".repeat(40), false, &[]);
        }
        {
            let b = CodeCache::open(&r, NEW, 200).unwrap().unwrap();
            b.put("a.B", &"y".repeat(40), false, &[]);
        }
        assert!(r.join(OLD).join("index.bin").exists());
        drop(CodeCache::open(&r, NEW, 16).unwrap().unwrap());
        assert!(r.join(OLD).join("index.bin").exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn mark_left_cleared() {
        // A lock left marked (no session removing it): the store is opened, unmarked.
        let r = root("left");
        fs::create_dir_all(r.join(OLD)).unwrap();
        fs::write(r.join(OLD).join("lock"), GONE).unwrap();
        let c = CodeCache::open(&r, OLD, DEFAULT_SIZE).unwrap().unwrap();
        drop(c);
        assert_eq!(fs::read(r.join(OLD).join("lock")).unwrap(), b"");
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn lock_marked_gone_not_held() {
        // A session's lock, marked and removed by an emptying, another made there since:
        // not the file there (the session goes without); left there: it is.
        let r = root("anew");
        let path = r.join(OLD).join("lock");
        fs::create_dir_all(r.join(OLD)).unwrap();
        let mut held = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        held.try_lock().unwrap();
        held.write_all(GONE).unwrap();
        assert!(gone(&held));
        assert!(left_gone(&held, &path));
        assert!(gone(&held));
        assert_eq!(fs::metadata(&path).unwrap().len(), GONE.len() as u64);
        fs::remove_file(&path).unwrap();
        // Another session's lock made there, marked by an emptying and held by it.
        fs::write(&path, GONE).unwrap();
        let other = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        other.try_lock().unwrap();
        assert!(!left_gone(&held, &path));
        drop(other);
        fs::write(&path, b"").unwrap();
        assert!(!left_gone(&held, &path));
        drop(held);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn emptied_lately_kept() {
        // A store made long ago, emptied now: its directory kept a while from now.
        let r = root("lately");
        {
            let c = CodeCache::open(&r, OLD, 1000).unwrap().unwrap();
            c.put("a.B", &"x".repeat(40), false, &[]);
        }
        let lock = OpenOptions::new()
            .write(true)
            .open(r.join(OLD).join("lock"))
            .unwrap();
        lock.set_modified(std::time::SystemTime::now() - EMPTIED_KEPT * 2)
            .unwrap();
        drop(lock);
        drop(CodeCache::open(&r, NEW, 16).unwrap().unwrap());
        assert!(!r.join(OLD).join("index.bin").exists());
        drop(CodeCache::open(&r, NEW, 16).unwrap().unwrap());
        assert!(r.join(OLD).join("lock").exists());
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn emptied_long_ago_removed() {
        let r = root("gone");
        let old = r.join(OLD);
        fs::create_dir_all(&old).unwrap();
        let lock = File::create(old.join("lock")).unwrap();
        lock.set_modified(std::time::SystemTime::now() - EMPTIED_KEPT * 2)
            .unwrap();
        drop(lock);
        // Emptied lately: left.
        let held = r.join(HELD);
        fs::create_dir_all(&held).unwrap();
        fs::write(held.join("lock"), b"").unwrap();
        // A session's handle of its lock, opened before: marked gone once removed.
        let early = OpenOptions::new()
            .read(true)
            .write(true)
            .open(old.join("lock"))
            .unwrap();
        let _new = CodeCache::open(&r, NEW, DEFAULT_SIZE).unwrap().unwrap();
        assert!(!old.join("lock").exists());
        assert!(gone(&early));
        drop(early);
        assert!(!old.join("lock").exists());
        assert!(held.join("lock").exists());
        drop(_new);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn half_emptied_store_emptied() {
        let r = root("half");
        {
            let c = CodeCache::open(&r, OLD, 1000).unwrap().unwrap();
            c.put("a.B", &"x".repeat(40), false, &[]);
        }
        // Its texts gone, its index left (a removal cut short): still a store, emptied.
        fs::remove_file(r.join(OLD).join("code.bin")).unwrap();
        let _new = CodeCache::open(&r, NEW, 16).unwrap().unwrap();
        assert!(!r.join(OLD).join("index.bin").exists());
        drop(_new);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn switched_off_store_gives_nothing() {
        let r = root("off");
        let c = CodeCache::open(&r, OLD, DEFAULT_SIZE).unwrap().unwrap();
        c.put("a.B", "class B {}\n", false, &[]);
        c.disable();
        assert!(c.get("a.B").is_none());
        c.put("a.C", "class C {}\n", false, &[]);
        drop(c);
        let c = CodeCache::open(&r, OLD, DEFAULT_SIZE).unwrap().unwrap();
        assert_eq!(c.found(), 1);
        drop(c);
        let _ = fs::remove_dir_all(&r);
    }

    #[test]
    fn keys() {
        let r = root("keys");
        fs::create_dir_all(&r).unwrap();
        let (a, b) = (r.join("a"), r.join("b"));
        fs::write(&a, b"one").unwrap();
        fs::write(&b, b"two").unwrap();
        let k = key(&[a.clone(), b.clone()], "o").unwrap();
        assert_eq!(k.len(), 32);
        // The same bytes under another name: another key (the name is in the code).
        let a2 = r.join("a2");
        fs::write(&a2, b"one").unwrap();
        assert_ne!(k, key(&[a2, b.clone()], "o").unwrap());
        assert_eq!(k, key(&[a.clone(), b.clone()], "o").unwrap());
        assert_ne!(k, key(&[b.clone(), a.clone()], "o").unwrap());
        assert_ne!(k, key(&[a.clone(), b.clone()], "p").unwrap());
        fs::write(&b, b"twO").unwrap();
        assert_ne!(k, key(&[a.clone(), b.clone()], "o").unwrap());
        assert!(key(&[r.join("none")], "o").is_err());
        let _ = fs::remove_dir_all(&r);
    }
}
