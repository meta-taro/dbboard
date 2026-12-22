//! The fixtures are what XTDB 2.2.1 returned for a fictional `items`
//! table, reduced to text the way the adapter's cell decoder reduces cells.

use dbboard_core::ChangeKind;

use super::*;

fn result(rows: &[&[Option<&str>]]) -> QueryResult {
    QueryResult {
        rows: rows
            .iter()
            .map(|cells| {
                Row::new(
                    cells
                        .iter()
                        .map(|c| c.map_or(Value::Null, |t| Value::Text(t.to_string())))
                        .collect(),
                )
            })
            .collect(),
        ..QueryResult::empty()
    }
}

fn col(name: &str) -> Column {
    Column {
        name: name.to_string(),
        declared_type: None,
    }
}

fn items() -> XtdbTable {
    XtdbTable {
        name: "items".to_string(),
        columns: vec![col("_id"), col("qty"), col("note")],
    }
}

fn texts(values: &[&str]) -> Row {
    Row::new(
        values
            .iter()
            .map(|v| Value::Text((*v).to_string()))
            .collect(),
    )
}

const T1: &str = "2026-12-22 17:29:37.312367+00:00";
const T2: &str = "2026-12-22 17:29:37.322999+00:00";
const T3: &str = "2026-12-22 17:29:37.355587+00:00";

#[test]
fn an_instant_in_the_servers_own_form_or_iso_form_is_accepted() {
    for text in [
        T1,
        "2026-12-22 17:29:37+00:00",
        "2026-12-22T17:29:37.312367Z",
        "2026-12-22 17:29:37.123456789-05:30",
        "2026-12-22 17:29:37",
    ] {
        assert_eq!(
            instant(text).expect(text),
            format!("TIMESTAMP '{text}'"),
            "{text}"
        );
    }
}

#[test]
fn anything_else_is_not_an_instant() {
    for text in [
        "",
        "HEAD",
        "8f2e1c0d9b7a",
        "2026-12-22",
        "2026-12-22 17:29:37.",
        "2026-12-22 17:29:37.1234567890",
        "2026-12-22 17:29:37+0000",
        "2026-12-22 17:29:37+00:00'; DELETE FROM items; --",
        "2026-12-22 17:29:37 UTC",
    ] {
        assert!(instant(text).is_err(), "{text}");
    }
}

#[test]
fn tables_are_read_from_public_by_name() {
    let sql = tables_sql();
    assert!(sql.contains("table_schema = 'public'"));
    assert!(sql.contains("table_type = 'BASE TABLE'"));
    assert!(sql.contains("ORDER BY table_name LIMIT 64"));
}

#[test]
fn a_tables_columns_are_read_with_its_name_quoted_as_a_literal() {
    let sql = columns_sql("it's");
    assert!(sql.contains("table_name = 'it''s'"), "{sql}");
    assert!(sql.contains("ORDER BY ordinal_position"));
}

#[test]
fn the_system_columns_are_left_out_of_a_table() {
    let rows = result(&[
        &[Some("_id"), Some("bigint")],
        &[Some("_system_from"), Some("timestamp with time zone")],
        &[Some("_system_to"), Some("timestamp with time zone")],
        &[Some("_valid_from"), Some("timestamp with time zone")],
        &[Some("_valid_to"), Some("timestamp with time zone")],
        &[Some("qty"), Some("bigint")],
    ]);
    let table = parse_columns("items", &rows);
    let names: Vec<&str> = table.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["_id", "qty"]);
    assert_eq!(table.columns[1].declared_type.as_deref(), Some("bigint"));
}

#[test]
fn the_log_reads_every_start_and_every_past_end_of_each_table() {
    let other = XtdbTable {
        name: "orders".to_string(),
        columns: vec![col("_id")],
    };
    let sql = commit_log_sql(&[items(), other], 10).expect("tables");
    assert!(sql.contains(
        "SELECT \"_system_from\" AS __dbboard_at, 'items' AS __dbboard_tbl \
         FROM \"public\".\"items\" FOR ALL SYSTEM_TIME"
    ));
    assert!(sql.contains("WHERE \"_system_to\" IS NOT NULL"));
    assert!(sql.contains("FROM \"public\".\"orders\" FOR ALL SYSTEM_TIME"));
    assert_eq!(sql.matches(" UNION ALL ").count(), 3);
    // Two tables, ten instants: at most one row per table per instant.
    assert!(sql.ends_with("ORDER BY __dbboard_at DESC, __dbboard_tbl LIMIT 20"));
}

#[test]
fn a_database_with_no_tables_has_no_log_to_read() {
    assert!(commit_log_sql(&[], 10).is_none());
}

#[test]
fn the_log_is_one_commit_per_instant_naming_its_tables() {
    let rows = result(&[
        &[Some(T3), Some("items")],
        &[Some(T2), Some("items")],
        &[Some(T2), Some("orders")],
        &[Some(T1), Some("items")],
    ]);
    let log = parse_commit_log(&rows, 10);
    assert_eq!(log.len(), 3);
    assert_eq!(log[1].hash, T2);
    assert_eq!(log[1].date, T2);
    assert_eq!(log[1].message, "items, orders");
    assert!(log[1].author.is_empty());
}

#[test]
fn the_log_stops_at_its_limit() {
    let rows = result(&[
        &[Some(T3), Some("items")],
        &[Some(T2), Some("items")],
        &[Some(T1), Some("items")],
    ]);
    let log = parse_commit_log(&rows, 2);
    let hashes: Vec<&str> = log.iter().map(|c| c.hash.as_str()).collect();
    assert_eq!(hashes, vec![T3, T2]);
}

#[test]
fn a_rows_history_compares_its_id_as_text() {
    let key = [("_id".to_string(), Value::Integer(7))];
    let sql = row_history_sql(&items(), &key, 50).expect("keyed");
    assert!(sql.contains("FOR ALL SYSTEM_TIME"));
    assert!(sql.contains("WHERE CAST(\"_id\" AS TEXT) = '7'"));
    assert!(sql.ends_with("ORDER BY \"_system_from\" DESC LIMIT 50"));

    let key = [("_id".to_string(), Value::Text("o'k".into()))];
    let sql = row_history_sql(&items(), &key, 50).expect("keyed");
    assert!(sql.contains("= 'o''k'"), "{sql}");
}

#[test]
fn a_rows_history_needs_its_id() {
    assert!(row_history_sql(&items(), &[], 50).is_err());
    let key = [("qty".to_string(), Value::Integer(1))];
    assert!(row_history_sql(&items(), &key, 50).is_err());
    let key = [("_id".to_string(), Value::Null)];
    assert!(row_history_sql(&items(), &key, 50).is_err());
}

#[test]
fn a_diff_reads_only_the_versions_current_at_one_side() {
    let sql = diff_sql(&items(), T1, T2).expect("instants");
    let at = |t: &str| {
        format!(
            "(\"_system_from\" <= TIMESTAMP '{t}' AND \
             (\"_system_to\" IS NULL OR \"_system_to\" > TIMESTAMP '{t}'))"
        )
    };
    assert!(sql.starts_with("SELECT \"_id\", \"qty\", \"note\", CASE WHEN"));
    assert!(sql.contains(&format!("CASE WHEN {} THEN 1 ELSE 0 END", at(T1))));
    assert!(sql.contains(&format!("({} AND NOT {})", at(T1), at(T2))));
    assert!(sql.contains(&format!("({} AND NOT {})", at(T2), at(T1))));
}

#[test]
fn a_diff_refuses_what_is_not_an_instant() {
    assert!(diff_sql(&items(), "HEAD", T2).is_err());
    assert!(diff_sql(&items(), T1, "abc123").is_err());
}

#[test]
fn a_diff_pairs_versions_by_id() {
    let rows = result(&[
        &[Some("2"), Some("20"), None, Some("1")],
        &[Some("1"), Some("11"), None, Some("0")],
        &[Some("1"), Some("10"), None, Some("1")],
        &[Some("3"), Some("30"), Some("new"), Some("0")],
    ]);
    let diff = parse_diff(&items(), &rows);
    assert_eq!(diff.columns.len(), 3);
    let kinds: Vec<ChangeKind> = diff.changes.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        vec![ChangeKind::Removed, ChangeKind::Modified, ChangeKind::Added]
    );
    let modified = &diff.changes[1];
    assert_eq!(modified.changed_columns, vec![1]);
    assert_eq!(
        modified.before.as_ref().and_then(|r| r.get(1)),
        Some(&Value::Text("10".into()))
    );
}

#[test]
fn blame_reads_when_each_current_row_began() {
    assert_eq!(
        blame_sql(&items()),
        "SELECT \"_id\", \"_system_from\" AS __dbboard_at FROM \"public\".\"items\""
    );
    let rows = result(&[&[Some("1"), Some(T2)], &[Some("3"), Some(T3)]]);
    let blame = parse_blame(&items(), &rows);
    assert_eq!(blame.len(), 2);
    assert_eq!(blame[0].key, texts(&["1"]));
    assert_eq!(blame[0].commit.hash, T2);
    assert_eq!(blame[1].commit.message, "items");
}

#[test]
fn a_rows_versions_carry_their_start_as_the_commit() {
    let rows = result(&[
        &[Some("1"), Some("11"), None, Some(T2)],
        &[Some("1"), Some("10"), None, Some(T1)],
    ]);
    let history = parse_row_history(&items(), &rows);
    assert_eq!(history.versions.len(), 2);
    assert_eq!(history.versions[0].commit.hash, T2);
    assert_eq!(history.versions[0].values.len(), 3);
    assert_eq!(
        history.versions[1].values.get(1),
        Some(&Value::Text("10".into()))
    );
}

#[test]
fn identifiers_are_quoted_with_embedded_quotes_doubled() {
    assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
}
