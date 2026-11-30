//! Whole-program pipeline: load, plan output paths, emit classes in parallel.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use rayon::prelude::*;

mod known;

use crate::{
    Error, Result,
    codegen::fallback::{self, Ctx, Stats},
    dex::{DexFile, descriptor_to_java},
};

#[derive(Debug, Clone)]
pub struct Options {
    pub output_dir: PathBuf,
    /// Write sources into this zip (entries relative to the sources root) instead of
    /// `output_dir/sources`: one file instead of one per class.
    pub zip: Option<PathBuf>,
    /// Deflate level for `zip` (0 stores, 9 is smallest).
    pub zip_level: u32,
    /// Fill [`Report::index`] (one entry per class).
    pub index: bool,
    /// Worker threads; `None` uses all logical CPUs.
    pub threads: Option<usize>,
    /// Only write the files of these classes; empty writes all. Each entry is a class
    /// (raw `a.B$C` or output name `a.B.C`; selects the file of its top-level class),
    /// `pkg.*` (classes directly in a package) or `pkg.**` (also its subpackages).
    /// Names and file paths stay the same as in a full run.
    pub classes: Vec<String>,
    /// Write Java sources (`sources/`).
    pub sources: bool,
    /// Write resources (`resources/`): decoded manifest, binary XML and resource values,
    /// and every other non-code file of the first input that is an APK.
    pub resources: bool,
    /// Use debug info (parameter names, source lines, local variables) in method bodies.
    pub debug_info: bool,
    /// Original names from a mapping file.
    pub mapping: Option<crate::mapping::Mapping>,
    /// Readable aliases for short names.
    pub deobf: Option<crate::mapping::Deobf>,
    /// Names from Kotlin compiler output: class names in `kotlin.Metadata`, field names in
    /// data-class `toString()`.
    pub kotlin_names: bool,
    /// Method bodies as Java-like statements with `goto` (`simple` mode).
    pub simple: bool,
    /// In simple mode, a value read once written where it is read (`restructure` mode).
    pub inline: bool,
    /// Counters updated while running, for a progress display.
    pub progress: Option<std::sync::Arc<crate::progress::Progress>>,
    /// Most source text of a class and of a method body.
    pub text_limits: TextLimits,
    /// A store of the files written for the input's classes, of the key of these
    /// options (see [`written_by`]): an input served (see [`open_with`]) gives a class's
    /// file from it when it holds one, and puts there each it writes.
    pub cache: Option<std::sync::Arc<crate::cache::CodeCache>>,
}

/// The text of the options that change what is written for a class (for
/// [`crate::cache::key`]): the same for the same such options.
pub fn written_by(opts: &Options) -> String {
    let mut mapping = Vec::new();
    if let Some(m) = &opts.mapping {
        mapping.extend(m.classes.iter().map(|e| format!("c{e:?}")));
        mapping.extend(m.fields.iter().map(|e| format!("f{e:?}")));
        mapping.extend(m.methods.iter().map(|e| format!("m{e:?}")));
        mapping.extend(m.lines.iter().map(|e| format!("l{e:?}")));
        mapping.extend(m.source_files.iter().map(|e| format!("s{e:?}")));
        mapping.sort_unstable();
    }
    format!(
        "debug_info={:?} deobf={:?} kotlin_names={:?} simple={:?} inline={:?} limits={:?} mapping={}:{}",
        opts.debug_info,
        opts.deobf,
        opts.kotlin_names,
        opts.simple,
        opts.inline,
        opts.text_limits,
        opts.mapping.is_some(),
        mapping.join("\n"),
    )
}

/// Most source text one class (with its nested classes) and one method body may write;
/// `usize::MAX` for no limit. A class past its limit is reported as failed; a body past
/// its own is cut short with a comment. Text of a run is bounded besides by the size of
/// its code, whatever these are. `tidy` is the most work each round of passes tidying a
/// method's text may do (steps of their searches; `u64::MAX` for no limit): its body,
/// its finish and its restructuring each, and those of each helper written for it. Past
/// it, that text is written as before them.
#[derive(Debug, Clone, Copy)]
pub struct TextLimits {
    pub class: usize,
    pub method: usize,
    pub tidy: u64,
    /// Bytes of names each dex's code may go over looking up the members it names;
    /// None: by its text; 0: no limit (see [`crate::input::TextBudget::lookups`]).
    pub lookups: Option<u64>,
}

impl Default for TextLimits {
    /// 64 MiB a class and 16 MiB a method body: about 7 times the largest seen in real
    /// apps (9.1 MB, a generated API model class with its nested classes). 32 Mi steps
    /// of tidying a method: some 10 times the most seen (3.2 Mi).
    fn default() -> Self {
        TextLimits {
            class: 64 << 20,
            method: 16 << 20,
            tidy: 32 << 20,
            lookups: None,
        }
    }
}

/// True if `class` (a dotted top-level name) is selected by `pattern` (see
/// [`Options::classes`]); exact class names are matched separately.
fn package_match(pattern: &str, class: &str) -> bool {
    let pkg = |c: &str| {
        c.rsplit_once('.')
            .map(|(p, _)| p.to_string())
            .unwrap_or_default()
    };
    if let Some(p) = pattern.strip_suffix(".**") {
        class.strip_prefix(p).is_some_and(|r| r.starts_with('.'))
    } else if let Some(p) = pattern.strip_suffix(".*") {
        pkg(class) == p
    } else {
        false
    }
}

/// The nested classes written in one top-level class's writing, by dex, class def and
/// whether as an enum constant's body: their text (none for one not written), kept to a
/// size in all (`bytes`).
#[derive(Default)]
struct MemoTexts {
    texts: HashMap<(usize, u32, bool), Option<String>>,
    bytes: usize,
}

type Memo = std::cell::RefCell<MemoTexts>;

/// Most text a [`Memo`] keeps (one for each class being written, on each thread).
const MEMO_BYTES: usize = 16 << 20;

/// A class that could not be emitted.
#[derive(Debug)]
pub struct ClassFailure {
    pub class: String,
    pub error: Error,
}

/// Wall time per pipeline phase, in milliseconds.
#[derive(Debug, Default, Clone, Copy)]
pub struct Timings {
    pub load_ms: f64,
    pub hierarchy_ms: f64,
    /// Class and member names, generic scopes, display type tables.
    pub names_ms: f64,
    pub plan_ms: f64,
    pub emit_ms: f64,
    /// Freeing the pipeline's data after the output is complete.
    pub teardown_ms: f64,
    /// Time until the output was complete, before freeing.
    run_ms: f64,
}

#[derive(Debug, Default)]
pub struct Report {
    pub dex_files: usize,
    pub dex_names: Vec<String>,
    pub class_defs: u64,
    pub duplicate_classes: u64,
    pub renamed_classes: u64,
    /// Entries of [`Options::classes`] that matched no class.
    pub unmatched_classes: Vec<String>,
    /// Resource files written.
    pub resource_files: u64,
    pub resource_warnings: Vec<crate::res::ResWarning>,
    /// Resource files that could not be written: (path, error).
    pub resource_failures: Vec<(String, Error)>,
    pub renamed_fields: u64,
    pub renamed_methods: u64,
    pub stats: Stats,
    pub failures: Vec<ClassFailure>,
    pub warnings: Vec<crate::input::Warning>,
    /// Every written class (including nested ones), in load order.
    pub index: Vec<ClassIndex>,
    pub timings: Timings,
}

/// Where a class was written.
#[derive(Debug, Clone)]
pub struct ClassIndex {
    /// Java name as in the input, with `$`.
    pub raw: String,
    /// Name used in the output.
    pub display: String,
    /// Output file, relative to the `sources` directory.
    pub file: PathBuf,
    /// Dex file the class was loaded from.
    pub dex: String,
    /// Raw name of the top-level class it is written in; None for a top-level class.
    pub top: Option<String>,
    /// Raw names of its direct supertypes (superclass first; of the input or of the
    /// platform), for the member classes it inherits.
    pub supers: Vec<String>,
    /// A member class declared `private` (which its outer class's subclasses do not
    /// inherit).
    pub private_member: bool,
}

struct Planned {
    dex: usize,
    def: u32,
    rel_path: PathBuf,
}

impl Planned {
    /// Output name of the class, for failure reports.
    fn class_name(&self, prog: &Program) -> String {
        let dex = &prog.dexes[self.dex];
        dex.class_def(self.def)
            .ok()
            .and_then(|d| prog.types[self.dex].get(d.class as usize))
            .map(|s| s.to_string())
            .unwrap_or_default()
    }
}

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Makes one path segment valid on Windows, macOS and Linux.
fn sanitize_segment(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"/\\|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if out.is_empty() {
        out.push('_');
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_lowercase();
    if RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    if out.ends_with('.') || out.ends_with(' ') {
        out.push('_');
    }
    // File systems limit a name to 255 bytes (UTF-16 units on Windows): long names keep
    // their start and a hash of the whole name.
    const MAX_SEGMENT: usize = 200;
    if out.len() > MAX_SEGMENT {
        let hash = out.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
        });
        let ext = out
            .rfind('.')
            .filter(|&i| out.len() - i <= 16)
            .map(|i| out[i..].to_string())
            .unwrap_or_default();
        let mut cut = MAX_SEGMENT - 17 - ext.len();
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out = format!("{}_{hash:016x}{ext}", &out[..cut]);
    }
    out
}

/// Sets its flag when dropped.
struct SetOnDrop<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for SetOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// When dropped, runs pool jobs on this thread until its flag is set.
struct WaitFor<'a>(&'a std::sync::atomic::AtomicBool);

impl Drop for WaitFor<'_> {
    fn drop(&mut self) {
        while !self.0.load(std::sync::atomic::Ordering::Acquire) {
            if rayon::yield_now() != Some(rayon::Yield::Executed) {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
        }
    }
}

/// Runs the fallback pipeline over `input` and writes one `.java` file per class.
pub fn decompile_fallback(input: &[PathBuf], opts: &Options) -> Result<Report> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.threads.unwrap_or(0))
        .build()
        .map_err(Error::ThreadPool)?;
    let t = Instant::now();
    let mut report = pool.install(|| run(input, opts, &pool, None))?;
    let t_end = t.elapsed().as_secs_f64() * 1000.0;
    report.timings.teardown_ms = t_end - report.timings.run_ms;
    Ok(report)
}

/// Plans `input` as [`decompile_fallback`] does, then, instead of writing anything,
/// calls `serve` with its classes, to be written one at a time while it runs (see
/// [`Classes`]), and the report of loading and planning (its index moved to the
/// classes, filled whatever `opts.index`); returns what `serve` does. No resource is
/// written (their names are read, for code naming them), and `opts.output_dir`, `zip`
/// and `classes` are not used. `serve` runs on a worker of the
/// run's own thread pool.
pub fn open_with<R: Send>(
    input: &[PathBuf],
    opts: &Options,
    serve: impl for<'p> FnOnce(&Classes<'p>, Report) -> R + Send,
) -> Result<R> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.threads.unwrap_or(0))
        .build()
        .map_err(Error::ThreadPool)?;
    let opts = Options {
        index: true,
        resources: false,
        sources: true,
        zip: None,
        classes: Vec::new(),
        ..opts.clone()
    };
    let mut serve = Some(serve);
    let mut out = None;
    let mut each = |c: &Classes<'_>, report: Report| {
        if let Some(f) = serve.take() {
            out = Some(f(c, report));
        }
    };
    pool.install(|| run(input, &opts, &pool, Some(&mut each)))?;
    // `run` calls it once its classes are planned (an error before returns above).
    out.ok_or(Error::NotServed)
}

/// An input's classes, planned and written one at a time (see [`open_with`]). Each
/// writing is the same whatever was written before: it takes text and lookup work from
/// budgets of its own, as large as a whole run's of the class's dex.
pub struct Classes<'p> {
    prog: Program<'p>,
    index: &'p [ClassIndex],
    jvm_files: &'p [(PathBuf, String)],
    /// Of each class read from a class file (raw name), its file's place in `jvm_files`.
    jvm_of: HashMap<&'p str, usize>,
    lookups: Option<u64>,
    cache: Option<std::sync::Arc<crate::cache::CodeCache>>,
}

/// A class written by [`Classes::text`].
#[derive(Debug)]
pub struct ClassText {
    /// The text of the file of its top-level class.
    pub text: String,
    /// Nested classes left out of it, as a run reports them.
    pub failures: Vec<ClassFailure>,
    /// Its dex's lookup work ran out while it was written (see
    /// [`crate::input::Warning::LookupsOut`]).
    pub lookups_out: bool,
}

/// The smali of a class's file, by [`Classes::smali`].
#[derive(Debug, Clone, Default)]
pub struct Smali {
    pub text: String,
    /// Each class's raw name and the line (from 0) of `text` that heads it, in order (a
    /// member's name may hold a line break, so a head is known by its place, not its text).
    pub heads: Vec<(String, usize)>,
}

impl Classes<'_> {
    /// Every class (nested ones too), in load order, as [`Report::index`] lists them.
    pub fn index(&self) -> &[ClassIndex] {
        self.index
    }

    /// The file written for class `raw` (as in the input, with `$`; a nested one gives its
    /// top-level class's). None when the input has no such class.
    pub fn text(&self, raw: &str) -> Option<Result<ClassText>> {
        let mut top = raw;
        while let Some(o) = self.prog.names.outer.get(top) {
            top = o;
        }
        let Some(&(di, def)) = self.prog.first.get(top) else {
            // A class read from a class file: written when it was planned.
            let (_, text) = self.jvm_files.get(*self.jvm_of.get(raw)?)?;
            return Some(Ok(ClassText {
                text: text.clone(),
                failures: Vec::new(),
                lookups_out: false,
            }));
        };
        if let Some(s) = self.cache.as_deref().and_then(|c| c.get(top)) {
            return Some(Ok(ClassText {
                text: s.text,
                failures: s
                    .failures
                    .into_iter()
                    .map(|(class, why)| ClassFailure {
                        class,
                        error: Error::Stored(why),
                    })
                    .collect(),
                lookups_out: s.lookups_out,
            }));
        }
        let texts = dex_budgets(self.prog.dexes, self.lookups);
        let prog = Program {
            dex_texts: &texts,
            ..self.prog
        };
        let mut text = String::new();
        let mut stats = Stats::default();
        let mut failures = Vec::new();
        let r = prog.render(di, def, false, &mut text, &mut stats, &mut failures);
        let lookups_out = texts.get(di).is_some_and(|t| t.lookups().refused());
        if let (Some(c), Ok(())) = (self.cache.as_deref(), &r) {
            let why: Vec<(String, String)> = failures
                .iter()
                .map(|f| (f.class.clone(), crate::error_chain(&f.error)))
                .collect();
            c.put(top, &text, lookups_out, &why);
        }
        Some(r.map(|()| ClassText {
            text,
            failures,
            lookups_out,
        }))
    }

    /// The smali of the file of class `raw` (as in the input, with `$`), as the
    /// reference's smali view shows it: its top-level class, then each class written in
    /// it (in each class, those nested in it in load order, each followed by its own),
    /// each after a `###### Class <name> (<raw name>)` line, a blank line between two.
    /// None when the input has no such class or it was read from a class file.
    pub fn smali(&self, raw: &str) -> Option<Smali> {
        let mut top = raw;
        while let Some(o) = self.prog.names.outer.get(top) {
            top = o;
        }
        let &first = self.prog.first.get(top)?;
        let mut out = String::new();
        let mut heads = Vec::new();
        // Lines ended in `out` before byte `counted`.
        let (mut lines, mut counted) = (0, 0);
        let mut todo = vec![first];
        let mut seen = HashSet::new();
        while let Some((di, def)) = todo.pop() {
            if !seen.insert((di, def)) {
                continue;
            }
            let Some(dex) = self.prog.dexes.get(di) else {
                continue;
            };
            let name = dex
                .class_def(def)
                .ok()
                .and_then(|d| self.prog.orig_types.get(di)?.get(d.class as usize))
                .map_or("", |s| &**s);
            if !out.is_empty() {
                out.push('\n');
            }
            lines += out
                .get(counted..)
                .map_or(0, |s| s.bytes().filter(|&b| b == b'\n').count());
            counted = out.len();
            heads.push((name.to_string(), lines));
            out.push_str("###### Class ");
            out.push_str(&self.prog.names.display(name));
            out.push_str(" (");
            out.push_str(name);
            out.push_str(")\n");
            out.push_str(&crate::smali::class(dex, def));
            if let Some(nested) = self.prog.inner.get(name) {
                todo.extend(nested.iter().rev());
            }
        }
        Some(Smali { text: out, heads })
    }

    /// The places of `text`, the file written for class `raw` (as [`Classes::text`]
    /// gives it), that name a class, field or method (see [`crate::meta`]).
    pub fn meta(&self, raw: &str, text: &str) -> crate::meta::Meta {
        let mut top = raw;
        while let Some(o) = self.prog.names.outer.get(top) {
            top = o;
        }
        let known = self.prog.known(top);
        let names = self.prog.names;
        let platform = self.prog.hierarchy.platform();
        // A class of the input, or of the platform (its nested ones' `$` written as `.`).
        let named = |whole: &str| {
            if let Some(raw) = names.app_raw(whole) {
                return Some(raw.to_string());
            }
            if names.is_app(whole) {
                return Some(whole.to_string());
            }
            let mut raw = whole.to_string();
            loop {
                if platform.get(&raw).is_some() {
                    return Some(raw);
                }
                let dot = raw.rfind('.')?;
                raw.replace_range(dot..=dot, "$");
            }
        };
        // A class, or one of its supertypes (as far as the hierarchy is walked); not
        // known when one of them is not, or the walk stopped.
        let hierarchy = &self.prog.hierarchy;
        let under = |sub: &str, sup: &str| {
            if sub == sup || hierarchy.is_subtype_up(sub, sup) {
                Some(true)
            } else if hierarchy.may_extend(sub, sup) {
                None
            } else {
                Some(false)
            }
        };
        crate::meta::marks(text, &known, &named, &under)
    }

    /// [`Classes::smali`], a panic caught and given as [`Error::Panicked`].
    pub fn smali_caught(&self, raw: &str) -> Option<Result<Smali>> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.smali(raw)))
            .map_or(Some(Err(Error::Panicked)), |r| r.map(Ok))
    }

    /// [`Classes::text`], a panic in writing caught and given as [`Error::Panicked`] (a
    /// session answering many requests goes on after one class's bug).
    pub fn text_caught(&self, raw: &str) -> Option<Result<ClassText>> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.text(raw))).unwrap_or_else(
            |_| {
                // What a class's writing keeps on its thread (its work left), put back;
                // the rest is made anew for each class.
                crate::codegen::fallback::reset_after_panic();
                Some(Err(Error::Panicked))
            },
        )
    }

    /// Searches the files of all top-level classes, written one by one as by
    /// [`Classes::text`] (on the run's threads; none kept), in the order of their paths:
    /// gives `hit` each place found, in that order, up to `q.limit`. Stops early when
    /// `progress.cancel` is set. The hits are the same whatever the threads do.
    pub fn search(
        &self,
        q: &crate::search::Query,
        progress: &crate::search::Progress,
        hit: &mut dyn FnMut(crate::search::Hit),
    ) -> Result<crate::search::Searched> {
        use std::sync::atomic::Ordering::Relaxed;
        // Classes written at once: enough for the threads, few enough to stop soon.
        const BATCH: usize = 256;
        let re = crate::search::matcher(q)?;
        let mut tops: Vec<&ClassIndex> = self.index.iter().filter(|c| c.top.is_none()).collect();
        tops.sort_by(|a, b| a.file.cmp(&b.file));
        progress.total.store(tops.len(), Relaxed);
        let mut out = crate::search::Searched::default();
        for batch in tops.chunks(BATCH) {
            if progress.cancel.load(Relaxed) || out.hits >= q.limit {
                out.stopped = true;
                break;
            }
            let most = q.limit - out.hits;
            // Per class: None when skipped (cancelled), Some(None) when it could not be
            // written.
            let found: Vec<Option<Option<Vec<crate::search::Hit>>>> = batch
                .par_iter()
                .map(|c| {
                    if progress.cancel.load(Relaxed) {
                        return None;
                    }
                    // A class that stops on a bug is one that could not be written.
                    let r = match self.text_caught(&c.raw) {
                        Some(Ok(t)) => Some(crate::search::find_in(&t.text, &re, &c.raw, most)),
                        _ => None,
                    };
                    progress.done.fetch_add(1, Relaxed);
                    Some(r)
                })
                .collect();
            for f in found.into_iter().flatten() {
                out.classes += 1;
                let Some(hits) = f else {
                    out.failed += 1;
                    continue;
                };
                for h in hits {
                    // Cancelled: no more hits given, even of the classes written.
                    if out.hits >= q.limit || progress.cancel.load(Relaxed) {
                        out.stopped = true;
                        break;
                    }
                    out.hits += 1;
                    progress.hits.store(out.hits, Relaxed);
                    hit(h);
                }
            }
        }
        if progress.cancel.load(Relaxed) {
            out.stopped = true;
        }
        Ok(out)
    }
}

/// Size counted for a budget: at most 16 times the input bytes it took, so zeros padded
/// onto a compressed dex add nothing (real dex and class files compress to no less than
/// 0.15 of their size).
fn counted(size: u64, weight: u64) -> u64 {
    size.min(weight.saturating_mul(16))
}

/// The text budget of each of `dexes`: 16 KiB plus 64 times its size (real dex files
/// write at most 8.2 times their size; the smallest, under 2 KB, under 3 KB). No budget
/// is shared, so a dex cannot take what another's classes need; but sub-dexes of one v41
/// container share one, as each reads the whole container.
fn dex_budgets(
    dexes: &[DexFile],
    lookups: Option<u64>,
) -> Vec<std::sync::Arc<crate::input::TextBudget>> {
    let mut texts: Vec<std::sync::Arc<crate::input::TextBudget>> = Vec::with_capacity(dexes.len());
    for (i, d) in dexes.iter().enumerate() {
        let shared = i
            .checked_sub(1)
            .filter(|&p| dexes.get(p).is_some_and(|p| p.same_file(d)))
            .and_then(|p| texts.get(p).cloned());
        texts.push(shared.unwrap_or_else(|| {
            std::sync::Arc::new(crate::input::TextBudget::new(
                16 << 10,
                counted(d.byte_len() as u64, d.weight()),
                lookups,
            ))
        }));
    }
    texts
}

/// First definition of a class: dex index and class_def index.
type ClassRef = (usize, u32);

/// What [`open_with`] serves an input's classes to.
type Serve<'s> = dyn for<'p> FnMut(&Classes<'p>, Report) + 's;

fn run(
    input: &[PathBuf],
    opts: &Options,
    pool: &rayon::ThreadPool,
    serve: Option<&mut Serve<'_>>,
) -> Result<Report> {
    let mut report = Report::default();
    // Served classes name resources as written ones do (`R.type.name` comments), so
    // their table is read, though no resource is written.
    let read_resources = opts.resources || serve.is_some();
    let t0 = Instant::now();
    let (loaded, resources) = rayon::join(
        || {
            if opts.sources {
                crate::input::load_all(input)
            } else {
                Ok(crate::input::Loaded::default())
            }
        },
        || -> Result<Option<crate::res::Resources>> {
            if !read_resources {
                return Ok(None);
            }
            for path in input {
                if let Some(r) = crate::res::Resources::open(path, &sanitize_segment)? {
                    return Ok(Some(r));
                }
            }
            Ok(None)
        },
    );
    let mut loaded = loaded?;
    let mut resources = resources?;
    let res_names = resources.as_ref().map(|r| std::sync::Arc::clone(&r.names));
    if let Some(res) = &mut resources {
        report.resource_warnings = std::mem::take(&mut res.warnings);
    }
    let zip_out = match &opts.zip {
        Some(z) => Some(crate::zipout::ZipOut::create(z)?),
        None => None,
    };
    // Set when the resources job ends (also by an error or a panic); see `WaitFor`.
    let res_done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        // Resources are written on their own thread (first in the zip) while code is planned;
        // afterwards only their names are kept, for `R.type.name` comments in code, so the
        // table, values text and mapped archive are freed before classes are rendered.
        let res_done = &res_done;
        let res_task = scope.spawn(move || {
            let _done = SetOnDrop(res_done);
            pool.install(|| -> Result<(Option<crate::zipout::ZipOut>, Report, f64)> {
                let t = Instant::now();
                let mut part = Report::default();
                let mut zip_out = zip_out;
                let progress = opts.progress.as_deref();
                if let Some(res) = resources.as_ref().filter(|_| opts.resources) {
                    if let Some(p) = progress {
                        p.add_total(res.len() as u64);
                    }
                    match &mut zip_out {
                        Some(out) => {
                            write_resources_zip(out, res, opts.zip_level, &mut part, progress)?
                        }
                        None => emit_resources_dir(
                            res,
                            &opts.output_dir.join("resources"),
                            &mut part,
                            progress,
                        )?,
                    }
                }
                drop(resources);
                Ok((zip_out, part, t.elapsed().as_secs_f64() * 1000.0))
            })
        });
        // An early return (an error) must not block this pool thread on the scope's join
        // while the resources job waits in the pool's queue.
        let _wait = WaitFor(res_done);
        let join_resources = |report: &mut Report| -> Result<(Option<crate::zipout::ZipOut>, f64)> {
            // This thread is a worker of `pool`, and the resources job waits in the pool's
            // queue: keep running pool jobs while waiting (with one thread, this thread is
            // the only one that can run it).
            while !res_task.is_finished() {
                if rayon::yield_now() != Some(rayon::Yield::Executed) {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
            }
            let (out, part, ms) = res_task
                .join()
                .unwrap_or_else(|e| std::panic::resume_unwind(e))?;
            report.resource_files = part.resource_files;
            report.resource_failures = part.resource_failures;
            Ok((out, ms))
        };
        if !opts.sources {
            if let Some(p) = &opts.progress {
                p.set_stage(crate::progress::Stage::Write);
            }
            let (zip_out, resources_ms) = join_resources(&mut report)?;
            if let Some(out) = zip_out {
                out.finish()?;
            }
            report.timings.emit_ms = resources_ms;
            report.timings.run_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return Ok(report);
        }
        let class_files = std::mem::take(&mut loaded.classes);
        let class_weight = loaded.class_weight;
        report.warnings = loaded.warnings;
        let dexes = loaded.dexes;
        report.dex_names = dexes.iter().map(|d| d.name().to_string()).collect();
        report.dex_files = dexes.len();

        // Raw Java names (with `$`) for every type id, per dex.
        let orig_types: Vec<Vec<Box<str>>> = dexes
            .par_iter()
            .map(|dex| {
                (0..dex.type_count())
                    .map(|i| match dex.type_descriptor(i) {
                        Ok(d) => descriptor_to_java(&d).into_owned().into_boxed_str(),
                        Err(_) => format!("type@{i}").into_boxed_str(),
                    })
                    .collect()
            })
            .collect();

        // App classes in load order; the first definition wins.
        let mut first: HashMap<&str, ClassRef> = HashMap::new();
        let mut order: Vec<&str> = Vec::new();
        for (di, dex) in dexes.iter().enumerate() {
            for d in 0..dex.class_def_count() {
                report.class_defs += 1;
                match dex.class_def(d) {
                    Ok(def) => {
                        let Some(n) = orig_types[di].get(def.class as usize) else {
                            continue;
                        };
                        if first.contains_key(&**n) {
                            report.duplicate_classes += 1;
                        } else {
                            first.insert(n, (di, d));
                            order.push(n);
                        }
                    }
                    Err(error) => report.failures.push(ClassFailure {
                        class: format!("{}#{d}", dex.name()),
                        error,
                    }),
                }
            }
        }
        report.timings.load_ms = t0.elapsed().as_secs_f64() * 1000.0;
        if let Some(p) = &opts.progress {
            p.set_stage(crate::progress::Stage::Plan);
        }

        let clsp = std::sync::Arc::new(crate::clsp::Classpath::core()?);
        let th = Instant::now();
        let first_list: Vec<(&str, usize, u32)> =
            order.iter().map(|&r| (r, first[r].0, first[r].1)).collect();
        // Member names need neither the hierarchy nor class names: plan them alongside.
        // Method names declared by the platform: `deobf` must not rename possible overrides.
        // Kotlin names: (class alias, recovered fields) per class.
        type FieldKey = (String, String, String);
        let (kotlin_classes, kotlin_fields): (HashMap<&str, String>, HashMap<FieldKey, String>) =
            if opts.kotlin_names {
                type Found<'s> = (&'s str, Option<String>, Vec<FieldKey>);
                let found: Vec<Found> = first_list
                    .par_iter()
                    .map(|&(raw, di, d)| {
                        let alias = crate::kotlin::class_alias(&dexes[di], &orig_types[di], d, raw)
                            .filter(|a| !first.contains_key(a.as_str()));
                        (
                            raw,
                            alias,
                            crate::kotlin::tostring_fields(&dexes[di], &orig_types[di], d),
                        )
                    })
                    .collect();
                let mut classes = HashMap::new();
                let mut fields = HashMap::new();
                for (raw, alias, fs) in found {
                    if let Some(a) = alias {
                        classes.insert(raw, a);
                    }
                    for (name, ty, alias) in fs {
                        fields.insert((raw.to_string(), name, ty), alias);
                    }
                }
                (classes, fields)
            } else {
                (HashMap::new(), HashMap::new())
            };
        // Simple mode names an obfuscated enum's constants as they are made, so that they
        // can be written as its constant list.
        let enum_names: HashMap<FieldKey, String> = if opts.simple {
            first_list
                .par_iter()
                .flat_map_iter(|&(raw, di, d)| {
                    let found = match (dexes.get(di), orig_types.get(di)) {
                        (Some(dex), Some(types)) => fallback::enums::constant_names(dex, types, d),
                        _ => Vec::new(),
                    };
                    found
                        .into_iter()
                        .map(move |(n, t, alias)| ((raw.to_string(), n, t), alias))
                })
                .collect()
        } else {
            HashMap::new()
        };
        let hints = crate::members::Hints {
            mapping: opts.mapping.as_ref(),
            deobf: opts.deobf,
            library: Some(&clsp),
            recovered_fields: (!kotlin_fields.is_empty()).then_some(&kotlin_fields),
            enum_names: (!enum_names.is_empty()).then_some(&enum_names),
        };
        let ((hierarchy, hierarchy_ms), members) = rayon::join(
            || {
                let h = crate::hierarchy::Hierarchy::build(
                    &dexes,
                    &orig_types,
                    clsp.clone(),
                    opts.simple,
                );
                (h, th.elapsed().as_secs_f64() * 1000.0)
            },
            || crate::members::MemberNames::plan_with(&dexes, &orig_types, &first_list, hints),
        );
        report.timings.hierarchy_ms = hierarchy_ms;

        let source_names: HashMap<&str, String> = order
            .par_iter()
            .filter(|r| r.contains('$'))
            .filter_map(|&r| {
                let (di, d) = first[r];
                Some((
                    r,
                    fallback::inner_class_name(&dexes[di], &orig_types[di], d)?,
                ))
            })
            .collect();
        let names = crate::rename::ClassNames::plan_full(
            order.iter().copied(),
            |c, m| hierarchy.has_method_named(c, m),
            |c| source_names.get(c).cloned(),
            |c| {
                opts.mapping
                    .as_ref()
                    .and_then(|m| m.classes.get(c).cloned())
                    .or_else(|| kotlin_classes.get(c).cloned())
            },
            opts.deobf,
        );
        report.renamed_classes = names.renamed.len() as u64;
        // Type parameters of every generic app class, for the scope of nested classes.
        // Type parameters of generic app classes and of the methods enclosing local classes,
        // for the scope of nested declarations.
        let class_tparams: HashMap<&str, Vec<crate::signature::TypeParam>> = first_list
            .par_iter()
            .filter_map(|&(raw, di, d)| {
                let s = fallback::class_signature(&dexes[di], &orig_types[di], d)?;
                let cs = crate::signature::parse_class(&s).ok()?;
                (!cs.params.is_empty()).then_some((raw, cs.params))
            })
            .collect();
        let method_tparams: HashMap<&str, Vec<crate::signature::TypeParam>> = first_list
            .par_iter()
            .filter(|(raw, _, _)| raw.contains('$'))
            .filter_map(|&(raw, di, d)| {
                let dex = &dexes[di];
                let m = fallback::enclosing_method(dex, &orig_types[di], d)?;
                let owner = orig_types[di].get(dex.method(m).ok()?.class as usize)?;
                // The method index is only meaningful in the dex that holds the owner's definition.
                let &(odi, odef) = first.get(&**owner)?;
                if odi != di {
                    return None;
                }
                let s = fallback::method_signature(dex, &orig_types[di], odef, m)?;
                let ms = crate::signature::parse_method(&s).ok()?;
                (!ms.params.is_empty()).then_some((raw, ms.params))
            })
            .collect();
        // Superclasses written without the type arguments their interfaces need (simple
        // mode, see `signature::generic_super`).
        let generic_supers: HashMap<Box<str>, crate::signature::Type> = if opts.simple {
            let sig_of = |r: &str| {
                let &(di, d) = first.get(r)?;
                let s = fallback::class_signature(dexes.get(di)?, orig_types.get(di)?, d)?;
                crate::signature::parse_class(&s).ok()
            };
            first_list
                .par_iter()
                .filter_map(|&(raw, _, _)| {
                    let cs = sig_of(raw)?;
                    let t = crate::signature::generic_super(&cs, &sig_of)?;
                    Some((Box::from(raw), t))
                })
                .collect()
        } else {
            HashMap::new()
        };
        // Members Java types by their generic signature (restructure mode).
        let generic_members: std::collections::HashSet<Box<str>> = if opts.inline {
            dexes
                .par_iter()
                .zip(orig_types.par_iter())
                .flat_map_iter(|(d, t)| fallback::generic_members(d, t))
                .collect()
        } else {
            std::collections::HashSet::new()
        };
        // The kinds of declaration app annotation types apply to (simple mode).
        // The first definition of a type wins, as for classes.
        let mut annotation_targets: HashMap<Box<str>, Box<[Box<str>]>> = HashMap::new();
        if opts.simple {
            let all: Vec<Vec<fallback::AnnotationTargets>> = dexes
                .par_iter()
                .zip(orig_types.par_iter())
                .map(|(d, t)| fallback::annotation_targets(d, t))
                .collect();
            for (k, v) in all.into_iter().flatten() {
                annotation_targets.entry(k).or_insert(v);
            }
        }
        // Methods' parameters a cast `null` does not fit (restructure mode).
        let var_params: std::collections::HashMap<Box<str>, crate::clsp::ParamVars> = if opts.inline
        {
            dexes
                .par_iter()
                .zip(orig_types.par_iter())
                .flat_map_iter(|(d, t)| fallback::var_params(d, t))
                .collect()
        } else {
            std::collections::HashMap::new()
        };
        // Enums other classes rely on in a way their constant list would break (simple
        // mode, see `enums::shared`).
        let shared_enums: std::collections::HashSet<Box<str>> = if opts.simple {
            let flags_super = |di: usize, d: u32| -> Option<(u32, &str)> {
                let def = dexes.get(di)?.class_def(d).ok()?;
                let sup = orig_types.get(di)?.get(def.superclass as usize)?;
                Some((def.access_flags, &**sup))
            };
            let enums: std::collections::HashSet<&str> = first_list
                .iter()
                .filter(|&&(_, di, d)| {
                    flags_super(di, d).is_some_and(|(f, s)| {
                        f & crate::codegen::flags::ENUM != 0 && s == "java.lang.Enum"
                    })
                })
                .map(|&(raw, _, _)| raw)
                .collect();
            let bodies: HashMap<&str, &str> = first_list
                .iter()
                .filter_map(|&(raw, di, d)| {
                    let (f, s) = flags_super(di, d)?;
                    let e = enums.get(s)?;
                    (f & crate::codegen::flags::ENUM != 0).then_some((raw, *e))
                })
                .collect();
            if bodies.is_empty() && enums.is_empty() {
                Default::default()
            } else {
                first_list
                    .par_iter()
                    .filter_map(|&(_, di, d)| {
                        Some(fallback::enums::shared(
                            dexes.get(di)?,
                            orig_types.get(di)?,
                            d,
                            &enums,
                            &bodies,
                        ))
                    })
                    .reduce(Default::default, |mut a, b| {
                        a.extend(b);
                        a
                    })
                    .into_iter()
                    .map(String::into_boxed_str)
                    .collect()
            }
        } else {
            Default::default()
        };
        // Inner classes written with their outer instance implicit (simple mode): those of
        // the shape `outer::candidate` takes whose field no other class uses.
        let outer_this: HashMap<Box<str>, fallback::outer::OuterThis> = if opts.simple {
            let found: HashMap<&str, fallback::outer::OuterThis> = first_list
                .par_iter()
                .filter_map(|&(raw, di, d)| {
                    let o = names.outer.get(raw)?;
                    let &(odi, odef) = first.get(&**o)?;
                    let oflags = dexes.get(odi)?.class_def(odef).ok()?.access_flags;
                    fallback::outer::candidate(
                        dexes.get(di)?,
                        orig_types.get(di)?,
                        d,
                        raw,
                        o,
                        oflags,
                    )
                    .map(|c| (raw, c))
                })
                .collect();
            let supers: HashMap<&str, &str> = first_list
                .iter()
                .filter_map(|&(raw, di, d)| {
                    let def = dexes.get(di)?.class_def(d).ok()?;
                    Some((raw, &**orig_types.get(di)?.get(def.superclass as usize)?))
                })
                .collect();
            // Instance fields of each class named as some candidate's field is.
            let field_names: std::collections::HashSet<&str> =
                found.values().map(|o| &*o.field).collect();
            let declares: HashMap<&str, Vec<(String, String)>> = first_list
                .iter()
                .filter_map(|&(raw, di, d)| {
                    let dex = dexes.get(di)?;
                    let data = dex.class_data(dex.class_def(d).ok()?.class_data_off).ok()?;
                    let types = orig_types.get(di)?;
                    let v: Vec<(String, String)> = data
                        .instance_fields
                        .iter()
                        .filter_map(|f| {
                            let fid = dex.field(f.field).ok()?;
                            let n = dex.string(fid.name).ok()?;
                            let t = types.get(fid.type_ as usize)?;
                            field_names
                                .contains(&*n)
                                .then(|| (n.into_owned(), t.to_string()))
                        })
                        .collect();
                    (!v.is_empty()).then_some((raw, v))
                })
                .collect();
            let bad: std::collections::HashSet<&str> = if found.is_empty() {
                Default::default()
            } else {
                first_list
                    .par_iter()
                    .filter_map(|&(_, di, d)| {
                        Some(fallback::outer::used_elsewhere(
                            &found,
                            &supers,
                            &declares,
                            dexes.get(di)?,
                            orig_types.get(di)?,
                            d,
                        ))
                    })
                    .reduce(Default::default, |mut a, b| {
                        a.extend(b);
                        a
                    })
            };
            found
                .into_iter()
                .filter(|(k, _)| !bad.contains(k))
                .map(|(k, mut v)| {
                    v.generic = class_tparams.contains_key(k);
                    (k.into(), v)
                })
                .collect()
        } else {
            HashMap::new()
        };
        // Classes written nested by their name alone (no InnerClass) that must be written
        // static: made where no instance of the class they are written in is at hand (a
        // static method, or a class not within it by a chain of classes each holding its
        // outer instance or being a subclass of it), or in a generic class (whose inner
        // classes' types take its type arguments). Only those not naming in generic
        // signatures type variables they do not declare (nor classes within them): the
        // outer class's, which a static class cannot; written as declared, as before.
        // Static is the safe side for the others: they take no outer instance and name
        // none of its type variables.
        let bare_static: std::collections::HashSet<Box<str>> = {
            const STATIC: u32 = 0x8;
            // Java's implicitly static kinds too: interface (0x200), annotation (0x2000),
            // enum (0x4000).
            const NO_OUTER: u32 = STATIC | 0x200 | 0x2000 | 0x4000;
            let bare: HashMap<&str, &str> = first_list
                .iter()
                .filter_map(|&(raw, _, _)| {
                    let o = names.outer.get(raw)?;
                    (hierarchy.access(raw).is_some_and(|(_, member)| !member)
                        && !outer_this.contains_key(raw))
                    .then_some((raw, &**o))
                })
                .collect();
            if bare.is_empty() {
                Default::default()
            } else {
                let made: Vec<(&str, Vec<(&str, bool)>)> = first_list
                    .par_iter()
                    .filter_map(|&(raw, di, d)| {
                        let v =
                            fallback::outer::made_by(&bare, dexes.get(di)?, orig_types.get(di)?, d);
                        (!v.is_empty()).then_some((raw, v))
                    })
                    .collect();
                // Member classes (InnerClass) holding their outer instance.
                let holds: std::collections::HashSet<&str> = first_list
                    .par_iter()
                    .filter_map(|&(raw, di, d)| {
                        let o = names.outer.get(raw)?;
                        (hierarchy
                            .access(raw)
                            .is_some_and(|(f, member)| member && f & STATIC == 0)
                            && fallback::outer::holds_outer(
                                dexes.get(di)?,
                                orig_types.get(di)?,
                                d,
                                o,
                            ))
                        .then_some(raw)
                    })
                    .collect();
                // Classes naming in a generic signature a type variable they do not declare,
                // or that a generic signature names after a parameterized class
                // (`Outer<T>.Inner`), or written around one of those.
                let qualified: std::collections::HashSet<String> = first_list
                    .par_iter()
                    .filter_map(|&(_, di, d)| {
                        Some(fallback::outer::qualified_inners(
                            dexes.get(di)?,
                            orig_types.get(di)?,
                            d,
                        ))
                    })
                    .flatten()
                    .collect();
                let mut signed: std::collections::HashSet<&str> = std::collections::HashSet::new();
                for &(raw, di, d) in &first_list {
                    if !qualified.contains(raw)
                        && !dexes
                            .get(di)
                            .zip(orig_types.get(di))
                            .is_some_and(|(x, t)| fallback::outer::names_outer_vars(x, t, d))
                    {
                        continue;
                    }
                    let mut c = raw;
                    for _ in 0..64 {
                        if !signed.insert(c) {
                            break;
                        }
                        match names.outer.get(c) {
                            Some(o) => c = o,
                            None => break,
                        }
                    }
                }
                let mut st: std::collections::HashSet<&str> = bare
                    .iter()
                    .filter(|&(k, o)| class_tparams.contains_key(*o) && !signed.contains(*k))
                    .map(|(k, _)| *k)
                    .collect();
                // Whether an instance of `p`'s outer classes up to `o` is at hand in an
                // instance method of `p`.
                let reaches = |me: &str, o: &str, st: &std::collections::HashSet<&str>| {
                    let mut p = me;
                    for _ in 0..64 {
                        if p == o || hierarchy.extends(p, o) == Some(true) {
                            return true;
                        }
                        let has = match hierarchy.access(p) {
                            Some((f, true)) => f & STATIC == 0 && holds.contains(p),
                            Some((f, false)) => {
                                f & NO_OUTER == 0
                                    && !st.contains(p)
                                    && (bare.contains_key(p) || outer_this.contains_key(p))
                            }
                            None => false,
                        };
                        match names.outer.get(p) {
                            Some(q) if has => p = q,
                            _ => return false,
                        }
                    }
                    false
                };
                // Until no class turns static (each turning one may leave another without
                // an outer instance).
                loop {
                    let mut turned = Vec::new();
                    for (me, v) in &made {
                        for &(x, from_static) in v {
                            if !st.contains(x)
                                && !signed.contains(x)
                                && bare
                                    .get(x)
                                    .is_some_and(|o| from_static || !reaches(me, o, &st))
                            {
                                turned.push(x);
                            }
                        }
                    }
                    if turned.is_empty() {
                        break;
                    }
                    st.extend(turned);
                }
                st.into_iter().map(Box::from).collect()
            }
        };
        report.renamed_fields = members.renamed_fields;
        report.renamed_methods = members.renamed_methods;
        let types: Vec<Vec<Box<str>>> = orig_types
            .par_iter()
            .map(|list| {
                list.iter()
                    .map(|n| names.display(n).into_owned().into_boxed_str())
                    .collect()
            })
            .collect();

        // Plan: top-level classes get files with unique case-insensitive paths; inner classes
        // are written inside their outer class, in load order.
        report.timings.names_ms = th.elapsed().as_secs_f64() * 1000.0 - hierarchy_ms;
        let t1 = Instant::now();
        let mut inner: HashMap<&str, Vec<ClassRef>> = HashMap::new();
        let mut planned = Vec::new();
        // Paths taken (case-insensitively), and where each one's suffixes left off: a
        // suffixed name is itself checked, as another class's own name may be it.
        let mut used_paths: HashSet<String> = HashSet::new();
        let mut suffixes = crate::rename::Suffixes::default();
        let mut planned_raw: Vec<Option<(&str, usize)>> = Vec::with_capacity(order.len());
        for &raw in &order {
            if let Some(outer) = names.outer.get(raw) {
                inner.entry(&**outer).or_default().push(first[raw]);
                planned_raw.push(None);
                continue;
            }
            planned_raw.push(Some((raw, planned.len())));
            let class = names.display(raw).into_owned();
            let mut rel = PathBuf::new();
            let mut parts = class.split('.').peekable();
            while let Some(p) = parts.next() {
                let seg = sanitize_segment(p);
                if parts.peek().is_some() {
                    rel.push(seg);
                } else {
                    let java = |n: u64| {
                        let file = if n == 0 {
                            format!("{seg}.java")
                        } else {
                            format!("{seg}_{n}.java")
                        };
                        let key = crate::rename::fold(&rel.join(&file).to_string_lossy());
                        (file, key)
                    };
                    let (mut file, mut key) = java(0);
                    if used_paths.contains(&key) {
                        let n = suffixes.first_free(&key, |n| used_paths.contains(&java(n).1));
                        (file, key) = java(n);
                    }
                    used_paths.insert(key);
                    rel.push(file);
                }
            }
            let (dex, def) = first[raw];
            planned.push(Planned {
                dex,
                def,
                rel_path: rel,
            });
        }
        drop(used_paths);
        if opts.index {
            let file_of: HashMap<&str, &Path> = order
                .iter()
                .zip(&planned_raw)
                .filter_map(|(_, r)| r.map(|(raw, i)| (raw, planned[i].rel_path.as_path())))
                .collect();
            for &raw in &order {
                let mut top = raw;
                while let Some(o) = names.outer.get(top) {
                    top = o;
                }
                let (di, _) = first[raw];
                report.index.push(ClassIndex {
                    raw: raw.to_string(),
                    display: names.display(raw).into_owned(),
                    file: file_of
                        .get(top)
                        .map(|p| p.to_path_buf())
                        .unwrap_or_default(),
                    dex: dexes[di].name().to_string(),
                    top: (top != raw).then(|| top.to_string()),
                    supers: hierarchy
                        .parents(raw)
                        .map(|p| p.iter().map(|s| s.to_string()).collect())
                        .unwrap_or_default(),
                    private_member: hierarchy.access(raw).is_some_and(|(flags, member)| {
                        member && flags & crate::codegen::flags::PRIVATE != 0
                    }),
                });
            }
        }
        if !opts.classes.is_empty() {
            let top = |raw: &str| -> String {
                let mut t = raw;
                while let Some(o) = names.outer.get(t) {
                    t = o;
                }
                t.to_string()
            };
            let mut keep: HashSet<String> = HashSet::new();
            for pat in &opts.classes {
                for &raw in &order {
                    let display = names.display(raw);
                    if raw == pat
                        || *display == **pat
                        || package_match(pat, raw)
                        || package_match(pat, &display)
                    {
                        keep.insert(top(raw));
                    }
                }
            }
            let wanted: HashSet<usize> = planned_raw
                .iter()
                .flatten()
                .filter(|(raw, _)| keep.contains(*raw))
                .map(|&(_, i)| i)
                .collect();
            report.unmatched_classes = opts
                .classes
                .iter()
                .filter(|pat| {
                    !order.iter().any(|&raw| {
                        raw == pat.as_str()
                            || names.display(raw) == pat.as_str()
                            || package_match(pat, raw)
                            || package_match(pat, &names.display(raw))
                    })
                })
                .cloned()
                .collect();
            let mut k = 0;
            planned.retain(|_| {
                k += 1;
                wanted.contains(&(k - 1))
            });
            // The index lists written classes only.
            let files: HashSet<&Path> = planned.iter().map(|p| p.rel_path.as_path()).collect();
            report.index.retain(|c| files.contains(c.file.as_path()));
        }
        // Java class files: one file per top-level class not already defined in dex.
        let mut jvm_files: Vec<(PathBuf, String)> = Vec::new();
        // Source text: each dex's own (see `dex_budgets`), all class files together 4 MiB
        // plus 64 times theirs.
        use crate::input::TextBudget;
        let dex_texts = dex_budgets(&dexes, opts.text_limits.lookups);
        if opts.sources && !class_files.is_empty() {
            let class_bytes: u64 = class_files.iter().map(|(_, b)| b.len() as u64).sum();
            let texts = TextBudget::new(
                4 << 20,
                counted(class_bytes, class_weight),
                opts.text_limits.lookups,
            );
            let (files, failed) = crate::jvm::render_all(&class_files, &texts, opts.text_limits);
            let taken: HashSet<String> = planned
                .iter()
                .map(|p| crate::rename::fold(&p.rel_path.to_string_lossy()))
                .collect();
            let mut used: HashSet<String> = HashSet::new();
            let mut suffixes = crate::rename::Suffixes::default();
            // `--class` patterns that match a class file: its top-level class or a class
            // nested in it, by name or package (as for dex classes).
            let jvm_match = |pat: &str, f: &crate::jvm::RenderedFile| {
                std::iter::once(&f.name)
                    .chain(f.nested.iter().map(|n| &n.name))
                    .any(|n| {
                        let display = n.replace('$', ".");
                        pat == n
                            || pat == display
                            || package_match(pat, n)
                            || package_match(pat, &display)
                    })
            };
            for f in files {
                let crate::jvm::RenderedFile {
                    name,
                    nested,
                    supers,
                    text,
                } = &f;
                let (name, text) = (name.clone(), text.clone());
                if first.contains_key(name.as_str()) {
                    report.duplicate_classes += 1;
                    continue;
                }
                if !opts.classes.is_empty() {
                    if !opts.classes.iter().any(|p| jvm_match(p, &f)) {
                        continue;
                    }
                    report.unmatched_classes.retain(|p| !jvm_match(p, &f));
                }
                let mut rel = PathBuf::new();
                let parts: Vec<&str> = name.split('.').collect();
                for (k, p) in parts.iter().enumerate() {
                    let seg = sanitize_segment(p);
                    if k + 1 < parts.len() {
                        rel.push(seg);
                    } else {
                        let java = |n: u64| {
                            let file = if n == 0 {
                                format!("{seg}.java")
                            } else {
                                format!("{seg}_{n}.java")
                            };
                            let key = crate::rename::fold(&rel.join(&file).to_string_lossy());
                            (file, key)
                        };
                        let free = |key: &String| !taken.contains(key) && !used.contains(key);
                        let (mut file, mut key) = java(0);
                        if !free(&key) {
                            let n = suffixes.first_free(&key, |n| !free(&java(n).1));
                            (file, key) = java(n);
                        }
                        used.insert(key);
                        rel.push(file);
                    }
                }
                if opts.index {
                    // A line for each class in the file, as for dex classes.
                    // The top-level class named as in the input (a `$` in it kept, as in
                    // `a.X$$serializer`), its members as their heads write them.
                    let named = std::iter::once((&name, &name, supers, false)).chain(
                        nested
                            .iter()
                            .map(|n| (&n.name, &n.display, &n.supers, n.private_member)),
                    );
                    for (n, display, sups, private_member) in named {
                        report.index.push(ClassIndex {
                            raw: n.clone(),
                            display: display.clone(),
                            file: rel.clone(),
                            dex: String::new(),
                            top: (*n != name).then(|| name.clone()),
                            supers: sups.clone(),
                            private_member,
                        });
                    }
                }
                jvm_files.push((rel, text));
            }
            for (entry, kind) in failed {
                report.failures.push(ClassFailure {
                    class: entry,
                    error: match kind {
                        crate::jvm::ClassErrorKind::OutputLimit => Error::OutputLimit,
                        crate::jvm::ClassErrorKind::TextBudget => Error::TextBudget,
                        kind => Error::InvalidClassFile { kind },
                    },
                });
            }
            report.stats.classes += jvm_files.len() as u64;
        }
        drop(class_files);
        drop(planned_raw);
        let root = opts.output_dir.join("sources");
        if serve.is_none() && opts.zip.is_none() && !(planned.is_empty() && jvm_files.is_empty()) {
            let dirs: HashSet<PathBuf> = planned
                .iter()
                .map(|p| &p.rel_path)
                .chain(jvm_files.iter().map(|(p, _)| p))
                .filter_map(|p| p.parent().map(Path::to_path_buf))
                .collect();
            dirs.par_iter().try_for_each(|d| {
                let p = root.join(d);
                fs::create_dir_all(&p).map_err(|source| Error::Io { path: p, source })
            })?;
        }
        report.timings.plan_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let (zip_out, resources_ms) = join_resources(&mut report)?;
        let t2 = Instant::now();
        let class_index = opts.inline.then(|| {
            // The fields of the inputs' classes, by the names written.
            let fields = first
                .par_iter()
                .filter_map(|(&raw, &(di, d))| {
                    let dex = dexes.get(di)?;
                    let types = orig_types.get(di)?;
                    let data = dex.class_data(dex.class_def(d).ok()?.class_data_off).ok()?;
                    let v: Vec<Box<str>> = data
                        .static_fields
                        .iter()
                        .chain(&data.instance_fields)
                        .filter_map(|f| {
                            let fid = dex.field(f.field).ok()?;
                            let n = dex.string(fid.name).ok()?;
                            let t = types.get(fid.type_ as usize)?;
                            Some(members.field(raw, &n, t).into())
                        })
                        .collect();
                    (!v.is_empty()).then(|| (Box::from(raw), v))
                })
                .collect();
            fallback::imports::ClassIndex::new(&orig_types, &names, &hierarchy, fields)
        });
        let prog = Program {
            class_index: class_index.as_ref(),
            dex_texts: &dex_texts,
            limits: opts.text_limits,
            dexes: &dexes,
            types: &types,
            orig_types: &orig_types,
            hierarchy: &hierarchy,
            names: &names,
            members: &members,
            class_tparams: &class_tparams,
            method_tparams: &method_tparams,
            first: &first,
            inner: &inner,
            debug_info: opts.debug_info,
            res_names: res_names.as_deref(),
            simple: opts.simple,
            inline: opts.inline,
            mapping: opts.mapping.as_ref(),
            outer_this: &outer_this,
            bare_static: &bare_static,
            shared_enums: &shared_enums,
            generic_supers: &generic_supers,
            generic_members: &generic_members,
            annotation_targets: &annotation_targets,
            var_params: &var_params,
        };
        if let Some(serve) = serve {
            report.timings.run_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let index = std::mem::take(&mut report.index);
            let file_at: HashMap<&std::path::Path, usize> = jvm_files
                .iter()
                .enumerate()
                .map(|(i, (p, _))| (p.as_path(), i))
                .collect();
            let jvm_of = index
                .iter()
                .filter(|c| c.dex.is_empty())
                .filter_map(|c| Some((c.raw.as_str(), *file_at.get(c.file.as_path())?)))
                .collect();
            let classes = Classes {
                prog,
                index: &index,
                jvm_files: &jvm_files,
                jvm_of,
                lookups: opts.text_limits.lookups,
                cache: opts.cache.clone(),
            };
            serve(&classes, std::mem::take(&mut report));
            return Ok(report);
        }
        let progress = opts.progress.as_deref();
        if let Some(p) = progress {
            p.add_total((planned.len() + jvm_files.len()) as u64);
            p.set_stage(crate::progress::Stage::Write);
        }
        if let Some(out) = zip_out {
            emit_zip(
                &prog,
                &planned,
                &jvm_files,
                out,
                opts.zip_level,
                &mut report,
                progress,
            )?;
            lookups_out(&mut report, &dexes, &dex_texts);
            report.timings.emit_ms = t2.elapsed().as_secs_f64() * 1000.0 + resources_ms;
            report.timings.run_ms = t0.elapsed().as_secs_f64() * 1000.0;
            return Ok(report);
        }
        let results: Vec<(Stats, Vec<ClassFailure>)> = planned
            .par_iter()
            .map_init(
                || String::with_capacity(64 * 1024),
                |buf, p| {
                    buf.clear();
                    let mut stats = Stats::default();
                    let mut failures = Vec::new();
                    let r = prog
                        .render(p.dex, p.def, false, buf, &mut stats, &mut failures)
                        .and_then(|_| {
                            let path = root.join(&p.rel_path);
                            fs::write(&path, buf.as_bytes())
                                .map_err(|source| Error::Io { path, source })
                        });
                    if let Err(error) = r {
                        failures.push(ClassFailure {
                            class: p.class_name(&prog),
                            error,
                        });
                    }
                    crate::progress::tick(progress);
                    (stats, failures)
                },
            )
            .collect();
        for (s, f) in results {
            report.stats.add(&s);
            report.failures.extend(f);
        }
        let jvm_failures: Vec<ClassFailure> = jvm_files
            .par_iter()
            .filter_map(|(rel, text)| {
                let path = root.join(rel);
                crate::progress::tick(progress);
                fs::write(&path, text).err().map(|source| ClassFailure {
                    class: rel.to_string_lossy().into_owned(),
                    error: Error::Io { path, source },
                })
            })
            .collect();
        report.failures.extend(jvm_failures);
        lookups_out(&mut report, &dexes, &dex_texts);
        report.timings.emit_ms = t2.elapsed().as_secs_f64() * 1000.0 + resources_ms;
        report.timings.run_ms = t0.elapsed().as_secs_f64() * 1000.0;
        Ok(report)
    })
}

/// A warning for each dex (sub-dexes of one container once) whose lookup work ran out.
fn lookups_out(
    report: &mut Report,
    dexes: &[DexFile],
    texts: &[std::sync::Arc<crate::input::TextBudget>],
) {
    let mut last: Option<&std::sync::Arc<crate::input::TextBudget>> = None;
    for (d, t) in dexes.iter().zip(texts) {
        if last.is_some_and(|l| std::sync::Arc::ptr_eq(l, t)) {
            continue;
        }
        last = Some(t);
        if t.lookups().refused() {
            report.warnings.push(crate::input::Warning::LookupsOut {
                dex: d.name().to_string(),
            });
        }
    }
}

/// Writes every resource file under `root`, in parallel.
fn emit_resources_dir(
    res: &crate::res::Resources,
    root: &Path,
    report: &mut Report,
    progress: Option<&crate::progress::Progress>,
) -> Result<()> {
    let dirs: HashSet<&str> = (0..res.len())
        .filter_map(|i| res.path(i).rsplit_once('/').map(|(d, _)| d))
        .collect();
    fs::create_dir_all(root).map_err(|source| Error::Io {
        path: root.to_path_buf(),
        source,
    })?;
    dirs.par_iter().try_for_each(|d| {
        let p = root.join(d);
        fs::create_dir_all(&p).map_err(|source| Error::Io { path: p, source })
    })?;
    let archive = res.archive()?;
    let failures: Vec<(String, Error)> = (0..res.len())
        .into_par_iter()
        .filter_map(|i| {
            let path = root.join(res.path(i));
            let r = res
                .render(i, &archive)
                .and_then(|data| fs::write(&path, data))
                .map_err(|source| Error::Io { path, source });
            crate::progress::tick(progress);
            r.err().map(|e| (res.path(i).to_string(), e))
        })
        .collect();
    report.resource_files = (res.len() - failures.len()) as u64;
    report.resource_failures = failures;
    Ok(())
}

/// Extensions of files that are already compressed: stored, not deflated again.
fn precompressed(name: &str) -> bool {
    const EXT: [&str; 14] = [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".ogg", ".mp3", ".mp4", ".zip", ".jar", ".apk",
        ".gz", ".avif", ".heif",
    ];
    let lower = name.to_ascii_lowercase();
    EXT.iter().any(|e| lower.ends_with(e))
}

/// Renders and deflates classes in parallel, a bounded batch at a time, and appends them
/// to the zip in plan order.
fn emit_zip(
    prog: &Program,
    planned: &[Planned],
    jvm_files: &[(PathBuf, String)],
    mut out: crate::zipout::ZipOut,
    level: u32,
    report: &mut Report,
    progress: Option<&crate::progress::Progress>,
) -> Result<()> {
    const BATCH: usize = 4096;
    for chunk in planned.chunks(BATCH) {
        let done: Vec<(Option<crate::zipout::Entry>, Stats, Vec<ClassFailure>)> = chunk
            .par_iter()
            .map_init(
                || String::with_capacity(64 * 1024),
                |buf, p| {
                    buf.clear();
                    let mut stats = Stats::default();
                    let mut failures = Vec::new();
                    let r = prog.render(p.dex, p.def, false, buf, &mut stats, &mut failures);
                    crate::progress::tick(progress);
                    match r {
                        Ok(()) => {
                            let mut name = String::from("sources/");
                            for (k, s) in p.rel_path.iter().enumerate() {
                                if k > 0 {
                                    name.push('/');
                                }
                                name.push_str(&s.to_string_lossy());
                            }
                            (
                                Some(crate::zipout::entry(name, buf.as_bytes(), level)),
                                stats,
                                failures,
                            )
                        }
                        Err(error) => {
                            failures.push(ClassFailure {
                                class: p.class_name(prog),
                                error,
                            });
                            (None, stats, failures)
                        }
                    }
                },
            )
            .collect();
        for (e, s, f) in done {
            if let Some(e) = e {
                out.add(&e)?;
            }
            report.stats.add(&s);
            report.failures.extend(f);
        }
    }
    for (rel, text) in jvm_files {
        let name = format!("sources/{}", rel.to_string_lossy().replace('\\', "/"));
        out.add(&crate::zipout::entry(name, text.as_bytes(), level))?;
        crate::progress::tick(progress);
    }
    out.finish()
}

/// Appends every resource file as `resources/<path>`, rendered and deflated in parallel in
/// batches bounded by count and bytes.
fn write_resources_zip(
    out: &mut crate::zipout::ZipOut,
    res: &crate::res::Resources,
    level: u32,
    report: &mut Report,
    progress: Option<&crate::progress::Progress>,
) -> Result<()> {
    const BATCH: usize = 4096;
    {
        let archive = res.archive()?;
        // Batches bounded by count and by uncompressed bytes, so large media files do not
        // pile up in memory.
        const BATCH_BYTES: u64 = 16 << 20;
        let mut batches: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut bytes = 0u64;
        for i in 0..res.len() {
            let size = res.size_hint(i, &archive);
            if !cur.is_empty() && (cur.len() >= BATCH || bytes + size > BATCH_BYTES) {
                batches.push(std::mem::take(&mut cur));
                bytes = 0;
            }
            bytes += size;
            cur.push(i);
        }
        batches.push(cur);
        let mut written = 0u64;
        for chunk in &batches {
            let done: Vec<(usize, std::io::Result<crate::zipout::Entry>)> = chunk
                .par_iter()
                .map(|&i| {
                    let name = format!("resources/{}", res.path(i));
                    let level = if precompressed(&name) { 0 } else { level };
                    let e = res
                        .render(i, &archive)
                        .map(|data| crate::zipout::entry(name, &data, level));
                    crate::progress::tick(progress);
                    (i, e)
                })
                .collect();
            for (i, e) in done {
                match e {
                    Ok(e) => {
                        out.add(&e)?;
                        written += 1;
                    }
                    Err(source) => report.resource_failures.push((
                        res.path(i).to_string(),
                        Error::Io {
                            path: PathBuf::from(res.path(i)),
                            source,
                        },
                    )),
                }
            }
        }
        report.resource_files = written;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Program<'a> {
    dexes: &'a [DexFile],
    types: &'a [Vec<Box<str>>],
    orig_types: &'a [Vec<Box<str>>],
    hierarchy: &'a crate::hierarchy::Hierarchy,
    names: &'a crate::rename::ClassNames,
    members: &'a crate::members::MemberNames,
    class_tparams: &'a HashMap<&'a str, Vec<crate::signature::TypeParam>>,
    method_tparams: &'a HashMap<&'a str, Vec<crate::signature::TypeParam>>,
    first: &'a HashMap<&'a str, ClassRef>,
    inner: &'a HashMap<&'a str, Vec<ClassRef>>,
    debug_info: bool,
    res_names: Option<&'a crate::res::Names>,
    simple: bool,
    inline: bool,
    mapping: Option<&'a crate::mapping::Mapping>,
    /// Inner classes written with their outer instance implicit.
    outer_this: &'a HashMap<Box<str>, fallback::outer::OuterThis>,
    /// Classes nested by name alone written static.
    bare_static: &'a std::collections::HashSet<Box<str>>,
    /// Enums whose constant list other classes would break.
    shared_enums: &'a std::collections::HashSet<Box<str>>,
    generic_supers: &'a HashMap<Box<str>, crate::signature::Type>,
    generic_members: &'a std::collections::HashSet<Box<str>>,
    annotation_targets: &'a HashMap<Box<str>, Box<[Box<str>]>>,
    var_params: &'a std::collections::HashMap<Box<str>, crate::clsp::ParamVars>,
    /// Classes by the names written (restructure mode: names written short).
    class_index: Option<&'a fallback::imports::ClassIndex>,
    /// Text of the run's classes, and of each dex's.
    dex_texts: &'a [std::sync::Arc<crate::input::TextBudget>],
    limits: TextLimits,
}

/// Limit of a class's first attempt (real classes past it: one in 700 to 1100).
const FIRST_ATTEMPT: usize = 256 << 10;

impl Program<'_> {
    /// Writes one class with its inner classes nested. A failing inner class is reported
    /// and left out; its outer class is still written.
    fn render(
        &self,
        di: usize,
        def_idx: u32,
        nested: bool,
        out: &mut String,
        stats: &mut Stats,
        failures: &mut Vec<ClassFailure>,
    ) -> Result<()> {
        let memo = Memo::default();
        self.render_as(
            di, def_idx, nested, false, true, true, out, stats, failures, &memo,
        )
    }

    /// `render_as`, a nested class not taken from the budget (`count` false) written as it
    /// already was in this class's writing: an enum's constant bodies are written twice,
    /// so each one's nested enums are (twice each, again), and so on — twice as much text
    /// for each level deeper without it. Without `fresh` (in such a second writing) it is
    /// only written so: left out as it was, or, not kept, the writing fails for want of
    /// room.
    #[allow(clippy::too_many_arguments)]
    fn render_as(
        &self,
        di: usize,
        def_idx: u32,
        nested: bool,
        body: bool,
        count: bool,
        fresh: bool,
        out: &mut String,
        stats: &mut Stats,
        failures: &mut Vec<ClassFailure>,
        memo: &Memo,
    ) -> Result<()> {
        let key = (di, def_idx, body);
        if nested && !count {
            match memo.borrow().texts.get(&key) {
                Some(Some(text)) => {
                    out.push_str(text);
                    return Ok(());
                }
                // Left out of the first writing: out of this one too.
                Some(None) => return Err(Error::OutputLimit),
                // Not kept: not written (it could take twice as long for each level of
                // nesting).
                None if !fresh => return Err(Error::TextBudget),
                None => {}
            }
        }
        let from = out.len();
        let written =
            self.render_fresh(di, def_idx, nested, body, count, out, stats, failures, memo);
        // Only constants' bodies are written twice, in simple mode only.
        if nested && self.simple {
            let text = written.as_ref().ok().and_then(|()| out.get(from..));
            let mut m = memo.borrow_mut();
            let len = text.map_or(0, str::len);
            if m.bytes.saturating_add(len) <= MEMO_BYTES {
                m.bytes += len;
                m.texts.insert(key, text.map(str::to_string));
            }
        }
        written
    }

    /// `render_as` itself; with `body`, the class is written as an enum constant's body (see
    /// `Ctx::constant_body`). Without `count`, its text (and its nested classes') is not
    /// taken from the budget: a second writing of a class the budget counts once.
    #[allow(clippy::too_many_arguments)]
    fn render_fresh(
        &self,
        di: usize,
        def_idx: u32,
        nested: bool,
        body: bool,
        count: bool,
        out: &mut String,
        stats: &mut Stats,
        failures: &mut Vec<ClassFailure>,
        memo: &Memo,
    ) -> Result<()> {
        let dex = &self.dexes[di];
        let def = dex.class_def(def_idx)?;
        let raw = self.orig_types[di]
            .get(def.class as usize)
            .map(|s| &**s)
            .unwrap_or("");
        let mut children = Vec::new();
        // Text of the nested classes as copied in here, indented.
        let mut children_len = 0usize;
        // Counted only if this class is written: its nested classes are written with it.
        let mut child_stats = Stats::default();
        for &(cdi, cdef) in self.inner.get(raw).map(Vec::as_slice).unwrap_or(&[]) {
            let mut s = String::new();
            let mut cs = Stats::default();
            let written = self
                .render_as(
                    cdi, cdef, true, false, count, count, &mut s, &mut cs, failures, memo,
                )
                .and_then(|()| {
                    // Indenting it grows it; that is taken from its own dex's budget.
                    let len = fallback::nested_len(&s);
                    if count && !self.dex_texts[cdi].spend(len.saturating_sub(s.len()) as u64) {
                        return Err(Error::TextBudget);
                    }
                    children_len += len;
                    child_stats.add(&cs);
                    Ok(())
                });
            match written.map(|()| s) {
                Ok(text) => {
                    let child = self.dexes[cdi].class_def(cdef).ok();
                    let craw = child
                        .as_ref()
                        .and_then(|d| self.orig_types[cdi].get(d.class as usize))
                        .cloned()
                        .unwrap_or_default();
                    // A subclass of an enum, possibly one of its constants: also written
                    // as a constant's body, which the enum may use instead.
                    let body = child
                        .filter(|d| {
                            self.simple
                                && d.access_flags & crate::codegen::flags::ENUM != 0
                                && self.orig_types[cdi]
                                    .get(d.superclass as usize)
                                    .map(|s| &**s)
                                    == Some(raw)
                        })
                        .and_then(|_| {
                            let mut b = String::new();
                            // The budget took the class once, as written above.
                            self.render_as(
                                cdi,
                                cdef,
                                true,
                                true,
                                false,
                                count,
                                &mut b,
                                &mut Stats::default(),
                                &mut Vec::new(),
                                memo,
                            )
                            .ok()
                            .map(|()| b)
                        });
                    children.push(fallback::Inner {
                        raw: craw,
                        def: (cdi == di).then_some(cdef),
                        text,
                        body,
                    });
                }
                // In a second writing (an enum constant's body), a nested class not
                // written for want of room, which the first writing had, leaves the whole
                // out: the first writing is used. (Others fail alike in both.)
                Err(Error::TextBudget) if !count => return Err(Error::TextBudget),
                Err(error) => {
                    let class = self.dexes[cdi]
                        .class_def(cdef)
                        .ok()
                        .and_then(|d| self.types[cdi].get(d.class as usize).map(|s| s.to_string()))
                        .unwrap_or_default();
                    failures.push(ClassFailure { class, error });
                }
            }
        }
        // Type variables visible in this class, outermost first: for every enclosing class
        // the parameters of its enclosing method (in simple mode not: there they are
        // written erased, `hidden`), then its own; for this class only the enclosing
        // method's (its own are added while writing it).
        let mut chain = vec![raw];
        let mut cur = raw;
        while let Some(o) = self.names.outer.get(cur) {
            chain.push(&**o);
            cur = o;
        }
        let mut outer_scope: Vec<(String, String)> = Vec::new();
        let mut hidden: Vec<(String, crate::signature::Type)> = Vec::new();
        for &c in chain.iter().rev() {
            // Java sees a method's type variables only in a class declared in its body;
            // simple mode writes local and anonymous classes as member classes, where
            // they are not in scope: their uses are written as their erasure.
            if let Some(p) = self.method_tparams.get(c) {
                if self.simple {
                    for t in p {
                        hidden.retain(|(n, _)| *n != t.name);
                        hidden.push((t.name.clone(), crate::signature::bound_erasure(t, p)));
                    }
                } else {
                    fallback::push_type_params(&mut outer_scope, p);
                }
            }
            // A class's own type variables hide those of the same name.
            if let Some(p) = self.class_tparams.get(c) {
                hidden.retain(|(n, _)| p.iter().all(|t| t.name != *n));
                if c != raw {
                    fallback::push_type_params(&mut outer_scope, p);
                }
            }
        }
        let outer_origin = self.names.outer.get(raw).and_then(|o| {
            let &(odi, odef) = self.first.get(&**o)?;
            let odex = &self.dexes[odi];
            let sf = odex
                .class_def(odef)
                .ok()
                .filter(|d| d.source_file != crate::dex::NO_INDEX)
                .and_then(|d| odex.string(d.source_file).ok());
            Some((odex.name(), sf.map(|s| s.into_owned())))
        });
        // Nested classes took their text, indented as copied in here, from their own
        // dex's budget as they were written.
        let texts = &self.dex_texts[di];
        let left = texts.left();
        if left == 0 {
            return Err(Error::TextBudget);
        }
        // The class limit bounds its own text; nested classes, possibly from another dex,
        // were bounded by theirs.
        let by_budget = left < self.limits.class;
        let nested_room = children_len;
        let full = self.limits.class.min(left).saturating_add(nested_room);
        // A first attempt within a small limit, which nearly every class fits; a class
        // past it is written again within the full limit while failed attempts have not
        // used up their own budget. Text of failed attempts is taken from that budget,
        // not from the run's: classes that cannot be written do not starve the others.
        let mut limit = full.min(FIRST_ATTEMPT.saturating_add(nested_room));
        let start = out.len();
        // A constant's body has no name: its class is written as the enum's (the enum
        // checks the body never tests for its own class, see `enums`).
        let body_types: Option<Vec<Box<str>>> = body.then(|| {
            let mut t = self.types[di].to_vec();
            if let Some(sup) = self.types[di].get(def.superclass as usize).cloned()
                && let Some(own) = t.get_mut(def.class as usize)
            {
                *own = sup;
            }
            t
        });
        // Failed attempts' budget gone: the class written once more within this limit,
        // its bodies too large for it in `goto`s, rather than not at all.
        let mut budget_out = false;
        loop {
            let mut ctx = self.ctx(di, dex, &outer_scope, &outer_origin);
            ctx.hidden = &hidden;
            ctx.limit = limit;
            ctx.larger_limit = limit < full && !budget_out;
            ctx.constant_body = body;
            if let Some(t) = &body_types {
                ctx.types = t;
            }
            let mut st = Stats::default();
            let written = fallback::write_class(&ctx, &def, nested, &children, out, &mut st);
            // Its own text; that of nested classes was spent when they were written.
            let own = (out.len() - start).saturating_sub(children_len) as u64;
            match written {
                Ok(()) => {
                    if count && !texts.spend(own) {
                        return Err(Error::TextBudget);
                    }
                    // A class file: the classes it names short where they can be.
                    if !nested
                        && !body
                        && let Some(ix) = self.class_index
                        && let Some(text) = out.get(start..)
                    {
                        let short = fallback::imports::shorten(text, raw, ix, |c| {
                            self.hierarchy.parents(c)
                        });
                        out.truncate(start);
                        out.push_str(&short);
                    }
                    stats.add(&st);
                    stats.add(&child_stats);
                    return Ok(());
                }
                Err(e) => {
                    let again = !count || texts.waste(own);
                    if !matches!(e, Error::OutputLimit) {
                        return Err(e);
                    }
                    if limit < full {
                        if !again {
                            if budget_out {
                                return Err(Error::TextBudget);
                            }
                            budget_out = true;
                            out.truncate(start);
                            continue;
                        }
                        out.truncate(start);
                        limit = full;
                        continue;
                    }
                    return Err(if by_budget { Error::TextBudget } else { e });
                }
            }
        }
    }

    fn ctx<'c>(
        &'c self,
        di: usize,
        dex: &'c DexFile,
        outer_scope: &'c [(String, String)],
        outer_origin: &'c Option<(&'c str, Option<String>)>,
    ) -> Ctx<'c> {
        Ctx {
            limit: 0,
            method_limit: self.limits.method,
            larger_limit: false,
            tidy_work: self.limits.tidy,
            dex,
            types: &self.types[di],
            orig_types: &self.orig_types[di],
            hierarchy: self.hierarchy,
            names: self.names,
            members: self.members,
            outer_scope,
            outer_origin: outer_origin.as_ref().map(|(d, s)| (*d, s.as_deref())),
            debug_info: self.debug_info,
            resources: self.res_names,
            simple: self.simple,
            inline: self.inline,
            mapping: self.mapping,
            constant_body: false,
            outer_this: self.outer_this,
            bare_static: self.bare_static,
            shared_enums: self.shared_enums,
            generic_supers: self.generic_supers,
            generic_members: self.generic_members,
            annotation_targets: self.annotation_targets,
            var_params: self.var_params,
            lookups: self.dex_texts[di].lookups(),
            hidden: &[],
        }
    }
}
