//! An input opened once and kept, its classes written on request: for an app that shows
//! them one at a time (a browser of the code, a server of tools for agents).
//!
//! A session's worker thread loads and plans the input (as a run does, see
//! [`crate::driver::open_with`]) and then answers requests until the session is dropped.
//! Requests are typed messages, so the worker can later live elsewhere (another process,
//! for inputs not trusted) or take more kinds of them, without its callers changing.

use std::path::PathBuf;
use std::sync::mpsc;

use crate::driver::{ClassIndex, ClassText, Options, Report};
use crate::{Error, Result};

/// A request to a session's worker, with where its answer goes.
enum Request {
    /// The file written for a class (raw name).
    Text(String, mpsc::Sender<Option<Result<ClassText>>>),
}

/// What opening an input found: its classes and the report of loading and planning.
#[derive(Debug)]
pub struct Opened {
    /// Every class (nested ones too), in load order.
    pub classes: Vec<ClassIndex>,
    /// Loading and planning (warnings, failures, timings); nothing written.
    pub report: Report,
}

/// An input kept open by a worker thread (see the module).
pub struct Session {
    requests: mpsc::Sender<Request>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Session {
    /// Options an app opens a session with: classes written in restructure mode, or in
    /// simple mode when `restructure` is false (statements with `goto`); nothing written
    /// to disk; everything else as a run's defaults.
    pub fn options(restructure: bool) -> Options {
        Options {
            output_dir: PathBuf::new(),
            zip: None,
            zip_level: 6,
            index: true,
            threads: None,
            classes: Vec::new(),
            sources: true,
            resources: false,
            debug_info: true,
            mapping: None,
            deobf: None,
            kotlin_names: true,
            simple: true,
            inline: restructure,
            progress: None,
            text_limits: crate::driver::TextLimits::default(),
        }
    }

    /// Loads and plans `input` with `opts` (as a run, see [`crate::driver::open_with`]) on
    /// a worker thread of its own; returns once it is planned (or failed to be).
    pub fn open(input: Vec<PathBuf>, opts: Options) -> Result<(Session, Opened)> {
        let (requests, inbox) = mpsc::channel::<Request>();
        let (ready, opened) = mpsc::channel::<Result<Opened>>();
        let worker = std::thread::Builder::new()
            .name("session".into())
            .spawn(move || {
                let r = crate::driver::open_with(&input, &opts, |classes, report| {
                    let opened = Opened {
                        classes: classes.index().to_vec(),
                        report,
                    };
                    if ready.send(Ok(opened)).is_err() {
                        return;
                    }
                    // Until every sender (the session) is dropped.
                    for request in inbox {
                        match request {
                            Request::Text(raw, answer) => {
                                // A caller gone takes no answer.
                                let _ = answer.send(classes.text(&raw));
                            }
                        }
                    }
                });
                if let Err(e) = r {
                    let _ = ready.send(Err(e));
                }
            })
            .map_err(Error::Thread)?;
        let session = Session {
            requests,
            worker: Some(worker),
        };
        let opened = opened.recv().map_err(|_| Error::SessionClosed)??;
        Ok((session, opened))
    }

    /// The file written for class `raw` (as in the input, with `$`; a nested class gives
    /// its top-level class's file). None when the input has no such class. Each writing
    /// is the same whatever was asked before (see [`crate::driver::Classes`]).
    pub fn class_text(&self, raw: &str) -> Result<Option<ClassText>> {
        let (answer, answered) = mpsc::channel();
        self.requests
            .send(Request::Text(raw.to_string(), answer))
            .map_err(|_| Error::SessionClosed)?;
        answered
            .recv()
            .map_err(|_| Error::SessionClosed)?
            .transpose()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Its requests closed, the worker ends its loop; wait for it so the input's
        // memory is freed when the session is.
        let (closed, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.requests, closed));
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}
