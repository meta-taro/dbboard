//! XTDB 2 over the PostgreSQL wire (ADR-0192, ADR-0193).
//!
//! XTDB answers the Postgres wire protocol and most of `information_schema`,
//! so it is reached as an ordinary `postgres` connection and recognised by
//! asking the server at connect. What differs, and is handled here or by
//! the callers that consult [`is_system_column`]:
//!
//! - the read-only transaction cannot use `SET LOCAL`, and a plain
//!   `SET statement_timeout` is accepted but neither enforced nor undone by
//!   `ROLLBACK` (measured on 2.2.1), so it would only leak onto the pooled
//!   connection. XTDB gets `SET TRANSACTION READ ONLY` alone.
//! - it has no `DECLARE CURSOR`, so the row cap streams the portal.
//! - it has no foreign keys, secondary indexes or `pg_get_constraintdef`.
//! - every table carries four system columns, which are the table's
//!   history rather than its data.

use dbboard_core::ColumnInfo;

/// Asked once at connect. Every Postgres-wire server answers it without an
/// error, so an ordinary server's log gains nothing at each connect; XTDB
/// names itself in the answer (`PostgreSQL 16 (XTDB …)`).
pub(crate) const DETECT_SQL: &str = "SELECT version()";

/// Whether a `version()` answer is XTDB's.
pub(crate) fn names_xtdb(version: &str) -> bool {
    version.contains("(XTDB ")
}

/// The database a connection is bound to. XTDB has no
/// `has_database_privilege`, so the Postgres listing cannot run; it serves
/// one database per node, which is the one connected to.
pub(crate) const CURRENT_DATABASE_SQL: &str = "SELECT current_database()";

/// XTDB's own primary key, present on every row of every table.
pub(crate) const ID_COLUMN: &str = "_id";

/// When a version became, and stopped being, current in the database.
pub(crate) const SYSTEM_FROM: &str = "_system_from";
pub(crate) const SYSTEM_TO: &str = "_system_to";

/// The columns XTDB adds to every table. `SELECT *` does not return them;
/// `information_schema.columns` does.
const SYSTEM_COLUMNS: [&str; 4] = [SYSTEM_FROM, SYSTEM_TO, "_valid_from", "_valid_to"];

/// Whether `name` is one of XTDB's system columns.
pub(crate) fn is_system_column(name: &str) -> bool {
    SYSTEM_COLUMNS.contains(&name)
}

/// The table's own columns, numbered as `SELECT *` returns them.
pub(crate) fn without_system_columns(columns: Vec<ColumnInfo>) -> Vec<ColumnInfo> {
    columns
        .into_iter()
        .filter(|c| !is_system_column(&c.name))
        .zip(1u32..)
        .map(|(column, ordinal)| ColumnInfo { ordinal, ..column })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dbboard_core::{DatabaseAdapter, DbError, TableInfo};
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

    fn column(name: &str, ordinal: u32) -> ColumnInfo {
        ColumnInfo {
            name: name.to_string(),
            declared_type: Some("bigint".to_string()),
            nullable: false,
            primary_key: false,
            ordinal,
            default_value: None,
        }
    }

    #[test]
    fn the_four_period_columns_are_system_columns() {
        for name in ["_system_from", "_system_to", "_valid_from", "_valid_to"] {
            assert!(is_system_column(name), "{name}");
        }
        assert!(!is_system_column("_id"));
        assert!(!is_system_column("system_from"));
    }

    #[test]
    fn system_columns_are_dropped_and_the_rest_renumbered() {
        let columns = vec![
            column("_id", 1),
            column("_system_from", 2),
            column("_system_to", 3),
            column("_valid_from", 4),
            column("_valid_to", 5),
            column("n", 6),
            column("name", 7),
        ];
        let kept = without_system_columns(columns);
        let shape: Vec<(&str, u32)> = kept.iter().map(|c| (c.name.as_str(), c.ordinal)).collect();
        assert_eq!(shape, vec![("_id", 1), ("n", 2), ("name", 3)]);
    }

    /// An adapter that answered as XTDB, over a pool that never connects:
    /// port 1 refuses at once, so a test that gets past the checks sees a
    /// connection error rather than reaching a server someone else runs.
    fn xtdb_adapter() -> crate::PostgresAdapter {
        let options = PgConnectOptions::new().host("127.0.0.1").port(1);
        let pool = PgPoolOptions::new()
            .acquire_timeout(std::time::Duration::from_millis(500))
            .connect_lazy_with(options);
        crate::PostgresAdapter {
            pool: crate::PoolHandle::Static(pool.clone()),
            flavor: crate::FLAVOR_POSTGRES,
            xtdb: Some(crate::xtdb_history::XtdbHistory { pool }),
        }
    }

    fn plain_adapter() -> crate::PostgresAdapter {
        let mut adapter = xtdb_adapter();
        adapter.xtdb = None;
        adapter
    }

    /// Detection keeps the id the connection was saved with (ADR-0193).
    #[tokio::test]
    async fn an_xtdb_server_keeps_the_postgres_id() {
        assert_eq!(xtdb_adapter().id(), "postgres");
    }

    #[tokio::test]
    async fn xtdb_reports_history_and_none_of_what_it_lacks() {
        let caps = xtdb_adapter().capabilities();
        assert!(caps.has_history);
        assert!(caps.has_describe_table);
        assert!(caps.has_list_databases);
        assert!(!caps.has_foreign_keys);
        assert!(!caps.has_list_indexes);
        assert!(!caps.has_table_ddl);
        assert!(xtdb_adapter().history().is_some());

        let plain = plain_adapter().capabilities();
        assert!(!plain.has_history);
        assert!(plain.has_foreign_keys && plain.has_list_indexes && plain.has_table_ddl);
        assert!(plain_adapter().history().is_none());
    }

    /// The history names `_id` as the row key while the catalog still
    /// reports no primary key, so the row's history opens and editing
    /// stays off.
    #[tokio::test]
    async fn the_history_names_id_as_the_row_key_without_a_round_trip() {
        let adapter = xtdb_adapter();
        let table = TableInfo::qualified("public", "items");
        let key = adapter
            .history()
            .expect("history")
            .row_key(&table)
            .await
            .expect("row key");
        assert_eq!(key, Some(vec!["_id".to_string()]));
    }

    /// Asked anyway, keys and indexes are empty, without a round trip.
    #[tokio::test]
    async fn keys_and_indexes_are_empty_without_asking_the_server() {
        let table = TableInfo::qualified("public", "items");
        let adapter = xtdb_adapter();
        assert!(adapter
            .foreign_keys(&table)
            .await
            .expect("no keys")
            .is_empty());
        assert!(adapter
            .list_indexes(&table)
            .await
            .expect("no indexes")
            .is_empty());
        let err = adapter.table_ddl(&table).await.unwrap_err();
        assert!(matches!(err, DbError::Capability(_)), "{err}");
    }

    #[test]
    fn xtdb_reads_with_set_transaction_alone_and_without_a_cursor() {
        let style = crate::TxnStyle::of(crate::FLAVOR_POSTGRES, true);
        assert_eq!(style, crate::TxnStyle::Xtdb);
        assert_eq!(
            crate::read_only_preamble(style),
            vec!["SET TRANSACTION READ ONLY".to_string()]
        );
        assert!(!crate::caps_with_cursor(style));
    }

    /// The temporal clause passes the check on XTDB and only there: the
    /// XTDB adapter gets as far as connecting, the plain one refuses first.
    #[tokio::test]
    async fn a_temporal_query_is_checked_and_accepted_on_xtdb_only() {
        let sql = "SELECT _id FROM items FOR ALL SYSTEM_TIME";
        let err = xtdb_adapter().query_read_only(sql, 10).await.unwrap_err();
        assert!(matches!(err, DbError::Connection(_)), "{err}");

        let err = plain_adapter().query_read_only(sql, 10).await.unwrap_err();
        assert!(err.message().contains("read-only"), "{err}");
    }

    #[tokio::test]
    async fn a_write_with_a_temporal_clause_is_still_refused_on_xtdb() {
        let err = xtdb_adapter()
            .query_read_only("DELETE FROM items FOR ALL SYSTEM_TIME", 10)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Query(_)), "{err}");
        assert!(err.message().contains("read-only"), "{err}");
    }

    #[test]
    fn detection_asks_the_version_and_finds_xtdb_by_name() {
        assert_eq!(DETECT_SQL, "SELECT version()");
        assert!(names_xtdb("PostgreSQL 16 (XTDB 2.2.1)"));
        assert!(!names_xtdb(
            "PostgreSQL 17.11 on aarch64-apple-darwin, compiled by clang, 64-bit"
        ));
        assert!(!names_xtdb("PostgreSQL 16.4 (Ubuntu 16.4-1) xtdb_fork"));
    }
}
