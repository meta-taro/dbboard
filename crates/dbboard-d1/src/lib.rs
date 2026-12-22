//! Cloudflare D1 adapter for dbboard.
//!
//! Unlike the Turso adapter, D1 has no native driver reachable from a
//! desktop process: Cloudflare only exposes it to outside callers via
//! the REST API (the Workers binding is Worker-only). So this adapter
//! is an HTTP client of `POST /accounts/{account}/d1/database/{db}/raw`
//! that maps Cloudflare's JSON envelope onto the `dbboard-core` domain
//! types. Implements the workspace-wide [`DatabaseAdapter`] contract
//! (ADR-0012); Phase 2 advertises no optional capabilities.
//!
//! The `/raw` endpoint is used over `/query` because it preserves
//! column order and returns rows as positional arrays, which is what a
//! result table needs. It also returns the same shape for SELECT and
//! DML, so no statement routing is required.

use async_trait::async_trait;
use dbboard_core::{
    check_read_only, resolve_referenced_columns, too_many_rows_error, Capabilities, Column,
    ColumnInfo, DatabaseAdapter, DbError, DbResult, ForeignKey, IndexInfo, QueryResult, Row,
    SqlDialect, TableInfo, TableSchema, Value, MAX_RESULT_ROWS,
};
use serde::Deserialize;
use serde_json::Value as JsonValue;
use tokio::sync::OnceCell;

mod databases;
use databases::{AccountDatabase, ListPage};

const DEFAULT_BASE_URL: &str = "https://api.cloudflare.com/client/v4";

/// Lists user tables, mirroring the Turso adapter's introspection.
///
/// Two families are excluded. `sqlite_%` is SQLite's own bookkeeping, as
/// everywhere else. `_cf_%` is Cloudflare's: every D1 database carries at
/// least `_cf_KV`, which `sqlite_master` lists but the Workers SQLite
/// authorizer refuses to open — any read, and any `PRAGMA` against it, comes
/// back as `[7500] not authorized: SQLITE_AUTH`. Surfacing a table that
/// nothing can touch is worse than not listing it: it broke the structure
/// view, whose relationship sweep runs `PRAGMA foreign_key_list` over every
/// listed table and so failed for the whole database.
///
/// `ESCAPE '\'` makes the underscores literal — unescaped, LIKE's `_`
/// wildcard would also match names such as `acf_log`.
const LIST_TABLES_SQL: &str = "SELECT name FROM sqlite_master \
     WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
     AND name NOT LIKE '\\_cf\\_%' ESCAPE '\\' \
     ORDER BY name";

/// Connection parameters for a single D1 database.
///
/// `api_token` is a secret: it is never logged, never placed in the
/// request URL, and never embedded in a [`DbError`] message.
pub struct D1Config {
    pub account_id: String,
    /// Blank for a connection saved without a database: it lists the
    /// account's databases instead of tables (ADR-0188).
    pub database_id: String,
    pub api_token: String,
    /// API root. `None` uses Cloudflare's production endpoint; tests
    /// and self-hosted gateways can point it elsewhere.
    pub base_url: Option<String>,
    /// A database chosen by name from the account's list, for a connection
    /// saved without an id (ADR-0188). Ignored when `database_id` is set.
    pub database_name: Option<String>,
}

pub struct D1Adapter {
    client: reqwest::Client,
    base: String,
    account_id: String,
    database_id: String,
    database_name: Option<String>,
    /// The `/raw` endpoint, once known. Built at connect when the id is
    /// saved; otherwise looked up the first time a statement needs it.
    /// `None` inside means the account has several databases and none was
    /// chosen.
    raw_url: OnceCell<Option<String>>,
    // Kept private and never surfaced in Debug or errors.
    token: String,
}

impl D1Adapter {
    /// Build an adapter for a D1 database. This does not perform any
    /// network I/O — call [`Self::ping`] to verify connectivity.
    ///
    /// # Errors
    ///
    /// Returns [`DbError::Connection`] when the API token is empty or
    /// when the HTTP client cannot be constructed (e.g. the TLS backend
    /// fails to initialise).
    pub fn connect(config: D1Config) -> DbResult<Self> {
        // Fail fast on a blank token (e.g. `DBBOARD_D1_TOKEN` exported
        // but empty) rather than sending a useless `Bearer ` header and
        // waiting for a 401.
        if config.api_token.trim().is_empty() {
            return Err(DbError::Connection("D1 API token is empty".to_string()));
        }

        let client = reqwest::Client::builder()
            // Pin rustls explicitly and refuse plaintext: the bearer
            // token must never travel over a non-TLS connection, even
            // if `base_url` is mistakenly set to an `http://` URL.
            .use_rustls_tls()
            .https_only(true)
            .build()
            .map_err(|e| DbError::Connection(e.to_string()))?;
        let base = config
            .base_url
            .as_deref()
            .unwrap_or(DEFAULT_BASE_URL)
            .to_owned();
        let database_id = config.database_id.trim().to_owned();
        let raw_url = if database_id.is_empty() {
            OnceCell::new()
        } else {
            OnceCell::new_with(Some(Some(build_raw_url(
                &base,
                &config.account_id,
                &database_id,
            ))))
        };
        Ok(Self {
            client,
            base,
            account_id: config.account_id,
            database_id,
            database_name: config.database_name.filter(|n| !n.trim().is_empty()),
            raw_url,
            token: config.api_token,
        })
    }

    /// Saved without an id and not given a name: the connection is the
    /// account, not one of its databases.
    fn is_account_wide(&self) -> bool {
        self.database_id.is_empty() && self.database_name.is_none()
    }

    /// The `/raw` endpoint of the database statements run in.
    ///
    /// For a connection saved without an id: the database named by the tree,
    /// or the account's only database when it has one. With several and none
    /// chosen, running a statement in one of them would be a guess, so it is
    /// refused.
    async fn raw_url(&self) -> DbResult<String> {
        let resolved = self
            .raw_url
            .get_or_try_init(|| async {
                let all = self.account_databases().await?;
                let id = match self.database_name.as_deref() {
                    Some(name) => Some(databases::id_of(&all, name)?),
                    None if all.len() == 1 => Some(all[0].uuid.clone()),
                    None => None,
                };
                Ok::<_, DbError>(id.map(|id| build_raw_url(&self.base, &self.account_id, &id)))
            })
            .await?;
        resolved.clone().ok_or_else(|| {
            DbError::Query(
                "this connection names no D1 database and the account has several: \
                 choose a database in the sidebar, or save the connection with one"
                    .to_owned(),
            )
        })
    }

    /// Every database of the account, walking the list endpoint's pages.
    async fn account_databases(&self) -> DbResult<Vec<AccountDatabase>> {
        let mut all = Vec::new();
        for page in 1..=databases::MAX_PAGES {
            let reply = self.list_page(page).await?;
            all.extend_from_slice(reply.databases());
            if !databases::wants_next_page(&reply, all.len()) {
                break;
            }
        }
        Ok(all)
    }

    /// One page of the account's databases.
    async fn list_page(&self, page: u32) -> DbResult<ListPage> {
        let response = self
            .client
            .get(databases::list_url(&self.base, &self.account_id, page))
            .bearer_auth(&self.token)
            .send()
            .await
            .map_err(transport_error)?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(transport_error)?;
        let reply: ListPage = serde_json::from_str(&body).map_err(|e| {
            DbError::Schema(format!(
                "malformed D1 database list (status {status}): {e} [{}]",
                truncate(&body)
            ))
        })?;
        if reply.success {
            Ok(reply)
        } else {
            Err(reclassify_schema(error_from_response(
                status,
                &reply.errors,
            )))
        }
    }

    /// POST a single statement to the `/raw` endpoint and return the
    /// parsed, success-checked envelope.
    async fn post_raw(&self, sql: &str) -> DbResult<D1Envelope> {
        // reqwest's `Error::Display` echoes the full request URL — which
        // for D1 carries the account and database IDs — back into the
        // message. `without_url` strips it before we surface anything.
        let raw_url = self.raw_url().await?;
        let response = self
            .client
            .post(&raw_url)
            .bearer_auth(&self.token)
            .json(&serde_json::json!({ "sql": sql, "params": [] }))
            .send()
            .await
            .map_err(transport_error)?;

        let status = response.status().as_u16();
        let body = response.text().await.map_err(transport_error)?;

        let envelope: D1Envelope = serde_json::from_str(&body).map_err(|e| {
            // A non-JSON body (e.g. a Cloudflare HTML 5xx page) would
            // otherwise dump an unbounded string into the UI.
            DbError::Query(format!(
                "malformed D1 response (status {status}): {} [{}]",
                e,
                truncate(&body)
            ))
        })?;

        if envelope.success {
            Ok(envelope)
        } else {
            Err(error_from_response(status, &envelope.errors))
        }
    }

    /// Group raw `PRAGMA foreign_key_list` rows into composite
    /// [`ForeignKey`]s, mirroring the Turso adapter: rows sharing an `id`
    /// form one constraint ordered by `seq`, and a `None` `to` (the
    /// referencing DDL omitted the parent column list) resolves against
    /// the parent's primary key in key order. Kept as a method because
    /// that resolution needs a `describe_table` round-trip.
    async fn assemble_foreign_keys(&self, raw: Vec<RawFk>) -> DbResult<Vec<ForeignKey>> {
        // Group by fk id, preserving first-seen order so the output is
        // stable rather than dependent on SQLite's row ordering.
        let mut groups: Vec<(i64, Vec<RawFk>)> = Vec::new();
        for r in raw {
            match groups.iter_mut().find(|(id, _)| *id == r.id) {
                Some((_, rows)) => rows.push(r),
                None => groups.push((r.id, vec![r])),
            }
        }

        let mut out = Vec::with_capacity(groups.len());
        for (_, mut rows) in groups {
            rows.sort_by_key(|r| r.seq);
            let referenced_table = TableInfo::unqualified(rows[0].referenced_table.clone());
            let columns: Vec<String> = rows.iter().map(|r| r.from.clone()).collect();

            // A `NULL` in `to` means the DDL omitted the parent column
            // list, so the reference is to the parent's primary key. One
            // describe of the parent resolves every such column at once.
            let to: Vec<Option<String>> = rows.iter().map(|r| r.to.clone()).collect();
            let referenced_columns = if to.iter().any(Option::is_none) {
                // A stale reference to a since-dropped table (SQLite does not
                // require the parent to exist) must not abort the whole
                // relationship walk — degrade to an unresolved PK for this one
                // edge instead of propagating the `describe_table` error.
                let pk = match self.describe_table(&referenced_table).await {
                    Ok(schema) => schema.primary_key,
                    Err(_) => Vec::new(),
                };
                resolve_referenced_columns(&to, &pk)
            } else {
                resolve_referenced_columns(&to, &[])
            };

            out.push(ForeignKey {
                columns,
                referenced_table,
                referenced_columns,
                // SQLite's PRAGMA does not report the constraint name.
                constraint_name: None,
            });
        }
        Ok(out)
    }
}

#[async_trait]
impl DatabaseAdapter for D1Adapter {
    fn id(&self) -> &'static str {
        "d1"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            has_describe_table: true,
            has_table_ddl: true,
            has_execute: true,
            // Foreign keys come from `PRAGMA foreign_key_list` over the same
            // `/raw` envelope as `describe_table` (ADR-0054).
            has_foreign_keys: true,
            has_list_indexes: true,
            has_list_databases: true,
            // D1's HTTP API exposes no multi-statement transaction over
            // `/raw`, so restore cannot run atomically — it falls back to
            // per-statement execution (ADR-0051). `has_atomic_restore` stays
            // false and `execute_in_transaction` keeps its default
            // capability-error impl, which the orchestrator never calls.
            ..Capabilities::default()
        }
    }

    async fn ping(&self) -> DbResult<()> {
        // An account-wide connection has no database to `SELECT 1` in; one
        // page of the list proves the token and the account instead.
        if self.is_account_wide() {
            return self.list_page(1).await.map(|_| ());
        }
        self.post_raw("SELECT 1").await.map(|_| ())
    }

    /// The account's databases, by name (ADR-0188). Needs a token that may
    /// read the account's D1 databases; one scoped to a single database is
    /// refused by Cloudflare, and that refusal is what comes back.
    async fn list_databases(&self) -> DbResult<Vec<String>> {
        Ok(databases::names(&self.account_databases().await?))
    }

    async fn list_tables(&self) -> DbResult<Vec<TableInfo>> {
        // An account with several databases lists them in the tree instead;
        // the connection itself holds no tables.
        if self.is_account_wide() {
            match self.raw_url().await {
                Ok(_) => {}
                Err(DbError::Query(_)) => return Ok(Vec::new()),
                Err(other) => return Err(other),
            }
        }
        // Re-tag the failure category: a failed introspection query is
        // a schema error to the rest of the system, not a user query.
        let envelope = self
            .post_raw(LIST_TABLES_SQL)
            .await
            .map_err(reclassify_schema)?;
        envelope_to_tables(envelope)
    }

    async fn query(&self, sql: &str) -> DbResult<QueryResult> {
        // `/raw` returns the same envelope for SELECT and DML, so the
        // statement kind doesn't need to be routed: rows come from
        // `results.rows` and the affected count from `meta.changes`.
        let envelope = self.post_raw(sql).await?;
        envelope_to_query_result(envelope)
    }

    async fn query_read_only(&self, sql: &str, max_rows: usize) -> DbResult<QueryResult> {
        // D1 exposes no server-side read-only mode (no `PRAGMA query_only`
        // over `/raw`, no `BEGIN READ ONLY`), so the AST classifier IS the
        // enforcement here — not defense-in-depth. It is parsed with the
        // SQLite dialect that matches D1's engine, so SQLite-only syntax
        // is judged correctly (ADR-0046 Decision 6).
        check_read_only(sql, SqlDialect::Sqlite)?;
        let envelope = self.post_raw(sql).await?;
        // Truncate to `max_rows` rather than erroring past the workspace
        // cap: the MCP surface must degrade gracefully for an agent.
        envelope_to_query_result_capped(envelope, max_rows)
    }

    async fn describe_table(&self, table: &TableInfo) -> DbResult<TableSchema> {
        // Same PRAGMA as the Turso adapter, over the /raw envelope.
        // PRAGMA arguments cannot be bound as parameters, so the name is
        // embedded with single quotes doubled (SQLite string-literal
        // escaping).
        let escaped = table.name.replace('\'', "''");
        let envelope = self
            .post_raw(&format!("PRAGMA table_info('{escaped}')"))
            .await?;
        envelope_to_table_schema(table, envelope)
    }

    async fn foreign_keys(&self, table: &TableInfo) -> DbResult<Vec<ForeignKey>> {
        // Same PRAGMA as the Turso adapter, over the /raw envelope:
        // `foreign_key_list('t')` returns (id, seq, table, from, to,
        // on_update, on_delete, match), one row per key column. The name
        // is embedded with single quotes doubled — it is not a bindable
        // PRAGMA argument.
        let escaped = table.name.replace('\'', "''");
        let envelope = self
            .post_raw(&format!("PRAGMA foreign_key_list('{escaped}')"))
            .await?;
        let raw = envelope_to_raw_fks(envelope)?;
        self.assemble_foreign_keys(raw).await
    }

    async fn list_indexes(&self, table: &TableInfo) -> DbResult<Vec<IndexInfo>> {
        // The same two PRAGMAs the Turso adapter uses, over the /raw
        // envelope: `index_list` names them, `index_info` gives each one's
        // columns in index order. Origin "pk" is dropped — the primary key is
        // compared on its own, and reporting it here too would state one fact
        // twice (ADR-0152).
        let escaped = table.name.replace('\'', "''");
        let envelope = self
            .post_raw(&format!("PRAGMA index_list('{escaped}')"))
            .await?;
        let listed = envelope_to_index_list(envelope)?;

        let mut out = Vec::with_capacity(listed.len());
        for (name, unique, whole) in listed {
            let escaped_index = name.replace('\'', "''");
            let envelope = self
                .post_raw(&format!("PRAGMA index_info('{escaped_index}')"))
                .await?;
            let (columns, all_columns) = envelope_to_index_columns(envelope)?;
            out.push(IndexInfo {
                name,
                columns,
                unique,
                plain: whole && all_columns,
            });
        }
        Ok(out)
    }

    async fn table_ddl(&self, table: &TableInfo) -> DbResult<String> {
        // SQLite stores each object's own `CREATE` text verbatim in
        // `sqlite_master.sql`, so a table's DDL — plus the DDL of every
        // index it owns — comes back in one round-trip (ADR-0049 Decision
        // 4). Names are embedded with single quotes doubled, the same
        // SQLite string-literal escaping `describe_table` uses; the name
        // is not a bindable parameter here. Auto-created indexes (those
        // backing PRIMARY KEY / UNIQUE) carry a NULL `sql` and are
        // filtered out — they are re-created implicitly by the table DDL.
        let escaped = table.name.replace('\'', "''");
        let sql = format!(
            "SELECT type, sql FROM sqlite_master \
             WHERE (type = 'table' AND name = '{escaped}') \
                OR (type = 'index' AND tbl_name = '{escaped}' AND sql IS NOT NULL) \
             ORDER BY (type = 'table') DESC, name"
        );
        let envelope = self.post_raw(&sql).await?;
        envelope_to_table_ddl(table, envelope)
    }

    async fn execute(&self, sql: &str) -> DbResult<u64> {
        // `/raw` returns the same envelope for DML and DDL; the affected
        // count comes from `meta.changes`, which `envelope_to_query_result`
        // already surfaces as `rows_affected`. Restore never expects rows
        // back, so the row payload is simply discarded.
        self.query(sql).await.map(|result| result.rows_affected)
    }
}

fn build_raw_url(base: &str, account_id: &str, database_id: &str) -> String {
    let base = base.trim_end_matches('/');
    format!("{base}/accounts/{account_id}/d1/database/{database_id}/raw")
}

/// Turn a reqwest transport failure into a [`DbError::Connection`] with
/// the request URL stripped (so the account/database IDs do not leak
/// into the HTTP error envelope or any log line).
fn transport_error(err: reqwest::Error) -> DbError {
    DbError::Connection(truncate(&err.without_url().to_string()))
}

/// Cloudflare's standard API envelope, narrowed to the fields we use.
#[derive(Debug, Deserialize)]
struct D1Envelope {
    success: bool,
    #[serde(default)]
    result: Vec<D1QueryResult>,
    #[serde(default)]
    errors: Vec<D1ApiError>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct D1ApiError {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct D1QueryResult {
    #[serde(default)]
    results: D1Results,
    #[serde(default)]
    meta: D1Meta,
}

#[derive(Debug, Default, Deserialize)]
struct D1Results {
    #[serde(default)]
    columns: Vec<String>,
    #[serde(default)]
    rows: Vec<Vec<JsonValue>>,
}

#[derive(Debug, Default, Deserialize)]
struct D1Meta {
    /// Rows changed by a DML statement. 0 for SELECT.
    #[serde(default)]
    changes: u64,
}

/// Map the first statement result onto a [`QueryResult`]. D1's `/raw`
/// does not report per-column declared types, so [`Column::declared_type`]
/// is always `None` — the same convention SQLite expressions use.
fn envelope_to_query_result(envelope: D1Envelope) -> DbResult<QueryResult> {
    let first = envelope
        .result
        .into_iter()
        .next()
        .ok_or_else(|| DbError::Query("D1 returned no statement result".to_string()))?;

    // Refuse to expand a result set past the workspace-wide cap. D1's
    // envelope hands us the row array in full, so the check is upfront.
    if first.results.rows.len() > MAX_RESULT_ROWS {
        return Err(too_many_rows_error());
    }

    let columns = first
        .results
        .columns
        .into_iter()
        .map(|name| Column {
            name,
            declared_type: None,
        })
        .collect();

    let mut rows = Vec::with_capacity(first.results.rows.len());
    for raw_row in first.results.rows {
        let mut values = Vec::with_capacity(raw_row.len());
        for cell in raw_row {
            values.push(convert_json_value(cell)?);
        }
        rows.push(Row::new(values));
    }

    Ok(QueryResult {
        columns,
        rows,
        rows_affected: first.meta.changes,
        ..QueryResult::empty()
    })
}

/// Like [`envelope_to_query_result`] but caps by *truncating* to
/// `max_rows` rather than erroring past [`MAX_RESULT_ROWS`]. Rows beyond
/// the cap are dropped before conversion, so a huge D1 response is never
/// fully materialised. Used only by the read-only MCP path (ADR-0046).
fn envelope_to_query_result_capped(envelope: D1Envelope, max_rows: usize) -> DbResult<QueryResult> {
    let first = envelope
        .result
        .into_iter()
        .next()
        .ok_or_else(|| DbError::Query("D1 returned no statement result".to_string()))?;

    let columns = first
        .results
        .columns
        .into_iter()
        .map(|name| Column {
            name,
            declared_type: None,
        })
        .collect();

    let mut rows = Vec::with_capacity(first.results.rows.len().min(max_rows));
    for raw_row in first.results.rows.into_iter().take(max_rows) {
        let mut values = Vec::with_capacity(raw_row.len());
        for cell in raw_row {
            values.push(convert_json_value(cell)?);
        }
        rows.push(Row::new(values));
    }

    Ok(QueryResult {
        columns,
        rows,
        rows_affected: first.meta.changes,
        ..QueryResult::empty()
    })
}

/// Extract table names from a `SELECT name FROM sqlite_master` result.
fn envelope_to_tables(envelope: D1Envelope) -> DbResult<Vec<TableInfo>> {
    let result = envelope_to_query_result(envelope).map_err(reclassify_schema)?;
    result
        .rows
        .iter()
        .map(|row| match row.get(0) {
            Some(Value::Text(name)) => Ok(TableInfo::unqualified(name.clone())),
            other => Err(DbError::Schema(format!(
                "expected a text table name, got {other:?}"
            ))),
        })
        .collect()
}

/// Map a `PRAGMA table_info` envelope (`cid, name, type, notnull,
/// dflt_value, pk`) onto a [`TableSchema`]. Columns are located by name
/// rather than position so a reordered envelope still maps correctly.
fn envelope_to_table_schema(table: &TableInfo, envelope: D1Envelope) -> DbResult<TableSchema> {
    let result = envelope_to_query_result(envelope)?;

    // PRAGMA table_info returns zero rows for a missing table rather
    // than an engine error, so synthesise SQLite's own message shape to
    // satisfy the ADR-0028 "missing table is DbError::Query" rule.
    if result.rows.is_empty() {
        return Err(DbError::Query(format!("no such table: {}", table.name)));
    }

    let position = |field: &str| -> DbResult<usize> {
        result
            .columns
            .iter()
            .position(|c| c.name == field)
            .ok_or_else(|| {
                DbError::Schema(format!(
                    "PRAGMA table_info result is missing the '{field}' column"
                ))
            })
    };
    let cid_at = position("cid")?;
    let name_at = position("name")?;
    let type_at = position("type")?;
    let notnull_at = position("notnull")?;
    let dflt_at = position("dflt_value")?;
    let pk_at = position("pk")?;

    let mut columns = Vec::with_capacity(result.rows.len());
    // (pk position, column name) — collected out of order, sorted below.
    let mut pk_parts: Vec<(i64, String)> = Vec::new();
    for row in &result.rows {
        let cid = pragma_int(row, cid_at, "cid")?;
        let name = pragma_text(row, name_at, "name")?;
        let declared = pragma_text(row, type_at, "type")?;
        let notnull = pragma_int(row, notnull_at, "notnull")?;
        let default_value = match row.get(dflt_at) {
            Some(Value::Null) | None => None,
            Some(Value::Text(s)) => Some(s.clone()),
            Some(other) => Some(other.to_string()),
        };
        let pk = pragma_int(row, pk_at, "pk")?;

        if pk > 0 {
            pk_parts.push((pk, name.clone()));
        }
        let ordinal = u32::try_from(cid)
            .map_err(|_| DbError::TypeConversion(format!("negative PRAGMA cid: {cid}")))?
            + 1; // cid is 0-based; ColumnInfo::ordinal is 1-based (ADR-0028).

        columns.push(ColumnInfo {
            name,
            // Typeless SQLite columns report an empty string.
            declared_type: (!declared.is_empty()).then_some(declared),
            nullable: notnull == 0,
            primary_key: pk > 0,
            ordinal,
            default_value,
        });
    }

    pk_parts.sort_by_key(|&(key_position, _)| key_position);
    Ok(TableSchema {
        table: table.clone(),
        columns,
        primary_key: pk_parts.into_iter().map(|(_, name)| name).collect(),
    })
}

/// One row of `PRAGMA foreign_key_list`, before rows are grouped into
/// composite constraints. `to` is `None` when the referencing DDL omitted
/// the parent column list (an implicit reference to the parent's primary
/// key), which [`D1Adapter::assemble_foreign_keys`] resolves.
struct RawFk {
    id: i64,
    seq: i64,
    referenced_table: String,
    from: String,
    to: Option<String>,
}

/// Map a `PRAGMA foreign_key_list` envelope (`id, seq, table, from, to,
/// on_update, on_delete, match`) onto raw rows. Columns are located by
/// name rather than position so a reordered envelope still maps correctly;
/// an empty result (a table without foreign keys) yields no rows.
/// Decode `PRAGMA index_list` into (name, unique) pairs, dropping the
/// primary key's implicit index.
/// Each entry is (name, unique, whole): `whole` is false for a partial index
/// (one with a `WHERE` clause), and also when the engine does not say, since
/// only a whole index may key edits (ADR-0181).
fn envelope_to_index_list(envelope: D1Envelope) -> DbResult<Vec<(String, bool, bool)>> {
    let result = envelope_to_query_result(envelope)?;
    let position = |field: &str| -> DbResult<usize> {
        result
            .columns
            .iter()
            .position(|c| c.name == field)
            .ok_or_else(|| {
                DbError::Schema(format!(
                    "PRAGMA index_list result is missing the '{field}' column"
                ))
            })
    };
    let name_at = position("name")?;
    let unique_at = position("unique")?;
    let origin_at = position("origin")?;
    let partial_at = position("partial").ok();

    let mut out = Vec::with_capacity(result.rows.len());
    for row in &result.rows {
        if let Some(Value::Text(origin)) = row.get(origin_at) {
            if origin == "pk" {
                continue;
            }
        }
        let Some(Value::Text(name)) = row.get(name_at) else {
            return Err(DbError::Schema(
                "PRAGMA index_list returned a non-text index name".into(),
            ));
        };
        let unique = matches!(row.get(unique_at), Some(Value::Integer(n)) if *n != 0);
        let whole = partial_at.is_some_and(|at| matches!(row.get(at), Some(Value::Integer(0))));
        out.push((name.clone(), unique, whole));
    }
    Ok(out)
}

/// Decode `PRAGMA index_info` into the index's column names, in index order.
/// A NULL name is an expression index part and is skipped rather than guessed
/// at; the second value is false when that happened, so the index is not
/// plain (ADR-0181).
fn envelope_to_index_columns(envelope: D1Envelope) -> DbResult<(Vec<String>, bool)> {
    let result = envelope_to_query_result(envelope)?;
    let name_at = result
        .columns
        .iter()
        .position(|c| c.name == "name")
        .ok_or_else(|| {
            DbError::Schema("PRAGMA index_info result is missing the 'name' column".into())
        })?;
    let columns: Vec<String> = result
        .rows
        .iter()
        .filter_map(|row| match row.get(name_at) {
            Some(Value::Text(s)) => Some(s.clone()),
            _ => None,
        })
        .collect();
    let all_columns = columns.len() == result.rows.len();
    Ok((columns, all_columns))
}

fn envelope_to_raw_fks(envelope: D1Envelope) -> DbResult<Vec<RawFk>> {
    let result = envelope_to_query_result(envelope)?;

    let position = |field: &str| -> DbResult<usize> {
        result
            .columns
            .iter()
            .position(|c| c.name == field)
            .ok_or_else(|| {
                DbError::Schema(format!(
                    "PRAGMA foreign_key_list result is missing the '{field}' column"
                ))
            })
    };
    let id_at = position("id")?;
    let seq_at = position("seq")?;
    let table_at = position("table")?;
    let from_at = position("from")?;
    let to_at = position("to")?;

    let mut raw = Vec::with_capacity(result.rows.len());
    for row in &result.rows {
        // An omitted parent column list stores NULL in `to`; anything else
        // is the referenced column name.
        let to = match row.get(to_at) {
            Some(Value::Text(s)) => Some(s.clone()),
            Some(Value::Null) | None => None,
            Some(other) => Some(other.to_string()),
        };
        raw.push(RawFk {
            id: pragma_int(row, id_at, "id")?,
            seq: pragma_int(row, seq_at, "seq")?,
            referenced_table: pragma_text(row, table_at, "table")?,
            from: pragma_text(row, from_at, "from")?,
            to,
        });
    }
    Ok(raw)
}

/// Assemble a table's `CREATE` DDL from a `SELECT type, sql FROM
/// sqlite_master` envelope: the `type='table'` row's statement first, then
/// each `type='index'` row's statement, every one terminated with `;`.
///
/// `sqlite_master.sql` stores each statement without a trailing semicolon,
/// so one is appended. A missing table row (zero `type='table'` rows)
/// synthesises SQLite's own "no such table" message, matching the
/// [`envelope_to_table_schema`] contract.
fn envelope_to_table_ddl(table: &TableInfo, envelope: D1Envelope) -> DbResult<String> {
    let result = envelope_to_query_result(envelope)?;
    let type_at = result
        .columns
        .iter()
        .position(|c| c.name == "type")
        .ok_or_else(|| {
            DbError::Schema("sqlite_master result is missing the 'type' column".into())
        })?;
    let sql_at = result
        .columns
        .iter()
        .position(|c| c.name == "sql")
        .ok_or_else(|| {
            DbError::Schema("sqlite_master result is missing the 'sql' column".into())
        })?;

    let mut create_table: Option<String> = None;
    let mut index_ddls: Vec<String> = Vec::new();
    for row in &result.rows {
        let (Some(Value::Text(kind)), Some(Value::Text(stmt))) =
            (row.get(type_at), row.get(sql_at))
        else {
            // Non-text type/sql cell: not something sqlite_master emits, so
            // treat it as a schema-shape error rather than silently drop it.
            return Err(DbError::Schema(format!(
                "unexpected sqlite_master row for {}: {row:?}",
                table.name
            )));
        };
        match kind.as_str() {
            "table" => create_table = Some(stmt.clone()),
            "index" => index_ddls.push(stmt.clone()),
            _ => {}
        }
    }

    let Some(create_table) = create_table else {
        return Err(DbError::Query(format!("no such table: {}", table.name)));
    };

    let mut ddl = String::new();
    ddl.push_str(create_table.trim_end());
    ddl.push_str(";\n");
    for index in index_ddls {
        ddl.push_str(index.trim_end());
        ddl.push_str(";\n");
    }
    Ok(ddl)
}

fn pragma_int(row: &Row, at: usize, field: &str) -> DbResult<i64> {
    match row.get(at) {
        Some(Value::Integer(n)) => Ok(*n),
        other => Err(DbError::TypeConversion(format!(
            "expected an integer '{field}' in a PRAGMA table_info row, got {other:?}"
        ))),
    }
}

fn pragma_text(row: &Row, at: usize, field: &str) -> DbResult<String> {
    match row.get(at) {
        Some(Value::Text(s)) => Ok(s.clone()),
        other => Err(DbError::TypeConversion(format!(
            "expected a text '{field}' in a PRAGMA table_info row, got {other:?}"
        ))),
    }
}

/// Convert one JSON cell from a `/raw` row into a domain [`Value`].
///
/// SQLite storage classes map onto JSON as: null→Null, integers→Integer,
/// reals→Real, text→Text, and BLOBs as arrays of byte-valued integers.
/// Booleans are not a SQLite storage class but are mapped to `Integer`
/// (`0`/`1`) defensively.
fn convert_json_value(value: JsonValue) -> DbResult<Value> {
    match value {
        JsonValue::Null => Ok(Value::Null),
        JsonValue::Bool(b) => Ok(Value::Integer(i64::from(b))),
        JsonValue::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(Value::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(Value::Real(f))
            } else {
                // Unreachable with serde_json's default (non-arbitrary-
                // precision) numbers, where `as_f64` always succeeds.
                // Kept as a defensive guard in case that ever changes.
                Err(DbError::TypeConversion(format!("number out of range: {n}")))
            }
        }
        JsonValue::String(s) => Ok(Value::Text(s)),
        JsonValue::Array(items) => {
            let mut bytes = Vec::with_capacity(items.len());
            for item in items {
                let byte = item
                    .as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| {
                        DbError::TypeConversion(format!(
                            "expected a byte (0-255) in BLOB array, got {item}"
                        ))
                    })?;
                bytes.push(byte);
            }
            Ok(Value::Blob(bytes))
        }
        JsonValue::Object(_) => Err(DbError::TypeConversion(
            "unexpected JSON object in result row".to_string(),
        )),
    }
}

/// Cap on error/body text surfaced into a [`DbError`], so a hostile or
/// malformed response cannot dump an unbounded string into the UI.
const MAX_ERROR_DETAIL: usize = 2048;

/// Turn an API failure into a domain error, classified by HTTP status:
///
/// - `401`/`403` → [`DbError::Connection`] (authentication).
/// - `429` and `5xx` → [`DbError::Connection`] (rate-limit / outage are
///   transient infrastructure failures, not a problem with the query).
/// - everything else → [`DbError::Query`] (e.g. a SQL error returned
///   with HTTP 400).
///
/// Cloudflare error messages are safe to surface; the API token is never
/// echoed back in them.
fn error_from_response(status: u16, errors: &[D1ApiError]) -> DbError {
    let detail = join_errors(errors);
    match status {
        401 | 403 => DbError::Connection(format!("authentication failed: {detail}")),
        429 | 500..=599 => {
            DbError::Connection(format!("D1 unavailable (status {status}): {detail}"))
        }
        _ => DbError::Query(detail),
    }
}

fn join_errors(errors: &[D1ApiError]) -> String {
    if errors.is_empty() {
        return "D1 request failed without an error message".to_string();
    }
    let joined = errors
        .iter()
        .map(|e| match e.code {
            Some(code) => format!("[{code}] {}", e.message),
            None => e.message.clone(),
        })
        .collect::<Vec<_>>()
        .join("; ");
    truncate(&joined)
}

/// Truncate `text` to [`MAX_ERROR_DETAIL`] bytes on a char boundary,
/// appending an ellipsis when shortened.
fn truncate(text: &str) -> String {
    if text.len() <= MAX_ERROR_DETAIL {
        return text.to_string();
    }
    let mut end = MAX_ERROR_DETAIL;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// Re-tag a `Query`/`Connection` failure raised during introspection as
/// a `Schema` error, leaving connection failures intact.
fn reclassify_schema(err: DbError) -> DbError {
    match err {
        DbError::Query(msg) | DbError::TypeConversion(msg) => DbError::Schema(msg),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        build_raw_url, convert_json_value, envelope_to_index_columns, envelope_to_index_list,
        envelope_to_query_result, envelope_to_query_result_capped, envelope_to_raw_fks,
        envelope_to_table_ddl, envelope_to_table_schema, envelope_to_tables, error_from_response,
        reclassify_schema, D1Adapter, D1ApiError, D1Config, D1Envelope,
    };
    use dbboard_core::{DatabaseAdapter, DbError, TableInfo, Value};
    use serde_json::json;

    fn parse(body: serde_json::Value) -> D1Envelope {
        serde_json::from_value(body).expect("valid D1 envelope")
    }

    /// Every D1 database carries Cloudflare's own bookkeeping tables
    /// (`_cf_KV` today). `sqlite_master` lists them, but the Workers SQLite
    /// authorizer denies every access, so the moment anything touches one it
    /// gets `[7500] not authorized: SQLITE_AUTH` — which is what blanked the
    /// desktop structure view, because its relationship sweep runs
    /// `PRAGMA foreign_key_list` over every listed table. Exclude them at the
    /// source; a table nobody can read is not a table the user has.
    /// A `/raw` envelope shaped like one PRAGMA's result.
    fn pragma(columns: &[&str], rows: &serde_json::Value) -> D1Envelope {
        parse(json!({
            "success": true,
            "result": [{ "results": { "columns": columns, "rows": rows.clone() } }]
        }))
    }

    #[test]
    fn index_list_drops_the_primary_keys_own_index() {
        // SQLite reports it with origin "pk". The primary key is compared on
        // its own, so keeping this would state one fact twice.
        let envelope = pragma(
            &["seq", "name", "unique", "origin", "partial"],
            &json!([
                [0, "sqlite_autoindex_t_1", 1, "pk", 0],
                [1, "t_email_idx", 0, "c", 0]
            ]),
        );
        let listed = envelope_to_index_list(envelope).expect("decodes");
        assert_eq!(listed, vec![("t_email_idx".to_string(), false, true)]);
    }

    #[test]
    fn index_list_keeps_a_unique_constraints_index() {
        // Origin "u" is a UNIQUE constraint. Nothing else in the comparison
        // reports it, so dropping it would hide a real difference.
        let envelope = pragma(
            &["seq", "name", "unique", "origin", "partial"],
            &json!([[0, "sqlite_autoindex_t_2", 1, "u", 0]]),
        );
        let listed = envelope_to_index_list(envelope).expect("decodes");
        assert_eq!(
            listed,
            vec![("sqlite_autoindex_t_2".to_string(), true, true)]
        );
    }

    #[test]
    fn index_list_says_a_partial_index_is_not_whole() {
        // A partial index leaves the rows outside its WHERE unconstrained, so
        // it cannot key edits (ADR-0181). An engine that does not report the
        // column counts as partial: unknown is no.
        let envelope = pragma(
            &["seq", "name", "unique", "origin", "partial"],
            &json!([[0, "u_live", 1, "c", 1]]),
        );
        let listed = envelope_to_index_list(envelope).expect("decodes");
        assert_eq!(listed, vec![("u_live".to_string(), true, false)]);

        let envelope = pragma(
            &["seq", "name", "unique", "origin"],
            &json!([[0, "u_old", 1, "c"]]),
        );
        let listed = envelope_to_index_list(envelope).expect("decodes");
        assert_eq!(listed, vec![("u_old".to_string(), true, false)]);
    }

    #[test]
    fn index_info_keeps_the_engines_column_order() {
        let envelope = pragma(
            &["seqno", "cid", "name"],
            &json!([[0, 2, "b"], [1, 1, "a"]]),
        );
        let columns = envelope_to_index_columns(envelope).expect("decodes");
        // (b, a) as reported — the order is what the index is for.
        assert_eq!(columns, (vec!["b".to_string(), "a".to_string()], true));
    }

    #[test]
    fn index_info_skips_an_expression_part() {
        // An expression index stores NULL for the column name. Guessing at it
        // would invent a column that does not exist.
        let envelope = pragma(
            &["seqno", "cid", "name"],
            &json!([[0, -2, null], [1, 1, "a"]]),
        );
        let columns = envelope_to_index_columns(envelope).expect("decodes");
        // …and the index is no longer plain, so it cannot key edits.
        assert_eq!(columns, (vec!["a".to_string()], false));
    }

    #[test]
    fn index_list_without_its_columns_is_a_schema_error() {
        let envelope = pragma(&["seq", "name"], &json!([[0, "i"]]));
        assert!(matches!(
            envelope_to_index_list(envelope),
            Err(DbError::Schema(_))
        ));
    }

    #[test]
    fn list_tables_sql_excludes_internal_tables() {
        assert!(
            super::LIST_TABLES_SQL.contains("name NOT LIKE 'sqlite_%'"),
            "must still exclude SQLite's own tables: {}",
            super::LIST_TABLES_SQL
        );
        assert!(
            super::LIST_TABLES_SQL.contains("name NOT LIKE '\\_cf\\_%' ESCAPE '\\'"),
            "must exclude Cloudflare's reserved tables, with `_` escaped so the \
             pattern cannot match an unrelated name: {}",
            super::LIST_TABLES_SQL
        );
    }

    #[test]
    fn build_raw_url_targets_the_raw_endpoint() {
        assert_eq!(
            build_raw_url("https://api.cloudflare.com/client/v4", "acc", "db"),
            "https://api.cloudflare.com/client/v4/accounts/acc/d1/database/db/raw"
        );
    }

    #[test]
    fn build_raw_url_trims_a_trailing_slash() {
        assert_eq!(
            build_raw_url("https://example.test/", "a", "b"),
            "https://example.test/accounts/a/d1/database/b/raw"
        );
    }

    #[test]
    fn convert_null() {
        assert_eq!(convert_json_value(json!(null)).unwrap(), Value::Null);
    }

    #[test]
    fn convert_bool_becomes_integer() {
        assert_eq!(convert_json_value(json!(true)).unwrap(), Value::Integer(1));
        assert_eq!(convert_json_value(json!(false)).unwrap(), Value::Integer(0));
    }

    #[test]
    fn convert_integer_and_real() {
        assert_eq!(convert_json_value(json!(42)).unwrap(), Value::Integer(42));
        assert_eq!(convert_json_value(json!(-7)).unwrap(), Value::Integer(-7));
        assert_eq!(convert_json_value(json!(1.5)).unwrap(), Value::Real(1.5));
    }

    #[test]
    fn convert_string() {
        assert_eq!(
            convert_json_value(json!("hi")).unwrap(),
            Value::Text("hi".into())
        );
    }

    #[test]
    fn convert_byte_array_becomes_blob() {
        assert_eq!(
            convert_json_value(json!([1, 2, 255])).unwrap(),
            Value::Blob(vec![1, 2, 255])
        );
        assert_eq!(convert_json_value(json!([])).unwrap(), Value::Blob(vec![]));
    }

    #[test]
    fn convert_out_of_range_blob_byte_errors() {
        let err = convert_json_value(json!([256])).unwrap_err();
        assert!(matches!(err, DbError::TypeConversion(_)));
    }

    #[test]
    fn convert_object_errors() {
        let err = convert_json_value(json!({"a": 1})).unwrap_err();
        assert!(matches!(err, DbError::TypeConversion(_)));
    }

    #[test]
    fn query_result_maps_columns_rows_and_affected() {
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["id", "name"], "rows": [[1, "a"], [2, "b"]] },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }));
        let result = envelope_to_query_result(envelope).unwrap();
        assert_eq!(result.columns.len(), 2);
        assert_eq!(result.columns[0].name, "id");
        assert!(result.columns[0].declared_type.is_none());
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[0].get(0), Some(&Value::Integer(1)));
        assert_eq!(result.rows[1].get(1), Some(&Value::Text("b".into())));
        assert_eq!(result.rows_affected, 0);
    }

    #[test]
    fn query_result_reads_affected_from_meta_changes() {
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": [], "rows": [] },
                "meta": { "changes": 3 },
                "success": true
            }],
            "errors": []
        }));
        let result = envelope_to_query_result(envelope).unwrap();
        assert!(result.columns.is_empty());
        assert!(result.rows.is_empty());
        assert_eq!(result.rows_affected, 3);
    }

    #[test]
    fn empty_result_array_is_a_query_error() {
        let envelope = parse(json!({ "success": true, "result": [], "errors": [] }));
        assert!(matches!(
            envelope_to_query_result(envelope),
            Err(DbError::Query(_))
        ));
    }

    #[test]
    fn tables_extracts_names_in_order() {
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["name"], "rows": [["users"], ["orders"]] },
                "meta": {},
                "success": true
            }],
            "errors": []
        }));
        let tables = envelope_to_tables(envelope).unwrap();
        let names: Vec<_> = tables.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, vec!["users", "orders"]);
        assert!(tables.iter().all(|t| t.schema.is_none()));
    }

    #[test]
    fn auth_status_maps_to_connection_error() {
        let errors = vec![D1ApiError {
            code: Some(10000),
            message: "Authentication error".into(),
        }];
        let err = error_from_response(403, &errors);
        match err {
            DbError::Connection(msg) => assert!(msg.contains("Authentication error")),
            other => panic!("expected Connection, got {other:?}"),
        }
    }

    #[test]
    fn sql_error_maps_to_query_error_with_message() {
        let errors = vec![D1ApiError {
            code: Some(7500),
            message: "no such table: ghost".into(),
        }];
        let err = error_from_response(200, &errors);
        match err {
            DbError::Query(msg) => assert!(msg.contains("no such table: ghost")),
            other => panic!("expected Query, got {other:?}"),
        }
    }

    #[test]
    fn rate_limit_and_server_errors_map_to_connection() {
        for status in [429, 500, 503] {
            let err = error_from_response(status, &[]);
            assert!(
                matches!(err, DbError::Connection(_)),
                "status {status} should be a connection error"
            );
        }
    }

    #[test]
    fn tables_rejects_non_text_name_cell() {
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["name"], "rows": [[42]] },
                "meta": {},
                "success": true
            }],
            "errors": []
        }));
        assert!(matches!(
            envelope_to_tables(envelope),
            Err(DbError::Schema(_))
        ));
    }

    #[test]
    fn reclassify_passes_connection_errors_through() {
        // A transport failure during introspection stays a connection
        // error; only query/type failures are re-tagged as schema.
        let passed = reclassify_schema(DbError::Connection("down".into()));
        assert!(matches!(passed, DbError::Connection(_)));
        let retagged = reclassify_schema(DbError::Query("boom".into()));
        assert!(matches!(retagged, DbError::Schema(_)));
    }

    fn pragma_envelope(rows: &serde_json::Value) -> D1Envelope {
        parse(json!({
            "success": true,
            "result": [{
                "results": {
                    "columns": ["cid", "name", "type", "notnull", "dflt_value", "pk"],
                    "rows": rows
                },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }))
    }

    #[test]
    fn connect_advertises_describe_table_capability() {
        let adapter = D1Adapter::connect(D1Config {
            account_id: "acc".into(),
            database_id: "db".into(),
            api_token: "token".into(),
            base_url: None,
            database_name: None,
        })
        .expect("build adapter");
        assert!(adapter.capabilities().has_describe_table);
    }

    #[test]
    fn connect_advertises_table_ddl_capability() {
        let adapter = D1Adapter::connect(D1Config {
            account_id: "acc".into(),
            database_id: "db".into(),
            api_token: "token".into(),
            base_url: None,
            database_name: None,
        })
        .expect("build adapter");
        assert!(adapter.capabilities().has_table_ddl);
    }

    #[test]
    fn connect_advertises_foreign_keys_capability() {
        let adapter = D1Adapter::connect(D1Config {
            account_id: "acc".into(),
            database_id: "db".into(),
            api_token: "token".into(),
            base_url: None,
            database_name: None,
        })
        .expect("build adapter");
        assert!(adapter.capabilities().has_foreign_keys);
    }

    fn fk_envelope(rows: &serde_json::Value) -> D1Envelope {
        parse(json!({
            "success": true,
            "result": [{
                "results": {
                    "columns": ["id", "seq", "table", "from", "to", "on_update", "on_delete", "match"],
                    "rows": rows
                },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }))
    }

    #[test]
    fn foreign_key_list_maps_a_single_column_reference() {
        // orders.customer_id -> customers.id
        let envelope = fk_envelope(&json!([[
            0,
            0,
            "customers",
            "customer_id",
            "id",
            "NO ACTION",
            "NO ACTION",
            "NONE"
        ]]));
        let raw = envelope_to_raw_fks(envelope).expect("map fk rows");
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].id, 0);
        assert_eq!(raw[0].seq, 0);
        assert_eq!(raw[0].referenced_table, "customers");
        assert_eq!(raw[0].from, "customer_id");
        assert_eq!(raw[0].to.as_deref(), Some("id"));
    }

    #[test]
    fn foreign_key_list_maps_a_null_parent_column_to_none() {
        // A DDL that omits the parent column list stores NULL in `to`;
        // the implicit primary-key reference is resolved later.
        let envelope = fk_envelope(&json!([[
            0,
            0,
            "customers",
            "customer_id",
            null,
            "NO ACTION",
            "NO ACTION",
            "NONE"
        ]]));
        let raw = envelope_to_raw_fks(envelope).expect("map fk rows");
        assert_eq!(raw.len(), 1);
        assert_eq!(raw[0].to, None);
    }

    #[test]
    fn foreign_key_list_maps_composite_key_rows() {
        // A composite key shares one id across rows ordered by seq.
        let envelope = fk_envelope(&json!([
            [0, 0, "parent", "a", "pa", "NO ACTION", "NO ACTION", "NONE"],
            [0, 1, "parent", "b", "pb", "NO ACTION", "NO ACTION", "NONE"]
        ]));
        let raw = envelope_to_raw_fks(envelope).expect("map fk rows");
        assert_eq!(raw.len(), 2);
        assert!(raw
            .iter()
            .all(|r| r.id == 0 && r.referenced_table == "parent"));
        assert_eq!(raw[0].from, "a");
        assert_eq!(raw[1].from, "b");
    }

    #[test]
    fn foreign_key_list_is_empty_for_a_table_without_references() {
        let raw = envelope_to_raw_fks(fk_envelope(&json!([]))).expect("map fk rows");
        assert!(raw.is_empty());
    }

    fn master_envelope(rows: &serde_json::Value) -> D1Envelope {
        parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["type", "sql"], "rows": rows },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }))
    }

    #[test]
    fn table_ddl_emits_create_table_then_indexes_each_terminated() {
        // sqlite_master stores each statement without a trailing `;`.
        let envelope = master_envelope(&json!([
            [
                "table",
                "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT)"
            ],
            ["index", "CREATE INDEX idx_users_email ON users (email)"],
            [
                "index",
                "CREATE UNIQUE INDEX uq_users_email ON users (email)"
            ]
        ]));
        let ddl = envelope_to_table_ddl(&TableInfo::unqualified("users"), envelope).expect("ddl");
        assert_eq!(
            ddl,
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT);\n\
             CREATE INDEX idx_users_email ON users (email);\n\
             CREATE UNIQUE INDEX uq_users_email ON users (email);\n"
        );
    }

    #[test]
    fn table_ddl_without_indexes_is_just_the_create_table() {
        let envelope = master_envelope(&json!([["table", "CREATE TABLE t (id INTEGER)"]]));
        let ddl = envelope_to_table_ddl(&TableInfo::unqualified("t"), envelope).expect("ddl");
        assert_eq!(ddl, "CREATE TABLE t (id INTEGER);\n");
    }

    #[test]
    fn table_ddl_for_missing_table_is_a_query_error() {
        // The query filters an auto-index (NULL sql) out server-side, so a
        // table that does not exist yields zero rows here.
        let envelope = master_envelope(&json!([]));
        let err = envelope_to_table_ddl(&TableInfo::unqualified("ghost"), envelope)
            .expect_err("missing table should fail");
        let DbError::Query(msg) = err else {
            panic!("expected DbError::Query, got {err:?}");
        };
        assert!(
            msg.contains("no such table") && msg.contains("ghost"),
            "unexpected message: {msg}"
        );
    }

    #[test]
    fn table_ddl_with_only_orphan_indexes_still_reports_missing_table() {
        // Defensive: if the table row is absent but index rows arrive, the
        // absence of a CREATE TABLE is what matters — there is nothing to
        // reconstruct, so it is still a missing-table error.
        let envelope = master_envelope(&json!([["index", "CREATE INDEX idx ON gone (x)"]]));
        let err = envelope_to_table_ddl(&TableInfo::unqualified("gone"), envelope)
            .expect_err("no table row should fail");
        assert!(matches!(err, DbError::Query(_)));
    }

    #[test]
    fn table_schema_maps_pragma_rows_with_composite_pk_in_key_order() {
        // Declaration order: sku, order_id, line_no — but the composite
        // key order is (order_id=1, line_no=2), which must win.
        let envelope = pragma_envelope(&json!([
            [0, "sku", "TEXT", 1, "'unknown'", 0],
            [1, "order_id", "INTEGER", 0, null, 1],
            [2, "line_no", "INTEGER", 0, null, 2]
        ]));
        let table = TableInfo::unqualified("order_items");
        let schema = envelope_to_table_schema(&table, envelope).expect("map schema");

        assert_eq!(schema.table, table);
        let names: Vec<&str> = schema.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["sku", "order_id", "line_no"]);
        // cid is 0-based; ordinal is normalised to 1-based.
        let ordinals: Vec<u32> = schema.columns.iter().map(|c| c.ordinal).collect();
        assert_eq!(ordinals, vec![1, 2, 3]);

        let sku = &schema.columns[0];
        assert!(!sku.nullable);
        assert!(!sku.primary_key);
        assert_eq!(sku.default_value.as_deref(), Some("'unknown'"));

        assert!(schema.columns[1].nullable);
        assert!(schema.columns[1].primary_key);
        assert_eq!(schema.columns[1].default_value, None);

        assert_eq!(
            schema.primary_key,
            vec!["order_id".to_owned(), "line_no".to_owned()]
        );
    }

    #[test]
    fn table_schema_maps_empty_declared_type_to_none() {
        // Typeless SQLite columns report "" from PRAGMA table_info.
        let envelope = pragma_envelope(&json!([[0, "anything", "", 0, null, 0]]));
        let table = TableInfo::unqualified("loose");
        let schema = envelope_to_table_schema(&table, envelope).expect("map schema");
        assert_eq!(schema.columns[0].declared_type, None);
        assert!(schema.primary_key.is_empty());
    }

    #[test]
    fn table_schema_for_missing_table_is_a_query_error() {
        // PRAGMA table_info on a missing table returns zero rows rather
        // than an engine error; the adapter synthesises SQLite's message.
        let envelope = pragma_envelope(&json!([]));
        let err = envelope_to_table_schema(&TableInfo::unqualified("ghost"), envelope)
            .expect_err("missing table should fail");
        let DbError::Query(msg) = err else {
            panic!("expected DbError::Query, got {err:?}");
        };
        assert!(
            msg.contains("no such table") && msg.contains("ghost"),
            "unexpected message: {msg}"
        );
    }

    #[test]
    fn blob_array_rejects_null_item() {
        let err = convert_json_value(json!([1, null, 2])).unwrap_err();
        assert!(matches!(err, DbError::TypeConversion(_)));
    }

    fn adapter() -> D1Adapter {
        D1Adapter::connect(D1Config {
            account_id: "acc".into(),
            database_id: "db".into(),
            api_token: "token".into(),
            base_url: None,
            database_name: None,
        })
        .expect("build adapter")
    }

    /// D1 offers per-statement `execute` (ADR-0051) but not atomic restore:
    /// its HTTP `/raw` API has no multi-statement transaction, so the runner
    /// applies statements one at a time.
    #[test]
    fn capabilities_advertise_execute_but_not_atomic_restore() {
        let caps = adapter().capabilities();
        assert!(caps.has_execute);
        assert!(
            !caps.has_atomic_restore,
            "D1 cannot run an atomic multi-statement restore"
        );
    }

    /// The orchestrator must never reach `execute_in_transaction` on D1 (it
    /// gates on `has_atomic_restore`), so the method keeps its default
    /// capability-error impl — asserted here so a future accidental override
    /// without flipping the flag is caught.
    #[tokio::test]
    async fn execute_in_transaction_is_unsupported_on_d1() {
        let err = adapter()
            .execute_in_transaction(&["INSERT INTO t VALUES (1)".to_owned()])
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Capability(_)));
    }

    /// D1 has no engine read-only mode, so the classifier is the whole
    /// guarantee: a write is rejected before `post_raw`, so no HTTP
    /// request is ever made (the adapter is never pointed at a live API).
    #[tokio::test]
    async fn query_read_only_rejects_a_write_without_calling_the_api() {
        let err = adapter()
            .query_read_only("DELETE FROM users", 100)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Query(_)));
        assert!(err.message().contains("read-only"), "message: {err}");
    }

    /// The SQLite dialect must be used, not Postgres: a multi-statement
    /// batch is still rejected pre-network.
    #[tokio::test]
    async fn query_read_only_rejects_a_multi_statement_batch_without_calling_the_api() {
        let err = adapter()
            .query_read_only("SELECT 1; DROP TABLE users", 100)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Query(_)));
    }

    /// The capped parser truncates to `max_rows` instead of erroring past
    /// the workspace cap — the read-only path degrades gracefully.
    #[test]
    fn capped_parser_truncates_to_max_rows() {
        let rows: Vec<serde_json::Value> = (0..50).map(|i| json!([i])).collect();
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["n"], "rows": rows },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }));
        let result = envelope_to_query_result_capped(envelope, 10).expect("capped");
        assert_eq!(result.rows.len(), 10);
        assert_eq!(result.columns.len(), 1);
        assert_eq!(result.rows[0].get(0), Some(&Value::Integer(0)));
    }

    /// A result under the cap is returned whole, with the affected count
    /// preserved from `meta.changes`.
    #[test]
    fn capped_parser_returns_everything_under_the_cap() {
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["id"], "rows": [[1], [2], [3]] },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }));
        let result = envelope_to_query_result_capped(envelope, 100).expect("capped");
        assert_eq!(result.rows.len(), 3);
    }

    /// Past the workspace cap the capped parser does NOT error (unlike
    /// `envelope_to_query_result`): it truncates to `max_rows`.
    #[test]
    fn capped_parser_does_not_error_past_the_workspace_cap() {
        use dbboard_core::MAX_RESULT_ROWS;
        let rows: Vec<serde_json::Value> = (0..=MAX_RESULT_ROWS).map(|i| json!([i])).collect();
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["n"], "rows": rows },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }));
        let result = envelope_to_query_result_capped(envelope, 5).expect("capped, not errored");
        assert_eq!(result.rows.len(), 5);
    }

    /// Exactly at the cap — `MAX_RESULT_ROWS` rows in the envelope must
    /// round-trip successfully.
    #[test]
    fn envelope_at_the_row_cap_succeeds() {
        use dbboard_core::MAX_RESULT_ROWS;
        let rows: Vec<serde_json::Value> = (0..MAX_RESULT_ROWS).map(|i| json!([i])).collect();
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["n"], "rows": rows },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }));
        let result = envelope_to_query_result(envelope).expect("at cap should succeed");
        assert_eq!(result.rows.len(), MAX_RESULT_ROWS);
    }

    /// One past the cap must short-circuit before any cell is converted.
    /// The error message must reference the cap so the UI can guide the
    /// user to add a `LIMIT` clause.
    #[test]
    fn envelope_over_the_row_cap_is_a_query_error() {
        use dbboard_core::MAX_RESULT_ROWS;
        let rows: Vec<serde_json::Value> = (0..=MAX_RESULT_ROWS).map(|i| json!([i])).collect();
        let envelope = parse(json!({
            "success": true,
            "result": [{
                "results": { "columns": ["n"], "rows": rows },
                "meta": { "changes": 0 },
                "success": true
            }],
            "errors": []
        }));
        match envelope_to_query_result(envelope) {
            Err(DbError::Query(msg)) => assert!(
                msg.contains(&MAX_RESULT_ROWS.to_string()),
                "error should mention the cap, got: {msg}"
            ),
            other => panic!("expected Query error, got {other:?}"),
        }
    }
}
