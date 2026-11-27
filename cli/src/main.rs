// mimalloc: measured -25% wall time on a 160k-class APK versus the system allocator.
#[cfg(feature = "fast-alloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// `mi_option_purge_delay` in mimalloc 3 (`mimalloc.h`): milliseconds before freed memory
/// returns to the OS (default 1000 in `src/options.c`; the header comment says 10).
#[cfg(feature = "fast-alloc")]
const MI_OPTION_PURGE_DELAY: libmimalloc_sys::mi_option_t = 15;

/// Return freed memory to the OS at once: keeps the peak working set at the system
/// allocator's level (measured 505 MB -> 395 MB) for most of the speed.
fn tune_allocator() {
    #[cfg(feature = "fast-alloc")]
    // SAFETY: plain option setters of the global allocator, called before worker threads start.
    unsafe {
        debug_assert_eq!(libmimalloc_sys::mi_option_get(MI_OPTION_PURGE_DELAY), 1000);
        libmimalloc_sys::mi_option_set(MI_OPTION_PURGE_DELAY, 0);
    }
}

use engine::input::Warning;
use std::{path::PathBuf, time::Instant};

use anyhow::Context;
use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    /// Java-like statements, a value read once written where it is read.
    Restructure,
    /// Declarations plus one Java-like statement per instruction, with labels and goto.
    Simple,
    /// Declarations plus every instruction, no control-flow recovery.
    Fallback,
}

#[derive(Parser)]
#[command(version = engine::VERSION, about = "Dex to Java decompiler")]
struct Args {
    /// Input files: APK, split APK bundle (.apks, .xapk, .apkm), app bundle (.aab), zip,
    /// jar holding dex, or dex. A class defined in several inputs is taken from the first.
    #[arg(required = true)]
    input: Vec<PathBuf>,
    /// Builds and verifies the IR (CFG, dominators, SSA) of every method instead of
    /// writing output (development check).
    #[arg(long, hide = true)]
    check_ir: bool,
    /// Output directory.
    #[arg(short = 'd', long = "output-dir", required_unless_present_any = ["zip", "check_ir"])]
    output_dir: Option<PathBuf>,
    /// Write sources into this zip file instead of one file per class (much faster on
    /// file systems where creating files is slow, such as NTFS).
    #[arg(long, conflicts_with = "output_dir")]
    zip: Option<PathBuf>,
    /// Deflate level for --zip: 0 stores, 9 is smallest.
    #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(0..=9))]
    zip_level: u32,
    /// Decompilation mode.
    #[arg(
        short = 'm',
        long = "decompilation-mode",
        value_enum,
        default_value = "fallback"
    )]
    mode: Mode,
    /// Worker threads (default: all logical CPUs).
    #[arg(short = 'j', long = "threads-count")]
    threads: Option<usize>,
    /// Write a JSON summary report to this path.
    #[arg(long)]
    report: Option<PathBuf>,
    /// Write one JSON line per class (raw name, output name, file, dex) to this path.
    #[arg(long)]
    index: Option<PathBuf>,
    /// Only write this class (raw `a.B$C` or output name `a.B.C`), or `pkg.*` / `pkg.**`
    /// for a package without / with subpackages. Repeatable. Names and paths are the same
    /// as in a full run.
    #[arg(long = "class", value_name = "NAME")]
    classes: Vec<String>,
    /// Do not write Java sources.
    #[arg(long, conflicts_with = "no_res")]
    no_src: bool,
    /// Do not write resources (manifest, res/, assets and other files).
    #[arg(long)]
    no_res: bool,
    /// Original names from a ProGuard/R8 mapping file (`mapping.txt`).
    #[arg(long = "mappings-path", value_name = "FILE")]
    mappings: Option<PathBuf>,
    /// Rename short names (classes, packages, fields, methods) to readable unique aliases.
    #[arg(long)]
    deobf: bool,
    /// --deobf renames names shorter than this.
    #[arg(long, default_value_t = 3)]
    deobf_min: usize,
    /// --deobf renames names longer than this.
    #[arg(long, default_value_t = 64)]
    deobf_max: usize,
    /// Do not take names from Kotlin compiler output (`kotlin.Metadata` class names,
    /// data-class `toString()` field names).
    #[arg(long)]
    no_kotlin_names: bool,
    /// Do not use debug info (parameter names, source lines, local variables).
    #[arg(long)]
    no_debug_info: bool,
    /// Print only errors.
    #[arg(short, long, conflicts_with = "verbose")]
    quiet: bool,
    /// Do not show the progress line (shown only when stderr is a terminal).
    #[arg(long)]
    no_progress: bool,
    /// Most source text of one class with its nested classes (e.g. 64M, 512K; 0: no
    /// limit). A class past it is reported as failed.
    #[arg(long, value_name = "SIZE", default_value = "64M", value_parser = parse_size)]
    max_class_text: usize,
    /// Most source text of one method body (0: no limit); the rest of it is left out.
    #[arg(long, value_name = "SIZE", default_value = "16M", value_parser = parse_size)]
    max_method_text: usize,
    /// Most work each round of tidying a method's text may take (steps; 0: no limit): its
    /// body, its finish and its restructuring each; text past it is written untidied.
    #[arg(long, value_name = "STEPS", default_value = "32M", value_parser = parse_size)]
    max_tidy_work: usize,
    /// Most bytes of names each dex's code may go over looking up the members it names
    /// (default: four times the text it may write; 0: no limit); past it, calls are
    /// written without overload casts or declared exceptions, methods without
    /// `@Override`, members renamed somewhere by their names in the dex (with a note),
    /// and casts and array stores through `Object`.
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    max_lookups: Option<usize>,
    /// Print every failure and warning (default: the first 10 failures).
    #[arg(short, long)]
    verbose: bool,
}

/// Exit codes: input could not be loaded, or the output is incomplete.
/// Nothing usable was written (bad input, unreadable mapping, unwritable output); the
/// same code as before resource support.
const EXIT_LOAD_ERROR: i32 = 1;
const EXIT_INCOMPLETE: i32 = 3;

fn main() {
    tune_allocator();
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {e:#}");
            std::process::exit(EXIT_LOAD_ERROR);
        }
    }
}

/// Runs `f`, redrawing a one-line progress display on stderr from `progress` every
/// 200 ms; the line is erased when `f` returns.
fn with_progress<T>(progress: Option<&engine::progress::Progress>, f: impl FnOnce() -> T) -> T {
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let Some(p) = progress else { return f() };
    let stop = AtomicBool::new(false);
    let lock = std::sync::Mutex::new(());
    let wake = std::sync::Condvar::new();
    std::thread::scope(|s| {
        s.spawn(|| {
            let mut width = 0;
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                guard = wake
                    .wait_timeout(guard, std::time::Duration::from_millis(200))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
                let mut err = std::io::stderr().lock();
                if stop.load(Relaxed) {
                    let _ = write!(err, "\r{:width$}\r", "");
                    let _ = err.flush();
                    return;
                }
                let (done, total) = p.counts();
                let mut line = match p.stage() {
                    engine::progress::Stage::Load => "loading...".to_string(),
                    // Resources are written while classes are planned.
                    engine::progress::Stage::Plan if total > 0 => {
                        format!("planning classes; {done} of {total} files written")
                    }
                    engine::progress::Stage::Plan => "planning classes...".to_string(),
                    engine::progress::Stage::Write => {
                        let pct = (done * 100).checked_div(total).unwrap_or(0);
                        format!("writing {done} of {total} files ({pct}%)")
                    }
                };
                // A line as wide as the terminal wraps, and `` then redraws only its
                // last row: keep it one column short.
                if let Some(cols) = terminal_width() {
                    let most = cols.saturating_sub(1);
                    if line.len() > most && total > 0 {
                        let pct = (done * 100).checked_div(total).unwrap_or(0);
                        line = format!("{done}/{total} ({pct}%)");
                    }
                    line.truncate(most);
                    width = width.min(most);
                }
                let pad = width.saturating_sub(line.len());
                let _ = write!(err, "\r{line}{:pad$}", "");
                let _ = err.flush();
                width = line.len();
            }
        });
        // Stops the display thread when `f` returns or unwinds: the scope waits for it.
        struct Stop<'a>(
            &'a AtomicBool,
            &'a std::sync::Mutex<()>,
            &'a std::sync::Condvar,
        );
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                // Under the lock, so the display thread cannot miss the wake-up.
                {
                    let _g = self.1.lock().unwrap_or_else(|e| e.into_inner());
                    self.0.store(true, Relaxed);
                }
                self.2.notify_all();
            }
        }
        let _stop = Stop(&stop, &lock, &wake);
        f()
    })
}

/// A size such as `64M`, `512K`, `1G` or a number of bytes; `0` for no limit.
fn parse_size(s: &str) -> Result<usize, String> {
    let t = s.trim();
    let (num, shift) = match t.char_indices().last() {
        Some((i, c)) if c.eq_ignore_ascii_case(&'k') => (&t[..i], 10),
        Some((i, c)) if c.eq_ignore_ascii_case(&'m') => (&t[..i], 20),
        Some((i, c)) if c.eq_ignore_ascii_case(&'g') => (&t[..i], 30),
        _ => (t, 0),
    };
    let n: usize = num
        .trim()
        .parse()
        .map_err(|_| format!("not a size: {s} (e.g. 64M, 512K, 0 for no limit)"))?;
    if n == 0 {
        return Ok(usize::MAX);
    }
    n.checked_mul(1usize << shift)
        .ok_or_else(|| format!("size too large: {s}"))
}

/// Columns of the terminal stderr writes to, if it is one.
#[cfg(windows)]
fn terminal_width() -> Option<usize> {
    use windows_sys::Win32::System::Console::{
        CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo, GetStdHandle, STD_ERROR_HANDLE,
    };
    // SAFETY: plain console queries; the info struct is written by the call and read only
    // if it succeeded.
    unsafe {
        let mut info: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        (GetConsoleScreenBufferInfo(GetStdHandle(STD_ERROR_HANDLE), &mut info) != 0)
            .then(|| (info.srWindow.Right - info.srWindow.Left + 1).max(1) as usize)
    }
}

/// Columns of the terminal stderr writes to, if it is one.
#[cfg(unix)]
fn terminal_width() -> Option<usize> {
    // SAFETY: TIOCGWINSZ writes a `winsize`, read only if the call succeeded.
    unsafe {
        let mut w: libc::winsize = std::mem::zeroed();
        (libc::ioctl(2, libc::TIOCGWINSZ, &mut w) == 0 && w.ws_col > 0).then_some(w.ws_col as usize)
    }
}

#[cfg(not(any(windows, unix)))]
fn terminal_width() -> Option<usize> {
    None
}

/// Returns the exit code: 0, or [`EXIT_INCOMPLETE`] if a class or method body was lost.
fn run() -> anyhow::Result<i32> {
    let args = Args::parse();
    let start = Instant::now();
    if args.check_ir {
        let c = engine::ir::check(&args.input)?;
        println!(
            "{} methods, {} instructions ({} unreachable), {} blocks, {} phis in {:.0} ms (slowest {:.1} ms: {})",
            c.methods,
            c.insns,
            c.unreachable_insns,
            c.blocks,
            c.phis,
            c.build_ms,
            c.largest_method_ms,
            c.largest_method
        );
        println!(
            "{} invalid graphs, {} verifier failures, {} methods reading unset registers, {} too large for the data-flow check, {} beyond the analysis limits",
            c.cfg_errors,
            c.verify_failures.len(),
            c.undefined.len(),
            c.unchecked,
            c.too_large
        );
        let k = &c.kinds;
        let ambiguous: u64 = k.ambiguous.values().sum();
        let guessed: u64 = k.guessed.values().sum();
        println!(
            "kinds: {} values read ({} with more than one kind, {} not settled by their reads), {} literals, {} methods with a conflict, {} instructions unmodeled, {:.0} ms across threads",
            k.values, ambiguous, guessed, k.literals, k.conflict_methods, k.unmodeled, k.ms
        );
        let mut top: Vec<_> = k.ambiguous.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        for (mask, n) in top.iter().take(8) {
            let g = k.guessed.get(mask).copied().unwrap_or(0);
            println!("  ambiguous {mask:#09b}: {n} ({g} not settled by their reads)");
        }
        let r = &c.refs;
        println!(
            "references: {} read, {} untyped, {} typed Object; {} phis join types, {} of them left Object by an unknown class; {} methods out of flow rounds, {} out of read rounds; {:.0} ms across threads",
            r.values, r.untyped, r.object, r.joins, r.unknown_joins, r.capped, r.read_capped, r.ms
        );
        println!(
            "  typed from their reads: {} (left Object: {} read as unrelated types, {} where an unknown class leaves it open)",
            r.from_reads, r.read_conflicts, r.read_unknown
        );
        let mut top: Vec<_> = r.untyped_by.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        for (by, n) in top.iter().take(4) {
            println!("  untyped, defined by {by}: {n}");
        }
        let mut top: Vec<_> = r.object_by.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        for (by, n) in top.iter().take(6) {
            println!("  Object, defined by {by}: {n}");
        }
        let v = &c.vars;
        println!(
            "variables: {} values in {} variables ({} if every phi took its arguments'); phi arguments {}: {} joined, {} defined nowhere, copied as {} interfere, {} of another kind, {} of another type; {} methods past the limit ({} arguments); {:.0} ms across threads",
            v.values,
            v.variables,
            v.webs,
            v.args,
            v.joined,
            v.undefined,
            v.interfering,
            v.kinds_apart,
            v.types_apart,
            v.too_large,
            v.left,
            v.ms
        );
        let mut top: Vec<_> = v.kind_pairs.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1));
        for (by, n) in top.iter().take(6) {
            println!("  of another kind: {by}: {n}");
        }
        for (m, e) in k.conflict_samples.iter().take(20) {
            println!("  kind conflict: {m}: {e}");
        }
        for (m, e) in c.cfg_error_samples.iter().take(10) {
            println!("  graph: {m}: {e}");
        }
        for (m, e) in c.verify_failures.iter().take(20) {
            println!("  verify: {m}: {e}");
        }
        for m in c.undefined.iter().take(10) {
            println!("  unset: {m}");
        }
        return Ok(if c.verify_failures.is_empty() {
            0
        } else {
            EXIT_INCOMPLETE
        });
    }
    use std::io::IsTerminal;
    let progress = (!args.quiet && !args.no_progress && std::io::stderr().is_terminal())
        .then(|| std::sync::Arc::new(engine::progress::Progress::new()));
    let opts = engine::driver::Options {
        text_limits: engine::driver::TextLimits {
            class: args.max_class_text,
            method: args.max_method_text,
            tidy: args.max_tidy_work as u64,
            lookups: args.max_lookups.map(|n| n as u64),
        },
        progress: progress.clone(),
        output_dir: args.output_dir.clone().unwrap_or_default(),
        zip: args.zip.clone(),
        zip_level: args.zip_level,
        index: args.index.is_some(),
        threads: args.threads,
        classes: args.classes.clone(),
        sources: !args.no_src,
        resources: !args.no_res,
        debug_info: !args.no_debug_info,
        mapping: match &args.mappings {
            None => None,
            Some(p) => {
                let text = std::fs::read_to_string(p)
                    .with_context(|| format!("failed to read mapping {}", p.display()))?;
                let (m, bad) = engine::mapping::Mapping::parse_proguard(&text);
                for engine::mapping::BadLine(n, line) in bad.iter().take(5) {
                    eprintln!(
                        "  warning: {}:{n}: unreadable mapping line: {line}",
                        p.display()
                    );
                }
                Some(m)
            }
        },
        kotlin_names: !args.no_kotlin_names,
        simple: matches!(args.mode, Mode::Simple | Mode::Restructure),
        inline: matches!(args.mode, Mode::Restructure),
        deobf: args.deobf.then_some(engine::mapping::Deobf {
            min: args.deobf_min,
            max: args.deobf_max,
        }),
    };
    let inputs = args
        .input
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let report = with_progress(progress.as_deref(), || {
        engine::driver::decompile_fallback(&args.input, &opts)
    })
    .with_context(|| format!("failed to decompile {inputs}"))?;
    let s = &report.stats;
    let failed = !report.failures.is_empty()
        || s.method_decode_errors > 0
        || !report.resource_failures.is_empty()
        || report
            .resource_warnings
            .contains(&engine::res::ResWarning::ValuesTruncated);
    if !args.quiet {
        eprintln!(
            "{} {}: {} dex files, {} classes written ({} duplicates skipped), {} methods ({} with code), {} instructions, {} failed classes, {} undecodable method bodies, {} resource files in {:.1}s",
            engine::brand::NAME,
            engine::VERSION,
            report.dex_files,
            s.classes,
            report.duplicate_classes,
            s.methods,
            s.methods_with_code,
            s.insns,
            report.failures.len(),
            s.method_decode_errors,
            report.resource_files,
            start.elapsed().as_secs_f64()
        );
    }
    if !args.quiet && matches!(args.mode, Mode::Simple | Mode::Restructure) {
        eprintln!(
            "  bodies with variables: {} ({} left with registers); {} phi copies; {} variables declared Object",
            s.typed_methods, s.register_methods, s.copies, s.object_vars
        );
        eprintln!(
            "  bodies as blocks and loops: {} ({} with goto)",
            s.structured_methods, s.goto_methods
        );
        if s.flow_mismatches > 0 {
            eprintln!("  plans failing the edge check: {}", s.flow_mismatches);
        }
        if s.enums > 0 {
            eprintln!("  enums with their constants: {}", s.enums);
        }
        if s.bridges > 0 {
            eprintln!("  bridge methods left out: {}", s.bridges);
        }
    }
    let shown = if args.verbose { usize::MAX } else { 10 };
    for f in report.failures.iter().take(shown) {
        eprintln!("  failed: {} ({})", f.class, error_chain(&f.error));
    }
    let over = report
        .failures
        .iter()
        .filter(|f| matches!(f.error, engine::Error::OutputLimit))
        .count();
    if over > 0 {
        eprintln!(
            "  note: {over} classes went past --max-class-text; a larger value (0: no limit) writes them"
        );
    }
    if report.failures.len() > shown {
        eprintln!(
            "  ... {} more failures (-v shows all)",
            report.failures.len() - shown
        );
    }
    for (path, e) in report.resource_failures.iter().take(shown) {
        eprintln!("  failed resource: {path} ({})", error_chain(e));
    }
    if report.resource_failures.len() > shown {
        eprintln!(
            "  ... {} more failed resources (-v shows all)",
            report.resource_failures.len() - shown
        );
    }
    if !args.quiet {
        for w in &report.resource_warnings {
            eprintln!(
                "  warning: {}",
                match w {
                    engine::res::ResWarning::BadTable =>
                        "resources.arsc could not be read; resource files keep their archive paths",
                    engine::res::ResWarning::ProtoResources =>
                        "app bundle resources are protocol buffers and are copied undecoded",
                    engine::res::ResWarning::ValuesTruncated =>
                        "resources.arsc expands to too much values text; values files are incomplete",
                    _ => "resource warning",
                }
            );
        }
    }
    for pat in &report.unmatched_classes {
        eprintln!("  no class matches --class {pat}");
    }
    let warnings: Vec<serde_json::Value> = report.warnings.iter().map(warning_json).collect();
    if !args.quiet {
        let mut extra = 0;
        for w in &report.warnings {
            // One line per extra dex is noise for packed apps; -v lists them.
            if matches!(w, Warning::ExtraDex { .. }) && !args.verbose {
                extra += 1;
                continue;
            }
            eprintln!("  warning: {}", warning_text(w));
        }
        if extra > 0 {
            eprintln!(
                "  warning: {extra} dex files outside the entries Android loads were decompiled too (-v lists them)"
            );
        }
    }
    if let Some(path) = &args.index {
        let mut text = String::new();
        for c in &report.index {
            let line = serde_json::json!({
                "raw": c.raw,
                "display": c.display,
                "file": c.file.to_string_lossy().replace('\\', "/"),
                "dex": c.dex,
            });
            text.push_str(&line.to_string());
            text.push('\n');
        }
        std::fs::write(path, text)
            .with_context(|| format!("failed to write index {}", path.display()))?;
    }
    if let Some(path) = args.report {
        let t = &report.timings;
        let json = serde_json::json!({
            "dex_files": report.dex_files,
            "dex_names": report.dex_names,
            "warnings": warnings,
            "unmatched_classes": report.unmatched_classes,
            "class_defs": report.class_defs,
            "duplicate_classes": report.duplicate_classes,
            "renamed_classes": report.renamed_classes,
            "renamed_fields": report.renamed_fields,
            "renamed_methods": report.renamed_methods,
            "classes": s.classes,
            "resource_files": report.resource_files,
            "resource_failures": report.resource_failures.len(),
            "fields": s.fields,
            "methods": s.methods,
            "methods_with_code": s.methods_with_code,
            "instructions": s.insns,
            "failed_classes": report.failures.len(),
            "method_decode_errors": s.method_decode_errors,
            "overrides": s.overrides,
            "typed_methods": s.typed_methods,
            "register_methods": s.register_methods,
            "structured_methods": s.structured_methods,
            "goto_methods": s.goto_methods,
            "flow_mismatches": s.flow_mismatches,
            "bridges": s.bridges,
            "enums": s.enums,
            "phi_copies": s.copies,
            "object_vars": s.object_vars,
            "load_ms": t.load_ms,
            "hierarchy_ms": t.hierarchy_ms,
            "names_ms": t.names_ms,
            "plan_ms": t.plan_ms,
            "emit_ms": t.emit_ms,
            "teardown_ms": t.teardown_ms,
        });
        std::fs::write(&path, serde_json::to_string_pretty(&json)?)
            .with_context(|| format!("failed to write report {}", path.display()))?;
    }
    Ok(if failed || !report.unmatched_classes.is_empty() {
        EXIT_INCOMPLETE
    } else {
        0
    })
}

fn warning_text(w: &Warning) -> String {
    match w {
        Warning::BadChecksum { dex } => {
            format!("{dex}: header checksum does not match the content")
        }
        Warning::FileSize {
            dex,
            header,
            actual,
        } => {
            format!("{dex}: header file_size is {header} bytes but the file has {actual}")
        }
        Warning::MultidexGap { missing } => {
            format!(
                "classes{missing}.dex is missing; Android stops loading at this gap, later dex files are shown anyway"
            )
        }
        Warning::SkippedEntry { error } => format!("skipped: {error}"),
        Warning::ExtraDex { dex } => {
            format!("{dex}: not loaded by Android (outside classes*.dex), decompiled anyway")
        }
        Warning::LookupsOut { dex } => {
            format!(
                "{dex}: ran out of work looking up the members its code names; later calls written without overload casts or declared exceptions, methods without @Override, renamed members by their names in the dex (noted; such a name may be another member's), casts and array stores through Object"
            )
        }
        _ => format!("{w:?}"),
    }
}

fn warning_json(w: &Warning) -> serde_json::Value {
    match w {
        Warning::BadChecksum { dex } => serde_json::json!({"kind": "bad_checksum", "dex": dex}),
        Warning::FileSize {
            dex,
            header,
            actual,
        } => {
            serde_json::json!({"kind": "file_size", "dex": dex, "header": header, "actual": actual})
        }
        Warning::MultidexGap { missing } => {
            serde_json::json!({"kind": "multidex_gap", "missing": missing})
        }
        Warning::SkippedEntry { error } => {
            serde_json::json!({"kind": "skipped_entry", "error": error.to_string()})
        }
        Warning::ExtraDex { dex } => serde_json::json!({"kind": "extra_dex", "dex": dex}),
        Warning::LookupsOut { dex } => serde_json::json!({"kind": "lookups_out", "dex": dex}),
        _ => serde_json::json!({"kind": "other", "debug": format!("{w:?}")}),
    }
}

/// An error and its sources, joined with ": ".
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        text.push_str(": ");
        text.push_str(&s.to_string());
        source = s.source();
    }
    text
}
