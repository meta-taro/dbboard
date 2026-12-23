//! Domain layer for dbboard.
//!
//! This crate holds the value types, schema metadata, error taxonomy,
//! and adapter contract shared by every database adapter and the UI.
//! It performs no I/O and does not depend on any other workspace crate.
//!
//! Phase 2 introduces the adapter trait and the [`Capabilities`]
//! discovery struct per ADR-0012. Optional per-DB features attach as
//! marker traits in [`capabilities`].

mod adapter;
mod browse;
mod capabilities;
mod dump;
mod edit_source;
mod error;
mod history;
mod limits;
mod read_only;
mod read_only_temporal;
mod restore;
mod review;
mod row;
mod row_key;
mod schema;
mod schema_diff;
mod sort;
mod value;
mod write_back;
mod write_policy;

pub use adapter::DatabaseAdapter;
pub use browse::browse_page;
pub use capabilities::{
    AuthAdmin, Capabilities, FunctionIntrospection, RealtimeChannels, StorageAdmin,
    ViewIntrospection,
};
pub use dump::{
    build_count, build_insert, build_select_page, cursor_from_last_row, plan_dump, run_dump,
    value_literal, DumpControl, DumpError, DumpOutcome, DumpPlan, DumpProgress, DumpResult,
    DumpSink, TableFailure, TablePlan, TableTruncation, DEFAULT_BACKUP_WARN_ROWS,
    INSERT_BATCH_ROWS, READ_PAGE_ROWS,
};
pub use edit_source::{
    edit_source, keyed_statement, rewrite_targets, rewritten_statement, EditSource, NotEditable,
    RewriteTarget, Selected,
};
pub use error::{DbError, DbResult};
pub use history::{
    changed_columns, BlameEntry, ChangeKind, Commit, CommitDiff, HistoryReader, RowChange,
    RowHistory, RowVersion,
};
pub use limits::{too_many_rows_error, MAX_RESULT_ROWS};
pub use read_only::{
    check_read_only, classify_read_only, is_single_read_only_statement, ReadOnlyStatement,
    ReadOnlyViolation,
};
pub use read_only_temporal::{classify_read_only_temporal, mask_temporal_clauses};
pub use restore::{
    classify_script, plan_restore, run_restore, split_statements, OnError, RestoreControl,
    RestoreError, RestoreOptions, RestoreOutcome, RestorePlan, RestoreProgress, RestoreResult,
    RestoreStatement, StatementFailure, StatementKind,
};
pub use review::{ChangeReview, PendingChange, ReviewError, ReviewRefusal, TableChangeCount};
pub use row::{Column, QueryResult, Row};
pub use row_key::row_key;
pub use schema::{
    resolve_referenced_columns, ColumnInfo, ForeignKey, IndexInfo, TableInfo, TableSchema,
};
pub use schema_diff::{
    diff_schemas, diff_snapshots, ColumnDiff, ColumnField, ForeignKeyDiff, ForeignKeyField,
    IndexDiff, IndexField, SchemaDiff, TableDiff, TableSnapshot,
};
pub use sort::{compare_values, sorted_row_order, SortKey};
pub use value::Value;
pub use write_back::{
    build_update_sql, dialect_for_adapter_id, CellValue, RowIdentity, RowKey, SqlDialect,
    UpdatePlan, WriteBackError,
};
pub use write_policy::{classify_write, is_permitted_write, WritePolicyViolation, WriteStatement};
