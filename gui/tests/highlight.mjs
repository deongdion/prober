// Checks of the Java highlighter with the engine's marks (`node gui/tests/highlight.mjs`):
// a marked class is linked to it, a marked member by its key (its declaration marked so),
// an annotation at its name, a word the marks miss as the resolver finds it, and the text
// comes back whole.

import assert from "node:assert/strict";
import { highlight } from "../ui/core/highlight.js";

const text = "@p.Ann\nclass A {\n    void m() {\n        B.n(C.k);\n    }\n}\n";
const at = (w, from = 0) => {
  const start = text.indexOf(w, from);
  return { start, end: start + w.length };
};
const marks = [
  { ...at("Ann"), kind: "class", class: "p.Ann", key: "c:p.Ann", declared: false },
  { ...at("A {"), end: at("A {").start + 1, kind: "class", class: "A", key: "c:A", declared: true },
  { ...at("m("), end: at("m(").start + 1, kind: "method", class: "A", key: "m:A.m()V", declared: true },
  { ...at("B."), end: at("B.").start + 1, kind: "class", class: "B", key: "c:B", declared: false },
  { ...at("n("), end: at("n(").start + 1, kind: "method", class: "B", key: "m:B.n(I)V", declared: false },
];
// The resolver knows `C` only (not marked).
const html = highlight(text, (w) => (w === "C" ? "C" : undefined), marks).html;

const links = [...html.matchAll(/<span class="([^"]*)"((?: data-[a-z]+="[^"]*")+)>([^<]*)<\/span>/g)]
  .filter((m) => m[1].includes("name"))
  .map((m) => `${m[3]}|${m[1]}|${m[2].trim()}`);
assert.deepEqual(links, [
  '@p.Ann|ann name|data-raw="p.Ann"',
  'A|ty name|data-raw="A"',
  'm|member name decl|data-class="A" data-key="m:A.m()V"',
  'B|ty name|data-raw="B"',
  'n|member name|data-class="B" data-key="m:B.n(I)V"',
  'C|ty name|data-raw="C"',
]);

const plain = (h) =>
  h.replace(/<[^>]*>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&amp;/g, "&");
assert.equal(plain(html), text);
console.log("highlight: ok");

// A name of letters not ASCII (`e` and a combining accent) is one word, linked as marked; a
// constructor's declaration is linked to its class.
{
  const t = "class éx {\n    éx() {\n    }\n}\n";
  const name = "éx";
  const first = t.indexOf(name);
  const second = t.indexOf(name, first + 1);
  const ms = [
    { start: first, end: first + name.length, kind: "class", class: "p.éx", key: "c:p.éx", declared: true },
    { start: second, end: second + name.length, kind: "method", class: "p.éx", key: "m:p.éx.<init>()V", declared: true },
  ];
  const h = highlight(t, () => undefined, ms).html;
  const raws = [...h.matchAll(/data-raw="([^"]*)">([^<]*)</g)].map((m) => `${m[2]}|${m[1]}`);
  assert.deepEqual(raws, [`${name}|p.éx`, `${name}|p.éx`]);
  assert.equal(plain(h), t);
}
console.log("highlight names: ok");
