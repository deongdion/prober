// Tabs of files, each a top-level class's as written (or its smali, with the smali of the
// classes nested in it), highlighted, with line numbers and a find bar. A click on a class
// name opens that class (in its file's tab); on a field's or a method's, its declaration.

import { api } from "../core/api.js";
import { on, emit } from "../core/registry.js";
import { highlight, scan, NAME } from "../core/highlight.js";
import { highlightSmali } from "../core/smali.js";
import { declaringClass } from "../core/members.js";

// A file's package, and its imports (not static) of a class or of a package whole: names of
// any letters, as the highlighter's.
const PACKAGE = new RegExp(`^package (${NAME}(?:\\.${NAME})*);`, "m");
const IMPORT = new RegExp(`^import (?!static )(${NAME}(?:\\.${NAME})*?)(\\.\\*)?;`, "gm");

// Past this much text, shown plain (highlighting it would stall the window).
const HIGHLIGHT_MAX = 2 << 20;

export function mountCode(host) {
  host.innerHTML = `
    <div class="tabs" id="tabs"></div>
    <div id="notice"></div>
    <div class="code-wrap">
      <div class="findbar" id="findbar" hidden>
        <input type="text" id="find" placeholder="Find in file">
        <span class="count" id="find-count"></span>
        <button id="find-close" title="Close (Esc)">×</button>
      </div>
      <div class="code" id="code"><div class="welcome"><h1 id="welcome-name"></h1><p>Open an APK, dex, jar or class file to begin (Ctrl+O).</p></div></div>
      <div class="loading" id="loading" hidden>Decompiling…</div>
    </div>
    <div class="views" id="views" hidden>
      <button data-view="java" title="The class as Java">Java</button>
      <button data-view="smali" title="The class's smali, as disassembled from the dex (Ctrl+Shift+S)">Smali</button>
    </div>`;
  const tabsEl = host.querySelector("#tabs");
  const code = host.querySelector("#code");
  const notice = host.querySelector("#notice");
  const loading = host.querySelector("#loading");
  const findbar = host.querySelector("#findbar");
  const find = host.querySelector("#find");
  const findCount = host.querySelector("#find-count");
  const views = host.querySelector("#views");
  api.about().then(([name]) => (host.querySelector("#welcome-name").textContent = name));

  /**
   * Open tabs, one a file: { raw (its top-level class), title, view ("java" or "smali"),
   * and by view (`viewOf`): { text, notes, scroll, loading (the request for its text);
   * of the smali, heads (each class's raw name and the line, from 0, heading it) } }.
   */
  let tabs = [];
  let current = null;
  /**
   * The input's classes: output name -> { raw, top (raw name of its file's class), supers
   * (raw names of its direct supertypes), private (a member class declared so) }.
   */
  let classes = new Map();
  /** Raw name -> output name. */
  let display = new Map();

  on("input-opened", (input) => {
    moves++;
    tabs = [];
    current = null;
    asked.clear();
    classes = new Map();
    display = new Map();
    for (const c of input.classes) {
      classes.set(c.display, {
        raw: c.raw,
        top: c.top_class ?? c.raw,
        supers: c.supers,
        private: c.private_member,
      });
      display.set(c.raw, c.display);
    }
    renderTabs();
    notice.textContent = "";
    loading.hidden = true;
    views.hidden = true;
    const top = input.classes.filter((c) => !c.top_class).length;
    code.innerHTML = input.closed
      ? `<div class="welcome"><p>No input open (Ctrl+O to open one).</p></div>`
      : `<div class="welcome"><p>${top} classes (${input.classes.length} with nested ones). Pick one on the left (or Ctrl+P to filter).</p></div>`;
  });

  on("open-class", (raw) => show(raw));
  // A member's declaration: { class (raw name of its class), key (see api.classCode) }.
  on("open-member", openMember);

  /** How many times what is shown was asked to change (a class shown, an input opened). */
  let moves = 0;
  /** How many lookups of a declaration go on. */
  let lookups = 0;

  /**
   * Opens the declaration of what `key` names, of class `raw`: in that class's file, else
   * in that of the first of its supertypes of the input declaring it, as Java looks (a
   * member referred to through a class that inherits it); else that class. Left undone
   * when something else is shown meanwhile.
   */
  async function openMember({ class: raw, key }) {
    // (One asked for later, or a class shown meanwhile, makes this one stale.)
    const at = ++moves;
    const tab = current;
    const stale = () => moves !== at || current !== tab;
    const supersOf = (c) => (display.has(c) ? classes.get(display.get(c))?.supers ?? [] : undefined);
    loading.hidden = false;
    lookups++;
    let found;
    try {
      found = await declaringClass(raw, key, supersOf, (c) => marksOf(topOf(c)), stale);
    } finally {
      lookups--;
    }
    // Left undone: what it asked for not kept, unless another lookup still goes on.
    if (found === undefined) {
      if (lookups === 0) asked.clear();
      return;
    }
    loading.hidden = true;
    const target = found ?? { raw, key };
    // Of the files asked for to find it, that shown only kept (the others not to be held).
    const shown = topOf(target.raw);
    for (const top of [...asked.keys()]) if (top !== shown) asked.delete(top);
    show(target.raw, null, null, target.key);
  }

  /** The raw name of the top-level class of class `raw`'s file. */
  const topOf = (raw) => (display.has(raw) && classes.get(display.get(raw))?.top) || raw;

  /**
   * The Java of files not shown, asked for to find a declaration: top-level class raw name
   * -> the request (its answer taken by the file's tab when opened). The latest few only.
   */
  const asked = new Map();
  /** The answer of `api.classCode(top)`, asked for once while kept. */
  function codeOf(top) {
    let p = asked.get(top);
    if (!p) {
      p = api.classCode(top);
      // (A failure is not kept: asked again next time.)
      p.catch(() => asked.get(top) === p && asked.delete(top));
      asked.set(top, p);
      while (asked.size > 16) asked.delete(asked.keys().next().value);
    }
    return p;
  }

  /** The marks of the file of top-level class `top` (its tab's, else asked for). */
  async function marksOf(top) {
    const v = tabs.find((t) => t.raw === top)?.java;
    if (v?.loading) await v.loading.catch(() => {});
    if (v?.text != null) return v.marks ?? [];
    return codeOf(top).then((r) => r?.marks ?? [], () => []);
  }
  // A place in a class's file: { raw (its top-level class), line (from 1), start, end }.
  on("open-at", ({ raw, line }) => show(raw, line));

  /** A tab's view of kind `kind` (its own by default), made empty when first asked for. */
  const viewOf = (tab, kind = tab.view) =>
    (tab[kind] ??= { text: null, notes: [], scroll: 0, loading: null });

  /**
   * Shows class `raw`: its file's tab (opened if need be, in the view of the tab shown), in
   * view `kind` when given, at line `line` (from 1) of its Java when given, at the
   * declaration of what `key` names when given (in its Java), else at its declaration if
   * nested.
   */
  async function show(raw, line = null, kind = null, key = null) {
    moves++;
    const name = display.get(raw);
    const top = (name !== undefined && classes.get(name)?.top) || raw;
    if (current) viewOf(current).scroll = code.scrollTop;
    let tab = tabs.find((t) => t.raw === top);
    if (!tab) {
      const shown = display.get(top) ?? top;
      tab = { raw: top, title: shown.slice(shown.lastIndexOf(".") + 1), view: current?.view ?? "java" };
      tabs.push(tab);
    }
    if (line !== null || key !== null) tab.view = "java";
    else if (kind !== null) tab.view = kind;
    current = tab;
    renderTabs();
    emit("class-shown", top);
    const v = viewOf(tab);
    if (v.text === null) {
      loading.hidden = false;
      code.textContent = "";
      notice.textContent = "";
      // One request a view: showing it again meanwhile waits for the same answer.
      v.loading ??= load(tab.view, top).then((r) => Object.assign(v, r));
      await v.loading;
      // The answer is kept with its tab; shown if that tab, in that view, still is.
      if (current !== tab || viewOf(tab) !== v) return;
    }
    loading.hidden = true;
    renderCode(tab);
    if (line !== null) toLine(line - 1);
    else if (key !== null && toMark(key)) return;
    else if (raw !== top) toDeclaration(raw);
  }

  /**
   * `text` with each `\r` (as a name in a dex may hold) shown as a sign of one character:
   * set as HTML, a `\r` is made a line break, so the lines shown would be more than those
   * counted (numbers, heads, finds), which `\n` alone ends.
   */
  const unbroken = (text) => text.replaceAll("\r", "\u240d");

  /** The text of view `kind` of the file of top-level class `top`, and its notes. */
  function load(kind, top) {
    if (kind === "smali") {
      return api.classSmali(top).then(
        (t) => ({
          text: t ? unbroken(t.text) : `# No smali of ${top} in this input (a class file has none).`,
          heads: t ? t.heads : [],
          notes: [],
        }),
        (e) => ({ text: `# Could not disassemble ${top}:\n# ${e}`, notes: [] }),
      );
    }
    // (One asked for already to find a declaration: its answer.)
    // (One asked for already that failed: asked again.)
    const kept = asked.get(top);
    asked.delete(top);
    const code = kept ? kept.catch(() => api.classCode(top)) : api.classCode(top);
    return code.then(
      (r) => ({
        text: r ? unbroken(r.text) : `// No class ${top} in this input.`,
        notes: r ? notes(r) : [],
        // Those naming what the input has (a class of the platform has no file to show).
        marks: r ? r.marks.filter((m) => display.has(m.class)) : [],
      }),
      (e) => ({ text: `// Could not decompile ${top}:\n// ${e}`, notes: [] }),
    );
  }

  /** Scrolls to line `at` (from 0) of the file shown and flashes it. */
  function toLine(at) {
    const src = code.querySelector(".source");
    if (!src) return;
    const lineHeight = parseFloat(getComputedStyle(src).lineHeight);
    code.scrollTop = Math.max(0, at * lineHeight - code.clientHeight / 3);
    flash(at, lineHeight);
  }

  /** Scrolls to the line where what `key` names is declared in the Java shown, if there. */
  function toMark(key) {
    const v = viewOf(current);
    const m = v.marks?.find((m) => m.declared && m.key === key);
    if (!m || !code.querySelector(".source")) return false;
    let at = 0;
    for (let i = v.text.indexOf("\n"); i >= 0 && i < m.start; i = v.text.indexOf("\n", i + 1)) at++;
    toLine(at);
    return true;
  }

  /**
   * Scrolls to where nested class `raw` is declared in the file shown: in its Java as the
   * scan of its text found the classes' bodies (so two nested classes of one simple name
   * are told apart), in its smali at the line that heads the class (as the engine told
   * it: a member's name may hold a line break, so no line is taken for a head by its text).
   */
  function toDeclaration(raw) {
    const v = viewOf(current);
    if (current.view === "smali") {
      const head = v.heads?.find((h) => h.raw === raw);
      if (head && code.querySelector(".source")) toLine(head.line);
      return;
    }
    // Where the engine marked it declared; else where the scan found it.
    if (toMark(`c:${raw}`)) return;
    const name = display.get(raw) ?? raw;
    const topName = display.get(current.raw) ?? current.raw;
    const path = name.slice(topName.lastIndexOf(".") + 1);
    v.decls ??= scan(v.text).decls;
    const offset = v.decls.get(path);
    const src = code.querySelector(".source");
    if (offset === undefined || !src) return;
    let at = 0;
    for (let i = v.text.indexOf("\n"); i >= 0 && i < offset; i = v.text.indexOf("\n", i + 1)) at++;
    toLine(at);
  }

  /**
   * The class a word in the file of class `top` (its text `text`) names, as Java finds it
   * (see `scan` for `where`); its raw name, or undefined when it names none of the input.
   *
   * After dots it names the class of the whole qualified name (`a.b.C`; or, its first
   * word a class's simple name, a member of that class, as `Outer.Inner`); after a value
   * (`this.f`, `m().f`, a variable) none. A simple name is looked up as Java does: a
   * member class of each class whose body it is in, the innermost first (its own or one
   * it inherits from its supertypes of the input), or the top-level class; then the
   * class imported by that name (and no other, even when that one is not of the input);
   * then one of the file's package; then one of a package imported whole or of
   * `java.lang`. A lower-case word (an obfuscated class's name may be one, as may a
   * field's or a method's) is taken for a class only where a type goes.
   */
  function resolver(text, top) {
    const topName = display.get(top) ?? top;
    const prefix = topName.slice(0, topName.lastIndexOf(".") + 1);
    const pkg = text.match(PACKAGE)?.[1] ?? "";
    const single = new Map();
    const whole = [];
    for (const m of text.matchAll(IMPORT)) {
      if (m[2]) whole.push(m[1]);
      else single.set(m[1].slice(m[1].lastIndexOf(".") + 1), m[1]);
    }
    // A member class `w` of the class named `owner` (output name): declared in it, or
    // inherited from its supertypes of the input (not a private one: those are not).
    const member = (owner, w) => {
      const own = classes.get(`${owner}.${w}`)?.raw;
      if (own !== undefined || !classes.get(owner)?.supers?.length) return own;
      const seen = new Set();
      const todo = [owner];
      while (todo.length && seen.size < 256) {
        const o = todo.shift();
        if (seen.has(o)) continue;
        seen.add(o);
        const found = classes.get(`${o}.${w}`);
        if (found !== undefined && !found.private) return found.raw;
        for (const s of classes.get(o)?.supers ?? []) {
          const d = display.get(s);
          if (d !== undefined) todo.push(d);
        }
      }
      return undefined;
    };
    const simple = (w, scope) => {
      let raw;
      for (let k = scope.length - 1; k >= 0 && raw === undefined; k--) {
        raw = member(prefix + scope[k], w);
      }
      if (raw === undefined && (scope[0] ?? topName.slice(prefix.length)) === w) {
        raw = classes.get(prefix + w)?.raw;
      }
      if (raw === undefined) {
        const tries = single.has(w)
          ? [single.get(w)]
          : [pkg ? `${pkg}.${w}` : w, ...whole.map((p) => `${p}.${w}`), `java.lang.${w}`];
        for (const t of tries) {
          raw = classes.get(t)?.raw;
          if (raw !== undefined) break;
        }
      }
      return raw;
    };
    // Answers by scope (the scan shares one array among the words of a body), then by
    // qualified word.
    const cache = new WeakMap();
    return (w, where) => {
      if (where.qualifier === null || (!/^[A-Z]/.test(w) && !where.typePos)) return undefined;
      let known = cache.get(where.scope);
      if (!known) cache.set(where.scope, (known = new Map()));
      const key = where.qualifier + w;
      if (!known.has(key)) known.set(key, find(w, where));
      return known.get(key);
    };

    function find(w, where) {
      if (where.qualifier) {
        const qualified = where.qualifier + w;
        const named = classes.get(qualified)?.raw;
        if (named !== undefined) return named;
        const [first, ...rest] = qualified.split(".");
        let at = simple(first, where.scope);
        for (const part of rest) {
          if (at === undefined) return undefined;
          at = member(display.get(at) ?? at, part);
        }
        return at;
      }
      return simple(w, where.scope);
    }
  }

  function notes(r) {
    const n = [];
    if (r.lookups_out) n.push("The lookup work ran out while this class was written: some names are as in the dex (noted).");
    for (const f of r.failures) n.push(`Left out: ${f.class} (${f.error})`);
    if (r.unmarked) n.push("Marking the names of this file failed: only classes are linked, as found.");
    return n;
  }

  function renderTabs() {
    tabsEl.textContent = "";
    for (const t of tabs) {
      const el = document.createElement("div");
      el.className = "tab" + (t === current ? " active" : "");
      el.title = t.raw;
      el.innerHTML = `<span></span><button class="close" title="Close">×</button>`;
      el.firstChild.textContent = t.title;
      el.addEventListener("click", () => show(t.raw));
      el.addEventListener("auxclick", (e) => e.button === 1 && close(t));
      el.querySelector(".close").addEventListener("click", (e) => {
        e.stopPropagation();
        close(t);
      });
      tabsEl.append(el);
    }
  }

  function close(t) {
    const i = tabs.indexOf(t);
    tabs.splice(i, 1);
    if (current === t) {
      current = null;
      const next = tabs[Math.min(i, tabs.length - 1)];
      if (next) show(next.raw);
      else {
        code.textContent = "";
        notice.textContent = "";
        loading.hidden = true;
        views.hidden = true;
      }
    }
    renderTabs();
  }

  views.addEventListener("click", (e) => {
    const kind = e.target.closest("button")?.dataset.view;
    if (kind && current && kind !== current.view) show(current.raw, null, kind);
  });

  function renderCode(tab) {
    const v = viewOf(tab);
    const lines = v.text.split("\n").length;
    const nums = Array.from({ length: lines }, (_, i) => i + 1).join("\n");
    let body;
    if (v.text.length > HIGHLIGHT_MAX) {
      body = v.text.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
    } else if (tab.view === "smali") {
      body = highlightSmali(v.text, (raw) => display.has(raw));
    } else {
      v.resolve ??= resolver(v.text, tab.raw);
      const h = highlight(v.text, v.resolve, v.marks);
      body = h.html;
      v.decls = h.decls;
    }
    code.innerHTML = `<pre class="gutter">${nums}</pre><pre class="source">${body}</pre>`;
    views.hidden = false;
    for (const b of views.querySelectorAll("button")) b.classList.toggle("active", b.dataset.view === tab.view);
    notice.innerHTML = "";
    for (const n of v.notes) {
      const d = document.createElement("div");
      d.className = "notice";
      d.textContent = n;
      notice.append(d);
    }
    code.scrollTop = v.scroll;
    emit("status", `${tab.raw}${tab.view === "smali" ? " (smali)" : ""} — ${lines} lines`);
    if (!findbar.hidden) doFind();
  }

  code.addEventListener("click", (e) => {
    const n = e.target.closest(".name");
    if (n?.dataset.raw !== undefined) emit("open-class", n.dataset.raw);
    else if (n?.dataset.key !== undefined && !n.classList.contains("decl")) {
      emit("open-member", { class: n.dataset.class, key: n.dataset.key });
    }
  });

  // Find: each match's line flashed in turn.
  let hits = [];
  let at = -1;
  function doFind(step = 0) {
    const src = code.querySelector(".source");
    const text = current && viewOf(current).text;
    if (!text || !src) return;
    const q = find.value;
    hits = [];
    if (q) {
      const lower = text.toLowerCase();
      const ql = q.toLowerCase();
      for (let i = lower.indexOf(ql); i >= 0; i = lower.indexOf(ql, i + ql.length)) hits.push(i);
    }
    if (!hits.length) {
      findCount.textContent = q ? "no match" : "";
      return;
    }
    at = step === 0 ? Math.max(0, at) % hits.length : (at + step + hits.length) % hits.length;
    findCount.textContent = `${at + 1} / ${hits.length}`;
    const line = text.slice(0, hits[at]).split("\n").length - 1;
    const lineHeight = parseFloat(getComputedStyle(src).lineHeight);
    code.scrollTop = Math.max(0, line * lineHeight - code.clientHeight / 3);
    flash(line, lineHeight);
  }
  function flash(line, lineHeight) {
    code.querySelector(".flash-bar")?.remove();
    const bar = document.createElement("div");
    bar.className = "flash-bar";
    Object.assign(bar.style, {
      position: "absolute", left: "0", right: "0", top: `${8 + line * lineHeight}px`,
      height: `${lineHeight}px`, background: "var(--hit)", opacity: ".6", pointerEvents: "none",
    });
    code.style.position = "absolute";
    code.querySelector(".source").style.position = "relative";
    code.querySelector(".source").append(bar);
  }
  find.addEventListener("input", () => {
    at = 0;
    doFind();
  });
  find.addEventListener("keydown", (e) => {
    if (e.key === "Enter") doFind(e.shiftKey ? -1 : 1);
    if (e.key === "Escape") findbar.hidden = true;
  });
  host.querySelector("#find-close").addEventListener("click", () => (findbar.hidden = true));
  emit("command", ["find", () => {
    findbar.hidden = false;
    find.select();
    find.focus();
  }]);
  emit("command", ["close-tab", () => current && close(current)]);
  emit("command", ["toggle-smali", () => current && show(current.raw, null, current.view === "smali" ? "java" : "smali")]);
}
