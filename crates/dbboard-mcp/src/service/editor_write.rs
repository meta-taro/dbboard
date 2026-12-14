//! A statement a person typed into the desktop editor, when it writes
//! (ADR-0182).
//!
//! Until v0.28 every typed statement ran read-only, so a person at the
//! window could do less than an agent holding `run_write`. Writes now run
//! after the window asks, and this module is the half that does not trust
//! the window: it reads the statement again before running it.
//!
//! The person may do more than an agent. `DROP`, `TRUNCATE` and privilege
//! changes are closed to `run_write` whatever its switch says, and the
//! refusal tells the agent to use this editor instead; here they run, behind
//! a confirmation that says they cannot be undone. What stays refused is
//! what no confirmation can make safe to describe: a batch, transaction
//! control that would leave a write open, or text that is not one statement.
//!
//! **The MCP server exposes none of this.** It is reached only through the
//! desktop's own commands, and `mcp_write` does not gate it: that switch is
//! about agents, and a person is already asked every time.

use dbboard_core::{
    classify_write, dialect_for_adapter_id, is_single_read_only_statement, WriteStatement,
};
use serde::Serialize;

use super::{McpService, ServiceError, WriteOutput};
use crate::target::Target;

/// How the editor should treat one typed statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditorStatement {
    /// Run it read-only, as before. Also the answer for an engine dbboard
    /// has no SQL dialect for, whose own read path decides.
    Read,
    /// It writes. Ask first, then run it with
    /// [`McpService::run_editor_write`]. `effect` is `data`, `schema` or
    /// `irreversible`; the last is a `DROP`, `TRUNCATE` or privilege change,
    /// which the window warns about more loudly.
    Write { effect: WriteEffect },
    /// dbboard will not run it from the editor at all.
    Refused { reason: String },
}

/// What a write does, for the confirmation's wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WriteEffect {
    Data,
    Schema,
    Irreversible,
}

impl McpService {
    /// Say whether `sql` reads, writes (and how), or is refused, against the
    /// dialect of the connection it would run on. Touches no data.
    ///
    /// # Errors
    ///
    /// Whatever connecting to the target surfaces.
    pub async fn classify_editor_statement<'t>(
        &self,
        target: impl Into<Target<'t>>,
        sql: &str,
    ) -> Result<EditorStatement, ServiceError> {
        let adapter = self.adapter_for_target(target.into()).await?;
        let Some(dialect) = dialect_for_adapter_id(adapter.id()) else {
            return Ok(EditorStatement::Read);
        };
        if is_single_read_only_statement(sql, dialect) {
            return Ok(EditorStatement::Read);
        }
        Ok(match classify_write(sql, dialect) {
            Ok(WriteStatement::Data) => EditorStatement::Write {
                effect: WriteEffect::Data,
            },
            Ok(WriteStatement::Schema) => EditorStatement::Write {
                effect: WriteEffect::Schema,
            },
            Err(v) if v.is_permanent() => EditorStatement::Write {
                effect: WriteEffect::Irreversible,
            },
            Err(v) => EditorStatement::Refused {
                reason: v.reason().to_owned(),
            },
        })
    }

    /// Run a write a person confirmed in the editor. Classifies `sql` again
    /// rather than trusting the window's earlier answer, and refuses a read
    /// (which belongs on the capped read path) and anything
    /// [`classify_editor_statement`](Self::classify_editor_statement)
    /// refuses.
    ///
    /// # Errors
    ///
    /// - [`ServiceError::EditorWriteRefused`] if the statement is a read, is
    ///   refused, or the engine has no SQL dialect to read it with.
    /// - [`ServiceError::Db`] if the engine rejects or fails it.
    pub async fn run_editor_write<'t>(
        &self,
        target: impl Into<Target<'t>>,
        sql: &str,
    ) -> Result<WriteOutput, ServiceError> {
        let target = target.into();
        let effect = match self.classify_editor_statement(target, sql).await? {
            EditorStatement::Write { effect } => effect,
            EditorStatement::Read => {
                return Err(ServiceError::EditorWriteRefused(
                    "it reads, or dbboard cannot tell that it writes".to_owned(),
                ))
            }
            EditorStatement::Refused { reason } => {
                return Err(ServiceError::EditorWriteRefused(reason))
            }
        };
        let adapter = self.adapter_for_target(target).await?;
        let rows_affected = adapter.execute(sql).await?;
        Ok(WriteOutput {
            statement: match effect {
                WriteEffect::Data => "data",
                WriteEffect::Schema => "schema",
                WriteEffect::Irreversible => "irreversible",
            }
            .to_owned(),
            rows_affected,
        })
    }
}
