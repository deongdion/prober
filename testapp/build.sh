#!/usr/bin/env sh
# Builds the test inputs into testapp/out: APKs and raw dex files with known sources.
# Tools: JDK (javac, java), python3, Android SDK (platforms/android-*, build-tools/*/dexdump),
# r8 and smali jars (from the Gradle cache by default).
# Override with ANDROID_SDK, R8_JAR, SMALI_CP (path-separator list), PYTHON.
set -eu
HERE="$(cd "$(dirname "$0")" && pwd)"
OUT="$HERE/out"
WORK="$HERE/out/.work"
rm -rf "$OUT"
mkdir -p "$WORK"

# Native paths for java on Windows (Git Bash); unchanged elsewhere.
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s' "$1"; fi; }
SEP=":"; command -v cygpath >/dev/null 2>&1 && SEP=";"
PYTHON="${PYTHON:-$(command -v python3 || command -v python)}"

if [ -z "${ANDROID_SDK:-}" ]; then
  for d in "${ANDROID_HOME:-}" "${LOCALAPPDATA:-}/Android/Sdk" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
    [ -n "$d" ] && [ -d "$d/platforms" ] && ANDROID_SDK="$d" && break
  done
fi
ANDROID_JAR="$(ls -d "$ANDROID_SDK"/platforms/android-*/android.jar | sort -V | tail -1)"
GRADLE="$HOME/.gradle/caches/modules-2/files-2.1"
first() { ls $1 2>/dev/null | sort -V | tail -1; }
R8_JAR="${R8_JAR:-$(first "$GRADLE/com.android.tools/r8/*/*/r8-*.jar")}"
if [ -z "${SMALI_CP:-}" ]; then
  SMALI_CP=""
  for p in "com.android.tools.smali/smali/*/*/smali-[0-9]*.jar" "com.android.tools.smali/smali-dexlib2/*/*/*.jar" \
           "com.android.tools.smali/smali-util/*/*/*.jar" "org.antlr/antlr-runtime/*/*/antlr-runtime-*.jar" \
           "com.google.guava/guava/*/*/guava-*android.jar" "org.jcommander/jcommander/*/*/jcommander-*.jar"; do
    j="$(first "$GRADLE/$p" | grep -v sources || true)"
    [ -n "$j" ] || { echo "missing jar: $p" >&2; exit 1; }
    SMALI_CP="$SMALI_CP$SEP$(native "$j")"
  done
  SMALI_CP="${SMALI_CP#"$SEP"}"
fi

d8() { # <min-api> <out-dir> <class files...>
  api="$1"; dir="$2"; shift 2
  mkdir -p "$dir"
  java -cp "$(native "$R8_JAR")" com.android.tools.r8.D8 --min-api "$api" --lib "$(native "$ANDROID_JAR")" \
    --output "$(native "$dir")" "$@"
}
smali() { # <api> <out-dex> <dir>
  java -cp "$SMALI_CP" com.android.tools.smali.smali.Main assemble --api "$1" -o "$(native "$2")" "$(native "$3")"
}

# Java sources -> classes -> dex at several API levels.
javac -nowarn --release 21 -g -d "$WORK/classes" $(find "$HERE/java" -name '*.java')
CLASSES="$(cd "$WORK/classes" && find . -name '*.class' | sed 's|^\./||')"
for api in 21 26 28 34; do
  (cd "$WORK/classes" && d8 "$api" "$WORK/java-api$api" $CLASSES)
done

# Hand-written smali.
smali 28 "$WORK/names.dex" "$HERE/smali/names"
smali 28 "$WORK/code.dex" "$HERE/smali/code"
smali 28 "$WORK/decl.dex" "$HERE/smali/decl"
for m in md1 md2 md10; do smali 28 "$WORK/$m.dex" "$HERE/smali/$m"; done

# Packaging and malformed variants.
"$PYTHON" "$HERE/package.py" "$WORK" "$OUT"
echo "built: $(ls "$OUT" | grep -v '^\.' | wc -l | tr -d ' ') inputs in $OUT"
