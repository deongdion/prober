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
  /** Opens an input: { path, classes: [{ raw, display, file, dex, top_class, supers }], warnings, failures, ms }. */
  open: (path) => invoke("open", { path }),
  /** A class's file: { text, failures, lookups_out }, or null when there is no such class. */
  classText: (raw) => invoke("class_text", { raw }),
};
