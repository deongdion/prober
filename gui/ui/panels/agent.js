// The agent panel: questions about the input open, answered by an agent that reads it
// through this app's tools (see gui/src/agent.rs); its text, with the classes it names
// linked, and the tools it called (each with what it answered). One conversation an
// input, gone on with until "New chat" or another input.

import { api } from "../core/api.js";
import { on, emit } from "../core/registry.js";
import { linkify, nextTicket, toolLine } from "../core/agent.js";

export function mountAgent(host) {
  host.classList.add("agent");
  host.innerHTML = `
    <div class="agent-log" id="agent-log"></div>
    <div class="agent-bar">
      <span class="muted" id="agent-state">Open an input to ask about it.</span>
      <span class="spacer"></span>
      <button id="agent-new" title="Forget this conversation">New chat</button>
    </div>
    <textarea id="agent-prompt" rows="3" disabled
      placeholder="Ask about this input (Enter sends, Shift+Enter a new line)"></textarea>
    <div class="agent-bar">
      <span class="spacer"></span>
      <button id="agent-stop" hidden>Stop</button>
      <button id="agent-send" disabled>Send</button>
    </div>`;
  const log = host.querySelector("#agent-log");
  const state = host.querySelector("#agent-state");
  const prompt = host.querySelector("#agent-prompt");
  const send = host.querySelector("#agent-send");
  const stop = host.querySelector("#agent-stop");

  /** The conversation to go on with (none: a new one), and whether an answer is awaited. */
  let session = null;
  let running = false;
  /**
   * Each question asked counts, larger than any before (of this window or one reloaded):
   * events of one asked before are dropped; a stop is of every question up to it.
   */
  let asked = Date.now();
  /** Above those the app saw (from a window before this one, its clock set back since). */
  const floor = api.agentFloor().then(
    (f) => {
      asked = Math.max(asked, f);
    },
    () => {},
  );
  /** Whether the log follows its end (not when scrolled up to read). */
  let following = true;
  /** Output name or raw name -> raw name, of the input's classes. */
  let rawOf = new Map();
  /** The calls of tools shown, by id: their element for what they answer. */
  let tools = new Map();

  on("input-opened", (input) => {
    rawOf = new Map();
    for (const c of input.classes) {
      rawOf.set(c.display, c.raw);
      rawOf.set(c.raw, c.raw);
    }
    if (running) api.agentCancel(asked);
    reset();
    const open = !input.closed;
    prompt.disabled = !open;
    send.disabled = !open;
    state.textContent = open ? "Ask about this input." : "Open an input to ask about it.";
  });

  function reset() {
    asked++;
    session = null;
    setRunning(false);
    tools = new Map();
    log.textContent = "";
    following = true;
  }

  function setRunning(r) {
    running = r;
    stop.hidden = !r;
    send.disabled = r || prompt.disabled;
  }

  /** Appends a message of kind `kind` holding `text` (classes named in it linked). */
  function message(kind, text) {
    const el = document.createElement("div");
    el.className = `agent-msg ${kind}`;
    for (const p of kind === "user" ? [{ text }] : linkify(text, (n) => rawOf.get(n))) {
      if (p.raw === undefined) {
        el.append(p.text);
      } else {
        const a = document.createElement("span");
        a.className = "agent-link";
        a.textContent = p.text;
        a.title = `Open ${p.raw}`;
        a.addEventListener("click", () => emit("open-class", p.raw));
        el.append(a);
      }
    }
    if (kind === "user") following = true;
    log.append(el);
    if (following) log.scrollTop = log.scrollHeight;
    return el;
  }

  // Following the end once scrolled to it, not once scrolled up (looked at only while
  // shown: a hidden log has no height).
  log.addEventListener("scroll", () => {
    if (log.clientHeight > 0) {
      following = log.scrollHeight - log.scrollTop - log.clientHeight < 24;
    }
  });

  function onEvent(e, mine) {
    if (mine !== asked) return;
    switch (e.kind) {
      case "started":
        session = e.session;
        break;
      case "text":
        message("assistant", e.text);
        break;
      case "tool": {
        const el = document.createElement("details");
        el.className = "agent-tool";
        const summary = document.createElement("summary");
        summary.textContent = toolLine(e.name, e.input);
        const out = document.createElement("pre");
        out.textContent = "…";
        el.append(summary, out);
        log.append(el);
        tools.set(e.id, { el, out });
        state.textContent = `Running ${e.name}…`;
        break;
      }
      case "tool_result": {
        const t = tools.get(e.id);
        if (t) {
          t.out.textContent = e.text;
          t.el.classList.toggle("error", e.is_error);
        }
        state.textContent = "Thinking…";
        break;
      }
      case "done":
        session = e.session || session;
        setRunning(false);
        if (e.error) message("error", e.error);
        state.textContent = `Done · ${(e.ms / 1000).toFixed(1)} s`;
        if (e.cost) state.textContent += ` · $${e.cost.toFixed(3)}`;
        break;
      case "stopped":
        setRunning(false);
        state.textContent = "Stopped.";
        break;
      case "failed":
        setRunning(false);
        message("error", e.message);
        state.textContent = "Failed.";
        break;
    }
    if (following) log.scrollTop = log.scrollHeight;
  }

  async function ask() {
    await floor;
    const text = prompt.value.trim();
    if (!text || running || prompt.disabled) return;
    prompt.value = "";
    message("user", text);
    setRunning(true);
    state.textContent = "Thinking…";
    asked = nextTicket(asked, Date.now());
    const mine = asked;
    try {
      await api.agentAsk(text, session, mine, (e) => onEvent(e, mine));
    } catch (e) {
      onEvent({ kind: "failed", message: String(e) }, mine);
    }
  }

  send.addEventListener("click", ask);
  prompt.addEventListener("keydown", (e) => {
    // Not while an input method composes (its Enter ends the composing).
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      ask();
    }
  });
  stop.addEventListener("click", () => api.agentCancel(asked));
  host.querySelector("#agent-new").addEventListener("click", () => {
    if (running) api.agentCancel(asked);
    reset();
    state.textContent = prompt.disabled
      ? "Open an input to ask about it."
      : "Ask about this input.";
  });
}
