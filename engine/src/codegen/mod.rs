//! Source text generation.

pub mod fallback;
pub(crate) mod notes;
mod writer;

pub use writer::{escape_java_string, flags};
