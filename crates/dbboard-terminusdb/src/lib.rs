//! TerminusDB adapter for dbboard (ADR-0197).
//!
//! TerminusDB is a document graph database with git-like commits, reached only
//! over its own HTTP API. Three decisions make up the design:
//!
//! 1. **Read-only is structural.** As with Firestore (ADR-0091), the crate
//!    contains no code path that builds a write request — see [`endpoint`].
//!    Nothing classifies query text, so there is no classifier to get wrong.
//! 2. **A class is a table, a document a row.** Columns are `@id` and the
//!    class's properties from the schema; nested values are
//!    `dbboard_core::Value::Json`.
//! 3. **The commit graph is history.** Log, diff, a document's past versions
//!    and blame are read through `dbboard_core::HistoryReader`.
//!
//! The query text is a document query in JSON, or the app's browse statement;
//! WOQL is refused because it can write. See [`query`].

mod adapter;
mod client;
mod document;
mod endpoint;
mod history;
mod query;
mod schema;

pub use adapter::{TerminusAdapter, TerminusConfig, DEFAULT_ORGANIZATION};
