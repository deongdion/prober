// Where the window's parts meet: panels placed in slots, commands by name (with keys),
// and events between them. A new part (a search panel, an agent panel, later a debugger)
// registers here and listens for events; none of the others change.

const panels = [];
const commands = new Map();
const listeners = new Map();

/**
 * Places a panel in a slot: `mount(element, ctx)` is called with an element of its own
 * there. A slot with more than one panel shows tabs to pick one (`title` names it);
 * event "show-panel" (with its id) brings one forward.
 */
export function registerPanel({ id, slot, title, mount }) {
  panels.push({ id, slot, title: title ?? id, mount });
}

/** A command by name, run by `run(name)`; `key` (as "Ctrl+O") runs it too. */
export function registerCommand(name, fn, key) {
  commands.set(name, { fn, key });
}

export function run(name, ...args) {
  const c = commands.get(name);
  return c ? c.fn(...args) : undefined;
}

/** Calls `fn(payload)` whenever event `name` is emitted; returns a function to stop. */
export function on(name, fn) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(fn);
  return () => listeners.get(name).delete(fn);
}

export function emit(name, payload) {
  for (const fn of listeners.get(name) ?? []) {
    try {
      fn(payload);
    } catch (e) {
      console.error(`listener of ${name}`, e);
    }
  }
}

/** Mounts every panel into its slot (`[data-slot=...]`). */
export function mountAll(ctx) {
  const slots = new Map();
  for (const p of panels) {
    if (!slots.has(p.slot)) slots.set(p.slot, []);
    slots.get(p.slot).push(p);
  }
  for (const [slot, list] of slots) {
    const host = document.querySelector(`[data-slot="${slot}"]`);
    if (!host) continue;
    if (list.length === 1) {
      list[0].mount(host, ctx);
      continue;
    }
    const tabs = document.createElement("div");
    tabs.className = "slot-tabs";
    host.append(tabs);
    const panes = new Map();
    const show = (id) => {
      for (const [pid, { tab, pane }] of panes) {
        tab.classList.toggle("active", pid === id);
        pane.hidden = pid !== id;
      }
    };
    for (const p of list) {
      const tab = document.createElement("button");
      tab.className = "slot-tab";
      tab.textContent = p.title;
      tab.addEventListener("click", () => show(p.id));
      tabs.append(tab);
      const pane = document.createElement("div");
      pane.className = "slot-pane";
      host.append(pane);
      panes.set(p.id, { tab, pane });
      p.mount(pane, ctx);
    }
    show(list[0].id);
    on("show-panel", (id) => panes.has(id) && show(id));
  }
}

function keyOf(e) {
  const parts = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.shiftKey) parts.push("Shift");
  if (e.altKey) parts.push("Alt");
  parts.push(e.key.length === 1 ? e.key.toUpperCase() : e.key);
  return parts.join("+");
}

window.addEventListener("keydown", (e) => {
  const k = keyOf(e);
  for (const { fn, key } of commands.values()) {
    if (key === k) {
      e.preventDefault();
      fn();
      return;
    }
  }
});
