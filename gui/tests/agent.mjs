// Checks of what the agent panel shows (`node gui/tests/agent.mjs`): a class of the input
// named by its whole name is linked (by its name as written or raw), others not, the text
// whole; a tool's line.

import assert from "node:assert/strict";
import { linkify, nextTicket, toolLine } from "../ui/core/agent.js";

const classes = new Map([
  ["a.b.Main", "a.b.Main"],
  ["a.b.Main.Inner", "a.b.Main$Inner"],
  ["a.b.Main$Inner", "a.b.Main$Inner"],
]);
const rawOf = (n) => classes.get(n);
const text = "See a.b.Main and a.b.Main.Inner (not x.y.Gone), then a.b.Main$Inner.";
const parts = linkify(text, rawOf);
assert.equal(parts.map((p) => p.text).join(""), text);
assert.deepEqual(
  parts.filter((p) => p.raw).map((p) => `${p.text}|${p.raw}`),
  ["a.b.Main|a.b.Main", "a.b.Main.Inner|a.b.Main$Inner", "a.b.Main$Inner|a.b.Main$Inner"],
);
assert.deepEqual(linkify("", rawOf), []);
// Of `a.b.Main.run`, the class.
assert.deepEqual(linkify("call a.b.Main.run()", rawOf), [
  { text: "call " },
  { text: "a.b.Main", raw: "a.b.Main" },
  { text: ".run()" },
]);
assert.deepEqual(linkify("no names", rawOf), [{ text: "no names" }]);

assert.equal(toolLine("class_source", '{"name":"a.b.Main"}'), "class_source a.b.Main");
assert.equal(toolLine("list_packages", "{}"), "list_packages");
assert.equal(
  toolLine("search_code", `{"text":"${"x".repeat(80)}","regex":true}`),
  `search_code ${"x".repeat(57)}… true`,
);
assert.equal(toolLine("odd", "not json"), "odd not json");
// Tickets: larger than the last (a floor above the clock's time wins), else the time.
assert.equal(nextTicket(5, 3), 6);
assert.equal(nextTicket(5, 100), 100);
assert.equal(nextTicket(2000, 1000), 2001);
console.log("agent: ok");
