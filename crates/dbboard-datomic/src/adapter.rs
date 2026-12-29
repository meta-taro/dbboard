//! The `DatabaseAdapter` implementation.
//!
//! A connection names a REST server, the storage alias it was started with,
//! and optionally one database. Without a database it is server-wide, like an
//! account-wide D1 connection: `list_databases` lists the alias's databases
//! and `list_tables` is empty until one is picked.

use async_trait::async_trait;
use dbboard_core::{
    Capabilities, DatabaseAdapter, DbError, DbResult, HistoryReader, IndexInfo, QueryResult,
    TableInfo, TableSchema, MAX_RESULT_ROWS,
};

use crate::cells;
use crate::client::{Client, HttpFailure};
use crate::edn::{self, Edn};
use crate::endpoint::{ReadEndpoint, View};
use crate::guard::{self, CheckedQuery, FindShape, Inputs};
use crate::query::{self, Request};
use crate::schema::{self, Schema, SCHEMA_QUERY};

/// The settings of one connection. The REST API has no authentication, so
/// there is nothing secret here.
#[derive(Debug, Clone)]
pub struct DatomicConfig {
    /// The REST server's root, e.g. `http://localhost:8001`.
    pub base_url: String,
    /// The storage alias the REST server was started with, e.g. `dev`.
    pub storage: String,
    /// One database, or `None` for a server-wide connection.
    pub database: Option<String>,
}

#[derive(Debug)]
pub struct DatomicAdapter {
    pub(crate) client: Client,
    pub(crate) database: Option<String>,
}

impl DatomicAdapter {
    /// Build an adapter from `config`. Performs no I/O — call
    /// [`ping`](DatabaseAdapter::ping) to find out whether it can connect.
    ///
    /// # Errors
    ///
    /// [`DbError::Connection`] when the base URL is unusable or the storage
    /// alias is blank.
    pub fn connect(config: DatomicConfig) -> DbResult<Self> {
        let client = Client::new(&config.base_url, &config.storage)?;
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

    /// Run a checked query against one view of the connection's database.
    pub(crate) async fn run(
        &self,
        view: View,
        query: &CheckedQuery,
        inputs: Vec<Edn>,
        page: (Option<usize>, Option<usize>),
    ) -> Result<Edn, HttpFailure> {
        let db = self.database.clone().unwrap_or_default();
        let endpoint = ReadEndpoint::Query {
            db,
            view,
            query: query.clone(),
            inputs,
            offset: page.0,
            limit: page.1,
        };
        self.client.send(&endpoint).await
    }

    pub(crate) async fn schema(&self) -> DbResult<Schema> {
        self.database()?;
        let query = guard::check_text(SCHEMA_QUERY, Inputs::Adapter)?;
        let answer = self
            .run(View::default(), &query, Vec::new(), (None, None))
            .await
            .map_err(HttpFailure::into_schema)?;
        Ok(Schema::parse(&answer))
    }

    /// The database's current basis `t`.
    pub(crate) async fn basis_t(&self) -> DbResult<u64> {
        let endpoint = ReadEndpoint::Database {
            db: self.database()?.to_owned(),
        };
        let answer = self
            .client
            .send(&endpoint)
            .await
            .map_err(HttpFailure::into_query)?;
        answer
            .get_kw("basis-t")
            .and_then(Edn::as_i64)
            .and_then(|t| u64::try_from(t).ok())
            .ok_or_else(|| DbError::Query("Datomic did not report the database's basis".into()))
    }

    /// The entities of one namespace, at most `limit` of them, by id.
    async fn browse(&self, table: &str, limit: usize) -> DbResult<QueryResult> {
        let schema = self.schema().await?;
        let attributes = schema.table(&TableInfo::unqualified(table))?;
        let columns = schema::columns(&attributes);
        let query = pull_query(&columns, "[?a ...] :where [?e ?a]")?;
        let ids = Edn::Vector(attributes.iter().map(|a| Edn::Int(a.id)).collect());
        let answer = self
            .run(View::default(), &query, vec![ids], (None, Some(limit)))
            .await
            .map_err(HttpFailure::into_query)?;
        Ok(cells::entity_result(&answer, &columns))
    }

    /// Run the editor's text, asking for at most `cap` rows.
    async fn request(&self, text: &str, cap: usize) -> DbResult<QueryResult> {
        self.database()?;
        match query::parse(text)? {
            Request::Browse { table, limit } => {
                self.browse(&table, limit.map_or(cap, |l| l.min(cap))).await
            }
            Request::Datalog {
                query,
                limit,
                offset,
            } => {
                // The REST server pages whatever the answer is, so a single
                // tuple would be cut into its parts. A scalar is sent as a
                // relation, of which one row is enough.
                let page = match query.shape() {
                    FindShape::Relation | FindShape::Collection => (
                        (offset > 0).then_some(offset),
                        Some(limit.map_or(cap, |l| l.min(cap))),
                    ),
                    FindShape::Scalar => (None, Some(1)),
                    FindShape::Tuple => (None, None),
                };
                let answer = self
                    .run(View::default(), &query, Vec::new(), page)
                    .await
                    .map_err(HttpFailure::into_query)?;
                Ok(cells::query_result(&query, &answer))
            }
        }
    }
}

/// `[:find (pull ?e [columns…]) :in $ <rest>]`, checked like any other query.
pub(crate) fn pull_query(columns: &[String], rest: &str) -> DbResult<CheckedQuery> {
    let pattern = Edn::Vector(
        columns
            .iter()
            .map(|c| Edn::keyword(c.trim_start_matches(':')))
            .collect(),
    );
    let text = format!("[:find (pull ?e {}) :in $ {rest}]", edn::write(&pattern));
    guard::check_text(&text, Inputs::Adapter)
}

#[async_trait]
impl DatabaseAdapter for DatomicAdapter {
    fn id(&self) -> &'static str {
        "datomic"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            has_describe_table: true,
            has_list_indexes: true,
            has_list_databases: true,
            has_history: true,
            // Everything write-ish stays off: the crate cannot build a write
            // request (ADR-0199), and advertising `execute` only to refuse it
            // is worse than never offering it.
            ..Capabilities::default()
        }
    }

    async fn ping(&self) -> DbResult<()> {
        let answer = self
            .client
            .send(&ReadEndpoint::Storages)
            .await
            .map_err(HttpFailure::into_connection)?;
        let aliases: Vec<&str> = answer
            .items()
            .unwrap_or_default()
            .iter()
            .filter_map(Edn::as_str)
            .collect();
        if !aliases.contains(&self.client.alias()) {
            return Err(DbError::Connection(format!(
                "this REST server has no storage alias `{}`; it serves: {}",
                self.client.alias(),
                aliases.join(", ")
            )));
        }
        // The alias being served says nothing about the database being there.
        if let Some(db) = &self.database {
            self.client
                .send(&ReadEndpoint::Database { db: db.clone() })
                .await
                .map_err(HttpFailure::into_connection)?;
        }
        Ok(())
    }

    async fn list_databases(&self) -> DbResult<Vec<String>> {
        let answer = self
            .client
            .send(&ReadEndpoint::Databases)
            .await
            .map_err(HttpFailure::into_schema)?;
        let mut names: Vec<String> = answer
            .items()
            .unwrap_or_default()
            .iter()
            .filter_map(Edn::as_str)
            .map(str::to_owned)
            .collect();
        names.sort();
        Ok(names)
    }

    async fn list_tables(&self) -> DbResult<Vec<TableInfo>> {
        if self.database.is_none() {
            return Ok(Vec::new());
        }
        Ok(self.schema().await?.tables())
    }

    async fn query(&self, text: &str) -> DbResult<QueryResult> {
        // One past the cap, so "exactly the cap" and "more" can be told apart.
        let result = self.request(text, MAX_RESULT_ROWS + 1).await?;
        if result.rows.len() > MAX_RESULT_ROWS {
            return Err(dbboard_core::too_many_rows_error());
        }
        Ok(result)
    }

    /// Read-only without a SQL classifier: the trait default would parse the
    /// text as Postgres and refuse every Datalog query. Read-only here is the
    /// endpoint building only `GET`s and the guard admitting only pure
    /// functions, which [`DatabaseAdapter::query`] relies on too.
    async fn query_read_only(&self, text: &str, max_rows: usize) -> DbResult<QueryResult> {
        self.request(text, max_rows).await
    }

    async fn describe_table(&self, table: &TableInfo) -> DbResult<TableSchema> {
        self.schema().await?.describe(table)
    }

    async fn list_indexes(&self, table: &TableInfo) -> DbResult<Vec<IndexInfo>> {
        self.schema().await?.indexes(table)
    }

    fn history(&self) -> Option<&dyn HistoryReader> {
        Some(self)
    }
}

#[cfg(test)]
#[path = "adapter_tests.rs"]
pub(crate) mod tests;
