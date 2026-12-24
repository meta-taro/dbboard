//! MariaDB system-versioned tables, read as history (ADR-0189).
//!
//! A table created `WITH SYSTEM VERSIONING` keeps every past version of
//! each row, stamped with the time it became current (`ROW START`) and the
//! time it stopped being current (`ROW END`). There are no commits, authors
//! or messages, so the shapes of [`dbboard_core::history`] are filled from
//! those times alone:
//!
//! - a **commit** is one instant at which a row of a versioned table began
//!   or stopped being current. Its `hash` and `date` are both that instant,
//!   printed by the server, and its message names the tables that changed
//!   then. MariaDB stamps each statement, not each transaction, so two
//!   statements of one transaction show as two instants.
//! - a **diff** between two instants is the rows current at one and not at
//!   the other, matched by primary key.
//! - **blame** is when each current row became current.
//!
//! Every statement here is a `SELECT`. History is never changed: MariaDB
//! itself refuses to rewrite it outside `DELETE HISTORY`, which this module
//! does not issue.

use std::sync::atomic::AtomicU8;
use std::sync::Arc;

use async_trait::async_trait;
use dbboard_core::{
    value_literal, BlameEntry, Column, Commit, CommitDiff, DbError, DbResult, HistoryReader,
    QueryResult, ReadOnlyStatement, Row, RowChange, RowHistory, RowVersion, SqlDialect, TableInfo,
    Value,
};
use sqlx::MySqlPool;

use super::{quote_ident, run_read_only_txn};

/// Returns a row only on a server with at least one system-versioned table
/// the login can see. `MySQL` has no such table type, so it answers nothing.
pub(crate) const DETECT_SQL: &str = "SELECT 1 FROM information_schema.TABLES \
     WHERE TABLE_TYPE = 'SYSTEM VERSIONED' LIMIT 1";

/// The commit log reads every version of every versioned table; past this
/// many tables, the oldest-named are left out rather than the read made
/// unbounded.
const MAX_TABLES: usize = 64;

/// Names the column that says which side of a diff a version is on.
const SIDE: &str = "__dbboard_side";
/// Names the column that carries a version's start time.
const START: &str = "__dbboard_start";

fn text_literal(text: &str) -> String {
    value_literal(&Value::Text(text.to_string()), SqlDialect::MySql)
}

/// `` `schema`.`table` ``, or unqualified when the table has no schema.
fn table_ident(schema: Option<&str>, name: &str) -> String {
    match schema {
        Some(schema) => format!("{}.{}", quote_ident(schema), quote_ident(name)),
        None => quote_ident(name),
    }
}

/// The schema filter: the table's own, or the connection's database.
fn schema_filter(schema: Option<&str>) -> String {
    match schema {
        Some(schema) => format!("TABLE_SCHEMA = {}", text_literal(schema)),
        None => "TABLE_SCHEMA = DATABASE()".to_string(),
    }
}

/// An instant as the server prints it: `YYYY-MM-DD HH:MM:SS` with up to six
/// fractional digits. Anything else is refused before it reaches SQL, so a
/// Dolt hash or a typo is an error on screen rather than an empty diff.
pub(crate) fn instant(text: &str) -> DbResult<String> {
    let bytes = text.as_bytes();
    let digit = |i: usize| bytes.get(i).is_some_and(u8::is_ascii_digit);
    let shape = bytes.len() >= 19
        && bytes.len() <= 26
        && [0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
            .iter()
            .all(|&i| digit(i))
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[10] == b' '
        && bytes[13] == b':'
        && bytes[16] == b':'
        && (bytes.len() == 19 || (bytes[19] == b'.' && (20..bytes.len()).all(digit)));
    if shape && bytes.len() != 20 {
        Ok(text_literal(text))
    } else {
        Err(DbError::Query(format!(
            "`{text}` is not a time this table's history can be read at"
        )))
    }
}

/// Which columns hold a table's period, and which are its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VersionedTable {
    pub schema: Option<String>,
    pub name: String,
    pub start: String,
    pub end: String,
    /// Every column except the period's two, in table order.
    pub columns: Vec<Column>,
    /// The primary key, in key order; empty for a table without one.
    pub key: Vec<String>,
}

impl VersionedTable {
    fn ident(&self) -> String {
        table_ident(self.schema.as_deref(), &self.name)
    }

    fn select_list(&self) -> String {
        self.columns
            .iter()
            .map(|c| quote_ident(&c.name))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn alive_at(&self, at: &str) -> String {
        format!(
            "({start} <= {at} AND {end} > {at})",
            start = quote_ident(&self.start),
            end = quote_ident(&self.end),
        )
    }

    fn key_indexes(&self) -> Vec<usize> {
        self.key
            .iter()
            .filter_map(|k| self.columns.iter().position(|c| &c.name == k))
            .collect()
    }
}

/// The system-versioned tables of the connection's database (or of every
/// database, when the connection names none), with their period columns
/// where the server says them. A table declared without explicit period
/// columns has none listed there; MariaDB names those `row_start` and
/// `row_end`.
///
/// `information_schema.PERIODS` arrived in MariaDB 11.4. Before that,
/// `with_periods` is false and every table is read with the implicit names,
/// which is what most versioned tables use.
pub(crate) fn tables_sql(with_periods: bool) -> String {
    let (columns, join) = if with_periods {
        (
            "p.START_COLUMN_NAME, p.END_COLUMN_NAME",
            " LEFT JOIN information_schema.PERIODS p \
             ON p.TABLE_SCHEMA = t.TABLE_SCHEMA AND p.TABLE_NAME = t.TABLE_NAME \
             AND p.PERIOD = 'SYSTEM_TIME'",
        )
    } else {
        ("NULL, NULL", "")
    };
    format!(
        "SELECT t.TABLE_SCHEMA, t.TABLE_NAME, {columns} \
         FROM information_schema.TABLES t{join} \
         WHERE t.TABLE_TYPE = 'SYSTEM VERSIONED' \
         AND (DATABASE() IS NULL OR t.TABLE_SCHEMA = DATABASE()) \
         ORDER BY t.TABLE_SCHEMA, t.TABLE_NAME LIMIT {MAX_TABLES}"
    )
}

/// One table's columns and primary key, from `information_schema`.
pub(crate) fn columns_sql(schema: Option<&str>, name: &str) -> String {
    format!(
        "SELECT c.COLUMN_NAME, c.COLUMN_TYPE, k.ORDINAL_POSITION \
         FROM information_schema.COLUMNS c LEFT JOIN information_schema.KEY_COLUMN_USAGE k \
         ON k.TABLE_SCHEMA = c.TABLE_SCHEMA AND k.TABLE_NAME = c.TABLE_NAME \
         AND k.COLUMN_NAME = c.COLUMN_NAME AND k.CONSTRAINT_NAME = 'PRIMARY' \
         WHERE c.{} AND c.TABLE_NAME = {} ORDER BY c.ORDINAL_POSITION",
        schema_filter(schema),
        text_literal(name),
    )
}

/// The newest `limit` instants at which any of `tables` changed, each with
/// the tables that changed then. A row's end counts only once it has
/// passed: a current row ends in the far future.
pub(crate) fn commit_log_sql(tables: &[VersionedTable], limit: usize) -> Option<String> {
    let parts: Vec<String> = tables
        .iter()
        .flat_map(|t| {
            let label = text_literal(&t.name);
            let (ident, start, end) = (t.ident(), quote_ident(&t.start), quote_ident(&t.end));
            [
                format!("SELECT {start} AS at, {label} AS tbl FROM {ident} FOR SYSTEM_TIME ALL"),
                format!(
                    "SELECT {end} AS at, {label} AS tbl FROM {ident} FOR SYSTEM_TIME ALL \
                     WHERE {end} <= NOW(6)"
                ),
            ]
        })
        .collect();
    if parts.is_empty() {
        return None;
    }
    Some(format!(
        "SELECT CAST(at AS CHAR) AS at, GROUP_CONCAT(DISTINCT tbl ORDER BY tbl SEPARATOR ', ') \
         AS tables FROM ({}) changes GROUP BY at ORDER BY at DESC LIMIT {limit}",
        parts.join(" UNION ALL ")
    ))
}

/// One row's versions, newest first.
pub(crate) fn row_history_sql(
    table: &VersionedTable,
    key: &[(String, Value)],
    limit: usize,
) -> DbResult<String> {
    if key.is_empty() {
        return Err(DbError::Query(
            "a row's history needs its primary-key values".to_string(),
        ));
    }
    let filter = key
        .iter()
        .map(|(column, value)| {
            format!(
                "{} = {}",
                quote_ident(column),
                value_literal(value, SqlDialect::MySql)
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ");
    Ok(format!(
        "SELECT {cols}, CAST({start} AS CHAR) AS {START} FROM {ident} FOR SYSTEM_TIME ALL \
         WHERE {filter} ORDER BY {start} DESC LIMIT {limit}",
        cols = table.select_list(),
        start = quote_ident(&table.start),
        ident = table.ident(),
    ))
}

/// The versions current at exactly one of `from` and `to`, each marked with
/// the side it is current on. A row unchanged between the two is current
/// at both and is not read at all.
pub(crate) fn diff_sql(table: &VersionedTable, from: &str, to: &str) -> DbResult<String> {
    let (from, to) = (instant(from)?, instant(to)?);
    let (at_from, at_to) = (table.alive_at(&from), table.alive_at(&to));
    Ok(format!(
        "SELECT {cols}, {at_from} AS {SIDE} FROM {ident} FOR SYSTEM_TIME ALL \
         WHERE ({at_from} AND NOT {at_to}) OR ({at_to} AND NOT {at_from})",
        cols = table.select_list(),
        ident = table.ident(),
    ))
}

/// When each current row became current, by primary key.
pub(crate) fn blame_sql(table: &VersionedTable) -> DbResult<String> {
    if table.key.is_empty() {
        return Err(DbError::Schema(format!(
            "`{}` has no primary key, so its rows cannot be told apart over time",
            table.name
        )));
    }
    let key = table
        .key
        .iter()
        .map(|k| quote_ident(k))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "SELECT {key}, CAST({start} AS CHAR) AS {START} FROM {ident}",
        start = quote_ident(&table.start),
        ident = table.ident(),
    ))
}

fn text(row: &Row, index: usize) -> String {
    match row.get(index) {
        Some(Value::Text(t)) => t.clone(),
        Some(Value::Integer(i)) => i.to_string(),
        _ => String::new(),
    }
}

fn opt_text(row: &Row, index: usize) -> Option<String> {
    Some(text(row, index)).filter(|t| !t.is_empty())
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

/// `tables_sql` rows, before their columns are read.
pub(crate) fn parse_tables(result: &QueryResult) -> Vec<(Option<String>, String, String, String)> {
    result
        .rows
        .iter()
        .map(|row| {
            (
                opt_text(row, 0),
                text(row, 1),
                opt_text(row, 2).unwrap_or_else(|| "row_start".to_string()),
                opt_text(row, 3).unwrap_or_else(|| "row_end".to_string()),
            )
        })
        .collect()
}

/// Fill a table's own columns and key from `columns_sql` output, leaving
/// out the period's columns.
pub(crate) fn with_columns(mut table: VersionedTable, result: &QueryResult) -> VersionedTable {
    let mut key: Vec<(i64, String)> = Vec::new();
    for row in &result.rows {
        let name = text(row, 0);
        if name == table.start || name == table.end {
            continue;
        }
        if let Ok(position) = text(row, 2).parse::<i64>() {
            key.push((position, name.clone()));
        }
        table.columns.push(Column {
            name,
            declared_type: opt_text(row, 1),
        });
    }
    key.sort();
    table.key = key.into_iter().map(|(_, name)| name).collect();
    table
}

pub(crate) fn parse_commit_log(result: &QueryResult) -> Vec<Commit> {
    result
        .rows
        .iter()
        .map(|row| commit_at(text(row, 0), text(row, 1)))
        .collect()
}

/// Versions arrive newest first, the table's columns then the start time.
pub(crate) fn parse_row_history(table: &VersionedTable, result: &QueryResult) -> RowHistory {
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

/// Pair `diff_sql` output by primary key. Without a key nothing can be
/// paired, so every version is an addition or a removal.
pub(crate) fn parse_diff(table: &VersionedTable, result: &QueryResult) -> CommitDiff {
    let width = table.columns.len();
    let key = table.key_indexes();
    let mut pairs: Vec<(Option<Row>, Option<Row>)> = Vec::new();
    for row in &result.rows {
        let values = Row::new(row.values()[..width].to_vec());
        let before = matches!(row.get(width), Some(Value::Integer(1)))
            || matches!(row.get(width), Some(Value::Text(t)) if t == "1");
        let found = (!key.is_empty())
            .then(|| {
                pairs.iter().position(|(b, a)| {
                    let other = if before { a } else { b };
                    other
                        .as_ref()
                        .is_some_and(|o| key.iter().all(|&i| o.get(i) == values.get(i)))
                })
            })
            .flatten();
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

pub(crate) fn parse_blame(table: &VersionedTable, result: &QueryResult) -> Vec<BlameEntry> {
    let width = table.key.len();
    result
        .rows
        .iter()
        .map(|row| BlameEntry {
            key: Row::new(row.values()[..width].to_vec()),
            commit: commit_at(text(row, width), table.name.clone()),
        })
        .collect()
}

/// The [`HistoryReader`] for a connection that answered [`DETECT_SQL`].
/// Every read goes through the adapter's read-only transaction.
pub(crate) struct SystemVersionedHistory {
    pub(crate) pool: MySqlPool,
    pub(crate) timeout_style: Arc<AtomicU8>,
}

const MAX_HISTORY_ROWS: usize = dbboard_core::MAX_RESULT_ROWS;

impl SystemVersionedHistory {
    async fn fetch(&self, sql: &str, max_rows: usize) -> DbResult<QueryResult> {
        run_read_only_txn(
            self.pool.clone(),
            Arc::clone(&self.timeout_style),
            sql,
            max_rows,
            ReadOnlyStatement::Query,
        )
        .await
    }

    async fn describe(
        &self,
        found: (Option<String>, String, String, String),
    ) -> DbResult<VersionedTable> {
        let (schema, name, start, end) = found;
        let columns = self
            .fetch(&columns_sql(schema.as_deref(), &name), MAX_HISTORY_ROWS)
            .await?;
        let table = VersionedTable {
            schema,
            name,
            start,
            end,
            columns: Vec::new(),
            key: Vec::new(),
        };
        Ok(with_columns(table, &columns))
    }

    /// [`tables_sql`], falling back to the implicit period names on a
    /// server too old to list periods.
    async fn found_tables(&self) -> DbResult<Vec<(Option<String>, String, String, String)>> {
        let result = match self.fetch(&tables_sql(true), MAX_TABLES).await {
            Ok(result) => result,
            Err(_) => self.fetch(&tables_sql(false), MAX_TABLES).await?,
        };
        Ok(parse_tables(&result))
    }

    async fn versioned_tables(&self) -> DbResult<Vec<VersionedTable>> {
        let found = self.found_tables().await?;
        let mut tables = Vec::with_capacity(found.len());
        for one in found {
            tables.push(self.describe(one).await?);
        }
        Ok(tables)
    }

    /// The versioned table `table` names, or an error saying it keeps no
    /// history: a plain table on a server that has versioned ones.
    async fn table(&self, table: &TableInfo) -> DbResult<VersionedTable> {
        let found = self
            .found_tables()
            .await?
            .into_iter()
            .find(|(schema, name, ..)| {
                name == &table.name
                    && (table.schema.is_none() || schema.as_deref() == table.schema.as_deref())
            })
            .ok_or_else(|| {
                DbError::Capability(format!(
                    "`{}` is not system-versioned, so it keeps only its latest value",
                    table.name
                ))
            })?;
        self.describe(found).await
    }
}

#[async_trait]
impl HistoryReader for SystemVersionedHistory {
    async fn commit_log(&self, limit: usize) -> DbResult<Vec<Commit>> {
        let limit = limit.min(MAX_HISTORY_ROWS);
        let tables = self.versioned_tables().await?;
        let Some(sql) = commit_log_sql(&tables, limit) else {
            return Ok(Vec::new());
        };
        Ok(parse_commit_log(&self.fetch(&sql, limit).await?))
    }

    async fn row_history(
        &self,
        table: &TableInfo,
        key: &[(String, Value)],
        limit: usize,
    ) -> DbResult<RowHistory> {
        let limit = limit.min(MAX_HISTORY_ROWS);
        let table = self.table(table).await?;
        let result = self
            .fetch(&row_history_sql(&table, key, limit)?, limit)
            .await?;
        Ok(parse_row_history(&table, &result))
    }

    async fn diff(&self, table: &TableInfo, from: &str, to: &str) -> DbResult<CommitDiff> {
        let table = self.table(table).await?;
        let result = self
            .fetch(&diff_sql(&table, from, to)?, MAX_HISTORY_ROWS)
            .await?;
        Ok(parse_diff(&table, &result))
    }

    async fn blame(&self, table: &TableInfo) -> DbResult<Vec<BlameEntry>> {
        let table = self.table(table).await?;
        let result = self.fetch(&blame_sql(&table)?, MAX_HISTORY_ROWS).await?;
        Ok(parse_blame(&table, &result))
    }

    /// The primary key without the period's columns. MariaDB adds the end
    /// column to a versioned table's primary key, so the catalog declares
    /// `(id, row_end)` where a row is named by `id`: the panel would draw a
    /// key column that blame never returns, and could not key a diff row.
    async fn row_key(&self, table: &TableInfo) -> DbResult<Option<Vec<String>>> {
        let key = self.table(table).await?.key;
        Ok((!key.is_empty()).then_some(key))
    }
}

#[cfg(test)]
#[path = "sysver_tests.rs"]
mod tests;
