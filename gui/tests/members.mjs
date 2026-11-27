// Checks of where a member referred to through a class is looked for
// (`node gui/tests/members.mjs`): a method in the superclass chain before any interface, a
// field in the interfaces before the superclass, each class once, and a lookup made stale
// left undone.

import assert from "node:assert/strict";
import { lookupOrder, declaringClass } from "../ui/core/members.js";
import { NAME } from "../ui/core/highlight.js";

// Sub extends Base implements Task; Base extends Grand implements Side; Task extends Side;
// Grand extends a class not of the input.
const supers = {
  Sub: ["Base", "Task"],
  Base: ["Grand", "Side"],
  Grand: ["android.app.Activity"],
  Task: ["java.lang.Object", "Side"],
  Side: ["java.lang.Object"],
};
const supersOf = (c) => supers[c];

assert.deepEqual(lookupOrder("Sub", true, supersOf), ["Sub", "Base", "Grand", "Task", "Side"]);
assert.deepEqual(lookupOrder("Sub", false, supersOf), ["Sub", "Task", "Side", "Base", "Grand"]);
assert.deepEqual(lookupOrder("Sub", true, supersOf, 2), ["Sub", "Base"]);
// A class not of the input: none to look in.
assert.deepEqual(lookupOrder("java.lang.String", true, supersOf), []);
// A loop (not valid, but not looked at forever).
assert.deepEqual(lookupOrder("A", true, (c) => ({ A: ["B"], B: ["A"] })[c]), ["A", "B"]);

// `run` declared by Grand (an implementation) and by Task (abstract): Grand's.
const marks = {
  Grand: [{ declared: true, key: "m:Grand.run()V" }],
  Task: [{ declared: true, key: "m:Task.run()V" }],
  Side: [{ declared: true, key: "f:Side.K:I" }],
};
const marksOf = (c) => Promise.resolve(marks[c] ?? []);
assert.deepEqual(await declaringClass("Sub", "m:Sub.run()V", supersOf, marksOf), {
  raw: "Grand",
  key: "m:Grand.run()V",
});
assert.deepEqual(await declaringClass("Sub", "f:Sub.K:I", supersOf, marksOf), {
  raw: "Side",
  key: "f:Side.K:I",
});
assert.equal(await declaringClass("Sub", "m:Sub.gone()V", supersOf, marksOf), null);

// Of the interfaces declaring a method, the most specific: `Sub2 implements A, B`, `B extends
// A`, both declaring `run` (B's a default); and through a superclass's interface,
// `Sub3 extends Base3 implements A`, `Base3 implements B`.
{
  const sup = {
    Sub2: ["java.lang.Object", "A", "B"],
    Sub3: ["Base3", "A"],
    Base3: ["java.lang.Object", "B"],
    A: ["java.lang.Object"],
    B: ["java.lang.Object", "A"],
  };
  const of = (c) => sup[c];
  const ms = {
    A: [{ declared: true, key: "m:A.run()V" }],
    B: [{ declared: true, key: "m:B.run()V" }],
  };
  const mOf = (c) => Promise.resolve(ms[c] ?? []);
  for (const raw of ["Sub2", "Sub3"]) {
    const asked = [];
    const counted = (c) => (asked.push(c), mOf(c));
    assert.deepEqual(await declaringClass(raw, `m:${raw}.run()V`, of, counted), {
      raw: "B",
      key: "m:B.run()V",
    });
    // Those B extends are not asked for once B is found before them.
    if (raw === "Sub3") assert.deepEqual(asked, ["Sub3", "Base3", "A", "B"]);
  }
  // `S implements C`, `C extends B2 extends A2`: C found, B2 and A2 not asked for.
  {
    const s2 = { S: ["java.lang.Object", "C"], C: ["java.lang.Object", "B2"], B2: ["java.lang.Object", "A2"], A2: ["java.lang.Object"] };
    const ms2 = { C: [{ declared: true, key: "m:C.r()V" }], A2: [{ declared: true, key: "m:A2.r()V" }] };
    const asked = [];
    const got = await declaringClass("S", "m:S.r()V", (c) => s2[c], (c) => (asked.push(c), Promise.resolve(ms2[c] ?? [])));
    assert.deepEqual(got, { raw: "C", key: "m:C.r()V" });
    assert.deepEqual(asked, ["S", "C"]);
  }
}
// Something else shown while waiting: undefined, no more asked for.
let asked = 0;
const counted = (c) => (asked++, marksOf(c));
assert.equal(await declaringClass("Sub", "m:Sub.run()V", supersOf, counted, () => true), undefined);
assert.equal(asked, 1);
console.log("members: ok");

// Names as the engine reads them: U+FEFF within one, U+0085 and U+240D (a `\r` shown) apart.
const name = new RegExp(`^${NAME}$`);
assert.ok(name.test("a﻿b"));
assert.ok(name.test("éx"));
assert.ok(!name.test("a\u0085b"));
assert.ok(!name.test("a␍b"));
assert.ok(!name.test("a　b"));
const imports = new RegExp(`^import (?!static )(${NAME}(?:\\.${NAME})*?)(\\.\\*)?;`, "gm");
assert.deepEqual(
  [..."import ö.a.Foo;\nimport a.b.*;\n".matchAll(imports)].map((m) => `${m[1]}|${m[2] ?? ""}`),
  ["ö.a.Foo|", "a.b|.*"],
);
console.log("names: ok");
