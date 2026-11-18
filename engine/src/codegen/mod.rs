//! Source text generation.

pub mod fallback;
mod writer;

pub use writer::{escape_java_string, flags};
