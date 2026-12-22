//! The fixtures are what MariaDB 11.4 returned for a fictional `items`
//! table, reduced to text the way the adapter's cell decoder reduces cells.

use dbboard_core::ChangeKind;

use super::*;

fn result(columns: &[&str], rows: &[&[Option<&str>]]) -> QueryResult {
    QueryResult {
        columns: columns
            .iter()
            .map(|name| Column {
                name: (*name).to_string(),
                declared_type: None,
            })
            .collect(),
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

fn items() -> VersionedTable {
    VersionedTable {
        schema: Some("shop".to_string()),
        name: "items".to_string(),
        start: "row_start".to_string(),
        end: "row_end".to_string(),
        columns: vec![col("id"), col("qty"), col("note")],
        key: vec!["id".to_string()],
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

const T1: &str = "2026-12-23 00:19:07.035351";
const T2: &str = "2026-12-23 00:19:07.137405";

#[test]
fn an_instant_is_accepted_only_in_the_shape_the_server_prints() {
    assert_eq!(instant(T1).unwrap(), format!("'{T1}'"));
    assert_eq!(
        instant("2026-12-23 00:19:07").unwrap(),
        "'2026-12-23 00:19:07'"
    );
    for bad in [
        "l0mvhl7v0kcku6bvtc4c1hp6opsvukf3",
        "2026-12-23",
        "2026-12-23 00:19:07.",
        "2026-12-23 00:19:07.1234567",
        "2026-12-23 00:19:07' OR '1",
        "",
    ] {
        assert!(instant(bad).is_err(), "{bad} was accepted");
    }
}

#[test]
fn implicit_period_columns_default_to_marias_names() {
    let found = parse_tables(&result(
        &[
            "TABLE_SCHEMA",
            "TABLE_NAME",
            "START_COLUMN_NAME",
            "END_COLUMN_NAME",
        ],
        &[
            &[Some("shop"), Some("items"), None, None],
            &[Some("shop"), Some("expl"), Some("s"), Some("e")],
        ],
    ));
    assert_eq!(
        found,
        [
            (
                Some("shop".into()),
                "items".into(),
                "row_start".into(),
                "row_end".into()
            ),
            (Some("shop".into()), "expl".into(), "s".into(), "e".into()),
        ]
    );
}

#[test]
fn period_columns_are_left_out_and_the_key_is_kept_in_key_order() {
    let table = VersionedTable {
        start: "s".into(),
        end: "e".into(),
        columns: Vec::new(),
        key: Vec::new(),
        ..items()
    };
    let described = with_columns(
        table,
        &result(
            &["COLUMN_NAME", "COLUMN_TYPE", "ORDINAL_POSITION"],
            &[
                &[Some("b"), Some("int(11)"), Some("2")],
                &[Some("a"), Some("int(11)"), Some("1")],
                &[Some("v"), Some("text"), None],
                &[Some("s"), Some("timestamp(6)"), None],
                &[Some("e"), Some("timestamp(6)"), None],
            ],
        ),
    );
    let names: Vec<_> = described.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["b", "a", "v"]);
    assert_eq!(described.key, ["a", "b"]);
}

#[test]
fn the_commit_log_reads_starts_and_past_ends_of_every_table() {
    let sql = commit_log_sql(&[items()], 20).expect("one table");
    assert_eq!(
        sql,
        "SELECT CAST(at AS CHAR) AS at, GROUP_CONCAT(DISTINCT tbl ORDER BY tbl SEPARATOR ', ') \
         AS tables FROM (SELECT `row_start` AS at, 'items' AS tbl FROM `shop`.`items` \
         FOR SYSTEM_TIME ALL UNION ALL SELECT `row_end` AS at, 'items' AS tbl FROM \
         `shop`.`items` FOR SYSTEM_TIME ALL WHERE `row_end` <= NOW(6)) changes \
         GROUP BY at ORDER BY at DESC LIMIT 20"
    );
    assert!(commit_log_sql(&[], 20).is_none());
}

#[test]
fn a_commit_is_an_instant_named_by_the_tables_that_changed() {
    let log = parse_commit_log(&result(
        &["at", "tables"],
        &[&[Some(T2), Some("expl, items")]],
    ));
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].hash, T2);
    assert_eq!(log[0].date, T2);
    assert_eq!(log[0].message, "expl, items");
    assert!(log[0].author.is_empty());
}

#[test]
fn a_diff_reads_only_versions_current_at_one_side() {
    let sql = diff_sql(&items(), T1, T2).expect("builds");
    let at = |t: &str| format!("(`row_start` <= '{t}' AND `row_end` > '{t}')");
    assert_eq!(
        sql,
        format!(
            "SELECT `id`, `qty`, `note`, {f} AS __dbboard_side FROM `shop`.`items` \
             FOR SYSTEM_TIME ALL WHERE ({f} AND NOT {t}) OR ({t} AND NOT {f})",
            f = at(T1),
            t = at(T2),
        )
    );
    assert!(diff_sql(&items(), "HEAD~1", T2).is_err());
}

#[test]
fn diff_versions_pair_by_key_into_changes() {
    let diff = parse_diff(
        &items(),
        &result(
            &["id", "qty", "note", SIDE],
            &[
                &[Some("1"), Some("3"), Some("a"), Some("1")],
                &[Some("2"), Some("5"), Some("b"), Some("1")],
                &[Some("1"), Some("2"), Some("a"), Some("0")],
                &[Some("3"), Some("1"), Some("c"), Some("0")],
            ],
        ),
    );
    let kinds: Vec<_> = diff.changes.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [ChangeKind::Modified, ChangeKind::Removed, ChangeKind::Added]
    );
    assert_eq!(diff.changes[0].changed_columns, [1]);
    assert_eq!(diff.changes[0].after, Some(texts(&["1", "2", "a"])));
}

#[test]
fn without_a_key_a_change_is_a_removal_and_an_addition() {
    let keyless = VersionedTable {
        key: Vec::new(),
        ..items()
    };
    let diff = parse_diff(
        &keyless,
        &result(
            &["id", "qty", "note", SIDE],
            &[
                &[Some("1"), Some("3"), Some("a"), Some("1")],
                &[Some("1"), Some("2"), Some("a"), Some("0")],
            ],
        ),
    );
    let kinds: Vec<_> = diff.changes.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [ChangeKind::Removed, ChangeKind::Added]);
}

#[test]
fn a_rows_history_is_its_versions_newest_first() {
    let sql = row_history_sql(&items(), &[("id".to_string(), Value::Integer(1))], 50).unwrap();
    assert_eq!(
        sql,
        "SELECT `id`, `qty`, `note`, CAST(`row_start` AS CHAR) AS __dbboard_start \
         FROM `shop`.`items` FOR SYSTEM_TIME ALL WHERE `id` = 1 \
         ORDER BY `row_start` DESC LIMIT 50"
    );
    assert!(row_history_sql(&items(), &[], 50).is_err());

    let history = parse_row_history(
        &items(),
        &result(
            &["id", "qty", "note", START],
            &[
                &[Some("1"), Some("2"), Some("a"), Some(T2)],
                &[Some("1"), Some("3"), Some("a"), Some(T1)],
            ],
        ),
    );
    assert_eq!(history.columns.len(), 3);
    assert_eq!(history.versions.len(), 2);
    assert_eq!(history.versions[0].commit.hash, T2);
    assert_eq!(history.versions[1].values, texts(&["1", "3", "a"]));
}

#[test]
fn blame_needs_a_key_and_names_when_each_row_became_current() {
    assert_eq!(
        blame_sql(&items()).unwrap(),
        "SELECT `id`, CAST(`row_start` AS CHAR) AS __dbboard_start FROM `shop`.`items`"
    );
    let keyless = VersionedTable {
        key: Vec::new(),
        ..items()
    };
    assert!(matches!(blame_sql(&keyless), Err(DbError::Schema(_))));

    let blamed = parse_blame(&items(), &result(&["id", START], &[&[Some("3"), Some(T2)]]));
    assert_eq!(blamed[0].key, texts(&["3"]));
    assert_eq!(blamed[0].commit.date, T2);
}

#[test]
fn identifiers_are_quoted_against_injection() {
    let odd = VersionedTable {
        name: "we`ird".to_string(),
        ..items()
    };
    assert!(blame_sql(&odd).unwrap().contains("`shop`.`we``ird`"));
    assert!(
        columns_sql(Some("sh'op"), "x").contains("TABLE_SCHEMA = 'sh\\'op'")
            || columns_sql(Some("sh'op"), "x").contains("TABLE_SCHEMA = 'sh''op'")
    );
}

#[test]
fn an_older_server_is_asked_without_the_periods_table() {
    assert!(tables_sql(true).contains("information_schema.PERIODS"));
    let old = tables_sql(false);
    assert!(!old.contains("PERIODS"));
    assert!(old.contains("SELECT t.TABLE_SCHEMA, t.TABLE_NAME, NULL, NULL"));
}
