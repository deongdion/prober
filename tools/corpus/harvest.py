#!/usr/bin/env python3
"""Builds the test corpus from the reference decompiler's integration tests.

    python -I tools/corpus/harvest.py <reference-source-dir> <corpus-dir>

For each integration test (a Java file under
<src>/jadx-core/src/test/java/jadx/tests/integration/<category>/):
  - a Java test: the nested types of its class are compiled as the test does
    (javac, Java 8, debug info) and converted to dex (d8, no desugaring);
  - a smali test: its smali files are assembled;
and written to <corpus-dir>/<category>/<Test>/:
    in.dex        the input
    in.dex        the input (in1.dex, ... where tests take other inputs)
    test.json     {"check": the class has a check() method,
                   "tests": per test method {"name", "input", "class": the class its
                   asserts are about, "asserts": [...], "setup": option calls made
                   before decompiling, "nyi": expected to fail, "partial": something
                   it checks could not be read},
                   "left_out": test methods whose input could not be built}
Tests it cannot build are listed in <corpus-dir>/skipped.json with the reason.
Tools: JDK (javac, java), Android SDK platform jar, r8 and smali jars (the Gradle
cache by default; override with ANDROID_SDK, R8_JAR, SMALI_CP).
"""
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

GRADLE = os.path.expanduser("~/.gradle/caches/modules-2/files-2.1")


def newest(pattern):
    found = [p for p in glob.glob(os.path.join(GRADLE, pattern)) if "sources" not in p]
    if not found:
        sys.exit(f"missing jar: {pattern}")

    def version(p):
        return [int(x) if x.isdigit() else 0 for x in re.split(r"[.\-]", os.path.basename(os.path.dirname(os.path.dirname(p))))]
    return max(found, key=version)


def android_jar():
    for d in (os.environ.get("ANDROID_SDK"), os.environ.get("ANDROID_HOME"),
              os.path.join(os.environ.get("LOCALAPPDATA", ""), "Android", "Sdk"),
              os.path.expanduser("~/Library/Android/sdk"), os.path.expanduser("~/Android/Sdk")):
        if d:
            jars = glob.glob(os.path.join(d, "platforms", "android-*", "android.jar"))
            if jars:
                return max(jars, key=lambda p: int(re.sub(r"\D", "", os.path.basename(os.path.dirname(p))) or 0))
    sys.exit("no Android platform jar (set ANDROID_SDK)")


R8 = os.environ.get("R8_JAR") or newest("com.android.tools/r8/*/*/r8-*.jar")
SMALI_CP = os.environ.get("SMALI_CP") or os.pathsep.join(newest(p) for p in (
    "com.android.tools.smali/smali/*/*/smali-[0-9]*.jar",
    "com.android.tools.smali/smali-dexlib2/*/*/*.jar",
    "com.android.tools.smali/smali-util/*/*/*.jar",
    "org.antlr/antlr-runtime/*/*/antlr-runtime-*.jar",
    "com.google.guava/guava/*/*/guava-*android.jar",
    "org.jcommander/jcommander/*/*/jcommander-*.jar"))
ANDROID = android_jar()


# ---- Java source, read just enough: comments, literals, brackets.

def tokens(src):
    """(kind, text, start) with kind in: str, chr, word, num, sym. Comments dropped."""
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c.isspace():
            i += 1
        elif src.startswith("//", i):
            j = src.find("\n", i)
            i = n if j < 0 else j
        elif src.startswith("/*", i):
            j = src.find("*/", i + 2)
            i = n if j < 0 else j + 2
        elif src.startswith('"""', i):
            j = src.find('"""', i + 3)
            j = n if j < 0 else j + 3
            yield "text", src[i:j], i
            i = j
        elif c in "\"'":
            j = i + 1
            while j < n and src[j] != c:
                j += 2 if src[j] == "\\" else 1
            yield ("str" if c == '"' else "chr"), src[i:j + 1], i
            i = j + 1
        elif c.isalpha() or c in "_$":
            j = i
            while j < n and (src[j].isalnum() or src[j] in "_$"):
                j += 1
            yield "word", src[i:j], i
            i = j
        elif c.isdigit():
            j = i
            while j < n and (src[j].isalnum() or src[j] in "._"):
                j += 1
            yield "num", src[i:j], i
            i = j
        else:
            yield "sym", c, i
            i += 1


def members(src, open_at):
    """Members of the class body opening at src[open_at] == '{': (start, end) spans."""
    out = []
    depth = 0
    start = None
    # Brackets inside an expression at member level (annotation arguments, array
    # initializers): no body.
    paren = 0
    expr = 0
    prev = None
    for kind, text, at in tokens(src[open_at:]):
        at += open_at
        last, prev = prev, text
        if depth == 1 and kind == "sym" and text in "()":
            paren += 1 if text == "(" else -1
            continue
        if depth == 1 and kind == "sym" and text == "{" and (paren > 0 or expr > 0 or last in ("=", ",")):
            expr += 1
            continue
        if depth == 1 and kind == "sym" and text == "}" and expr > 0:
            expr -= 1
            continue
        if kind == "sym" and text == "{":
            depth += 1
            if depth == 1:
                start = at + 1
                continue
        elif kind == "sym" and text == "}":
            depth -= 1
            if depth == 0:
                if src[start:at].strip():
                    out.append((start, at))
                return out
            if depth == 1:
                out.append((start, at + 1))
                start = at + 1
                continue
        elif kind == "sym" and text == ";" and depth == 1:
            out.append((start, at + 1))
            start = at + 1
            continue
    return out


def body_brace(text):
    """Where a member's body opens: its first `{` outside parentheses (an annotation's
    arguments may hold braces) and comments; -1 if none."""
    paren = 0
    for kind, tx, at in tokens(text):
        if kind != "sym":
            continue
        if tx == "(":
            paren += 1
        elif tx == ")":
            paren -= 1
        elif tx == "{" and paren == 0:
            return at
    return -1


TYPE_DECL = re.compile(r"^(?:\s*@\w+(?:\([^)]*\))?)*\s*(?:(?:public|protected|private|static|final|abstract|strictfp|sealed|non-sealed)\s+)*(class|interface|enum|@interface|record)\s+(\w+)")


def java_string(lit):
    """The value of a Java string literal."""
    body = lit[1:-1]
    out = []
    i = 0
    while i < len(body):
        c = body[i]
        if c != "\\":
            out.append(c)
            i += 1
            continue
        e = body[i + 1] if i + 1 < len(body) else ""
        simple = {"n": "\n", "t": "\t", "r": "\r", "b": "\b", "f": "\f", "s": " ", "0": "\0", "\\": "\\", "'": "'", '"': '"'}
        if e == "u":
            j = i + 1
            while j < len(body) and body[j] == "u":
                j += 1
            out.append(chr(int(body[j:j + 4], 16)))
            i = j + 4
        elif e in "01234567" and e:
            j = i + 1
            while j < len(body) and j < i + 4 and body[j] in "01234567":
                j += 1
            out.append(chr(int(body[i + 1:j], 8)))
            i = j
        else:
            out.append(simple.get(e, e))
            i += 2
    return "".join(out)


INDENT = "    "


class Unreadable(Exception):
    pass


def value(toks):
    """A constant argument: string literals, ints, indent(..) joined with '+'."""
    parts = []
    i = 0
    expect = True
    while i < len(toks):
        kind, text, _ = toks[i]
        if not expect:
            if kind == "sym" and text == "+":
                expect = True
                i += 1
                continue
            raise Unreadable(text)
        if kind == "str":
            parts.append(java_string(text))
            i += 1
        elif kind == "num":
            parts.append(int(text.rstrip("lL"), 0))
            i += 1
        elif kind == "sym" and text == "-" and i + 1 < len(toks) and toks[i + 1][0] == "num":
            parts.append(-int(toks[i + 1][1].rstrip("lL"), 0))
            i += 2
        elif kind == "word" and text in ("indent", "TestUtils"):
            j = i
            if text == "TestUtils":
                if toks[i + 1][1] != "." or toks[i + 2][1] != "indent":
                    raise Unreadable(text)
                j = i + 2
            if toks[j + 1][1] != "(":
                raise Unreadable(text)
            if toks[j + 2][1] == ")":
                parts.append(INDENT)
                i = j + 3
            elif toks[j + 2][0] == "num" and toks[j + 3][1] == ")":
                parts.append(INDENT * int(toks[j + 2][1]))
                i = j + 4
            else:
                raise Unreadable(text)
        else:
            raise Unreadable(text)
        expect = False
    if expect or not parts:
        raise Unreadable("empty")
    if len(parts) == 1:
        return parts[0]
    if any(not isinstance(p, str) for p in parts):
        raise Unreadable("mixed")
    return "".join(parts)


def split_args(toks):
    args, cur, depth = [], [], 0
    for t in toks:
        if t[0] == "sym" and t[1] in "([{":
            depth += 1
        elif t[0] == "sym" and t[1] in ")]}":
            depth -= 1
        if t[0] == "sym" and t[1] == "," and depth == 0:
            args.append(cur)
            cur = []
        else:
            cur.append(t)
    if cur:
        args.append(cur)
    return args


CHECKS = {"containsOne", "contains", "doesNotContain", "countString", "containsLines", "containsLine",
          "containsOnlyOnce", "notContainsLine", "containsOneOf"}
STRIPS = {"removeBlockComments": "block_comments", "removeLineComments": "line_comments"}
# Calls in an assert chain that change nothing checked.
NEUTRAL = {"code", "print", "assertThat", "JadxAssertions"}
TARGETS = {"getClassNode", "getClassNodeFromSmali", "getClassNodeFromSmaliWithPkg", "getClassNodeFromSmaliWithPath",
           "getClassNodeFromSmaliFiles", "getClassNodeFromSmaliWithClsName", "searchCls"}
# Calls that set up how the test decompiles; kept for the runner to follow or skip.
OPTIONS = {"noDebugInfo", "disableCompilation", "allowWarnInCode", "enableDeobfuscation", "setFallback",
           "useJavaInput", "isJavaInput", "printLineNumbers", "printOffsets", "setResMap", "forceDecompiledCheck",
           "getArgs", "useDexInput", "useEclipseCompiler", "useTargetJavaVersion", "setOutputCFG",
           "disableInlineAssertions", "keepParentClassOnInnerClass", "printDisassemble"}


def read_test(body, helpers=frozenset()):
    """One test method body: its asserts (each with the comment stripping of its chain),
    target call, setup calls, and whether something checked could not be read
    (`partial`): an argument not constant, an assert call not known, a chain on the
    disassembly, or a call of a helper method of the test class (it may assert)."""
    toks = list(tokens(body))
    asserts, setup, target = [], [], None
    partial = False
    strip = []
    # Inside a chain on something other than the decompiled code: its calls are skipped.
    other = False
    i = 0
    paren = 0
    while i < len(toks):
        kind, text, _ = toks[i]
        if kind == "sym" and text == "(":
            paren += 1
        elif kind == "sym" and text == ")":
            paren -= 1
        elif kind == "sym" and text == ";" and paren == 0:
            strip, other = [], False
        if kind == "word" and i + 1 < len(toks) and toks[i + 1][1] == "(":
            # The call's arguments.
            depth, j = 0, i + 1
            while j < len(toks):
                if toks[j][1] == "(":
                    depth += 1
                elif toks[j][1] == ")":
                    depth -= 1
                    if depth == 0:
                        break
                j += 1
            inner = toks[i + 2:j]
            dotted = i > 0 and toks[i - 1][1] == "."
            if dotted and text == "disasmCode":
                other = True
                partial = True
            elif dotted and other:
                pass
            elif dotted and text in STRIPS:
                strip = strip + [STRIPS[text]]
            elif dotted and text in CHECKS:
                try:
                    a = [value(x) for x in split_args(inner)]
                    for c in check(text, a):
                        asserts.append({**c, "strip": strip} if strip else c)
                except (Unreadable, IndexError, ValueError):
                    partial = True
                i = j + 1
                continue
            elif text in TARGETS and target is not None:
                partial = True
            elif text == "searchCls" and target is None:
                # searchCls(<classes>, "name"): the name; the classes are the test's
                # smali files.
                try:
                    target = {"call": text, "args": [value(split_args(inner)[-1])]}
                except (Unreadable, IndexError, ValueError):
                    target = {"call": text, "args": None}
                    partial = True
            elif text in TARGETS and target is None:
                try:
                    a = []
                    for x in split_args(inner):
                        if len(x) == 3 and x[1][1] == "." and x[2][1] == "class":
                            a.append({"class": x[0][1]})
                        else:
                            a.append(value(x))
                    target = {"call": text, "args": a}
                except (Unreadable, IndexError, ValueError):
                    target = {"call": text, "args": None}
                    partial = True
            elif text in OPTIONS:
                setup.append(text)
            elif not dotted and text in helpers:
                partial = True
            elif dotted and text not in NEUTRAL and text not in TARGETS:
                # An assert this does not read (isEqualTo, containsSubsequence, ...).
                partial = True
        i += 1
    return {"asserts": asserts, "setup": sorted(set(setup)), "target": target, "partial": partial}


def check(name, a):
    """The asserts of one call (several for one taking any number of texts)."""
    if name in ("containsOne", "containsOnlyOnce"):
        return [{"count": 1, "text": a[0]}]
    if name == "contains":
        return [{"min": 1, "text": t} for t in a]
    if name == "doesNotContain":
        return [{"count": 0, "text": t} for t in a]
    if name == "countString":
        return [{"count": a[0], "text": a[1]}]
    if name == "containsLine":
        return [{"count": 1, "text": INDENT * a[0] + a[1]}]
    if name == "notContainsLine":
        return [{"count": 0, "text": INDENT * a[0] + a[1]}]
    if name == "containsLines":
        indent = 0
        if a and isinstance(a[0], int):
            indent, a = a[0], a[1:]
        if len(a) == 1:
            return [{"count": 1, "text": INDENT * indent + a[0]}]
        return [{"count": 1, "text": "\n".join((INDENT * indent + x) if x else "" for x in a)}]
    if name == "containsOneOf":
        return [{"one_of": a}]
    raise Unreadable(name)


# ---- Building the inputs.

def run(cmd, cwd=None):
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if r.returncode != 0:
        raise RuntimeError((r.stdout + r.stderr).strip()[-1500:])


def d8(classes_dir, out_dir):
    files = [os.path.relpath(p, classes_dir) for p in glob.glob(os.path.join(classes_dir, "**", "*.class"), recursive=True)]
    if not files:
        raise RuntimeError("no classes")
    os.makedirs(out_dir, exist_ok=True)
    run(["java", "-cp", R8, "com.android.tools.r8.D8", "--min-api", "26", "--no-desugaring", "--lib", ANDROID,
         "--output", out_dir, *files], cwd=classes_dir)


IMPORT_DROP = re.compile(r"^\s*import\s+(static\s+)?(org\.junit|jadx\.|org\.assertj|org\.jetbrains|org\.junit\.jupiter)[^;]*;\s*$", re.M)


# What check() methods call, enough for them to compile and run: the asserts throw
# AssertionError when they do not hold.
CHECKS_STUB = """package check;

public final class Assert {
    public static final class Of {
        final Object a;
        Of(Object a) { this.a = a; }
        static void must(boolean ok, String what) { if (!ok) throw new AssertionError(what); }
        static int size(Object a) {
            if (a instanceof java.util.Collection) return ((java.util.Collection<?>) a).size();
            if (a instanceof java.util.Map) return ((java.util.Map<?, ?>) a).size();
            if (a instanceof CharSequence) return ((CharSequence) a).length();
            if (a != null && a.getClass().isArray()) return java.lang.reflect.Array.getLength(a);
            throw new AssertionError("no size: " + a);
        }
        static boolean same(Object x, Object y) {
            if (x instanceof Object[] && y instanceof Object[]) return java.util.Arrays.deepEquals((Object[]) x, (Object[]) y);
            if (x != null && y != null && x.getClass().isArray() && y.getClass().isArray())
                return java.util.Arrays.deepEquals(new Object[] {x}, new Object[] {y});
            return java.util.Objects.equals(x, y);
        }
        public Of isEqualTo(Object e) { must(same(a, e), a + " != " + e); return this; }
        public Of isNotEqualTo(Object e) { must(!same(a, e), a + " == " + e); return this; }
        public Of isNull() { must(a == null, "not null: " + a); return this; }
        public Of isNotNull() { must(a != null, "null"); return this; }
        public Of isSameAs(Object e) { must(a == e, "not same"); return this; }
        public Of isNotSameAs(Object e) { must(a != e, "same"); return this; }
        public Of isTrue() { must(Boolean.TRUE.equals(a), "not true"); return this; }
        public Of isFalse() { must(Boolean.FALSE.equals(a), "not false"); return this; }
        public Of isInstanceOf(Class<?> c) { must(c.isInstance(a), "not a " + c); return this; }
        public Of hasSize(int n) { must(size(a) == n, "size " + size(a) + " != " + n); return this; }
        public Of isEmpty() { must(size(a) == 0, "not empty"); return this; }
        public Of isNotEmpty() { must(size(a) != 0, "empty"); return this; }
        public Of hasToString(String t) { must(String.valueOf(a).equals(t), a + " != " + t); return this; }
        public Of contains(Object... xs) {
            for (Object x : xs) {
                boolean in = a instanceof CharSequence ? a.toString().contains(String.valueOf(x))
                        : a instanceof java.util.Collection ? ((java.util.Collection<?>) a).contains(x)
                        : java.util.Arrays.asList(box(a)).contains(x);
                must(in, a + " lacks " + x);
            }
            return this;
        }
        public Of containsExactly(Object... xs) {
            Object[] have = a instanceof java.util.Collection ? ((java.util.Collection<?>) a).toArray() : box(a);
            must(java.util.Arrays.equals(have, xs), java.util.Arrays.toString(have) + " != " + java.util.Arrays.toString(xs));
            return this;
        }
        static Object[] box(Object a) {
            int n = java.lang.reflect.Array.getLength(a);
            Object[] o = new Object[n];
            for (int i = 0; i < n; i++) o[i] = java.lang.reflect.Array.get(a, i);
            return o;
        }
    }
    public static final class Num {
        final double a;
        Num(double a) { this.a = a; }
        public Num isEqualTo(double e) { Of.must(Double.compare(a, e) == 0 || a == e, a + " != " + e); return this; }
        public Num isNotEqualTo(double e) { Of.must(a != e, a + " == " + e); return this; }
        public Num isPositive() { Of.must(a > 0, a + " <= 0"); return this; }
        public Num isNegative() { Of.must(a < 0, a + " >= 0"); return this; }
        public Num isZero() { Of.must(a == 0, a + " != 0"); return this; }
        public Num isNotZero() { Of.must(a != 0, "0"); return this; }
        public Num isGreaterThan(double e) { Of.must(a > e, a + " <= " + e); return this; }
        public Num isLessThan(double e) { Of.must(a < e, a + " >= " + e); return this; }
    }
    public static final class Whole {
        final long a;
        Whole(long a) { this.a = a; }
        public Whole isEqualTo(long e) { Of.must(a == e, a + " != " + e); return this; }
        public Whole isNotEqualTo(long e) { Of.must(a != e, a + " == " + e); return this; }
        public Whole isPositive() { Of.must(a > 0, a + " <= 0"); return this; }
        public Whole isNegative() { Of.must(a < 0, a + " >= 0"); return this; }
        public Whole isZero() { Of.must(a == 0, a + " != 0"); return this; }
        public Whole isNotZero() { Of.must(a != 0, "0"); return this; }
        public Whole isGreaterThan(long e) { Of.must(a > e, a + " <= " + e); return this; }
        public Whole isLessThan(long e) { Of.must(a < e, a + " >= " + e); return this; }
    }
    public static final class Bool {
        final boolean a;
        Bool(boolean a) { this.a = a; }
        public Bool isTrue() { Of.must(a, "not true"); return this; }
        public Bool isFalse() { Of.must(!a, "not false"); return this; }
        public Bool isEqualTo(boolean e) { Of.must(a == e, a + " != " + e); return this; }
    }
    public static Of assertThat(Object a) { return new Of(a); }
    public static Whole assertThat(long a) { return new Whole(a); }
    public static Num assertThat(double a) { return new Num(a); }
    public static Bool assertThat(boolean a) { return new Bool(a); }
    public static void fail(String m) { throw new AssertionError(m); }
    public static void fail(String m, Throwable t) { throw new AssertionError(m, t); }
}
"""


def build_java(src, pkg, outer, keep, work, debug=True):
    head = IMPORT_DROP.sub("", src[:src.index(f"class {outer}")])
    head = re.sub(r"^(\s*package\s+[\w.]+\s*;)", r"\1\nimport static check.Assert.*;", head, count=1, flags=re.M)
    head = re.sub(r"^\s*@\w+(\([^)]*\))?\s*$", "", head, flags=re.M)
    head = re.sub(r"\b(public|abstract|final)(\s+(public|abstract|final))*$", "", head.rstrip())
    text = head + f"\npublic class {outer} {{\n" + "\n".join(keep) + "\n}\n"
    d = os.path.join(work, "src", *pkg.split("."))
    os.makedirs(d, exist_ok=True)
    path = os.path.join(d, outer + ".java")
    with open(path, "w", encoding="utf-8") as f:
        f.write(text)
    stub = os.path.join(work, "src", "check", "Assert.java")
    os.makedirs(os.path.dirname(stub), exist_ok=True)
    with open(stub, "w", encoding="utf-8") as f:
        f.write(CHECKS_STUB)
    cls = os.path.join(work, "classes")
    os.makedirs(cls, exist_ok=True)
    run(["javac", "-nowarn", "-proc:none", "-encoding", "UTF-8", *(["-g"] if debug else []), "--release", "8", "-cp", ANDROID, "-d", cls, path, stub])
    d8(cls, os.path.join(work, "dex"))


def smali_files(root, test_pkg, name, target):
    base = os.path.join(root, "jadx-core", "src", "test", "smali")
    pkg_dir = os.path.join(base, *test_pkg.split("."))
    call = target["call"] if target else None
    args = (target or {}).get("args") or []
    if call == "getClassNodeFromSmali" and not args:
        return [os.path.join(pkg_dir, name + ".smali")], f"{test_pkg}.{name}"
    if call == "getClassNodeFromSmaliWithPkg" and len(args) == 2:
        return [os.path.join(base, *args[0].split("."), args[1] + ".smali")], f"{args[0]}.{args[1]}"
    if call == "getClassNodeFromSmaliWithPath" and len(args) == 2:
        return [os.path.join(base, *re.split(r"[/\\]", args[0]), args[1] + ".smali")], args[1]
    if call == "getClassNodeFromSmaliWithClsName" and len(args) == 1:
        return [os.path.join(pkg_dir, name + ".smali")], args[0]
    if call == "getClassNodeFromSmali" and len(args) == 2:
        return [os.path.join(base, *re.split(r"[/\\]", args[0])) + ".smali"], args[1]
    if call == "getClassNodeFromSmaliFiles":
        if len(args) == 3:
            d = os.path.join(base, *args[0].split("."), args[1])
            return sorted(glob.glob(os.path.join(d, "*.smali"))), f"{args[0]}.{args[2]}"
        d = os.path.join(pkg_dir, name)
        cls = f"{test_pkg}.{args[0] if args else name}"
        return sorted(glob.glob(os.path.join(d, "*.smali"))), cls
    if call == "searchCls" and len(args) == 1:
        files = sorted(glob.glob(os.path.join(pkg_dir, name, "*.smali")))
        return files, by_name(files, args[0])
    raise RuntimeError(f"smali input not understood: {call}{args}")


def by_name(files, name):
    """The class of the smali files named `name`, in full or by its short name."""
    names = []
    for f in files:
        m = re.search(r"^\.class\s+(?:[\w-]+\s+)*L([^;]+);", open(f, encoding="utf-8").read(), re.M)
        if m:
            names.append(m.group(1).replace("/", "."))
    for n in names:
        if n == name:
            return n
    for n in names:
        if n.rsplit(".", 1)[-1] == name:
            return n
    raise RuntimeError(f"no class {name} in the smali files")


def harvest(root, out):
    tests_dir = os.path.join(root, "jadx-core", "src", "test", "java", "jadx", "tests", "integration")
    if os.path.isdir(out):
        shutil.rmtree(out)
    os.makedirs(out)
    skipped = {}
    done = 0
    scratch = out.rstrip("/\\") + ".work"
    os.makedirs(scratch, exist_ok=True)
    for path in sorted(glob.glob(os.path.join(tests_dir, "**", "*.java"), recursive=True)):
        rel = os.path.relpath(path, tests_dir).replace("\\", "/")
        category = rel.split("/")[0]
        name = os.path.splitext(os.path.basename(path))[0]
        key = f"{category}/{name}"
        src = open(path, encoding="utf-8").read()
        m = re.search(r"\bclass\s+" + re.escape(name) + r"\s+extends\s+(\w+)", src)
        if not m:
            skipped[key] = "not a test class"
            continue
        base = m.group(1)
        pm = re.search(r"^\s*package\s+([\w.]+)\s*;", src, re.M)
        if not pm:
            skipped[key] = "no package"
            continue
        pkg = pm.group(1)
        test_pkg = pkg.replace("jadx.tests.integration.", "")
        open_at = src.index("{", m.end())
        keep, methods = [], []
        class_nyi = "@NotYetImplemented" in src[:open_at]
        for s0, e0 in members(src, open_at):
            text = src[s0:e0]
            if TYPE_DECL.match(re.sub(r"^(\s*(//[^\n]*|/\*.*?\*/))*", "", text, flags=re.S)):
                keep.append(text)
                continue
            # The body's brace, past comments (which may hold braces of their own).
            body_at = body_brace(text)
            head = text[:body_at] if body_at >= 0 else text
            code_head = re.sub(r"/\*.*?\*/|//[^\n]*", "", head, flags=re.S)
            flat = code_head
            while re.search(r"\([^()]*\)", flat):
                flat = re.sub(r"\([^()]*\)", "", flat)
            mn = None if "=" in flat else re.search(
                r"[\w>\]?]\s+(\w+)\s*\((?:[^()]|\([^()]*\))*\)\s*(throws\s[\w.,\s]+)?$", code_head.strip())
            if mn and body_at >= 0:
                methods.append((mn.group(1), text[body_at:], bool(re.search(r"@(Test|TestWithProfiles)\b", code_head)),
                                "@NotYetImplemented" in code_head))
        helpers = frozenset(n for n, _, is_test, _ in methods if not is_test)
        tests = []
        for n, body, is_test, nyi in methods:
            if not is_test:
                continue
            t = read_test(body, helpers)
            t["name"] = n
            t["nyi"] = class_nyi or nyi
            tests.append(t)
        if not tests:
            skipped[key] = "no test method"
            continue
        work = tempfile.mkdtemp(prefix="corpus-", dir=scratch)
        try:
            # Each test's input, built once per distinct one: the compiled nested types
            # of the file, or a set of smali files.
            inputs = {}
            entries = []
            reasons = []
            for t in tests:
                target = t.pop("target")
                try:
                    if base == "SmaliTest" and target and target["call"] != "getClassNode":
                        files, cls = smali_files(root, test_pkg, name, target)
                        missing = [f for f in files if not os.path.isfile(f)]
                        if not files or missing:
                            raise RuntimeError(f"smali files missing: {missing or 'none'}")
                        ikey = ("smali", tuple(files))
                    elif base in ("IntegrationTest", "SmaliTest") and target and target["call"] == "getClassNode":
                        arg = (target.get("args") or [{}])[0]
                        if not isinstance(arg, dict):
                            raise RuntimeError("target class not a class literal")
                        cls = f"{pkg}.{name}${arg['class']}"
                        ikey = ("java", "noDebugInfo" not in t["setup"])
                    else:
                        raise RuntimeError(f"input not understood: {base} {target}")
                    if ikey not in inputs:
                        d = os.path.join(work, f"in{len(inputs)}")
                        if ikey[0] == "smali":
                            os.makedirs(os.path.join(d, "dex"))
                            run(["java", "-cp", SMALI_CP, "com.android.tools.smali.smali.Main", "assemble",
                                 "--api", "26", "-o", os.path.join(d, "dex", "classes.dex"), *ikey[1]])
                        else:
                            build_java(src, pkg, name, keep, d, debug=ikey[1])
                        dexes = sorted(glob.glob(os.path.join(d, "dex", "*.dex")))
                        if len(dexes) != 1:
                            raise RuntimeError(f"{len(dexes)} dex files")
                        inputs[ikey] = (f"in{len(inputs)}.dex" if inputs else "in.dex", dexes[0])
                    t["class"] = cls
                    t["input"] = inputs[ikey][0]
                    if not t["asserts"]:
                        t["partial"] = True
                    entries.append(t)
                except (RuntimeError, OSError, KeyError, IndexError) as e:
                    reasons.append(f"{t['name']}: {str(e)[:300]}")
            if not entries:
                raise RuntimeError("; ".join(reasons)[:500])
            dest = os.path.join(out, category, name)
            os.makedirs(dest)
            for fname, dex in inputs.values():
                shutil.copy(dex, os.path.join(dest, fname))
            info = {
                "check": bool(re.search(r"\bvoid\s+check\s*\(\s*\)", "\n".join(keep))),
                "tests": entries,
                "left_out": reasons,
            }
            with open(os.path.join(dest, "test.json"), "w", encoding="utf-8") as f:
                json.dump(info, f, indent=1, ensure_ascii=False)
            done += 1
        except (RuntimeError, OSError, KeyError, IndexError) as e:
            skipped[key] = str(e)[:500]
        finally:
            shutil.rmtree(work, ignore_errors=True)
        print(f"\r{done} built, {len(skipped)} skipped", end="", file=sys.stderr)
    print(file=sys.stderr)
    with open(os.path.join(out, "skipped.json"), "w", encoding="utf-8") as f:
        json.dump(skipped, f, indent=1, ensure_ascii=False)
    shutil.rmtree(scratch, ignore_errors=True)
    print(f"{done} tests built, {len(skipped)} skipped")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    harvest(sys.argv[1], sys.argv[2])
