//! The `DatabaseAdapter` implementation.
//!
//! A connection names a server, an organisation (team) and optionally one
//! database. Without a database it is server-wide, like an account-wide D1
//! connection: `list_databases` lists what the user can see and `list_tables`
//! is empty until one is picked.

use async_trait::async_trait;
use dbboard_core::{
    Capabilities, DatabaseAdapter, DbError, DbResult, HistoryReader, QueryResult, TableInfo,
    TableSchema, MAX_RESULT_ROWS,
};
use serde_json::Value as JsonValue;

use crate::client::Client;
use crate::document;
use crate::endpoint::{ReadEndpoint, Select};
use crate::query::{self, DocumentRead};
use crate::schema::{Class, Schema};

/// The organisation every TerminusDB server starts with, and the one a local
/// server's databases live under unless someone made another.
pub const DEFAULT_ORGANIZATION: &str = "admin";

#[derive(Clone)]
pub struct TerminusConfig {
    /// The server root, e.g. `http://127.0.0.1:6363`. Plain http is accepted
    /// only for this machine, because basic auth sends the password itself.
    pub base_url: String,
    /// The organisation (team) the databases belong to; `None` is
    /// [`DEFAULT_ORGANIZATION`].
    pub organization: Option<String>,
    /// One database, or `None` for a server-wide connection.
    pub database: Option<String>,
    pub user: String,
    pub password: String,
}

/// Hand-written so the password never reaches a log line.
impl std::fmt::Debug for TerminusConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminusConfig")
            .field("base_url", &self.base_url)
            .field("organization", &self.organization)
            .field("database", &self.database)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

pub struct TerminusAdapter {
    pub(crate) client: Client,
    pub(crate) database: Option<String>,
}

/// Hand-written so the password never reaches a log line.
impl std::fmt::Debug for TerminusAdapter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminusAdapter")
            .field("client", &self.client)
            .field("database", &self.database)
            .finish()
    }
}

impl TerminusAdapter {
    /// Build an adapter from `config`. Performs no I/O — call
    /// [`ping`](DatabaseAdapter::ping) to find out whether it can connect.
    ///
    /// # Errors
    ///
    /// [`DbError::Connection`] when the base URL is unusable or would send the
    /// password in clear text off this machine.
    pub fn connect(config: TerminusConfig) -> DbResult<Self> {
        let organization = config
            .organization
            .as_deref()
            .map(str::trim)
            .filter(|o| !o.is_empty())
            .unwrap_or(DEFAULT_ORGANIZATION);
        let client = Client::new(
            &config.base_url,
            organization,
            &config.user,
            &config.password,
        )?;
        let database = config
            .database
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty());
        Ok(Self { client, database })
    }

    pub(crate) fn database(&self) -> DbResult<&str> {
        self.database.as_deref().ok_or_else(|| {
            DbError::Query("this connection has no database chosen; pick one first".to_owned())
        })
    }

    pub(crate) async fn schema(&self) -> DbResult<Schema> {
        let db = self.database()?.to_owned();
        let answer = self
            .client
            .send(&ReadEndpoint::Schema { db }, None)
            .await
            .map_err(crate::client::HttpFailure::into_schema)?;
        Ok(Schema::parse(&answer))
    }

    pub(crate) async fn class(&self, table: &TableInfo) -> DbResult<Class> {
        self.schema()
            .await?
            .class(&table.name)
            .cloned()
            .ok_or_else(|| DbError::Schema(format!("no document class named `{}`", table.name)))
    }

    /// Run a document read, asking for at most `cap` documents.
    async fn read(&self, read: &DocumentRead, cap: usize) -> DbResult<Vec<JsonValue>> {
        let db = self.database()?.to_owned();
        let answer = if read.template.is_some() {
            let endpoint = ReadEndpoint::DocumentQuery { db };
            self.client.send(&endpoint, Some(&read.body(cap))).await
        } else {
            // No template: an ordinary GET, which needs no override at all.
            let select = Select::Class {
                class: read.class.clone(),
                skip: read.skip,
                count: read.count.map_or(cap, |c| c.min(cap)),
            };
            let endpoint = ReadEndpoint::Documents {
                db,
                at: None,
                select,
            };
            self.client.send(&endpoint, None).await
        };
        answer
            .map(document::documents)
            .map_err(crate::client::HttpFailure::into_query)
    }

    /// The query result, with the class's columns when the class is known.
    async fn result(&self, read: &DocumentRead, docs: &[JsonValue]) -> DbResult<QueryResult> {
        let known = self
            .schema()
            .await?
            .class(&read.class)
            .map(Class::column_names)
            .unwrap_or_default();
        Ok(document::to_result(docs, &known))
    }
}

#[async_trait]
impl DatabaseAdapter for TerminusAdapter {
    fn id(&self) -> &'static str {
        "terminusdb"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            has_describe_table: true,
            has_list_databases: true,
            has_history: true,
            // Everything write-ish stays off: the crate cannot build a write
            // request (ADR-0197), and advertising `execute` only to refuse it
            // is worse than never offering it.
            ..Capabilities::default()
        }
    }

    async fn ping(&self) -> DbResult<()> {
        self.client
            .send(&ReadEndpoint::Info, None)
            .await
            .map_err(crate::client::HttpFailure::into_connection)?;
        // The server answering says nothing about the database being there.
        if self.database.is_some() {
            self.schema()
                .await
                .map_err(|e| DbError::Connection(e.message().to_owned()))?;
        }
        Ok(())
    }

    async fn list_databases(&self) -> DbResult<Vec<String>> {
        let answer = self
            .client
            .send(&ReadEndpoint::Databases, None)
            .await
            .map_err(crate::client::HttpFailure::into_schema)?;
        Ok(database_names(&answer, self.client.org()))
    }

    async fn list_tables(&self) -> DbResult<Vec<TableInfo>> {
        if self.database.is_none() {
            return Ok(Vec::new());
        }
        Ok(self.schema().await?.tables())
    }

    async fn query(&self, text: &str) -> DbResult<QueryResult> {
        let read = query::parse(text)?;
        // One past the cap, so "exactly the cap" and "more" can be told apart.
        let docs = self.read(&read, MAX_RESULT_ROWS + 1).await?;
        if docs.len() > MAX_RESULT_ROWS {
            return Err(dbboard_core::too_many_rows_error());
        }
        self.result(&read, &docs).await
    }

    /// Read-only without a classifier: the trait default would parse the text
    /// as Postgres and refuse every document query, and read-only does not
    /// depend on the text here anyway, since no request this crate builds can
    /// write.
    async fn query_read_only(&self, text: &str, max_rows: usize) -> DbResult<QueryResult> {
        let read = query::parse(text)?;
        let docs = self.read(&read, max_rows).await?;
        self.result(&read, &docs).await
    }

    async fn describe_table(&self, table: &TableInfo) -> DbResult<TableSchema> {
        Ok(self.class(table).await?.describe(table))
    }

    fn history(&self) -> Option<&dyn HistoryReader> {
        Some(self)
    }
}

/// The names of the databases under `org`, by name.
fn database_names(answer: &JsonValue, org: &str) -> Vec<String> {
    let prefix = format!("{org}/");
    let mut names: Vec<String> = answer
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|db| db.get("path").and_then(JsonValue::as_str))
        .filter_map(|path| path.strip_prefix(&prefix))
        .map(str::to_owned)
        .collect();
    names.sort();
    names
}

#[cfg(test)]
#[path = "adapter_tests.rs"]
pub(crate) mod tests;
