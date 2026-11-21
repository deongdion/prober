#!/usr/bin/env python3
"""Compiles decompiled output with javac and reports how much of it compiles.

    python tools/javac_check.py <cli> <input.apk|dex> <work-dir> [cli options...]

Writes the sources to <work-dir>/src, runs javac over all of them at once (the
Android platform jar on the class path), and prints:
  - files compiled without an error, out of all files;
  - errors by kind (the message with names and types taken out), most first;
  - <work-dir>/errors.txt: javac's whole report; <work-dir>/summary.json.

Options after the input go to the CLI (default: -m simple).
Environment: ANDROID_SDK (else ANDROID_HOME or the usual places), JAVAC, JAVAC_MEM.
"""
import collections
import glob
import json
import os
import re
import shutil
import subprocess
import sys


def android_jar():
    for d in (os.environ.get("ANDROID_SDK"), os.environ.get("ANDROID_HOME"),
              os.path.join(os.environ.get("LOCALAPPDATA", ""), "Android", "Sdk"),
              os.path.expanduser("~/Library/Android/sdk"), os.path.expanduser("~/Android/Sdk")):
        if d:
            jars = glob.glob(os.path.join(d, "platforms", "android-*", "android.jar"))
            if jars:
                return max(jars, key=lambda p: int(re.sub(r"\D", "", os.path.basename(os.path.dirname(p))) or 0))
    sys.exit("no Android platform jar (set ANDROID_SDK)")


# Names, types and literals in a message, so that messages of one kind group together.
QUOTED = re.compile(r"'[^']*'|\"[^\"]*\"")


def kind(message):
    m = QUOTED.sub("_", message)
    head, sep, _ = m.partition(":")
    if sep and head in ("incompatible types", "bad operand types for binary operator",
                        "bad operand type", "method does not override or implement a method from a supertype"):
        return head
    return head if sep else m


def main():
    if len(sys.argv) < 4:
        sys.exit(__doc__)
    cli, apk, work = sys.argv[1:4]
    opts = sys.argv[4:] or ["-m", "simple"]
    src = os.path.join(work, "src")
    cls = os.path.join(work, "classes")
    for d in (src, cls):
        if os.path.isdir(d):
            shutil.rmtree(d)
    os.makedirs(cls)
    run = subprocess.run([cli, apk, *opts, "-d", src, "--no-progress"], capture_output=True, text=True)
    if run.returncode != 0:
        sys.exit(f"decompiling failed ({run.returncode}):\n{run.stderr[-2000:]}")
    files = sorted(glob.glob(os.path.join(src, "**", "*.java"), recursive=True))
    if not files:
        sys.exit("no Java files written")
    listing = os.path.join(work, "files.txt")
    with open(listing, "w", encoding="utf-8") as f:
        for p in files:
            f.write('"' + p.replace("\\", "/") + '"\n')
    javac = os.environ.get("JAVAC", "javac")
    mem = os.environ.get("JAVAC_MEM", "8g")
    cmd = [javac, f"-J-Xmx{mem}", "-nowarn", "-proc:none", "-encoding", "UTF-8", "-Xmaxerrs", "10000000",
           "-XDshould-stop.ifError=FLOW", "-XDshould-stop.ifNoError=FLOW",
           "-cp", android_jar(), "-d", cls, "@" + listing]
    out = subprocess.run(cmd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    report = out.stdout + out.stderr
    with open(os.path.join(work, "errors.txt"), "w", encoding="utf-8") as f:
        f.write(report)
    where = re.compile(r"^(.*\.java):(\d+): error: (.*)$")
    bad = collections.Counter()
    kinds = collections.Counter()
    example = {}
    for line in report.splitlines():
        m = where.match(line)
        if not m:
            continue
        path = os.path.normcase(os.path.abspath(m.group(1)))
        bad[path] += 1
        k = kind(m.group(3))
        kinds[k] += 1
        example.setdefault(k, f"{os.path.relpath(m.group(1), src)}:{m.group(2)}: {m.group(3)}")
    total = len(files)
    good = total - len(bad)
    errors = sum(kinds.values())
    print(f"files compiling: {good}/{total} ({100.0 * good / total:.2f}%), errors: {errors}")
    for k, n in kinds.most_common(40):
        print(f"  {n:8d}  {k}\n            e.g. {example[k][:200]}")
    summary = {"files": total, "compiling": good, "errors": errors, "kinds": dict(kinds.most_common())}
    with open(os.path.join(work, "summary.json"), "w", encoding="utf-8") as f:
        json.dump(summary, f, indent=1)


if __name__ == "__main__":
    main()
