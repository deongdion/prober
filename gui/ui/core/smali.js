// Smali text to HTML with spans by kind of token, in one pass in time linear in the text:
// comments, strings and characters, directives (`.method`), labels (`:cond_5`),
// registers (`v0`, `p1`), numbers, and class types (`Lpkg/Cls;`), each a link when it
// names a class of the input. A member's name after `->` is left as it is (it may look
// like a type or a label).

const TOKEN = new RegExp([
  "(#[^\\n]*)", // 1 comment
  "(\"(?:[^\"\\\\\\n]|\\\\.)*\"?|'(?:[^'\\\\\\n]|\\\\.)*'?)", // 2 string or character
  "(->(?:`[^`\\n]*`|[^\\s(:`]+))", // 3 member name
  "((?<![\\w$])\\.[a-z][\\w-]*)", // 4 directive
  "(:(?:goto|cond|array|pswitch_data|sswitch_data|pswitch|sswitch|try_start|try_end|catch|catchall)_-?[0-9a-f]+\\b)", // 5 label
  "(\\[*L[^;:\\s(){},\"`]*;?)", // 6 class type (or, with no `;`, what one would start: plain)
  "\\b([vp]\\d+)\\b", // 7 register
  "((?<![\\w$.])-?(?:0x[0-9a-fA-F]+[tsL]?|\\d+(?:\\.\\d+)?(?:E-?\\d+)?f?|NaNf?|Infinityf?)(?![\\w$]))", // 8 number
  "([A-Za-z_$][\\w$/-]*)", // 9 word (taken whole, so no type or number starts inside one)
  "(\\((?:\\[*(?:L[^;:\\s(){},\"`]*;|[ZBSCIJFDV]))*\\))", // 10 list of parameters
].join("|"), "g");

const escape = (s) =>
  s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

// A class type in a list of parameters (`(IL…;[L…;)`, read whole so that no word is
// taken from inside it).
const PARAM_TYPE = /\[*L[^;]*;/g;
// Characters a type descriptor may follow: anything not part of a word.
const TYPE_AFTER = /[^\w$]/;

/**
 * HTML of smali `text`. `classOf(raw)` gives whether `raw` (a type's name as Java has it,
 * `pkg.Cls$In`) is a class of the input, to link.
 */
export function highlightSmali(text, classOf) {
  const type = (s) => {
    const raw = s.replace(/^\[*L/, "").slice(0, -1).replaceAll("/", ".");
    return classOf(raw)
      ? `<span class="ty name" data-raw="${escape(raw)}">${escape(s)}</span>`
      : `<span class="ty">${escape(s)}</span>`;
  };
  let out = "";
  let last = 0;
  for (const m of text.matchAll(TOKEN)) {
    const s = m[0];
    out += escape(text.slice(last, m.index));
    last = m.index + s.length;
    const e = escape(s);
    if (m[1] !== undefined) out += `<span class="com">${e}</span>`;
    else if (m[2] !== undefined) out += `<span class="str">${e}</span>`;
    else if (m[4] !== undefined) out += `<span class="kw">${e}</span>`;
    else if (m[5] !== undefined) out += `<span class="lbl">${e}</span>`;
    else if (m[7] !== undefined) out += `<span class="reg">${e}</span>`;
    else if (m[8] !== undefined) out += `<span class="num">${e}</span>`;
    // A type is one only where one starts (not in `éL…;` of a name), ended by its `;`; else
    // what was read is plain (read whole all the same, so no part is read again).
    else if (m[6] !== undefined) {
      out += s.endsWith(";") && (m.index === 0 || TYPE_AFTER.test(text[m.index - 1])) ? type(s) : e;
    } else if (m[10] !== undefined) {
      let at = 0;
      for (const t of s.matchAll(PARAM_TYPE)) {
        out += escape(s.slice(at, t.index)) + type(t[0]);
        at = t.index + t[0].length;
      }
      out += escape(s.slice(at));
    } else out += e;
  }
  return out + escape(text.slice(last));
}
