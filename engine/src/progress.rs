//! Progress counters of a running decompilation, read by another thread (the CLI's
//! progress line). Updates are relaxed atomics: a reader sees a recent, not exact, state.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

/// What a run is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Reading the inputs.
    Load,
    /// Naming and planning classes.
    Plan,
    /// Writing classes and resources.
    Write,
}

#[derive(Debug, Default)]
pub struct Progress {
    stage: AtomicU8,
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn stage(&self) -> Stage {
        match self.stage.load(Relaxed) {
            0 => Stage::Load,
            1 => Stage::Plan,
            _ => Stage::Write,
        }
    }

    /// Output files written so far and the number known to be written (both grow; the
    /// total is final once classes are planned).
    pub fn counts(&self) -> (u64, u64) {
        (self.done.load(Relaxed), self.total.load(Relaxed))
    }

    pub(crate) fn set_stage(&self, s: Stage) {
        self.stage.store(s as u8, Relaxed);
    }

    pub(crate) fn add_total(&self, n: u64) {
        self.total.fetch_add(n, Relaxed);
    }

    pub(crate) fn tick(&self) {
        self.done.fetch_add(1, Relaxed);
    }
}

/// Counts one written file on `p`, if any.
pub(crate) fn tick(p: Option<&Progress>) {
    if let Some(p) = p {
        p.tick();
    }
}
