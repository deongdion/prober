// Checks of the smali highlighter (`node gui/tests/smali.mjs`): what is linked, that the
// text comes back whole, and that hostile text takes well under seconds.

import assert from "node:assert/strict";
import { highlightSmali } from "../ui/core/smali.js";

const known = new Set(["e.Out", "e.a b", "e.a b$c d", "e.Edge", "e;Out"]);
const links = (text) =>
  [...highlightSmali(text, (r) => known.has(r)).matchAll(/data-raw="([^"]*)"/g)].map((m) => m[1]);
const plain = (html) =>
  html.replace(/<[^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&amp;/g, "&");

// Where smali writes a type, and names in backquotes.
assert.deepEqual(links("    invoke-static {}, Le/Out;->m(Le/`a b`;ILe/Out;[[Le/`a b`$`c d`;)Le/Out;\n"), [
  "e.Out", "e.a b", "e.Out", "e.a b$c d", "e.Out",
]);
assert.deepEqual(links(".field x:[Le/Out;\n    const-class v0, Le/`a b`;\n    m = Le/Edge;->run()V\n"), [
  "e.Out", "e.a b", "e.Edge",
]);
assert.deepEqual(links("    handle = invoke-static@Le/Out;->m()V\n.implements Le/Out;\n"), ["e.Out", "e.Out"]);
// Not where a type starts, or not ended: not linked.
assert.deepEqual(links(".field public LOG:I\n.method aéLe/Out;()V\n    x = Le/Out\n"), []);
// A `;` in backquotes (no name holds one) does not end a type in a list early: the type
// is read whole (not `L` + "`e;", named `e`).
assert.deepEqual(links("    m(L`e;Out`;ILe/Out;)V\n"), ["e;Out", "e.Out"]);

// The text comes back whole.
for (const t of [".method public static `sp ace`(IJLjava/lang/String;D)J\n", "# a\r\n\"x\\\"\"\n", "(((L`", "[[[[", "`"]) {
  assert.equal(plain(highlightSmali(t, () => true)), t);
}

// Hostile text (80 000 repeats, up to some 400 000 characters): well under two seconds,
// where time growing with the square of the length would take minutes.
const hostile = {
  "L and é": (n) => `.method public ${"Lé".repeat(n)}()V\n`,
  "[ run": (n) => `.method public ${"[".repeat(2 * n)}()V\n`,
  "[ run in a list": (n) => `.method public m(${"[".repeat(2 * n)}I)V\n`,
  "unclosed backquotes": (n) => "(L" + "`a".repeat(n) + "\n",
  "backquotes": (n) => "(" + "L`x`".repeat(n) + "\n",
  "backquoted types in a list": (n) => "(" + "L`x`;".repeat(n) + ")V\n",
  "( and I": (n) => "(I".repeat(n) + "\n",
  "strings": (n) => '"'.repeat(2 * n) + "\n",
};
for (const [name, make] of Object.entries(hostile)) {
  const t0 = performance.now();
  highlightSmali(make(80000), () => false);
  const ms = performance.now() - t0;
  assert.ok(ms < 2000, `${name}: ${ms.toFixed(0)} ms`);
}
console.log("smali highlighter: ok");
