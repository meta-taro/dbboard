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
    Expr, GroupByExpr, Ident, LimitClause, ObjectName, Query, Select, SelectItem, SetExpr,
    Statement, TableFactor, WildcardAdditionalOptions,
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
    let quote = quote_for(dialect);
    select.projection.extend(missing.iter().map(|column| {
        SelectItem::UnnamedExpr(Expr::Identifier(Ident::with_quote(quote, column.clone())))
    }));
    Some(statements[0].to_string())
}

/// One table a read-only statement read, which an editable rewrite of the
/// statement could be built around (ADR-0185).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RewriteTarget {
    pub table: TableInfo,
    /// What the statement calls it: its alias, or its name as written. Two
    /// targets can share a table (a self-join) and are told apart by this.
    pub label: String,
}

/// The tables a statement that [`edit_source`] refused for a join or for
/// grouping read from, in the order it names them. Empty for anything else:
/// a `WITH`, a set operation, a subquery in `FROM` alone, or a refusal for
/// another reason, none of which a rewrite would make editable.
#[must_use]
pub fn rewrite_targets(sql: &str, dialect: SqlDialect) -> Vec<RewriteTarget> {
    let Some((select, _)) = rewritable(sql, dialect) else {
        return Vec::new();
    };
    relations(&select)
        .filter_map(|relation| target_of(relation, dialect))
        .map(|(table, label)| RewriteTarget { table, label })
        .collect()
}

/// `sql` rewritten to read the rows of `target` behind its result, one row
/// per row of the table, so that they can be edited (ADR-0185). `key` is the
/// table's row key; `None` when it is empty or the target is not one of
/// [`rewrite_targets`].
///
/// One table grouped: `SELECT * FROM t WHERE <its WHERE>`, without the
/// grouping. A join: `SELECT * FROM t WHERE key IN (SELECT t.key FROM <the
/// same joins> WHERE <its WHERE>)`, so each row of `t` the join touched comes
/// once. `ORDER BY` and `HAVING` go, since they can name what is no longer
/// selected; a `LIMIT` stays on the outer statement. The result is a
/// different statement with different rows, so it is offered, never run
/// unasked.
#[must_use]
pub fn rewritten_statement(
    sql: &str,
    dialect: SqlDialect,
    target: &RewriteTarget,
    key: &[String],
) -> Option<String> {
    let (select, limit) = rewritable(sql, dialect)?;
    if key.is_empty() {
        return None;
    }
    let relation = relations(&select).find(|r| {
        target_of(r, dialect).is_some_and(|(t, l)| t == target.table && l == target.label)
    })?;
    let filter = select
        .selection
        .as_ref()
        .map(|w| format!(" WHERE {w}"))
        .unwrap_or_default();
    let limit = limit.map(|l| l.to_string()).unwrap_or_default();
    let single = select.from.len() == 1 && select.from[0].joins.is_empty();
    if single {
        return Some(format!("SELECT * FROM {relation}{filter}{limit}"));
    }
    let TableFactor::Table { name, alias, .. } = relation else {
        return None;
    };
    let quote = quote_for(dialect);
    let column = |k: &String| Ident::with_quote(quote, k.clone()).to_string();
    let qualifier = alias
        .as_ref()
        .map_or_else(|| name.to_string(), |a| a.name.to_string());
    let outer: Vec<String> = key.iter().map(column).collect();
    let inner: Vec<String> = key
        .iter()
        .map(|k| format!("{qualifier}.{}", column(k)))
        .collect();
    let lhs = if outer.len() == 1 {
        outer[0].clone()
    } else {
        format!("({})", outer.join(", "))
    };
    let from: Vec<String> = select.from.iter().map(ToString::to_string).collect();
    Some(format!(
        "SELECT * FROM {name} WHERE {lhs} IN (SELECT {} FROM {}{filter}){limit}",
        inner.join(", "),
        from.join(", "),
    ))
}

/// The `SELECT` of a statement refused only for a join or for grouping, with
/// its `LIMIT`.
fn rewritable(sql: &str, dialect: SqlDialect) -> Option<(Select, Option<LimitClause>)> {
    if !matches!(
        edit_source(sql, dialect),
        Err(NotEditable::Grouped | NotEditable::SeveralTables)
    ) {
        return None;
    }
    let statements = parse(sql, dialect).ok()?;
    let [Statement::Query(query)] = statements.as_slice() else {
        return None;
    };
    if query.with.is_some() || query.fetch.is_some() || !query.locks.is_empty() {
        return None;
    }
    let SetExpr::Select(select) = query.body.as_ref() else {
        return None;
    };
    if select.into.is_some() || select.from.is_empty() || !select.lateral_views.is_empty() {
        return None;
    }
    Some((select.as_ref().clone(), query.limit_clause.clone()))
}

fn relations(select: &Select) -> impl Iterator<Item = &TableFactor> {
    select
        .from
        .iter()
        .flat_map(|t| std::iter::once(&t.relation).chain(t.joins.iter().map(|j| &j.relation)))
}

/// A plain table in `FROM`, with what the statement calls it.
fn target_of(relation: &TableFactor, dialect: SqlDialect) -> Option<(TableInfo, String)> {
    let table = table_of(relation, dialect).ok()?;
    let TableFactor::Table { name, alias, .. } = relation else {
        return None;
    };
    let label = alias
        .as_ref()
        .map_or_else(|| name.to_string(), |a| a.name.value.clone());
    Some((table, label))
}

fn quote_for(dialect: SqlDialect) -> char {
    match dialect {
        SqlDialect::MySql => '`',
        SqlDialect::Postgres | SqlDialect::Sqlite => '"',
    }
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

    fn rewrites(sql: &str, key: &[&str]) -> Vec<(String, String)> {
        let key: Vec<String> = key.iter().map(ToString::to_string).collect();
        rewrite_targets(sql, SqlDialect::Postgres)
            .iter()
            .map(|t| {
                let rewritten = rewritten_statement(sql, SqlDialect::Postgres, t, &key).expect(sql);
                (t.label.clone(), rewritten)
            })
            .collect()
    }

    #[test]
    fn a_grouped_table_is_rewritten_to_the_rows_behind_it() {
        assert_eq!(
            rewrites(
                "SELECT DISTINCT city FROM shops WHERE open ORDER BY city LIMIT 50",
                &["id"]
            ),
            [(
                "shops".into(),
                "SELECT * FROM shops WHERE open LIMIT 50".into()
            )]
        );
        assert_eq!(
            rewrites(
                "SELECT city, count(*) FROM shops s GROUP BY city HAVING count(*) > 1",
                &["id"]
            ),
            [("s".into(), "SELECT * FROM shops s".into())]
        );
    }

    #[test]
    fn a_join_offers_each_table_read_through_its_key() {
        let sql = "SELECT o.id, c.name FROM orders o JOIN customers c ON c.id = o.customer_id \
                   WHERE c.vip ORDER BY o.id DESC LIMIT 100";
        let got = rewrites(sql, &["id"]);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].0, "o");
        assert_eq!(
            got[0].1,
            "SELECT * FROM orders WHERE \"id\" IN (SELECT o.\"id\" FROM orders o \
             JOIN customers c ON c.id = o.customer_id WHERE c.vip) LIMIT 100"
        );
        assert_eq!(got[1].0, "c");
        assert!(got[1]
            .1
            .starts_with("SELECT * FROM customers WHERE \"id\" IN (SELECT c.\"id\""));
    }

    #[test]
    fn every_rewrite_is_itself_editable() {
        for sql in [
            "SELECT DISTINCT a FROM t",
            "SELECT * FROM a, b WHERE a.x = b.y",
            "SELECT * FROM t a JOIN t b ON a.parent = b.id",
            "SELECT a.k1, count(*) FROM a JOIN b ON a.k1 = b.k1 GROUP BY a.k1",
        ] {
            for (_, rewritten) in rewrites(sql, &["k1", "k2"]) {
                assert!(source(&rewritten).is_ok(), "{sql} -> {rewritten}");
            }
        }
    }

    #[test]
    fn a_key_of_several_columns_is_compared_as_a_row() {
        let got = rewrites("SELECT * FROM a JOIN b USING (k)", &["k1", "k2"]);
        assert!(
            got[0]
                .1
                .contains("(\"k1\", \"k2\") IN (SELECT a.\"k1\", a.\"k2\" FROM"),
            "{}",
            got[0].1
        );
    }

    #[test]
    fn a_self_join_offers_both_sides_by_alias() {
        let got = rewrites(
            "SELECT * FROM staff e JOIN staff m ON e.manager = m.id",
            &["id"],
        );
        let labels: Vec<&str> = got.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["e", "m"]);
        assert!(got[1]
            .1
            .contains("SELECT m.\"id\" FROM staff e JOIN staff m"));
    }

    #[test]
    fn mysql_quotes_with_backticks() {
        let sql = "SELECT * FROM a JOIN b ON a.id = b.a_id";
        let targets = rewrite_targets(sql, SqlDialect::MySql);
        let got = rewritten_statement(sql, SqlDialect::MySql, &targets[1], &["id".into()]).unwrap();
        assert_eq!(
            got,
            "SELECT * FROM b WHERE `id` IN (SELECT b.`id` FROM a JOIN b ON a.id = b.a_id)"
        );
    }

    #[test]
    fn nothing_is_offered_where_a_rewrite_would_not_help() {
        for sql in [
            "SELECT * FROM t",
            "SELECT id + 1 FROM t",
            "WITH x AS (SELECT 1) SELECT * FROM x JOIN t ON true",
            "SELECT a FROM t UNION SELECT a FROM u",
            "SELECT * FROM (SELECT 1) s, (SELECT 2) u",
            "not sql",
        ] {
            assert!(
                rewrite_targets(sql, SqlDialect::Postgres).is_empty(),
                "{sql}"
            );
        }
        // A subquery joined to a table: only the table is offered.
        let mixed = rewrite_targets(
            "SELECT * FROM (SELECT 1 AS id) s JOIN t ON t.id = s.id",
            SqlDialect::Postgres,
        );
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].label, "t");
    }

    #[test]
    fn no_key_or_a_stranger_target_gives_nothing() {
        let sql = "SELECT DISTINCT a FROM t";
        let target = &rewrite_targets(sql, SqlDialect::Postgres)[0];
        assert_eq!(
            rewritten_statement(sql, SqlDialect::Postgres, target, &[]),
            None
        );
        let stranger = RewriteTarget {
            table: TableInfo::unqualified("u"),
            label: "u".into(),
        };
        assert_eq!(
            rewritten_statement(sql, SqlDialect::Postgres, &stranger, &["id".into()]),
            None
        );
    }
}
