//! Live test against an XTDB 2 node over its PostgreSQL wire (ADR-0193).
//!
//! Network-bound, so it self-skips unless `DBBOARD_XTDB_URL` is set, for
//! example `postgres://xtdb@127.0.0.1:5432/xtdb?sslmode=disable`. Each run
//! writes to tables named after its process id, so it can share a node
//! with other work; XTDB has no `DROP TABLE`, so they are left behind.

use dbboard_core::{ChangeKind, DatabaseAdapter, DbError, TableInfo, Value};
use dbboard_postgres::{PostgresAdapter, PostgresConfig};

async fn connect() -> Option<PostgresAdapter> {
    let url = std::env::var("DBBOARD_XTDB_URL").ok()?;
    Some(
        PostgresAdapter::connect(PostgresConfig { url })
            .await
            .expect("connect"),
    )
}

fn text(v: &str) -> Value {
    Value::Text(v.to_string())
}

async fn run(adapter: &PostgresAdapter, sql: &str) {
    adapter
        .query(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The table, written in four transactions: two rows added, one changed,
/// one removed, one more added.
async fn write_history(adapter: &PostgresAdapter, table: &str) {
    run(
        adapter,
        &format!("INSERT INTO {table} (_id, name, n) VALUES (1, 'one', 10), (2, 'two', 20)"),
    )
    .await;
    run(adapter, &format!("UPDATE {table} SET n = 11 WHERE _id = 1")).await;
    run(adapter, &format!("DELETE FROM {table} WHERE _id = 2")).await;
    run(
        adapter,
        &format!("INSERT INTO {table} (_id, name, n) VALUES (3, 'three', 30)"),
    )
    .await;
}

#[tokio::test]
async fn an_xtdb_node_is_recognised_and_browsed_without_errors() {
    let Some(adapter) = connect().await else {
        eprintln!("skipping: DBBOARD_XTDB_URL not set");
        return;
    };
    let table = format!("dbboard_xtdb_browse_{}", std::process::id());
    write_history(&adapter, &table).await;

    assert_eq!(adapter.id(), "postgres");
    let caps = adapter.capabilities();
    assert!(caps.has_history, "XTDB is recognised");
    assert!(!caps.has_foreign_keys && !caps.has_list_indexes && !caps.has_table_ddl);

    let info = TableInfo::qualified("public", &table);
    assert!(adapter
        .list_tables()
        .await
        .expect("list_tables")
        .contains(&info));
    assert_eq!(
        adapter.list_databases().await.expect("databases"),
        vec!["xtdb".to_string()]
    );

    let schema = adapter.describe_table(&info).await.expect("describe");
    let names: Vec<&str> = schema.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["_id", "n", "name"], "no system columns");
    let ordinals: Vec<u32> = schema.columns.iter().map(|c| c.ordinal).collect();
    assert_eq!(ordinals, vec![1, 2, 3]);

    assert!(adapter.foreign_keys(&info).await.expect("keys").is_empty());
    assert!(adapter
        .list_indexes(&info)
        .await
        .expect("indexes")
        .is_empty());
    assert!(matches!(
        adapter.table_ddl(&info).await,
        Err(DbError::Capability(_))
    ));
}

#[tokio::test]
async fn an_agent_reads_xtdb_including_its_past() {
    let Some(adapter) = connect().await else {
        eprintln!("skipping: DBBOARD_XTDB_URL not set");
        return;
    };
    let table = format!("dbboard_xtdb_agent_{}", std::process::id());
    write_history(&adapter, &table).await;

    let now = adapter
        .query_read_only(&format!("SELECT _id, n FROM {table} ORDER BY _id"), 100)
        .await
        .expect("read-only read");
    assert_eq!(now.rows.len(), 2);

    let past = adapter
        .query_read_only(
            &format!("SELECT _id, n FROM {table} FOR ALL SYSTEM_TIME ORDER BY _id, n"),
            100,
        )
        .await
        .expect("a temporal read passes the check");
    assert_eq!(past.rows.len(), 4, "every version");

    let capped = adapter
        .query_read_only(&format!("SELECT _id FROM {table} FOR ALL VALID_TIME"), 1)
        .await
        .expect("capped read");
    assert_eq!(capped.rows.len(), 1, "the row cap holds without a cursor");

    for write in [
        format!("INSERT INTO {table} (_id, name, n) VALUES (9, 'nine', 90)"),
        format!("DELETE FROM {table} FOR ALL SYSTEM_TIME WHERE _id = 1"),
    ] {
        let err = adapter.query_read_only(&write, 10).await.unwrap_err();
        assert!(err.message().contains("read-only"), "{write}: {err}");
    }
    let after = adapter
        .query(&format!("SELECT _id FROM {table} WHERE _id = 9"))
        .await
        .expect("read back");
    assert!(after.rows.is_empty(), "nothing was written");
}

#[tokio::test]
async fn xtdb_history_fills_the_commits_tab() {
    let Some(adapter) = connect().await else {
        eprintln!("skipping: DBBOARD_XTDB_URL not set");
        return;
    };
    let table = format!("dbboard_xtdb_history_{}", std::process::id());
    write_history(&adapter, &table).await;
    let history = adapter.history().expect("XTDB keeps history");
    let info = TableInfo::qualified("public", &table);

    // This table's four transactions, newest first; other tables on a
    // shared node may have commits in between.
    let ours: Vec<String> = history
        .commit_log(500)
        .await
        .expect("log")
        .into_iter()
        .filter(|c| c.message.split(", ").any(|t| t == table))
        .map(|c| c.hash)
        .collect();
    assert_eq!(ours.len(), 4, "{ours:?}");
    let (last, removed, changed, first) = (&ours[0], &ours[1], &ours[2], &ours[3]);

    let diff = history.diff(&info, first, last).await.expect("diff");
    let mut kinds: Vec<(ChangeKind, Value)> = diff
        .changes
        .iter()
        .map(|c| {
            let row = c.after.as_ref().or(c.before.as_ref()).expect("a side");
            (c.kind, row.get(0).cloned().expect("_id"))
        })
        .collect();
    kinds.sort_by_key(|(_, id)| id.to_string());
    assert_eq!(
        kinds,
        vec![
            (ChangeKind::Modified, text("1")),
            (ChangeKind::Removed, text("2")),
            (ChangeKind::Added, text("3")),
        ]
    );

    let one_step = history.diff(&info, changed, removed).await.expect("diff");
    assert_eq!(one_step.changes.len(), 1);
    assert_eq!(one_step.changes[0].kind, ChangeKind::Removed);

    let key = history.row_key(&info).await.expect("row key");
    assert_eq!(key, Some(vec!["_id".to_string()]));

    let versions = history
        .row_history(&info, &[("_id".to_string(), text("1"))], 10)
        .await
        .expect("row history");
    let n: Vec<Option<&Value>> = versions.versions.iter().map(|v| v.values.get(1)).collect();
    assert_eq!(n, vec![Some(&text("11")), Some(&text("10"))]);
    assert_eq!(&versions.versions[0].commit.hash, changed);
    assert_eq!(&versions.versions[1].commit.hash, first);

    let mut blame = history.blame(&info).await.expect("blame");
    blame.sort_by_key(|b| b.key.get(0).map(ToString::to_string));
    let blamed: Vec<(Option<&Value>, &str)> = blame
        .iter()
        .map(|b| (b.key.get(0), b.commit.hash.as_str()))
        .collect();
    assert_eq!(
        blamed,
        vec![
            (Some(&text("1")), changed.as_str()),
            (Some(&text("3")), last.as_str())
        ]
    );

    assert!(history.diff(&info, "HEAD", last).await.is_err());
}
