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
    /// Write sources into this zip (entries relative to the sources root) instead of
    /// `output_dir/sources`: one file instead of one per class.
    pub zip: Option<PathBuf>,
    /// Deflate level for `zip` (0 stores, 9 is smallest).
    pub zip_level: u32,
    /// Fill [`Report::index`] (one entry per class).
    pub index: bool,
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
    out
}

/// Runs the fallback pipeline over `input` and writes one `.java` file per class.
pub fn decompile_fallback(input: &Path, opts: &Options) -> Result<Report> {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(opts.threads.unwrap_or(0))
        .build()
        .expect("thread pool");
    let t = Instant::now();
    let mut report = pool.install(|| run(input, opts))?;
    let t_end = t.elapsed().as_secs_f64() * 1000.0;
    report.timings.teardown_ms = t_end - report.timings.run_ms;
    Ok(report)
}

/// First definition of a class: dex index and class_def index.
type ClassRef = (usize, u32);

fn run(input: &Path, opts: &Options) -> Result<Report> {
    let mut report = Report::default();
    let t0 = Instant::now();
    let loaded = crate::input::load(input)?;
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

    let clsp = crate::clsp::Classpath::core()?;
    let th = Instant::now();
    let first_list: Vec<(&str, usize, u32)> =
        order.iter().map(|&r| (r, first[r].0, first[r].1)).collect();
    // Member names need neither the hierarchy nor class names: plan them alongside.
    let ((hierarchy, hierarchy_ms), members) = rayon::join(
        || {
            let h = crate::hierarchy::Hierarchy::build(&dexes, &orig_types, clsp);
            (h, th.elapsed().as_secs_f64() * 1000.0)
        },
        || crate::members::MemberNames::plan(&dexes, &orig_types, &first_list),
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
    let names = crate::rename::ClassNames::plan_with(
        order.iter().copied(),
        |c, m| hierarchy.has_method_named(c, m),
        |c| source_names.get(c).cloned(),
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
    let mut used_paths: HashMap<String, u32> = HashMap::new();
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
                let key = rel.join(&seg).to_string_lossy().to_lowercase();
                let n = used_paths.entry(key).or_insert(0);
                let file = if *n == 0 {
                    format!("{seg}.java")
                } else {
                    format!("{seg}_{n}.java")
                };
                *n += 1;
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
            });
        }
    }
    drop(planned_raw);
    let root = opts.output_dir.join("sources");
    if opts.zip.is_none() {
        let dirs: HashSet<PathBuf> = planned
            .iter()
            .filter_map(|p| p.rel_path.parent().map(Path::to_path_buf))
            .collect();
        dirs.par_iter().try_for_each(|d| {
            let p = root.join(d);
            fs::create_dir_all(&p).map_err(|source| Error::Io { path: p, source })
        })?;
    }
    report.timings.plan_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let t2 = Instant::now();
    let prog = Program {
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
    };
    if let Some(zip) = &opts.zip {
        emit_zip(&prog, &planned, zip, opts.zip_level, &mut report)?;
        report.timings.emit_ms = t2.elapsed().as_secs_f64() * 1000.0;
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
                (stats, failures)
            },
        )
        .collect();
    for (s, f) in results {
        report.stats.add(&s);
        report.failures.extend(f);
    }
    report.timings.emit_ms = t2.elapsed().as_secs_f64() * 1000.0;
    report.timings.run_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(report)
}

/// Renders and deflates classes in parallel, a bounded batch at a time, and appends them
/// to the zip in plan order.
fn emit_zip(
    prog: &Program,
    planned: &[Planned],
    path: &Path,
    level: u32,
    report: &mut Report,
) -> Result<()> {
    const BATCH: usize = 4096;
    let mut out = crate::zipout::ZipOut::create(path)?;
    for chunk in planned.chunks(BATCH) {
        let done: Vec<(Option<crate::zipout::Entry>, Stats, Vec<ClassFailure>)> = chunk
            .par_iter()
            .map_init(
                || String::with_capacity(64 * 1024),
                |buf, p| {
                    buf.clear();
                    let mut stats = Stats::default();
                    let mut failures = Vec::new();
                    match prog.render(p.dex, p.def, false, buf, &mut stats, &mut failures) {
                        Ok(()) => {
                            let name = p
                                .rel_path
                                .iter()
                                .map(|s| s.to_string_lossy())
                                .collect::<Vec<_>>()
                                .join("/");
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
    out.finish()
}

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
}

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
        let dex = &self.dexes[di];
        let def = dex.class_def(def_idx)?;
        let raw = self.orig_types[di]
            .get(def.class as usize)
            .map(|s| &**s)
            .unwrap_or("");
        let mut children = Vec::new();
        for &(cdi, cdef) in self.inner.get(raw).map(Vec::as_slice).unwrap_or(&[]) {
            let mut s = String::new();
            match self.render(cdi, cdef, true, &mut s, stats, failures) {
                Ok(()) => children.push(s),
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
        // the parameters of its enclosing method, then its own; for this class only the
        // enclosing method's (its own are added while writing it).
        let mut chain = vec![raw];
        let mut cur = raw;
        while let Some(o) = self.names.outer.get(cur) {
            chain.push(&**o);
            cur = o;
        }
        let mut outer_scope: Vec<(String, String)> = Vec::new();
        for &c in chain.iter().rev() {
            if let Some(p) = self.method_tparams.get(c) {
                fallback::push_type_params(&mut outer_scope, p);
            }
            if c != raw {
                if let Some(p) = self.class_tparams.get(c) {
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
        let ctx = Ctx {
            dex,
            types: &self.types[di],
            orig_types: &self.orig_types[di],
            hierarchy: self.hierarchy,
            names: self.names,
            members: self.members,
            outer_scope: &outer_scope,
            outer_origin: outer_origin.as_ref().map(|(d, s)| (*d, s.as_deref())),
        };
        fallback::write_class(&ctx, &def, nested, &children, out, stats)
    }
}
