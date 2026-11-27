#!/usr/bin/env python3
"""Runs the corpus asserts (stage A) against the CLI's output.

    python -I tools/corpus/run.py <cli> <corpus-dir> <work-dir> [cli options...]

For each test method of each <corpus-dir>/<category>/<Test>/test.json (see
harvest.py): decompiles its input into <work-dir>, reads the file of its class, and
checks each assert (a count of a text, counting overlapping ones as the reference
does; at least one; exactly one of several), with the comments its chain strips taken
out first. Setup calls are followed where the CLI has the option (deobfuscation with
the reference's lengths; no debug info is in how harvest.py built the input); a test
needing another is counted apart ("options").
Prints per category: tests with every assert passing, failing, without output or
asserts, needing options, and expected failures (`nyi`, not in the others).
Writes <work-dir>/results.json. Options after the work dir go to the CLI (default:
-m simple).
"""
import collections
import json
import os
import re
import shutil
import subprocess
import sys

# Setup calls and the CLI options doing the same; None: nothing to do.
FOLLOWED = {"noDebugInfo": None, "enableDeobfuscation": ["--deobf", "--deobf-min", "2", "--deobf-max", "64"],
            "disableCompilation": None, "allowWarnInCode": None, "forceDecompiledCheck": None,
            "useDexInput": None, "disableInlineAssertions": None}


def class_file(root, cls):
    top = cls.split("$")[0]
    # A class in no package is written under `defpackage`.
    parts = top.split(".") if "." in top else ["defpackage", top]
    return os.path.join(root, "sources", *parts) + ".java"


def own_code(code, cls):
    """The code of class `cls` in `code` (its top-level class's file): for a nested one,
    its block alone, written as a top-level class after the file's `package` line and
    the `import` lines it uses, as the reference's tests check one (they make it top-level and write
    it by itself). The whole file for a top-level class, or a nested one not found by
    name (an anonymous one)."""
    lines = code.split("\n")
    lo, hi, pad = 0, len(lines), 0
    for name in cls.split("$")[1:]:
        head = re.compile(r"^( *)(?:[\w@.<>,\[\] ]+ )?(?:class|interface|enum|@interface|record) "
                          + re.escape(name) + r"\b")
        at = next(((i, m) for i in range(lo, hi) if (m := head.match(lines[i]))), None)
        if at is None:
            return code
        i, m = at
        ind = m.group(1)
        end = next((j for j in range(i + 1, hi) if lines[j].startswith(ind + "}")), None)
        if end is None:
            return code
        # Its annotations and the one-line comments over it (as `/* flags: synthetic */`),
        # on the lines right above its head.
        while i > lo and (lines[i - 1].startswith(ind + "@") or (
                lines[i - 1].startswith(ind + "/*") and lines[i - 1].rstrip().endswith("*/"))):
            i -= 1
        lo, hi, pad = i, end + 1, len(ind)
    if pad == 0 and lo == 0:
        return code
    body = [l[pad:] if l.startswith(" " * pad) else l.lstrip(" ") for l in lines[lo:hi]]
    text = "\n".join(body)

    def used(imp):
        # The name an import brings in (a wildcard's any), used in the block.
        name = imp.rstrip(";").split(".")[-1]
        return name == "*" or re.search(r"(?<![\w$])" + re.escape(name) + r"(?![\w$])", text) is not None

    package = [l for l in lines if l.startswith("package ")][:1]
    imports = [l for l in lines if l.startswith("import ") and used(l)]
    head = package + ([""] if package and imports else []) + imports
    return "\n".join(head + ([""] if head else []) + body) + "\n"


def count(code, text):
    """Occurrences of `text`, overlapping ones too."""
    n, at = 0, code.find(text)
    while at >= 0:
        n += 1
        at = code.find(text, at + 1)
    return n


def stripped(code, how):
    for h in how:
        if h == "block_comments":
            code = re.sub(r"/\*.*\*/", "", code)
        elif h == "line_comments":
            code = re.sub(r"//.*(?!$)", "", code)
    return code


def check(code, asserts):
    """Failed asserts of one test (each with what was found)."""
    failed = []
    for a in asserts:
        c = stripped(code, a.get("strip", []))
        if "one_of" in a:
            n = sum(count(c, t) for t in a["one_of"])
            if n != 1:
                failed.append({**a, "found": n})
            continue
        n = count(c, a["text"])
        if ("count" in a and n != a["count"]) or ("min" in a and n < a["min"]):
            failed.append({**a, "found": n})
    return failed


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    cli, corpus, work = sys.argv[1:4]
    opts = sys.argv[4:] or ["-m", "simple"]
    if os.path.isdir(work):
        shutil.rmtree(work)
    os.makedirs(work)
    per = collections.defaultdict(collections.Counter)
    results = {}
    for category in sorted(os.listdir(corpus)):
        cdir = os.path.join(corpus, category)
        if not os.path.isdir(cdir):
            continue
        for test in sorted(os.listdir(cdir)):
            tdir = os.path.join(cdir, test)
            meta = os.path.join(tdir, "test.json")
            if not os.path.isfile(meta):
                continue
            info = json.load(open(meta, encoding="utf-8"))
            done = {}
            for t in info["tests"]:
                key = f"{category}/{test}#{t['name']}"
                extra, skip = [], []
                for s in t["setup"]:
                    if s not in FOLLOWED:
                        skip.append(s)
                    elif FOLLOWED[s]:
                        extra += FOLLOWED[s]
                failed = []
                if skip:
                    status = "options"
                elif not t["asserts"]:
                    status = "no asserts"
                else:
                    run_key = (t["input"], tuple(extra))
                    if run_key not in done:
                        out = os.path.join(work, category, test, str(len(done)))
                        r = subprocess.run([cli, os.path.join(tdir, t["input"]), *opts, *extra, "-d", out,
                                            "--no-progress"], capture_output=True, text=True, encoding="utf-8",
                                           errors="replace")
                        done[run_key] = out if r.returncode == 0 else None
                    out = done[run_key]
                    path = class_file(out, t["class"]) if out else None
                    if not path or not os.path.isfile(path):
                        status = "no output"
                    else:
                        code = open(path, encoding="utf-8", errors="replace").read()
                        failed = check(own_code(code, t["class"]), t["asserts"])
                        status = "pass" if not failed else "fail"
                if t.get("nyi"):
                    status = "nyi " + status
                per[category][status] += 1
                results[key] = {"status": status, "partial": t["partial"], "failed": failed[:10],
                                "asserts": len(t["asserts"]), "skipped_setup": skip}
    total = collections.Counter()
    head = f"{'category':<14} {'pass':>5} {'fail':>5} {'none':>5} {'opts':>5} {'nyi':>5}"
    print(head)

    def row(name, c):
        nyi = sum(v for k, v in c.items() if k.startswith("nyi"))
        print(f"{name:<14} {c['pass']:>5} {c['fail']:>5} {c['no output'] + c['no asserts']:>5} "
              f"{c['options']:>5} {nyi:>5}")
    for category, c in sorted(per.items()):
        total.update(c)
        row(category, c)
    row("all", total)
    tested = total["pass"] + total["fail"]
    if tested:
        print(f"passing: {total['pass']}/{tested} ({100.0 * total['pass'] / tested:.2f}%)")
    with open(os.path.join(work, "results.json"), "w", encoding="utf-8") as f:
        json.dump({"summary": dict(total), "tests": results}, f, indent=1, ensure_ascii=False)


if __name__ == "__main__":
    main()
