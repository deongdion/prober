// The input's classes by package, and a filter over their names. Lists only what is
// expanded, so inputs of tens of thousands of classes stay quick.

import { on, emit } from "../core/registry.js";

const SHOWN = 500;

export function mountTree(host) {
  host.innerHTML = `
    <div class="tree-head"><input type="search" id="filter" placeholder="Filter classes (Ctrl+P)"></div>
    <div class="tree" id="tree"><div class="empty">Open an input to see its classes.</div></div>`;
  const filter = host.querySelector("#filter");
  const tree = host.querySelector("#tree");
  let root = null;
  let all = [];
  let active = null;
  const open = new Set();

  on("input-opened", (input) => {
    // Top-level classes only (a nested one is in its outer class's file).
    all = input.classes.filter((c) => !c.top_class);
    root = build(all);
    open.clear();
    filter.value = "";
    render();
  });
  on("class-shown", (raw) => {
    active = raw;
    for (const el of tree.querySelectorAll(".node.active")) el.classList.remove("active");
    tree.querySelector(`[data-raw="${CSS.escape(raw)}"]`)?.classList.add("active");
  });
  filter.addEventListener("input", render);
  emit("command", ["focus-filter", () => {
    emit("show-panel", "tree");
    filter.focus();
  }]);

  function render() {
    if (!root) return;
    const q = filter.value.trim().toLowerCase();
    tree.textContent = "";
    if (q) {
      const hits = all.filter((c) => c.display.toLowerCase().includes(q));
      for (const c of hits.slice(0, SHOWN)) tree.append(classNode(c, 0, true));
      if (hits.length > SHOWN) tree.append(more(hits.length - SHOWN));
      if (!hits.length) tree.innerHTML = `<div class="empty">No class matches.</div>`;
      return;
    }
    walk(root, 0);
  }

  function walk(pkg, depth) {
    for (const [name, sub] of [...pkg.pkgs].sort(([a], [b]) => a.localeCompare(b))) {
      // A package with one subpackage and no classes: shown joined (`a.b.c`).
      let label = name;
      let p = sub;
      while (p.classes.length === 0 && p.pkgs.size === 1) {
        const [[n, s]] = p.pkgs;
        label += "." + n;
        p = s;
      }
      const el = node(depth, open.has(p) ? "▾" : "▸", "📦", `<span class="pkg">${esc(label)}</span>`);
      el.addEventListener("click", () => {
        open.has(p) ? open.delete(p) : open.add(p);
        render();
      });
      tree.append(el);
      if (open.has(p)) walk(p, depth + 1);
    }
    const classes = [...pkg.classes].sort((a, b) => a.short.localeCompare(b.short));
    for (const c of classes.slice(0, SHOWN)) tree.append(classNode(c, depth, false));
    if (classes.length > SHOWN) tree.append(more(classes.length - SHOWN));
  }

  function classNode(c, depth, full) {
    const el = node(depth, "", "C", `<span class="cls">${esc(full ? c.display : shortOf(c))}</span>`);
    el.dataset.raw = c.raw;
    el.title = c.display;
    if (c.raw === active) el.classList.add("active");
    el.addEventListener("click", () => emit("open-class", c.raw));
    return el;
  }
}

function node(depth, twisty, icon, html) {
  const el = document.createElement("div");
  el.className = "node";
  el.style.paddingLeft = `${8 + depth * 14}px`;
  el.innerHTML = `<span class="twisty">${twisty}</span><span class="icon">${icon}</span> ${html}`;
  return el;
}

function more(n) {
  const el = document.createElement("div");
  el.className = "more";
  el.textContent = `… ${n} more (filter to find them)`;
  return el;
}

const shortOf = (c) => c.display.slice(c.display.lastIndexOf(".") + 1);
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);

function build(classes) {
  const mk = () => ({ pkgs: new Map(), classes: [] });
  const root = mk();
  for (const c of classes) {
    const parts = c.display.split(".");
    c.short = parts.pop();
    let p = root;
    for (const seg of parts) {
      if (!p.pkgs.has(seg)) p.pkgs.set(seg, mk());
      p = p.pkgs.get(seg);
    }
    p.classes.push(c);
  }
  return root;
}
