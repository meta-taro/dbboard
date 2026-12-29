//! What the query editor's text may say on a Datomic connection.
//!
//! Three forms are accepted, and each becomes one read:
//!
//! 1. **A Datalog query**, in vector form (`[:find ?e :where …]`) or map form
//!    (`{:find [?e] :where […]}`). The adapter supplies the database itself.
//! 2. **The arg-map** of Datomic's client API, `{:query <query> :limit n
//!    :offset n}`. Datalog has no limit of its own, so this is how a query is
//!    bounded; the REST server applies the page.
//! 3. **The browse statement** the app writes for "show the first rows" —
//!    `SELECT * FROM "product" LIMIT 100;`. Only that exact shape is
//!    recognised; it is not a SQL dialect.
//!
//! Every Datalog query goes through [`crate::guard`] before it is accepted.

use dbboard_core::{DbError, DbResult};

use crate::edn::{self, Edn};
use crate::guard::{self, CheckedQuery, Inputs};

/// A parsed request.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Request {
    /// The entities of one attribute namespace.
    Browse { table: String, limit: Option<usize> },
    /// A checked query, with the page it asked for.
    Datalog {
        query: CheckedQuery,
        limit: Option<usize>,
        offset: usize,
    },
}

const HINT: &str = "a Datomic query is Datalog in EDN, such as \
     [:find ?e ?sku :where [?e :product/sku ?sku]], or bounded as \
     {:query [:find …] :limit 100}; the only SQL understood is \
     SELECT * FROM \"namespace\" LIMIT n";

/// Parse the editor's text.
pub(crate) fn parse(text: &str) -> DbResult<Request> {
    let trimmed = text.trim();
    if trimmed.starts_with(['[', '{']) {
        let form = edn::parse(trimmed)
            .map_err(|e| DbError::Query(format!("the query is not EDN this adapter reads: {e}")))?;
        return datalog(&form);
    }
    parse_browse(trimmed).ok_or_else(|| DbError::Query(HINT.to_owned()))
}

fn datalog(form: &Edn) -> DbResult<Request> {
    let Some(query) = form.get_kw("query") else {
        return Ok(Request::Datalog {
            query: guard::check(form, Inputs::DatabaseOnly)?,
            limit: None,
            offset: 0,
        });
    };
    let Edn::Map(entries) = form else {
        unreachable!("only a map has a :query entry");
    };
    for (key, _) in entries {
        match key.as_keyword() {
            Some("query" | "limit" | "offset") => {}
            Some("args") => {
                return Err(DbError::Query(
                    ":args is not accepted: the adapter passes the database itself, \
                     so write constants into the query"
                        .to_owned(),
                ))
            }
            _ => {
                return Err(DbError::Query(format!(
                    "`{key}` is not accepted in the arg-map; use :query, :limit and :offset"
                )))
            }
        }
    }
    Ok(Request::Datalog {
        query: guard::check(query, Inputs::DatabaseOnly)?,
        limit: count(form, "limit")?,
        offset: count(form, "offset")?.unwrap_or(0),
    })
}

fn count(form: &Edn, key: &str) -> DbResult<Option<usize>> {
    match form.get_kw(key) {
        None => Ok(None),
        Some(value) => value
            .as_i64()
            .and_then(|n| usize::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| DbError::Query(format!(":{key} must be a non-negative integer"))),
    }
}

/// `SELECT * FROM "namespace" [LIMIT n][;]`, keywords in any case.
fn parse_browse(text: &str) -> Option<Request> {
    let text = text.strip_suffix(';').unwrap_or(text).trim_end();
    let rest = keyword(text, "SELECT")?;
    let rest = rest.trim_start().strip_prefix('*')?;
    let rest = keyword(rest, "FROM")?;
    let (table, rest) = identifier(rest.trim_start())?;
    let rest = rest.trim();
    let limit = if rest.is_empty() {
        None
    } else {
        Some(keyword(rest, "LIMIT")?.trim().parse::<usize>().ok()?)
    };
    Some(Request::Browse { table, limit })
}

/// `text` after a leading keyword and the whitespace that must follow it.
fn keyword<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let text = text.trim_start();
    let head = text.get(..word.len())?;
    let rest = &text[word.len()..];
    (head.eq_ignore_ascii_case(word) && rest.starts_with(char::is_whitespace)).then_some(rest)
}

/// A double-quoted identifier (with `""` for a quote) or a bare name, which
/// may hold the dots of a nested namespace.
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
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-')))
        .unwrap_or(text.len());
    (end > 0).then(|| (text[..end].to_owned(), &text[end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::FindShape;

    fn datalog(text: &str) -> (CheckedQuery, Option<usize>, usize) {
        match parse(text).unwrap_or_else(|e| panic!("{text}: {}", e.message())) {
            Request::Datalog {
                query,
                limit,
                offset,
            } => (query, limit, offset),
            other @ Request::Browse { .. } => panic!("{text} became {other:?}"),
        }
    }

    #[test]
    fn a_vector_query_is_datalog() {
        let (query, limit, offset) = datalog("[:find ?e :where [?e :product/sku]]");
        assert_eq!(query.text(), "[:find ?e :where [?e :product/sku]]");
        assert_eq!((limit, offset), (None, 0));
    }

    #[test]
    fn a_map_query_is_datalog() {
        let (query, _, _) = datalog("{:find [?e] :where [[?e :product/sku]]}");
        assert_eq!(query.shape(), FindShape::Relation);
    }

    /// The arg-map Datomic's client API takes: the query under `:query`, and
    /// the page under `:limit` and `:offset`. It is how a Datalog query is
    /// bounded, since Datalog itself has no limit.
    #[test]
    fn the_arg_map_carries_the_page() {
        let (query, limit, offset) =
            datalog("{:query [:find ?e :where [?e :product/sku]] :limit 100 :offset 20}");
        assert_eq!(query.text(), "[:find ?e :where [?e :product/sku]]");
        assert_eq!((limit, offset), (Some(100), 20));
        let (_, limit, _) = datalog("{:query {:find [?e] :where [[?e :a/b]]}}");
        assert_eq!(limit, None);
    }

    #[test]
    fn the_arg_map_takes_no_args_of_its_own() {
        let err = parse("{:query [:find ?e :in $ ?x :where [?e :a/b ?x]] :args [1]}").unwrap_err();
        assert!(err.message().contains(":args"), "{}", err.message());
        assert!(parse("{:query [:find ?e :where [?e :a/b]] :timeout 5}").is_err());
        assert!(parse("{:query [:find ?e :where [?e :a/b]] :limit -1}").is_err());
        assert!(parse("{:query [:find ?e :where [?e :a/b]] :limit \"5\"}").is_err());
        assert!(parse("{:limit 5}").is_err());
    }

    #[test]
    fn the_arg_map_query_is_guarded_too() {
        let err = parse(
            r#"{:query [:find ?x :where [(java.lang.System/getProperty "user.name") ?x]] :limit 1}"#,
        )
        .unwrap_err();
        assert!(err.message().contains("java.lang.System/getProperty"));
    }

    #[test]
    fn the_browse_statement_reads_a_table() {
        assert_eq!(
            parse("SELECT * FROM \"product\" LIMIT 100;").unwrap(),
            Request::Browse {
                table: "product".into(),
                limit: Some(100)
            }
        );
        assert_eq!(
            parse("select * from order.line").unwrap(),
            Request::Browse {
                table: "order.line".into(),
                limit: None
            }
        );
        assert_eq!(
            parse("SELECT * FROM \"we\"\"ird\" LIMIT 1").unwrap(),
            Request::Browse {
                table: "we\"ird".into(),
                limit: Some(1)
            }
        );
    }

    #[test]
    fn other_sql_is_refused_with_the_form_to_use() {
        for sql in [
            "SELECT name FROM \"product\"",
            "SELECT * FROM \"product\" WHERE qty > 1",
            "DELETE FROM \"product\"",
            "SELECT * FROM \"product\" LIMIT 1; DROP TABLE x",
        ] {
            let err = parse(sql).unwrap_err();
            assert!(err.message().contains("[:find"), "{sql}: {}", err.message());
        }
    }
}
