//! The only Datomic requests this adapter can build (ADR-0199).
//!
//! Datomic's REST server writes through `POST` alone: a transaction is a
//! `POST` to `/data/{storage}/{db}/`, and so is creating a database under
//! `/data/{storage}/`. Every request here is a `GET`, and [`ReadEndpoint::
//! method`] has no other answer, so this code cannot build a write request.
//!
//! A `GET` of `/api/query` is not read-only by itself, though: the query can
//! call any function on the server's classpath. That is why the query variant
//! carries a [`CheckedQuery`], which only [`crate::guard::check`] can make.
//! Its database argument is built here from the connection, so the text that
//! was typed never names the database, a time or another input.
//!
//! The matches are exhaustive with no catch-all arm, so a new variant does not
//! inherit an answer; it fails to compile until someone gives one.

use reqwest::{Method, Url};

use crate::edn::{self, Edn};
use crate::guard::CheckedQuery;

/// Which version of the database a query reads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct View {
    /// Read the database as of this `t`.
    pub as_of: Option<u64>,
    /// Read every assertion and retraction ever made, not only current ones.
    pub history: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ReadEndpoint {
    /// `GET /data/` — the storage aliases the server serves.
    Storages,
    /// `GET /data/{storage}/` — the databases under the connection's alias.
    Databases,
    /// `GET /data/{storage}/{db}/-/` — the database's current basis `t`.
    Database { db: String },
    /// `GET /api/query?q=&args=` — a checked query against one view of `db`,
    /// with values the adapter passes after the database.
    Query {
        db: String,
        view: View,
        query: CheckedQuery,
        inputs: Vec<Edn>,
        offset: Option<usize>,
        limit: Option<usize>,
    },
}

impl ReadEndpoint {
    /// The full request URL under `base` for the storage alias `alias`.
    ///
    /// Path segments are pushed, never formatted in, so a name holding `/`
    /// or `..` is percent-encoded instead of reaching another path.
    pub(crate) fn url(&self, base: &Url, alias: &str) -> Url {
        let mut url = base.clone();
        url.set_query(None);
        url.set_fragment(None);
        let mut query: Vec<(&str, String)> = Vec::new();
        let segments: Vec<&str> = match self {
            Self::Storages => vec!["data", ""],
            Self::Databases => vec!["data", alias, ""],
            Self::Database { db } => vec!["data", alias, db, "-", ""],
            Self::Query {
                db,
                view,
                query: checked,
                inputs,
                offset,
                limit,
            } => {
                let mut args = vec![database_arg(alias, db, *view)];
                args.extend(inputs.iter().cloned());
                query.push(("q", checked.text()));
                query.push(("args", edn::write(&Edn::Vector(args))));
                if let Some(offset) = offset {
                    query.push(("offset", offset.to_string()));
                }
                if let Some(limit) = limit {
                    query.push(("limit", limit.to_string()));
                }
                vec!["api", "query"]
            }
        };
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        url
    }

    pub(crate) fn method(&self) -> Method {
        match self {
            Self::Storages | Self::Databases | Self::Database { .. } | Self::Query { .. } => {
                Method::GET
            }
        }
    }
}

/// `{:db/alias "storage/db"}`, with the view's keys after it.
fn database_arg(alias: &str, db: &str, view: View) -> Edn {
    let mut entries = vec![(Edn::keyword("db/alias"), Edn::Str(format!("{alias}/{db}")))];
    if let Some(t) = view.as_of {
        let t = i64::try_from(t).unwrap_or(i64::MAX);
        entries.push((Edn::keyword("as-of"), Edn::Int(t)));
    }
    if view.history {
        entries.push((Edn::keyword("history"), Edn::Bool(true)));
    }
    Edn::Map(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::{check_text, Inputs};

    fn base() -> Url {
        Url::parse("http://localhost:18001").unwrap()
    }

    fn query() -> CheckedQuery {
        check_text("[:find ?e :where [?e :product/sku]]", Inputs::DatabaseOnly).unwrap()
    }

    fn all() -> Vec<ReadEndpoint> {
        vec![
            ReadEndpoint::Storages,
            ReadEndpoint::Databases,
            ReadEndpoint::Database { db: "shop".into() },
            ReadEndpoint::Query {
                db: "shop".into(),
                view: View::default(),
                query: query(),
                inputs: vec![],
                offset: None,
                limit: Some(10),
            },
            ReadEndpoint::Query {
                db: "shop".into(),
                view: View {
                    as_of: Some(1002),
                    history: true,
                },
                query: query(),
                inputs: vec![Edn::Int(1)],
                offset: Some(5),
                limit: None,
            },
        ]
    }

    /// Every write on Datomic's REST server is a `POST` (transact, create a
    /// database) and nothing here can build one.
    #[test]
    fn every_endpoint_is_a_get() {
        for endpoint in all() {
            assert_eq!(endpoint.method(), Method::GET, "{endpoint:?}");
        }
    }

    #[test]
    fn the_listing_paths() {
        assert_eq!(
            ReadEndpoint::Storages.url(&base(), "dev").as_str(),
            "http://localhost:18001/data/"
        );
        assert_eq!(
            ReadEndpoint::Databases.url(&base(), "dev").as_str(),
            "http://localhost:18001/data/dev/"
        );
        assert_eq!(
            ReadEndpoint::Database { db: "shop".into() }
                .url(&base(), "dev")
                .as_str(),
            "http://localhost:18001/data/dev/shop/-/"
        );
    }

    /// The database argument is built here from the connection, never taken
    /// from the query text, and the query is the checked one.
    #[test]
    fn a_query_carries_the_checked_text_and_the_connection_s_database() {
        let url = all()[4].url(&base(), "dev");
        assert_eq!(url.path(), "/api/query");
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert_eq!(
            pairs,
            vec![
                ("q".into(), "[:find ?e :where [?e :product/sku]]".into()),
                (
                    "args".into(),
                    "[{:db/alias \"dev/shop\", :as-of 1002, :history true} 1]".into()
                ),
                ("offset".into(), "5".into()),
            ]
        );
        let plain: Vec<(String, String)> = all()[3]
            .url(&base(), "dev")
            .query_pairs()
            .into_owned()
            .collect();
        assert_eq!(plain[1].1, "[{:db/alias \"dev/shop\"}]");
        assert_eq!(plain[2], ("limit".into(), "10".into()));
    }

    #[test]
    fn names_cannot_escape_their_segment() {
        let url = ReadEndpoint::Database { db: "../x".into() }.url(&base(), "a/b");
        assert_eq!(url.path(), "/data/a%2Fb/..%2Fx/-/");
    }

    /// A quote in a database name stays inside the alias string.
    #[test]
    fn a_database_name_cannot_break_out_of_the_alias_string() {
        let endpoint = ReadEndpoint::Query {
            db: "x\" :as-of 1".into(),
            view: View::default(),
            query: query(),
            inputs: vec![],
            offset: None,
            limit: None,
        };
        let args = endpoint
            .url(&base(), "dev")
            .query_pairs()
            .find(|(k, _)| k == "args")
            .unwrap()
            .1
            .into_owned();
        assert_eq!(args, r#"[{:db/alias "dev/x\" :as-of 1"}]"#);
    }

    #[test]
    fn a_base_url_with_a_path_prefix_keeps_it() {
        let base = Url::parse("https://example.test/datomic/").unwrap();
        assert_eq!(
            ReadEndpoint::Storages.url(&base, "dev").as_str(),
            "https://example.test/datomic/data/"
        );
    }
}
