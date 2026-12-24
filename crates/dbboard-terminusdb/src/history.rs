//! TerminusDB's commit graph, read as history (ADR-0197).
//!
//! TerminusDB is versioned the way git is: every write is a commit with an
//! author and a message, and any commit can be read back. So the shapes of
//! [`dbboard_core::history`] fill directly:
//!
//! - the **commit log** is `/api/log`, newest first;
//! - a **diff** is `/api/diff` between two commits, kept to the documents of
//!   one class. An insert or delete carries the whole document; a change
//!   carries only a patch, so the document is read at both commits and the
//!   two rows are compared the way every other history source compares them;
//! - a **row's history** is `/api/history?id=` (the commits that touched one
//!   document), with the document read as of each;
//! - **blame** is the newest such commit for each current document.
//!
//! A document is named by `@id`, which is not declared a primary key (see
//! [`crate::schema::Class::describe`]), so [`HistoryReader::row_key`] names it.
//!
//! Each of these issues one request per document in places, so each is
//! bounded by a constant below rather than by the size of the database.

use async_trait::async_trait;
use dbboard_core::{
    BlameEntry, Column, Commit, CommitDiff, DbError, DbResult, HistoryReader, Row, RowChange,
    RowHistory, RowVersion, TableInfo, Value, MAX_RESULT_ROWS,
};
use serde_json::{json, Value as JsonValue};
use time::OffsetDateTime;

use crate::adapter::TerminusAdapter;
use crate::client::HttpFailure;
use crate::document;
use crate::endpoint::{CommitId, ReadEndpoint, Select};
use crate::schema::ID_COLUMN;

/// Changed documents a diff reads back. Each costs two requests (before and
/// after), so past this the diff is refused rather than issuing hundreds.
const MAX_DIFF_DOCUMENTS: usize = 100;

/// Versions of one document a row history reads, one request each.
const MAX_ROW_VERSIONS: usize = 100;

/// Documents blame answers for, one request each. A class larger than this is
/// blamed for its first documents by `@id`; the rest show no blame rather than
/// the screen waiting on thousands of requests.
const MAX_BLAME_DOCUMENTS: usize = 100;

#[async_trait]
impl HistoryReader for TerminusAdapter {
    async fn commit_log(&self, limit: usize) -> DbResult<Vec<Commit>> {
        let endpoint = ReadEndpoint::Log {
            db: self.database()?.to_owned(),
            start: 0,
            count: limit.min(MAX_RESULT_ROWS),
        };
        let answer = self
            .client
            .send(&endpoint, None)
            .await
            .map_err(HttpFailure::into_query)?;
        Ok(entries(&answer).iter().map(commit).collect())
    }

    async fn row_history(
        &self,
        table: &TableInfo,
        key: &[(String, Value)],
        limit: usize,
    ) -> DbResult<RowHistory> {
        let id = id_from_key(key)?;
        let class = self.class(table).await?;
        let endpoint = ReadEndpoint::History {
            db: self.database()?.to_owned(),
            id: id.clone(),
            count: limit.min(MAX_ROW_VERSIONS),
        };
        let answer = self
            .client
            .send(&endpoint, None)
            .await
            .map_err(HttpFailure::into_query)?;
        let mut versions = Vec::new();
        for entry in entries(&answer) {
            let commit = commit(entry);
            // A commit that deleted the document touched it but holds no
            // version of it, so it has no row to show.
            if let Some(doc) = self.document_at(&commit.hash, &id, &table.name).await? {
                versions.push((commit, doc));
            }
        }
        let docs: Vec<JsonValue> = versions.iter().map(|(_, d)| d.clone()).collect();
        let names = document::column_names(&class.column_names(), &docs);
        Ok(RowHistory {
            columns: columns(&names),
            versions: versions
                .into_iter()
                .map(|(commit, doc)| RowVersion {
                    commit,
                    values: document::row(&doc, &names),
                })
                .collect(),
        })
    }

    async fn diff(&self, table: &TableInfo, from: &str, to: &str) -> DbResult<CommitDiff> {
        let (before, after) = (commit_id(from)?, commit_id(to)?);
        let class = self.class(table).await?;
        let endpoint = ReadEndpoint::Diff {
            db: self.database()?.to_owned(),
        };
        let body = json!({
            "before_data_version": before.as_str(),
            "after_data_version": after.as_str(),
        });
        let answer = self
            .client
            .send(&endpoint, Some(&body))
            .await
            .map_err(HttpFailure::into_query)?;
        let patches = Patches::of_class(&answer, &table.name);
        if patches.changed.len() > MAX_DIFF_DOCUMENTS {
            return Err(DbError::Query(format!(
                "{} documents of `{}` changed between these commits; \
                 the diff shows at most {MAX_DIFF_DOCUMENTS}",
                patches.changed.len(),
                table.name
            )));
        }
        let mut pairs: Vec<(Option<JsonValue>, Option<JsonValue>)> = Vec::new();
        pairs.extend(patches.added.into_iter().map(|d| (None, Some(d))));
        pairs.extend(patches.removed.into_iter().map(|d| (Some(d), None)));
        for id in &patches.changed {
            let old = self.document_at(before.as_str(), id, &table.name).await?;
            let new = self.document_at(after.as_str(), id, &table.name).await?;
            pairs.push((old, new));
        }
        let all: Vec<JsonValue> = pairs
            .iter()
            .flat_map(|(a, b)| a.iter().chain(b.iter()).cloned())
            .collect();
        let names = document::column_names(&class.column_names(), &all);
        let to_row = |d: Option<JsonValue>| d.map(|d| document::row(&d, &names));
        let changes = pairs
            .into_iter()
            .filter_map(|(a, b)| change(to_row(a), to_row(b)))
            .collect();
        Ok(CommitDiff {
            columns: columns(&names),
            changes,
        })
    }

    async fn blame(&self, table: &TableInfo) -> DbResult<Vec<BlameEntry>> {
        let db = self.database()?.to_owned();
        let listing = ReadEndpoint::Documents {
            db: db.clone(),
            at: None,
            select: Select::Class {
                class: table.name.clone(),
                skip: 0,
                count: MAX_BLAME_DOCUMENTS,
            },
        };
        let docs = self
            .client
            .send(&listing, None)
            .await
            .map(document::documents)
            .map_err(HttpFailure::into_query)?;
        let mut blame = Vec::new();
        for id in docs.iter().filter_map(|d| d.get(ID_COLUMN)?.as_str()) {
            let endpoint = ReadEndpoint::History {
                db: db.clone(),
                id: id.to_owned(),
                count: 1,
            };
            let answer = self
                .client
                .send(&endpoint, None)
                .await
                .map_err(HttpFailure::into_query)?;
            if let Some(entry) = entries(&answer).first() {
                blame.push(BlameEntry {
                    key: Row::new(vec![Value::Text(id.to_owned())]),
                    commit: commit(entry),
                });
            }
        }
        Ok(blame)
    }

    /// `@id`, which every document carries and the schema does not declare as
    /// a key, named here so that history works without turning on editing.
    async fn row_key(&self, _table: &TableInfo) -> DbResult<Option<Vec<String>>> {
        Ok(Some(vec![ID_COLUMN.to_owned()]))
    }
}

impl TerminusAdapter {
    /// The document `id` as of commit `at`, if it existed then and is of
    /// `class`.
    async fn document_at(&self, at: &str, id: &str, class: &str) -> DbResult<Option<JsonValue>> {
        let endpoint = ReadEndpoint::Documents {
            db: self.database()?.to_owned(),
            at: Some(commit_id(at)?),
            select: Select::Id(id.to_owned()),
        };
        let docs = self
            .client
            .send(&endpoint, None)
            .await
            .map(document::documents)
            .map_err(HttpFailure::into_query)?;
        Ok(docs.into_iter().find(|d| type_of(d) == Some(class)))
    }
}

/// What one diff answer says about one class.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Patches {
    pub added: Vec<JsonValue>,
    pub removed: Vec<JsonValue>,
    /// `@id`s of documents changed in place.
    pub changed: Vec<String>,
}

impl Patches {
    /// Sort a diff's entries into inserts, deletes and changes of `class`.
    ///
    /// An insert or delete carries its document, so its class is known. A
    /// change carries only an `@id`; it is kept when the id has the class as
    /// its prefix, which is how TerminusDB names documents of every key
    /// strategy (`Product/RG-1`). The document's own type is checked again
    /// when it is read back.
    pub(crate) fn of_class(answer: &JsonValue, class: &str) -> Self {
        let prefix = format!("{class}/");
        let mut patches = Self::default();
        for entry in entries(answer) {
            match entry.get("@op").and_then(JsonValue::as_str) {
                Some("Insert") => patches.added.extend(of_type(entry.get("@insert"), class)),
                Some("Delete") => patches.removed.extend(of_type(entry.get("@delete"), class)),
                _ => {
                    if let Some(id) = entry.get(ID_COLUMN).and_then(JsonValue::as_str) {
                        if id.starts_with(&prefix) {
                            patches.changed.push(id.to_owned());
                        }
                    }
                }
            }
        }
        patches
    }
}

/// Classify one document's change, ignoring the `@id`s of its subdocuments.
///
/// Replacing a document gives each subdocument with a random key a fresh
/// `@id` even when its content is the same, and TerminusDB's own diff then
/// reports an empty patch for it. Comparing the ids would mark that cell as
/// changed when nothing a person wrote did, so they are left out of the
/// comparison; the rows shown keep them.
pub(crate) fn change(before: Option<Row>, after: Option<Row>) -> Option<RowChange> {
    let mut change = RowChange::between(before, after)?;
    if let (Some(b), Some(a)) = (&change.before, &change.after) {
        let changed = dbboard_core::changed_columns(&without_inner_ids(b), &without_inner_ids(a));
        if changed.is_empty() {
            return None;
        }
        change.changed_columns = changed;
    }
    Some(change)
}

fn without_inner_ids(row: &Row) -> Row {
    Row::new(
        row.values()
            .iter()
            .map(|v| match v {
                Value::Json(tree) => Value::Json(strip_ids(tree)),
                other => other.clone(),
            })
            .collect(),
    )
}

fn strip_ids(tree: &JsonValue) -> JsonValue {
    match tree {
        JsonValue::Object(object) => JsonValue::Object(
            object
                .iter()
                .filter(|(k, _)| k.as_str() != ID_COLUMN)
                .map(|(k, v)| (k.clone(), strip_ids(v)))
                .collect(),
        ),
        JsonValue::Array(items) => JsonValue::Array(items.iter().map(strip_ids).collect()),
        other => other.clone(),
    }
}

fn of_type(doc: Option<&JsonValue>, class: &str) -> Option<JsonValue> {
    doc.filter(|d| type_of(d) == Some(class)).cloned()
}

fn type_of(doc: &JsonValue) -> Option<&str> {
    doc.get("@type").and_then(JsonValue::as_str)
}

fn entries(answer: &JsonValue) -> &[JsonValue] {
    answer.as_array().map(Vec::as_slice).unwrap_or_default()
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

fn commit_id(text: &str) -> DbResult<CommitId> {
    CommitId::parse(text.trim())
        .ok_or_else(|| DbError::Query(format!("`{text}` is not a TerminusDB commit identifier")))
}

fn id_from_key(key: &[(String, Value)]) -> DbResult<String> {
    key.iter()
        .find(|(name, _)| name == ID_COLUMN)
        .and_then(|(_, value)| match value {
            Value::Text(id) => Some(id.clone()),
            _ => None,
        })
        .ok_or_else(|| DbError::Query("a document is named by its `@id`".to_owned()))
}

/// One log or history entry as a commit.
pub(crate) fn commit(entry: &JsonValue) -> Commit {
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(JsonValue::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Commit {
        hash: text("identifier"),
        author: text("author"),
        // TerminusDB records an author name and no address.
        email: String::new(),
        date: entry.get("timestamp").map(date).unwrap_or_default(),
        message: text("message"),
    }
}

/// A commit time as RFC 3339 in UTC, to the microsecond.
///
/// TerminusDB sends unix seconds as a decimal with some twenty fractional
/// digits. Read as a float that keeps well under a microsecond of precision at
/// today's timestamps, which is finer than anything a screen shows.
pub(crate) fn date(timestamp: &JsonValue) -> String {
    let Some(seconds) = timestamp.as_f64() else {
        return timestamp.to_string();
    };
    // A float timestamp in range is far inside i128; the cast cannot truncate
    // a value that `from_unix_timestamp_nanos` would accept.
    #[allow(clippy::cast_possible_truncation)]
    let micros = (seconds * 1_000_000.0).round() as i128;
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6]Z"
    );
    OffsetDateTime::from_unix_timestamp_nanos(micros * 1_000)
        .ok()
        .and_then(|t| t.format(&format).ok())
        .unwrap_or_else(|| timestamp.to_string())
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
