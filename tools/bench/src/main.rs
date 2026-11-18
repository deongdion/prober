//! Measurement harness: runs a command repeatedly and records wall time, CPU time and peak memory.
//!
//! Peak memory covers the whole process tree (Windows job object / Unix wait4 rusage).

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};

mod sys;

#[derive(Parser)]
#[command(about = "Repeatable process measurement")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run a command several times and write a JSON result file.
    Run(RunArgs),
    /// Compare two result files metric by metric.
    Compare {
        baseline: PathBuf,
        candidate: PathBuf,
    },
}

#[derive(Parser)]
struct RunArgs {
    /// Result name (e.g. "jadx-full-decompile").
    #[arg(long)]
    name: String,
    /// Measured repetitions.
    #[arg(long, default_value_t = 5)]
    reps: u32,
    /// Unmeasured warm-up runs.
    #[arg(long, default_value_t = 1)]
    warmup: u32,
    /// Directory removed before every run (output dirs).
    #[arg(long)]
    clean: Vec<PathBuf>,
    /// Extra key=value metadata stored in the result.
    #[arg(long, value_parser = parse_kv)]
    meta: Vec<(String, String)>,
    /// Directory for per-run stdout/stderr logs.
    #[arg(long)]
    log_dir: PathBuf,
    /// Result JSON path.
    #[arg(long)]
    out: PathBuf,
    /// Command and arguments.
    #[arg(last = true, required = true)]
    command: Vec<String>,
}

fn parse_kv(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .ok_or_else(|| format!("expected key=value, got {s}"))
}

#[derive(Serialize, Deserialize, Clone, Copy)]
pub struct RunSample {
    pub wall_ms: f64,
    pub cpu_ms: f64,
    pub peak_working_set_bytes: u64,
    pub peak_commit_bytes: u64,
    pub exit_code: i32,
}

#[derive(Serialize, Deserialize)]
struct Stat {
    median: f64,
    min: f64,
    max: f64,
}

#[derive(Serialize, Deserialize)]
struct Host {
    cpu: String,
    logical_cpus: usize,
    total_memory_bytes: u64,
    os: String,
}

#[derive(Serialize, Deserialize)]
struct ResultFile {
    name: String,
    command: Vec<String>,
    created_unix: u64,
    host: Host,
    meta: BTreeMap<String, String>,
    warmup: u32,
    runs: Vec<RunSample>,
    summary: BTreeMap<String, Stat>,
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().cmd {
        Cmd::Run(args) => run(args),
        Cmd::Compare {
            baseline,
            candidate,
        } => compare(&baseline, &candidate),
    }
}

fn host() -> Host {
    let mut s = sysinfo::System::new();
    s.refresh_cpu_all();
    s.refresh_memory();
    Host {
        cpu: s
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_string())
            .unwrap_or_default(),
        logical_cpus: s.cpus().len(),
        total_memory_bytes: s.total_memory(),
        os: sysinfo::System::long_os_version().unwrap_or_default(),
    }
}

fn run(args: RunArgs) -> anyhow::Result<()> {
    fs::create_dir_all(&args.log_dir)?;
    let mut runs = Vec::new();
    for i in 0..(args.warmup + args.reps) {
        for dir in &args.clean {
            if dir.exists() {
                fs::remove_dir_all(dir).with_context(|| format!("clean {}", dir.display()))?;
            }
        }
        let tag = if i < args.warmup {
            format!("warmup{i}")
        } else {
            format!("run{}", i - args.warmup)
        };
        let stdout = fs::File::create(args.log_dir.join(format!("{tag}.out.log")))?;
        let stderr = fs::File::create(args.log_dir.join(format!("{tag}.err.log")))?;
        let mut cmd = Command::new(&args.command[0]);
        cmd.args(&args.command[1..])
            .stdin(Stdio::null())
            .stdout(stdout)
            .stderr(stderr);
        let start = Instant::now();
        let sample = sys::measure(cmd, start)?;
        eprintln!(
            "[{}] {tag}: wall {:.1}s cpu {:.1}s peak_ws {:.0} MiB peak_commit {:.0} MiB exit {}",
            args.name,
            sample.wall_ms / 1000.0,
            sample.cpu_ms / 1000.0,
            sample.peak_working_set_bytes as f64 / 1048576.0,
            sample.peak_commit_bytes as f64 / 1048576.0,
            sample.exit_code
        );
        if i >= args.warmup {
            runs.push(sample);
        }
    }
    if runs.iter().any(|r| r.exit_code != 0) {
        eprintln!(
            "[{}] warning: non-zero exit code in measured runs",
            args.name
        );
    }

    let mut summary = BTreeMap::new();
    type Metric = (&'static str, fn(&RunSample) -> f64);
    let metrics: [Metric; 4] = [
        ("wall_ms", |r| r.wall_ms),
        ("cpu_ms", |r| r.cpu_ms),
        ("peak_working_set_bytes", |r| {
            r.peak_working_set_bytes as f64
        }),
        ("peak_commit_bytes", |r| r.peak_commit_bytes as f64),
    ];
    for (key, f) in metrics {
        summary.insert(key.to_string(), stat(runs.iter().map(f).collect()));
    }

    let result = ResultFile {
        name: args.name,
        command: args.command,
        created_unix: SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(),
        host: host(),
        meta: args.meta.into_iter().collect(),
        warmup: args.warmup,
        runs,
        summary,
    };
    if let Some(parent) = args.out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&args.out, serde_json::to_string_pretty(&result)?)?;
    eprintln!("wrote {}", args.out.display());
    Ok(())
}

fn stat(mut v: Vec<f64>) -> Stat {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    let median = if n == 0 {
        0.0
    } else if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    };
    Stat {
        median,
        min: v.first().copied().unwrap_or(0.0),
        max: v.last().copied().unwrap_or(0.0),
    }
}

fn compare(baseline: &PathBuf, candidate: &PathBuf) -> anyhow::Result<()> {
    let read = |p: &PathBuf| -> anyhow::Result<ResultFile> {
        Ok(serde_json::from_str(
            &fs::read_to_string(p).with_context(|| p.display().to_string())?,
        )?)
    };
    let (a, b) = (read(baseline)?, read(candidate)?);
    if a.host.cpu != b.host.cpu || a.host.total_memory_bytes != b.host.total_memory_bytes {
        bail!("host mismatch: results were measured on different machines");
    }
    println!(
        "{:<26} {:>14} {:>14} {:>9}  verdict",
        "metric", a.name, b.name, "change"
    );
    for (key, sa) in &a.summary {
        let Some(sb) = b.summary.get(key) else {
            continue;
        };
        let change = if sa.median == 0.0 {
            0.0
        } else {
            (sb.median - sa.median) / sa.median * 100.0
        };
        // A difference inside both runs' min..max spread is treated as noise.
        let overlap = sb.min <= sa.max && sa.min <= sb.max;
        let verdict = if overlap {
            "no difference"
        } else if sb.median < sa.median {
            "better"
        } else {
            "worse"
        };
        println!(
            "{key:<26} {:>14.0} {:>14.0} {:>8.1}%  {verdict}",
            sa.median, sb.median, change
        );
    }
    Ok(())
}
