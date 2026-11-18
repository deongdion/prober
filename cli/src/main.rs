use std::{path::PathBuf, time::Instant};

use anyhow::Context;
use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    /// Declarations plus every instruction, no control-flow recovery.
    Fallback,
}

#[derive(Parser)]
#[command(version = engine::VERSION, about = "Dex to Java decompiler")]
struct Args {
    /// Input APK, zip or dex file.
    input: PathBuf,
    /// Output directory.
    #[arg(short = 'd', long = "output-dir")]
    output_dir: PathBuf,
    /// Decompilation mode.
    #[arg(short = 'm', long = "decompilation-mode", value_enum, default_value = "fallback")]
    mode: Mode,
    /// Worker threads (default: all logical CPUs).
    #[arg(short = 'j', long = "threads-count")]
    threads: Option<usize>,
    /// Write a JSON summary report to this path.
    #[arg(long)]
    report: Option<PathBuf>,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let start = Instant::now();
    let opts = engine::driver::Options { output_dir: args.output_dir.clone(), threads: args.threads };
    let report = match args.mode {
        Mode::Fallback => engine::driver::decompile_fallback(&args.input, &opts)
            .with_context(|| format!("failed to decompile {}", args.input.display()))?,
    };
    let s = &report.stats;
    eprintln!(
        "{} {}: {} dex files, {} classes written ({} duplicates skipped), {} methods ({} with code), {} instructions, {} failed classes, {} undecodable method bodies in {:.1}s",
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
        start.elapsed().as_secs_f64()
    );
    for f in report.failures.iter().take(10) {
        eprintln!("  failed: {} ({})", f.class, f.error);
    }
    if let Some(path) = args.report {
        let t = &report.timings;
        let json = serde_json::json!({
            "dex_files": report.dex_files,
            "class_defs": report.class_defs,
            "duplicate_classes": report.duplicate_classes,
            "renamed_classes": report.renamed_classes,
            "classes": s.classes,
            "fields": s.fields,
            "methods": s.methods,
            "methods_with_code": s.methods_with_code,
            "instructions": s.insns,
            "failed_classes": report.failures.len(),
            "method_decode_errors": s.method_decode_errors,
            "overrides": s.overrides,
            "load_ms": t.load_ms,
            "hierarchy_ms": t.hierarchy_ms,
            "plan_ms": t.plan_ms,
            "emit_ms": t.emit_ms,
        });
        std::fs::write(&path, serde_json::to_string_pretty(&json)?)
            .with_context(|| format!("failed to write report {}", path.display()))?;
    }
    Ok(())
}
