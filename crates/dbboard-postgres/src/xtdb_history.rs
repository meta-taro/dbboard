//! XTDB's system time, read as history (ADR-0193).
//!
//! XTDB keeps every version of every row, stamped with the instant it
//! became current in the database (`_system_from`) and the instant it
//! stopped (`_system_to`, null while current). Like MariaDB's
//! system-versioned tables (ADR-0189), there are no authors or messages,
//! so the shapes of [`dbboard_core::history`] are filled from those
//! instants alone:
//!
//! - a **commit** is an instant at which a row of a table in `public`
//!   began or stopped being current. XTDB stamps a whole transaction with
//!   one system time, so one instant is one transaction. Its `hash` and
//!   `date` are both that instant as the server prints it, and its message
//!   names the tables that changed then.
//! - a **diff** between two instants is the versions current at one and
//!   not at the other, paired by `_id`, XTDB's primary key on every table.
//! - a **row's history** is one `_id`'s versions; **blame** is when each
//!   current row became current.
//!
//! Only system time is read. Valid time is left at XTDB's default, the
//! present, so each version is what the database believed was true now,
//! as of that instant.
//!
//! Every statement here is a `SELECT` built from catalog names and
//! validated instants, and runs inside the adapter's read-only
//! transaction, which XTDB enforces itself (`DML is not allowed in a READ
//! ONLY transaction`). It does not go through the read-only statement
//! check, whose parser does not know `FOR ALL SYSTEM_TIME`: nothing an
//! agent or a person typed reaches this module except an instant, and that
//! is refused unless it has the shape of a timestamp.

use async_trait::async_trait;
use dbboard_core::{
    value_literal, BlameEntry, Column, Commit, CommitDiff, DbError, DbResult, HistoryReader,
    QueryResult, ReadOnlyStatement, Row, RowChange, RowHistory, RowVersion, SqlDialect, TableInfo,
    Value, MAX_RESULT_ROWS,
};
use sqlx::PgPool;

use crate::xtdb::{is_system_column, ID_COLUMN, SYSTEM_FROM, SYSTEM_TO};
use crate::{run_read_only_txn, TxnStyle};

/// History is read for this schema's tables only: where unqualified
/// writes land on XTDB.
const SCHEMA: &str = "public";

/// The commit log reads every version of every table; past this many
/// tables, those last by name are left out rather than the read made
/// unbounded.
const MAX_TABLES: usize = 64;

/// Names the column that says which side of a diff a version is on.
const SIDE: &str = "__dbboard_side";
/// Names the column that carries an instant.
const AT: &str = "__dbboard_at";
/// Names the column that carries a table name in the log.
const TBL: &str = "__dbboard_tbl";

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn text_literal(text: &str) -> String {
    value_literal(&Value::Text(text.to_string()), SqlDialect::Postgres)
}

/// An instant as XTDB prints it — `2026-12-22 17:29:37.322999+00:00` — or
/// in ISO form with a `T` and a `Z`, as a `TIMESTAMP` literal. Anything
/// else is refused before it reaches SQL, so a Dolt hash or a typo is an
/// error on screen rather than an empty diff.
pub(crate) fn instant(text: &str) -> DbResult<String> {
    if is_instant(text) {
        Ok(format!("TIMESTAMP {}", text_literal(text)))
    } else {
        Err(DbError::Query(format!(
            "`{text}` is not a time this table's history can be read at"
        )))
    }
}

fn is_instant(text: &str) -> bool {
    let b = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| {
        b.get(range.clone())
            .is_some_and(|s| s.len() == range.len() && s.iter().all(u8::is_ascii_digit))
    };
    let at = |i: usize, c: u8| b.get(i) == Some(&c);
    let date_time = digits(0..4)
        && at(4, b'-')
        && digits(5..7)
        && at(7, b'-')
        && digits(8..10)
        && (at(10, b' ') || at(10, b'T'))
        && digits(11..13)
        && at(13, b':')
        && digits(14..16)
        && at(16, b':')
        && digits(17..19);
    if !date_time {
        return false;
    }
    let mut i = 19;
    if at(i, b'.') {
        let fraction = b[i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        if !(1..=9).contains(&fraction) {
            return false;
        }
        i += 1 + fraction;
    }
    let zone = &b[i..];
    zone.is_empty()
        || zone == b"Z"
        || (zone.len() == 6
            && matches!(zone[0], b'+' | b'-')
            && digits(i + 1..i + 3)
            && zone[3] == b':'
            && digits(i + 4..i + 6))
}

/// One table's own columns, without XTDB's system columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct XtdbTable {
    pub name: String,
    /// In table order, as `SELECT *` returns them.
    pub columns: Vec<Column>,
}

impl XtdbTable {
    fn ident(&self) -> String {
        format!("{}.{}", quote_ident(SCHEMA), quote_ident(&self.name))
    }

    fn select_list(&self) -> String {
        self.columns
            .iter()
            .map(|c| quote_ident(&c.name))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn id_index(&self) -> Option<usize> {
        self.columns.iter().position(|c| c.name == ID_COLUMN)
    }
}

/// A version current at `at`: begun by then and not yet ended.
fn alive_at(at: &str) -> String {
    let (from, to) = (quote_ident(SYSTEM_FROM), quote_ident(SYSTEM_TO));
    format!("({from} <= {at} AND ({to} IS NULL OR {to} > {at}))")
}

/// The tables of `public`, by name.
pub(crate) fn tables_sql() -> String {
    format!(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = {} AND table_type = 'BASE TABLE' \
         ORDER BY table_name LIMIT {MAX_TABLES}",
        text_literal(SCHEMA)
    )
}

/// One table's columns and types, in table order.
pub(crate) fn columns_sql(name: &str) -> String {
    format!(
        "SELECT column_name, data_type FROM information_schema.columns \
         WHERE table_schema = {} AND table_name = {} ORDER BY ordinal_position",
        text_literal(SCHEMA),
        text_literal(name),
    )
}

/// How many log rows to read for `limit` instants: an instant has at most
/// one row per table, so this many always covers the newest `limit`.
fn log_rows(tables: usize, limit: usize) -> usize {
    tables.saturating_mul(limit).min(MAX_RESULT_ROWS)
}

/// Every instant at which a row of `tables` began or stopped being
/// current, with the table it belongs to, newest first.
pub(crate) fn commit_log_sql(tables: &[XtdbTable], limit: usize) -> Option<String> {
    let (from, to) = (quote_ident(SYSTEM_FROM), quote_ident(SYSTEM_TO));
    let parts: Vec<String> = tables
        .iter()
        .flat_map(|t| {
            let (label, ident) = (text_literal(&t.name), t.ident());
            [
                format!("SELECT {from} AS {AT}, {label} AS {TBL} FROM {ident} FOR ALL SYSTEM_TIME"),
                format!(
                    "SELECT {to} AS {AT}, {label} AS {TBL} FROM {ident} FOR ALL SYSTEM_TIME \
                     WHERE {to} IS NOT NULL"
                ),
            ]
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    Some(format!(
        "SELECT DISTINCT {AT}, {TBL} FROM ({}) changes ORDER BY {AT} DESC, {TBL} LIMIT {}",
        parts.join(" UNION ALL "),
        log_rows(tables.len(), limit),
    ))
}

/// A key value as the text `CAST(_id AS TEXT)` produces. The adapter reads
/// every cell as text, so a key copied from a diff arrives as text; XTDB
/// does not coerce `'1'` to match an integer `_id`, so both sides are
/// compared as text.
fn key_text(value: &Value) -> DbResult<String> {
    match value {
        Value::Text(text) => Ok(text.clone()),
        Value::Integer(n) => Ok(n.to_string()),
        Value::Real(x) => Ok(x.to_string()),
        _ => Err(DbError::Query(
            "a row's history needs its `_id` as text or a number".to_string(),
        )),
    }
}

/// One row's versions, newest first, each with the instant it began.
pub(crate) fn row_history_sql(
    table: &XtdbTable,
    key: &[(String, Value)],
    limit: usize,
) -> DbResult<String> {
    let id = key
        .iter()
        .find(|(column, _)| column == ID_COLUMN)
        .map(|(_, value)| key_text(value))
        .transpose()?
        .ok_or_else(|| DbError::Query("a row's history on XTDB needs its `_id`".to_string()))?;
    Ok(format!(
        "SELECT {cols}, {from} AS {AT} FROM {ident} FOR ALL SYSTEM_TIME \
         WHERE CAST({id_col} AS TEXT) = {id} ORDER BY {from} DESC LIMIT {limit}",
        cols = table.select_list(),
        from = quote_ident(SYSTEM_FROM),
        ident = table.ident(),
        id_col = quote_ident(ID_COLUMN),
        id = text_literal(&id),
    ))
}

/// The versions current at exactly one of `from` and `to`, each marked 1
/// when it is the `from` side. A row unchanged between the two is current
/// at both and is not read at all.
pub(crate) fn diff_sql(table: &XtdbTable, from: &str, to: &str) -> DbResult<String> {
    let (at_from, at_to) = (alive_at(&instant(from)?), alive_at(&instant(to)?));
    Ok(format!(
        "SELECT {cols}, CASE WHEN {at_from} THEN 1 ELSE 0 END AS {SIDE} \
         FROM {ident} FOR ALL SYSTEM_TIME \
         WHERE ({at_from} AND NOT {at_to}) OR ({at_to} AND NOT {at_from})",
        cols = table.select_list(),
        ident = table.ident(),
    ))
}

/// When each current row became current, by `_id`.
pub(crate) fn blame_sql(table: &XtdbTable) -> String {
    format!(
        "SELECT {id}, {from} AS {AT} FROM {ident}",
        id = quote_ident(ID_COLUMN),
        from = quote_ident(SYSTEM_FROM),
        ident = table.ident(),
    )
}

fn text(row: &Row, index: usize) -> String {
    match row.get(index) {
        Some(Value::Text(t)) => t.clone(),
        Some(Value::Integer(i)) => i.to_string(),
        _ => String::new(),
    }
}

/// An instant as a commit: nothing but the time, and what changed then.
fn commit_at(at: String, message: String) -> Commit {
    Commit {
        hash: at.clone(),
        author: String::new(),
        email: String::new(),
        date: at,
        message,
    }
}

pub(crate) fn parse_tables(result: &QueryResult) -> Vec<String> {
    result.rows.iter().map(|row| text(row, 0)).collect()
}

/// A table from `columns_sql` output, its system columns left out.
pub(crate) fn parse_columns(name: &str, result: &QueryResult) -> XtdbTable {
    let columns = result
        .rows
        .iter()
        .map(|row| (text(row, 0), text(row, 1)))
        .filter(|(column, _)| !is_system_column(column))
        .map(|(name, declared)| Column {
            name,
            declared_type: Some(declared).filter(|t| !t.is_empty()),
        })
        .collect();
    XtdbTable {
        name: name.to_string(),
        columns,
    }
}

/// Fold `(instant, table)` rows, newest first, into one commit per
/// instant, keeping the newest `limit`.
pub(crate) fn parse_commit_log(result: &QueryResult, limit: usize) -> Vec<Commit> {
    let mut commits: Vec<Commit> = Vec::new();
    for row in &result.rows {
        let (at, table) = (text(row, 0), text(row, 1));
        if let Some(last) = commits.last_mut().filter(|last| last.hash == at) {
            last.message.push_str(", ");
            last.message.push_str(&table);
        } else if commits.len() == limit {
            break;
        } else {
            commits.push(commit_at(at, table));
        }
    }
    commits
}

/// Versions arrive newest first, the table's columns then the start time.
pub(crate) fn parse_row_history(table: &XtdbTable, result: &QueryResult) -> RowHistory {
    let width = table.columns.len();
    let versions = result
        .rows
        .iter()
        .map(|row| RowVersion {
            commit: commit_at(text(row, width), table.name.clone()),
            values: Row::new(row.values()[..width].to_vec()),
        })
        .collect();
    RowHistory {
        columns: table.columns.clone(),
        versions,
    }
}

/// Pair `diff_sql` output by `_id`. A table read without one cannot be
/// paired, so every version is an addition or a removal.
pub(crate) fn parse_diff(table: &XtdbTable, result: &QueryResult) -> CommitDiff {
    let width = table.columns.len();
    let id = table.id_index();
    let mut pairs: Vec<(Option<Row>, Option<Row>)> = Vec::new();
    for row in &result.rows {
        let values = Row::new(row.values()[..width].to_vec());
        let before = text(row, width) == "1";
        let found = id.and_then(|i| {
            pairs.iter().position(|(b, a)| {
                let other = if before { a } else { b };
                other.as_ref().is_some_and(|o| o.get(i) == values.get(i))
            })
        });
        match (found, before) {
            (Some(i), true) => pairs[i].0 = Some(values),
            (Some(i), false) => pairs[i].1 = Some(values),
            (None, true) => pairs.push((Some(values), None)),
            (None, false) => pairs.push((None, Some(values))),
        }
    }
    CommitDiff {
        columns: table.columns.clone(),
        changes: pairs
            .into_iter()
            .filter_map(|(before, after)| RowChange::between(before, after))
            .collect(),
    }
}

pub(crate) fn parse_blame(table: &XtdbTable, result: &QueryResult) -> Vec<BlameEntry> {
    result
        .rows
        .iter()
        .map(|row| BlameEntry {
            key: Row::new(row.values()[..1].to_vec()),
            commit: commit_at(text(row, 1), table.name.clone()),
        })
        .collect()
}

/// The [`HistoryReader`] for a connection that answered
/// [`crate::xtdb::DETECT_SQL`].
pub(crate) struct XtdbHistory {
    pub(crate) pool: PgPool,
}

impl XtdbHistory {
    async fn fetch(&self, sql: &str, max_rows: usize) -> DbResult<QueryResult> {
        run_read_only_txn(
            self.pool.clone(),
            TxnStyle::Xtdb,
            sql,
            max_rows,
            ReadOnlyStatement::Query,
        )
        .await
    }

    async fn describe(&self, name: &str) -> DbResult<XtdbTable> {
        let result = self.fetch(&columns_sql(name), MAX_RESULT_ROWS).await?;
        if result.rows.is_empty() {
            return Err(DbError::Query(format!(
                "relation \"{SCHEMA}.{name}\" does not exist"
            )));
        }
        Ok(parse_columns(name, &result))
    }

    /// The table `table` names. Only `public` is read for history.
    async fn table(&self, table: &TableInfo) -> DbResult<XtdbTable> {
        if table.schema.as_deref().is_some_and(|s| s != SCHEMA) {
            return Err(DbError::Capability(format!(
                "history is read for tables in `{SCHEMA}` only"
            )));
        }
        self.describe(&table.name).await
    }
}

#[async_trait]
impl HistoryReader for XtdbHistory {
    async fn commit_log(&self, limit: usize) -> DbResult<Vec<Commit>> {
        let limit = limit.min(MAX_RESULT_ROWS);
        let names = parse_tables(&self.fetch(&tables_sql(), MAX_TABLES).await?);
        let mut tables = Vec::with_capacity(names.len());
        for name in &names {
            tables.push(self.describe(name).await?);
        }
        let Some(sql) = commit_log_sql(&tables, limit) else {
            return Ok(Vec::new());
        };
        let rows = self.fetch(&sql, log_rows(tables.len(), limit)).await?;
        Ok(parse_commit_log(&rows, limit))
    }

    async fn row_history(
        &self,
        table: &TableInfo,
        key: &[(String, Value)],
        limit: usize,
    ) -> DbResult<RowHistory> {
        let limit = limit.min(MAX_RESULT_ROWS);
        let table = self.table(table).await?;
        let result = self
            .fetch(&row_history_sql(&table, key, limit)?, limit)
            .await?;
        Ok(parse_row_history(&table, &result))
    }

    async fn diff(&self, table: &TableInfo, from: &str, to: &str) -> DbResult<CommitDiff> {
        let table = self.table(table).await?;
        let result = self
            .fetch(&diff_sql(&table, from, to)?, MAX_RESULT_ROWS)
            .await?;
        Ok(parse_diff(&table, &result))
    }

    async fn blame(&self, table: &TableInfo) -> DbResult<Vec<BlameEntry>> {
        let table = self.table(table).await?;
        let result = self.fetch(&blame_sql(&table), MAX_RESULT_ROWS).await?;
        Ok(parse_blame(&table, &result))
    }

    /// `_id`, which every XTDB row carries and the catalog does not call a
    /// key (ADR-0193). Named here rather than as the primary key so that
    /// asking a row's history does not also turn on in-place editing.
    async fn row_key(&self, _table: &TableInfo) -> DbResult<Option<Vec<String>>> {
        Ok(Some(vec![ID_COLUMN.to_string()]))
    }
}

#[cfg(test)]
#[path = "xtdb_history_tests.rs"]
mod tests;
