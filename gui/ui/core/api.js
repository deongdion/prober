// The engine as the window sees it: each function one command of the app (see
// gui/src/api.rs). Panels call these, never `invoke` themselves, so a command that
// changes shape changes here only.

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);

export const api = {
  /** [name, version] of the app. */
  about: () => invoke("about"),
  /** The input named when the app was started, or null. */
  startupInput: () => invoke("startup_input"),
  /** Asks for an input file: its path, or null. */
  pickInput: () => invoke("pick_input"),
  /**
   * Opens an input: { path, classes: [{ raw, display, file, dex, top_class, supers,
   * private_member }], warnings, failures, ms }.
   */
  open: (path) => invoke("open", { path }),
  /** Whether an input is open (one opened again that failed to open is not). */
  isOpen: () => invoke("is_open"),
  /** A class's file: { text, failures, lookups_out }, or null when there is no such class. */
  classText: (raw) => invoke("class_text", { raw }),
  /**
   * A class's file and where it names what: { text, failures, lookups_out, marks: [{ start,
   * end (UTF-16 units), declared, kind ("class", "field", "method"), class (raw), key }] },
   * or null when there is no such class. A key is the same at every place naming one thing.
   */
  classCode: (raw) => invoke("class_code", { raw }),
  classSmali: (raw) => invoke("class_smali", { raw }),
  /**
   * Searches the input's code (the search before is cancelled); `onMessage` gets
   * { kind: "hits", hits: [{ class, line, start, end, text, text_start }], done, total }
   * as it runs,
   * then { kind: "done", classes, failed, hits, stopped, error, ms }.
   */
  search: (text, { regex = false, ignoreCase = false, limit = 1000 } = {}, onMessage) => {
    const channel = new window.__TAURI__.core.Channel();
    channel.onmessage = onMessage;
    return invoke("search", { text, regex, ignoreCase, limit, onEvent: channel });
  },
  /** Stops the search running. */
  cancelSearch: () => invoke("cancel_search"),
  /**
   * Asks the agent about the input open, going on with conversation `session` (null: a
   * new one); `onEvent` gets, as it runs, { kind: "started", session }, { kind: "text",
   * text }, { kind: "tool", id, name, input (JSON) }, { kind: "tool_result", id, text,
   * is_error }, then { kind: "done", session, error, cost, ms } or { kind: "failed",
   * message }. The agent asked before is stopped.
   */
  agentAsk: (prompt, session, ticket, onEvent) => {
    const channel = new window.__TAURI__.core.Channel();
    channel.onmessage = onEvent;
    return invoke("agent_ask", { prompt, session, ticket, onEvent: channel });
  },
  /** Stops the questions asked of tickets up to `upto` (the one running, or about to). */
  agentCancel: (upto) => invoke("agent_cancel", { upto }),
  /** The largest ticket asked or stopped yet (a window's are above it). */
  agentFloor: () => invoke("agent_floor"),
};
