//! Decompiler engine. Returns typed errors only; human-readable text is built by app layers.

pub mod brand;
pub mod cache;
pub mod clsp;
pub mod codegen;
pub mod dex;
pub mod driver;
mod error;
pub mod hierarchy;
pub mod input;
pub mod ir;
pub mod jvm;
pub mod kotlin;
pub mod mapping;
pub mod members;
pub mod meta;
pub mod progress;
pub mod reftypes;
pub mod rename;
pub mod res;
pub mod search;
pub mod session;
pub mod signature;
pub mod smali;
pub mod types;
pub mod zipout;

pub use error::{DexErrorKind, Error, Result, Section, error_chain};

/// Engine version, used in cache keys and reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
