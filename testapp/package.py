"""Packages built dex files into test inputs and writes out/cases.json.

Each case states what a correct decompiler does with it:
  "load": the listed dex files load in this order; "warn" lists the expected warning
          kinds (exactly these); "first_wins" maps a class to the dex it must come from.
  "error": the input is rejected with an error of "kind" (never a crash or hang).
  "partial": damaged input; loading what is readable or rejecting it are both correct,
          a crash, hang or silent success without a warning is not.
Malformed variants follow issues reported against jadx (numbers in "ref").
"""

import hashlib
import json
import struct
import sys
import zipfile
import zlib
from pathlib import Path

work, out = Path(sys.argv[1]), Path(sys.argv[2])
cases = []


def read(name):
    return (work / name).read_bytes()


def fix_header(d: bytearray) -> bytearray:
    """Recomputes signature and checksum."""
    d[12:32] = hashlib.sha1(d[32:]).digest()
    d[8:12] = struct.pack("<I", zlib.adler32(bytes(d[12:])) & 0xFFFFFFFF)
    return d


def apk(name, entries, expect, ref=None, compression=zipfile.ZIP_DEFLATED, zip64=False):
    path = out / name
    with zipfile.ZipFile(path, "w", compression) as z:
        for entry, data in entries:
            info = zipfile.ZipInfo(entry, date_time=(2020, 1, 1, 0, 0, 0))
            info.compress_type = compression
            with z.open(info, "w", force_zip64=zip64) as f:
                f.write(data)
    cases.append({"input": name, "ref": ref, **expect})
    return path


def raw(name, data, expect, ref=None):
    (out / name).write_bytes(bytes(data))
    cases.append({"input": name, "ref": ref, **expect})


java = {api: read(f"java-api{api}/classes.dex") for api in (21, 26, 28, 34)}
names, code, decl = read("names.dex"), read("code.dex"), read("decl.dex")
md1, md2, md10 = read("md1.dex"), read("md2.dex"), read("md10.dex")
LOAD = {"expect": "load"}

# Well-formed inputs.
JAVA_ASSERTS = {
    "t.gen.Generics": [
        "public class Generics<K extends java.lang.Comparable<K>, V extends java.lang.Number & java.io.Serializable> extends java.util.ArrayList<java.util.Map<K, java.util.List<V>>> implements java.util.function.Function<K, V> {",
        "public java.util.Map<? extends K, ? super V> wildcard;",
        "public java.util.List<?> unbounded;",
        "public java.util.List<java.lang.String>[] genericArray;",
        "public V[] typeVarArray;",
        "public java.util.Map<java.lang.String, java.util.Map<K, java.util.List<? extends V>>> nested;",
        "public static <T extends java.lang.Comparable<? super T>> T max(java.util.Collection<? extends T> v4) {",
        "public <R, E extends java.lang.Exception> R map(java.util.function.Function<? super V, ? extends R> v2, V v3) throws E {",
        "public t.gen.Generics<K, V>.Node<V> newNode() {",
        "public static <T> T[] same(T[] v0) {",
        "public static <T extends java.lang.Object & java.lang.Comparable<? super T>> void objectBound(java.util.List<? super T> v0) {",
    ],
    "t.gen.Generics$Node": ["public class Node<T extends V> {", "public T item;", "public t.gen.Generics<K, V>.Node<T> next;"],
    "t.gen.Generics$1Box": ["class Box implements java.util.function.Supplier<S> {", "public S held;", "public S get() {"],
    "t.gen.Generics$1": ["class AnonymousClass1 implements java.util.function.Supplier<java.util.Map<K, M>> {", "public java.util.Map<K, M> get() {"],
    "t.gen.Generics$Holder$Deep": ["public class Deep {", "public T value;"],
    "t.gen.Generics$Pair": ["public static class Pair<A, B> {", "public Pair(A v1, B v2) {"],
    "t.ann.Annotations": ["public void throwsMany() throws java.io.IOException, java.lang.InterruptedException, java.lang.IllegalStateException {"],
    "t.nest.Nesting$StaticNested$Deeper$Deepest": ["public static class Deepest {"],
    "t.nest.Nesting$Inner$InnerInner": ["public class InnerInner {"],
    "t.nest.Nesting$PrivateNested": ["private static class PrivateNested {"],
    "t.ann.Annotations$Runtime": ["public static @interface Runtime {"],
    "t.decl.Kinds$Marker": [
        "public static @interface Marker {",
        "public abstract int[] numbers() default {1, 2, 3};",
        "public abstract t.decl.Kinds.Planet planet() default t.decl.Kinds.Planet.EARTH;",
        "public abstract java.lang.Class<?> type() default java.lang.Object.class;",
        "public abstract java.lang.String value() default \"none\";",
    ],
    "t.decl.Kinds$Planet": ["public static enum Planet {"],
    "t.nest.Nesting$1Local": ["class Local {"],
    "t.nest.Nesting$2Local": ["class Local_1 {"],
}
for api, d in java.items():
    apk(f"java-api{api}.apk", [("classes.dex", d)], {**LOAD, "dexes": ["classes.dex"], "asserts": JAVA_ASSERTS})
# Output assertions: each class's file must contain every listed line (whitespace-trimmed).
NAME_ASSERTS = {
    "t.names.Members": [
        "public int a;",
        "public long a_1;",
        "public java.lang.String a_2;",
        "public static int fdo = 1;",
        "public static int f0x = 0;",
        "public static int ab = 0;",
        "public int a() {",
        "public long a_1() {",
        "public java.lang.String a_2() {",
        "public void mif() {",
        "public int toArgb8_81llA(long v2) {",
        "0002: iget-wide v1, v3, t.names.Members.a_1:long",
        "000a: invoke-static {v3}, t.names.Members.m$$Nest$mrun(t.names.Members):void",
    ],
    "t.names.SubMembers": [
        "public long a_1() {",
        "public void mif() {",
        "0000: invoke-virtual {v2}, t.names.SubMembers.a_1():long",
        "0003: invoke-virtual {v2}, t.names.SubMembers.a():int",
        "0006: iget-object v0, v2, t.names.SubMembers.a_2:java.lang.String",
        "0008: sget v0, t.names.SubMembers.fdo:int",
    ],
    "t.names.0abc": ["public class C0abc {"],
    "t.names.do": ["public class Cdo {"],
    "t.names.Outer$1": ["class AnonymousClass1 {"],
    "t.names.Outer$Outer": ["class Outer_1 {"],
    "t.names.Outer$run$1": ["class AnonymousClass1_1 {"],
    "t.names.Lone$Inner": ["public class Lone$Inner {"],
    "TopLevel": ["package defpackage;", "public class TopLevel {"],
    "t.native.X": ["package t.pnative;"],
    "t.1pkg.Y": ["package t.p1pkg;"],
    "t.pkg.Z": ["package t.pkg_1;"],
    "t.clash": ["public class clash_1 {"],
}
apk("smali-names.apk", [("classes.dex", names)], {**LOAD, "dexes": ["classes.dex"], "asserts": NAME_ASSERTS})
CODE_ASSERTS = {
    "t.smali.Annos": [
        "/* signature: Ljava/lang/Object;Ljava/lang/Runnable<TT; */",
        "public final class Annos implements java.lang.Runnable {",
        "/* signature: Ljava/util/Map<Ljava/lang/String;Ljava/lang/Integer;>; */",
        "public java.util.List mismatch;",
        "/* signature: ()TU; */",
        "public java.lang.Object undeclared() {",
        "public void run() throws java.io.IOException /* throws (not throwable): java.lang.String */ {",
    ],
    "t.smali.Annos$Values": ["public static @interface Values {", "public abstract long longValue() default 1L;"],
    "t.smali.Indy": [
        "0000: const-method-handle v0, invoke-static@java.lang.Integer.toString(int):java.lang.String",
        "0004: const-method-handle v0, static-get@java.lang.Integer.MAX_VALUE:int",
        "0006: const-method-handle v0, instance-put@t.smali.Indy.field:int",
        "0008: const-method-type v1, (int, long, java.lang.String[]):void",
        "0000: invoke-custom {v2, v3}, call_site@0(\"add\", (int, int):int, 7, \"extra\") bootstrap invoke-static@t.smali.Indy.bootstrap(java.lang.invoke.MethodHandles.Lookup, java.lang.String, java.lang.invoke.MethodType, int, java.lang.String):java.lang.invoke.CallSite",
        "0001: invoke-polymorphic {v3, v0}, java.lang.invoke.MethodHandle.invokeExact(java.lang.Object[]):java.lang.Object, (int):int",
    ],
}
apk("smali-code.apk", [("classes.dex", code)], {**LOAD, "dexes": ["classes.dex"], "asserts": CODE_ASSERTS})
# Each entry names the jadx issue it pins. "!line" must not appear in the class, "N*line" exactly N times.
DECL_ASSERTS = {
    "t.d.C": [  # 976
        "public void a() {",
        "1*@Override // t.d.B",
        "public static void s() {",
    ],
    "t.d.Ex": [  # 1188, 2441, 1026
        "1*@Override // java.lang.Throwable",
        "!@java.lang.Override",
        "public void thrower() throws t.d.MyEx, java.io.IOException /* throws (not throwable): java.lang.String, t.d.NotEx, java.lang.Exception[] */ {",
    ],
    "t.d.Ghost": [  # 1234, 1371
        "public abstract void setVisibility(int p0);",
        "!@Override",
        "public default int hello() {",
        "public static int make() {",
    ],
    "t.d.Same": [  # 1863, 15, 1195, 780
        "@t.d.Mark(\"ctor\")",
        "public void Same() {",
        "0005: invoke-virtual {v0}, t.d.Same.Same():void",
        "public static final java.lang.String SEPS = \"\\u2028\\u2029\\u3000\\ud7ff\\ufff0\\u0000\\u001f\\u007f\\u0085\";",
    ],
    "t.d.Weak": [  # 387
        "/* access modified from: protected */",
        "public void m() {",
        "/* access modified from: package-private */",
        "protected void p() {",
    ],
    "t.d.Holder$M": ["public static class M {"],  # 2903
    "t.d.Holder$I": ["public class I {"],
    "LonelyPriv": ["public class LonelyPriv {"],  # 729
}
apk("smali-decl.apk", [("classes.dex", decl)], {**LOAD, "dexes": ["classes.dex"], "asserts": DECL_ASSERTS})
apk(
    "all.apk",
    [("classes.dex", java[26]), ("classes2.dex", names), ("classes3.dex", code)],
    {**LOAD, "dexes": ["classes.dex", "classes2.dex", "classes3.dex"]},
)
raw("names.dex", names, {**LOAD, "dexes": ["names.dex"], "asserts": NAME_ASSERTS})

# Multi-dex: numeric order (classes10 after classes2), first definition wins, inner class in another dex.
apk(
    "multidex.apk",
    [("classes10.dex", md10), ("classes.dex", md1), ("classes2.dex", md2)],
    {**LOAD, "dexes": ["classes.dex", "classes2.dex", "classes10.dex"], "first_wins": {"t.md.Dup": "classes.dex"}, "warn": ["multidex_gap"]},
    ref=[2701, 164],
)
apk(
    "multidex-no-primary.apk",
    [("classes2.dex", md2), ("classes10.dex", md10)],
    {**LOAD, "dexes": ["classes2.dex", "classes10.dex"], "first_wins": {"t.md.Dup": "classes2.dex"}, "warn": ["multidex_gap"]},
)

# Zip-level variants.
apk("stored.apk", [("classes.dex", code)], {**LOAD, "dexes": ["classes.dex"]}, compression=zipfile.ZIP_STORED)
p = apk("zip64.apk", [("classes.dex", code)], {**LOAD, "dexes": ["classes.dex"]}, ref=[1962], zip64=True)
apk(
    "extra-entries.apk",
    [
        ("AndroidManifest.xml", b"\x03\x00\x08\x00"),
        ("assets/hidden.dex", names),
        ("Classes2.dex", names),
        ("classes1.dex", names),
        ("lib/classes.dex", names),
        ("classes.dex", code),
    ],
    {**LOAD, "dexes": ["classes.dex"], "note": "only root classes<N>.dex entries are app code"},
)
apk(
    "traversal.apk",
    [("../../evil/classes2.dex", names), ("classes.dex", code)],
    {**LOAD, "dexes": ["classes.dex"], "note": "path traversal entry is ignored, nothing written outside output"},
    ref=[187, 1310, 750],
)
apk("no-dex.apk", [("AndroidManifest.xml", b"\x03\x00\x08\x00"), ("res/a.txt", b"x")], {"expect": "error", "kind": "no_dex"}, ref=[1534])
apk(
    "bad-entry.apk",
    [("classes.dex", code), ("classes2.dex", b"not a dex file at all")],
    {**LOAD, "dexes": ["classes.dex"], "warn": ["skipped_entry"], "note": "bad dex entry is reported and skipped"},
    ref=[700],
)
# Junk before the zip (self-extracting stubs, signed bundles).
with open(out / "prefixed.apk", "wb") as f:
    f.write(b"MZ" + b"\0" * 4094)
    f.write((out / "smali-code.apk").read_bytes())
cases.append({"input": "prefixed.apk", "ref": None, **LOAD, "dexes": ["classes.dex"]})

# Dex header variants.
for ver in (b"035", b"037", b"038", b"039", b"040"):
    d = bytearray(code)
    d[4:7] = ver
    raw(f"version-{ver.decode()}.dex", fix_header(d), {**LOAD, "dexes": [f"version-{ver.decode()}.dex"]}, ref=[92, 144, 152, 188, 383, 1521])
d = bytearray(code)
d[8:12] = b"\0\0\0\0"
raw("bad-checksum.dex", d, {**LOAD, "dexes": ["bad-checksum.dex"], "warn": ["bad_checksum"]}, ref=[1343, 1385, 1490, 2014])
d = bytearray(code)
d[12:32] = b"\0" * 20
d[8:12] = struct.pack("<I", zlib.adler32(bytes(d[12:])) & 0xFFFFFFFF)
raw("bad-signature.dex", d, {**LOAD, "dexes": ["bad-signature.dex"], "note": "signature is not verified by ART either"})
d = bytearray(code)
d[0:8] = b"\0" * 8
raw("zero-magic.dex", d, {"expect": "error", "kind": "bad_magic"}, ref=[785])
d = bytearray(code)
d[40:44] = b"\0\0\0\0"
raw("zero-endian.dex", fix_header(d), {"expect": "error", "kind": "bad_endian"}, ref=[1999])
d = bytearray(code)
d[40:44] = struct.pack("<I", 0x78563412)
raw("big-endian.dex", fix_header(d), {"expect": "error", "kind": "bad_endian"})
d = bytearray(code)
d[32:36] = struct.pack("<I", 0x7FFFFFFF)
raw("huge-file-size.dex", fix_header(d), {**LOAD, "dexes": ["huge-file-size.dex"], "warn": ["file_size"], "truth": "code.dex"}, ref=[989, 2676, 2768])
raw("trailing.dex", bytearray(code) + b"\xff" * 333, {**LOAD, "dexes": ["trailing.dex"], "warn": ["bad_checksum", "file_size"]})
for cut in (0, 3, 4, 0x70 - 1):
    raw(f"truncated-{cut}.dex", code[:cut], {"expect": "error", "kind": "truncated"})
for cut in (0x70, len(code) // 2, len(code) - 1):
    raw(f"truncated-{cut}.dex", code[:cut], {"expect": "partial"})
# Out-of-range offsets in the header's string_ids table pointer.
d = bytearray(code)
d[60:64] = struct.pack("<I", 0x7FFFFFF0)
raw("string-ids-oob.dex", fix_header(d), {"expect": "error", "kind": "truncated"}, ref=[1342, 2424])

(out / "cases.json").write_text(json.dumps(cases, indent=1), encoding="utf-8")
