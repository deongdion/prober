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
        "public static <T extends java.lang.Comparable<? super T>> T max(java.util.Collection<? extends T> items /* v4 */) {",
        "public <R, E extends java.lang.Exception> R map(java.util.function.Function<? super V, ? extends R> f /* v2 */, V v /* v3 */) throws E {",
        "public t.gen.Generics<K, V>.Node<V> newNode() {",
        "public static <T> T[] same(T[] in /* v0 */) {",
        "public static <T extends java.lang.Object & java.lang.Comparable<? super T>> void objectBound(java.util.List<? super T> sink /* v0 */) {",
    ],
    "t.gen.Generics$Node": ["public class Node<T extends V> {", "public T item;", "public t.gen.Generics<K, V>.Node<T> next;"],
    "t.gen.Generics$1Box": ["class Box implements java.util.function.Supplier<S> {", "public S held;", "public S get() {"],
    "t.gen.Generics$1": ["class AnonymousClass1 implements java.util.function.Supplier<java.util.Map<K, M>> {", "public java.util.Map<K, M> get() {"],
    "t.gen.Generics$Holder$Deep": ["public class Deep {", "public T value;"],
    "t.gen.Generics$Pair": ["public static class Pair<A, B> {", "public Pair(A first /* v1 */, B second /* v2 */) {"],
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
    # A 64-bit literal (format 51l) keeps its register.
    "t.decl.Kinds$Planet": ["public static enum Planet {", "0002: const-wide v5, 0x41429d0a00000000 /* 4702493627203452928 */"],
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
    {
        **LOAD,
        "dexes": ["classes.dex", "assets/hidden.dex", "Classes2.dex", "classes1.dex", "lib/classes.dex"],
        "warn": ["extra_dex"] * 4,
        "note": "root classes<N>.dex first; other dex entries follow, reported as not loaded by Android",
    },
)
apk(
    "traversal.apk",
    [("../../evil/classes2.dex", names), ("classes.dex", code)],
    {
        **LOAD,
        "dexes": ["classes.dex", "../../evil/classes2.dex"],
        "warn": ["extra_dex"],
        "note": "path traversal entry is read as extra code; nothing is written outside the output",
    },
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

# Resources: decoded manifest, binary XML and values; renamed files of a shrunk APK.
def merged(apk_bytes, extra):
    """The entries of an APK plus `extra` (name, data) pairs."""
    import io
    with zipfile.ZipFile(io.BytesIO(apk_bytes)) as z:
        return [(n, z.read(n)) for n in z.namelist()] + extra


RES_FILES = {
    "resources/AndroidManifest.xml": [
        'package="t.res"',
        'android:versionCode="7"',
        'android:versionName="1.2 &amp; &quot;beta&quot;"',
        'android:label="@string/app_name"',
        'android:screenOrientation="portrait"',
        'android:configChanges="orientation|keyboardHidden"',
        'android:allowBackup="false"',
        '<action',
    ],
    "resources/res/values/strings.xml": [
        '<string name="app_name">Res Test</string>',
        r'<string name="quote">It\'s a \"test\" &amp; more</string>',
        '<string name="styled">Hello <b>bold</b> and <i>italic</i></string>',
        r'<string name="at">\@not_a_ref</string>',
        '<string name="unicode">한글 ✓</string>',
        # A string that looks like a file path is still a string.
        '<string name="path">res/raw/notafile</string>',
        # Spaces aapt would collapse stay quoted.
        '<string name="spaces">"  two  spaces "</string>',
        # Spans starting (or also ending) together nest properly; empty spans stay.
        '<string name="nest_start"><b><i>x</i>yy</b></string>',
        '<string name="nest_both"><b><i>xy</i></b></string>',
        '<string name="empty_span">a<b></b>c</string>',
    ],
    # Grammatical gender qualifier (API 34) keeps its own directory.
    "resources/res/values-v34/strings.xml": ['<string name="greet">Welcome v34</string>'],
    "resources/res/values-feminine-v34/strings.xml": ['<string name="greet">Willkommen</string>'],
    "resources/res/values-ko/strings.xml": ['<string name="app_name">리소스 테스트</string>'],
    "resources/res/values/plurals.xml": ['<item quantity="one">%d item</item>', '<item quantity="other">%d items</item>'],
    "resources/res/values/arrays.xml": ['<string-array name="names">', '<item>alpha</item>', '<integer-array name="nums">', '<item>-2</item>'],
    # aapt2 stores #abc as 0xffaabbcc; float dimens keep their format and precision.
    "resources/res/values/colors.xml": ['<color name="accent">#ff336699</color>', '<color name="short3">#abc</color>', '<color name="short4">#f0a8</color>'],
    "resources/res/values/dimens.xml": ['<item type="dimen" name="fl" format="float">1.0E-5</item>', '<item type="dimen" name="fl2" format="float">0.123456</item>',
                                         '<dimen name="pad">16dp</dimen>', '<dimen name="half">0.5sp</dimen>'],
    "resources/res/values-night-v29/colors.xml": ['<color name="accent">#ff112233</color>'],
    "resources/res/values/fractions.xml": ['<fraction name="part">50%</fraction>'],
    "resources/res/values/bools.xml": ['<bool name="flag">true</bool>'],
    "resources/res/values/integers.xml": ['<integer name="count">42</integer>'],
    "resources/res/values/ids.xml": ['<item type="id" name="marker" />', '<item type="id" name="title" />'],
    "resources/res/values/attrs.xml": ['<attr name="mode">', '<enum name="two" value="2" />', '<attr name="sides">', '<flag name="bottom" value="0x00000002" />'],
    "resources/res/values/styles.xml": ['<style name="Theme.Test" parent="@style/Base">', '<item name="android:windowNoTitle">true</item>', '<item name="android:colorAccent">@color/accent</item>',
                                         # Enum and flag values by name (masks may overlap: 0x15); strings escaped.
                                         '<item name="android:gravity">center|right</item>', '<item name="android:orientation">horizontal</item>',
                                         r'<item name="android:fontFamily">It\'s @font</item>'],
    "resources/res/layout/main.xml": [
        # Several names for one value: the last declared (as jadx).
        'android:layout_width="match_parent"',
        'android:orientation="vertical"',
        'android:gravity="top|left"',
        'android:padding="@dimen/pad"',
        'app:mode="two"',
        'app:sides="bottom|top"',
        'android:id="@id/title"',
        'android:textColor="?android:attr/textColorPrimary"',
        # Flags that share bits (the input class) still decode by name.
        'android:inputType="textMultiLine|textEmailAddress"',
    ],
    "resources/res/layout-land/main.xml": ['<FrameLayout'],
    "resources/res/drawable/shape.xml": ['android:shape="oval"', 'android:color="@color/accent"'],
    "resources/assets/readme.txt": ["plain asset"],
    "resources/res/raw/data.bin": [],
}
apk("res.apk", merged(read("res.apk"), [("classes.dex", code)]), {**LOAD, "dexes": ["classes.dex"], "files": RES_FILES})
apk("res-short.apk", merged(read("res-short.apk"), [("classes.dex", code)]), {**LOAD, "dexes": ["classes.dex"], "files": RES_FILES})

# Split APK bundles: the base APK holds code and resources; config splits follow it.
import io
def zip_bytes(entries):
    b = io.BytesIO()
    with zipfile.ZipFile(b, "w", zipfile.ZIP_DEFLATED) as z:
        for n, d in entries:
            z.writestr(zipfile.ZipInfo(n, date_time=(2020, 1, 1, 0, 0, 0)), d)
    return b.getvalue()
base = zip_bytes(merged(read("res.apk"), [("classes.dex", code)]))
split = zip_bytes([("AndroidManifest.xml", b"\x03\x00\x08\x00"), ("classes.dex", names)])
for ext in ("apks", "xapk"):
    apk(
        f"bundle.{ext}",
        [("split_config.xxhdpi.apk", split), ("base.apk", base), ("manifest.json", b"{}")],
        {**LOAD, "dexes": ["base.apk!classes.dex", "split_config.xxhdpi.apk!classes.dex"],
         "files": {"resources/AndroidManifest.xml": ['package="t.res"']}},
        ref=[1478],
    )

# APKPure-style XAPK: `<package>.apk` and `config.*.apk`, base named by manifest.json.
apk(
    "bundle-pkg.xapk",
    [("config.xxhdpi.apk", split), ("t.res.apk", base), ("manifest.json", b'{"package_name": "t.res"}')],
    {**LOAD, "dexes": ["t.res.apk!classes.dex", "config.xxhdpi.apk!classes.dex"],
     "files": {"resources/AndroidManifest.xml": ['package="t.res"'],
               "resources/res/values/strings.xml": ['<string name="app_name">Res Test</string>']}},
    ref=[1478],
)
# App bundle with a feature module: base first, then features.
apk(
    "two-modules.aab",
    [("feature/dex/classes.dex", names), ("base/dex/classes.dex", code),
     ("base/manifest/AndroidManifest.xml", b"\x0a\x00")],
    {**LOAD, "dexes": ["base/dex/classes.dex", "feature/dex/classes.dex"]},
    ref=[1478],
)
# Zip bomb: a 1100 MiB entry of zeros is refused, the rest is written.
bomb = io.BytesIO()
with zipfile.ZipFile(bomb, "w", zipfile.ZIP_DEFLATED) as z:
    for n, d in merged(read("res.apk"), [("classes.dex", code)]):
        z.writestr(n, d)
    with z.open(zipfile.ZipInfo("assets/zeros.bin", date_time=(2020, 1, 1, 0, 0, 0)), "w", force_zip64=True) as f:
        chunk = bytes(1 << 20)
        for _ in range(1100):
            f.write(chunk)
raw("bomb.apk", bomb.getvalue(), {**LOAD, "dexes": ["classes.dex"], "exit": 3,
                                  "absent": ["resources/assets/zeros.bin"]})
cases.append({"name": "all.apk -j 1", "input": "all.apk", "ref": None, **LOAD, "dexes": ["classes.dex", "classes2.dex", "classes3.dex"],
              "args": ["-j", "1"]})

# Dex container (version 041): every section is loaded, in file order.
big = read("big/classes.dex")
second = struct.unpack_from("<I", big, 32)[0]
raw("container-v41.dex", big, {**LOAD, "container": True, "dexes": ["container-v41.dex", f"container-v41.dex@{second:#x}"]})
apk("container-v41.apk", [("classes.dex", big)], {**LOAD, "container": True, "dexes": ["classes.dex", f"classes.dex@{second:#x}"]})

# Names: a ProGuard mapping, generated aliases (--deobf), Kotlin metadata.
obf = read("obf/classes.dex")
(out / "obf-mapping.txt").write_bytes(read("obf-mapping.txt"))
apk("obf.apk", [("classes.dex", obf)], {**LOAD, "dexes": ["classes.dex"]})
cases.append({
    "name": "obf.apk --mappings-path", "input": "obf.apk", "ref": None, **LOAD, "dexes": ["classes.dex"],
    "args": ["--mappings-path", "{OUT}/obf-mapping.txt"],
    "files": {"sources/t/code/Control.java": [
        "/* renamed from: d */",
        "public class Control {",
        "static final enum Color {",
        "public static final t.code.Control.Color RED;",
        "public static double arithmetic(int v5, long v6, float v8, double v9) {",
        # Source file and lines from the mapping, as R8 retrace resolves them.
        "/* source file: Control.java */",
        "// line 120",
    ]},
    "absent": ["sources/defpackage"],
})
cases.append({
    "name": "obf.apk --deobf", "input": "obf.apk", "ref": None, **LOAD, "dexes": ["classes.dex"],
    "args": ["--deobf"],
    # Which class R8 names so, and the numbers made names take, follow the other classes:
    # one class of a nested enum `a` whose constant `a` is named back `f<n>a`.
    "files": {"sources/defpackage/C*.java": [
        r"^/\* renamed from: [a-z]+ \*/",
        r"^public class C\d+[a-z]+ \{",
        r"^static final enum C\d+a \{",
        r"^public static final defpackage\.C\d+[a-z]+\.C\d+a f\d+a;",
    ]},
})
# --deobf: a made name takes none of a method of another dex name (unlike a mapping's).
raw("deobf.dex", read("deobf.dex"), {
    "name": "deobf.dex --deobf", **LOAD, "dexes": ["deobf.dex"], "args": ["--deobf"],
    "files": {"sources/p001t/deobf/Clash.java": [
        "public static int m1a_1(java.lang.Integer v1) {",
        "public static int m1a(java.lang.String v1) {",
    ]},
})
apk("kotlin.apk", [("classes.dex", read("kotlin.dex"))], {
    **LOAD, "dexes": ["classes.dex"],
    "files": {"sources/x/User.java": [
        "/* renamed from: a.b */",
        "public final class User {",
        "private final java.lang.String name;",
        "private final int age;",
        "private final int c;",
        "0005: iput v2, v0, x.User.age:int",
    ]},
})
cases.append({
    "name": "kotlin.apk --no-kotlin-names", "input": "kotlin.apk", "ref": None, **LOAD, "dexes": ["classes.dex"],
    "args": ["--no-kotlin-names"],
    "files": {"sources/a/b.java": ["public final class b {", "private final java.lang.String a;"]},
})

# Output selection: one class, a package pattern, a name that matches nothing (exit 3).
J26 = {**LOAD, "dexes": ["classes.dex"]}
cases.append({"name": "--class one", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["--class", "t.code.Control"], "only": ["t.code.Control"]})
cases.append({"name": "--class package", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["--class", "t.over.**"], "only": ["t.over.a.Base", "t.over.a.SamePackage", "t.over.b.Derived"]})
cases.append({"name": "--class missing", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["--class", "t.none.Missing"], "only": [], "exit": 3, "unmatched": ["t.none.Missing"]})
# Restructure mode: locals named from the local variable table (and kept, not written
# into their reads), the others by type; parameters keep their names.
cases.append({"name": "-m restructure names", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--class", "t.code.Control"], "only": ["t.code.Control"], "skip_bodies": True,
              "files": {"sources/t/code/Control.java": [
                  "public static double arithmetic(int a /* v8 */, long b /* v9 */, float c /* v11 */, double d /* v12 */) {",
                  ">double d2;" + chr(10) + "// line 119",
                  "if (!(x > 0.0d)) {",
                  "int i = ((a << 3) >>> 1) ^ (~a);",
                  "double x = ((((double) l) * d) + ((double) f)) - ((double) i);",
                  "d2 = -x;",
                  # A parameter named by the code keeps its name.
                  "public static long loops(int[] values /* v8 */) {",
                  # Locals the table starts right after the instruction writing them.
                  "long sum = 0L;",
                  "sum += (long) values[i];",
              ]}})
cases.append({"name": "-m restructure names anonymous", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--class", "t.code.Lambdas"], "only": ["t.code.Lambdas"],
              "skip_bodies": True,
              "files": {"sources/t/code/Lambdas.java": [
                  # A class without a name: named by its interface.
                  "AnonymousClass0 runnable = new AnonymousClass0(this);",
                  "AnonymousClass5 intUnaryOperator = new AnonymousClass5(this);",
              ]}})

cases.append({"name": "-m restructure null to overloads", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--class", "t.code.NullBox"], "only": ["t.code.NullBox"],
              "skip_bodies": True,
              "files": {"sources/t/code/NullBox.java": [
                  # A class type variable: bare; a method one: its erasure; a private class
                  # of the class: nameable.
                  "return put(null);",
                  "return b.put(null);",
                  "return many(null);", "int iBound = b.bound(null);", "int iChain = b.chain(null);", "return infer(null, l);", "return fade(i, (Runnable) null, \"a\");", "return mix((String) null, null, l);", "return bnd(null, l);", "int iLow = low((Object) null, s);", "int iLowExt = lowExt((Object) null, l);", "int iLowArg = lowArg((Object) null, l);", "int iSame = same((Object) null, s);", "int iLowArr = lowArr((Object) null, strArr);", "int iBoth = both((Number & Runnable) null, n);", "int iBoth1 = both1((Number & Runnable) null);", "int iChain2 = chain2((Number & Runnable) null);", "int i = iBoth + iBoth1 + iChain2 + sub2.m((Number) null);", "int i2 = i + sub3.m((Number & Runnable) null) + t.code.NullBox.CA.sm((Number & Runnable) null);", "int i3 = i2 + cp.m((Number & Runnable) null);", "int iSm = t.code.NullBox.IS.sm((Number & Runnable) null);", "return b.m((Number & Runnable) null);", "return c.m((Number) null);", "return q.m((Number) null);", "return r.m((Number) null);", "return m((Number & Runnable) null);", "return pm((Number & Runnable) null);",
                  "return pick((Object) null);",
                  "return hide((t.code.NullBox.Hidden) null);",
                  "this((String) null, 1);", "!String str = (String) null;",
              ]}})

cases.append({"name": "-m restructure null to overloads, members", "input": "java-api26.apk", "ref": None,
              **J26, "args": ["-m", "restructure", "--class", "t.code.pkga.ChUse"],
              "only": ["t.code.pkga.ChUse"], "skip_bodies": True,
              "files": {"sources/t/code/pkga/ChUse.java": [
                  # A package-private method not inherited past a class of another package;
                  # inherited within it.
                  "return b.m((Number) null);",
                  "return e.m((Number & Runnable) null);",
              ]}})

cases.append({"name": "-m restructure synchronized in a try", "input": "java-api26.apk", "ref": None,
              **J26, "args": ["-m", "restructure", "--class", "t.code.SyncTry"],
              "only": ["t.code.SyncTry"], "skip_bodies": True,
              "files": {"sources/t/code/SyncTry.java": [
                  # The lock taken last in a try of a checked catch, or of the same catches
                  # as the rethrow's: the try around the synchronized block.
                  ">try {" + chr(10) + "synchronized (l) {" + chr(10) + "// line 17",
                  ">try {" + chr(10) + "synchronized (obj) {" + chr(10) + "// line 29",
                  ">return z;" + chr(10) + "} catch (IOException e4) {",
                  ">return i2;" + chr(10) + "} catch (Throwable th3) {",
                  # Nested: the inner one's release of the outer lock after its block.
                  ">synchronized (obj) {" + chr(10) + "// line 40" + chr(10) + "Object obj2 = this.inner;" + chr(10) + "synchronized (obj2) {",
              ]},
})
cases.append({"name": "-m restructure arguments to overloads", "input": "java-api26.apk", "ref": None,
              **J26, "args": ["-m", "restructure", "--class", "t.code.ArgOver"],
              "only": ["t.code.ArgOver"], "skip_bodies": True,
              "files": {"sources/t/code/ArgOver.java": [
                  # Fits two overloads: cast to the called one's type; fits one: as it is;
                  # one cast enough: the rest as they are; a primitive as the conversion writes it.
                  r"^int t\d* = take\(\(F1\) b\);",
                  "int o = one(b);",
                  "int p = pair((F2) b, s);",
                  "int w = wide((long) i);",
                  # Fits more than one, the called one the most specific: as it is.
                  "int sp = spec(b);",
                  # An argument of its parameter's type as it is, the next cast.
                  "int tw = two(f, (F1) b);",
                  # The receiver's subtype's overload (a call Java would take); not a
                  # superclass's private one, nor an interface's static one; a `null` cast
                  # to its parameter's type counts as of that type.
                  "int bs = sub.m((Object) s);",
                  "int pq = pSub.q(s);",
                  "int is = impl.si(s);",
                  "int nu = nul(b, (String) null);",
                  # `super.m`: the superclass's members only.
                  "return super.m(s);",
                  "int ar = arr(bothArr);",
              ]}})

cases.append({"name": "-m restructure arguments to overloads, nested", "input": "java-api26.apk", "ref": None,
              **J26, "args": ["-m", "restructure", "--class", "t.code.pkgb.PrB"],
              "only": ["t.code.pkgb.PrB"], "skip_bodies": True,
              "files": {"sources/t/code/pkgb/PrB.java": [
                  # Within a nested class of a subclass of another package, a protected
                  # overload is a candidate too.
                  "this.got = PrB.this.m((Object) null) + PrB.this.m((Object) this.val$s);",
              ]}})

# Debug info: parameter and local names, source lines; and without it.
cases.append({"name": "-m simple", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["-m", "simple"], "skip_bodies": True,
              "files": {"sources/t/code/Control.java": [
                  "public static java.lang.String tryCatch(java.util.List<java.lang.String> items /* v4 */) {",
                  "// local v1: java.lang.StringBuilder sb",
                  "r1 = new java.lang.StringBuilder();",
                  "java.lang.RuntimeException r2_6;",
                  "r3_1 = r2_6.getMessage();",
                  "!// catch java.lang.IndexOutOfBoundsException",
                  "} catch (java.lang.IndexOutOfBoundsException e) {",
                  "r2_6 = e;",
                  "} catch (java.lang.Throwable e) {",
                  "1*} catch (java.lang.NumberFormatException e) {",
                  # Code a merged `try` takes in: one level in, as the statement.
                  "=" + " " * 40 + "r2_3 = (java.lang.String) r2_2;",
                  "!// try {",
                  "!// } end try",
                  "switch (v) {",
                  "case 0: {",
                  "return 10 /* 0xa */;",
                  "~goto ",
                  "// line 96",
                  "long r0;",
                  "r0 = r0 + r3_4;",
                  "r2 = r2 + 1;",
                  "if (r3_2 <= 1000 /* 0x3e8 */) {",
                  "C0003: while (true) {",
                  # Leaving a block holding just a loop is leaving the loop; a first
                  # test out of it is the loop's own; a last `continue` goes.
                  "if (r2 >= r3) break C0003;",
                  "!continue C0003;",
                  "!L0019: {",
                  "while (r2_1 < 3) {",
                  "C0025: while (r4 < 3) {",
                  "=" + " " * 12 + "r4 = r4 + 1;",
                  "C0020: while (true) {",
                  "L0024: {",
                  "!L001c:",
                  # `L: { if (c) break L; X }` as `if (!c) { X }`, nested by test.
                  "!L000e: {",
                  "=" + " " * 8 + "if (r0 != false) {",
                  "=" + " " * 16 + "return r0_2;",
                  "r2_1 = r2_1 - 1;",
                  "r3_1 = c / 3.0f;",
                  "r6_3 = r4_4 > 0.0d ? 1 : r4_4 == 0.0d ? 0 : -1;",
                  # An enum with its constants listed, its constructor without the name
                  # and ordinal, and nothing Java writes again; no last `return;` (an
                  # initializer may not have one).
                  "=" + " " * 4 + "static enum Color {",
                  ">RED," + chr(10) + "GREEN," + chr(10) + "BLUE;",
                  "~RED = r0;",
                  "~$VALUES",
                  "~$values()",
                  "~Color valueOf(",
                  "r0_3 = t.code.Control.Color.values();",
                  "private Color() {",
                  "~super(v1, v2);",
                  "!return;",
                  # A `new` array filled right after: one array creation.
                  "r0 = new int[]{5, 4, 3, 2, 1, 0, -1, 100000 /* 0x186a0 */};",
                  "~fill_array_data",
              ],
              # A constructor's declarations come after its first statement `super(...)`.
              "sources/t/decl/Kinds.java": [
                  ">super();" + chr(10) + "java.lang.IllegalArgumentException r0;",
              ],
              # A char held in an int variable passed where a char goes.
              "sources/t/code/Lambdas.java": [
                  "r1_2 = java.lang.Character.valueOf((char) r1_1);",
              ],
              "sources/t/consts/Constants.java": [
                  "r0_1 = new long[]{1L, -1L, 9223372036854775807L};",
                  "r0_2 = new double[]{0.5d, -1.25d, Double.NaN};",
                  "r0_3 = new char[]{'a', 'b', '\\n'};",
              ],
              # Bridges only calling the method they stand for go (a compiler writes
              # them again): with the same parameter types, or with others when the
              # class is declared with type arguments for a supertype.
              "sources/t/over/b/Derived.java": [
                  "public java.lang.String covariant() {",
                  "~covariant_1(",
                  "~get_1(",
                  "public int compareTo(t.over.b.Derived o /* v2 */) {",
                  "~compareTo(java.lang.Object",
                  # The method a bridge left out calls overrides what the bridge did.
                  ">@Override // java.lang.Comparable" + chr(10)
                  + "public int compareTo(t.over.b.Derived o /* v2 */) {",
              ],
              "sources/t/nest/Nesting.java": [
                  "/* synthetic bridge */ static int m$$Nest$fgetvalue(t.nest.Nesting v0) {",
              ]}})
# A mapping file naming an enum constant's field unchanged (the field keeps its name) and
# a method as another dex name's methods are named.
(out / "enum-mapping.txt").write_text("t.smali.Obf -> t.smali.Obf:\n    t.smali.Obf za -> za\n"
                                      "t.smali.NullArg -> t.smali.NullArg:\n    int mdo(java.lang.Integer) -> do\n    int mfor(java.lang.Character) -> z\n    int mdo(java.lang.Long) -> y\n    int mdo_2(java.lang.Float) -> zz\n",
                                      encoding="utf-8")
cases.append({"name": "-m simple smali --mappings-path", "input": "smali-code.apk", "ref": None, **J26,
              "inlined": ["t.smali.Mood$1", "t.smali.Pair$1", "t.smali.Pair$2", "t.smali.SnE$1"],
              "added": ["t.smali.IfInit.$Init", "t.smali.ThrowerInit.$Init"],
              "args": ["-m", "simple", "--mappings-path", "{OUT}/enum-mapping.txt"], "skip_bodies": True,
              "files": {"sources/t/smali/Obf.java": [
                  "public static final t.smali.Obf za;",
                  "public static final t.smali.Obf BLUE;",
              ],
              # A name from the mapping is the one given, overloads of another dex name or not.
              # A slot of the constants' array stored twice: still their array.
              "sources/t/smali/SlotTwice.java": [">public enum SlotTwice {" + chr(10) + "A," + chr(10) + "B;"],
              "sources/t/smali/NullArg.java": ["public static int mdo(java.lang.Integer v1) {",
                                               "public static int mdo_4(java.lang.String v1) {", "public static int mdo_3(java.lang.Long v1) {",
                                               "public static int mdo_2(java.lang.Float v1) {",
                                               "public static int mfor(java.lang.Character v1) {",
                                               "public static int mfor_1(java.lang.String v1) {"]}})
# Out of lookup work from the first call: calls written as of methods not known, the
# parameters of a wildcard type left uncast (what tells overloads apart is not all known).
cases.append({"name": "-m simple --max-lookups", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "1", "--class", "t.smali.RawUse"],
              "only": ["t.smali.RawUse"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/RawUse.java": ["t.smali.RawUse.take(v1);", "0*(java.util.List) v1",
                                                        "0*(java.lang.Object) v1"]}})
# Out of lookup work between two calls of overloads (the amount tuned to this method: the
# first call's types read, the second's not): neither cast, as by the first alone the
# second would call `pick(List)`. That it runs out between them shows in the names: the
# first looked up, the second (`pick` is renamed in another class) not. (Without the
# check that every call's types were read, 85 to 195 give the cast; 140 is between.)
cases.append({"name": "-m simple --max-lookups, partway", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "140", "--class", "t.smali.RawPart"],
              "only": ["t.smali.RawPart"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/RawPart.java": [
                  "1*t.smali.RawPart.pick(v0);",
                  "t.smali.RawPart.pick /* name as in the dex: out of lookup work */(v0);",
                  "0*(java.util.List) v0"]}})
# All the lookup work the class takes, and no more: none refused, no warning (the amount
# what this method takes; one less warns).
cases.append({"name": "-m simple --max-lookups, all of it", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "236", "--class", "t.smali.RawPart"],
              "only": ["t.smali.RawPart"], "skip_bodies": True,
              "files": {"sources/t/smali/RawPart.java": ["2*t.smali.RawPart.pick(v0);"]}})
cases.append({"name": "-m simple --max-lookups, all but one", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "235", "--class", "t.smali.RawPart"],
              "only": ["t.smali.RawPart"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/RawPart.java": ["t.smali.RawPart.pick(v0);"]}})
# A cast and a store Java takes as they are; with the lookup work out, through Object.
cases.append({"name": "-m simple casts", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--class", "t.smali.CastOut"],
              "only": ["t.smali.CastOut"], "skip_bodies": True,
              "files": {"sources/t/smali/CastOut.java": ["r0 = (java.lang.String) v0;", "v1[0] = v2;",
                                                         "0*(java.lang.Object) v0", "0*java.lang.Object[]"]}})
cases.append({"name": "-m simple --max-lookups, casts", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "1", "--class", "t.smali.CastOut"],
              "only": ["t.smali.CastOut"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/CastOut.java": ["r0 = (java.lang.String) (java.lang.Object) v0;",
                                                         "((java.lang.Object[]) v1)[0] = v2;"]}})
# With the lookup work out, what Java takes is not known: each store through Object[],
# each erased local returned as a type variable cast through Object (Java takes both
# whatever the types); one of the erasure (Object) cast as it is.
cases.append({"name": "-m simple --max-lookups, stores and returns", "input": "smali-code.apk", "ref": None,
              **J26, "args": ["-m", "simple", "--max-lookups", "1", "--class", "t.smali.StoreVia"],
              "only": ["t.smali.StoreVia"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/StoreVia.java": ["4*((java.lang.Object[]) v1)[0] = v2;",
                                                         "0*v1[0] = v2;", "1*return (T) v0;",
                                                         "3*return (T) (java.lang.Object) v0;", "1*return v0;",
                                                         "return (T) named;"]}})
# A declaration's overrides are found within a bound of their own, not the lookup work:
# with as little as 1 of it, none taken (no warning), `@Override` and the access widened.
cases.append({"name": "--max-lookups, overrides", "input": "smali-decl.apk", "ref": None, **LOAD,
              "dexes": ["classes.dex"], "args": ["--max-lookups", "1", "--class", "t.d.Weak"],
              "only": ["t.d.Weak"], "skip_bodies": True,
              "files": {"sources/t/d/Weak.java": [
                  ">@Override // t.d.AbsBase" + chr(10) + "/* access modified from: protected */" + chr(10) + "public void m() {",
                  ">@Override // t.d.AbsBase" + chr(10) + "/* access modified from: package-private */" + chr(10) + "protected void p() {"]}})
# Bridges with the lookup work out: still found by what they override, so left out, the
# covariant method written once under its own name.
cases.append({"name": "--max-lookups, bridges", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--max-lookups", "1", "--class", "t.over.b.Derived"],
              "only": ["t.over.b.Derived"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/over/b/Derived.java": [
                  "0*bridge", "0*clone_1", "1*protected Derived clone() {",
                  "1*public int compareTo(Derived o /* v2 */) {", "1*public String get() {"]}})
# Annotation elements differing in return type only, one renamed: each by the name it is
# declared with, the value's type telling them apart; with the lookup work out, the dex's,
# noted.
cases.append({"name": "-m simple renamed elements", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--class", "t.smali.AnRUse"],
              "only": ["t.smali.AnRUse"], "skip_bodies": True,
              "files": {"sources/t/smali/AnRUse.java": ["@t.smali.AnR(v = 1)", "@t.smali.AnR(v_1 = \"s\")"]}})
cases.append({"name": "-m simple --max-lookups, renamed elements", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "1", "--class", "t.smali.AnRUse"],
              "only": ["t.smali.AnRUse"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/AnRUse.java": [
                  "@t.smali.AnR(v /* name as in the dex: out of lookup work */ = 1)",
                  "@t.smali.AnR(v /* name as in the dex: out of lookup work */ = \"s\")"]}})
# Renamed members (differing in type only) named by a body: their names, and with the
# lookup work out, the dex's, each noted (in the instructions listed too).
cases.append({"name": "-m simple renamed uses", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--class", "t.smali.RenOut"],
              "only": ["t.smali.RenOut"], "skip_bodies": True,
              "files": {"sources/t/smali/RenOut.java": ["t.smali.RenOut.m();", "t.smali.RenOut.m_1();",
                                                        "r0 = t.smali.RenOut.f;", "r0_1 = t.smali.RenOut.f_1;",
                                                        "0*out of lookup work"]}})
cases.append({"name": "-m simple --max-lookups, renamed", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "1", "--class", "t.smali.RenOut"],
              "only": ["t.smali.RenOut"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/RenOut.java": [
                  "2*t.smali.RenOut.m /* name as in the dex: out of lookup work */();",
                  "r0 = t.smali.RenOut.f /* name as in the dex: out of lookup work */;",
                  "r0_1 = t.smali.RenOut.f /* name as in the dex: out of lookup work */;", "0*m_1", "0*f_1"]}})
cases.append({"name": "--max-lookups, renamed listed", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["--max-lookups", "1", "--class", "t.smali.RenOut"],
              "only": ["t.smali.RenOut"], "skip_bodies": True, "warn": ["lookups_out"],
              "files": {"sources/t/smali/RenOut.java": [
                  "0003: invoke-static {}, t.smali.RenOut.m /* name as in the dex: out of lookup work */():java.lang.String",
                  "0008: sget-object v0, t.smali.RenOut.f /* name as in the dex: out of lookup work */:java.lang.String"]}})
# No limit (0): nothing runs out.
cases.append({"name": "--max-lookups 0", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-lookups", "0", "--class", "t.smali.RenOut"],
              "only": ["t.smali.RenOut"], "skip_bodies": True,
              "files": {"sources/t/smali/RenOut.java": ["t.smali.RenOut.m_1();", "0*out of lookup work"]}})
# A boolean converted from int (Java converts none): the 1 or 0 of the type, as the
# boolean is; of a narrow type, int's (its variable is of int); of a constant, the 1 or 0
# alone. An int's, cast.
cases.append({"name": "-m restructure boolean conversions", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--class", "t.smali.BoolConv"],
              "only": ["t.smali.BoolConv"], "skip_bodies": True,
              "files": {"sources/t/smali/BoolConv.java": [
                  "int i = z ? 1 : 0;", "takeB((byte) i);", "takeF(z ? 1.0f : 0.0f);", "takeJ(z ? 1L : 0L);",
                  "takeD(z ? 1.0d : 0.0d);", "int i2 = z ? 1 : 0;", "takeC((char) i2);", "int i3 = z ? 1 : 0;",
                  "takeS((short) i3);", "takeF((this.on & z) ? 1.0f : 0.0f);", "takeF((float) i);",
                  "takeF(1.0f);", "0*true ?", "0*1 ?", "takeF((float) 1);", "takeJ((long) 0);",
                  "0*(byte) z", "0*(float) z", "0*(long) z", "0*(double) z", "0*(char) z", "0*(short) z"]}})
# The same in simple mode: a constant of a boolean's variable, its 1 or 0 alone.
cases.append({"name": "-m simple boolean conversions", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--class", "t.smali.BoolConv"],
              "only": ["t.smali.BoolConv"], "skip_bodies": True,
              "files": {"sources/t/smali/BoolConv.java": ["r1 = 1.0f;", "r1 = 0.0f;", "r1_1 = r0 ? 1.0f : 0.0f;",
                                                          "0*true ?", "0*false ?"]}})
# Tidying out of work: the body as before it, every pass's change dropped.
cases.append({"name": "-m restructure --max-tidy-work", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--max-tidy-work", "1", "--class", "t.smali.Untidy"],
              "only": ["t.smali.Untidy"], "skip_bodies": True,
              "files": {"sources/t/smali/Untidy.java": ["int r0;", "int r0_1;", "0*int iF"]}})
# Out of work part of the way through (the amounts tuned to these methods): what the
# passes made dropped, in each place they run. The body's own (a copy of this taken out),
# the checked exceptions' (sneaked) and restructure mode's (names).
cases.append({"name": "-m simple --max-tidy-work, body", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-tidy-work", "1", "--class", "t.smali.ThisMoved"],
              "only": ["t.smali.ThisMoved"], "skip_bodies": True,
              "files": {"sources/t/smali/ThisMoved.java": ["r0 = this;"]}})
cases.append({"name": "-m simple --max-tidy-work, checked", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "simple", "--max-tidy-work", "5", "--class", "t.smali.Thrower"],
              "only": ["t.smali.Thrower"], "skip_bodies": True,
              "files": {"sources/t/smali/Thrower.java": ["~$sneakyThrow"]}})
cases.append({"name": "-m restructure --max-tidy-work, names", "input": "smali-code.apk", "ref": None, **J26,
              "args": ["-m", "restructure", "--max-tidy-work", "320", "--class", "t.smali.LockGap"],
              "only": ["t.smali.LockGap"], "skip_bodies": True,
              "files": {"sources/t/smali/LockGap.java": ["public int m1(boolean v4) {"]}})
# Values read once written where they are read (restructure mode).
cases.append({"name": "-m restructure smali", "input": "smali-code.apk", "ref": None, **J26,
              "inlined": ["t.smali.Mood$1", "t.smali.Pair$1", "t.smali.Pair$2", "t.smali.SnE$1"],
              "added": ["t.smali.IfInit.$Init", "t.smali.ThrowerInit.$Init"],
              "args": ["-m", "restructure"], "skip_bodies": True,
              "files": {
                  # A synchronized method's own lock on this, taken for the whole call: left
                  # out; kept where its instructions do more (b to g), and a handler throwing into
                  # another range (h);
                  # one reaching the release by goto goes (i); a loop after the release (spin)
                  # and a release through a copy of this (j) or of a copy (k) keep it. A static one's on
                  # its class: left out (sa, sb); kept on another class (sc) or a register
                  # written otherwise too (sd) or a parameter's (pa).
                  "sources/t/smali/OwnLock.java": [
                      ">public synchronized void a() {" + chr(10) + "/* registers: 3, ins: 1, outs: 0, this: v2 */" + chr(10) + "this.n++;" + chr(10) + "tick();" + chr(10) + "}",
                      ">public synchronized void i() {" + chr(10) + "/* registers: 3, ins: 1, outs: 0, this: v2 */" + chr(10) + "tick();" + chr(10) + "}",
                      "6*synchronized (this) {", "5*monitor_enter(this);",
                      ">public static synchronized void sa() {" + chr(10) + "/* registers: 2, ins: 0, outs: 0 */" + chr(10) + "tick();" + chr(10) + "}", ">public static synchronized void sb() {" + chr(10) + "/* registers: 2, ins: 0, outs: 0 */" + chr(10) + "tick();" + chr(10) + "}",
                      "synchronized (cls) {", "synchronized (cls2) {", "monitor_enter(obj);",
                      # Nothing between: left out too.
                      ">public synchronized void ee() {" + chr(10) + "/* registers: 1, ins: 1, outs: 0, this: v0 */" + chr(10) + "}",
                      ">public synchronized Object me() {" + chr(10) + "/* registers: 1, ins: 1, outs: 0, this: v0 */" + chr(10) + "return this;" + chr(10) + "}",
                      "1*} catch (Throwable unused) {"],
                  # An interface's: kept, the modifier left out (Java has none there).
                  "sources/t/smali/LockI.java": ["public static void m() {", "synchronized (cls) {"],
                  # A file name reserved on Windows, and the names its suffixes take
                  # given to classes of their own: a file each.
                  "sources/t/smali/_CON.java": ["public class CON {", "public static final int which = 1;"],
                  "sources/t/smali/_CON_1.java": ["public class _CON {", "public static final int which = 2;"],
                  "sources/t/smali/_CON_1_1.java": ["public class _CON_1 {", "public static final int which = 3;"],
                  "sources/t/smali/_PRN.java": ["public class PRN {", "public static final int which = 1;"],
                  "sources/t/smali/_PRN_1.java": ["public class _PRN_1 {", "public static final int which = 3;"],
                  "sources/t/smali/_PRN_2.java": ["public class _PRN extends _PRN_1 {", "public static final int which = 2;"],
                  # Names some file systems take as one (long s and s, composed and
                  # decomposed e-acute): the later one of each pair suffixed.
                  "sources/t/smali/sx.java": ["public static final int which = 2;"],
                  "sources/t/smali/ſx_1.java": ["public static final int which = 1;"],
                  "sources/t/smali/éx.java": ["public static final int which = 4;"],
                  "sources/t/smali/éx_1.java": ["public static final int which = 3;"],
                  # Values read twice: declared with them.
                  "sources/t/smali/Untidy.java": ["int iF = f();", "int iF2 = f();", "0*int r0;"],
                  # Enums nested 24 deep: all written (in time).
                  "sources/t/smali/Deep.java": ["public enum A {", "public enum A_23 extends A.A_1.A_2.A_3.A_4.A_5.A_6.A_7.A_8.A_9.A_10.A_11.A_12.A_13.A_14.A_15.A_16.A_17.A_18.A_19.A_20.A_21.A_22 {"],
                  # A release rethrowing a copy of the exception, also in its retry loop:
                  # synchronized blocks.
                  "sources/t/smali/LockCopy.java": ["0*monitor_enter", "2*synchronized (obj) {"],
                  # Booleans joined by `&` or `|`: by `&&` or `||` where what is skipped is
                  # a field of `this`, as written where it is a call or a volatile field.
                  "sources/t/smali/Bitwise.java": ["if (this.a && this.b) {", "if (!this.a && !this.b) {",
                                                   "if (this.a & f()) {", "if (this.a & this.v) {"],
                  # A block between the try taking the lock and its region: kept (it
                  # runs holding it).
                  "sources/t/smali/LockGap.java": ["2*this.n = held(obj) ? 1 : 0;", "2*monitor_enter(obj);"],
                  "sources/t/smali/Inl.java": [
                  ">package t.smali;" + chr(10) + chr(10) + "import java.lang.invoke.MethodHandle;" + chr(10) + "import java.util.List;" + chr(10),
                  "return (i + i2) * 2;",
                  "return obj.toString().trim();",
                  ">int i = iArr[0];" + chr(10) + "n = 5;" + chr(10) + "return i;",
                  "if (obj.hashCode() <= 0) {",
                  # Each value its own: a parameter written again is another variable.
                  "return i + 1 + (i + 2);",
                  # Read twice; thrown (Java checks what a thrown expression's type says).
                  ">int i3 = i + i2;" + chr(10) + "n = i3;" + chr(10) + "return i3;",
                  ">RuntimeException runtimeException = e;" + chr(10) + "throw runtimeException;",
                  # Out of a `try` only what cannot throw.
                  ">iHashCode = obj.hashCode();",
                  "return iHashCode + 1;",
                  # An element of a parameter's array.
                  "return iArr[0];",
                  # Also read where branches meet; an element read past a field set.
                  ">int i2 = i + 1;" + chr(10) + "n = i2;",
                  # A call not moved past a field set, though a later value goes in.
                  ">String strA = a();" + chr(10) + "this.fld = i;" + chr(10) + "f(strA, i + 1);",
                  # A set evaluates the array and index first.
                  ">int iIdx = idx();" + chr(10) + "arr[idx()] = iIdx;",
                  # Read again in another block; a loop variable written between.
                  ">String obj2 = obj.toString();" + chr(10) + "take(obj2);",
                  ">int i3 = i + 1;" + chr(10) + "i *= 2;" + chr(10) + "i2 += i3;",
                  # Maybe a type variable: not where overloads choose.
                  ">Object obj = list.get(0);" + chr(10) + "pick(obj);",
                  # The later operand written first goes in; the earlier, written after it, not.
                  ">String strA = a();" + chr(10) + "f(strA, i + 1);",
                  # Field sets: the object first; wide values too.
                  ">int iIdx = idx();" + chr(10) + "holder().fld = iIdx;" + chr(10) + "long jWide = wide();" + chr(10) + "holder().w = jWide;" + chr(10) + "long jWide2 = wide();" + chr(10) + "wa[idx()] = jWide2;",
                  "return wide();",
                  # Names by type and by what writes them; a keyword or a name taken gets a number.
                  "public static void pickE(Enum enum2) {",
                  "public static int elem(int[] iArr) {",
                  "public static int handle(MethodHandle methodHandle, List list) {",
                  # Maybe type variables: not compared by reference.
                  ">Object obj = list.get(0);" + chr(10) + "Object obj2 = list.get(1);" + chr(10) + "if (obj != obj2) {",
                  # Erased bounds read from members: not into calls or `instanceof`.
                  ">Enum enumValueOf = Enum.valueOf(cls, str);" + chr(10) + "pickE(enumValueOf);" + chr(10) + "Object[] array = list.toArray(new Object[0]);" + chr(10) + "pickA(array);" + chr(10) + "Object obj = list.get(0);" + chr(10) + "return obj instanceof String;",
                  # A value cast to an erased bound: Java types it as the cast says.
                  "pickN((Number) obj);",
                  # One operator chained: brackets only on its right (`+` there may join
                  # strings or widen).
                  "return i + i2 + i3;",
                  "return z | z2 | z3;",
                  # A comparison's result tested against 0: the values compared, kept
                  # true for a NaN where the test is.
                  "if (!(f >= 1.0f)) {",
                  "if (d < 0.0d) {",
                  "if (j > j2) {",
                  # A boolean chosen by a test (or flipped) and returned: the test.
                  "return f > 3.0f;",
                  "return i == i2;",
                  "return !z;",
                  "return new int[]{1, i + 1, 2};",
                  # Named by debug information: kept (named before values are put in).
                  "int named = idx();",
                  "return count;",
                  "int r0 = idx();",
                  "String strTrim = str.trim();",
                  # A loop's own label named by its jumps: written bare, the label gone; its
                  # body ending `if (c) continue; break;` as `if (!c) break;`.
                  "if (!(i <= 0)) break;",
                  # Nested tests with nothing between: one; a boolean tested: itself.
                  "if (i >= 0 && i < iArr.length) {",
                  "if (z) {",
                  # Not into invoke-polymorphic (written as a comment, the call would go).
                  ">idx();" + chr(10) + "int i = /* invoke-polymorphic {v2, v0}, java.lang.invoke.MethodHandle.invokeExact(java.lang.Object[]):java.lang.Object, (int):int */;",
              ],
              # Caught exceptions named as the reference decompiler names them: `e`
              # (made unique in the method), `th` for a `Throwable`.
              "sources/t/smali/Catchy.java": ["} catch (IOException e) {", "} catch (IllegalStateException e2) {"],
              "sources/t/smali/Fin.java": ["} catch (Throwable th) {"],
              # A static method of the class by its name alone, unless an instance one of
              # that name could be taken instead (one the class has, or any where its
              # superclass is not Object).
              "sources/t/smali/Recv.java": ["return pick(obj);", "return Recv.pick(obj) + one();"],
              "sources/t/smali/RecvSub.java": ["return RecvSub.two();"],
              "sources/t/smali/RecvIf.java": ["RecvIf.three();"],
              # `null` to an overloaded method cast to the type of the one called; bare
              # where no overload has as many parameters.
              # Cast to the platform's methods too where they take no type variable.
              "sources/t/smali/NullMap.java": ["nullMap.put(null, null);", "nullMap.put((String) null, (String) null);"],
              "sources/t/smali/NullOwn.java": ["NullOwn.start((CharSequence) null);", "return equals((Object) null);",
                                               "return pass((CharSequence) null);"],
              # Cast only to a type the calling class can name.
              "sources/t/smali/NullAccUse.java": ["return NullHidApi.h(null);", "return NullAcc.m(null);",
                                                  "return NullAcc.n((NullAcc.Pub) null);",
                                                  "return NullAcc.d(null);"],
              # An argument of a class the called method's interface parameter does not
              # take (unchecked) cast to it where another overload takes it.
              "sources/t/smali/IfaceArg.java": ["return m((IfA) onlyB);"],
              # An inner class of no InnerClass annotation keeps its outer instance
              # implicit: not static, no note.
              "sources/t/smali/BareOut.java": ["class In {", "return BareOut.this.n;",
                                               "~access modified from: top-level"],
              # Nested by name alone, no outer instance: static where made from a static
              # method or another class, or in a generic class; else as declared.
              "sources/t/smali/BareMk.java": [">/* access modified from: top-level */" + chr(10) + "static class S {",
                                              "class I {", "~static class I {", "static class X {"],
              "sources/t/smali/BareGen.java": ["static class N {"],
              # Made without an outer instance at hand by the chain of classes up to the
              # outer one: from a class turned static, a static member class, a synthesized
              # lambda class, or super() of a class turned static (review 180).
              "sources/t/smali/BnO.java": ["static class X {", "static class Y {"],
              "sources/t/smali/BnP.java": ["static class X {"],
              "sources/t/smali/BnR.java": ["static class X {"],
              "sources/t/smali/BnS.java": ["static class X {", "static class Z extends X {"],
              # Generic signatures (that may name the outer type variables): as declared.
              "sources/t/smali/BnG.java": ["class X {", "~static class X {"],
              # Made within a member class holding its outer instance: as declared.
              "sources/t/smali/BnH.java": ["class X {", "~static class X {"],
              # Within a member class not holding one (no outer field): static.
              "sources/t/smali/BnK.java": ["static class X {"],
              # A field's generic signature alone: as declared.
              "sources/t/smali/BnF.java": ["class X {", "~static class X {"],
              # Within an interface nested by name alone (implicitly static): static.
              "sources/t/smali/BnJ.java": ["static class X {"],
              # Made by invoke-direct/range from a static method: static.
              "sources/t/smali/BnQ.java": ["static class X {"],
              # A class within it with a generic signature: as declared.
              "sources/t/smali/BnN.java": ["class X {", "~static class X {"],
              # Made in a subclass of the outer class: its `this` the outer instance; a class
              # naming its outer class's type variable: as declared; one naming only its own
              # and its methods': static where made from a static method.
              "sources/t/smali/BnW.java": ["class X {", "~static class X {"],
              "sources/t/smali/BnU.java": ["class X {", "~static class X {"],
              "sources/t/smali/BnV.java": ["static class X<U> {"],
              "sources/t/smali/BnM.java": ["class X {", "~static class X {"],
              # Named after a parameterized outer class (`BnY<String>.X`): as declared.
              "sources/t/smali/BnY.java": ["class X {", "~static class X {", "class Z {", "~static class Z {"],
              "sources/t/smali/BnYUse.java": ["BnY<String>.X x;"],
              # A kept bridge overriding through a generic supertype: written raw.
              "sources/t/smali/BrLam.java": ["public class BrLam implements BrFn {"],
              "sources/t/smali/BrExt.java": ["public class BrExt extends BrBase {"],
              "sources/t/smali/BrKL.java": ["public final class BrKL extends BrK implements BrFk {"],
              "sources/t/smali/BrVis.java": ["public class BrVis extends BrVBase<String> implements BrVI {"],
              "sources/t/smali/BrGPub.java": ["public class BrGPub extends BrGBase implements BrFn {"],
              "sources/t/smali/BrH1P.java": ["public class BrH1P extends BrH1Mid implements BrH1Fn<String, Integer> {"],
              "sources/t/smali/BrH2B.java": ["public class BrH2B extends BrH2A implements BrH2I {"],
              "sources/t/smali/BrSp.java": ["public class BrSp extends BrSA {"],
              "sources/t/smali/BrSc.java": ["public class BrSc extends BrSA {"],
              "sources/t/smali/BrSn.java": ["public class BrSn extends BrSA {"],
              "sources/t/smali/BrKP.java": ["public class BrKP extends BrKBase<String> {"],
              "sources/t/smali/BrRtP.java": ["public class BrRtP extends BrRtM {"],
              "sources/t/smali/BrPsP.java": ["public class BrPsP extends BrPsM {"],
              "sources/t/smali/BrD1P.java": ["public class BrD1P extends BrD1M<String> {"],
              "sources/t/smali/BrDS1P.java": ["public class BrDS1P extends BrDS1M<String> {"],
              "sources/t/smali/BrDS2P.java": ["public class BrDS2P extends BrDS2M<String> {"],
              "sources/t/smali/BrDV1P.java": ["public class BrDV1P extends BrDV1M {"],
              "sources/t/smali/BrDN1P.java": ["public class BrDN1P extends BrDN1M<String> {"],
              # A this(...) call's arguments computed in and at the start of a labeled block:
              # each by a static method.
              "sources/t/smali/ArgLab.java": ["this($prologue$0(str), $prologue$1(str));"],
              # Constructors that only throw: a constructor of the superclass called, the
              # exception thrown in computing its first argument.
              "sources/t/smali/ThrStub.java": [
                  "super($prologue$0(), 0L, '\\0');",
                  "super($prologue$1(runtimeException), 0L, '\\0');",
                  "private static <T> T $prologue$0() {",
                  "private static <T> T $prologue$1(RuntimeException v1) {"],
              # (review 197) An enum's, one whose superclass is an inner class: as they are.
              "sources/t/smali/ThrEn.java": ["~$prologue$", "throw null;"],
              "sources/t/smali/ThrO.java": ["~$prologue$", "throw null;"],
              # A nested superclass without InnerClass, written static: one of it called.
              "sources/t/smali/ThrNs.java": ["super($prologue$0());"],
              # The first helper name taken by a superclass's method: the next one.
              "sources/t/smali/ThrNm2.java": ["super($prologue$1());", "private static <T> T $prologue$1() {",
                                              "super($prologue$2());", "private static <T> T $prologue$2() {"],
              "sources/t/smali/ThrObj.java": ["~super(", "~$prologue$", "throw null;"],
              "sources/t/smali/ThrGen.java": ["~super(", "^throw \\w+;"],
              # Annotations their type's @Target does not take there: comments.
              "sources/t/smali/AnUse.java": [
                  ">/* @t.smali.AnM */\npublic class AnUse {",
                  ">/* @t.smali.AnM */\npublic int f;",
                  ">@AnT\npublic String g;",
                  ">/* @t.smali.AnT */\npublic AnDp dp;",
                  ">/* @t.smali.AnT */\npublic Map.Entry e;",
                  ">/* @t.smali.AnT */\npublic void v() {",
                  ">@AnT\npublic int n() {",
                  ">/* @t.smali.AnM */\npublic AnUse() {",
                  ">/* @t.smali.AnP */\npublic static void getF$annotations() {",
                  ">@AnM\npublic void m(/* @t.smali.AnM */ int x /* v1 */) {",
              ],
              "sources/t/smali/BrTwo.java": ["public class BrTwo implements BrTA<String>, BrTB<String> {"],
              "sources/t/smali/BrSig.java": ["public class BrSig<S> implements BrFn<S, Integer> {"],
              "sources/t/smali/BrBoth.java": ["public class BrBoth implements BrFn<String, Integer>, BrSub {"],
              "sources/t/smali/NullArg.java": ["return m((Integer) null) + only(null);", "return mdo_2((String) null);", "return mdo(null);", "public static int mdo_3(Short sh) {",
                                               "NullArg nullArg = new NullArg((String) null);", "return pair(str, (Integer) null);",
                                               "int iQ = q((Object) null);", "arrayList.remove((Object) null);", "file.listFiles((FileFilter) null);", "arrayList.toArray((Object[]) null);", "return EnumSet.of(null, enumArr);",
                                               "sb.append((String) null);", "enumMap.put(null, \"x\");"],
              # Before a constructor's call of another: as in simple mode.
              "sources/t/smali/ArgPro.java": ["super($prologue$2(str), i);", "super($prologue$0(inputStream), 0);"]}})
# `this` by value: a copy of it is the receiver of super(); its register overwritten is not.
cases.append({"name": "-m simple smali", "input": "smali-code.apk", "ref": None, **J26,
              "inlined": ["t.smali.Mood$1", "t.smali.Pair$1", "t.smali.Pair$2", "t.smali.SnE$1"],
              "added": ["t.smali.IfInit.$Init", "t.smali.ThrowerInit.$Init"],
              "args": ["-m", "simple"], "skip_bodies": True,
              "files": {
                  # Names written in full: a type annotation only on a primitive.
                  "sources/t/smali/AnUse.java": [">/* @t.smali.AnT */\npublic java.lang.String g;", ">@t.smali.AnT\npublic int n() {"],
                  "sources/t/smali/Bools.java": [
                  "r0 = v1 | v2;",
                  "r0 = v2 + (v1 ? 1 : 0);",
                  "r0 = v1 ^ true;",
                  "r1 = v2 ^ true;",
                  "r0 = (v1 ? 1 : 0) + 0;",
                  "r0 = 5 - (v1 ? 1 : 0);",
              ],
              "sources/t/smali/Narrow.java": [
                  "v4[0] = (byte) v3;",
                  "v4[0] = 5;",
                  "v4[0] = (byte) 200 /* 0xc8 */;",
                  "this.sh = (short) v3;",
                  "ch = (char) v3;",
                  "t.smali.Narrow.take((byte) 127 /* 0x7f */);",
                  "return (char) v0;",
                  "t.smali.Narrow.wide((short) r0);",
                  "t.smali.Narrow.wide(v0);",
              ],
              "sources/t/smali/Shade.java": [
                  # Constants with their arguments; constructors without the name and
                  # ordinal, super(name, ordinal) left out and this(...) without the two;
                  # the array read again after it is stored as values().
                  ">public enum Shade {" + chr(10) + 'DARK("d", 300),' + chr(10) + 'LIGHT("l"),' + chr(10) + "NONE((java.lang.String) null);",
                  "private Shade(java.lang.String v3) {",
                  "private Shade(java.lang.String v3, int v4) {",
                  "this(v3);",
                  "r0_4 = t.smali.Shade.values();",
                  "~super(v1, v2)",
                  "~$VALUES =",
                  "~Shade[] values()",
                  "~Shade valueOf(",
                  "~DARK = r0",
                  "~new t.smali.Shade",
                  '~r3 = "d"',
              ],
              # Shapes not restored: a left-out register read after another is written,
              # the array read by another method, a field stored twice, this(name,
              # ordinal, name).
              "sources/t/smali/Reread.java": ["public static final t.smali.Reread ONE;"],
              "sources/t/smali/Peek.java": ["public static final t.smali.Peek ONE;"],
              "sources/t/smali/Dup.java": ["public static final t.smali.Dup ONE;"],
              "sources/t/smali/Twice.java": ["public static final t.smali.Twice ONE;"],
              "sources/t/smali/Later.java": ["public static final t.smali.Later ONE;"],
              "sources/t/smali/Mood2.java": ["public static final t.smali.Mood2 ONE;"],
              "sources/t/smali/Mood3.java": ["public static final t.smali.Mood3 ONE;"],
              # A `new` its call could not fold into: written at the call (also through a
              # copy), no uninitialized `new` left.
              "sources/t/smali/Late.java": [">}" + chr(10) + "r0 = new java.lang.StringBuilder(r1);" + chr(10) + "return r0;",
                                            ">}" + chr(10) + "r2 = new java.lang.StringBuilder(r1);" + chr(10) + "return r2;",
                                            "~not initialized", "~<init>"],
              "sources/t/smali/Wc2.java": ["public Wc2(java.util.List<? super t.smali.Wc2> v1) {"],
              "sources/t/smali/Gret.java": ["public static <T> T first(java.lang.Object[] v1) {", "return (T) r0;", "public static <T extends java.lang.Number> T num(java.lang.Number[] v1) {", "2*return (T) r0;", "return (T[]) r0;", "return r0_1;", "~(java.util.List<T>) r0_1"],
              # A local of the erased type passed to a parameter or field of a class type
              # variable: cast, unless the method's own type variable hides the name.
              # A constructor call `this(..)` with it: cast; two constructors of the number: left.
              # Ints combined by `&` into a boolean: on the values, `!= 0` (BoolOp2: any
              # values, `^` and `|` too); a boolean constant 1 added to an int: `1`.
              # A cast Java does not take from the value's type: through Object; others as
              # they are.
              "sources/t/smali/CastVia.java": ["3*r0 = (java.lang.String) (java.lang.Object) v0;",
                                               "r0 = (java.lang.Runnable) (java.lang.Object) v0;",
                                               "r0 = (java.lang.Thread) v0;", "2*r0 = (java.lang.Comparable) v0;",
                                               "r0 = (java.lang.Integer) v0;", "r0 = (java.lang.String) v0;",
                                               "r0 = (java.lang.Integer[]) (java.lang.Object) v0;",
                                               "r0 = (long[]) (java.lang.Object) v0;",
                                               "r0 = (java.lang.CharSequence) v0;",
                                               "r0 = (java.lang.Number) v0;", "2*r0 = (java.lang.Thread) v0;"],
              # Stored where Java does not take it: through Object[]; a parameter of the
              # erased type returned as a type variable: cast.
              "sources/t/smali/StoreVia.java": ["2*((java.lang.Object[]) v1)[0] = v2;", "2*v1[0] = v2;",
                                                "2*return (T) v0;", "3*return v0;",
                                                "return (T) named;"],
              # Where the package has a class named Object; an enum with constant bodies.
              "sources/t/obj/Cast.java": ["r0 = (java.lang.String) (java.lang.Object) v0;"],
              "sources/t/smali/CastEnum.java": ["r0 = (java.lang.Runnable) (java.lang.Object) v0;"],
              "sources/t/smali/BoolOp.java": ["r0_1 = (r0 & r1) != 0;", "r1 = v2 + 1;"],
              "sources/t/smali/BoolOp2.java": ["r0 = (v1 & v2) != 0;", "r1 = v3 & v3;", "r0 = v1 ^ v2;",
                                               "r0 = v1 | 0;", "r1 = r0 & v3;"],
              # Such a variable read as an int too: the operands as they are.
              "sources/t/smali/BoolOp3.java": ["r0 = r0 | v3;", "r0 = v2 & v3;", "return (r0 ? 1 : 0);",
                                               "r0 = v2 ^ 6;"],
              # Read otherwise than as a boolean through a move, a join or another operator:
              # as they are; read only as a boolean, also through a join: compared with 0.
              "sources/t/smali/BoolOp4.java": ["r0_1 = r0 ^ r1;", "r0 = r0 & v2;",
                                               "r0_1 = r0 | r1;", "r1 = v4 ^ r0;"],
              # Returned or stored: as they are; operands 0 or 1 only (a literal too): compared
              # with 0; a 2 joined in or a literal 2: as they are.
              "sources/t/smali/BoolOp6.java": ["r0_1 = (r0 ^ r1) != 0;", "2*r0_1 = r0 ^ r1;", "r0 = v1 | v2;",
                                               "r0 = v1 & v2;", "r0 = (v2 & v3) != 0;",
                                               "r1 = (r0 ^ 1) != 0;", "r1 = r0 ^ 2;", "r1 = r0 & 1;"],
              # One way each: tested then returned; moved then returned as an int; a
              # boolean array's index; stored to a boolean array; passed as a boolean (after
              # a receiver and a long), as an int.
              "sources/t/smali/BoolOp5.java": ["r0_1 = ((r0 ? 1 : 0) ^ v2) != 0;", "r0_1 = r0 ^ v5;",
                                               "r0_1 = r0 & v4;", "r0_1 = r0 & v5;",
                                               "r0_1 = r0 | v4;",
                                               ">r0_1 = ((r0 ? 1 : 0) ^ v2) != 0;\nt.smali.BoolOp5.take(r0_1);",
                                               "r0_1 = ((r0 ? 1 : 0) & v5) != 0;", "r0_1 = r0 | v5;"],
              "sources/t/smali/Gctor.java": ["this((T) v2, \"x\");"],
              "sources/t/smali/Gctor3.java": ["this((T) v2, (v4 & 2) != 0 ? null : (T) v3);"],
              "sources/t/smali/Gctor2.java": ["this(v2, \"x\");", "~(T) v2"],
              "sources/t/smali/GctorO.java": ["this(v2, v3);", "~(T)"],
              # A local of the class's type set to `this` once: `this`; set twice, or in a
              # generic class: left.
              "sources/t/smali/Alias.java": ["this.g();", "this.n = 1;", "2*r0 = this;", "r0.g();"],
              "sources/t/smali/AliasT.java": ["this.boom();", "throw $sneakyThrow($e);"],
              "sources/t/smali/AliasG.java": ["3*r0 = this;", "r0.n = 1;"],
              "sources/t/smali/Guse.java": ["this.put((K) r0, (V) r0);", "this.value = (K) r0;", "this.put(r0, (V) r0);",
                                           "this.own(r0);", "this.two(r0);", "this.lost = r0;",
                                           "this.cmp(r0);", "this.num(r0);"],
              # Checked exceptions thrown and not declared: through a static method leaving
              # them unchecked; declared and unchecked ones as they are.
              # A nested class's name, a type variable declared, a `try` whose catch takes a
              # checked type (written, the try then seen to throw it) or `Exception`
              # (written), a catch parameter rethrown.
              "sources/t/smali/Sneaky.java": ["3*throw $sneakyThrow(v0);", "throw v0;", "1*throw $sneakyThrow(r0);", "3*throw r0;",
                                             "3*throw $sneakyThrow(v1);", "~throw v1;", "throw e;",
                                             "if (false) throw (java.io.IOException) null;",
                                             "2*private static <X extends java.lang.Throwable> java.lang.RuntimeException $sneakyThrow(java.lang.Throwable v0) throws X {"],
              # A superclass with a method of the helper's name: left; an unknown class
              # declared thrown: may cover it, left; an app class written under another name.
              # A catch of a checked type rethrowing its parameter: left (review 205).
              "sources/t/smali/SneakyR.java": ["throw v1;", "~throw $sneakyThrow(", "~if (false) throw"],
              # A catch of an unknown class: left.
              "sources/t/smali/SneakyU.java": ["throw v1;", "~throw $sneakyThrow("],
              "sources/t/smali/Sneaky3.java": ["throw v0;", "~throw $sneakyThrow("],
              # A supertype interface with a method of the helper's name: left.
              "sources/t/smali/Sneaky5.java": ["throw v0;", "~throw $sneakyThrow("],
              # An unknown superclass: left.
              "sources/t/smali/Sneaky6.java": ["throw v0;", "~throw $sneakyThrow("],
              "sources/t/smali/Sneaky4.java": ["throw v0;", "1*throw $sneakyThrow(v0);"],
              # An enum constant's body: left, it cannot hold the helper.
              "sources/t/smali/SnE.java": ["throw v1;", "~$sneakyThrow"],
              "sources/t/smali/SneakyI.java": ["throw $sneakyThrow(v0);",
                                              "private static <X extends java.lang.Throwable> java.lang.RuntimeException $sneakyThrow(java.lang.Throwable v0) throws X {"],
              "sources/t/smali/Sneaky2.java": ["throw v0;", "~throw $sneakyThrow("],
              # A parameter of a wildcard type stored, returned and passed: on its raw type;
              # a call with two such arguments left (raw ones could make it ambiguous).
              "sources/t/smali/RawUse.java": ["this.f = (java.util.List) v1;", "t.smali.RawUse.take((java.util.List) v1);",
                                              "t.smali.RawUse.two(v1, v1);", "return (java.util.List) v1;",
                                              "t.smali.RawUse.pick((java.lang.Object) v1);",
                                              "r0 = new t.smali.RawBox((java.util.List) v1);"],
              # An interface's static block: in a nested class its fields are initialized from.
              "sources/t/smali/IfInit.java": ["public static final java.lang.String D = $Init.D;",
                                              "public static final java.lang.Object N = $Init.N;",
                                              "final class $Init {", "static java.lang.String D;",
                                              "1*static {"],
              # An interface block calling the interface's own method: left.
              "sources/t/smali/IfInit2.java": ["1*static {", "~$Init"],
              # Constructors called with a wildcard parameter: on the called one's type.
              "sources/t/smali/RawBox.java": ["this((java.util.List) v1);"],
              "sources/t/smali/RawSub.java": ["super((java.util.List) v1);"],
              # A local class using its enclosing method's type variable: written erased.
              "sources/t/smali/Gen.java": ["final java.util.List list;", "AnonymousClass1(java.util.List v1) {",
                                           "public java.lang.Object get() {", "~<R> list",
                                           "public static <R> java.lang.Object run(java.util.List<R> v1) {",
                                           # A method's and a supertype's in place; own variables of that name kept.
                                           "public java.util.List<java.lang.Object> all() {",
                                           "static final class AnonymousClass1 implements java.util.function.Supplier<java.lang.Object> {",
                                           "public <R> R id(R v1) {", "java.util.List<R> own;",
                                           "static final class AnonymousClass3 extends t.smali.GsupLambda<java.lang.Object> implements t.smali.GsupF0<java.lang.Object> {",
                                           "static final class AnonymousClass4<R> extends t.smali.GsupLambda<R> implements t.smali.GsupF0<R> {"],
              # A checked catch around a call declaring nothing: a throw Java counts, never run.
              "sources/t/smali/ThrowerIn.java": ["super(v1);", "~$sneakyThrow"],
              "sources/t/smali/BoolArgs.java": ["t.smali.BoolArgs.take((v0 ? 1 : 0));", "t.smali.BoolArgs.takeByte((v0 ? (byte) 1 : (byte) 0));",
                                             "t.smali.BoolArgs.flag(v0 != 0);", "f = (v0 & 0xff) != 0;", "return (v0 ? 1 : 0);", "4*f = false;", "~false != 0", "f = (r0 & 0xff) != 0;", "n = 0;", "v1[0] = (v3 ? 1 : 0);", "v2[0] = (v4 & 0xff) != 0;"],
              "sources/t/smali/ThrowerInit.java": ["final class $Init {", "r0 = new java.io.FileInputStream(r1);",
                                                   "throw $sneakyThrow($e);", "1*static {"],
              "sources/t/smali/Thrower.java": ["3*} catch (java.lang.Throwable $e) {", "3*throw $sneakyThrow($e);", "$event = 1;",
                                               "r0 = v1.read();", "r0 = v1.available();", "v1.close();", "v0.m();", "v0.n();", "public static int b(java.io.InputStream v1) throws java.io.IOException {",
                                               "private static <X extends java.lang.Throwable> java.lang.RuntimeException $sneakyThrow(java.lang.Throwable v0) throws X {"],
              "sources/t/smali/Catchy.java": ["1*if (false) throw (java.io.IOException) null;",
                                              "~throw (java.lang.IllegalStateException) null",
                                              "~throw (java.lang.Exception) null"],
              "sources/t/smali/Rawr.java": ["r0 = ((java.util.function.Function) v1).apply(v2);"],
              "sources/t/smali/Gsup.java": ["public class Gsup extends t.smali.GsupLambda<java.lang.String> implements t.smali.GsupF0<java.lang.String> {", "public java.lang.String get() {", "~java.lang.Object get()", "public void put(java.lang.String v1) {", "~put(java.lang.Object"],
              "sources/t/smali/Gsup2.java": ["public class Gsup2 extends t.smali.GsupLambda implements t.smali.GsupF1<java.lang.String> {"],
              "sources/t/smali/Wc.java": ["/* signature: (Ljava/util/List<-Lt/smali/Wc;>;)V */", "public Wc(java.util.List v1) {", "public static void m(java.util.List<? super t.smali.Wc> v0) {"],
              "sources/t/smali/Held.java": ["=    ONE;", ">r0 = t.smali.Held.ONE;" + chr(10) + "r2 = t.smali.Held.values();" + chr(10) + "LAST = r0;"],
              "sources/t/smali/Reset.java": ["public static final t.smali.Reset ONE;"],
              "sources/t/smali/Again.java": ["public static final t.smali.Again ONE;"],
              # A wide pair written over a left-out register before it is read: restored.
              "sources/t/smali/Flip.java": [">public enum Flip {" + chr(10) + "ONE;"],
              # A constructor made public: written without `public`.
              "sources/t/smali/Open.java": [">public enum Open {" + chr(10) + "ONE;", "=" + " " * 4 + "Open() {"],
              # A constant with a body: its class (reached through a synthetic
              # constructor taking a null) written as the body, the class named as the
              # enum's inside it; neither constructor written.
              "sources/t/smali/Mood.java": [
                  ">public enum Mood {" + chr(10) + "ONE {",
                  "r0 = t.smali.Mood.helper();",
                  ">}," + chr(10) + "TWO;",
                  "1*private Mood() {",
                  "~AnonymousClass",
                  "~Mood$1",
              ],
              # A body testing for its own class: left as it is.
              "sources/t/smali/Tagged.java": ["public static final t.smali.Tagged ONE;"],
              # A body with a static member, an enum method naming a body's class, a
              # synthetic constructor also called elsewhere: left as they are.
              "sources/t/smali/Count.java": ["public static final t.smali.Count ONE;"],
              "sources/t/smali/Named.java": ["public static final t.smali.Named ONE;"],
              "sources/t/smali/Called.java": ["public static final t.smali.Called ONE;"],
              # An enum field or a field read of a body's class, a method type
              # constant, a body's class named by another class, a constant written or
              # the array read by another class: left as they are.
              "sources/t/smali/Kept.java": ["public static final t.smali.Kept ONE;"],
              "sources/t/smali/Typed.java": ["public static final t.smali.Typed ONE;"],
              "sources/t/smali/Handle.java": ["public static final t.smali.Handle ONE;"],
              "sources/t/smali/Seen.java": ["public static final t.smali.Seen ONE;"],
              "sources/t/smali/Set.java": ["public static final t.smali.Set ONE;"],
              "sources/t/smali/Vals.java": ["public static final t.smali.Vals ONE;"],
              "sources/t/smali/Hand.java": ["public static final t.smali.Hand ONE;"],
              # Two bodies through the first body's marker class.
              "sources/t/smali/Pair.java": ["=    ONE {", "=    TWO {", "~Pair$"],
              "sources/t/smali/Leak.java": [
                  # A register a left-out instruction set read later: left as it is.
                  "public static final t.smali.Leak ONE;",
                  "LAST = r1;",
              ],
              "sources/t/smali/Out.java": [
                  # Inner classes with their outer instance implicit: no field, no
                  # parameter, `Out.this` for its reads, `x.new A()` for creations.
                  ">class A {" + chr(10) + "" + chr(10) + "A() {",
                  "r0 = t.smali.Out.this;",
                  ">class B extends t.smali.Out.A {" + chr(10) + "" + chr(10) + "B() {",
                  ">class G<T> {" + chr(10) + "" + chr(10) + "G() {",
                  "r0 = this.new A();",
                  "r0_1 = this.new G<>();",
                  # Made with a null outer instance: left as it is.
                  "r0_2 = new t.smali.Out.N(null);",
                  "r0_3 = new t.smali.Out.C(null);",
                  # A subclass's own field of the same name read through its name:
                  # the superclass written as inner all the same.
                  ">class J {" + chr(10) + "" + chr(10) + "J() {",
                  "v1.super();",
                  # Marked static yet keeping its outer instance: written as inner.
                  ">class S {" + chr(10) + "" + chr(10) + "S() {",
                  "!static class S {",
                  # Read before super(...): through `Out.this`.
                  # ...written in the call's arguments, its variable not declared.
                  "super(t.smali.Out.this.size());",
                  "!int r2;",
                  # Handed on to this(...), or to an inner superclass left as it is.
                  "D() {",
                  "this(4);",
                  "D(int v2) {",
                  "P() {",
                  "super(t.smali.Out.this);",
                  # Stored after super(), read by the outer class or by a static
                  # method: left as they are.
                  # ...and so are two such fields, `this` written, a first parameter of
                  # another type, the parameter written before its store or hand-on,
                  # and the field read in a constructor.
                  "14*/* synthetic */ final t.smali.Out this$0;",
                  "this.this$0 = null;",
                  "r1 = this.this$0;",
                  # The outer instance handed on to super(...) by Java itself.
                  "~Out.this.super(",
                  # Another outer instance handed to super(...): passed.
                  "v2.super();",
                  # Read through a subclass's name: the superclass left as it is.
                  "r0 = this.this$0;",
                  # The parameter holding another value too: a variable of its own.
                  "r1 = t.smali.Out.this;",
                  "~Out.this = ",
                  "L(t.smali.Out v1) {",
                  "X(t.smali.Out v1) {",
                  "M(t.smali.Out v1) {",
                  "r0 = v1.this$0;",
              ],
              # A class in an interface: left as it is.
              "sources/t/smali/OutI.java": ["/* synthetic */ final t.smali.OutI this$0;"],
              # A bridge taking other types in a class without type arguments: stays.
              "sources/t/smali/Bridged.java": [
                  "/* synthetic bridge */ public int compareTo(java.lang.Object v1) {",
              ],
              # With type arguments: a method not written with its signature's types, or
              # one the class does not declare, keeps its bridge; one without a
              # signature of its own does not.
              "sources/t/smali/Bridged2.java": ["/* synthetic bridge */ public void accept(java.lang.Object v1) {"],
              "sources/t/smali/Bridged3.java": ["public void accept(java.lang.String v1) {", "~accept(java.lang.Object"],
              "sources/t/smali/Bridged4.java": ["/* synthetic bridge */ public void accept(java.lang.Object v1) {"],
              # A field set before Object's constructor runs: the call first.
              "sources/t/smali/Pre.java": [">super();" + chr(10) + "this.o = v1;"],
              # Fields set before a superclass constructor that never lets `this` be seen:
              # the call first; one that calls a method on it, or a class with finalize():
              # not moved.
              "sources/t/smali/Q.java": [">super(v2);" + chr(10) + "this.o = v1;"],
              # Any statement not naming `this` too; not one setting what the call passes, nor
              # a branch.
              "sources/t/smali/Q2.java": [">super();" + chr(10) + "java.lang.String r0;"],
              "sources/t/smali/ArgPro.java": ["super($prologue$2(v3), v4);", "super($prologue$0(v3), 0);",
                                              ">try {" + chr(10) + "r0 = t.smali.Thrower.b(v3);" + chr(10) + "} catch (java.lang.Throwable $e) {",
                                              "private static java.lang.String $prologue$2(java.lang.String v3) {",
                                              ">java.util.Objects.requireNonNull(v3, r0);" + chr(10) + "r1 = \"Failed: \";",
                                              ">r0 = java.lang.String.valueOf(v3);" + chr(10) + "super(r0, 0);"],
              "sources/t/smali/Q4.java": [">seen = r0;" + chr(10) + "super();", "super($prologue$0(v2));"],
              "sources/t/smali/Q3.java": ["super($prologue$0(v2, v3));",
                                          ">r3 = t.smali.QBase2.f(v3);" + chr(10) + "r0 = \"o\";" + chr(10) + "java.util.Objects.requireNonNull(v2, r0);" + chr(10) + "return r3;",
                                          ">}" + chr(10) + "super();"],
              "sources/t/smali/L.java": [">this.o = v1;" + chr(10) + "super(v2);"],
              "sources/t/smali/Fz.java": [">this.o = v1;" + chr(10) + "super();"],
              "sources/t/smali/Dl.java": [">this.a = v1;" + chr(10) + "this();"],
              "sources/t/smali/Fq.java": [">this.o = v1;" + chr(10) + "super(v2);"],
              "sources/t/smali/Fs.java": [">this.o = v1;" + chr(10) + "super(v2);"],
              "sources/t/smali/Inh.java": [">this.n = v1;" + chr(10) + "super(v2);"],
              "sources/t/smali/Inh2.java": [">this.n = v1;" + chr(10) + "super(v2);"],
              # A check before a platform superclass's constructor: run by a static method
              # called from in the call, first.
              "sources/t/smali/Pro.java": ["super($prologue$0(v2));",
                                           ">private static java.lang.String $prologue$0(java.lang.String v2) {" + chr(10) + "java.util.Objects.requireNonNull(v2, \"message\");" + chr(10) + "return v2;"],
              # A default argument chosen in the call; a copy of `this` left out.
              "sources/t/smali/Dfa.java": ["this((v3 & 1) != 0 ? 7 : v2);", "~= this;"],
              # A lock held around statements: a synchronized block; what follows the release
              # after it, a return of a value right after an early release in it.
              "sources/t/smali/Sync.java": [">r0 = this.lock;" + chr(10) + "synchronized (r0) {",
                                            ">this.n = r1_1;" + chr(10) + "}" + chr(10) + "this.notify();",
                                            ">synchronized (this) {", ">if (r0 == 0) {" + chr(10) + "return -1;",
                                            "~monitor_", "!java.lang.Throwable r2;"],
              # A call after an early release, before leaving: in the block; `notify()`
              # there: left. The release retried in a loop throwing in it.
              "sources/t/smali/SyncE.java": [">synchronized (this) {", ">if (r0 == 0) {" + chr(10) + "this.hashCode();" + chr(10) + "return;",
                                             "~monitor_"],
              "sources/t/smali/SyncW.java": ["monitor_enter(this);", "~synchronized ("],
              "sources/t/smali/SyncN.java": ["monitor_enter(this);", "this.notify();"],
              # A finally's exception rethrown itself in its catch; its copy not declared.
              "sources/t/smali/Fin.java": [">} catch (java.lang.Throwable e) {" + chr(10) + "v2.close();" + chr(10) + "throw e;",
                                           "~throw r1", "!java.lang.Throwable r1;"],
              # Values computed in another order than super(...) reads them, or after a
              # division read first: left before it.
              "sources/t/smali/Ord.java": ["2*super(r1, r0);"],
              # A name taken in a <clinit> with a branch: not.
              "sources/t/smali/Obf3.java": ["public static final t.smali.Obf3 za;"],
              # A generic bridge overriding a method of a supertype written raw: stays.
              "sources/t/smali/Bridged5.java": ["/* synthetic bridge */ public void take(java.lang.Object v1) {"],
              "sources/t/smali/Obf2.java": ["public static final t.smali.Obf2 za;", "public static final t.smali.Obf2 zb;", "~RED_1"],
              # Constants named as they are made, not as their fields.
              "sources/t/smali/Obf.java": [">public enum Obf {" + chr(10) + "RED,", "BLUE;", "r0 = t.smali.Obf.RED;", "~za"],
              "sources/t/smali/Odd.java": [
                  # Float and double arguments.
                  ">public enum Odd {" + chr(10) + "ONE(1.0f, 2.0d);",
              ],
              "sources/t/smali/Lab.java": [
                  # super() taken out of the labeled block it starts.
                  ">super();" + chr(10) + "L000b: {",
                  "=" + " " * 8 + "super();",
              ],
              "sources/t/smali/Defaults.java": [
                  # Final statics never assigned get their default; one <clinit> assigns does not.
                  "public static final boolean FLAG = false;",
                  "public static final int COUNT = 0;",
                  "public static final long BIG = 0L;",
                  "public static final double RATIO = 0.0d;",
                  "public static final java.lang.String NAME = null;",
                  "public static final int SET;",
                  "public static int open;",
                  "public static final int KID;",
                  "public static final int FREE = 0;",
                  "public static final java.lang.Object ALATE;",
                  "public static final int ZED = 7;",
                  "public static final int BOTH = 3;",
              ],
              "sources/t/smali/ThisMoved.java": [
                  "super();",
                  "~.<init>(",
                  "r0 = r1.toString();",
                  "~super.toString()",
              ],
              "sources/t/smali/Flow.java": [
                  "=" + " " * 8 + "count = 0;",
                  "t.smali.Flow.count = count;",
                  "r0 = new byte[]{1, -1, 127};",
                  "r0 = new boolean[]{false, true};",
                  "/* synthetic bridge */ public java.lang.Object name_1() {",
                  "/* synthetic bridge */ public void take(java.lang.Object v1) {",
                  "/* synthetic bridge */ private java.lang.Object label_1() {",
                  "/* synthetic bridge */ public void again() {",
                  "/* synthetic bridge */ public java.lang.Object hid_1() {",
                  "/* synthetic bridge */ public static java.lang.Object pick_1() {",
                  "return java.lang.Float.intBitsToFloat(0x7fc00001);",
                  "r0 = new float[]{java.lang.Float.intBitsToFloat(0x7fc00001)};",
                  "r0 = new int[1];",
                  "java.lang.System.arraycopy(new int[]{7}, 0, r0, 0, 1);",
                  "if (v0 == 0) goto L0004;",
                  "if (v0 != 0) goto L0002;",
                  "L0002:",
                  "case 1: break L0005;",
                  "case 2: break L0005;",
                  "1*return 1;",
                  "1*return v1;",
                  "!if (v1 == 0) goto L0002;",
                  "!if (v1 == 0) break L0002;",
                  "!L0002: {",
                  "!break L0002;",
                  "6*} catch (java.lang.Throwable e) {",
                  "6*try {",
                  "=" + " " * 8 + "while (true) {",
                  "!continue C0000;",
                  "// a throw here goes to the handler at 0x2 (no catch written)",
                  # The handler of the catch-all no `catch` takes is not written.
                  "!return 4;",
                  "return 3;",
                  # A merged `try` takes the line between its statements in, as them.
                  "=" + " " * 16 + "// line 8",
              ]}})
cases.append({"name": "--no-debug-info", "input": "java-api26.apk", "ref": None, **J26,
              "args": ["--no-debug-info"],
              "files": {"sources/t/code/Control.java": [
                  "public static java.lang.String tryCatch(java.util.List<java.lang.String> v4) {",
                  "!// line 96",
                  "!// local v1: java.lang.StringBuilder sb",
              ]}})

# Java class files (a jar): rendered from bytecode.
jar_entries = sorted((p.relative_to(work / "classes").as_posix(), p.read_bytes()) for p in (work / "classes").rglob("*.class"))
apk(
    "classes.jar",
    jar_entries,
    {**LOAD, "dexes": [], "jvm": True, "files": {
        "sources/t/gen/Generics.java": ["package t.gen;"],
    }},
)

(out / "cases.json").write_text(json.dumps(cases, indent=1), encoding="utf-8")
