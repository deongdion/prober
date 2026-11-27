// Java text to HTML with spans by kind of token. A lexer of the language's surface only
// (comments, strings, characters, numbers, words); names that start upper-case are taken
// as types. Words that may name a class of the input are marked to be followed.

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

const escape = (s) => s.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);

/**
 * HTML of `text`; `isClass(word)` tells the words to mark as names to follow (simple
 * names of classes, each a word: a qualified name is words with dots between).
 */
export function highlight(text, isClass) {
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
    else if (isClass(m[0])) out += `<span class="ty name" data-name="${t}">${t}</span>`;
    else if (/^[A-Z]/.test(m[0])) out += `<span class="ty">${t}</span>`;
    else out += t;
  }
  return out + escape(text.slice(last));
}
