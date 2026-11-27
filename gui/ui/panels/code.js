// Tabs of files, each a top-level class's as written, highlighted, with line numbers and
// a find bar. A click on a class name opens that class (in its file's tab).

import { api } from "../core/api.js";
import { on, emit } from "../core/registry.js";
import { highlight, scan } from "../core/highlight.js";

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
    </div>`;
  const tabsEl = host.querySelector("#tabs");
  const code = host.querySelector("#code");
  const notice = host.querySelector("#notice");
  const loading = host.querySelector("#loading");
  const findbar = host.querySelector("#findbar");
  const find = host.querySelector("#find");
  const findCount = host.querySelector("#find-count");
  api.about().then(([name]) => (host.querySelector("#welcome-name").textContent = name));

  /** Open tabs, one a file: { raw (its top-level class), title, text, notes, scroll, loading }. */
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
    tabs = [];
    current = null;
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
    const top = input.classes.filter((c) => !c.top_class).length;
    code.innerHTML = `<div class="welcome"><p>${top} classes (${input.classes.length} with nested ones). Pick one on the left (or Ctrl+P to filter).</p></div>`;
  });

  on("open-class", (raw) => show(raw));
  // A place in a class's file: { raw (its top-level class), line (from 1), start, end }.
  on("open-at", ({ raw, line }) => show(raw, line));

  /**
   * Shows class `raw`: its file's tab (opened if need be), at line `line` (from 1) when
   * given, else at its declaration if nested.
   */
  async function show(raw, line = null) {
    const name = display.get(raw);
    const top = (name !== undefined && classes.get(name)?.top) || raw;
    if (current) current.scroll = code.scrollTop;
    let tab = tabs.find((t) => t.raw === top);
    if (!tab) {
      const shown = display.get(top) ?? top;
      tab = { raw: top, title: shown.slice(shown.lastIndexOf(".") + 1), text: null, scroll: 0, loading: null };
      tabs.push(tab);
    }
    current = tab;
    renderTabs();
    emit("class-shown", top);
    if (tab.text === null) {
      loading.hidden = false;
      code.textContent = "";
      notice.textContent = "";
      // One request a tab: showing it again meanwhile waits for the same answer.
      tab.loading ??= api.classText(top).then(
        (r) => {
          tab.text = r ? r.text : `// No class ${top} in this input.`;
          tab.notes = r ? notes(r) : [];
        },
        (e) => {
          tab.text = `// Could not decompile ${top}:\n// ${e}`;
          tab.notes = [];
        },
      );
      await tab.loading;
      // The answer is kept with its tab; shown if that tab still is.
      if (current !== tab) return;
    }
    loading.hidden = true;
    renderCode(tab);
    if (line !== null) toLine(line - 1);
    else if (raw !== top) toDeclaration(raw);
  }

  /** Scrolls to line `at` (from 0) of the file shown and flashes it. */
  function toLine(at) {
    const src = code.querySelector(".source");
    if (!src) return;
    const lineHeight = parseFloat(getComputedStyle(src).lineHeight);
    code.scrollTop = Math.max(0, at * lineHeight - code.clientHeight / 3);
    flash(at, lineHeight);
  }

  /**
   * Scrolls to where nested class `raw` is declared in the file shown (as the scan of its
   * text found the classes' bodies, so two nested classes of one simple name are told
   * apart).
   */
  function toDeclaration(raw) {
    const name = display.get(raw) ?? raw;
    const topName = display.get(current.raw) ?? current.raw;
    const path = name.slice(topName.lastIndexOf(".") + 1);
    current.decls ??= scan(current.text).decls;
    const offset = current.decls.get(path);
    const src = code.querySelector(".source");
    if (offset === undefined || !src) return;
    let at = 0;
    for (let i = current.text.indexOf("\n"); i >= 0 && i < offset; i = current.text.indexOf("\n", i + 1)) at++;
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
    const pkg = text.match(/^package ([\w.$]+);/m)?.[1] ?? "";
    const single = new Map();
    const whole = [];
    for (const m of text.matchAll(/^import (?!static )([\w.$]+?)(\.\*)?;/gm)) {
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
      }
    }
    renderTabs();
  }

  function renderCode(tab) {
    const lines = tab.text.split("\n").length;
    const nums = Array.from({ length: lines }, (_, i) => i + 1).join("\n");
    tab.resolve ??= resolver(tab.text, tab.raw);
    let body;
    if (tab.text.length > HIGHLIGHT_MAX) {
      body = tab.text.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c]);
    } else {
      const h = highlight(tab.text, tab.resolve);
      body = h.html;
      tab.decls = h.decls;
    }
    code.innerHTML = `<pre class="gutter">${nums}</pre><pre class="source">${body}</pre>`;
    notice.innerHTML = "";
    for (const n of tab.notes ?? []) {
      const d = document.createElement("div");
      d.className = "notice";
      d.textContent = n;
      notice.append(d);
    }
    code.scrollTop = tab.scroll;
    emit("status", `${tab.raw} — ${lines} lines`);
    if (!findbar.hidden) doFind();
  }

  code.addEventListener("click", (e) => {
    const n = e.target.closest(".name");
    if (n?.dataset.raw !== undefined) emit("open-class", n.dataset.raw);
  });

  // Find: each match's line flashed in turn.
  let hits = [];
  let at = -1;
  function doFind(step = 0) {
    const src = code.querySelector(".source");
    if (!current?.text || !src) return;
    const q = find.value;
    hits = [];
    if (q) {
      const lower = current.text.toLowerCase();
      const ql = q.toLowerCase();
      for (let i = lower.indexOf(ql); i >= 0; i = lower.indexOf(ql, i + ql.length)) hits.push(i);
    }
    if (!hits.length) {
      findCount.textContent = q ? "no match" : "";
      return;
    }
    at = step === 0 ? Math.max(0, at) % hits.length : (at + step + hits.length) % hits.length;
    findCount.textContent = `${at + 1} / ${hits.length}`;
    const line = current.text.slice(0, hits[at]).split("\n").length - 1;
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
}
