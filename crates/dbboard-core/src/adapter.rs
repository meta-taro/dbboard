//! The `DatabaseAdapter` trait — the contract every backend implements.
//!
//! Designed per ADR-0012: a small required surface (id, capabilities,
//! ping, `list_tables`, query) plus `Option<&dyn Capability>` accessors
//! for per-DB features. The required surface mirrors the methods every
//! Phase 1 adapter already exposes, so trait extraction is a shape
//! change rather than a behaviour change.
//!
//! The trait is object-safe (`async-trait` desugars to
//! `Pin<Box<dyn Future>>`) so the server can hold adapters as
//! `Arc<dyn DatabaseAdapter>` and grow the adapter set without
//! touching a closed enum.

use async_trait::async_trait;

use crate::capabilities::{
    AuthAdmin, Capabilities, FunctionIntrospection, RealtimeChannels, StorageAdmin,
    ViewIntrospection,
};
use crate::{
    check_read_only, ChangeReview, DbError, DbResult, ForeignKey, HistoryReader, IndexInfo,
    QueryResult, SqlDialect, TableInfo, TableSchema,
};

#[async_trait]
pub trait DatabaseAdapter: Send + Sync {
    /// Stable identifier for this adapter kind, used by the UI and
    /// `/capabilities` discovery (e.g. `"turso"`, `"d1"`, `"postgres"`).
    /// The value is constant per adapter, so the bound is `'static`.
    fn id(&self) -> &'static str;

    /// Capability flags advertised over `GET /capabilities`. Must agree
    /// with the `Option<&dyn ...>` accessors below — the per-adapter
    /// unit test in [`crate::adapter::tests`] checks the invariant.
    fn capabilities(&self) -> Capabilities;

    async fn ping(&self) -> DbResult<()>;

    async fn list_tables(&self) -> DbResult<Vec<TableInfo>>;

    async fn query(&self, sql: &str) -> DbResult<QueryResult>;

    /// Execute `sql` under a read-only guarantee, returning at most
    /// `max_rows` rows (ADR-0046).
    ///
    /// This is the only execution path an untrusted agent (the MCP
    /// server) is given. Unlike [`query`](Self::query) it must never let
    /// a write, DDL, multi-statement batch, or locking read through, and
    /// it caps the result set by *truncating* rather than erroring.
    ///
    /// The default implementation is a portable, engine-agnostic guard:
    /// it rejects anything [`check_read_only`] cannot prove is a single
    /// read-only statement (parsed with the Postgres grammar, the
    /// richest of the supported dialects), runs the ordinary
    /// [`query`](Self::query) path, and truncates to `max_rows`.
    /// Adapters SHOULD override it to enforce read-only *at the engine* —
    /// a Postgres `BEGIN READ ONLY`, a libSQL `PRAGMA query_only`, or
    /// (for engines with no read-only mode, like D1) an explicit AST
    /// classification with the correct dialect.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Query`] if `sql` is not a single read-only
    /// statement, plus any error [`query`](Self::query) surfaces.
    async fn query_read_only(&self, sql: &str, max_rows: usize) -> DbResult<QueryResult> {
        check_read_only(sql, SqlDialect::Postgres)?;
        let mut result = self.query(sql).await?;
        result.truncate_rows(max_rows);
        Ok(result)
    }

    /// Full column + primary-key description for one table (ADR-0028).
    ///
    /// The default returns [`DbError::Capability`] so adapters that
    /// pre-date ADR-0028 compile unchanged and miss at runtime rather
    /// than at build time. Implementors must also flip
    /// [`Capabilities::has_describe_table`] — the UI will grey out
    /// schema-dependent features (ADR-0028 slice c) on adapters that
    /// only ship names.
    async fn describe_table(&self, table: &TableInfo) -> DbResult<TableSchema> {
        let _ = table;
        Err(DbError::Capability(
            "describe_table not supported by this adapter".into(),
        ))
    }

    /// The foreign-key constraints declared on `table` — the outbound
    /// edges of the relationship graph (ADR-0054). Each [`ForeignKey`]
    /// pairs this table's referencing columns with the referenced
    /// table's columns; a composite key is one `ForeignKey` with several
    /// aligned column pairs.
    ///
    /// Returns an empty vector for a table with no foreign keys, and for
    /// engines that model no foreign keys at all (Aurora DSQL, ADR-0021)
    /// — an empty result, not a capability error, so a relationship
    /// walk over a mixed connection set does not have to special-case
    /// them.
    ///
    /// The default returns [`DbError::Capability`] so adapters that
    /// pre-date ADR-0054 compile unchanged and miss at runtime rather
    /// than at build time. Implementors must also flip
    /// [`Capabilities::has_foreign_keys`].
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Query`] if `table` does not exist, plus any
    /// error the underlying introspection query surfaces.
    ///
    /// [`Capabilities::has_foreign_keys`]: crate::Capabilities::has_foreign_keys
    async fn foreign_keys(&self, table: &TableInfo) -> DbResult<Vec<ForeignKey>> {
        let _ = table;
        Err(DbError::Capability(
            "foreign_keys not supported by this adapter".into(),
        ))
    }

    /// The `CREATE` DDL that reconstructs `table` — the `CREATE TABLE`
    /// statement plus any dependent objects the engine attaches to it
    /// (indexes, and where the engine models them this way, constraints).
    /// The backup/dump path (ADR-0049) emits this ahead of a table's data.
    ///
    /// The returned string is one or more complete, `;`-terminated SQL
    /// statements in the adapter's own dialect. It carries no promise of
    /// cross-engine portability — a Postgres dump does not re-import into
    /// SQLite, and a DSQL dump omits the constraints DSQL cannot express.
    ///
    /// The default returns [`DbError::Capability`] so adapters that pre-date
    /// ADR-0049 compile unchanged and miss at runtime rather than at build
    /// time. Implementors must also flip [`Capabilities::has_table_ddl`].
    async fn table_ddl(&self, table: &TableInfo) -> DbResult<String> {
        let _ = table;
        Err(DbError::Capability(
            "table_ddl not supported by this adapter".into(),
        ))
    }

    /// List a table's indexes (ADR-0152).
    ///
    /// Excludes the primary key's implicit backing index: the primary key is
    /// already compared on its own, and reporting it here as well would state
    /// one fact twice. A unique constraint's index is included, because
    /// nothing else reports it.
    ///
    /// The default returns [`DbError::Capability`] so adapters that pre-date
    /// ADR-0152 compile unchanged and miss at runtime rather than at build
    /// time. Implementors must also flip [`Capabilities::has_list_indexes`].
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Query`] if `table` does not exist, plus any error
    /// the underlying introspection query surfaces.
    ///
    /// [`Capabilities::has_list_indexes`]: crate::Capabilities::has_list_indexes
    async fn list_indexes(&self, table: &TableInfo) -> DbResult<Vec<IndexInfo>> {
        let _ = table;
        Err(DbError::Capability(
            "list_indexes not supported by this adapter".into(),
        ))
    }

    /// The databases this connection's credentials can reach, by name, in
    /// name order (ADR-0162, docs/every-database.md).
    ///
    /// For an engine where one connection sees several databases at once
    /// (MySQL) this is what the account may read. For one where a connection
    /// is bound to a single database (the Postgres family) it is the databases
    /// the same credentials could connect to; opening one is the caller's job.
    /// The server's own bookkeeping databases are left out.
    ///
    /// The default returns [`DbError::Capability`]: most engines hold exactly
    /// one database per connection, and "no databases" would misread as an
    /// empty server. Implementors must also flip
    /// [`Capabilities::has_list_databases`].
    ///
    /// # Errors
    ///
    /// Any error the underlying catalog query surfaces.
    ///
    /// [`Capabilities::has_list_databases`]: crate::Capabilities::has_list_databases
    async fn list_databases(&self) -> DbResult<Vec<String>> {
        Err(DbError::Capability(
            "list_databases not supported by this adapter".into(),
        ))
    }

    /// Execute one write/DDL statement, returning the number of rows it
    /// affected (0 for DDL). This is the per-statement primitive the
    /// restore/import path (ADR-0051) drives — unlike [`query`](Self::query),
    /// the caller expects it to *change* the database.
    ///
    /// `sql` must be a single statement; splitting a script into statements
    /// is the restore layer's job (`dbboard_core::split_statements`), not the
    /// adapter's.
    ///
    /// The default returns [`DbError::Capability`] so adapters that pre-date
    /// ADR-0051 compile unchanged and miss at runtime rather than at build
    /// time. Implementors must also flip [`Capabilities::has_execute`].
    async fn execute(&self, sql: &str) -> DbResult<u64> {
        let _ = sql;
        Err(DbError::Capability(
            "execute not supported by this adapter".into(),
        ))
    }

    /// Execute `statements` as one atomic unit: either every statement
    /// commits or none does. Restore uses this so a failed import leaves the
    /// target untouched rather than half-populated.
    ///
    /// Only engines with a real multi-statement transaction implement this.
    /// Cloudflare D1 (no transaction over its HTTP API) leaves it unset and
    /// the restore path falls back to per-statement [`execute`](Self::execute).
    ///
    /// The default returns [`DbError::Capability`]. Implementors must also
    /// flip [`Capabilities::has_atomic_restore`].
    async fn execute_in_transaction(&self, statements: &[String]) -> DbResult<()> {
        let _ = statements;
        Err(DbError::Capability(
            "execute_in_transaction not supported by this adapter".into(),
        ))
    }

    fn views(&self) -> Option<&dyn ViewIntrospection> {
        None
    }

    fn functions(&self) -> Option<&dyn FunctionIntrospection> {
        None
    }

    fn auth(&self) -> Option<&dyn AuthAdmin> {
        None
    }

    fn storage(&self) -> Option<&dyn StorageAdmin> {
        None
    }

    fn realtime(&self) -> Option<&dyn RealtimeChannels> {
        None
    }

    /// The history this connection's database keeps, when it keeps one
    /// (ADR-0165). Implementors that return `Some` must also set
    /// [`Capabilities::has_history`].
    ///
    /// [`Capabilities::has_history`]: crate::Capabilities::has_history
    fn history(&self) -> Option<&dyn HistoryReader> {
        None
    }

    /// The changes waiting for a person to approve, when the database keeps
    /// such a queue (ADR-0176). Implementors that return `Some` must also set
    /// [`Capabilities::has_review`].
    ///
    /// [`Capabilities::has_review`]: crate::Capabilities::has_review
    fn review(&self) -> Option<&dyn ChangeReview> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;

    use super::DatabaseAdapter;
    use crate::capabilities::{
        AuthAdmin, Capabilities, FunctionIntrospection, RealtimeChannels, StorageAdmin,
        ViewIntrospection,
    };
    use crate::Commit;
    use crate::{
        BlameEntry, ChangeReview, Column, ColumnInfo, CommitDiff, DbError, DbResult, ForeignKey,
        HistoryReader, PendingChange, QueryResult, ReviewError, Row, RowHistory, TableInfo,
        TableSchema, Value,
    };

    struct NoopAdapter;

    #[async_trait]
    impl DatabaseAdapter for NoopAdapter {
        fn id(&self) -> &'static str {
            "noop"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        async fn ping(&self) -> DbResult<()> {
            Ok(())
        }
        async fn list_tables(&self) -> DbResult<Vec<TableInfo>> {
            Ok(Vec::new())
        }
        async fn query(&self, _sql: &str) -> DbResult<QueryResult> {
            Ok(QueryResult::empty())
        }
    }

    struct FullAdapter;

    impl ViewIntrospection for FullAdapter {}
    impl FunctionIntrospection for FullAdapter {}
    impl AuthAdmin for FullAdapter {}
    impl StorageAdmin for FullAdapter {}
    impl RealtimeChannels for FullAdapter {}

    #[async_trait]
    impl HistoryReader for FullAdapter {
        async fn commit_log(&self, _limit: usize) -> DbResult<Vec<Commit>> {
            Ok(Vec::new())
        }
        async fn row_history(
            &self,
            _table: &TableInfo,
            _key: &[(String, Value)],
            _limit: usize,
        ) -> DbResult<RowHistory> {
            Ok(RowHistory {
                columns: Vec::new(),
                versions: Vec::new(),
            })
        }
        async fn diff(&self, _table: &TableInfo, _from: &str, _to: &str) -> DbResult<CommitDiff> {
            Ok(CommitDiff {
                columns: Vec::new(),
                changes: Vec::new(),
            })
        }
        async fn blame(&self, _table: &TableInfo) -> DbResult<Vec<BlameEntry>> {
            Ok(Vec::new())
        }
    }

    #[async_trait]
    impl DatabaseAdapter for FullAdapter {
        fn id(&self) -> &'static str {
            "full"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                has_views: true,
                has_functions: true,
                has_auth: true,
                has_storage: true,
                has_realtime: true,
                has_describe_table: true,
                has_table_ddl: true,
                has_execute: true,
                has_atomic_restore: true,
                has_foreign_keys: true,
                has_list_indexes: true,
                has_list_databases: true,
                has_history: true,
                has_review: true,
            }
        }
        async fn ping(&self) -> DbResult<()> {
            Ok(())
        }
        async fn list_tables(&self) -> DbResult<Vec<TableInfo>> {
            Ok(Vec::new())
        }
        async fn query(&self, _sql: &str) -> DbResult<QueryResult> {
            Ok(QueryResult::empty())
        }
        async fn describe_table(&self, table: &TableInfo) -> DbResult<TableSchema> {
            Ok(TableSchema {
                table: table.clone(),
                columns: vec![ColumnInfo {
                    name: "id".into(),
                    declared_type: Some("INTEGER".into()),
                    nullable: false,
                    primary_key: true,
                    ordinal: 1,
                    default_value: None,
                }],
                primary_key: vec!["id".into()],
            })
        }
        async fn foreign_keys(&self, _table: &TableInfo) -> DbResult<Vec<ForeignKey>> {
            Ok(vec![ForeignKey {
                columns: vec!["owner_id".into()],
                referenced_table: TableInfo::qualified("public", "users"),
                referenced_columns: vec!["id".into()],
                constraint_name: Some("fk_owner".into()),
            }])
        }
        async fn table_ddl(&self, table: &TableInfo) -> DbResult<String> {
            Ok(format!(
                "CREATE TABLE {} (id INTEGER PRIMARY KEY);",
                table.name
            ))
        }
        async fn execute(&self, _sql: &str) -> DbResult<u64> {
            Ok(1)
        }
        async fn execute_in_transaction(&self, statements: &[String]) -> DbResult<()> {
            // Echo a trivial success unless handed an empty batch, which the
            // restore path should never do.
            if statements.is_empty() {
                return Err(DbError::Query("empty transaction".into()));
            }
            Ok(())
        }
        fn views(&self) -> Option<&dyn ViewIntrospection> {
            Some(self)
        }
        fn functions(&self) -> Option<&dyn FunctionIntrospection> {
            Some(self)
        }
        fn auth(&self) -> Option<&dyn AuthAdmin> {
            Some(self)
        }
        fn storage(&self) -> Option<&dyn StorageAdmin> {
            Some(self)
        }
        fn realtime(&self) -> Option<&dyn RealtimeChannels> {
            Some(self)
        }
        fn history(&self) -> Option<&dyn HistoryReader> {
            Some(self)
        }
        fn review(&self) -> Option<&dyn ChangeReview> {
            Some(self)
        }
    }

    #[async_trait]
    impl ChangeReview for FullAdapter {
        async fn pending(&self) -> DbResult<Vec<PendingChange>> {
            Ok(Vec::new())
        }
        async fn approve(&self, _: &str, _: &str, _: &str) -> Result<String, ReviewError> {
            Ok(String::new())
        }
        async fn reject(&self, _: &str, _: &str, _: &str) -> Result<(), ReviewError> {
            Ok(())
        }
    }

    #[test]
    fn id_is_exposed_for_discovery() {
        assert_eq!(NoopAdapter.id(), "noop");
        assert_eq!(FullAdapter.id(), "full");
    }

    #[test]
    fn no_capabilities_means_every_accessor_returns_none() {
        let adapter = NoopAdapter;
        let caps = adapter.capabilities();

        assert_eq!(caps.has_views, adapter.views().is_some());
        assert_eq!(caps.has_functions, adapter.functions().is_some());
        assert_eq!(caps.has_auth, adapter.auth().is_some());
        assert_eq!(caps.has_storage, adapter.storage().is_some());
        assert_eq!(caps.has_realtime, adapter.realtime().is_some());

        assert!(adapter.views().is_none());
        assert!(adapter.functions().is_none());
        assert!(adapter.auth().is_none());
        assert!(adapter.storage().is_none());
        assert!(adapter.realtime().is_none());
        assert_eq!(caps.has_history, adapter.history().is_some());
        assert!(adapter.history().is_none());
        assert_eq!(caps.has_review, adapter.review().is_some());
        assert!(adapter.review().is_none());
    }

    #[test]
    fn full_capabilities_means_every_accessor_returns_some() {
        let adapter = FullAdapter;
        let caps = adapter.capabilities();

        assert_eq!(caps.has_views, adapter.views().is_some());
        assert_eq!(caps.has_functions, adapter.functions().is_some());
        assert_eq!(caps.has_auth, adapter.auth().is_some());
        assert_eq!(caps.has_storage, adapter.storage().is_some());
        assert_eq!(caps.has_realtime, adapter.realtime().is_some());

        assert!(adapter.views().is_some());
        assert!(adapter.functions().is_some());
        assert!(adapter.auth().is_some());
        assert!(adapter.storage().is_some());
        assert!(adapter.realtime().is_some());
        assert_eq!(caps.has_history, adapter.history().is_some());
        assert!(adapter.history().is_some());
        assert_eq!(caps.has_review, adapter.review().is_some());
        assert!(adapter.review().is_some());
    }

    /// Most engines hold one database per connection (docs/every-database.md),
    /// so an adapter that does not say otherwise cannot list more than one.
    /// That is a capability miss, not an empty list: "no databases" would read
    /// as a server with nothing on it.
    #[tokio::test]
    async fn default_list_databases_surfaces_capability_error() {
        let err = NoopAdapter.list_databases().await.unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
        assert_eq!(
            err.message(),
            "list_databases not supported by this adapter"
        );
    }

    /// A history that says nothing about its rows' key leaves it to the
    /// catalog's declared primary key.
    #[tokio::test]
    async fn a_history_names_no_row_key_of_its_own_by_default() {
        let key = FullAdapter
            .row_key(&TableInfo::unqualified("users"))
            .await
            .expect("row key");
        assert_eq!(key, None);
    }

    #[tokio::test]
    async fn default_describe_table_surfaces_capability_error() {
        let err = NoopAdapter
            .describe_table(&TableInfo::unqualified("users"))
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
        assert_eq!(
            err.message(),
            "describe_table not supported by this adapter"
        );
    }

    #[tokio::test]
    async fn overridden_describe_table_echoes_the_requested_table() {
        let table = TableInfo::qualified("public", "users");
        let schema = FullAdapter.describe_table(&table).await.unwrap();
        assert_eq!(schema.table, table);
        assert_eq!(schema.columns.len(), 1);
        assert_eq!(schema.primary_key, vec!["id".to_owned()]);
    }

    #[test]
    fn describe_table_capability_flag_matches_support() {
        assert!(!NoopAdapter.capabilities().has_describe_table);
        assert!(FullAdapter.capabilities().has_describe_table);
    }

    #[tokio::test]
    async fn default_foreign_keys_surfaces_capability_error() {
        let err = NoopAdapter
            .foreign_keys(&TableInfo::unqualified("orders"))
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
        assert_eq!(err.message(), "foreign_keys not supported by this adapter");
    }

    #[tokio::test]
    async fn overridden_foreign_keys_returns_the_edge() {
        let fks = FullAdapter
            .foreign_keys(&TableInfo::unqualified("widgets"))
            .await
            .unwrap();
        assert_eq!(fks.len(), 1);
        assert_eq!(fks[0].columns, vec!["owner_id".to_owned()]);
        assert_eq!(
            fks[0].referenced_table,
            TableInfo::qualified("public", "users")
        );
    }

    #[test]
    fn foreign_keys_capability_flag_matches_support() {
        assert!(!NoopAdapter.capabilities().has_foreign_keys);
        assert!(FullAdapter.capabilities().has_foreign_keys);
    }

    #[tokio::test]
    async fn default_table_ddl_surfaces_capability_error() {
        let err = NoopAdapter
            .table_ddl(&TableInfo::unqualified("users"))
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
        assert_eq!(err.message(), "table_ddl not supported by this adapter");
    }

    #[tokio::test]
    async fn overridden_table_ddl_reconstructs_the_requested_table() {
        let ddl = FullAdapter
            .table_ddl(&TableInfo::unqualified("users"))
            .await
            .unwrap();
        assert!(ddl.starts_with("CREATE TABLE users"));
        assert!(ddl.trim_end().ends_with(';'));
    }

    #[test]
    fn table_ddl_capability_flag_matches_support() {
        assert!(!NoopAdapter.capabilities().has_table_ddl);
        assert!(FullAdapter.capabilities().has_table_ddl);
    }

    #[tokio::test]
    async fn default_execute_surfaces_capability_error() {
        let err = NoopAdapter
            .execute("INSERT INTO t VALUES (1)")
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
        assert_eq!(err.message(), "execute not supported by this adapter");
    }

    #[tokio::test]
    async fn overridden_execute_reports_rows_affected() {
        let affected = FullAdapter
            .execute("INSERT INTO t VALUES (1)")
            .await
            .unwrap();
        assert_eq!(affected, 1);
    }

    #[test]
    fn execute_capability_flag_matches_support() {
        assert!(!NoopAdapter.capabilities().has_execute);
        assert!(FullAdapter.capabilities().has_execute);
    }

    #[tokio::test]
    async fn default_execute_in_transaction_surfaces_capability_error() {
        let err = NoopAdapter
            .execute_in_transaction(&["INSERT INTO t VALUES (1)".to_owned()])
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
        assert_eq!(
            err.message(),
            "execute_in_transaction not supported by this adapter"
        );
    }

    #[tokio::test]
    async fn overridden_execute_in_transaction_runs_a_batch() {
        FullAdapter
            .execute_in_transaction(&[
                "CREATE TABLE t (id INTEGER)".to_owned(),
                "INSERT INTO t VALUES (1)".to_owned(),
            ])
            .await
            .unwrap();
    }

    #[test]
    fn atomic_restore_capability_flag_matches_support() {
        assert!(!NoopAdapter.capabilities().has_atomic_restore);
        assert!(FullAdapter.capabilities().has_atomic_restore);
    }

    /// An adapter whose `query` always returns `row_count` single-cell
    /// rows, used to exercise the default `query_read_only` truncation
    /// without a real database.
    struct CountingAdapter {
        row_count: usize,
    }

    #[async_trait]
    impl DatabaseAdapter for CountingAdapter {
        fn id(&self) -> &'static str {
            "counting"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }
        async fn ping(&self) -> DbResult<()> {
            Ok(())
        }
        async fn list_tables(&self) -> DbResult<Vec<TableInfo>> {
            Ok(Vec::new())
        }
        async fn query(&self, _sql: &str) -> DbResult<QueryResult> {
            Ok(QueryResult {
                columns: vec![Column {
                    name: "n".into(),
                    declared_type: None,
                }],
                rows: (0..self.row_count)
                    .map(|i| Row::new(vec![Value::Integer(i64::try_from(i).unwrap())]))
                    .collect(),
                rows_affected: 0,
                ..QueryResult::empty()
            })
        }
    }

    #[tokio::test]
    async fn default_query_read_only_rejects_a_write() {
        let err = NoopAdapter
            .query_read_only("DELETE FROM t", 100)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Query(_)));
        assert!(err.message().contains("read-only"), "message: {err}");
    }

    #[tokio::test]
    async fn default_query_read_only_rejects_multi_statement_batch() {
        // The simple-query-protocol hazard: both statements would run.
        let err = NoopAdapter
            .query_read_only("SELECT 1; DROP TABLE t", 100)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Query(_)));
    }

    #[tokio::test]
    async fn default_query_read_only_allows_a_select() {
        let result = NoopAdapter.query_read_only("SELECT 1", 100).await.unwrap();
        assert!(result.rows.is_empty());
    }

    #[tokio::test]
    async fn default_query_read_only_truncates_to_max_rows() {
        let adapter = CountingAdapter { row_count: 50 };
        let result = adapter
            .query_read_only("SELECT n FROM t", 10)
            .await
            .unwrap();
        assert_eq!(result.rows.len(), 10);
        assert_eq!(result.columns.len(), 1);
    }

    #[test]
    fn adapter_is_object_safe_behind_arc_dyn() {
        // Compile-time check: if `DatabaseAdapter` were not object-safe,
        // this line would not type-check.
        let adapter: Arc<dyn DatabaseAdapter> = Arc::new(NoopAdapter);
        assert_eq!(adapter.id(), "noop");
    }
}
