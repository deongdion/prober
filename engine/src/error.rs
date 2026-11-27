use std::path::PathBuf;

/// Engine result type.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Every failure the engine can report. Variants carry data, not prose.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A class whose source text grows beyond the class limit (`TextLimits`).
    #[error("generated text beyond the class limit")]
    OutputLimit,
    /// A class written when its dex had written all the text it may (64 times its size;
    /// signatures repeated at every use can be far larger than the input).
    #[error("generated text beyond what its code may produce")]
    TextBudget,
    /// An input opened to be served stopped before it was planned.
    #[error("input closed before its classes were planned")]
    NotServed,
    /// A session's worker is gone (it stopped, or a request to it was dropped).
    #[error("session closed")]
    SessionClosed,
    /// The worker thread pool could not be started.
    #[error("thread pool could not be started")]
    ThreadPool(#[source] rayon::ThreadPoolBuildError),
    /// What a search was asked to find is no pattern (empty, or a bad regular
    /// expression).
    #[error("bad search pattern: {0}")]
    Pattern(String),
    /// A class's smali could not be written (where the usual disassembler gives up:
    /// a malformed type, a try past the code).
    #[error("smali not written: {0}")]
    Disassembly(String),
    /// A failure found when the text was first written, as it was told then (a class's
    /// file given from a store of written code, see [`crate::cache`]).
    #[error("{0}")]
    Stored(String),
    /// Writing a class stopped on a bug of the engine (a panic, caught).
    #[error("writing the class stopped on an internal error")]
    Panicked,
    /// A session's worker thread could not be started.
    #[error("session thread could not be started")]
    Thread(#[source] std::io::Error),
    #[error("io error at {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("zip error in {path}")]
    Zip {
        path: PathBuf,
        #[source]
        source: zip::result::ZipError,
    },
    #[error("archive entry {entry} in {path} is too large: {size} bytes from {compressed}")]
    EntryTooLarge {
        path: PathBuf,
        entry: String,
        size: u64,
        compressed: u64,
    },
    /// The input's entries together have expanded to all it may (64 MiB plus 64 times
    /// its size); which entries are left out then depends on the order they are read.
    #[error(
        "archive entry {entry} in {path} left out: the input's entries have expanded to all the input may"
    )]
    InputExpanded { path: PathBuf, entry: String },
    #[error("no dex entries in {path}")]
    NoDex { path: PathBuf },
    #[error("invalid bundled classpath data at {offset:#x}")]
    InvalidClasspath { offset: usize },
    #[error("invalid class file: {kind:?}")]
    InvalidClassFile { kind: crate::jvm::ClassErrorKind },
    #[error("invalid dex {dex}: {kind:?} at {offset:#x}")]
    InvalidDex {
        dex: String,
        offset: usize,
        kind: DexErrorKind,
    },
}

/// Structural problems found while reading a dex file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum DexErrorKind {
    BadMagic,
    /// `endian_tag` is not the little-endian constant.
    BadEndian,
    Truncated,
    BadLeb128,
    IndexOutOfRange {
        section: Section,
        index: u32,
    },
    BadPayload,
    BadEncodedValue,
    /// A method prototype with more parameters than a method has registers (65535).
    TooManyParameters,
    /// Prototypes and classes refer to more type list entries in all than the file could
    /// plausibly hold (one large list shared by every reference).
    TypeListsTooLarge,
    /// A method body whose text grows beyond its limit; the rest of it is left out.
    BodyTooLarge,
    /// A method whose switches name far more targets than it has code (one large table
    /// shared by many switches); its body is left out.
    SwitchTargetsTooMany,
    /// A method whose try items' handler lists hold far more handlers in all than its
    /// code calls for (lists overlapping in the file): its code item is not read, and
    /// the class holding it is reported as failed.
    HandlersTooMany,
}

/// Dex id sections, used in error data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    StringIds,
    TypeIds,
    ProtoIds,
    FieldIds,
    MethodIds,
    ClassDefs,
    CallSiteIds,
    MethodHandles,
}

/// An error and its causes, as one line (`error: cause: cause`), for an app to show.
pub fn error_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut s = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        s.push_str(": ");
        s.push_str(&c.to_string());
        cause = c.source();
    }
    s
}
