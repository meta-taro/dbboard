//! Which columns name exactly one row of a table, so an edit can be saved to
//! it (ADR-0181).
//!
//! The primary key is the obvious answer, but a table without one is not
//! necessarily a table whose rows cannot be told apart: a unique index over
//! columns that can never be `NULL` does the same job. Only that kind counts.
//! A unique index lets any number of rows share `NULL` in a nullable column,
//! one with a `WHERE` clause leaves the rows outside it unconstrained, and
//! one over an expression says nothing about the column it mentions. Each of
//! those would let a `WHERE` built from a row's values match a different row,
//! and the rule for edits is that a wrong "editable" is the expensive mistake
//! (ADR-0180).

use crate::{IndexInfo, TableSchema};

/// The columns an edit's `WHERE` should key on, in order: the primary key if
/// there is one, otherwise the narrowest qualifying unique index. Empty when
/// nothing identifies a row.
///
/// Among qualifying indexes the one with the fewest columns wins, then the
/// first by name, so the answer does not depend on the order an engine
/// happens to list them in.
#[must_use]
pub fn row_key(schema: &TableSchema, indexes: &[IndexInfo]) -> Vec<String> {
    if !schema.primary_key.is_empty() {
        return schema.primary_key.clone();
    }
    indexes
        .iter()
        .filter(|index| identifies_rows(schema, index))
        .min_by(|a, b| {
            a.columns
                .len()
                .cmp(&b.columns.len())
                .then_with(|| a.name.cmp(&b.name))
        })
        .map(|index| index.columns.clone())
        .unwrap_or_default()
}

/// Unique, over plain columns and every row, and none of them nullable.
/// A column the schema does not list is treated as nullable: unknown is no.
fn identifies_rows(schema: &TableSchema, index: &IndexInfo) -> bool {
    index.unique
        && index.plain
        && !index.columns.is_empty()
        && index.columns.iter().all(|name| {
            schema
                .columns
                .iter()
                .any(|column| &column.name == name && !column.nullable)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColumnInfo, TableInfo};

    fn column(name: &str, nullable: bool) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            declared_type: Some("text".into()),
            nullable,
            primary_key: false,
            ordinal: 0,
            default_value: None,
        }
    }

    fn schema(primary_key: &[&str]) -> TableSchema {
        TableSchema {
            table: TableInfo::unqualified("t"),
            columns: vec![
                column("id", false),
                column("code", false),
                column("region", false),
                column("email", true),
            ],
            primary_key: primary_key.iter().map(|&s| s.into()).collect(),
        }
    }

    fn index(name: &str, columns: &[&str], unique: bool, plain: bool) -> IndexInfo {
        IndexInfo {
            name: name.into(),
            columns: columns.iter().map(|&s| s.into()).collect(),
            unique,
            plain,
        }
    }

    fn names(key: &[&str]) -> Vec<String> {
        key.iter().map(|&s| s.into()).collect()
    }

    #[test]
    fn the_primary_key_wins_over_any_index() {
        let indexes = [index("u_code", &["code"], true, true)];
        assert_eq!(row_key(&schema(&["id"]), &indexes), names(&["id"]));
    }

    #[test]
    fn without_a_primary_key_a_unique_index_over_non_null_columns_keys_rows() {
        let indexes = [index("u_code", &["code"], true, true)];
        assert_eq!(row_key(&schema(&[]), &indexes), names(&["code"]));
    }

    #[test]
    fn the_narrowest_index_wins_then_the_first_by_name() {
        let indexes = [
            index("u_wide", &["region", "code"], true, true),
            index("u_z", &["region"], true, true),
            index("u_a", &["code"], true, true),
        ];
        assert_eq!(row_key(&schema(&[]), &indexes), names(&["code"]));
    }

    #[test]
    fn an_index_that_allows_duplicates_does_not_key_rows() {
        let indexes = [index("i_code", &["code"], false, true)];
        assert!(row_key(&schema(&[]), &indexes).is_empty());
    }

    #[test]
    fn a_nullable_column_lets_rows_share_null_so_it_does_not_key_rows() {
        let indexes = [index("u_email", &["email"], true, true)];
        assert!(row_key(&schema(&[]), &indexes).is_empty());
    }

    #[test]
    fn a_partial_or_expression_index_does_not_key_rows() {
        let indexes = [index("u_code_live", &["code"], true, false)];
        assert!(row_key(&schema(&[]), &indexes).is_empty());
    }

    #[test]
    fn a_column_the_schema_does_not_list_counts_as_nullable() {
        let indexes = [index("u_ghost", &["ghost"], true, true)];
        assert!(row_key(&schema(&[]), &indexes).is_empty());
    }

    #[test]
    fn an_index_with_no_columns_left_does_not_key_rows() {
        let indexes = [index("u_expr", &[], true, true)];
        assert!(row_key(&schema(&[]), &indexes).is_empty());
    }

    #[test]
    fn no_key_and_no_index_is_empty() {
        assert!(row_key(&schema(&[]), &[]).is_empty());
    }
}
