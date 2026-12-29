//! Datomic adapter for dbboard (ADR-0199).
//!
//! Datomic is an immutable database of facts, read here through its REST
//! server, which speaks EDN only. Four decisions make up the design:
//!
//! 1. **Every request is a `GET`.** Writes on the REST server are `POST`s, and
//!    [`endpoint`] cannot build one.
//! 2. **A `GET` is not enough.** A Datalog query can call any function on the
//!    server's classpath, so [`guard`] parses every query, typed or built, and
//!    refuses any call that is not on a fixed list of pure functions. What is
//!    sent is the checked tree printed again by [`edn`].
//! 3. **A namespace is a table, an entity a row.** Columns are `:db/id` and the
//!    namespace's attributes; see [`schema`].
//! 4. **Transactions are history.** Log, diff, an entity's past versions and
//!    blame are read through `dbboard_core::HistoryReader`; see [`history`].

mod adapter;
mod cells;
mod client;
mod edn;
mod endpoint;
mod guard;
mod history;
mod query;
mod schema;

pub use adapter::{DatomicAdapter, DatomicConfig};
