//! TerminusDB documents as rows.
//!
//! A document is a JSON object, so the mapping is direct: a scalar lands in
//! the flat [`Value`] variant it matches, and anything with structure — a
//! subdocument, a set, a list — is a [`Value::Json`] cell, as in the Firestore
//! adapter. A boolean stays a JSON boolean for the same reason it does there:
//! collapsing it to 1/0 would lose that it was one.
//!
//! A property a document leaves out (an empty `Optional` or `Set`) is a SQL
//! `NULL`. TerminusDB never stores a JSON `null`, so the two cannot be confused.

use std::collections::BTreeSet;

use dbboard_core::{Column, QueryResult, Row, Value};
use serde_json::Value as JsonValue;

use crate::schema::ID_COLUMN;

/// The key every document carries besides its properties. Its value is the
/// class, which the table already says, so it is not a column.
const TYPE_KEY: &str = "@type";

/// One cell.
pub(crate) fn cell(value: Option<&JsonValue>) -> Value {
    match value {
        None | Some(JsonValue::Null) => Value::Null,
        Some(JsonValue::String(text)) => Value::Text(text.clone()),
        Some(JsonValue::Number(n)) => n.as_i64().map_or_else(
            // Past i64, or a decimal: TerminusDB sends `xsd:decimal` as a
            // JSON number, and a float is the closest flat variant.
            || {
                n.as_f64()
                    .map_or(Value::Json(JsonValue::Number(n.clone())), Value::Real)
            },
            Value::Integer,
        ),
        Some(other) => Value::Json(other.clone()),
    }
}

/// The documents of a read answer. A single document (what a query by `@id`
/// returns) is a list of one.
pub(crate) fn documents(answer: JsonValue) -> Vec<JsonValue> {
    match answer {
        JsonValue::Array(items) => items.into_iter().filter(JsonValue::is_object).collect(),
        object @ JsonValue::Object(_) => vec![object],
        _ => Vec::new(),
    }
}

/// The column names for `docs`: `known` (the class's columns, when the class
/// is known) and then, by name, any key a document has that `known` lacks — so
/// a property added after the schema was read still shows up.
pub(crate) fn column_names(known: &[String], docs: &[JsonValue]) -> Vec<String> {
    let mut names: Vec<String> = if known.is_empty() {
        vec![ID_COLUMN.to_owned()]
    } else {
        known.to_vec()
    };
    let extra: BTreeSet<&str> = docs
        .iter()
        .filter_map(JsonValue::as_object)
        .flat_map(|o| o.keys())
        .map(String::as_str)
        .filter(|k| *k != TYPE_KEY && !names.iter().any(|n| n == k))
        .collect();
    names.extend(extra.into_iter().map(str::to_owned));
    names
}

/// One document as a row over `columns`.
pub(crate) fn row(doc: &JsonValue, columns: &[String]) -> Row {
    Row::new(columns.iter().map(|c| cell(doc.get(c))).collect())
}

pub(crate) fn to_result(docs: &[JsonValue], known: &[String]) -> QueryResult {
    let names = column_names(known, docs);
    let rows = docs.iter().map(|d| row(d, &names)).collect();
    QueryResult {
        columns: names
            .into_iter()
            .map(|name| Column {
                name,
                declared_type: None,
            })
            .collect(),
        rows,
        ..QueryResult::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scalars_land_in_flat_variants() {
        assert_eq!(
            cell(Some(&json!("Rain gauge"))),
            Value::Text("Rain gauge".into())
        );
        assert_eq!(cell(Some(&json!(12))), Value::Integer(12));
        assert_eq!(cell(Some(&json!(2.25))), Value::Real(2.25));
        assert_eq!(cell(Some(&json!(true))), Value::Json(json!(true)));
        assert_eq!(cell(None), Value::Null);
    }

    #[test]
    fn nested_values_stay_trees() {
        let home = json!({"@id":"Person/P1/home/Address/x","@type":"Address","city":"Oslo"});
        assert_eq!(cell(Some(&home)), Value::Json(home.clone()));
        assert_eq!(
            cell(Some(&json!(["a", "b"]))),
            Value::Json(json!(["a", "b"]))
        );
    }

    #[test]
    fn a_number_past_i64_is_a_float() {
        assert_eq!(
            cell(Some(&json!(18_446_744_073_709_551_615_u64))),
            Value::Real(1.844_674_407_370_955_2e19)
        );
    }

    #[test]
    fn known_columns_come_first_and_extras_follow_by_name() {
        let known = vec!["@id".to_owned(), "sku".to_owned()];
        let docs = vec![json!({"@id":"P/1","@type":"P","sku":"1","zeta":1,"alpha":2})];
        assert_eq!(
            column_names(&known, &docs),
            vec!["@id", "sku", "alpha", "zeta"]
        );
    }

    #[test]
    fn a_missing_property_is_null() {
        let columns = vec!["@id".to_owned(), "age".to_owned()];
        let r = row(&json!({"@id":"Person/P2","@type":"Person"}), &columns);
        assert_eq!(r.values(), &[Value::Text("Person/P2".into()), Value::Null]);
    }

    #[test]
    fn a_single_document_answer_is_a_list_of_one() {
        assert_eq!(documents(json!({"@id":"a"})).len(), 1);
        assert_eq!(documents(json!([{"@id":"a"},{"@id":"b"}])).len(), 2);
        assert!(documents(json!("nope")).is_empty());
    }

    #[test]
    fn a_result_has_one_row_per_document() {
        let docs = vec![
            json!({"@id":"Product/RG-1","@type":"Product","sku":"RG-1","stock":12}),
            json!({"@id":"Product/WV-2","@type":"Product","sku":"WV-2","stock":7}),
        ];
        let result = to_result(&docs, &[]);
        let names: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["@id", "sku", "stock"]);
        assert_eq!(result.rows[1].values()[2], Value::Integer(7));
    }
}
