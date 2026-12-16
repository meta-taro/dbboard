//! Whether the rows of a hand-written query can be edited in the window
//! (ADR-0180).
//!
//! A child of `service` so it shares the adapter cache. The reading of the
//! statement is `dbboard_core::edit_source`; this adds what only a live
//! connection knows: the dialect, and the columns that name one row of the
//! table — its primary key, or a unique index standing in for a missing one
//! (`dbboard_core::row_key`, ADR-0181). **The MCP
//! server exposes none of this.** It answers a question about a grid on a
//! person's screen, and an agent edits through `run_write` instead.

use dbboard_core::{
    dialect_for_adapter_id, edit_source, keyed_statement, rewrite_targets, rewritten_statement,
    row_key, DatabaseAdapter, NotEditable, SqlDialect, TableInfo, TableSchema,
};
use serde::Serialize;

use super::{McpService, ServiceError};
use crate::target::Target;

/// The answer for one statement: the table its rows go back to, with that
/// table's schema and the columns to key its edits on, or why they cannot.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum EditVerdict {
    Editable {
        table: TableInfo,
        // Boxed: a schema is far larger than the read-only arm's one code.
        schema: Box<TableSchema>,
        key: Vec<String>,
        /// Key columns the statement did not select (ADR-0183). Empty when
        /// it selected them all.
        added: Vec<String>,
        /// The statement with `added` read after its own columns, which the
        /// window runs in place of the one typed so its rows carry the key.
        /// `None` when nothing was added.
        keyed_sql: Option<String>,
    },
    ReadOnly {
        reason: NotEditable,
        /// Statements that read the rows behind this result one row per
        /// table row, so they can be edited (ADR-0185). Offered to the
        /// person, never run unasked. Empty when none can be built.
        rewrites: Vec<Rewrite>,
    },
}

/// A statement that would make the rows of one table behind a read-only
/// result editable.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Rewrite {
    pub table: TableInfo,
    /// What the statement calls the table: its alias, or its name.
    pub label: String,
    pub sql: String,
}

/// A join of more tables than this offers rewrites for the first few only:
/// each one costs a describe, and the grid's note has room for a handful.
const MAX_REWRITES: usize = 4;

impl McpService {
    /// Read `sql` and say whether the rows it returned can be written back.
    ///
    /// # Errors
    ///
    /// [`ServiceError`] when the connection cannot be reached or the table
    /// cannot be described. A statement that simply is not editable is an
    /// [`EditVerdict::ReadOnly`], not an error.
    pub async fn edit_verdict<'t>(
        &self,
        target: impl Into<Target<'t>>,
        sql: &str,
    ) -> Result<EditVerdict, ServiceError> {
        let adapter = self.adapter_for_target(target.into()).await?;
        let read_only = |reason| {
            Ok(EditVerdict::ReadOnly {
                reason,
                rewrites: Vec::new(),
            })
        };
        let Some(dialect) = dialect_for_adapter_id(adapter.id()) else {
            return read_only(NotEditable::NoDialect);
        };
        let can_describe = adapter.capabilities().has_describe_table;
        let source = match edit_source(sql, dialect) {
            Ok(source) => source,
            Err(reason) if can_describe => {
                let rewrites = rewrites(adapter.as_ref(), sql, dialect).await;
                return Ok(EditVerdict::ReadOnly { reason, rewrites });
            }
            Err(reason) => return read_only(reason),
        };
        if !can_describe {
            return read_only(NotEditable::NoPrimaryKey);
        }
        let EditTable { schema, key } = edit_table(adapter.as_ref(), &source.table).await?;
        if let Err(reason) = source.check_key(&key) {
            if reason != NotEditable::KeyNotSelected {
                return read_only(reason);
            }
        }
        // ADR-0183: a key that is only missing from the projection is read
        // anyway, behind the rows the person asked for.
        let added = source.missing_key(&key);
        let keyed_sql = keyed_statement(sql, dialect, &added);
        if !added.is_empty() && keyed_sql.is_none() {
            return read_only(NotEditable::KeyNotSelected);
        }
        Ok(EditVerdict::Editable {
            table: source.table,
            schema: Box::new(schema),
            key,
            added,
            keyed_sql,
        })
    }

    /// A table's schema and the columns an edit to one of its rows keys on:
    /// what a browse needs before its grid takes edits. Empty `key` means
    /// the rows stay read-only.
    ///
    /// # Errors
    ///
    /// [`ServiceError`] when the connection cannot be reached, or the table
    /// or its indexes cannot be read.
    pub async fn edit_table<'t>(
        &self,
        target: impl Into<Target<'t>>,
        table: &TableInfo,
    ) -> Result<EditTable, ServiceError> {
        let adapter = self.adapter_for_target(target.into()).await?;
        edit_table(adapter.as_ref(), table).await
    }
}

/// A table's schema, with the columns that name one of its rows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EditTable {
    pub schema: TableSchema,
    pub key: Vec<String>,
}

/// The editable rewrites of a read-only `sql`, one per table it read that
/// has a row key. A table that cannot be described is left out rather than
/// failing the verdict: the reason still stands without it.
async fn rewrites(adapter: &dyn DatabaseAdapter, sql: &str, dialect: SqlDialect) -> Vec<Rewrite> {
    let mut out = Vec::new();
    for target in rewrite_targets(sql, dialect).into_iter().take(MAX_REWRITES) {
        let Ok(EditTable { key, .. }) = edit_table(adapter, &target.table).await else {
            continue;
        };
        if let Some(sql) = rewritten_statement(sql, dialect, &target, &key) {
            out.push(Rewrite {
                table: target.table,
                label: target.label,
                sql,
            });
        }
    }
    out
}

/// Indexes are read only when the table has no primary key, and only from an
/// adapter that lists them; one that cannot leaves such a table read-only.
async fn edit_table(
    adapter: &dyn DatabaseAdapter,
    table: &TableInfo,
) -> Result<EditTable, ServiceError> {
    let schema = adapter.describe_table(table).await?;
    let indexes = if schema.primary_key.is_empty() && adapter.capabilities().has_list_indexes {
        adapter.list_indexes(table).await?
    } else {
        Vec::new()
    };
    let key = row_key(&schema, &indexes);
    Ok(EditTable { schema, key })
}
