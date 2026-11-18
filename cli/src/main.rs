use engine::input::Warning;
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
    #[arg(short = 'd', long = "output-dir", required_unless_present = "zip")]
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
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let start = Instant::now();
    let opts = engine::driver::Options {
        output_dir: args.output_dir.clone().unwrap_or_default(),
        zip: args.zip.clone(),
        zip_level: args.zip_level,
        index: args.index.is_some(),
        threads: args.threads,
    };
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
    let warnings: Vec<serde_json::Value> = report.warnings.iter().map(warning_json).collect();
    for w in &report.warnings {
        eprintln!("  warning: {}", warning_text(w));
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
            "class_defs": report.class_defs,
            "duplicate_classes": report.duplicate_classes,
            "renamed_classes": report.renamed_classes,
            "renamed_fields": report.renamed_fields,
            "renamed_methods": report.renamed_methods,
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
        _ => serde_json::json!({"kind": "other", "debug": format!("{w:?}")}),
    }
}
