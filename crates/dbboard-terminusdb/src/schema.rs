//! A TerminusDB schema graph, read as tables.
//!
//! Each document class is a table and each of its properties a column, after
//! `@id`, the one column every document has. Unlike Firestore nothing is
//! sampled: TerminusDB keeps a real schema, so a column's type is what the
//! schema declares.
//!
//! Classes that have no documents of their own are left out of the table list:
//! a `@subdocument` lives only inside its parent (and arrives there as a nested
//! value), an `@abstract` class's documents are listed under their concrete
//! class, and an `Enum` is a set of values, not documents. They are still read,
//! because a concrete class inherits properties from them.

use std::collections::{BTreeMap, HashSet};

use dbboard_core::{ColumnInfo, TableInfo, TableSchema};
use serde_json::{Map, Value as JsonValue};

/// The column that names a document. TerminusDB calls it `@id`, and so does
/// every result this adapter returns, so a query and a table agree on it.
pub(crate) const ID_COLUMN: &str = "@id";

/// Inheritance is followed this many levels up. Real schemas are a few levels
/// deep; the bound is there so a cycle cannot loop.
const MAX_INHERITANCE_DEPTH: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Property {
    pub name: String,
    /// The type as the schema spells it: `xsd:integer`, `Optional<xsd:string>`,
    /// `Set<Address>`.
    pub declared_type: String,
    pub nullable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Class {
    pub name: String,
    /// Key fields first, in key order, then the rest by name.
    pub properties: Vec<Property>,
}

impl Class {
    /// `@id` and then every property, in column order.
    pub(crate) fn column_names(&self) -> Vec<String> {
        std::iter::once(ID_COLUMN.to_owned())
            .chain(self.properties.iter().map(|p| p.name.clone()))
            .collect()
    }

    /// The table description. No column is declared a primary key, `@id`
    /// included: this adapter cannot write, and a declared key is what turns
    /// on in-place editing elsewhere in the app (ADR-0194). History names
    /// `@id` through `HistoryReader::row_key` instead.
    pub(crate) fn describe(&self, table: &TableInfo) -> TableSchema {
        let id = ColumnInfo {
            name: ID_COLUMN.to_owned(),
            declared_type: Some("@id".to_owned()),
            nullable: false,
            primary_key: false,
            ordinal: 1,
            default_value: None,
        };
        let columns = std::iter::once(id)
            .chain(
                self.properties
                    .iter()
                    .zip(2u32..)
                    .map(|(p, ordinal)| ColumnInfo {
                        name: p.name.clone(),
                        declared_type: Some(p.declared_type.clone()),
                        nullable: p.nullable,
                        primary_key: false,
                        ordinal,
                        default_value: None,
                    }),
            )
            .collect();
        TableSchema {
            table: table.clone(),
            columns,
            primary_key: Vec::new(),
        }
    }
}

/// The document classes of one schema, by name.
#[derive(Debug, Clone, Default)]
pub(crate) struct Schema {
    classes: BTreeMap<String, Class>,
}

impl Schema {
    /// Parse the answer of a schema-graph read (`as_list=true`).
    pub(crate) fn parse(answer: &JsonValue) -> Self {
        let raw: BTreeMap<&str, &Map<String, JsonValue>> = answer
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .filter_map(JsonValue::as_object)
            .filter_map(|o| Some((o.get("@id")?.as_str()?, o)))
            .collect();
        let classes = raw
            .iter()
            .filter(|(_, o)| is_document_class(o))
            .map(|(name, o)| ((*name).to_owned(), build_class(name, o, &raw)))
            .collect();
        Self { classes }
    }

    pub(crate) fn class(&self, name: &str) -> Option<&Class> {
        self.classes.get(name)
    }

    /// The tables, by class name.
    pub(crate) fn tables(&self) -> Vec<TableInfo> {
        self.classes.keys().map(TableInfo::unqualified).collect()
    }
}

fn is_document_class(object: &Map<String, JsonValue>) -> bool {
    let kind = object.get("@type").and_then(JsonValue::as_str);
    matches!(kind, Some("Class" | "TaggedUnion"))
        && !object.contains_key("@subdocument")
        && !object.contains_key("@abstract")
}

fn build_class(
    name: &str,
    object: &Map<String, JsonValue>,
    raw: &BTreeMap<&str, &Map<String, JsonValue>>,
) -> Class {
    let mut seen = HashSet::new();
    let mut by_name: BTreeMap<String, Property> = BTreeMap::new();
    collect_properties(object, raw, 0, &mut seen, &mut by_name);
    let key_fields = key_fields(object);
    let mut properties: Vec<Property> = key_fields
        .iter()
        .filter_map(|k| by_name.remove(k))
        .collect();
    properties.extend(by_name.into_values());
    Class {
        name: name.to_owned(),
        properties,
    }
}

/// A class's own properties plus those it inherits. The class's own
/// declaration wins over a parent's, which is TerminusDB's rule too.
fn collect_properties(
    object: &Map<String, JsonValue>,
    raw: &BTreeMap<&str, &Map<String, JsonValue>>,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut BTreeMap<String, Property>,
) {
    let tagged_union = object.get("@type").and_then(JsonValue::as_str) == Some("TaggedUnion");
    for (name, spec) in object.iter().filter(|(k, _)| !k.starts_with('@')) {
        out.entry(name.clone()).or_insert_with(|| Property {
            name: name.clone(),
            declared_type: type_label(spec),
            // A tagged union holds exactly one of its properties, so every
            // one of them can be absent.
            nullable: tagged_union || !spec.is_string(),
        });
    }
    if depth >= MAX_INHERITANCE_DEPTH {
        return;
    }
    for parent in parents(object) {
        if seen.insert(parent.to_owned()) {
            if let Some(parent_object) = raw.get(parent) {
                collect_properties(parent_object, raw, depth + 1, seen, out);
            }
        }
    }
}

fn parents(object: &Map<String, JsonValue>) -> Vec<&str> {
    match object.get("@inherits") {
        Some(JsonValue::String(one)) => vec![one.as_str()],
        Some(JsonValue::Array(many)) => many.iter().filter_map(JsonValue::as_str).collect(),
        _ => Vec::new(),
    }
}

fn key_fields(object: &Map<String, JsonValue>) -> Vec<String> {
    object
        .get("@key")
        .and_then(|k| k.get("@fields"))
        .and_then(JsonValue::as_array)
        .map(|fields| {
            fields
                .iter()
                .filter_map(JsonValue::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// A property's type in the schema's own words: a bare class or `xsd:` type,
/// or a family (`Optional`, `Set`, `List`, `Array`, `Cardinality`) wrapped
/// around one.
fn type_label(spec: &JsonValue) -> String {
    match spec {
        JsonValue::String(name) => name.clone(),
        JsonValue::Object(object) => {
            let family = object
                .get("@type")
                .and_then(JsonValue::as_str)
                .unwrap_or("?");
            let inner = object
                .get("@class")
                .map_or_else(|| "?".to_owned(), type_label);
            format!("{family}<{inner}>")
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn shop() -> JsonValue {
        json!([
            {"@type":"@context","@base":"terminusdb:///data/","@schema":"terminusdb:///schema#"},
            {"@id":"Product","@type":"Class","@key":{"@fields":["sku"],"@type":"Lexical"},
             "name":"xsd:string","sku":"xsd:string","stock":"xsd:integer"},
            {"@id":"Address","@type":"Class","@subdocument":[],"@key":{"@type":"Random"},"city":"xsd:string"},
            {"@id":"Person","@type":"Class","@key":{"@type":"Lexical","@fields":["code"]},
             "age":{"@type":"Optional","@class":"xsd:integer"},"code":"xsd:string",
             "home":{"@type":"Optional","@class":"Address"},"tags":{"@type":"Set","@class":"xsd:string"}},
            {"@id":"Colour","@type":"Enum","@value":["red","blue"]},
            {"@id":"Named","@type":"Class","@abstract":[],"label":"xsd:string"},
            {"@id":"Shop","@type":"Class","@inherits":"Named","city":"xsd:string"}
        ])
    }

    #[test]
    fn only_document_classes_are_tables() {
        let names: Vec<String> = Schema::parse(&shop())
            .tables()
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, vec!["Person", "Product", "Shop"]);
    }

    #[test]
    fn key_fields_come_first_after_the_id() {
        let schema = Schema::parse(&shop());
        assert_eq!(
            schema.class("Person").unwrap().column_names(),
            vec!["@id", "code", "age", "home", "tags"]
        );
        assert_eq!(
            schema.class("Product").unwrap().column_names(),
            vec!["@id", "sku", "name", "stock"]
        );
    }

    #[test]
    fn inherited_properties_are_columns() {
        let schema = Schema::parse(&shop());
        assert_eq!(
            schema.class("Shop").unwrap().column_names(),
            vec!["@id", "city", "label"]
        );
    }

    #[test]
    fn an_inheritance_cycle_ends() {
        let schema = Schema::parse(&json!([
            {"@id":"A","@type":"Class","@inherits":"B","a":"xsd:string"},
            {"@id":"B","@type":"Class","@inherits":["A"],"b":"xsd:string"}
        ]));
        assert_eq!(
            schema.class("A").unwrap().column_names(),
            vec!["@id", "a", "b"]
        );
    }

    #[test]
    fn describe_uses_the_declared_types_and_declares_no_key() {
        let schema = Schema::parse(&shop());
        let table = TableInfo::unqualified("Person");
        let described = schema.class("Person").unwrap().describe(&table);
        assert!(described.primary_key.is_empty());
        assert!(described.columns.iter().all(|c| !c.primary_key));
        let types: Vec<(&str, Option<&str>, bool)> = described
            .columns
            .iter()
            .map(|c| (c.name.as_str(), c.declared_type.as_deref(), c.nullable))
            .collect();
        assert_eq!(
            types,
            vec![
                ("@id", Some("@id"), false),
                ("code", Some("xsd:string"), false),
                ("age", Some("Optional<xsd:integer>"), true),
                ("home", Some("Optional<Address>"), true),
                ("tags", Some("Set<xsd:string>"), true),
            ]
        );
        let ordinals: Vec<u32> = described.columns.iter().map(|c| c.ordinal).collect();
        assert_eq!(ordinals, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn every_property_of_a_tagged_union_may_be_absent() {
        let schema = Schema::parse(&json!([
            {"@id":"Shape","@type":"TaggedUnion","circle":"xsd:decimal","square":"xsd:decimal"}
        ]));
        let described = schema
            .class("Shape")
            .unwrap()
            .describe(&TableInfo::unqualified("Shape"));
        assert!(described.columns[1..].iter().all(|c| c.nullable));
    }

    #[test]
    fn an_answer_that_is_not_a_list_is_an_empty_schema() {
        assert!(Schema::parse(&json!({})).tables().is_empty());
    }
}
