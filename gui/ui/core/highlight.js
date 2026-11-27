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

const TOKEN = new RegExp([
  "(/\\*[\\s\\S]*?(?:\\*/|$))", // 1 block comment
  "(//[^\\n]*)", // 2 line comment
  "(\"(?:[^\"\\\\\\n]|\\\\.)*\"?)", // 3 string
  "('(?:[^'\\\\\\n]|\\\\.)*'?)", // 4 character
  "(@[A-Za-z_$][\\w$]*(?:\\.[A-Za-z_$][\\w$]*)*)", // 5 annotation
  "\\b(0[xX][0-9a-fA-F_]+[lL]?|\\d[\\d_]*(?:\\.[\\d_]*)?(?:[eE][+-]?\\d+)?[fFdDlL]?)\\b", // 6 number
  "([A-Za-z_$][\\w$]*)", // 7 word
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
    {
      const open = [];
      for (let k = 0; k < sig.length; k++) {
        const x = sig[k].s;
        if (x === "(" || x === "[" || x === "{") open.push(k);
        else if (x === ")" || x === "]" || x === "}") {
          const o = open.pop();
          if (o !== undefined) pair[o] = k;
        }
      }
    }
    const last = sig.length - 1;
    const GOES_ON = new Set([")", ";", ",", ".", "else", "catch", "finally", "while"]);
    const stmtEnd = (k) => {
      if (sig[k]?.s === "{") return pair[k] ?? last;
      for (let m = k; m < sig.length; m++) {
        const x = sig[m].s;
        if (x === "(" || x === "[" || x === "{") {
          if (pair[m] === undefined) return last;
          const after = sig[pair[m] + 1];
          if (x === "{" && !(after && GOES_ON.has(after.s))) return pair[m];
          m = pair[m];
        } else if (x === ";") return m;
        else if (x === ")" || x === "]" || x === "}") return m - 1;
      }
      return last;
    };
    const JUMPS = new Set(["return", "throw", "break", "continue", "yield"]);
    // Whether the statement at `k` cannot complete normally, as far as is seen: one that
    // jumps, or a block whose last statement is one.
    const abrupt = (k) => {
      for (let n = 0; n < 64; n++) {
        const t = sig[k];
        if (!t) return false;
        if (t.s !== "{") return t.kind === "word" && JUMPS.has(t.s);
        const e = pair[k] ?? last;
        let at = -1;
        for (let m = k + 1; m < e; m = Math.max(m + 1, stmtEnd(m) + 1)) at = m;
        if (at < 0) return false;
        k = at;
      }
      return false;
    };
    const LOOPS = new Set(["for", "while", "do", "switch"]);
    // Whether the statements from `from` to `to` hold a `break` of the loop they are the
    // body of (`label` its label, if any; `nested`: of a loop in it, where only a
    // `break` of that label is).
    const breaks = (from, to, label, nested) => {
      for (let m = from; m <= to && m < sig.length; m++) {
        const t = sig[m];
        if (t.kind !== "word") continue;
        if (t.s === "break") {
          const n = sig[m + 1];
          if ((!nested && n?.s === ";") || (label !== null && n?.s === label)) return true;
        } else if (LOOPS.has(t.s) && sig[m - 1]?.s !== ".") {
          const e = stmtEnd(m);
          if (label !== null && breaks(m + 1, e, label, true)) return true;
          m = e;
        }
      }
      return false;
    };
    const labelOf = (k) => (sig[k - 1]?.s === ":" && isName(sig[k - 2]) ? sig[k - 2].s : null);
    // The condition of the statement whose keyword is at `stmt` (an `if`, a `while`, a
    // `do`'s `while` at `kw`, or a `for`: its brackets `b`, closing at `j`) read: its
    // variables known after it as the reference language has it. After `if (c) S`, what
    // `c` brings when false if S cannot complete normally; with `else T`, that if T can,
    // or what it brings when true if S can and T cannot. After a loop with no `break` of
    // its own, what its condition brings when false. (Whether a statement can complete
    // normally is seen from its last statement only.)
    const bringAfter = (b, stmt, kw, j) => {
      if (b.after === "if") {
        const r = finish(b);
        const end = stmtEnd(j + 1);
        const then = abrupt(j + 1);
        if (sig[end + 1]?.s !== "else") {
          if (then) knownAfter(r.F);
        } else {
          const other = abrupt(end + 2);
          if (then && !other) knownAfter(r.F);
          else if (!then && other) knownAfter(r.T);
        }
        return;
      }
      const F = b.after === "for" ? b.forF : finish(b).F;
      const label = labelOf(stmt);
      const body = stmt === kw ? [j + 1, stmtEnd(j + 1)] : [stmt + 1, kw - 1];
      if (F && !breaks(body[0], body[1], label, false)) knownAfter(F);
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
 * gives the raw name of the class a word names, or undefined.
 */
export function highlight(text, classOf) {
  const { tokens, decls } = scan(text);
  let out = "";
  let last = 0;
  for (const t of tokens) {
    out += escape(text.slice(last, t.i));
    last = t.i + t.s.length;
    const e = escape(t.s);
    const raw = t.where ? classOf(t.word, t.where) : undefined;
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
