//! Datomic's transactions, read as history (ADR-0199).
//!
//! Datomic keeps every assertion and retraction with the transaction that
//! made it, and any `t` can be read back with `:as-of`. There are no authors
//! or messages, so the shapes of [`dbboard_core::history`] are filled the way
//! MariaDB's are (ADR-0189):
//!
//! - a **commit** is a transaction. Its `hash` is the transaction's `t`, the
//!   number `:as-of` takes, its date is `:db/txInstant`, and its message names
//!   the tables it touched (`schema` when it changed an attribute). The
//!   bootstrap transactions Datomic stamps 1970-01-01 are left out.
//! - a **diff** between two `t`s is the entities of the namespace touched
//!   between them, pulled as of each side and compared.
//! - a **row's history** is the entity pulled as of each transaction that
//!   touched one of its attributes in the namespace.
//! - **blame** is the newest such transaction for each current entity.
//!
//! An entity is named by `:db/id`, which is not declared a primary key (see
//! [`crate::schema::Schema::describe`]), so [`HistoryReader::row_key`] names
//! it.
//!
//! Every query here is checked by [`crate::guard`] like a typed one.

use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use dbboard_core::{
    BlameEntry, Column, Commit, CommitDiff, DbError, DbResult, HistoryReader, Row, RowChange,
    RowHistory, RowVersion, TableInfo, Value, MAX_RESULT_ROWS,
};

use crate::adapter::{pull_query, DatomicAdapter};
use crate::cells::{self, inst_text};
use crate::client::HttpFailure;
use crate::edn::Edn;
use crate::endpoint::View;
use crate::guard::{self, CheckedQuery, Inputs};
use crate::schema::{self, Schema, ID_COLUMN};

/// Entities a diff pulls. Their ids go into the URL, so past this the diff is
/// refused rather than the request growing past what a server accepts.
pub(crate) const MAX_DIFF_ENTITIES: usize = 200;

/// Versions of one entity a row history reads, one request each.
const MAX_ROW_VERSIONS: usize = 100;

/// Transaction entity ids are `t` in the transaction partition, whose id is 3:
/// `tx = 3 << 42 | t`.
const TX_PARTITION: u64 = 3 << 42;
const T_MASK: u64 = (1 << 42) - 1;

/// The instant Datomic gives its own bootstrap transactions.
const BOOTSTRAP_INSTANT: &str = "1970-01-01T00:00:00.000";

/// Transactions from `?lo` on, with their instants.
pub(crate) const TX_SINCE: &str =
    "[:find ?tx ?inst :in $ ?lo :where [?tx :db/txInstant ?inst] [(>= ?tx ?lo)]]";
/// The attributes each transaction from `?lo` on touched, among `?a`.
pub(crate) const TOUCHED_SINCE: &str =
    "[:find ?tx ?a :in $ [?a ...] ?lo :where [?e ?a _ ?tx] [(>= ?tx ?lo)]]";
/// The entities touched through `?a` after `?lo`, up to `?hi`.
pub(crate) const TOUCHED_BETWEEN: &str = "[:find ?e :in $ [?a ...] ?lo ?hi \
     :where [?e ?a _ ?tx] [(> ?tx ?lo)] [(<= ?tx ?hi)]]";
/// The transactions that touched entity `?e` through `?a`.
pub(crate) const ENTITY_TXS: &str = "[:find ?tx ?inst :in $ ?e [?a ...] \
     :where [?e ?a _ ?tx] [?tx :db/txInstant ?inst]]";
/// The entities that have an attribute among `?a` now.
pub(crate) const CURRENT_ENTITIES: &str = "[:find ?e :in $ [?a ...] :where [?e ?a]]";
/// The newest transaction that touched each entity through `?a`.
pub(crate) const LATEST_TX: &str = "[:find ?e (max ?tx) :in $ [?a ...] :where [?e ?a _ ?tx]]";

pub(crate) fn internal(text: &str) -> DbResult<CheckedQuery> {
    guard::check_text(text, Inputs::Adapter)
}

pub(crate) fn t_of(tx: u64) -> u64 {
    tx & T_MASK
}

pub(crate) fn tx_of(t: u64) -> u64 {
    TX_PARTITION | (t & T_MASK)
}

/// A commit hash as this history prints it (`t`), or a transaction id.
pub(crate) fn commit_t(text: &str) -> DbResult<u64> {
    let text = text.trim();
    text.parse::<u64>()
        .map(|n| if n >= TX_PARTITION { t_of(n) } else { n })
        .map_err(|_| DbError::Query(format!("`{text}` is not a Datomic transaction (a t)")))
}

fn edn_int(n: u64) -> Edn {
    Edn::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn as_u64(value: &Edn) -> Option<u64> {
    value.as_i64().and_then(|n| u64::try_from(n).ok())
}

/// The tuples of a relation answer.
fn tuples(answer: &Edn) -> impl Iterator<Item = &[Edn]> {
    answer
        .items()
        .unwrap_or_default()
        .iter()
        .filter_map(Edn::items)
}

fn instant_of(value: &Edn) -> String {
    match value {
        Edn::Inst(text) => inst_text(text),
        other => cells::cell(other).to_string(),
    }
}

fn commit(tx: u64, date: String, message: String) -> Commit {
    Commit {
        hash: t_of(tx).to_string(),
        author: String::new(),
        email: String::new(),
        date,
        message,
    }
}

fn columns(names: &[String]) -> Vec<Column> {
    names
        .iter()
        .map(|name| Column {
            name: name.clone(),
            declared_type: None,
        })
        .collect()
}

fn attribute_ids(schema: &Schema, table: &TableInfo) -> DbResult<(Edn, Vec<String>)> {
    let attributes = schema.table(table)?;
    let ids = Edn::Vector(attributes.iter().map(|a| Edn::Int(a.id)).collect());
    Ok((ids, schema::columns(&attributes)))
}

fn id_from_key(key: &[(String, Value)]) -> DbResult<i64> {
    key.iter()
        .find(|(name, _)| name == ID_COLUMN)
        .and_then(|(_, value)| match value {
            Value::Integer(id) => Some(*id),
            Value::Text(text) => text.trim().parse().ok(),
            _ => None,
        })
        .ok_or_else(|| DbError::Query(format!("an entity is named by its `{ID_COLUMN}`")))
}

impl DatomicAdapter {
    async fn history_query(&self, view: View, text: &str, inputs: Vec<Edn>) -> DbResult<Edn> {
        self.run(view, &internal(text)?, inputs, (None, None))
            .await
            .map_err(HttpFailure::into_query)
    }

    /// Transactions from `t` on, by transaction id, bootstrap left out.
    async fn transactions_since(&self, t: u64) -> DbResult<BTreeMap<u64, String>> {
        let answer = self
            .history_query(View::default(), TX_SINCE, vec![edn_int(tx_of(t))])
            .await?;
        Ok(tuples(&answer)
            .filter_map(|row| match row {
                [tx, Edn::Inst(at)] if !at.starts_with(BOOTSTRAP_INSTANT) => {
                    Some((as_u64(tx)?, inst_text(at)))
                }
                _ => None,
            })
            .collect())
    }

    /// The newest `limit` transactions. The log is read in a window below the
    /// basis that widens until it holds enough, so a long-lived database is
    /// not read from its first transaction for a page of ten.
    async fn newest_transactions(&self, limit: usize) -> DbResult<BTreeMap<u64, String>> {
        let basis = self.basis_t().await?;
        let wanted = u64::try_from(limit).unwrap_or(u64::MAX);
        let mut span = wanted.saturating_mul(4).max(256);
        loop {
            let lo = basis.saturating_sub(span);
            let mut found = self.transactions_since(lo).await?;
            if found.len() >= limit || lo == 0 {
                while found.len() > limit {
                    found.pop_first();
                }
                return Ok(found);
            }
            span = span.saturating_mul(4);
        }
    }

    /// The tables each transaction from `lo` on touched, and `schema` for one
    /// that changed an attribute.
    async fn messages(&self, schema: &Schema, lo: u64) -> DbResult<BTreeMap<u64, String>> {
        let mut ids: Vec<Edn> = schema
            .user_attributes()
            .iter()
            .map(|a| Edn::Int(a.id))
            .collect();
        if let Some(ident) = schema.id_of("db/ident") {
            ids.push(Edn::Int(ident));
        }
        let view = View {
            as_of: None,
            history: true,
        };
        let answer = self
            .history_query(view, TOUCHED_SINCE, vec![Edn::Vector(ids), edn_int(lo)])
            .await?;
        let mut touched: BTreeMap<u64, BTreeSet<String>> = BTreeMap::new();
        for row in tuples(&answer) {
            let [tx, attr] = row else { continue };
            let (Some(tx), Some(ident)) =
                (as_u64(tx), attr.as_i64().and_then(|a| schema.ident_of(a)))
            else {
                continue;
            };
            let name = match schema::namespace_of(ident) {
                Some("db") => "schema",
                Some(ns) => ns,
                None => continue,
            };
            touched.entry(tx).or_default().insert(name.to_owned());
        }
        Ok(touched
            .into_iter()
            .map(|(tx, mut names)| {
                let schema_first = names.remove("schema");
                let list: Vec<String> = schema_first
                    .then(|| "schema".to_owned())
                    .into_iter()
                    .chain(names)
                    .collect();
                (tx, list.join(", "))
            })
            .collect())
    }

    /// The entities `ids` as of `t`, as rows over `columns`, by id. An entity
    /// that had no attribute of the table then is absent.
    async fn rows_as_of(
        &self,
        t: u64,
        ids: &[i64],
        columns: &[String],
    ) -> DbResult<BTreeMap<i64, Row>> {
        let query = pull_query(columns, "[?e ...]")?;
        let inputs = vec![Edn::Vector(ids.iter().map(|id| Edn::Int(*id)).collect())];
        let view = View {
            as_of: Some(t),
            history: false,
        };
        let answer = self
            .run(view, &query, inputs, (None, None))
            .await
            .map_err(HttpFailure::into_query)?;
        Ok(cells::entities(&answer)
            .into_iter()
            .filter_map(|e| Some((cells::entity_id(e)?, cells::entity_row(e, columns)?)))
            .collect())
    }
}

const HISTORY: View = View {
    as_of: None,
    history: true,
};

#[async_trait]
impl HistoryReader for DatomicAdapter {
    async fn commit_log(&self, limit: usize) -> DbResult<Vec<Commit>> {
        let limit = limit.min(MAX_RESULT_ROWS);
        if limit == 0 {
            return Ok(Vec::new());
        }
        let schema = self.schema().await?;
        let transactions = self.newest_transactions(limit).await?;
        let Some(lo) = transactions.keys().next().copied() else {
            return Ok(Vec::new());
        };
        let mut messages = self.messages(&schema, lo).await?;
        Ok(transactions
            .into_iter()
            .rev()
            .map(|(tx, date)| commit(tx, date, messages.remove(&tx).unwrap_or_default()))
            .collect())
    }

    async fn row_history(
        &self,
        table: &TableInfo,
        key: &[(String, Value)],
        limit: usize,
    ) -> DbResult<RowHistory> {
        let id = id_from_key(key)?;
        let schema = self.schema().await?;
        let (attrs, names) = attribute_ids(&schema, table)?;
        let answer = self
            .history_query(HISTORY, ENTITY_TXS, vec![Edn::Int(id), attrs])
            .await?;
        let mut touched: Vec<(u64, String)> = tuples(&answer)
            .filter_map(|row| match row {
                [tx, at] => Some((as_u64(tx)?, instant_of(at))),
                _ => None,
            })
            .collect();
        touched.sort_by_key(|(tx, _)| std::cmp::Reverse(*tx));
        touched.dedup_by_key(|(tx, _)| *tx);
        touched.truncate(limit.min(MAX_ROW_VERSIONS));
        let mut versions = Vec::new();
        for (tx, date) in touched {
            // A transaction that retracted the entity touched it but holds no
            // version of it, so it has no row to show.
            if let Some(row) = self.rows_as_of(t_of(tx), &[id], &names).await?.remove(&id) {
                versions.push(RowVersion {
                    commit: commit(tx, date, table.name.clone()),
                    values: row,
                });
            }
        }
        Ok(RowHistory {
            columns: columns(&names),
            versions,
        })
    }

    async fn diff(&self, table: &TableInfo, from: &str, to: &str) -> DbResult<CommitDiff> {
        let (before, after) = (commit_t(from)?, commit_t(to)?);
        let schema = self.schema().await?;
        let (attrs, names) = attribute_ids(&schema, table)?;
        let (lo, hi) = (before.min(after), before.max(after));
        let answer = self
            .history_query(
                HISTORY,
                TOUCHED_BETWEEN,
                vec![attrs, edn_int(tx_of(lo)), edn_int(tx_of(hi))],
            )
            .await?;
        let ids: BTreeSet<i64> = tuples(&answer)
            .filter_map(|row| row.first()?.as_i64())
            .collect();
        if ids.len() > MAX_DIFF_ENTITIES {
            return Err(DbError::Query(format!(
                "{} entities of `{}` changed between these transactions; \
                 the diff shows at most {MAX_DIFF_ENTITIES}",
                ids.len(),
                table.name
            )));
        }
        let ids: Vec<i64> = ids.into_iter().collect();
        let (mut old, mut new) = if ids.is_empty() {
            (BTreeMap::new(), BTreeMap::new())
        } else {
            (
                self.rows_as_of(before, &ids, &names).await?,
                self.rows_as_of(after, &ids, &names).await?,
            )
        };
        let changes = ids
            .iter()
            .filter_map(|id| RowChange::between(old.remove(id), new.remove(id)))
            .collect();
        Ok(CommitDiff {
            columns: columns(&names),
            changes,
        })
    }

    async fn blame(&self, table: &TableInfo) -> DbResult<Vec<BlameEntry>> {
        let schema = self.schema().await?;
        let (attrs, _) = attribute_ids(&schema, table)?;
        let current = self
            .history_query(View::default(), CURRENT_ENTITIES, vec![attrs.clone()])
            .await?;
        let current: BTreeSet<i64> = tuples(&current)
            .filter_map(|row| row.first()?.as_i64())
            .take(MAX_RESULT_ROWS)
            .collect();
        let latest = self.history_query(HISTORY, LATEST_TX, vec![attrs]).await?;
        let latest: BTreeMap<i64, u64> = tuples(&latest)
            .filter_map(|row| match row {
                [e, tx] => Some((e.as_i64()?, as_u64(tx)?)),
                _ => None,
            })
            .filter(|(e, _)| current.contains(e))
            .collect();
        let Some(lo) = latest.values().min().copied() else {
            return Ok(Vec::new());
        };
        let instants = self.transactions_since(t_of(lo)).await?;
        Ok(latest
            .into_iter()
            .map(|(e, tx)| BlameEntry {
                key: Row::new(vec![Value::Integer(e)]),
                commit: commit(
                    tx,
                    instants.get(&tx).cloned().unwrap_or_default(),
                    table.name.clone(),
                ),
            })
            .collect())
    }

    /// `:db/id`, which every entity has and the schema does not declare as a
    /// key, named here so that history works without turning on editing.
    async fn row_key(&self, _table: &TableInfo) -> DbResult<Option<Vec<String>>> {
        Ok(Some(vec![ID_COLUMN.to_owned()]))
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
