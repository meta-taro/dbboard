//! Live test of the history views against MariaDB system-versioned tables
//! (ADR-0189).
//!
//! Self-skips unless `DBBOARD_MARIADB_URL` is set. Point it at a throwaway
//! database on MariaDB 10.3 or later: the test creates a versioned table,
//! changes it three times, reads the history back through the adapter's
//! read-only path, and drops the table.
//!
//! ```sh
//! DBBOARD_MARIADB_URL='mysql://root@127.0.0.1:13307/shop?ssl-mode=disabled' \
//!   cargo test -p dbboard-mysql --test mariadb_history
//! ```

use dbboard_core::{ChangeKind, DatabaseAdapter, DbError, TableInfo, Value};
use dbboard_mysql::{MySqlAdapter, MySqlConfig};

fn url() -> Option<String> {
    std::env::var("DBBOARD_MARIADB_URL").ok()
}

async fn run(adapter: &MySqlAdapter, sql: &str) {
    adapter
        .execute(sql)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// MariaDB stamps versions to the microsecond; a pause keeps two changes
/// from landing on one instant on a fast machine.
async fn tick() {
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
}

#[tokio::test]
async fn system_versioned_history_reads_back_what_changed() {
    let Some(url) = url() else {
        eprintln!("skipping: DBBOARD_MARIADB_URL not set");
        return;
    };
    let name = format!("history_it_{}", std::process::id());
    let plain = format!("plain_it_{}", std::process::id());
    {
        // The table has to exist before connecting: detection runs once.
        let setup = MySqlAdapter::connect(MySqlConfig { url: url.clone() })
            .await
            .expect("connect");
        run(&setup, &format!("CREATE TABLE `{name}` (id INT PRIMARY KEY, qty INT, note VARCHAR(20)) WITH SYSTEM VERSIONING")).await;
        run(
            &setup,
            &format!("CREATE TABLE `{plain}` (id INT PRIMARY KEY)"),
        )
        .await;
        run(
            &setup,
            &format!("INSERT INTO `{name}` VALUES (1, 3, 'a'), (2, 5, 'b')"),
        )
        .await;
        tick().await;
        run(&setup, &format!("UPDATE `{name}` SET qty = 2 WHERE id = 1")).await;
        tick().await;
        run(&setup, &format!("DELETE FROM `{name}` WHERE id = 2")).await;
    }

    let adapter = MySqlAdapter::connect(MySqlConfig { url: url.clone() })
        .await
        .expect("connect");
    let outcome = check(&adapter, &name, &plain).await;
    run(&adapter, &format!("DROP TABLE `{name}`")).await;
    run(&adapter, &format!("DROP TABLE `{plain}`")).await;
    outcome.unwrap_or_else(|e| panic!("{e}"));
}

async fn check(adapter: &MySqlAdapter, name: &str, plain: &str) -> Result<(), String> {
    assert!(
        adapter.capabilities().has_history,
        "versioned tables were not detected"
    );
    // A versioned table is a table to browse, not only to read history of:
    // the sidebar lists it beside the plain one.
    let listed = adapter.list_tables().await.map_err(|e| e.to_string())?;
    for wanted in [name, plain] {
        assert!(
            listed.iter().any(|t| t.name == wanted),
            "{wanted} is missing from the table list: {listed:?}"
        );
    }

    let history = adapter.history().expect("a history reader");
    let table = TableInfo {
        schema: None,
        name: name.to_string(),
    };

    // MariaDB adds the period's end to a versioned table's primary key, so
    // the catalog says `(id, row_end)`. A row is named by `id` alone.
    let declared = adapter
        .describe_table(&table)
        .await
        .map_err(|e| e.to_string())?
        .primary_key;
    assert_eq!(declared, ["id", "row_end"], "what the catalog declares");
    let key = history.row_key(&table).await.map_err(|e| e.to_string())?;
    assert_eq!(key, Some(vec!["id".to_string()]));

    let log = history.commit_log(50).await.map_err(|e| e.to_string())?;
    let ours: Vec<_> = log.iter().filter(|c| c.message.contains(name)).collect();
    assert_eq!(ours.len(), 3, "insert, update, delete: {log:?}");
    let (deleted, updated, seeded) = (&ours[0].hash, &ours[1].hash, &ours[2].hash);

    let diff = history
        .diff(&table, seeded, updated)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(diff.changes.len(), 1, "{diff:?}");
    assert_eq!(diff.changes[0].kind, ChangeKind::Modified);
    assert_eq!(diff.changes[0].changed_columns, [1]);

    let diff = history
        .diff(&table, updated, deleted)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(diff.changes.len(), 1, "{diff:?}");
    assert_eq!(diff.changes[0].kind, ChangeKind::Removed);

    let row = history
        .row_history(&table, &[("id".to_string(), Value::Integer(1))], 10)
        .await
        .map_err(|e| e.to_string())?;
    assert_eq!(row.columns.len(), 3, "period columns are left out");
    assert_eq!(row.versions.len(), 2);
    assert_eq!(&row.versions[0].commit.hash, updated);

    let blame = history.blame(&table).await.map_err(|e| e.to_string())?;
    assert_eq!(blame.len(), 1, "only row 1 is current");
    assert_eq!(&blame[0].commit.hash, updated);

    let refused = history
        .blame(&TableInfo {
            schema: None,
            name: plain.to_string(),
        })
        .await;
    assert!(
        matches!(&refused, Err(DbError::Capability(m)) if m.contains("keeps only its latest value")),
        "{refused:?}"
    );
    Ok(())
}
