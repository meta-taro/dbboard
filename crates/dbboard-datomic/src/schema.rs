//! Datomic's attributes, read as tables (ADR-0199).
//!
//! Datomic has no tables: an entity is a bag of attributes, and an attribute
//! is named `:namespace/name`. The namespace is how a schema groups them, so
//! it is the table: `product` for `:product/*`, and a row is any entity with
//! at least one attribute in it. The columns are `:db/id` and then the
//! namespace's attributes by name, typed by `:db/valueType`.
//!
//! Datomic's own namespaces (`db`, `db.*`, `fressian`) are not tables, and an
//! attribute with no namespace belongs to none, so it is not shown.

use dbboard_core::{ColumnInfo, DbError, DbResult, IndexInfo, TableInfo, TableSchema};

use crate::edn::Edn;

/// The column that names an entity, as Datomic itself names it in `pull`.
pub(crate) const ID_COLUMN: &str = ":db/id";

/// Every attribute with its type, cardinality and uniqueness, as idents.
pub(crate) const SCHEMA_QUERY: &str = "[:find (pull ?a [:db/id :db/ident \
     {:db/valueType [:db/ident]} {:db/cardinality [:db/ident]} {:db/unique [:db/ident]}]) \
     :where [?a :db/valueType]]";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attribute {
    /// The attribute's entity id.
    pub id: i64,
    /// The ident without its colon: `product/sku`.
    pub ident: String,
    /// The value type without its namespace: `string`, `ref`, `instant`.
    pub value_type: String,
    pub many: bool,
    /// `identity` or `value` for a unique attribute.
    pub unique: Option<String>,
}

impl Attribute {
    /// The column name: the ident as Datomic prints it.
    pub(crate) fn column(&self) -> String {
        format!(":{}", self.ident)
    }

    fn declared_type(&self) -> String {
        if self.many {
            format!("{}, many", self.value_type)
        } else {
            self.value_type.clone()
        }
    }
}

/// The attributes of one database, by ident.
#[derive(Debug, Clone, Default)]
pub(crate) struct Schema {
    attributes: Vec<Attribute>,
}

impl Schema {
    /// Parse the answer of [`SCHEMA_QUERY`].
    pub(crate) fn parse(answer: &Edn) -> Self {
        let mut attributes: Vec<Attribute> = answer
            .items()
            .unwrap_or_default()
            .iter()
            .filter_map(|row| row.items()?.first())
            .filter_map(attribute)
            .collect();
        attributes.sort_by(|a, b| a.ident.cmp(&b.ident));
        Self { attributes }
    }

    /// The tables: every namespace that is not Datomic's own, by name.
    pub(crate) fn tables(&self) -> Vec<TableInfo> {
        let mut names: Vec<&str> = self
            .user_attributes()
            .iter()
            .filter_map(|a| namespace_of(&a.ident))
            .collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().map(TableInfo::unqualified).collect()
    }

    /// The attributes of `table`, by ident.
    pub(crate) fn table(&self, table: &TableInfo) -> DbResult<Vec<&Attribute>> {
        let attributes: Vec<&Attribute> = self
            .user_attributes()
            .into_iter()
            .filter(|a| namespace_of(&a.ident) == Some(table.name.as_str()))
            .collect();
        if attributes.is_empty() {
            return Err(DbError::Schema(format!(
                "no attribute namespace named `{}`",
                table.name
            )));
        }
        Ok(attributes)
    }

    /// The entity id of the attribute named `ident`, Datomic's own included.
    pub(crate) fn id_of(&self, ident: &str) -> Option<i64> {
        self.attributes
            .iter()
            .find(|a| a.ident == ident)
            .map(|a| a.id)
    }

    /// The ident of the attribute with entity id `id`.
    pub(crate) fn ident_of(&self, id: i64) -> Option<&str> {
        self.attributes
            .iter()
            .find(|a| a.id == id)
            .map(|a| a.ident.as_str())
    }

    /// Every attribute outside Datomic's own namespaces, by ident.
    pub(crate) fn user_attributes(&self) -> Vec<&Attribute> {
        self.attributes
            .iter()
            .filter(|a| namespace_of(&a.ident).is_some_and(|ns| !is_system_namespace(ns)))
            .collect()
    }

    /// The table description. No column is declared a primary key: this
    /// adapter cannot write, and a declared key is what turns on in-place
    /// editing elsewhere in the app (ADR-0194). History names `:db/id`
    /// through `HistoryReader::row_key` instead.
    pub(crate) fn describe(&self, table: &TableInfo) -> DbResult<TableSchema> {
        let id = ColumnInfo {
            name: ID_COLUMN.to_owned(),
            declared_type: Some("ref".to_owned()),
            nullable: false,
            primary_key: false,
            ordinal: 1,
            default_value: None,
        };
        let columns = std::iter::once(id)
            .chain(
                self.table(table)?
                    .into_iter()
                    .zip(2u32..)
                    .map(|(a, ordinal)| ColumnInfo {
                        name: a.column(),
                        declared_type: Some(a.declared_type()),
                        // Datomic has no required attributes.
                        nullable: true,
                        primary_key: false,
                        ordinal,
                        default_value: None,
                    }),
            )
            .collect();
        Ok(TableSchema {
            table: table.clone(),
            columns,
            primary_key: Vec::new(),
        })
    }

    /// The unique attributes of `table`, one index each. None is `plain`: an
    /// entity of the namespace may lack the attribute, so it cannot stand in
    /// for a key (ADR-0181).
    pub(crate) fn indexes(&self, table: &TableInfo) -> DbResult<Vec<IndexInfo>> {
        Ok(self
            .table(table)?
            .into_iter()
            .filter_map(|a| {
                let unique = a.unique.as_deref()?;
                Some(IndexInfo {
                    name: format!("{} (unique {unique})", a.column()),
                    columns: vec![a.column()],
                    unique: true,
                    plain: false,
                })
            })
            .collect())
    }
}

/// `product` for `product/sku`; `None` for an ident with no namespace.
pub(crate) fn namespace_of(ident: &str) -> Option<&str> {
    ident.split_once('/').map(|(ns, _)| ns)
}

fn is_system_namespace(ns: &str) -> bool {
    ns == "db" || ns.starts_with("db.") || ns == "fressian"
}

/// `:db/id` and then the attributes' columns, in order.
pub(crate) fn columns(attributes: &[&Attribute]) -> Vec<String> {
    std::iter::once(ID_COLUMN.to_owned())
        .chain(attributes.iter().map(|a| a.column()))
        .collect()
}

/// One pulled attribute entity.
fn attribute(entity: &Edn) -> Option<Attribute> {
    let ident = |key: &str| entity.get_kw(key)?.get_kw("db/ident")?.as_keyword();
    let after_slash = |k: &str| k.split_once('/').map_or(k, |(_, n)| n).to_owned();
    Some(Attribute {
        id: entity.get_kw("db/id")?.as_i64()?,
        ident: entity.get_kw("db/ident")?.as_keyword()?.to_owned(),
        value_type: after_slash(ident("db/valueType")?),
        many: ident("db/cardinality") == Some("db.cardinality/many"),
        unique: ident("db/unique").map(after_slash),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::edn::parse;

    /// The answer of [`SCHEMA_QUERY`] on the scratch `shop` database, cut
    /// down, plus a ref, a many and a tuple attribute.
    pub(crate) fn shop_answer() -> Edn {
        parse(
            "[[{:db/id 101, :db/ident :db/ident, :db/valueType {:db/ident :db.type/keyword}, \
                :db/cardinality {:db/ident :db.cardinality/one}, :db/unique {:db/ident :db.unique/identity}}] \
              [{:db/id 102, :db/ident :db.install/attribute, :db/valueType {:db/ident :db.type/ref}, \
                :db/cardinality {:db/ident :db.cardinality/many}}] \
              [{:db/id 103, :db/ident :fressian/tag, :db/valueType {:db/ident :db.type/keyword}, \
                :db/cardinality {:db/ident :db.cardinality/one}}] \
              [{:db/id 104, :db/ident :product/sku, :db/valueType {:db/ident :db.type/string}, \
                :db/cardinality {:db/ident :db.cardinality/one}, :db/unique {:db/ident :db.unique/identity}}] \
              [{:db/id 105, :db/ident :product/qty, :db/valueType {:db/ident :db.type/long}, \
                :db/cardinality {:db/ident :db.cardinality/one}}] \
              [{:db/id 106, :db/ident :product/name, :db/valueType {:db/ident :db.type/string}, \
                :db/cardinality {:db/ident :db.cardinality/one}}] \
              [{:db/id 107, :db/ident :product/tags, :db/valueType {:db/ident :db.type/string}, \
                :db/cardinality {:db/ident :db.cardinality/many}}] \
              [{:db/id 108, :db/ident :order/product, :db/valueType {:db/ident :db.type/ref}, \
                :db/cardinality {:db/ident :db.cardinality/one}}] \
              [{:db/id 109, :db/ident :order/at, :db/valueType {:db/ident :db.type/instant}, \
                :db/cardinality {:db/ident :db.cardinality/one}, :db/unique {:db/ident :db.unique/value}}] \
              [{:db/id 110, :db/ident :order.line/qty, :db/valueType {:db/ident :db.type/long}, \
                :db/cardinality {:db/ident :db.cardinality/one}}] \
              [{:db/id 111, :db/ident :loose, :db/valueType {:db/ident :db.type/string}, \
                :db/cardinality {:db/ident :db.cardinality/one}}]]",
        )
        .unwrap()
    }

    fn shop() -> Schema {
        Schema::parse(&shop_answer())
    }

    #[test]
    fn a_table_is_an_attribute_namespace_outside_datomic_s_own() {
        let names: Vec<String> = shop().tables().into_iter().map(|t| t.name).collect();
        assert_eq!(names, vec!["order", "order.line", "product"]);
    }

    #[test]
    fn the_columns_are_the_id_then_the_attributes_by_name() {
        let schema = shop();
        let attrs = schema.table(&TableInfo::unqualified("product")).unwrap();
        assert_eq!(
            columns(&attrs),
            vec![
                ":db/id",
                ":product/name",
                ":product/qty",
                ":product/sku",
                ":product/tags"
            ]
        );
    }

    #[test]
    fn an_unknown_table_is_a_schema_error() {
        let err = shop().table(&TableInfo::unqualified("db")).unwrap_err();
        assert!(matches!(err, DbError::Schema(_)));
    }

    #[test]
    fn describe_types_each_column_and_declares_no_key() {
        let described = shop().describe(&TableInfo::unqualified("product")).unwrap();
        assert!(described.primary_key.is_empty());
        assert!(described.columns.iter().all(|c| !c.primary_key));
        let types: Vec<(&str, Option<&str>, bool, u32)> = described
            .columns
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.declared_type.as_deref(),
                    c.nullable,
                    c.ordinal,
                )
            })
            .collect();
        assert_eq!(
            types,
            vec![
                (":db/id", Some("ref"), false, 1),
                (":product/name", Some("string"), true, 2),
                (":product/qty", Some("long"), true, 3),
                (":product/sku", Some("string"), true, 4),
                (":product/tags", Some("string, many"), true, 5),
            ]
        );
    }

    #[test]
    fn unique_attributes_are_the_indexes() {
        let indexes = shop().indexes(&TableInfo::unqualified("order")).unwrap();
        assert_eq!(indexes.len(), 1);
        assert_eq!(indexes[0].name, ":order/at (unique value)");
        assert_eq!(indexes[0].columns, vec![":order/at"]);
        assert!(indexes[0].unique);
        // An entity may lack the attribute, so it cannot stand in for a key.
        assert!(!indexes[0].plain);
        assert!(shop()
            .indexes(&TableInfo::unqualified("product"))
            .unwrap()
            .iter()
            .any(|i| i.name == ":product/sku (unique identity)"));
    }

    #[test]
    fn the_user_attributes_leave_datomic_s_own_out() {
        let schema = shop();
        let idents: Vec<&str> = schema
            .user_attributes()
            .iter()
            .map(|a| a.ident.as_str())
            .collect();
        assert_eq!(
            idents,
            vec![
                "order.line/qty",
                "order/at",
                "order/product",
                "product/name",
                "product/qty",
                "product/sku",
                "product/tags"
            ]
        );
    }

    /// Attribute sets are passed to queries as entity ids, which keep a URL
    /// short where idents would not.
    #[test]
    fn an_attribute_keeps_its_entity_id() {
        let schema = shop();
        let attrs = schema.table(&TableInfo::unqualified("product")).unwrap();
        let ids: Vec<i64> = attrs.iter().map(|a| a.id).collect();
        assert_eq!(ids, vec![106, 105, 104, 107]);
        assert_eq!(schema.id_of("db/ident"), Some(101));
        assert_eq!(schema.ident_of(104), Some("product/sku"));
        assert_eq!(schema.id_of("nope/x"), None);
    }

    #[test]
    fn namespaces() {
        assert_eq!(namespace_of("product/sku"), Some("product"));
        assert_eq!(namespace_of("order.line/qty"), Some("order.line"));
        assert_eq!(namespace_of("loose"), None);
    }

    #[test]
    fn an_answer_that_is_not_a_list_is_an_empty_schema() {
        assert!(Schema::parse(&Edn::Nil).tables().is_empty());
    }
}
