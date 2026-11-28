// What the agent panel shows of the agent's work, apart from the window (tested alone):
// its text cut where it names a class of the input, and a line for each tool it calls.

import { NAME } from "./highlight.js";

// A whole name (`a.b.C`, `a.b.C$D`): names joined by dots (and `$`).
const WHOLE = new RegExp(`${NAME}(?:\\.${NAME})+`, "g");

/**
 * `text` in parts, each `{ text }` or, where it names a class of the input by its whole
 * name, `{ text, raw }`: `rawOf(name)` gives the raw name of a class by its name as
 * written or raw (undefined: none). Of a whole name naming none, the longest beginning of
 * it naming one (`a.b.C` of `a.b.C.run`).
 */
export function linkify(text, rawOf) {
  const parts = [];
  let at = 0;
  for (const m of text.matchAll(WHOLE)) {
    const words = m[0].split(".");
    let name;
    let raw;
    for (let k = words.length; k >= 2 && raw === undefined; k--) {
      name = words.slice(0, k).join(".");
      raw = rawOf(name);
    }
    if (raw === undefined) continue;
    if (m.index > at) parts.push({ text: text.slice(at, m.index) });
    parts.push({ text: name, raw });
    at = m.index + name.length;
  }
  if (at < text.length) parts.push({ text: text.slice(at) });
  return parts;
}

/**
 * A short line for a call of tool `name` with arguments `input` (JSON): its name and the
 * values of its arguments (long ones cut).
 */
export function toolLine(name, input) {
  let args = {};
  try {
    args = JSON.parse(input || "{}") ?? {};
  } catch {
    return `${name} ${input}`;
  }
  const values = Object.values(args).map((v) => {
    const s = typeof v === "string" ? v : JSON.stringify(v);
    return s.length > 60 ? `${s.slice(0, 57)}…` : s;
  });
  return values.length ? `${name} ${values.join(" ")}` : name;
}

/**
 * The ticket of a question asked after one of `last`, at `now` (ms): larger than any
 * before, and of the time (so a window reloaded starts above, its floor given in `last`).
 */
export function nextTicket(last, now) {
  return Math.max(last + 1, now);
}
