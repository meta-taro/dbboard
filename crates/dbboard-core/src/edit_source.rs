//! Whether the rows a hand-written query returned can be edited, and where an
//! edit would go (ADR-0180).
//!
//! A browse knows its table because dbboard built the statement. A statement
//! someone typed has to be read to find out, and the cost of a wrong answer is
//! lopsided: calling an editable result read-only is an inconvenience, while
//! calling a read-only one editable writes to rows nobody meant to touch. So
//! anything this module cannot prove is a single table, read row for row with
//! its own column names, comes back as a [`NotEditable`] reason instead.
//!
//! The reason is the point as much as the verdict. A result that silently
//! refuses a double-click looks like a bug; one that says why does not.

use serde::Serialize;
use sqlparser::ast::{
    Expr, GroupByExpr, Ident, ObjectName, Query, SelectItem, SetExpr, Statement, TableFactor,
    WildcardAdditionalOptions,
};
use sqlparser::dialect::{Dialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::Parser;

use crate::{SqlDialect, TableInfo};

/// Why the rows of a hand-written query stay read-only. Serialised as a
/// kebab-case code, which the client turns into a sentence in its own
/// language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotEditable {
    /// The connection speaks no SQL dialect dbboard can read.
    NoDialect,
    /// The statement did not parse, so nothing about it is known.
    Unparseable,
    /// Not exactly one plain `SELECT` (several statements, `EXPLAIN`, a set
    /// operation such as `UNION`, `VALUES`, `SELECT … INTO`).
    NotOneSelect,
    /// A `WITH` clause: the rows may come from the clause, not a table.
    CommonTableExpression,
    /// More than one table, or a join: a row on screen is not one row anywhere.
    SeveralTables,
    /// The rows come from a subquery or a function, not a table.
    NotATable,
    /// `DISTINCT`, `GROUP BY` or `HAVING`: a row on screen stands for several.
    Grouped,
    /// A column that is computed or renamed, so it has no column to write to.
    ComputedColumn,
    /// The table declares no primary key, and has no unique index over
    /// non-null columns to stand in for one (ADR-0181), so no `WHERE` can
    /// name one row. The code keeps its name from before indexes counted.
    NoPrimaryKey,
    /// The columns that name a row — the primary key, or the unique index
    /// standing in for it — are not all among the selected columns.
    KeyNotSelected,
}

/// Which of the table's columns the statement selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    /// `SELECT *`, possibly alongside named columns: every column is there.
    All,
    /// Only these columns, by the name the database will report for them.
    Columns(Vec<String>),
}

/// The table a hand-written query read, and the columns it selected from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditSource {
    pub table: TableInfo,
    pub selected: Selected,
}

impl EditSource {
    /// The columns of `key` the statement did not select, in key order.
    /// Empty for `SELECT *`, which selects them all.
    #[must_use]
    pub fn missing_key(&self, key: &[String]) -> Vec<String> {
        match &self.selected {
            Selected::All => Vec::new(),
            Selected::Columns(names) => {
                key.iter().filter(|k| !names.contains(k)).cloned().collect()
            }
        }
    }

    /// Whether every column of the row key (`crate::row_key`) is among the
    /// selected ones, which is what lets each row on screen be written back
    /// to exactly one row.
    ///
    /// # Errors
    ///
    /// [`NotEditable::NoPrimaryKey`] for an empty key,
    /// [`NotEditable::KeyNotSelected`] when a key column is missing.
    pub fn check_key(&self, primary_key: &[String]) -> Result<(), NotEditable> {
        if primary_key.is_empty() {
            return Err(NotEditable::NoPrimaryKey);
        }
        match &self.selected {
            Selected::All => Ok(()),
            Selected::Columns(names) if primary_key.iter().all(|k| names.contains(k)) => Ok(()),
            Selected::Columns(_) => Err(NotEditable::KeyNotSelected),
        }
    }
}

/// Read `sql` and say which table its rows can be written back to.
///
/// # Errors
///
/// A [`NotEditable`] naming the first thing that keeps the rows read-only.
pub fn edit_source(sql: &str, dialect: SqlDialect) -> Result<EditSource, NotEditable> {
    match parse(sql, dialect)?.as_slice() {
        [Statement::Query(query)] => from_query(query, dialect),
        _ => Err(NotEditable::NotOneSelect),
    }
}

/// `sql` with `missing` key columns read after the columns it names, so that
/// its rows can be written back (ADR-0183). `None` when `sql` is not
/// something [`edit_source`] accepts, or there is nothing to add.
///
/// Adding a column to a plain single-table `SELECT` changes no row: there is
/// no `DISTINCT` or `GROUP BY` for it to split, and it goes last, so an
/// `ORDER BY 1` still means what it meant. The statement is printed back
/// from its syntax tree, so its spacing and comments are not kept; it is run
/// for the grid and never shown in the editor.
#[must_use]
pub fn keyed_statement(sql: &str, dialect: SqlDialect, missing: &[String]) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    let mut statements = parse(sql, dialect).ok()?;
    let [Statement::Query(query)] = statements.as_mut_slice() else {
        return None;
    };
    let source = from_query(query, dialect).ok()?;
    if let Selected::Columns(names) = &source.selected {
        let near_miss = |m: &String| names.iter().any(|n| n.eq_ignore_ascii_case(m));
        if missing.iter().any(near_miss) {
            return None;
        }
    }
    let SetExpr::Select(select) = query.body.as_mut() else {
        return None;
    };
    let quote = match dialect {
        SqlDialect::MySql => '`',
        SqlDialect::Postgres | SqlDialect::Sqlite => '"',
    };
    select.projection.extend(missing.iter().map(|column| {
        SelectItem::UnnamedExpr(Expr::Identifier(Ident::with_quote(quote, column.clone())))
    }));
    Some(statements[0].to_string())
}

fn parse(sql: &str, dialect: SqlDialect) -> Result<Vec<Statement>, NotEditable> {
    let parser_dialect: Box<dyn Dialect> = match dialect {
        SqlDialect::Postgres => Box::new(PostgreSqlDialect {}),
        SqlDialect::Sqlite => Box::new(SQLiteDialect {}),
        SqlDialect::MySql => Box::new(MySqlDialect {}),
    };
    Parser::parse_sql(parser_dialect.as_ref(), sql).map_err(|_| NotEditable::Unparseable)
}

fn from_query(query: &Query, dialect: SqlDialect) -> Result<EditSource, NotEditable> {
    if query.with.is_some() {
        return Err(NotEditable::CommonTableExpression);
    }
    if !query.pipe_operators.is_empty() || query.for_clause.is_some() {
        return Err(NotEditable::NotOneSelect);
    }
    let SetExpr::Select(select) = query.body.as_ref() else {
        return Err(NotEditable::NotOneSelect);
    };
    if select.into.is_some() {
        return Err(NotEditable::NotOneSelect);
    }
    if select.distinct.is_some()
        || select.having.is_some()
        || !select.named_window.is_empty()
        || !matches!(&select.group_by, GroupByExpr::Expressions(e, m) if e.is_empty() && m.is_empty())
    {
        return Err(NotEditable::Grouped);
    }
    let [from] = select.from.as_slice() else {
        return Err(if select.from.is_empty() {
            NotEditable::NotATable
        } else {
            NotEditable::SeveralTables
        });
    };
    if !from.joins.is_empty() || !select.lateral_views.is_empty() {
        return Err(NotEditable::SeveralTables);
    }
    let table = table_of(&from.relation, dialect)?;
    let selected = selected_columns(&select.projection, dialect)?;
    Ok(EditSource { table, selected })
}

/// The table in `FROM`, as plain as it was written: no function, no subquery,
/// no point in its history, no sample of it.
fn table_of(relation: &TableFactor, dialect: SqlDialect) -> Result<TableInfo, NotEditable> {
    let TableFactor::Table {
        name,
        args,
        version,
        with_ordinality,
        json_path,
        sample,
        ..
    } = relation
    else {
        return Err(NotEditable::NotATable);
    };
    if args.is_some() || version.is_some() || *with_ordinality || json_path.is_some() {
        return Err(NotEditable::NotATable);
    }
    if sample.is_some() {
        return Err(NotEditable::Grouped);
    }
    table_name(name, dialect)
}

fn table_name(name: &ObjectName, dialect: SqlDialect) -> Result<TableInfo, NotEditable> {
    let parts: Option<Vec<String>> = name
        .0
        .iter()
        .map(|p| p.as_ident().map(|i| folded(i, dialect)))
        .collect();
    match parts.as_deref() {
        Some([table]) => Ok(TableInfo::unqualified(table.clone())),
        Some([schema, table]) => Ok(TableInfo::qualified(schema.clone(), table.clone())),
        _ => Err(NotEditable::NotATable),
    }
}

fn selected_columns(items: &[SelectItem], dialect: SqlDialect) -> Result<Selected, NotEditable> {
    let mut names = Vec::new();
    let mut all = false;
    for item in items {
        match item {
            SelectItem::Wildcard(options) | SelectItem::QualifiedWildcard(_, options) => {
                plain_wildcard(options)?;
                all = true;
            }
            SelectItem::UnnamedExpr(Expr::Identifier(column)) => {
                names.push(folded(column, dialect));
            }
            // `t.id`: the last part is the column; with one table in FROM,
            // the qualifier can only name that table.
            SelectItem::UnnamedExpr(Expr::CompoundIdentifier(parts)) => {
                let column = parts.last().ok_or(NotEditable::ComputedColumn)?;
                names.push(folded(column, dialect));
            }
            _ => return Err(NotEditable::ComputedColumn),
        }
    }
    Ok(if all {
        Selected::All
    } else {
        Selected::Columns(names)
    })
}

/// A `*` that adds, drops, renames or replaces nothing. `* EXCEPT (id)` could
/// drop the key, and `* REPLACE (…)` swaps a column for an expression.
fn plain_wildcard(options: &WildcardAdditionalOptions) -> Result<(), NotEditable> {
    if options.opt_ilike.is_some()
        || options.opt_exclude.is_some()
        || options.opt_except.is_some()
        || options.opt_replace.is_some()
        || options.opt_rename.is_some()
        || options.opt_alias.is_some()
    {
        return Err(NotEditable::ComputedColumn);
    }
    Ok(())
}

/// The name the database itself uses for `ident`. Postgres folds an unquoted
/// identifier to lower case; `MySQL` and `SQLite` keep it as written.
fn folded(ident: &Ident, dialect: SqlDialect) -> String {
    match (dialect, ident.quote_style) {
        (SqlDialect::Postgres, None) => ident.value.to_lowercase(),
        _ => ident.value.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(sql: &str) -> Result<EditSource, NotEditable> {
        edit_source(sql, SqlDialect::Postgres)
    }

    fn reason(sql: &str) -> NotEditable {
        source(sql).expect_err(sql)
    }

    #[test]
    fn select_star_from_one_table_is_editable() {
        let s = source("SELECT * FROM customers WHERE id > 3 ORDER BY id LIMIT 100").unwrap();
        assert_eq!(s.table, TableInfo::unqualified("customers"));
        assert_eq!(s.selected, Selected::All);
        assert_eq!(s.check_key(&["id".into()]), Ok(()));
    }

    #[test]
    fn a_qualified_table_keeps_its_schema_or_database() {
        let s = edit_source("SELECT * FROM shop.customers", SqlDialect::MySql).unwrap();
        assert_eq!(s.table, TableInfo::qualified("shop", "customers"));
    }

    #[test]
    fn named_columns_are_editable_when_they_include_the_key() {
        let s = source("SELECT c.id, name FROM customers AS c").unwrap();
        assert_eq!(
            s.selected,
            Selected::Columns(vec!["id".into(), "name".into()])
        );
        assert_eq!(s.check_key(&["id".into()]), Ok(()));
    }

    #[test]
    fn a_missing_key_column_keeps_the_rows_read_only() {
        let s = source("SELECT name FROM customers").unwrap();
        assert_eq!(
            s.check_key(&["id".into()]),
            Err(NotEditable::KeyNotSelected)
        );
        let s = source("SELECT a FROM t").unwrap();
        assert_eq!(
            s.check_key(&["a".into(), "b".into()]),
            Err(NotEditable::KeyNotSelected)
        );
    }

    #[test]
    fn a_table_with_no_primary_key_stays_read_only() {
        let s = source("SELECT * FROM log").unwrap();
        assert_eq!(s.check_key(&[]), Err(NotEditable::NoPrimaryKey));
    }

    #[test]
    fn postgres_folds_unquoted_names_and_keeps_quoted_ones() {
        let s = source(r#"SELECT ID, "Name" FROM Public."Customers""#).unwrap();
        assert_eq!(s.table, TableInfo::qualified("public", "Customers"));
        assert_eq!(
            s.selected,
            Selected::Columns(vec!["id".into(), "Name".into()])
        );
    }

    #[test]
    fn mysql_keeps_names_as_written() {
        let s = edit_source("SELECT ID FROM Customers", SqlDialect::MySql).unwrap();
        assert_eq!(s.table, TableInfo::unqualified("Customers"));
        // The key is `id`; the result column will be called `ID`. Not the
        // same name, so not editable — the safe side of a near miss.
        assert_eq!(
            s.check_key(&["id".into()]),
            Err(NotEditable::KeyNotSelected)
        );
    }

    #[test]
    fn joins_and_several_tables_stay_read_only() {
        assert_eq!(
            reason("SELECT * FROM a JOIN b ON a.id = b.a_id"),
            NotEditable::SeveralTables
        );
        assert_eq!(reason("SELECT * FROM a, b"), NotEditable::SeveralTables);
    }

    #[test]
    fn grouping_stays_read_only() {
        assert_eq!(reason("SELECT DISTINCT id FROM t"), NotEditable::Grouped);
        assert_eq!(reason("SELECT id FROM t GROUP BY id"), NotEditable::Grouped);
        assert_eq!(
            reason("SELECT id FROM t HAVING id > 1"),
            NotEditable::Grouped
        );
    }

    #[test]
    fn computed_and_renamed_columns_stay_read_only() {
        assert_eq!(
            reason("SELECT count(*) FROM t"),
            NotEditable::ComputedColumn
        );
        assert_eq!(
            reason("SELECT id, upper(name) FROM t"),
            NotEditable::ComputedColumn
        );
        assert_eq!(
            reason("SELECT id AS key FROM t"),
            NotEditable::ComputedColumn
        );
        assert_eq!(reason("SELECT id, 1 FROM t"), NotEditable::ComputedColumn);
    }

    #[test]
    fn subqueries_and_functions_in_from_stay_read_only() {
        assert_eq!(
            reason("SELECT * FROM (SELECT * FROM t) s"),
            NotEditable::NotATable
        );
        assert_eq!(
            reason("SELECT * FROM generate_series(1, 3)"),
            NotEditable::NotATable
        );
        assert_eq!(reason("SELECT 1"), NotEditable::NotATable);
    }

    #[test]
    fn anything_but_one_plain_select_stays_read_only() {
        assert_eq!(
            reason("SELECT * FROM a UNION SELECT * FROM b"),
            NotEditable::NotOneSelect
        );
        assert_eq!(
            reason("SELECT * FROM t; SELECT 1"),
            NotEditable::NotOneSelect
        );
        assert_eq!(reason("EXPLAIN SELECT * FROM t"), NotEditable::NotOneSelect);
        assert_eq!(reason("VALUES (1)"), NotEditable::NotOneSelect);
        assert_eq!(reason("UPDATE t SET a = 1"), NotEditable::NotOneSelect);
        assert_eq!(
            reason("WITH x AS (SELECT * FROM t) SELECT * FROM x"),
            NotEditable::CommonTableExpression
        );
        assert_eq!(reason("SELEC * FRM t"), NotEditable::Unparseable);
    }

    #[test]
    fn a_subquery_in_where_does_not_change_which_rows_are_shown() {
        let s = source("SELECT * FROM t WHERE id IN (SELECT t_id FROM u)").unwrap();
        assert_eq!(s.table, TableInfo::unqualified("t"));
    }

    #[test]
    fn sqlite_reads_the_same_shapes() {
        let s = edit_source("SELECT * FROM notes LIMIT 5", SqlDialect::Sqlite).unwrap();
        assert_eq!(s.table, TableInfo::unqualified("notes"));
    }

    #[test]
    fn the_missing_key_columns_are_the_ones_not_selected() {
        let s = source("SELECT name FROM t").unwrap();
        assert_eq!(
            s.missing_key(&["a".into(), "name".into(), "b".into()]),
            vec!["a", "b"]
        );
        let s = source("SELECT * FROM t").unwrap();
        assert!(s.missing_key(&["id".into()]).is_empty());
    }

    #[test]
    fn a_keyed_statement_reads_the_key_after_the_columns_written() {
        let keyed = keyed_statement(
            "SELECT name, email FROM customers WHERE name LIKE 'a%' ORDER BY 1 LIMIT 5;",
            SqlDialect::Postgres,
            &["id".into()],
        )
        .unwrap();
        assert_eq!(
            keyed,
            r#"SELECT name, email, "id" FROM customers WHERE name LIKE 'a%' ORDER BY 1 LIMIT 5"#
        );
        // What it reads is now editable on its own terms.
        let again = edit_source(&keyed, SqlDialect::Postgres).unwrap();
        assert_eq!(again.check_key(&["id".into()]), Ok(()));
    }

    #[test]
    fn a_keyed_statement_quotes_the_way_the_engine_does() {
        let keyed = keyed_statement(
            "SELECT name FROM Shop",
            SqlDialect::MySql,
            &["ID".into(), "k 2".into()],
        )
        .unwrap();
        assert_eq!(keyed, "SELECT name, `ID`, `k 2` FROM Shop");
        let keyed =
            keyed_statement("SELECT name FROM notes", SqlDialect::Sqlite, &["Id".into()]).unwrap();
        assert_eq!(keyed, r#"SELECT name, "Id" FROM notes"#);
        // A quote inside the name is doubled, not left to end the identifier.
        let keyed =
            keyed_statement("SELECT a FROM t", SqlDialect::Postgres, &[r#"x"y"#.into()]).unwrap();
        assert_eq!(keyed, r#"SELECT a, "x""y" FROM t"#);
    }

    #[test]
    fn no_keyed_statement_for_what_could_not_be_edited_anyway() {
        let pg = SqlDialect::Postgres;
        let id = ["id".to_owned()];
        assert_eq!(
            keyed_statement("SELECT DISTINCT name FROM t", pg, &id),
            None
        );
        assert_eq!(
            keyed_statement("SELECT name FROM a JOIN b ON a.x = b.x", pg, &id),
            None
        );
        assert_eq!(keyed_statement("SELECT upper(name) FROM t", pg, &id), None);
        assert_eq!(
            keyed_statement("SELECT name FROM t; SELECT 1", pg, &id),
            None
        );
        assert_eq!(keyed_statement("SELECT name FROM t", pg, &[]), None);
        // `ID` and `id` are one column to MySQL. Reading both would show the
        // key twice, once under a name the grid does not hold fixed.
        assert_eq!(
            keyed_statement("SELECT ID, name FROM t", SqlDialect::MySql, &id),
            None
        );
    }

    #[test]
    fn reasons_serialise_as_kebab_case_codes() {
        let json = serde_json::to_string(&NotEditable::KeyNotSelected).unwrap();
        assert_eq!(json, "\"key-not-selected\"");
    }
}
