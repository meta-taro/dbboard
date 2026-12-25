//! What the query editor's text may say on a TerminusDB connection.
//!
//! Two forms are accepted, and both only ever become a document read:
//!
//! 1. **A document query** — the JSON object TerminusDB's document API takes:
//!    `{"type": "Product", "query": {"sku": "RG-1"}, "skip": 0, "count": 10}`.
//!    This is the adapter's own native form (no invented language), sent as a
//!    read with [`crate::endpoint::ReadEndpoint::DocumentQuery`].
//! 2. **The browse statement** the app writes for "show the first rows" —
//!    `SELECT * FROM "Product" LIMIT 100;` — which every kind without a form
//!    of its own is handed. Only that exact shape is recognised; it is not a
//!    SQL dialect, and anything more is refused with the form to use instead.
//!
//! WOQL is not accepted. It is TerminusDB's real query language, but the same
//! request that reads can also insert, delete and update, so accepting it would
//! put a classifier back where ADR-0197 has none. A WOQL object is recognised
//! by its `@type` keys and refused by name.

use dbboard_core::{DbError, DbResult};
use serde_json::{json, Map, Value as JsonValue};

/// The keys a document query may carry. Keeping the set closed is defence in
/// depth: a body made only of these keys is not a valid document, so even if
/// the read override were stripped on the way, the server would refuse it as
/// an insert rather than store it.
const QUERY_KEYS: [&str; 4] = ["type", "query", "skip", "count"];

/// A parsed request for documents.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DocumentRead {
    /// The class read, when the text names one.
    pub class: String,
    /// A template to match, or `None` for every document of the class.
    pub template: Option<JsonValue>,
    pub skip: usize,
    pub count: Option<usize>,
}

impl DocumentRead {
    /// The request body for a document query, asking for at most `cap` rows.
    pub(crate) fn body(&self, cap: usize) -> JsonValue {
        let count = self.count.map_or(cap, |c| c.min(cap));
        let mut body = json!({
            "type": self.class,
            "skip": self.skip,
            "count": count,
            "as_list": true,
        });
        if let Some(template) = &self.template {
            body["query"] = template.clone();
        }
        body
    }
}

/// Parse the editor's text.
pub(crate) fn parse(text: &str) -> DbResult<DocumentRead> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        return parse_json(trimmed);
    }
    parse_browse(trimmed).ok_or_else(|| {
        DbError::Query(
            "a TerminusDB query is a document query in JSON, such as \
             {\"type\": \"Product\", \"query\": {\"sku\": \"RG-1\"}}; \
             the only SQL understood is SELECT * FROM \"Class\" LIMIT n"
                .to_owned(),
        )
    })
}

fn parse_json(text: &str) -> DbResult<DocumentRead> {
    let parsed: JsonValue = serde_json::from_str(text)
        .map_err(|e| DbError::Query(format!("the document query is not valid JSON: {e}")))?;
    let Some(object) = parsed.as_object() else {
        return Err(DbError::Query(
            "a document query is a JSON object".to_owned(),
        ));
    };
    if object.keys().any(|k| k.starts_with('@')) {
        return Err(DbError::Query(
            "this looks like WOQL, which is not accepted here because it can write; \
             use a document query such as {\"type\": \"Product\"}"
                .to_owned(),
        ));
    }
    if let Some(unknown) = object.keys().find(|k| !QUERY_KEYS.contains(&k.as_str())) {
        return Err(DbError::Query(format!(
            "`{unknown}` is not part of a document query; use type, query, skip and count"
        )));
    }
    let template = match object.get("query") {
        None => None,
        Some(JsonValue::Object(t)) => Some(JsonValue::Object(t.clone())),
        Some(_) => return Err(DbError::Query("`query` must be a JSON object".to_owned())),
    };
    let class = class_of(object, template.as_ref())?;
    Ok(DocumentRead {
        class,
        template,
        skip: number(object, "skip")?.unwrap_or(0),
        count: number(object, "count")?,
    })
}

/// The class named by `type`, or by the template's `@type`.
fn class_of(object: &Map<String, JsonValue>, template: Option<&JsonValue>) -> DbResult<String> {
    let named = object
        .get("type")
        .or_else(|| template.and_then(|t| t.get("@type")));
    match named {
        Some(JsonValue::String(class)) if !class.is_empty() => Ok(class.clone()),
        Some(_) => Err(DbError::Query("`type` must be a class name".to_owned())),
        None => Err(DbError::Query(
            "a document query names its class: {\"type\": \"Product\"}".to_owned(),
        )),
    }
}

fn number(object: &Map<String, JsonValue>, key: &str) -> DbResult<Option<usize>> {
    match object.get(key) {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| DbError::Query(format!("`{key}` must be a non-negative integer"))),
    }
}

/// `SELECT * FROM "Class" [LIMIT n][;]`, keywords in any case.
fn parse_browse(text: &str) -> Option<DocumentRead> {
    let text = text.strip_suffix(';').unwrap_or(text).trim_end();
    let rest = keyword(text, "SELECT")?;
    let rest = rest.trim_start().strip_prefix('*')?;
    let rest = keyword(rest, "FROM")?;
    let (class, rest) = identifier(rest.trim_start())?;
    let rest = rest.trim();
    let count = if rest.is_empty() {
        None
    } else {
        let digits = keyword(rest, "LIMIT")?.trim();
        Some(digits.parse::<usize>().ok()?)
    };
    Some(DocumentRead {
        class,
        template: None,
        skip: 0,
        count,
    })
}

/// `text` after a leading keyword and the whitespace that must follow it.
fn keyword<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let text = text.trim_start();
    let head = text.get(..word.len())?;
    let rest = &text[word.len()..];
    (head.eq_ignore_ascii_case(word) && rest.starts_with(char::is_whitespace)).then_some(rest)
}

/// A double-quoted identifier (with `""` for a quote) or a bare word.
fn identifier(text: &str) -> Option<(String, &str)> {
    if let Some(quoted) = text.strip_prefix('"') {
        let mut name = String::new();
        let mut chars = quoted.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c != '"' {
                name.push(c);
            } else if matches!(chars.peek(), Some((_, '"'))) {
                name.push('"');
                chars.next();
            } else {
                return (!name.is_empty()).then(|| (name, &quoted[i + 1..]));
            }
        }
        return None;
    }
    let end = text
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(text.len());
    (end > 0).then(|| (text[..end].to_owned(), &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_browse_statement_is_a_class_read() {
        let read = parse("SELECT * FROM \"Product\" LIMIT 100;").unwrap();
        assert_eq!(read.class, "Product");
        assert_eq!(read.count, Some(100));
        assert_eq!(read.template, None);
    }

    #[test]
    fn the_browse_statement_tolerates_case_and_spacing() {
        let read = parse("  select *  from Product  limit 5 ").unwrap();
        assert_eq!((read.class.as_str(), read.count), ("Product", Some(5)));
        assert_eq!(parse("SELECT * FROM \"Product\"").unwrap().count, None);
    }

    #[test]
    fn a_quoted_name_may_hold_a_quote() {
        assert_eq!(
            parse("SELECT * FROM \"Odd\"\"Name\" LIMIT 1")
                .unwrap()
                .class,
            "Odd\"Name"
        );
    }

    #[test]
    fn any_other_sql_is_refused_with_the_form_to_use() {
        for sql in [
            "SELECT name FROM \"Product\"",
            "DELETE FROM \"Product\"",
            "SELECT * FROM \"Product\" WHERE stock > 1",
            "SELECT * FROM \"Product\" LIMIT 1; DROP TABLE x",
        ] {
            let err = parse(sql).unwrap_err();
            assert!(matches!(err, DbError::Query(_)), "{sql}");
            assert!(err.message().contains("document query"), "{sql}");
        }
    }

    #[test]
    fn a_document_query_is_read_whole() {
        let read =
            parse(r#"{"type":"Product","query":{"sku":"RG-1"},"skip":2,"count":3}"#).unwrap();
        assert_eq!(read.class, "Product");
        assert_eq!(read.template, Some(json!({"sku":"RG-1"})));
        assert_eq!((read.skip, read.count), (2, Some(3)));
    }

    #[test]
    fn the_class_may_come_from_the_template() {
        let read = parse(r#"{"query":{"@type":"Product"}}"#).unwrap();
        assert_eq!(read.class, "Product");
    }

    #[test]
    fn a_woql_query_is_refused_by_name() {
        let woql = r#"{"@type":"Select","variables":["X"],"query":{"@type":"Triple"}}"#;
        let err = parse(woql).unwrap_err();
        assert!(err.message().contains("WOQL"), "{}", err.message());
        let insert = r#"{"@type":"InsertDocument","document":{"@type":"Product"}}"#;
        assert!(parse(insert).unwrap_err().message().contains("WOQL"));
    }

    #[test]
    fn unknown_keys_are_refused() {
        let err = parse(r#"{"type":"Product","graph_type":"schema"}"#).unwrap_err();
        assert!(err.message().contains("graph_type"));
    }

    #[test]
    fn a_query_without_a_class_is_refused() {
        assert!(parse(r#"{"query":{"sku":"RG-1"}}"#).is_err());
        assert!(parse(r#"{"type":7}"#).is_err());
        assert!(parse(r#"{"type":"P","count":-1}"#).is_err());
        assert!(parse(r#"{"type":"P","query":[1]}"#).is_err());
        assert!(parse("[1]").is_err());
        assert!(parse("{nope").is_err());
    }

    #[test]
    fn the_body_caps_the_count() {
        let read = parse(r#"{"type":"Product","count":50}"#).unwrap();
        assert_eq!(read.body(10)["count"], 10);
        assert_eq!(read.body(100)["count"], 50);
        let all = parse(r#"{"type":"Product","query":{"sku":"x"}}"#).unwrap();
        let body = all.body(7);
        assert_eq!(body["count"], 7);
        assert_eq!(body["query"], json!({"sku":"x"}));
        assert_eq!(body["as_list"], true);
    }
}
