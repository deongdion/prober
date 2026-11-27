// Where the window's parts meet: panels placed in slots, commands by name (with keys),
// and events between them. A new part (a search panel, an agent panel, later a debugger)
// registers here and listens for events; none of the others change.

const panels = [];
const commands = new Map();
const listeners = new Map();

/** Places a panel: `mount(element, ctx)` is called with its slot's element. */
export function registerPanel({ id, slot, mount }) {
  panels.push({ id, slot, mount });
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
  for (const p of panels) {
    const host = document.querySelector(`[data-slot="${p.slot}"]`);
    if (host) p.mount(host, ctx);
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
