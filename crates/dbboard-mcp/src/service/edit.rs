//! Whether the rows of a hand-written query can be edited in the window
//! (ADR-0180).
//!
//! A child of `service` so it shares the adapter cache. The reading of the
//! statement is `dbboard_core::edit_source`; this adds what only a live
//! connection knows: the dialect, and the table's primary key. **The MCP
//! server exposes none of this.** It answers a question about a grid on a
//! person's screen, and an agent edits through `run_write` instead.

use dbboard_core::{dialect_for_adapter_id, edit_source, NotEditable, TableInfo, TableSchema};
use serde::Serialize;

use super::{McpService, ServiceError};
use crate::target::Target;

/// The answer for one statement: the table its rows go back to, with that
/// table's schema so the grid can key its edits, or why they cannot.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum EditVerdict {
    Editable {
        table: TableInfo,
        schema: TableSchema,
    },
    ReadOnly {
        reason: NotEditable,
    },
}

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
        let read_only = |reason| Ok(EditVerdict::ReadOnly { reason });
        let Some(dialect) = dialect_for_adapter_id(adapter.id()) else {
            return read_only(NotEditable::NoDialect);
        };
        let source = match edit_source(sql, dialect) {
            Ok(source) => source,
            Err(reason) => return read_only(reason),
        };
        if !adapter.capabilities().has_describe_table {
            return read_only(NotEditable::NoPrimaryKey);
        }
        let schema = adapter.describe_table(&source.table).await?;
        match source.check_key(&schema.primary_key) {
            Ok(()) => Ok(EditVerdict::Editable {
                table: source.table,
                schema,
            }),
            Err(reason) => read_only(reason),
        }
    }
}
