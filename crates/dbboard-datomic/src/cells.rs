//! Datomic values as cells and rows.
//!
//! A scalar lands in the flat [`Value`] variant it matches; anything with
//! structure — a cardinality-many set, a tuple, a nested map — is a
//! [`Value::Json`] cell, as in the other document adapters. A boolean stays a
//! JSON boolean, since collapsing it to 1/0 would lose that it was one.
//!
//! A ref arrives from `pull` as `{:db/id n}` and is shown as `n`: that is the
//! entity it points at, and the map around it says nothing more. An instant is
//! RFC 3339 text in UTC, how the other history sources print time.

use std::collections::BTreeSet;

use dbboard_core::{Column, QueryResult, Row, Value};
use serde_json::{Map, Value as JsonValue};

use crate::edn::{self, Edn};
use crate::guard::{CheckedQuery, FindShape};
use crate::schema::ID_COLUMN;

/// One cell.
pub(crate) fn cell(value: &Edn) -> Value {
    match value {
        Edn::Nil => Value::Null,
        Edn::Int(n) => Value::Integer(*n),
        Edn::Float(f) => Value::Real(*f),
        Edn::Str(text) => Value::Text(text.clone()),
        Edn::Inst(text) => Value::Text(inst_text(text)),
        // Past i64 or a decimal: text keeps every digit, a float would not.
        Edn::BigInt(digits) | Edn::BigDec(digits) | Edn::Uuid(digits) => {
            Value::Text(digits.clone())
        }
        Edn::Char(c) => Value::Text(c.to_string()),
        Edn::Keyword(_) | Edn::Symbol(_) | Edn::Tagged(..) => Value::Text(edn::write(value)),
        other => match ref_id(other) {
            Some(id) => Value::Integer(id),
            None => Value::Json(to_json(other)),
        },
    }
}

/// A value as JSON, for a structured cell.
pub(crate) fn to_json(value: &Edn) -> JsonValue {
    match value {
        Edn::Nil => JsonValue::Null,
        Edn::Bool(b) => JsonValue::Bool(*b),
        Edn::Int(n) => JsonValue::from(*n),
        Edn::Float(f) => serde_json::Number::from_f64(*f)
            .map_or_else(|| JsonValue::String(edn::write(value)), JsonValue::Number),
        Edn::Str(text) => JsonValue::String(text.clone()),
        Edn::Inst(text) => JsonValue::String(inst_text(text)),
        Edn::BigInt(digits) | Edn::BigDec(digits) | Edn::Uuid(digits) => {
            JsonValue::String(digits.clone())
        }
        Edn::Char(c) => JsonValue::String(c.to_string()),
        Edn::Keyword(_) | Edn::Symbol(_) | Edn::Tagged(..) => JsonValue::String(edn::write(value)),
        Edn::List(items) | Edn::Vector(items) | Edn::Set(items) => {
            JsonValue::Array(items.iter().map(to_json).collect())
        }
        Edn::Map(entries) => match ref_id(value) {
            Some(id) => JsonValue::from(id),
            None => JsonValue::Object(
                entries
                    .iter()
                    .map(|(k, v)| (key_text(k), to_json(v)))
                    .collect::<Map<_, _>>(),
            ),
        },
    }
}

/// The entity id of a ref, `{:db/id n}`.
fn ref_id(value: &Edn) -> Option<i64> {
    match value {
        Edn::Map(entries) if entries.len() == 1 => entity_id(value),
        _ => None,
    }
}

/// A map key as a column or JSON key: a keyword as Datomic prints it, a
/// string as itself, anything else as EDN.
fn key_text(key: &Edn) -> String {
    match key {
        Edn::Str(text) => text.clone(),
        other => edn::write(other),
    }
}

/// An instant as Datomic prints it, with UTC written `Z`.
pub(crate) fn inst_text(text: &str) -> String {
    text.strip_suffix("-00:00")
        .or_else(|| text.strip_suffix("+00:00"))
        .map_or_else(|| text.to_owned(), |t| format!("{t}Z"))
}

/// The rows of a query's answer, by its find shape.
fn rows_of(shape: FindShape, answer: &Edn) -> Vec<Vec<&Edn>> {
    let items = answer.items().unwrap_or_default();
    match (shape, answer) {
        (_, Edn::Nil) => Vec::new(),
        (FindShape::Relation, _) => tuples(items),
        // Sent as a relation (see `CheckedQuery::text`); any one row is the
        // answer, as any one value is for a scalar find.
        (FindShape::Scalar, _) => tuples(items).into_iter().take(1).collect(),
        (FindShape::Collection, _) => items.iter().map(|v| vec![v]).collect(),
        (FindShape::Tuple, _) => vec![items.iter().collect()],
    }
}

fn tuples(items: &[Edn]) -> Vec<Vec<&Edn>> {
    items
        .iter()
        .map(|t| t.items().map_or_else(|| vec![t], |i| i.iter().collect()))
        .collect()
}

/// The result of a checked query.
pub(crate) fn query_result(query: &CheckedQuery, answer: &Edn) -> QueryResult {
    let rows = rows_of(query.shape(), answer);
    if query.single_pull() {
        let maps: Vec<&Edn> = rows.iter().filter_map(|r| r.first().copied()).collect();
        return spread(&maps);
    }
    QueryResult {
        columns: plain_columns(query.columns()),
        rows: rows
            .into_iter()
            .map(|r| Row::new(r.into_iter().map(cell).collect()))
            .collect(),
        ..QueryResult::empty()
    }
}

/// Entity maps spread over columns: `:db/id` first, then every other key by
/// name.
fn spread(maps: &[&Edn]) -> QueryResult {
    let mut keys: BTreeSet<String> = BTreeSet::new();
    let mut has_id = false;
    for map in maps {
        if let Edn::Map(entries) = map {
            for (k, _) in entries {
                let name = key_text(k);
                if name == ID_COLUMN {
                    has_id = true;
                } else {
                    keys.insert(name);
                }
            }
        }
    }
    let names: Vec<String> = has_id
        .then(|| ID_COLUMN.to_owned())
        .into_iter()
        .chain(keys)
        .collect();
    let rows = maps.iter().map(|m| row_over(m, &names)).collect();
    QueryResult {
        columns: plain_columns(&names),
        rows,
        ..QueryResult::empty()
    }
}

fn plain_columns(names: &[String]) -> Vec<Column> {
    names
        .iter()
        .map(|name| Column {
            name: name.clone(),
            declared_type: None,
        })
        .collect()
}

fn row_over(entity: &Edn, columns: &[String]) -> Row {
    Row::new(
        columns
            .iter()
            .map(|c| lookup(entity, c).map_or(Value::Null, cell))
            .collect(),
    )
}

/// The value under a column name, which is a keyword as Datomic prints it.
fn lookup<'a>(entity: &'a Edn, column: &str) -> Option<&'a Edn> {
    match column.strip_prefix(':') {
        Some(name) => entity.get_kw(name),
        None => entity.get(&Edn::string(column)),
    }
}

/// The entity maps of a `pull` answer: `[[{…}] [{…}]]`, or `[{…} {…}]` from
/// a collection find.
pub(crate) fn entities(answer: &Edn) -> Vec<&Edn> {
    answer
        .items()
        .unwrap_or_default()
        .iter()
        .filter_map(|row| match row {
            Edn::Map(_) => Some(row),
            other => other.items()?.first().filter(|m| matches!(m, Edn::Map(_))),
        })
        .collect()
}

/// The `:db/id` of an entity map.
pub(crate) fn entity_id(entity: &Edn) -> Option<i64> {
    entity.get_kw("db/id")?.as_i64()
}

/// An entity as a row over `columns`, or `None` when it has no attribute among
/// them besides its id — which is what a pull answers for an entity that did
/// not exist, or was not of this table, at the time read.
pub(crate) fn entity_row(entity: &Edn, columns: &[String]) -> Option<Row> {
    let present = columns
        .iter()
        .filter(|c| c.as_str() != ID_COLUMN)
        .any(|c| lookup(entity, c).is_some());
    present.then(|| row_over(entity, columns))
}

/// The entities of a `pull` answer as rows over a table's columns, by id.
pub(crate) fn entity_result(answer: &Edn, columns: &[String]) -> QueryResult {
    let mut found: Vec<(i64, Row)> = entities(answer)
        .into_iter()
        .filter_map(|e| Some((entity_id(e)?, entity_row(e, columns)?)))
        .collect();
    found.sort_by_key(|(id, _)| *id);
    QueryResult {
        columns: plain_columns(columns),
        rows: found.into_iter().map(|(_, row)| row).collect(),
        ..QueryResult::empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edn::parse;
    use crate::guard::{check_text, Inputs};
    use serde_json::json;

    fn q(text: &str) -> CheckedQuery {
        check_text(text, Inputs::DatabaseOnly).unwrap()
    }

    fn names(result: &QueryResult) -> Vec<&str> {
        result.columns.iter().map(|c| c.name.as_str()).collect()
    }

    #[test]
    fn scalars_land_in_flat_variants() {
        assert_eq!(cell(&Edn::Nil), Value::Null);
        assert_eq!(cell(&Edn::Int(7)), Value::Integer(7));
        assert_eq!(cell(&Edn::Float(2.5)), Value::Real(2.5));
        assert_eq!(cell(&Edn::string("Ring")), Value::Text("Ring".into()));
        assert_eq!(
            cell(&Edn::keyword("db.type/string")),
            Value::Text(":db.type/string".into())
        );
        assert_eq!(cell(&Edn::Char('N')), Value::Text("N".into()));
        assert_eq!(
            cell(&Edn::BigInt("123456789012345678901".into())),
            Value::Text("123456789012345678901".into())
        );
        assert_eq!(
            cell(&Edn::BigDec("1.10".into())),
            Value::Text("1.10".into())
        );
        assert_eq!(cell(&Edn::Uuid("u-1".into())), Value::Text("u-1".into()));
        // Collapsing a boolean to 1/0 would lose that it was one.
        assert_eq!(cell(&Edn::Bool(true)), Value::Json(json!(true)));
    }

    #[test]
    fn an_instant_is_rfc_3339_in_utc() {
        assert_eq!(
            inst_text("2026-12-28T05:49:59.807-00:00"),
            "2026-12-28T05:49:59.807Z"
        );
        assert_eq!(
            inst_text("2026-12-28T05:49:59.807+00:00"),
            "2026-12-28T05:49:59.807Z"
        );
        assert_eq!(
            inst_text("2026-12-28T14:49:59.807+09:00"),
            "2026-12-28T14:49:59.807+09:00"
        );
        assert_eq!(
            cell(&Edn::Inst("2026-12-28T05:49:59.807-00:00".into())),
            Value::Text("2026-12-28T05:49:59.807Z".into())
        );
    }

    /// A ref comes back from `pull` as a map holding only its entity id; it
    /// is shown as that id.
    #[test]
    fn a_ref_is_its_entity_id() {
        let r = parse("{:db/id 17592186045418}").unwrap();
        assert_eq!(cell(&r), Value::Integer(17_592_186_045_418));
        let many = parse("[{:db/id 1} {:db/id 2}]").unwrap();
        assert_eq!(cell(&many), Value::Json(json!([1, 2])));
    }

    #[test]
    fn collections_are_json() {
        let set = parse("#{\"a\"}").unwrap();
        assert_eq!(cell(&set), Value::Json(json!(["a"])));
        let tuple = parse("[\"RG-1\" 2 :x nil]").unwrap();
        assert_eq!(cell(&tuple), Value::Json(json!(["RG-1", 2, ":x", null])));
        let map = parse("{:a/b 1, \"s\" 2, 3 4}").unwrap();
        assert_eq!(cell(&map), Value::Json(json!({":a/b": 1, "s": 2, "3": 4})));
        assert_eq!(to_json(&Edn::Float(f64::NAN)), json!("##NaN"));
        assert_eq!(
            to_json(&Edn::Tagged("db/fn".into(), Box::new(Edn::Nil))),
            json!("#db/fn nil")
        );
    }

    #[test]
    fn a_relation_is_one_row_per_tuple() {
        let result = query_result(
            &q("[:find ?sku ?qty :where [?e :p/sku ?sku] [?e :p/qty ?qty]]"),
            &parse("[[\"RG-1\" 2] [\"NK-2\" 5]]").unwrap(),
        );
        assert_eq!(names(&result), vec!["?sku", "?qty"]);
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.rows[1].values()[1], Value::Integer(5));
    }

    #[test]
    fn each_find_shape_becomes_rows() {
        let coll = query_result(
            &q("[:find [?s ...] :where [?e :p/sku ?s]]"),
            &parse("[\"NK-2\" \"RG-1\"]").unwrap(),
        );
        assert_eq!((names(&coll), coll.rows.len()), (vec!["?s"], 2));
        let tuple = query_result(
            &q("[:find [?e ?s] :where [?e :p/sku ?s]]"),
            &parse("[1 \"RG-1\"]").unwrap(),
        );
        assert_eq!(tuple.rows.len(), 1);
        assert_eq!(tuple.rows[0].values().len(), 2);
        // A scalar find is sent as a relation; its answer is the first row.
        let scalar = query_result(
            &q("[:find ?s . :where [?e :p/sku ?s]]"),
            &parse("[[\"RG-1\"] [\"NK-2\"]]").unwrap(),
        );
        assert_eq!(scalar.rows.len(), 1);
        assert_eq!(scalar.rows[0].values()[0], Value::Text("RG-1".into()));
        let none = query_result(
            &q("[:find ?s . :where [?e :p/sku ?s]]"),
            &parse("[]").unwrap(),
        );
        assert!(none.rows.is_empty());
    }

    #[test]
    fn a_single_pull_is_spread_over_columns() {
        let result = query_result(
            &q("[:find (pull ?e [*]) :where [?e :p/sku]]"),
            &parse(
                "[[{:db/id 2, :p/sku \"NK-2\", :p/qty 5}] \
                  [{:db/id 1, :p/sku \"RG-1\", :p/name \"Ring\", :p/kind {:db/id 9}}]]",
            )
            .unwrap(),
        );
        assert_eq!(
            names(&result),
            vec![":db/id", ":p/kind", ":p/name", ":p/qty", ":p/sku"]
        );
        assert_eq!(result.rows[0].values()[3], Value::Integer(5));
        assert_eq!(result.rows[0].values()[2], Value::Null);
        assert_eq!(result.rows[1].values()[1], Value::Integer(9));
    }

    #[test]
    fn entity_rows_follow_the_table_s_columns_in_id_order() {
        let columns: Vec<String> = [":db/id", ":p/qty", ":p/sku"].map(String::from).to_vec();
        let answer = parse(
            "[[{:db/id 9, :p/sku \"NK-2\", :other/x 1}] [{:db/id 3, :p/sku \"RG-1\", :p/qty 2}]]",
        )
        .unwrap();
        let result = entity_result(&answer, &columns);
        assert_eq!(names(&result), vec![":db/id", ":p/qty", ":p/sku"]);
        assert_eq!(result.rows[0].values()[0], Value::Integer(3));
        assert_eq!(result.rows[1].values()[1], Value::Null);
        assert_eq!(entities(&answer).len(), 2);
        assert_eq!(entity_id(entities(&answer)[0]), Some(9));
    }

    /// Pulling an entity as of a time before it existed answers its id and
    /// nothing else; that is no row.
    #[test]
    fn an_entity_with_no_attribute_of_the_table_is_no_row() {
        let columns: Vec<String> = [":db/id", ":p/sku"].map(String::from).to_vec();
        assert_eq!(entity_row(&parse("{:db/id 3}").unwrap(), &columns), None);
        assert_eq!(
            entity_row(&parse("{:db/id 3, :q/x 1}").unwrap(), &columns),
            None
        );
        let row = entity_row(&parse("{:db/id 3, :p/sku \"x\"}").unwrap(), &columns).unwrap();
        assert_eq!(row.values()[1], Value::Text("x".into()));
    }
}
