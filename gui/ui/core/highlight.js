// Java text to HTML with spans by kind of token. A lexer of the language's surface only
// (comments, strings, characters, numbers, words); names that start upper-case are taken
// as types. Words that name a class of the input are marked with it, to be followed.

const KEYWORDS = new Set((
  "abstract assert boolean break byte case catch char class const continue default do " +
  "double else enum extends final finally float for goto if implements import instanceof " +
  "int interface long native new package private protected public return short static " +
  "strictfp super switch synchronized this throw throws transient try void volatile while " +
  "var record yield sealed permits non-sealed true false null"
).split(" "));

const TOKEN = new RegExp([
  "(/\\*[\\s\\S]*?(?:\\*/|$))", // 1 block comment
  "(//[^\\n]*)", // 2 line comment
  "(\"(?:[^\"\\\\\\n]|\\\\.)*\"?)", // 3 string
  "('(?:[^'\\\\\\n]|\\\\.)*'?)", // 4 character
  "(@[A-Za-z_$][\\w$.]*)", // 5 annotation
  "\\b(0[xX][0-9a-fA-F_]+[lL]?|\\d[\\d_]*(?:\\.[\\d_]*)?(?:[eE][+-]?\\d+)?[fFdDlL]?)\\b", // 6 number
  "([A-Za-z_$][\\w$]*)", // 7 word
].join("|"), "g");

const escape = (s) =>
  s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

// The words with dots right before a word (`a.b.` of `a.b.C`), and what comes after it.
const QUALIFIER = /(?:[A-Za-z_$][\w$]*\s*\.\s*)+$/;

/**
 * HTML of `text`. `classOf(word, where)` gives the raw name of the class a word names (or
 * undefined), `where` being { qualifier (the words and dots before it, spaces out, as
 * `a.b.`), after (the text after it, a little), isNew (written after `new`), prev (the
 * last character before it that is not a space) }.
 */
export function highlight(text, classOf) {
  let out = "";
  let last = 0;
  for (const m of text.matchAll(TOKEN)) {
    out += escape(text.slice(last, m.index));
    last = m.index + m[0].length;
    const t = escape(m[0]);
    if (m[1] || m[2]) out += `<span class="com">${t}</span>`;
    else if (m[3] || m[4]) out += `<span class="str">${t}</span>`;
    else if (m[5]) out += `<span class="ann">${t}</span>`;
    else if (m[6]) out += `<span class="num">${t}</span>`;
    else if (KEYWORDS.has(m[0])) out += `<span class="kw">${t}</span>`;
    else {
      const before = text.slice(Math.max(0, m.index - 256), m.index);
      const raw = classOf(m[0], {
        qualifier: (before.match(QUALIFIER)?.[0] ?? "").replace(/\s/g, ""),
        after: text.slice(last, last + 64),
        isNew: /\bnew\s+$/.test(before),
        prev: before.match(/(\S)\s*$/)?.[1] ?? "",
      });
      if (raw !== undefined) out += `<span class="ty name" data-raw="${escape(raw)}">${t}</span>`;
      else if (/^[A-Z]/.test(m[0])) out += `<span class="ty">${t}</span>`;
      else out += t;
    }
  }
  return out + escape(text.slice(last));
}
