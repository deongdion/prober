// Tabs of classes, each its file as written, highlighted, with line numbers and a find
// bar. Ctrl+click (or click) on a class name opens that class.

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

  /** Open tabs: { raw, title, text, scroll }. */
  let tabs = [];
  let current = null;
  /** Names a class may be written by in code (full and short), to its raw name. */
  let names = new Map();
  let request = 0;

  on("input-opened", (input) => {
    tabs = [];
    current = null;
    names = new Map();
    const short = new Map();
    for (const c of input.classes) {
      names.set(c.display, c.raw);
      const s = c.display.slice(c.display.lastIndexOf(".") + 1);
      // A short name two classes share names neither.
      short.set(s, short.has(s) && short.get(s) !== c.raw ? null : c.raw);
    }
    for (const [s, raw] of short) if (raw && !names.has(s)) names.set(s, raw);
    renderTabs();
    code.innerHTML = `<div class="welcome"><p>${input.classes.length} classes. Pick one on the left (or Ctrl+P to filter).</p></div>`;
  });

  on("open-class", (raw) => show(raw));

  async function show(raw) {
    if (current) current.scroll = code.scrollTop;
    let tab = tabs.find((t) => t.raw === raw);
    if (!tab) {
      tab = { raw, title: raw.slice(raw.lastIndexOf(".") + 1), text: null, scroll: 0 };
      tabs.push(tab);
    }
    current = tab;
    renderTabs();
    emit("class-shown", raw);
    if (tab.text === null) {
      const mine = ++request;
      loading.hidden = false;
      try {
        const r = await api.classText(raw);
        if (mine !== request && current !== tab) return;
        tab.text = r ? r.text : `// No class ${raw} in this input.`;
        tab.notes = r ? notes(r) : [];
      } catch (e) {
        tab.text = `// Could not decompile ${raw}:\n// ${e}`;
        tab.notes = [];
      } finally {
        if (mine === request) loading.hidden = true;
      }
    }
    if (current === tab) renderCode(tab);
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
      else code.innerHTML = "";
    }
    renderTabs();
  }

  function renderCode(tab) {
    const lines = tab.text.split("\n").length;
    const nums = Array.from({ length: lines }, (_, i) => i + 1).join("\n");
    const body =
      tab.text.length > HIGHLIGHT_MAX
        ? tab.text.replace(/[&<>]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;" })[c])
        : highlight(tab.text, (w) => names.has(w) && names.get(w) !== tab.raw);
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
    if (n && names.has(n.dataset.name)) emit("open-class", names.get(n.dataset.name));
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
