"""Runs redex over every case in out/cases.json and checks it against ground truth.

Ground truth for code is AOSP dexdump (-d): per class, every method with code gives
registers/ins/outs, each instruction offset and opcode, payload offsets and sizes, and
try ranges with handler addresses. redex output is parsed back into classes by raw name
(the "renamed from" comment or the declared name plus nesting).

Usage: check.py <redex-cli> [case-name-substring]
Exit status 0 only if every check passes.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import io
import zipfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
OUT = HERE / "out"
CLI = sys.argv[1]
ONLY = sys.argv[2] if len(sys.argv) > 2 else ""
ERROR_TEXT = {"no_dex": "no dex entries", "bad_magic": "BadMagic", "bad_endian": "BadEndian", "truncated": "Truncated"}


def find_dexdump():
    if os.environ.get("DEXDUMP"):
        return os.environ["DEXDUMP"]
    for sdk in (os.environ.get("ANDROID_SDK"), os.environ.get("ANDROID_HOME"),
                os.path.join(os.environ.get("LOCALAPPDATA", ""), "Android", "Sdk"),
                os.path.expanduser("~/Library/Android/sdk"), os.path.expanduser("~/Android/Sdk")):
        if sdk and os.path.isdir(os.path.join(sdk, "build-tools")):
            for ver in sorted(os.listdir(os.path.join(sdk, "build-tools")), reverse=True):
                for exe in ("dexdump.exe", "dexdump"):
                    p = os.path.join(sdk, "build-tools", ver, exe)
                    if os.path.isfile(p):
                        return p
    sys.exit("dexdump not found; set DEXDUMP")


DEXDUMP = find_dexdump()


def desc_to_java(d):
    dims = len(d) - len(d.lstrip("["))
    d = d[dims:]
    prim = {"V": "void", "Z": "boolean", "B": "byte", "S": "short", "C": "char", "I": "int", "J": "long", "F": "float", "D": "double"}
    base = prim.get(d) or d[1:-1].replace("/", ".")
    return base + "[]" * dims


# ---------- dexdump ----------

def dexdump(path):
    """Classes from dexdump: {raw: {"methods": [method...], "fields": n, "flags": int}}."""
    text = subprocess.run([DEXDUMP, "-d", "-i", str(path)], capture_output=True, text=True, encoding="utf-8", errors="replace").stdout
    classes = {}
    cls = meth = None
    opened = -1  # section of a dex container (version 041), in dexdump's order
    in_catches = False
    section = "field"
    rng = (0, 0)
    for line in text.splitlines():
        if line.startswith("Opened "):
            opened += 1
        m = re.match(r"  Class descriptor  : '(.*)'", line)
        if m:
            cls = {"methods": [], "fields": 0, "section": opened}
            classes[desc_to_java(m.group(1))] = cls
            meth = None
            continue
        if cls is None:
            continue
        m = re.match(r"  Access flags      : 0x([0-9a-f]+)", line)
        if m:
            cls["flags"] = int(m.group(1), 16)
        if re.match(r"  (Static|Instance) fields", line):
            section = "field"
        elif re.match(r"  (Direct|Virtual) methods", line):
            section = "method"
        m = re.match(r"    #\d+\s+: \(in ", line)
        if m:
            if section == "field":
                cls["fields"] += 1
                meth = None
            else:
                meth = {"name": None, "code": None}
                cls["methods"].append(meth)
            in_catches = False
            continue
        if meth is None:
            continue
        m = re.match(r"      name          : '(.*)'", line)
        if m:
            meth["name"] = m.group(1)
        m = re.match(r"      (registers|ins|outs)\s+: (\d+)", line)
        if m:
            meth["code"] = meth["code"] or {"insns": [], "catches": []}
            meth["code"][m.group(1)] = int(m.group(2))
        m = re.match(r"[0-9a-f]{6}: [0-9a-f .]*\|([0-9a-f]{4}): (\S+)", line)
        if m and meth["code"] is not None:
            off, op = int(m.group(1), 16), m.group(2)
            pm = re.match(r"\|[0-9a-f]{4}: (?:packed-switch|sparse-switch|array)-data \((\d+) units\)", line[line.index("|"):])
            if pm:
                meth["code"]["insns"].append((off, "payload", int(pm.group(1))))
            else:
                meth["code"]["insns"].append((off, op))
        if re.match(r"      catches       : \d+", line):
            in_catches = True
        if in_catches:
            m = re.match(r"        0x([0-9a-f]{4}) - 0x([0-9a-f]{4})", line)
            if m:
                rng = (int(m.group(1), 16), int(m.group(2), 16))
            m = re.match(r"          (\S+) -> 0x([0-9a-f]{4})", line)
            if m:
                ty = "*" if m.group(1) == "<any>" else desc_to_java(m.group(1))
                meth["code"]["catches"].append((rng[0], rng[1], ty, int(m.group(2), 16)))
    return classes


# ---------- redex output ----------

DECL = re.compile(r"^(\s*)(?:(?:public|private|protected|static|final|abstract|/\* [a-z ]+ \*/) )*(?:class|interface|enum|@interface) (\S+?)(?:<|\s|\{|$)")
REN = re.compile(r"^\s*/\* renamed from: (\S+) \*/")
INSN = re.compile(r"^\s+([0-9a-f]{4}): (\S+)")
PAYLOAD = re.compile(r"^\s+([0-9a-f]{4}): /\* payload, (\d+) code units \*/")
REGS = re.compile(r"^\s+/\* registers: (\d+), ins: (\d+), outs: (\d+)")
CATCH = re.compile(r"^\s+catch (\S+) \{([0-9a-f]{4})\.\.([0-9a-f]{4})\} -> ([0-9a-f]{4})")
LOADED = re.compile(r"^\s*/\* loaded from: (\S+) \*/")


def parse_redex(root, display_to_raw):
    """{raw: {"bodies": [code...], "file": path, "loaded_from": dex, "display": name}}."""
    classes = {}
    for d, _, files in os.walk(root):
        for f in files:
            p = os.path.join(d, f)
            lines = open(p, encoding="utf-8", errors="replace").read().split("\n")
            pkg = ""
            stack = []  # (indent, raw)
            pending = {}
            body = None
            for ln, line in enumerate(lines):
                if line.startswith("package "):
                    pkg = line[8:].strip().rstrip(";")
                m = REN.match(line)
                if m:
                    pending["raw"] = m.group(1)
                    continue
                m = LOADED.match(line)
                if m:
                    pending["loaded"] = m.group(1)
                    continue
                m = DECL.match(line)
                if m and not INSN.match(line):
                    ind = len(m.group(1))
                    while stack and stack[-1][0] >= ind:
                        stack.pop()
                    name = m.group(2)
                    display = (stack[-1][2] + "." + name) if stack else ((pkg + "." if pkg else "") + name)
                    raw = display_to_raw.get(display, display)
                    # Nested classes omit origin comments equal to their outer class.
                    loaded = pending.get("loaded") or (classes[stack[-1][1]]["loaded_from"] if stack else None)
                    classes[raw] = {"bodies": [], "file": p, "loaded_from": loaded, "display": display,
                                    "renamed_from": pending.get("raw"), "span": [ln, len(lines)]}
                    stack.append((ind, raw, display))
                    pending = {}
                    body = None
                    continue
                # Comments before a member belong to it, not to the next class.
                if line.strip() and not line.strip().startswith(("/*", "@")):
                    pending = {}
                if not stack:
                    continue
                if line == " " * stack[-1][0] + "}":
                    classes[stack[-1][1]]["span"][1] = ln + 1
                    stack.pop()
                    body = None
                    continue
                owner = classes[stack[-1][1]]
                m = REGS.match(line)
                if m:
                    body = {"registers": int(m.group(1)), "ins": int(m.group(2)), "outs": int(m.group(3)), "insns": [], "catches": []}
                    owner["bodies"].append(body)
                    continue
                if body is None:
                    continue
                m = PAYLOAD.match(line)
                if m:
                    body["insns"].append((int(m.group(1), 16), "payload", int(m.group(2))))
                    continue
                m = INSN.match(line)
                if m:
                    body["insns"].append((int(m.group(1), 16), m.group(2)))
                    continue
                m = CATCH.match(line)
                if m:
                    body["catches"].append((int(m.group(2), 16), int(m.group(3), 16), m.group(1), int(m.group(4), 16)))
                    continue
                if line.strip() == "}":
                    body = None
    return classes


# ---------- checks ----------

def dex_entries(path):
    """(name, bytes) of the dex files a case loads, in its expected order."""
    if path.suffix == ".dex":
        return [(path.name, path.read_bytes())]
    out = []

    def walk(z, prefix):
        for n in z.namelist():
            data = z.read(n)
            if data[:2] == b"PK":
                walk(zipfile.ZipFile(io.BytesIO(data)), f"{prefix}{n}!")
            else:
                out.append((prefix + n, data))

    with zipfile.ZipFile(path) as z:
        walk(z, "")
    return out


def check_case(case, failures):
    name = case.get("name", case["input"])
    src = OUT / case["input"]
    extra = [a.replace("{OUT}", str(OUT)) for a in case.get("args", [])]
    dst = Path(tempfile.mkdtemp(prefix="redex-check-"))
    report_path = dst / "report.json"
    try:
        try:
            p = subprocess.run([CLI, str(src), "-d", str(dst / "o"), "--report", str(report_path), "--index", str(dst / "index.jsonl"), *extra],
                               capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=120)
        except subprocess.TimeoutExpired:
            failures.append(f"{name}: timed out")
            return
        err = p.stderr + p.stdout
        if "panicked" in err:
            failures.append(f"{name}: panic: {err.strip()[:300]}")
            return
        exp = case["expect"]
        report = json.loads(report_path.read_text(encoding="utf-8")) if report_path.exists() else None
        if exp == "error":
            if p.returncode == 0:
                failures.append(f"{name}: expected error {case['kind']}, got success")
            elif ERROR_TEXT[case["kind"]] not in err:
                failures.append(f"{name}: expected error {case['kind']}, got: {err.strip()[:200]}")
            return
        if exp == "partial":
            if p.returncode == 0 and not (report and (report["warnings"] or report["failed_classes"])):
                failures.append(f"{name}: damaged input loaded without any warning or failure")
            return
        want_exit = case.get("exit", 0)
        if p.returncode != want_exit:
            failures.append(f"{name}: exit {p.returncode}, expected {want_exit}: {err.strip()[:200]}")
            return
        if report is None:
            failures.append(f"{name}: expected load, got exit {p.returncode}: {err.strip()[:200]}")
            return
        # --zip must hold exactly the files of the directory output, byte for byte.
        zp = dst / "out.zip"
        z = subprocess.run([CLI, str(src), "--zip", str(zp), "--zip-level", "6", *extra], capture_output=True, text=True,
                           encoding="utf-8", errors="replace", timeout=120)
        if z.returncode != want_exit:
            failures.append(f"{name}: --zip failed: {(z.stderr + z.stdout).strip()[:200]}")
        else:
            src_root = dst / "o"
            on_disk = {f.relative_to(src_root).as_posix(): f.read_bytes() for f in src_root.rglob("*") if f.is_file()}
            with zipfile.ZipFile(zp) as zf:
                bad = zf.testzip()
                in_zip = {i.filename: zf.read(i) for i in zf.infolist()}
            if bad is not None:
                failures.append(f"{name}: --zip entry {bad} fails its CRC")
            if in_zip != on_disk:
                diff = sorted(set(in_zip) ^ set(on_disk)) or sorted(k for k in in_zip if in_zip[k] != on_disk.get(k))
                failures.append(f"{name}: --zip differs from directory output, e.g. {diff[:3]}")
        if report["dex_names"] != case["dexes"]:
            failures.append(f"{name}: dex order {report['dex_names']} != {case['dexes']}")
        got_warn = sorted(w["kind"] for w in report["warnings"])
        if got_warn != sorted(case.get("warn", [])):
            failures.append(f"{name}: warnings {got_warn} != {sorted(case.get('warn', []))}")
        if report["failed_classes"] or report["method_decode_errors"]:
            failures.append(f"{name}: {report['failed_classes']} failed classes, {report['method_decode_errors']} undecodable bodies")
        # Output files (relative to the output directory) must contain these lines; a line
        # starting with "!" must not appear. A name with "*" is a pattern: one file it
        # matches must pass.
        def file_errors(f, rel, lines):
            errs = []
            raw_lines = f.read_text(encoding="utf-8", errors="replace").split(chr(10))
            all_lines = [l.strip() for l in raw_lines]
            text = set(all_lines)
            indented = {l.rstrip() for l in raw_lines}
            # An XML attribute line may end its element: `a="b">` or `a="b"/>`.
            text |= {re.sub(r"/?>$", "", l) for l in text if not l.startswith("<")}
            # Each expected line: "line" must appear, "!line" must not, "N*line" exactly N
            # times (lines compared stripped); "=line" must appear with its indentation;
            # "~text" must not be in any line; ">a<newline>b": lines a and b follow each other;
            # "^re" a line must match regular expression re whole.
            for want_line in lines:
                if want_line.startswith(">"):
                    seq = want_line[1:].split(chr(10))
                    if not any(all_lines[i:i + len(seq)] == seq for i in range(len(all_lines))):
                        errs.append(f"{name}: {rel}: missing lines in a row: {seq!r}")
                    continue
                if want_line.startswith("^"):
                    if not any(re.fullmatch(want_line[1:], l) for l in all_lines):
                        errs.append(f"{name}: {rel}: no line matching: {want_line[1:]!r}")
                    continue
                if want_line.startswith("~"):
                    hit = next((l for l in all_lines if want_line[1:] in l), None)
                    if hit is not None:
                        errs.append(f"{name}: {rel}: unexpected text {want_line[1:]!r} in: {hit}")
                    continue
                if want_line.startswith("="):
                    if want_line[1:] not in indented:
                        errs.append(f"{name}: {rel}: missing indented line: {want_line[1:]!r}")
                    continue
                counted = re.match(r"^(\d+)\*(.*)$", want_line)
                if counted:
                    n, l = int(counted.group(1)), counted.group(2)
                    if all_lines.count(l) != n:
                        errs.append(f"{name}: {rel}: {all_lines.count(l)} times, not {n}: {l}")
                elif want_line.startswith("!"):
                    if want_line[1:] in text:
                        errs.append(f"{name}: {rel}: unexpected line: {want_line[1:]}")
                elif want_line not in text:
                    errs.append(f"{name}: {rel}: missing line: {want_line}")
            return errs

        for rel, lines in case.get("files", {}).items():
            # A pattern's lines must say what one file has, not only what none may.
            if "*" in rel and all(l[:1] in ("!", "~") for l in lines):
                failures.append(f"{name}: {rel}: a pattern with no line a file must have")
                continue
            paths = sorted((dst / "o").glob(rel)) if "*" in rel else [dst / "o" / rel]
            paths = [f for f in paths if f.is_file()]
            if not paths:
                failures.append(f"{name}: missing output file {rel}")
                continue
            errs = None
            for f in paths:
                e = file_errors(f, rel, lines)
                if not e or errs is None:
                    errs = e
                if not e:
                    break
            failures.extend(errs)
        for rel in case.get("absent", []):
            if (dst / "o" / rel).exists():
                failures.append(f"{name}: unexpected output file {rel}")
        if case.get("jvm"):
            # Each class is written with its head under the output name the index gives it.
            index = [json.loads(l) for l in (dst / "index.jsonl").read_text(encoding="utf-8").splitlines()]
            got = parse_redex(dst / "o" / "sources", {c["display"]: c["raw"] for c in index})
            for c in index:
                if c["raw"] not in got:
                    failures.append(f"{name}: {c['raw']} not written as {c['display']}")
            return

        # Ground truth: first definition of each class in load order.
        truth = {}
        origin = {}
        entries = dict(dex_entries(src))
        tmp = dst / "dex"
        tmp.mkdir()
        if case.get("container"):
            # A dex container: sections are listed by dexdump in file order.
            f = tmp / "container.dex"
            f.write_bytes(entries[case["dexes"][0]])
            for raw, c in dexdump(f).items():
                if raw not in truth:
                    truth[raw] = c
                    origin[raw] = case["dexes"][c["section"]]
        for dn in ([] if case.get("container") else case["dexes"]):
            f = tmp / dn.replace("/", "_").replace("..", "_")
            # Variants whose header dexdump rejects are checked against their source dex.
            f.write_bytes((OUT / ".work" / case["truth"]).read_bytes() if "truth" in case else entries[dn])
            for raw, c in dexdump(f).items():
                if raw not in truth:
                    truth[raw] = c
                    origin[raw] = dn
        index = [json.loads(l) for l in (dst / "index.jsonl").read_text(encoding="utf-8").splitlines()]
        got = parse_redex(dst / "o" / "sources", {c["display"]: c["raw"] for c in index})
        for c in index:
            g = got.get(c["raw"])
            if g is None:
                continue
            if Path(g["file"]).relative_to(dst / "o" / "sources").as_posix() != c["file"]:
                failures.append(f"{name}: {c['raw']} is in {g['file']}, index says {c['file']}")
            if g["renamed_from"] not in (None, c["raw"]):
                failures.append(f"{name}: {c['raw']} has renamed-from {g['renamed_from']}")
            if g["loaded_from"] != c["dex"]:
                failures.append(f"{name}: {c['raw']} loaded-from comment {g['loaded_from']}, index says {c['dex']}")
        if "unmatched" in case and report["unmatched_classes"] != case["unmatched"]:
            failures.append(f"{name}: unmatched classes {report['unmatched_classes']} != {case['unmatched']}")
        if "only" in case:
            # A class filter: only these top-level classes and their nested classes.
            keep = lambda r: any(r == o or r.startswith(o + "$") for o in case["only"])
            truth = {r: c for r, c in truth.items() if keep(r)}
        # Classes written as an enum constant's body have no declaration of their own.
        missing = sorted(set(truth) - set(got) - set(case.get("inlined", [])))
        # Classes the output adds (an interface's static block holder) are expected there.
        added = set(case.get("added", []))
        extra = sorted(set(got) - set(truth) - added)
        if added - set(got):
            failures.append(f"{name}: added classes not written: {sorted(added - set(got))}")
        if missing:
            failures.append(f"{name}: {len(missing)} classes missing from output, e.g. {missing[:5]}")
        if extra:
            failures.append(f"{name}: {len(extra)} unexpected classes, e.g. {extra[:5]}")
        for raw, want in truth.items():
            have = got.get(raw)
            if have is None:
                continue
            if have["loaded_from"] != origin[raw]:
                failures.append(f"{name}: {raw} loaded from {have['loaded_from']}, expected {origin[raw]}")
            if case.get("skip_bodies"):
                continue
            want_bodies = [m["code"] for m in want["methods"] if m["code"] is not None]
            if len(want_bodies) != len(have["bodies"]):
                failures.append(f"{name}: {raw}: {len(have['bodies'])} method bodies, expected {len(want_bodies)}")
                continue
            for i, (w, h) in enumerate(zip(want_bodies, have["bodies"])):
                where = f"{name}: {raw} body #{i}"
                for k in ("registers", "ins", "outs"):
                    if w.get(k) != h[k]:
                        failures.append(f"{where}: {k} {h[k]} != {w.get(k)}")
                if w["insns"] != h["insns"]:
                    diff = next((j for j, (a, b) in enumerate(zip(w["insns"], h["insns"])) if a != b), min(len(w["insns"]), len(h["insns"])))
                    failures.append(f"{where}: instruction #{diff}: got {h['insns'][diff:diff + 2]} expected {w['insns'][diff:diff + 2]}")
                wc = [(a, b, c) for a, b, _, c in w["catches"]]
                hc = [(a, b, c) for a, b, _, c in h["catches"]]
                if sorted(wc) != sorted(hc):
                    failures.append(f"{where}: catches {sorted(hc)} != {sorted(wc)}")
        for cls, lines in case.get("asserts", {}).items():
            g = got.get(cls)
            if g is None:
                failures.append(f"{name}: assert target {cls} not found")
                continue
            all_lines = open(g["file"], encoding="utf-8").read().split("\n")
            text = {l.strip() for l in all_lines}
            # The class's own lines, from its declaration to its closing brace (nested included).
            own = [l.strip() for l in all_lines[g["span"][0]:g["span"][1]]]
            for want_line in lines:
                m = re.match(r"^(!|(\d+)\*)(.*)$", want_line)
                if m and m.group(1) == "!":
                    if m.group(3) in own:
                        failures.append(f"{name}: {cls}: unexpected line: {m.group(3)}")
                elif m:
                    n = own.count(m.group(3))
                    if n != int(m.group(2)):
                        failures.append(f"{name}: {cls}: {n} times, want {m.group(2)}: {m.group(3)}")
                elif want_line not in text:
                    failures.append(f"{name}: {cls}: missing line: {want_line}")
        for cls, dex in case.get("first_wins", {}).items():
            if got.get(cls, {}).get("loaded_from") != dex:
                failures.append(f"{name}: {cls} should come from {dex}")
    finally:
        shutil.rmtree(dst, ignore_errors=True)


def main():
    cases = json.loads((OUT / "cases.json").read_text(encoding="utf-8"))
    failures = []
    n = 0
    for case in cases:
        if ONLY and ONLY not in case.get("name", case["input"]):
            continue
        n += 1
        before = len(failures)
        check_case(case, failures)
        status = "ok" if len(failures) == before else "FAIL"
        print(f"{status:4} {case.get('name', case['input'])}")
    print()
    for f in failures:
        print("  " + f)
    print(f"\n{n} cases, {len(failures)} failures")
    sys.exit(1 if failures else 0)


main()
