//! An input opened once and kept, its classes written on request: for an app that shows
//! them one at a time (a browser of the code, a server of tools for agents).
//!
//! A session's worker thread loads and plans the input (as a run does, see
//! [`crate::driver::open_with`]) and then answers requests until the session is dropped.
//! Requests are typed messages, so the worker can later live elsewhere (another process,
//! for inputs not trusted) or take more kinds of them, without its callers changing.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};

use crate::driver::{ClassIndex, ClassText, Options, Report};
use crate::search::{Hit, Progress, Query, Searched};
use crate::{Error, Result};

/// A class's file and where it names what (None: marking it failed).
pub type Marked = (ClassText, Option<crate::meta::Meta>);

/// A request to a session's worker, with where its answer goes.
enum Request {
    /// The file written for a class (raw name).
    Text(String, mpsc::Sender<Option<Result<ClassText>>>),
    /// That file and where it names what.
    Meta(String, mpsc::Sender<Option<Result<Marked>>>),
    /// The smali of a class's file (raw name).
    Smali(String, mpsc::Sender<Option<Result<crate::driver::Smali>>>),
    /// A search of all classes' code, run beside other requests.
    Search(Query, Arc<Progress>, mpsc::Sender<SearchEvent>),
}

/// What a search sends while it runs: its hits in order, then how it went.
#[derive(Debug)]
pub enum SearchEvent {
    Hit(Hit),
    Done(Result<Searched>),
}

/// A search running in a session (see [`Session::search`]); dropping it cancels it.
pub struct Search {
    /// Its progress (classes searched, in all, hits), and its cancel flag.
    pub progress: Arc<Progress>,
    events: mpsc::Receiver<SearchEvent>,
}

impl Search {
    /// Its events: hits in order, then [`SearchEvent::Done`] (none after). The channel
    /// closes after it, or when the session closes.
    pub fn events(&self) -> &mpsc::Receiver<SearchEvent> {
        &self.events
    }

    /// Stops it after the classes being written ([`SearchEvent::Done`] still comes).
    pub fn cancel(&self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// What opening an input found: its classes and the report of loading and planning.
#[derive(Debug)]
pub struct Opened {
    /// Every class (nested ones too), in load order.
    pub classes: Vec<ClassIndex>,
    /// Loading and planning (warnings, failures, timings); nothing written.
    pub report: Report,
    /// The store of written code it uses (see [`Session::open_cached`]).
    pub store: Store,
}

/// The store of the files written for an opened input's classes (see
/// [`crate::cache`]).
#[derive(Debug)]
pub enum Store {
    /// None asked for.
    Off,
    /// Another session of the same input holds it: none used.
    Busy,
    /// It could not be opened (a file that cannot be read, a directory that cannot be
    /// made): none used.
    Failed(Error),
    /// The input changed while it was opened (what was loaded may not be what was
    /// keyed): none used.
    Changed,
    /// The store in `dir`, which held the files of `classes` top-level classes when
    /// opened.
    Open { dir: PathBuf, classes: usize },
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
            cache: None,
        }
    }

    /// Loads and plans `input` with `opts` (as a run, see [`crate::driver::open_with`]) on
    /// a worker thread of its own; returns once it is planned (or failed to be). Its
    /// run has at least two threads: one answers requests while the others search.
    pub fn open(input: Vec<PathBuf>, mut opts: Options) -> Result<(Session, Opened)> {
        let threads = opts.threads.filter(|&n| n > 0).unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(2, std::num::NonZeroUsize::get)
        });
        opts.threads = Some(threads.max(2));
        let (requests, inbox) = mpsc::channel::<Request>();
        let (ready, opened) = mpsc::channel::<Result<Opened>>();
        let worker = std::thread::Builder::new()
            .name("session".into())
            .spawn(move || {
                let r = crate::driver::open_with(&input, &opts, |classes, report| {
                    let opened = Opened {
                        classes: classes.index().to_vec(),
                        report,
                        store: Store::Off,
                    };
                    if ready.send(Ok(opened)).is_err() {
                        return;
                    }
                    // Searches run on the run's threads while this one answers other
                    // requests, until every sender (the session) is dropped; then those
                    // still running are cancelled and waited for.
                    rayon::scope(move |scope| {
                        let mut running: Vec<std::sync::Weak<Progress>> = Vec::new();
                        // This thread only answers: it takes no job of a search (one
                        // would hold every request until it ended), so the run's other
                        // threads search (see `open`: there is always one).
                        while let Ok(request) = inbox.recv() {
                            match request {
                                Request::Text(raw, answer) => {
                                    // A caller gone takes no answer.
                                    let _ = answer.send(classes.text_caught(&raw));
                                }
                                Request::Meta(raw, answer) => {
                                    // (Marking it panicked: the text, no marks.)
                                    let answered = classes.text_caught(&raw).map(|r| {
                                        r.map(|t| {
                                            let m = std::panic::catch_unwind(
                                                std::panic::AssertUnwindSafe(|| {
                                                    classes.meta(&raw, &t.text)
                                                }),
                                            )
                                            .ok();
                                            (t, m)
                                        })
                                    });
                                    let _ = answer.send(answered);
                                }
                                Request::Smali(raw, answer) => {
                                    let _ = answer.send(classes.smali_caught(&raw));
                                }
                                Request::Search(q, progress, events) => {
                                    running.retain(|p| p.strong_count() > 0);
                                    running.push(Arc::downgrade(&progress));
                                    scope.spawn(move |_| {
                                        let mut send = |h| {
                                            if events.send(SearchEvent::Hit(h)).is_err() {
                                                // Its caller is gone: no one to search for.
                                                progress.cancel.store(true, Ordering::Relaxed);
                                            }
                                        };
                                        let r = classes.search(&q, &progress, &mut send);
                                        let _ = events.send(SearchEvent::Done(r));
                                    });
                                }
                            }
                        }
                        for p in running.iter().filter_map(std::sync::Weak::upgrade) {
                            p.cancel.store(true, Ordering::Relaxed);
                        }
                    });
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

    /// [`Session::open`] with a store of the files written under `root` (see
    /// [`crate::cache`]; the root kept under `size` bytes): files it holds are given from
    /// it, and those written are put there. An input whose store cannot be had is opened
    /// without one (as [`Opened::store`] tells).
    pub fn open_cached(
        input: Vec<PathBuf>,
        mut opts: Options,
        root: &std::path::Path,
        size: u64,
    ) -> Result<(Session, Opened)> {
        // The input as when keyed, to tell whether it changed before it was loaded.
        let before = crate::cache::stamps(&input);
        let key = crate::cache::key(&input, &crate::driver::written_by(&opts));
        let mut cache = None;
        let mut store = match key.and_then(|k| crate::cache::CodeCache::open(root, &k, size)) {
            Ok(Some(c)) => {
                let store = Store::Open {
                    dir: c.dir().to_path_buf(),
                    classes: c.found(),
                };
                let c = Arc::new(c);
                cache = Some(Arc::clone(&c));
                opts.cache = Some(c);
                store
            }
            Ok(None) => Store::Busy,
            Err(e) => Store::Failed(e),
        };
        let inputs = input.clone();
        let (session, mut opened) = Session::open(input, opts)?;
        let changed = crate::cache::stamps(&inputs) != before;
        if let Some(c) = cache.filter(|_| changed) {
            // What was loaded may not be what was keyed: the store is not used.
            c.disable();
            store = Store::Changed;
        }
        opened.store = store;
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

impl Session {
    /// The file written for class `raw` (as [`Session::class_text`]) and where it names
    /// what (see [`crate::meta`]; None when marking it failed). None when the input has no
    /// such class.
    pub fn class_meta(&self, raw: &str) -> Result<Option<Marked>> {
        let (answer, answered) = mpsc::channel();
        self.requests
            .send(Request::Meta(raw.to_string(), answer))
            .map_err(|_| Error::SessionClosed)?;
        answered
            .recv()
            .map_err(|_| Error::SessionClosed)?
            .transpose()
    }

    /// The smali of the file of class `raw` (see [`crate::driver::Classes::smali`]).
    /// None when the input has no such class or it was read from a class file.
    pub fn class_smali(&self, raw: &str) -> Result<Option<crate::driver::Smali>> {
        let (answer, answered) = mpsc::channel();
        self.requests
            .send(Request::Smali(raw.to_string(), answer))
            .map_err(|_| Error::SessionClosed)?;
        answered
            .recv()
            .map_err(|_| Error::SessionClosed)?
            .transpose()
    }

    /// Starts searching the code of all top-level classes (see
    /// [`crate::driver::Classes::search`]); other requests are answered meanwhile.
    pub fn search(&self, q: Query) -> Result<Search> {
        let progress = Arc::new(Progress::default());
        let (events, received) = mpsc::channel();
        self.requests
            .send(Request::Search(q, Arc::clone(&progress), events))
            .map_err(|_| Error::SessionClosed)?;
        Ok(Search {
            progress,
            events: received,
        })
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
