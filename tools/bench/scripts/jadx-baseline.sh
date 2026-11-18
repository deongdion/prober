#!/usr/bin/env sh
# Measures the reference jadx CLI with the bench harness.
# Usage: jadx-baseline.sh <result-name> <reps> <jadx args...>
# java is launched directly (same JVM options as jadx's launcher) so per-process peak memory is java's.
set -e
NAME="$1"; REPS="$2"; shift 2
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
JADX_HOME="${JADX_HOME:-$ROOT/../redex-ref/jadx/jadx-cli/build/install/jadx}"
# Native path form for java (Windows Git Bash needs conversion; macOS/Linux use paths as-is).
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi; }
SEP="/"; command -v cygpath >/dev/null 2>&1 && SEP="\\"
JADX_COMMIT="$(git -C "$JADX_HOME/../../../.." rev-parse HEAD)"
OUT_DIR="$ROOT/bench/work/out-$NAME"
"$ROOT/target/release/bench" run --name "$NAME" --reps "$REPS" --warmup 1 \
  --clean "$OUT_DIR" --log-dir "$ROOT/bench/work/logs/$NAME" \
  --out "$ROOT/bench/results/$(date +%Y%m%d)-jadx-$(echo "$JADX_COMMIT" | cut -c1-7)-$NAME.json" \
  --meta tool=jadx --meta "jadx_commit=$JADX_COMMIT" --meta "java=$(java -version 2>&1 | head -1)" \
  --meta "args=$*" \
  -- java -XX:+IgnoreUnrecognizedVMOptions -Xms256M -XX:MaxRAMPercentage=70.0 -XX:ParallelGCThreads=3 \
  -Djdk.util.zip.disableZip64ExtraFieldValidation=true --enable-native-access=ALL-UNNAMED \
  -classpath "$(native "$JADX_HOME")${SEP}lib${SEP}*" jadx.cli.JadxCLI -d "$(native "$OUT_DIR")" "$@"
