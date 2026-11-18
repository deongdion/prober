#!/usr/bin/env sh
# Measures the redex CLI with the bench harness.
# Usage: redex-bench.sh <result-name> <reps> <cli args...>
set -e
NAME="$1"; REPS="$2"; shift 2
ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
COMMIT="$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo uncommitted)"
DIRTY="$(git -C "$ROOT" status --porcelain 2>/dev/null | head -1)"
[ -n "$DIRTY" ] && COMMIT="$COMMIT-dirty"
OUT_DIR="$ROOT/bench/work/out-$NAME"
EXE=""; [ -f "$ROOT/target/release/cli.exe" ] && EXE=".exe"
"$ROOT/target/release/bench" run --name "$NAME" --reps "$REPS" --warmup 1 \
  --clean "$OUT_DIR" --log-dir "$ROOT/bench/work/logs/$NAME" \
  --out "$ROOT/bench/results/$(date +%Y%m%d)-redex-$COMMIT-$NAME.json" \
  --meta tool=redex --meta "commit=$COMMIT" --meta "args=$*" \
  -- "$ROOT/target/release/cli$EXE" -d "$OUT_DIR" --report "$ROOT/bench/work/report-$NAME.json" "$@"
