//! Whole-program pipeline: load, plan output paths, emit classes in parallel.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use rayon::prelude::*;

use crate::{
    Error, Result,
    codegen::fallback::{self, Ctx, Stats},
    dex::{DexFile, descriptor_to_java},
};

#[derive(Debug, Clone)]
pub struct Options {
    pub output_dir: PathBuf,
    /// Worker threads; `None` uses all logical CPUs.
    pub threads: Option<usize>,
}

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
    pub plan_ms: f64,
    pub emit_ms: f64,
}

#[derive(Debug, Default)]
pub struct Report {
    pub dex_files: usize,
    pub class_defs: u64,
    pub duplicate_classes: u64,
    pub renamed_classes: u64,
    pub stats: Stats,
    pub failures: Vec<ClassFailure>,
    pub timings: Timings,
}

struct Planned {
    dex: usize,
    def: u32,
    class: String,
    rel_path: PathBuf,
}

const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Makes one path segment valid on Windows, macOS and Linux.
fn sanitize_segment(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '_' } else { c })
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
    out
}

/// Runs the fallback pipeline over `input` and writes one `.java` file per class.
pub fn decompile_fallback(input: &Path, opts: &Options) -> Result<Report> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.threads.unwrap_or(0))
        .build()
        .expect("thread pool");
    pool.install(|| run(input, opts))
}

fn run(input: &Path, opts: &Options) -> Result<Report> {
    let mut report = Report::default();
    let t0 = Instant::now();
    let dexes = crate::input::load(input)?;
    report.dex_files = dexes.len();

    // Original Java names for every type id, per dex.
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

    // Valid, unique aliases for app classes (load order), applied to every type table.
    let mut seen_classes = HashSet::new();
    let mut class_order: Vec<&str> = Vec::new();
    for (di, dex) in dexes.iter().enumerate() {
        for d in 0..dex.class_def_count() {
            if let Ok(def) = dex.class_def(d) {
                if let Some(n) = orig_types[di].get(def.class as usize) {
                    if seen_classes.insert(&**n) {
                        class_order.push(n);
                    }
                }
            }
        }
    }
    let aliases = crate::rename::plan_class_aliases(class_order.into_iter());
    let types: Vec<Vec<Box<str>>> = orig_types
        .par_iter()
        .map(|list| {
            list.iter()
                .map(|n| {
                    let base = n.trim_end_matches("[]");
                    match aliases.get(base) {
                        Some(a) => format!("{a}{}", &n[base.len()..]).into_boxed_str(),
                        None => n.clone(),
                    }
                })
                .collect()
        })
        .collect();
    report.renamed_classes = aliases.len() as u64;
    report.timings.load_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let th = Instant::now();
    let hierarchy = crate::hierarchy::Hierarchy::build(&dexes, &types, crate::clsp::Classpath::core()?);
    report.timings.hierarchy_ms = th.elapsed().as_secs_f64() * 1000.0;

    // Plan: first definition of a class wins (Android load order), unique case-insensitive paths.
    let t1 = Instant::now();
    let mut seen = HashSet::new();
    let mut used_paths: HashMap<String, u32> = HashMap::new();
    let mut planned = Vec::new();
    for (di, dex) in dexes.iter().enumerate() {
        for def_idx in 0..dex.class_def_count() {
            report.class_defs += 1;
            let class = match dex.class_def(def_idx) {
                Ok(def) => types[di].get(def.class as usize).map(|s| s.to_string()).unwrap_or_default(),
                Err(error) => {
                    report.failures.push(ClassFailure { class: format!("{}#{def_idx}", dex.name()), error });
                    continue;
                }
            };
            if !seen.insert(class.clone()) {
                report.duplicate_classes += 1;
                continue;
            }
            let mut rel = PathBuf::new();
            let mut parts = class.split('.').peekable();
            while let Some(p) = parts.next() {
                let seg = sanitize_segment(p);
                if parts.peek().is_some() {
                    rel.push(seg);
                } else {
                    let base = rel.join(&seg);
                    let key = base.to_string_lossy().to_lowercase();
                    let n = used_paths.entry(key).or_insert(0);
                    let file = if *n == 0 { format!("{seg}.java") } else { format!("{seg}_{n}.java") };
                    *n += 1;
                    rel.push(file);
                }
            }
            planned.push(Planned { dex: di, def: def_idx, class, rel_path: rel });
        }
    }
    let dirs: HashSet<PathBuf> = planned.iter().filter_map(|p| p.rel_path.parent().map(Path::to_path_buf)).collect();
    let root = opts.output_dir.join("sources");
    dirs.par_iter().try_for_each(|d| {
        let p = root.join(d);
        fs::create_dir_all(&p).map_err(|source| Error::Io { path: p, source })
    })?;
    report.timings.plan_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let t2 = Instant::now();
    let results: Vec<(Stats, Option<ClassFailure>)> = planned
        .par_iter()
        .map_init(
            || String::with_capacity(64 * 1024),
            |buf, p| {
                buf.clear();
                let dex: &DexFile = &dexes[p.dex];
                let ctx = Ctx { dex, types: &types[p.dex], orig_types: &orig_types[p.dex], hierarchy: &hierarchy };
                let mut stats = Stats::default();
                let r = dex.class_def(p.def).and_then(|def| fallback::write_class(&ctx, &def, buf, &mut stats));
                let r = r.and_then(|_| {
                    let path = root.join(&p.rel_path);
                    fs::write(&path, buf.as_bytes()).map_err(|source| Error::Io { path, source })
                });
                (stats, r.err().map(|error| ClassFailure { class: p.class.clone(), error }))
            },
        )
        .collect();
    for (s, f) in results {
        report.stats.add(&s);
        report.failures.extend(f);
    }
    report.timings.emit_ms = t2.elapsed().as_secs_f64() * 1000.0;
    Ok(report)
}
