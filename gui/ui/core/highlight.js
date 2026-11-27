// Java text to HTML with spans by kind of token, and where its classes are declared.
//
// One pass over the tokens (comments, strings, characters, annotations, numbers, words,
// punctuation), in time linear in the text. Names that start upper-case are shown as
// types. Each word not a keyword (and each annotation) is told where it stands, for
// `classOf` to say which class of the input it names (to be followed):
//   qualifier  the words and dots before it (`a.b.` of `a.b.C`), "" for none, or null when
//              it follows a dot after a value (`x.m().f`, `a[0].f`, `this.f`): a member;
//   typePos    whether a type goes there: before a name it declares (`a x`), `.`, `[]`;
//              after `new`, `instanceof`, `throws`, `extends`, `implements` and the commas
//              of their lists; inside type arguments (`List<a>`); in an annotation; alone
//              in brackets before a value (a cast);
//   scope      the classes whose bodies it is in, outermost first, each by its path of
//              simple names from the top-level class (`Main`, `Main.In`); local classes
//              left out (they are no members).
// A variable's name in scope is, before a dot, the variable (as Java has it); a type
// parameter's names no class.
// Comments are skipped for all this.

const KEYWORDS = new Set((
  "abstract assert boolean break byte case catch char class const continue default do " +
  "double else enum extends final finally float for goto if implements import instanceof " +
  "int interface long native new package private protected public return short static " +
  "strictfp super switch synchronized this throw throws transient try void volatile while " +
  "var record yield sealed permits non-sealed true false null"
).split(" "));

// Keywords a type follows, and those whose list of types goes on after commas.
const TYPE_AFTER = new Set(["new", "instanceof", "throws", "extends", "implements", "permits"]);
const TYPE_LIST = new Set(["throws", "extends", "implements", "permits"]);
// Words a bracketed condition follows (`if (a) x` is no cast).
const CONDITION = new Set(["if", "while", "for", "switch", "catch", "synchronized", "try"]);
// Keywords that are values, which may follow a cast.
const VALUE_WORDS = new Set(["this", "super", "new", "null", "true", "false"]);
const CLASS_HEADS = new Set(["class", "interface", "enum", "record", "@interface"]);
// Modifiers type parameters may follow (`public <T> T m()`).
const MODIFIERS = new Set(["public", "private", "protected", "static", "final", "abstract",
  "synchronized", "native", "default", "strictfp"]);
const PRIMITIVES = new Set(["boolean", "byte", "char", "short", "int", "long", "float", "double"]);

// A character of a name not ASCII: any but those the engine takes for spaces (Unicode's
// White_Space; not U+FEFF, which a dex name may hold), and U+240D (the sign shown for a
// `\r`, a space to the engine).
const OTHER = "[^\\x00-\\x7F\\u0085\\u00A0\\u1680\\u2000-\\u200A\\u2028\\u2029\\u202F\\u205F\\u3000\\u240D]";
// A name: ASCII letters, digits, `_`, `$`, and those characters (as the engine reads names:
// letters and marks of other scripts).
export const NAME = `(?:[A-Za-z_$]|${OTHER})(?:[\\w$]|${OTHER})*`;

const TOKEN = new RegExp([
  "(/\\*[\\s\\S]*?(?:\\*/|$))", // 1 block comment
  "(//[^\\n]*)", // 2 line comment
  "(\"(?:[^\"\\\\\\n]|\\\\.)*\"?)", // 3 string
  "('(?:[^'\\\\\\n]|\\\\.)*'?)", // 4 character
  `(@${NAME}(?:\\.${NAME})*)`, // 5 annotation
  "\\b(0[xX][0-9a-fA-F_]+[lL]?|\\d[\\d_]*(?:\\.[\\d_]*)?(?:[eE][+-]?\\d+)?[fFdDlL]?)\\b", // 6 number
  `(${NAME})`, // 7 word
  "([^\\s\\w$])", // 8 punctuation
].join("|"), "g");

// Most words of a qualified class name, and most classes nested in one another followed
// (a class nested deeper is taken for a local one: no member found in it).
const MAX_PARTS = 32;
const MAX_NESTING = 32;

const KIND = [null, "com", "com", "str", "str", "ann", "num", "word", "punct"];

const escape = (s) =>
  s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

/**
 * The tokens of `text` ({ kind, s, i }; a word or an annotation not a keyword with
 * `word` and `where`, see above), and where its member classes are declared: their
 * paths of simple names (`Main.In`) to the offsets of their names.
 */
export function scan(text) {
  const tokens = [];
  for (const m of text.matchAll(TOKEN)) {
    let k = 1;
    while (m[k] === undefined) k++;
    tokens.push({ kind: KIND[k], s: m[0], i: m.index });
  }
  const sig = tokens.filter((t) => t.kind !== "com");
  const isName = (t) => t?.kind === "word" && !KEYWORDS.has(t.s);
  const adjacent = (a, b) => a && b && a.i + a.s.length === b.i;

  // First pass: what each name declared is. A name after a type (`Foo`, `int`, `p.Foo`,
  // `List<Foo>`, `Foo[]`, `Foo...`, `var`) and before `=`, `;`, `,`, `)`, `:`, `&` or `|`,
  // or after a comma of such a list, declares a variable: a field (a class body's
  // names, known in all of it), a parameter (in brackets: of the body that follows, or
  // of a lambda: until its statement ends) or a local (from there to its block's end).
  // Lambdas' names before `->` are parameters; names in `<...>` after modifiers or a
  // class's name are type parameters (of the body that follows). The second pass keeps
  // the names in scope at each word: before a dot a variable's name is the variable,
  // not a class of that name, and a type parameter's name is no class (as Java has it).
  const fieldsOf = new Map(); // index of a class body's `{` -> names of its fields
  {
    const blocks = []; // { cls (a class's body), base (brackets open around it), at }
    let paren = 0;
    let angle = 0; // type arguments open
    let typeParams = -1; // the depth of the type parameters open, if any
    let list = -1; // the bracket depth of the declarations a comma goes on with
    let head = false; // a class declared, its body not yet open
    let inCase = false; // in a `case` label (`case A ->` is no lambda)
    // After `instanceof`, while its type goes on (`p.Foo<? extends a, b>[]`): the bracket
    // its operand is in (`owner`, null outside any), or null when not after one. In a
    // record pattern's brackets (`Foo(var x, Bar(int y))`), that owner too, and the
    // depth of brackets the record opened at.
    let pattern = null;
    let record = null;
    // Of each bracket open: where it is, and what its content is as a condition. The
    // reference language has a condition bring in pattern variables when it is true and
    // when it is false: `x instanceof Foo f` brings `f` when true; `!a` swaps; `a && b`
    // brings what both bring when true, `a || b` what both bring when false; brackets
    // keep it; anything else brings none. A condition is read as terms joined by `||`,
    // each of operands joined by `&&` (`cur` the operand being read: its `!`s, whether
    // only they came so far, whether it is no condition of these, and its variables).
    // A statement of a block makes known after it, to the end of the block, what its
    // condition brings as it may complete (see `bringAfter`).
    // (Variables are kept as joined lists, `{ l, r }` or a token or null: joining is
    // then of a constant time, however deep the brackets.)
    const join = (a, b) => (a === null ? b : b === null ? a : { l: a, r: b });
    const brackets = [];
    const operand = () => ({ neg: 0, plain: true, other: false, T: null, F: null });
    const endOperand = (b) => {
      const o = b.cur;
      const [T, F] = o.other ? [null, null] : o.neg % 2 ? [o.F, o.T] : [o.T, o.F];
      b.terms[b.terms.length - 1].push({ T, F });
      b.cur = operand();
    };
    // What the condition in bracket `b` (read so far) brings when true and when false.
    const finish = (b) => {
      endOperand(b);
      if (b.bad) return { T: null, F: null };
      const terms = b.terms.map((ops) =>
        ops.length === 1 ? ops[0] : { T: ops.reduce((a, o) => join(a, o.T), null), F: null });
      if (terms.length === 1) return terms[0];
      return { T: null, F: terms.reduce((a, o) => join(a, o.F), null) };
    };
    // The token closing each bracket or brace (by where it opens), and the end of the
    // statement that starts at `k` (a block's brace; else its `;`, or a block's brace it
    // ends with: `if (c) { }`, but not `x = new int[] { };`, `try { } catch`, `do { }
    // while`).
    const pair = [];
    const back = []; // (and the one opening each, by where it closes)
    {
      const open = [];
      for (let k = 0; k < sig.length; k++) {
        const x = sig[k].s;
        if (x === "(" || x === "[" || x === "{") open.push(k);
        else if (x === ")" || x === "]" || x === "}") {
          const o = open.pop();
          if (o !== undefined) {
            pair[o] = k;
            back[k] = o;
          }
        }
      }
    }
    const last = sig.length - 1;
    const opens = (x) => x === "(" || x === "[" || x === "{";
    const closes = (x) => x === ")" || x === "]" || x === "}";
    const word = (k, w) => sig[k]?.kind === "word" && sig[k].s === w && sig[k - 1]?.s !== ".";
    // Whether the `?` at `m` is a wildcard's (kept: each `?` looked at once).
    const wild = [];
    const wildcardAt = (m) => {
      if (wild[m] === undefined) {
        let p = m - 1;
        // (Each step goes back: as many as the annotations before this `?`.)
        while (p >= 0) {
          const o = sig[p].s === ")" ? back[p] : undefined;
          if (o !== undefined && sig[o - 1]?.kind === "ann") p = o - 2;
          else if (sig[p].kind === "ann") p--;
          else break;
        }
        wild[m] = sig[p]?.s === "<" || sig[p]?.s === ",";
      }
      return wild[m];
    };
    // Whether a name at `k` before a `:` labels a statement (one at a statement's start:
    // after a block's brace, a `;`, an `else` or a `do`, the head of an `if`, a `while` or
    // a `for`, or another label or a case's `:`, not a ternary's).
    const labeled = [];
    // (A chain of labels, `a: b: while`, is read from its start, each knowing the one
    // before it, whichever is asked first.)
    const labels = (k) => {
      if (labeled[k] !== undefined) return labeled[k];
      let m = k;
      while (m >= 2 && labeled[m - 2] === undefined && sig[m - 1]?.s === ":" && isName(sig[m - 2])) m -= 2;
      for (; m <= k; m += 2) labeled[m] = isLabel(m);
      return labeled[k];
    };
    const isLabel = (k) => {
      if (!isName(sig[k]) || sig[k + 1]?.s !== ":") return false;
      const before = sig[k - 1];
      if (!before || before.s === "{" || before.s === "}" || before.s === ";") return true;
      if (before.kind === "word") return before.s === "else" || before.s === "do";
      if (before.s === ")") {
        const o = back[k - 1];
        return o !== undefined && (word(o - 1, "if") || word(o - 1, "while") || word(o - 1, "for"));
      }
      if (before.s !== ":") return false;
      // After a label known already (a chain of them, read from its start).
      if (labeled[k - 2] === true) return true;
      // The `:` of a `case` (or a `default`: as many ternaries' `?`s as `:`s back to it,
      // `case c ? 1 : 2:`), or of a label (no ternary back to the statement's start).
      // A wildcard's `?` (`case List<?> l:`) is none.
      let asks = 0;
      let colons = 0;
      for (let m = k - 2, n = 0; m >= 0 && n < 4096; m--, n++) {
        const x = sig[m].s;
        if (closes(x)) m = back[m] ?? m;
        else if (word(m, "case") || word(m, "default")) return asks === colons;
        else if (x === "?") {
          // (A wildcard's comes right after a `<` or a `,` of type arguments, its
          // annotations aside: `List<@N ?>`, `@N(1) ?`.)
          if (!wildcardAt(m)) asks++;
        } else if (x === ":") colons++;
        else if (x === ";" || x === "{" || x === "}") return asks === 0;
      }
      return false;
    };
    // The end of a statement with no keyword of its own (an expression's, a declaration's:
    // its `;`; a local class's: its body's brace).
    const plainEnd = (k) => {
      let m = k;
      while (sig[m] && (sig[m].kind === "ann" || (sig[m].kind === "word" && MODIFIERS.has(sig[m].s)))) {
        m = sig[m].kind === "ann" && sig[m + 1]?.s === "(" ? (pair[m + 1] ?? last) + 1 : m + 1;
      }
      const w = sig[m];
      if (w?.kind === "word" && (w.s === "class" || w.s === "interface" || w.s === "enum" ||
        (w.s === "record" && isName(sig[m + 1])))) {
        for (; m < sig.length; m++) if (sig[m].s === "{") return pair[m] ?? last;
        return last;
      }
      for (m = k; m < sig.length; m++) {
        const x = sig[m].s;
        if (opens(x)) {
          if (pair[m] === undefined) return last;
          m = pair[m];
        } else if (x === ";") return m;
        else if (closes(x)) return m - 1;
      }
      return last;
    };
    // The end of the statement that starts at `k`, as its kind has it (an `if` with its
    // `else`, a `try` with its `catch`es and `finally`, a `do` with its `while`).
    const ends = [];
    const endOf = (k) => {
      if (ends[k] !== undefined) return ends[k];
      // The statements gone into on the way, ending where the one gone into last does (a
      // body, an else's statement, a labeled one), and those whose end waits on one
      // (an `if`'s then, a `do`'s body: what each goes on with after it).
      let along = [];
      const waiting = [];
      let e = last;
      for (;;) {
        let done = true;
        if (ends[k] !== undefined) e = ends[k];
        else {
          along.push(k);
          const t = sig[k];
          const head = sig[k + 1]?.s === "(" ? pair[k + 1] : undefined;
          if (!t) e = last;
          else if (t.s === "{") e = pair[k] ?? last;
          else if (t.s === ";") e = k;
          else if (labels(k)) {
            k += 2;
            done = false;
          } else if (word(k, "if") && head !== undefined) {
            waiting.push({ kind: "if", along });
            along = [];
            k = head + 1;
            done = false;
          } else if ((word(k, "while") || word(k, "for")) && head !== undefined) {
            k = head + 1;
            done = false;
          } else if ((word(k, "switch") || word(k, "synchronized")) && head !== undefined) {
            e = sig[head + 1]?.s === "{" ? pair[head + 1] ?? last : head;
          } else if (word(k, "do")) {
            waiting.push({ kind: "do", along });
            along = [];
            k += 1;
            done = false;
          } else if (word(k, "try")) {
            let m = k + 1;
            if (sig[m]?.s === "(") m = (pair[m] ?? last) + 1;
            m = pair[m] ?? last;
            while (word(m + 1, "catch") && sig[m + 2]?.s === "(") m = pair[(pair[m + 2] ?? last) + 1] ?? last;
            if (word(m + 1, "finally")) m = pair[m + 2] ?? last;
            e = m;
          } else e = plainEnd(k);
        }
        if (!done) continue;
        // Ended at `e`: so did all gone into; then the one waiting goes on.
        let next = -1;
        while (next < 0) {
          if (along.length > 0) e = Math.max(e, along[0]);
          for (const at of along) ends[at] = e;
          const w = waiting.pop();
          if (!w) return e;
          along = w.along;
          if (w.kind === "if") {
            if (word(e + 1, "else")) next = e + 2;
          } else {
            const c = word(e + 1, "while") && sig[e + 2]?.s === "(" ? pair[e + 2] : undefined;
            if (c !== undefined) e = sig[c + 1]?.s === ";" ? c + 1 : c;
          }
        }
        k = next;
      }
    };
    const LOOPS = new Set(["for", "while", "do", "switch"]);
    // The loops, switches and labeled statements a `break` leaves (by where each starts):
    // each `break` read once, its target found by a stack of those open (by label too),
    // and all from it out to the target marked (by the depth marked down to, passed out
    // as each closes).
    const broken = new Set();
    // The statements a `break` has as its target (exits, as the reference language has
    // it: they can complete normally).
    const targeted = new Set();
    {
      const open = []; // { start, end, labels, kind, min }
      const breakable = []; // (where in `open` the loops and switches are)
      const byLabel = new Map();
      const tails = new Set(); // the `while`s of `do`s
      const close = () => {
        const e = open.pop();
        for (const l of e.labels) byLabel.get(l)?.pop();
        if (e.kind !== "labeled") breakable.pop();
        const d = open.length;
        if (e.min <= d) {
          broken.add(e.start);
          const up = open[d - 1];
          if (e.min < d && up) up.min = Math.min(up.min, e.min);
        }
      };
      const push = (start, kind, names) => {
        open.push({ start, end: endOf(start), labels: names, kind, min: Infinity });
        if (kind !== "labeled") breakable.push(open.length - 1);
        for (const l of names) {
          if (!byLabel.has(l)) byLabel.set(l, []);
          byLabel.get(l).push(open.length - 1);
        }
      };
      let names = [];
      let namedAt = -1;
      for (let j = 0; j < sig.length; j++) {
        while (open.length > 0 && open[open.length - 1].end < j) close();
        const t = sig[j];
        if (t.kind !== "word" || sig[j - 1]?.s === ".") continue;
        const own = j === namedAt ? names : [];
        if (labels(j)) {
          // (A chain of labels goes on in the same list.)
          if (j === namedAt) names.push(t.s);
          else names = [t.s];
          namedAt = j + 2;
          const s = sig[j + 2];
          if (s && !(s.kind === "word" && LOOPS.has(s.s)) && !labels(j + 2)) push(j + 2, "labeled", names);
          continue;
        }
        if (LOOPS.has(t.s) && !tails.has(j)) {
          if (t.s === "do") tails.add(endOf(j + 1) + 1);
          push(j, t.s === "switch" ? "switch" : "loop", own);
          continue;
        }
        if (t.s === "break" && open.length > 0) {
          const n = sig[j + 1];
          let at = -1;
          if (n?.s === ";") at = breakable[breakable.length - 1] ?? -1;
          else if (n) {
            const found = byLabel.get(n.s);
            at = found?.[found.length - 1] ?? -1;
          }
          const top = open[open.length - 1];
          if (at >= 0) {
            top.min = Math.min(top.min, at);
            targeted.add(open[at].start);
          }
        }
      }
      while (open.length > 0) close();
    }
    const JUMPS = new Set(["return", "throw", "break", "continue"]);
    // Whether the tokens from `a` to `b` (exclusive) are `true` alone, in brackets or not
    // (or nothing, when `empty`).
    const always = (a, b, empty) => {
      if (empty && b === a) return true;
      while (b - a > 2 && sig[a].s === "(" && pair[a] === b - 1) {
        a++;
        b--;
      }
      return b - a === 1 && sig[a].s === "true";
    };
    // Whether the statement at `k` cannot complete normally, as the reference language
    // has it (as far as is seen from the tokens: a `switch`'s cases are not matched
    // against its type).
    // (Worked out with no recursion: a statement whose parts are not known yet waits on
    // a stack while they are worked out first, each once.)
    const abr = [];
    const abrupt = (from) => {
      if (abr[from] !== undefined) return abr[from];
      const todo = [from];
      while (todo.length > 0) {
        const k = todo[todo.length - 1];
        if (abr[k] !== undefined) {
          todo.pop();
          continue;
        }
        const missing = [];
        // (A part is after the statement's start; one that is not is taken as completing
        // normally.)
        const get = (c) => {
          if (!(c > k)) return false;
          const v = abr[c];
          if (v === undefined) missing.push(c);
          return v === true;
        };
        const r = abruptOf(k, get);
        if (missing.length === 0) {
          abr[k] = r;
          todo.pop();
        } else for (const c of missing) todo.push(c);
      }
      return abr[from];
    };
    const abruptOf = (k, get) => {
      const t = sig[k];
      if (!t) return false;
      if (t.s === "{") {
        const e = pair[k] ?? last;
        let at = -1;
        for (let m = k + 1; m < e; m = Math.max(m + 1, endOf(m) + 1)) at = m;
        return at >= 0 && get(at);
      }
      if (labels(k)) return get(k + 2) && !targeted.has(k + 2);
      if (t.kind !== "word" || sig[k - 1]?.s === ".") return false;
      if (JUMPS.has(t.s)) return true;
      if (t.s === "yield") {
        // (Not a variable's: `yield = 1;`, `yield += 1;`, `yield++;`, `yield.x();`; but
        // `yield ++x;` is a yield.)
        const n = sig[k + 1];
        const n2 = sig[k + 2];
        return !!n && !(n.s === "=" || n.s === "." || n.s === "[" || n.s === ";" ||
          ((n.s === "+" || n.s === "-") && n2?.s === n.s && adjacent(n, n2) && sig[k + 3]?.s === ";") ||
          (n.kind === "punct" && n2?.s === "=" && adjacent(n, n2)) ||
          (n.s === "<" && n2?.s === "<") || (n.s === ">" && n2?.s === ">"));
      }
      const head = sig[k + 1]?.s === "(" ? pair[k + 1] : undefined;
      if (t.s === "if" && head !== undefined) {
        const then = endOf(head + 1);
        if (!word(then + 1, "else")) return false;
        const a = get(head + 1);
        const b = get(then + 2);
        return a && b;
      }
      if (t.s === "while" && head !== undefined) return always(k + 2, head, false) && !targeted.has(k);
      if (t.s === "do") {
        const body = endOf(k + 1);
        const c = sig[body + 2]?.s === "(" ? pair[body + 2] : undefined;
        return c !== undefined && always(body + 3, c, false) && !targeted.has(k);
      }
      if (t.s === "for" && head !== undefined) {
        const semis = [];
        for (let m = k + 2; m < head; m++) {
          if (opens(sig[m].s)) m = pair[m] ?? head;
          else if (sig[m].s === ";") semis.push(m);
        }
        return semis.length === 2 && always(semis[0] + 1, semis[1], true) && !targeted.has(k);
      }
      if (t.s === "synchronized" && head !== undefined) return get(head + 1);
      if (t.s === "try") {
        let m = k + 1;
        if (sig[m]?.s === "(") m = (pair[m] ?? last) + 1;
        let all = get(m);
        m = pair[m] ?? last;
        while (word(m + 1, "catch") && sig[m + 2]?.s === "(") {
          const body = (pair[m + 2] ?? last) + 1;
          const v = get(body);
          all = all && v;
          m = pair[body] ?? last;
        }
        const fin = word(m + 1, "finally") && get(m + 2);
        return all || fin;
      }
      if (t.s === "switch" && head !== undefined && sig[head + 1]?.s === "{") {
        // With a default, no break of its own, and each rule (or the last group) not
        // completing normally.
        const e = pair[head + 1] ?? last;
        let fallback = false;
        let rules = 0;
        let rulesOk = true;
        let at = -1;
        for (let m = head + 2; m < e;) {
          if (word(m, "case") || word(m, "default")) {
            if (word(m, "default")) fallback = true;
            let c = m + 1;
            for (; c < e; c++) {
              const x = sig[c].s;
              if (opens(x)) c = pair[c] ?? e;
              else if (x === ":" || (x === "-" && sig[c + 1]?.s === ">" && adjacent(sig[c], sig[c + 1]))) break;
              // (`case null, default`.)
              else if (word(c, "default")) fallback = true;
            }
            if (sig[c]?.s === ":") {
              // A group starts: no statement of it yet.
              at = -1;
              m = c + 1;
              continue;
            }
            rules++;
            const body = c + 2;
            const end = sig[body]?.s === "{" || word(body, "throw") ? endOf(body) : plainEnd(body);
            if (!(sig[body]?.s === "{" || word(body, "throw")) || !get(body)) rulesOk = false;
            m = Math.max(m + 1, end + 1);
            continue;
          }
          at = m;
          m = Math.max(m + 1, endOf(m) + 1);
        }
        return fallback && !targeted.has(k) && (rules > 0 ? rulesOk : at >= 0 && get(at));
      }
      return false;
    };
    // The condition of the statement whose keyword is at `stmt` (an `if`, a `while`, a
    // `do`'s `while` at `kw`, or a `for`: its brackets `b`, closing at `j`) read: its
    // variables known after it as the reference language has it. After `if (c) S`, what
    // `c` brings when false if S cannot complete normally; with `else T`, that if T can,
    // or what it brings when true if S can and T cannot. After a loop no `break` leaves,
    // what its condition brings when false.
    const bringAfter = (b, stmt, kw, j) => {
      if (b.after === "if") {
        const r = finish(b);
        const end = endOf(j + 1);
        const then = abrupt(j + 1);
        if (!word(end + 1, "else")) {
          if (then) knownAfter(r.F);
        } else {
          const other = abrupt(end + 2);
          if (then && !other) knownAfter(r.F);
          else if (!then && other) knownAfter(r.T);
        }
        return;
      }
      const F = b.after === "for" ? b.forF : finish(b).F;
      if (F && !broken.has(stmt)) knownAfter(F);
    };
    // The `do`s whose `while` is still to come (where, and in how many blocks), and the
    // `do` of each `while` that ends one.
    const dos = [];
    const doOf = new Map();
    const restart = (b) => {
      b.terms = [[]];
      b.cur = operand();
      b.bad = false;
    };
    // Whether the statement whose keyword is at `k` is one of a block (not the body of
    // another statement, nor an else's).
    const inBlock = (k) => {
      const before = sig[k - 1];
      return !before || before.s === "{" || before.s === "}" || before.s === ";" || before.s === ":";
    };
    const knownAfter = (vars) => {
      const todo = vars === null || vars === undefined ? [] : [vars];
      while (todo.length > 0) {
        const v = todo.pop();
        if (v.s === undefined) todo.push(v.l, v.r);
        else v.decl = "local";
      }
    };
    const typeGoesOn = (t) =>
      isName(t) || t.s === "final" || t.s === "." || t.s === "<" || t.s === ">" ||
      t.s === "?" || t.s === "[" || t.s === "]" || t.s === "&" ||
      (angle > 0 && (t.s === "," || t.s === "extends" || t.s === "super"));
    const lambda = (k) => {
      const b = sig[k];
      if (isName(b)) {
        b.decl = "param";
        return;
      }
      if (b?.s !== ")") return;
      let d = 0;
      for (let m = k; m >= 0; m--) {
        const x = sig[m];
        if (x.s === ")") d++;
        else if (x.s === "(") {
          if (--d === 0) return;
        } else if (d === 1 && isName(x) && (sig[m + 1].s === "," || sig[m + 1].s === ")")) {
          x.decl = "param";
        }
      }
    };
    for (let j = 0; j < sig.length; j++) {
      const t = sig[j];
      const prev = sig[j - 1];
      const next = sig[j + 1];
      const top = blocks[blocks.length - 1];
      const base = top?.base ?? 0;
      // The bracket open in this block (the condition this token is of), if any.
      const cb = brackets.length > base ? brackets[brackets.length - 1] : null;
      if (pattern !== null && !typeGoesOn(t)) {
        // A record pattern's brackets.
        if (t.s === "(" && (isName(prev) || (prev.s === ">" && prev.closes))) {
          record = { owner: pattern.owner, at: paren + 1 };
        }
        pattern = null;
      }
      if (t.kind === "punct") {
        if (t.s === "(") {
          paren++;
          const b = { after: prev?.s, at: j, group: cb?.cur.plain === true, slot: 0 };
          restart(b);
          brackets.push(b);
        } else if (t.s === ")") {
          paren = Math.max(0, paren - 1);
          const b = brackets.pop();
          const pb = brackets.length > base ? brackets[brackets.length - 1] : null;
          if (b?.group && pb) {
            const r = finish(b);
            pb.cur.T = join(pb.cur.T, r.T);
            pb.cur.F = join(pb.cur.F, r.F);
          }
          if (pb) pb.cur.plain = false;
          if (b?.after === "if" || b?.after === "while" || b?.after === "for") {
            const kw = b.at - 1;
            const stmt = doOf.get(kw) ?? kw;
            if (inBlock(stmt)) bringAfter(b, stmt, kw, j);
          }
          if (paren < list) list = -1;
          if (record !== null && paren < record.at) record = null;
        } else if (t.s === "{" || t.s === "}") {
          if (t.s === "{") blocks.push({ cls: head, base: paren, at: j });
          else {
            blocks.pop();
            while (dos.length > 0 && dos[dos.length - 1].depth > blocks.length) dos.pop();
          }
          head = false;
          angle = 0;
          typeParams = -1;
          list = -1;
          inCase = false;
        } else if (t.s === ";") {
          head = false;
          angle = 0;
          typeParams = -1;
          inCase = false;
          if (paren <= base) {
            list = -1;
            t.ends = true;
          }
        } else if (t.s === "<") {
          const params = (prev?.kind === "word" && MODIFIERS.has(prev.s)) ||
            prev?.s === "{" || prev?.s === ";" || prev?.s === "}" ||
            (adjacent(prev, t) && isName(prev) && CLASS_HEADS.has(sig[j - 2]?.s));
          if (params || (adjacent(prev, t) && (isName(prev) || prev.s === "."))) {
            angle++;
            t.opens = true;
            if (params && typeParams < 0) typeParams = angle;
          }
        } else if (t.s === ">") {
          if (prev?.s === "-" && adjacent(prev, t)) {
            if (inCase) inCase = false;
            else lambda(j - 2);
          } else if (angle > 0) {
            if (angle === typeParams) typeParams = -1;
            angle--;
            t.closes = true;
          }
        } else if (t.s === ":") {
          inCase = false;
        }
        if (cb && t.s !== "(" && t.s !== ")") {
          const twin = (a, b) => a?.s === b?.s && adjacent(a, b);
          if ((t.s === "&" || t.s === "|") && twin(t, next)) {
            endOperand(cb);
            if (t.s === "|") cb.terms.push([]);
          } else if ((t.s === "&" || t.s === "|") && twin(prev, t)) {
            // (The second of `&&`, `||`.)
          } else if (t.s === ";") {
            // A for's: its condition (between the semicolons) read.
            if (cb.after === "for" && cb.slot++ === 1) cb.forF = finish(cb).F;
            restart(cb);
          } else if (t.s === "!" && cb.cur.plain && !(next?.s === "=" && adjacent(t, next))) {
            cb.cur.neg++;
          } else if (t.s === "." || t.s === "[" || t.s === "]" || t.opens || t.closes ||
            (angle > 0 && (t.s === "?" || t.s === "," || t.s === "&"))) {
            cb.cur.plain = false;
          } else if (t.s === "?" || t.s === ":" || t.s === "-" && next?.s === ">" ||
            (t.s === "=" && !(next?.s === "=" && adjacent(t, next)) &&
              !(prev && "=!<>".includes(prev.s) && adjacent(prev, t)))) {
            // Below `&&` and `||`: the whole is no condition of these.
            cb.bad = true;
          } else {
            cb.cur.other = true;
            cb.cur.plain = false;
          }
        }
        continue;
      }
      if (cb && t.s !== "instanceof") cb.cur.plain = false;
      if (t.kind === "ann") {
        if (t.s === "@interface") head = true;
        continue;
      }
      if (t.kind !== "word") continue;
      // A case's guard word (after a pattern's variable or its record's bracket), no name.
      if (inCase && t.s === "when" && (prev?.decl !== undefined || prev?.s === ")")) {
        t.guard = true;
        continue;
      }
      if (KEYWORDS.has(t.s)) {
        if (CLASS_HEADS.has(t.s) && prev?.s !== ".") head = true;
        if (t.s === "case") inCase = true;
        if (t.s === "do") dos.push({ at: j, depth: blocks.length });
        // A `do`'s `while`: after its body, in as many blocks.
        if (t.s === "while" && (prev?.s === "}" || prev?.s === ";") &&
          dos[dos.length - 1]?.depth === blocks.length) {
          doOf.set(j, dos.pop().at);
        }
        // Its variable is known in the body or the statement after (as a parameter),
        // or after a statement as its condition brings it (see `brackets`).
        if (t.s === "instanceof") {
          pattern = { owner: cb };
          if (cb) cb.cur.plain = false;
        }
        continue;
      }
      if (typeParams > 0 && angle === typeParams && (prev.s === "," || prev.opens)) {
        t.decl = "type";
        continue;
      }
      if (!next || !top) continue;
      const ends = next.s === ";" || next.s === "," || next.s === ")" || next.s === ":" ||
        next.s === "&" || next.s === "|" || (next.s === "=" && sig[j + 2]?.s !== "=") ||
        // A pattern before a `?` (`x instanceof Foo f ? f.k() : 0`).
        (pattern !== null && angle === 0 && next.s === "?") ||
        // A pattern of a case (`case Foo f ->`, `case Foo f when f.ok() ->`).
        (inCase && ((next.s === "-" && sig[j + 2]?.s === ">" && adjacent(next, sig[j + 2])) ||
          next.s === "when"));
      if (!ends) continue;
      const typeBefore = prev && (isName(prev) || PRIMITIVES.has(prev.s) || prev.s === "var" ||
        (prev.s === ">" && prev.closes) || prev.s === "]" ||
        (prev.s === "." && sig[j - 2]?.s === "." && sig[j - 3]?.s === "."));
      // (A comma in type arguments goes on with no list.)
      if (!typeBefore && !(prev?.s === "," && paren === list && angle === 0)) continue;
      list = paren;
      // A pattern's variable (of `instanceof`, see there; in a record pattern, as its
      // pattern's), and a case's: known to the end of the block it is in.
      if (pattern !== null) {
        t.decl = "param";
        if (pattern.owner) pattern.owner.cur.T = join(pattern.owner.cur.T, t);
        pattern = null;
      } else if (record !== null && paren >= record.at) {
        t.decl = "param";
        if (record.owner) record.owner.cur.T = join(record.owner.cur.T, t);
      }
      else if (inCase) t.decl = "local";
      else if (paren > base) t.decl = "param";
      else if (top.cls) {
        t.decl = "field";
        if (!fieldsOf.has(top.at)) fieldsOf.set(top.at, []);
        fieldsOf.get(top.at).push(t.s);
      } else t.decl = "local";
    }
  }
  // Names in scope (how many times each is), the ones each block open brought, and those
  // brought for the body or statement to come (parameters).
  const vars = new Map();
  const typeNames = new Map();
  const frames = [];
  let params = [];
  const bring = (map, name, into) => {
    map.set(name, (map.get(name) ?? 0) + 1);
    into.push({ map, name });
  };
  const drop = (list) => {
    for (const { map, name } of list) map.set(name, map.get(name) - 1);
  };
  const isVar = (name) => (vars.get(name) ?? 0) > 0;

  const decls = new Map();
  // Class bodies open: each { path (simple names from the top-level class, dotted; null
  // for a local class, which is no member), depth }.
  const scopes = [];
  // Of each brace open, whether it is a class's body.
  const braces = [];
  // For each word, the paths of the classes whose bodies it is in, outermost first.
  let scope = [];
  // Local classes declared (a class in a block, or a member of one: no path names it),
  // each with the depth of braces it is declared at (seen while the braces around it are
  // open), and how many of each name are.
  const locals = [];
  const localNames = new Map();
  const local = (name, depth) => {
    locals.push({ name, depth });
    localNames.set(name, (localNames.get(name) ?? 0) + 1);
  };
  let pending = null; // a class declared, its body not yet open
  let typeList = false;
  let typeListArgs = 0; // the type argument depth its list was started at
  let typeArgs = 0;
  for (let j = 0; j < sig.length; j++) {
    const t = sig[j];
    const prev = sig[j - 1];
    const next = sig[j + 1];
    if (t.kind === "punct") {
      if (t.s === "{") {
        if (pending !== null) {
          const outer = scopes.length ? scopes[scopes.length - 1].path : null;
          const member = braces.length === 0 || braces[braces.length - 1];
          const path = member && (outer !== null || scopes.length === 0) && scopes.length < MAX_NESTING
            ? (outer === null ? pending.name : `${outer}.${pending.name}`)
            : null;
          if (path !== null) decls.set(path, pending.at);
          // (A local class's name was noted at its head; one nested too deep is noted here.)
          else if (!pending.local) local(pending.name, braces.length);
          scopes.push({ path, depth: braces.length });
          scope = scopes.map((s) => s.path).filter((p) => p !== null);
          braces.push(true);
        } else {
          braces.push(false);
        }
        const frame = params;
        params = [];
        for (const name of fieldsOf.get(j) ?? []) bring(vars, name, frame);
        frames.push(frame);
        pending = null;
        typeList = false;
        typeArgs = 0;
      } else if (t.s === "}") {
        braces.pop();
        drop(frames.pop() ?? []);
        while (locals.length && locals[locals.length - 1].depth > braces.length) {
          const l = locals.pop();
          localNames.set(l.name, localNames.get(l.name) - 1);
        }
        if (scopes.length && scopes[scopes.length - 1].depth === braces.length) {
          scopes.pop();
          scope = scopes.map((s) => s.path).filter((p) => p !== null);
        }
        typeArgs = 0;
      } else if (t.s === ";") {
        pending = null;
        typeList = false;
        typeArgs = 0;
        if (t.ends) {
          drop(params);
          params = [];
        }
      } else if (t.s === "<" && (
        // Type arguments, written right after their type (a comparison has spaces, or
        // follows a variable), or type parameters after modifiers or a statement's start.
        (adjacent(prev, t) && (prev.s === "." || (isName(prev) && !isVar(prev.s)))) ||
        (prev?.kind === "word" && MODIFIERS.has(prev.s)) ||
        prev?.s === "{" || prev?.s === ";" || prev?.s === "}")) {
        typeArgs++;
      } else if (t.s === ">" && typeArgs > 0) {
        typeArgs--;
        if (typeArgs < typeListArgs) typeList = false;
      } else if (t.s === "(" || t.s === "=") {
        typeList = false;
      }
      continue;
    }
    if (t.kind === "ann") {
      if (t.s === "@interface") {
        if (next?.kind === "word") pending = { name: next.s, at: next.i };
        continue;
      }
      const name = t.s.slice(1);
      const dot = name.lastIndexOf(".");
      t.word = name.slice(dot + 1);
      t.where = { qualifier: name.slice(0, dot + 1), typePos: true, scope };
      continue;
    }
    if (t.kind !== "word") continue;
    if (KEYWORDS.has(t.s)) {
      if (CLASS_HEADS.has(t.s) && next?.kind === "word" && prev?.s !== ".") {
        // Local when declared in braces that are not a class's body, or in a local
        // class's body.
        const inClass = braces.length > 0 && braces[braces.length - 1];
        const isLocal = braces.length > 0 &&
          (!inClass || (scopes.length > 0 && scopes[scopes.length - 1].path === null));
        pending = { name: next.s, at: next.i, local: isLocal };
        if (isLocal) local(next.s, braces.length);
      }
      if (TYPE_LIST.has(t.s)) {
        typeList = true;
        typeListArgs = typeArgs;
      }
      continue;
    }
    // A variable before a dot: what follows is its member. A type parameter: no class.
    const variable = (isVar(t.s) && next?.s === ".") || t.decl === "type" ||
      (typeNames.get(t.s) ?? 0) > 0;
    // Its qualifier: the chain of the word before the dot before it, if a name's (and
    // short enough to name a class: longer chains are taken for members, keeping the
    // pass linear).
    let qualifier = "";
    t.parts = 1;
    if (prev?.s === ".") {
      const before = sig[j - 2];
      const named = isName(before) && before.chain !== undefined && before.parts < MAX_PARTS;
      qualifier = named ? before.chain : null;
      t.parts = named ? before.parts + 1 : MAX_PARTS;
    }
    t.chain = qualifier === null || variable ? undefined : qualifier + t.s + ".";
    if (variable) qualifier = null;
    const after = sig[j + 2];
    const cast =
      prev?.s === "(" &&
      next?.s === ")" &&
      !(sig[j - 2]?.kind === "word" && (CONDITION.has(sig[j - 2].s) || isName(sig[j - 2]))) &&
      (isName(after) || VALUE_WORDS.has(after?.s) || after?.kind === "num" || after?.kind === "str" ||
        after?.s === "(" || after?.s === "!" || after?.s === "~");
    const typePos =
      (prev?.kind === "word" && TYPE_AFTER.has(prev.s)) ||
      (typeList && (prev?.s === "," || prev?.s === "&")) ||
      typeArgs > 0 ||
      isName(next) ||
      next?.s === "." ||
      (next?.s === "<" && adjacent(t, next)) ||
      (next?.s === "[" && after?.s === "]") ||
      cast;
    t.word = t.s;
    // A local class's name (before the class's body too, as in its head) names no class
    // of the input by a path (its own name there is another).
    // A name declared (a variable's, a type parameter's) is no class either.
    const hidden = t.decl !== undefined || t.guard === true ||
      (qualifier === "" && (localNames.get(t.s) ?? 0) > 0);
    t.where = { qualifier: hidden ? null : qualifier, typePos, scope };
    // A name declared comes into scope.
    if (t.decl === "param") bring(vars, t.s, params);
    else if (t.decl === "type") bring(typeNames, t.s, params);
    else if (t.decl === "local") bring(vars, t.s, frames[frames.length - 1] ?? params);
  }
  return { tokens, decls };
}

/**
 * HTML of `text`, and where its classes are declared (see `scan`). `classOf(word, where)`
 * gives the raw name of the class a word names, or undefined. `marks` (as the engine
 * gives them: { start, end, kind, class, key, declared }, in order) name what a word
 * names first: a class's, linked to it; a field's or a method's, linked by its key.
 */
export function highlight(text, classOf, marks = []) {
  const { tokens, decls } = scan(text);
  // Marks by where they end (an annotation's token holds its `@` and qualifier).
  const byEnd = new Map(marks.map((m) => [m.end, m]));
  let out = "";
  let last = 0;
  for (const t of tokens) {
    out += escape(text.slice(last, t.i));
    last = t.i + t.s.length;
    const e = escape(t.s);
    const mark = byEnd.get(last);
    const marked = mark !== undefined && mark.start >= t.i;
    // A constructor's name, as its class's.
    const ctor = marked && mark.kind === "method" && mark.key.includes(".<init>(");
    if (marked && mark.kind !== "class" && !ctor && t.kind === "word") {
      const decl = mark.declared ? " decl" : "";
      out += `<span class="member name${decl}" data-class="${escape(mark.class)}" data-key="${escape(mark.key)}">${e}</span>`;
      continue;
    }
    const raw = marked && (mark.kind === "class" || ctor)
      ? mark.class
      : t.where ? classOf(t.word, t.where) : undefined;
    const link = (cls) => `<span class="${cls} name" data-raw="${escape(raw)}">${e}</span>`;
    if (t.kind === "com") out += `<span class="com">${e}</span>`;
    else if (t.kind === "str") out += `<span class="str">${e}</span>`;
    else if (t.kind === "num") out += `<span class="num">${e}</span>`;
    else if (t.kind === "ann") out += raw !== undefined ? link("ann") : `<span class="ann">${e}</span>`;
    else if (t.kind === "punct") out += e;
    else if (KEYWORDS.has(t.s)) out += `<span class="kw">${e}</span>`;
    else if (raw !== undefined) out += link("ty");
    else if (/^[A-Z]/.test(t.s)) out += `<span class="ty">${e}</span>`;
    else out += e;
  }
  return { html: out + escape(text.slice(last)), decls };
}
