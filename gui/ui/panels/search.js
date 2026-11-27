// Searching the input's code: a text or regular expression, the hits listed by file as
// they come (the engine writes each class to search it), a click opening the place.

import { api } from "../core/api.js";
import { on, emit } from "../core/registry.js";

// Most hits one search gives.
const LIMIT = 1000;
// Most characters shown before a match on its line.
const BEFORE = 16;

export function mountSearch(host) {
  host.innerHTML = `
    <div class="search-head">
      <input type="search" id="search-text" placeholder="Search code (Ctrl+Shift+F)">
      <div class="row">
        <label><input type="checkbox" id="search-regex"> Regex</label>
        <label><input type="checkbox" id="search-case"> Match case</label>
        <span class="spacer"></span>
        <button id="search-go">Search</button>
      </div>
    </div>
    <div class="search-state" id="search-state">Open an input to search its code.</div>
    <div class="results" id="results"></div>`;
  const text = host.querySelector("#search-text");
  const regex = host.querySelector("#search-regex");
  const matchCase = host.querySelector("#search-case");
  const go = host.querySelector("#search-go");
  const state = host.querySelector("#search-state");
  const results = host.querySelector("#results");

  /** Output names by raw name, of the input open. */
  let display = new Map();
  let open = false;
  // The search shown: a number, so messages of one before are dropped.
  let current = 0;
  let running = false;

  on("input-opened", (input) => {
    display = new Map(input.classes.map((c) => [c.raw, c.display]));
    open = !input.closed;
    current++;
    setRunning(false);
    results.textContent = "";
    state.textContent = "";
  });

  function setRunning(r) {
    running = r;
    go.textContent = r ? "Stop" : "Search";
  }

  /** Starts a search of the text asked for (the one running is cancelled). */
  async function start() {
    if (!open) return;
    const q = text.value;
    if (!q) return;
    const mine = ++current;
    results.textContent = "";
    state.textContent = "Searching…";
    setRunning(true);
    let file = null;
    let shown = 0;
    const onMessage = (m) => {
      if (mine !== current) return;
      if (m.kind === "hits") {
        for (const h of m.hits) {
          if (h.class !== file) {
            file = h.class;
            const f = document.createElement("div");
            f.className = "file";
            f.textContent = display.get(h.class) ?? h.class;
            results.append(f);
          }
          results.append(hitRow(h));
          shown++;
        }
        state.textContent = `Searching… ${m.done} of ${m.total} classes, ${shown} hits`;
      } else {
        setRunning(false);
        // (Hits shown: those found after a Stop are not.)
        state.textContent = m.error
          ? `Search failed: ${m.error}`
          : `${shown} hits in ${m.classes} classes` +
            (m.failed ? `, ${m.failed} could not be written` : "") +
            (m.stopped ? (m.hits >= LIMIT ? ` (stopped at ${LIMIT})` : " (stopped)") : "") +
            ` · ${(m.ms / 1000).toFixed(1)} s`;
      }
    };
    try {
      await api.search(q, { regex: regex.checked, ignoreCase: !matchCase.checked, limit: LIMIT }, onMessage);
    } catch (e) {
      if (mine === current) {
        setRunning(false);
        state.textContent = `Search failed: ${e}`;
      }
    }
  }

  function hitRow(h) {
    const row = document.createElement("div");
    row.className = "hit";
    // The line's text (or a part of a long line), the match's place in it.
    const chars = [...h.text];
    const start = h.start - h.text_start;
    const end = h.end - h.text_start;
    const n = document.createElement("span");
    n.className = "n";
    n.textContent = String(h.line);
    const mark = document.createElement("mark");
    mark.textContent = chars.slice(start, end).join("");
    // What comes before the match, cut to its last few words so the match shows.
    let before = (h.text_start > 0 ? "…" : "") + chars.slice(0, start).join("").trimStart();
    const room = [...before];
    if (room.length > BEFORE) before = "…" + room.slice(room.length - BEFORE).join("");
    row.title = h.text.trim();
    row.append(n, before, mark, chars.slice(end).join(""));
    row.addEventListener("click", () => emit("open-at", { raw: h.class, line: h.line, start: h.start, end: h.end }));
    return row;
  }

  go.addEventListener("click", () => (running ? api.cancelSearch() : start()));
  text.addEventListener("keydown", (e) => {
    if (e.key === "Enter") start();
    if (e.key === "Escape" && running) api.cancelSearch();
  });
  emit("command", ["search-code", () => {
    emit("show-panel", "search");
    text.select();
    text.focus();
  }]);
}
