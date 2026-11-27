// Tabs of files, each a top-level class's as written, highlighted, with line numbers and
// a find bar. A click on a class name opens that class (in its file's tab).

import { api } from "../core/api.js";
import { on, emit } from "../core/registry.js";
import { highlight } from "../core/highlight.js";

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
  /** The input's classes: output name -> { raw, top (raw name of its file's class) }. */
  let classes = new Map();
  /** Raw name -> output name. */
  let display = new Map();

  on("input-opened", (input) => {
    tabs = [];
    current = null;
    classes = new Map();
    display = new Map();
    for (const c of input.classes) {
      classes.set(c.display, { raw: c.raw, top: c.top_class ?? c.raw });
      display.set(c.raw, c.display);
    }
    renderTabs();
    notice.textContent = "";
    loading.hidden = true;
    const top = input.classes.filter((c) => !c.top_class).length;
    code.innerHTML = `<div class="welcome"><p>${top} classes (${input.classes.length} with nested ones). Pick one on the left (or Ctrl+P to filter).</p></div>`;
  });

  on("open-class", (raw) => show(raw));

  /** Shows class `raw`: its file's tab (opened if need be), at its declaration if nested. */
  async function show(raw) {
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
    if (raw !== top) toDeclaration(raw);
  }

  /**
   * Scrolls to where nested class `raw` is declared in the file shown: the head of each
   * class it is nested in found in turn, so two nested classes of one simple name are
   * told apart.
   */
  function toDeclaration(raw) {
    const name = display.get(raw) ?? raw;
    const topName = display.get(current.raw) ?? current.raw;
    if (!name.startsWith(topName + ".")) return;
    const lines = current.text.split("\n");
    let at = lines.findIndex((l) => head(topName.slice(topName.lastIndexOf(".") + 1)).test(l));
    for (const part of name.slice(topName.length + 1).split(".")) {
      if (at < 0) break;
      const h = head(part);
      const next = lines.findIndex((l, i) => i > at && h.test(l));
      at = next;
    }
    const src = code.querySelector(".source");
    if (at < 0 || !src) return;
    const lineHeight = parseFloat(getComputedStyle(src).lineHeight);
    code.scrollTop = Math.max(0, at * lineHeight - code.clientHeight / 3);
    flash(at, lineHeight);
  }

  /** A line declaring a class of simple name `short`. */
  function head(short) {
    const s = short.replace(/[$]/g, "\\$");
    return new RegExp(`^\\s*(?:[\\w@.<>,\\[\\] ]+ )?(?:class|interface|enum|@interface|record) ${s}(?![\\w$])`);
  }

  /**
   * The class a word in the file of class `top` (its text `text`) names, as Java finds it
   * (see `highlight` for `where`); its raw name, or undefined when it names none of the
   * input.
   *
   * A word after dots names the class of the whole qualified name (`a.b.C`, or `C` of a
   * class named by its first word, as `Outer.Inner`); one after a value (`this.f`) names
   * none. A simple name is looked up as Java does: a class of the file (of two the same,
   * the least nested), then the one imported by that name (and no other, even when that
   * one is not of the input), then one of the file's package, of a package imported
   * whole, or of `java.lang`. A lower-case word (an obfuscated class's name may be one,
   * as may a field's or a method's) is taken for a class only where a type goes: before
   * a name it declares, `.`, `[]`, `<` or `...`, after `new`, or alone in brackets (a cast).
   */
  function resolver(text, top) {
    const topName = display.get(top) ?? top;
    const pkg = text.match(/^package ([\w.$]+);/m)?.[1] ?? "";
    const single = new Map();
    const whole = [];
    for (const m of text.matchAll(/^import (?!static )([\w.$]+?)(\.\*)?;/gm)) {
      if (m[2]) whole.push(m[1]);
      else single.set(m[1].slice(m[1].lastIndexOf(".") + 1), m[1]);
    }
    // The file's own classes by simple name (of two the same, the least nested).
    const own = new Map([[topName.slice(topName.lastIndexOf(".") + 1), [top, 0]]]);
    for (const [n, c] of classes) {
      if (c.top !== top || c.raw === top) continue;
      const s = n.slice(n.lastIndexOf(".") + 1);
      const depth = n.split(".").length;
      if (!own.has(s) || own.get(s)[1] > depth) own.set(s, [c.raw, depth]);
    }
    const cache = new Map();
    const simple = (w) => {
      if (cache.has(w)) return cache.get(w);
      let raw = own.get(w)?.[0];
      if (raw === undefined) {
        const tries = single.has(w)
          ? [single.get(w)]
          : [pkg ? `${pkg}.${w}` : w, ...whole.map((p) => `${p}.${w}`), `java.lang.${w}`];
        for (const t of tries) {
          raw = classes.get(t)?.raw;
          if (raw !== undefined) break;
        }
      }
      cache.set(w, raw);
      return raw;
    };
    return (w, where) => {
      if (where.qualifier) {
        const qualified = where.qualifier + w;
        const whole = classes.get(qualified)?.raw;
        if (whole !== undefined) return whole;
        const [first, ...rest] = qualified.split(".");
        const outer = simple(first);
        if (outer === undefined) return undefined;
        return classes.get([display.get(outer) ?? outer, ...rest].join("."))?.raw;
      }
      const raw = simple(w);
      if (raw === undefined || /^[A-Z]/.test(w) || where.isNew) return raw;
      const after = where.after;
      // `a x`, `a.m()`, `a[]`, `a<T>`, `a...`; or `(a) x`, a cast.
      const typeGoes =
        /^(?:\s+(?!(?:instanceof|return|throw|else|case)\b)[A-Za-z_$]|\.|\[\]|<)/.test(after) ||
        (where.prev === "(" && /^\)\s*(?!(?:instanceof|return|throw|else)\b)[\w$("'!~-]/.test(after));
      return typeGoes ? raw : undefined;
    };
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
    const body =
      tab.text.length > HIGHLIGHT_MAX
        ? tab.text.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c])
        : highlight(tab.text, tab.resolve);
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
