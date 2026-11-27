// The window: panels registered in their slots, the commands they offer bound to keys,
// and opening an input.

import { api } from "./core/api.js";
import { registerPanel, registerCommand, run, mountAll, on, emit } from "./core/registry.js";
import { mountTree } from "./panels/tree.js";
import { mountCode } from "./panels/code.js";
import { mountSearch } from "./panels/search.js";
import { mountAgent } from "./panels/agent.js";

// Commands a panel offers (registered when it mounts), with their keys.
const KEYS = { "focus-filter": "Ctrl+P", find: "Ctrl+F", "close-tab": "Ctrl+W", "toggle-smali": "Ctrl+Shift+S", "search-code": "Ctrl+Shift+F" };
on("command", ([name, fn]) => registerCommand(name, fn, KEYS[name]));

registerPanel({ id: "tree", slot: "side", title: "Classes", mount: mountTree });
registerPanel({ id: "search", slot: "side", title: "Search", mount: mountSearch });
registerPanel({ id: "agent", slot: "side", title: "Agent", mount: mountAgent });
registerPanel({ id: "code", slot: "center", mount: mountCode });

const status = document.querySelector("#status");
const info = document.querySelector("#info");
const inputName = document.querySelector("#input-name");
const openButton = document.querySelector("#open");

on("status", (s) => (info.textContent = s));

// One file dialog, and one input opening, at a time.
let picking = false;
let opening = false;

registerCommand("open-input", async () => {
  if (opening || picking) return;
  picking = true;
  let path = null;
  try {
    path = await api.pickInput();
  } finally {
    picking = false;
  }
  if (path) await openInput(path);
}, "Ctrl+O");

async function openInput(path) {
  if (opening) return;
  opening = true;
  openButton.disabled = true;
  status.textContent = "Loading and planning…";
  try {
    const input = await api.open(path);
    inputName.textContent = path;
    inputName.title = path;
    inputName.classList.remove("muted");
    const top = input.classes.filter((c) => !c.top_class).length;
    status.textContent = `${top} classes · ${(input.ms / 1000).toFixed(1)} s${input.store ? ` · ${input.store}` : ""}`;
    info.textContent = input.warnings.length || input.failures.length
      ? `${input.warnings.length} warnings, ${input.failures.length} classes failed to load`
      : "Ready";
    emit("input-opened", input);
  } catch (e) {
    status.textContent = "";
    info.textContent = `Could not open ${path}: ${e}`;
    // The input open before was closed to open it again: the panels shown empty.
    if (!(await api.isOpen().catch(() => false))) {
      inputName.textContent = "No input open";
      inputName.title = "";
      inputName.classList.add("muted");
      emit("input-opened", { path: "", classes: [], warnings: [], failures: [], ms: 0, store: "", closed: true });
    }
  } finally {
    opening = false;
    openButton.disabled = false;
  }
}

openButton.addEventListener("click", () => run("open-input"));

// Resizing the side panel.
const split = document.querySelector("#split");
const side = document.querySelector("#side");
split.addEventListener("pointerdown", (e) => {
  split.setPointerCapture(e.pointerId);
  split.classList.add("drag");
  const move = (m) => (side.style.width = `${Math.max(180, Math.min(m.clientX, innerWidth - 300))}px`);
  split.addEventListener("pointermove", move);
  split.addEventListener("pointerup", () => {
    split.classList.remove("drag");
    split.removeEventListener("pointermove", move);
  }, { once: true });
});

mountAll({});
api.about().then(([name, version]) => (document.title = `${name} ${version}`));
api.startupInput().then((path) => path && openInput(path));
