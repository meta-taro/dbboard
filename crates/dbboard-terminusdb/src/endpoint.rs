//! The only TerminusDB requests this adapter can build.
//!
//! TerminusDB's HTTP API splits reads from writes by verb and path: `GET
//! /api/document` reads, while `POST`/`PUT`/`DELETE` on the same path insert,
//! replace and delete, and `/api/woql`, `/api/branch`, `/api/reset` and the
//! rest change the database outright. So, as with Firestore (ADR-0091), "this
//! connection may not write" is expressed as "this code cannot build a write
//! request" (ADR-0197).
//!
//! Every request goes through [`ReadEndpoint::url`] and
//! [`ReadEndpoint::method`]. There are two `POST`s, and neither writes:
//!
//! - [`ReadEndpoint::DocumentQuery`] is a document read whose query is too
//!   large for a URL. TerminusDB takes it as a `POST` carrying
//!   `X-HTTP-Method-Override: GET`, which the server routes to the read
//!   handler; [`ReadEndpoint::method_override`] is what adds that header, and
//!   the tests below fail if the `POST` could ever leave without it.
//! - [`ReadEndpoint::Diff`] computes the difference between two commits and
//!   stores nothing.
//!
//! The matches are exhaustive with no catch-all arm, so a new variant does not
//! inherit an answer; it fails to compile until someone gives one.

use reqwest::{Method, Url};

/// A commit identifier as TerminusDB prints it (`ukgzikabqjj59yzhcadk9333i486oqm`).
///
/// It ends up as a path segment, so it is checked to be one before any URL is
/// built: a branch name, a `..`, or a typo is refused on screen instead of
/// reaching the server as a different path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitId(String);

impl CommitId {
    /// TerminusDB's identifiers are 32 lower-case base-36 characters; anything
    /// alphanumeric up to 64 is accepted so a future, longer form still works.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let ok = (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric());
        ok.then(|| Self(text.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which documents a [`ReadEndpoint::Documents`] read asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Select {
    /// Every document of one class, a page at a time.
    Class {
        class: String,
        skip: usize,
        count: usize,
    },
    /// The one document with this `@id`. Absent is an empty list, not an
    /// error, because the request asks for a list.
    Id(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ReadEndpoint {
    /// `GET /api/info` — the server's version; proves the credentials.
    Info,
    /// `GET /api/db` — the databases the user can see.
    Databases,
    /// `GET /api/document/{org}/{db}` on the schema graph.
    Schema { db: String },
    /// `GET /api/document/{org}/{db}[/local/commit/{c}]` on the instance graph.
    Documents {
        db: String,
        at: Option<CommitId>,
        select: Select,
    },
    /// `POST /api/document/{org}/{db}` with `X-HTTP-Method-Override: GET`.
    DocumentQuery { db: String },
    /// `GET /api/log/{org}/{db}` — commits, newest first.
    Log {
        db: String,
        start: usize,
        count: usize,
    },
    /// `GET /api/history/{org}/{db}?id=` — the commits that touched one document.
    History {
        db: String,
        id: String,
        count: usize,
    },
    /// `POST /api/diff/{org}/{db}` — a computed patch between two commits.
    Diff { db: String },
}

impl ReadEndpoint {
    /// The full request URL under `base` (the server root, possibly behind a
    /// path prefix) for organisation `org`.
    ///
    /// Path segments are pushed, never formatted in, so a database or document
    /// name containing `/`, `?` or `..` is percent-encoded instead of
    /// redirecting the request.
    pub(crate) fn url(&self, base: &Url, org: &str) -> Url {
        let mut url = base.clone();
        url.set_query(None);
        url.set_fragment(None);
        let mut segments: Vec<&str> = vec!["api"];
        let mut query: Vec<(&str, String)> = Vec::new();
        match self {
            Self::Info => segments.push("info"),
            Self::Databases => {
                segments.push("db");
                query.push(("verbose", "true".into()));
            }
            Self::Schema { db } => {
                segments.extend(["document", org, db]);
                query.push(("graph_type", "schema".into()));
                query.push(("as_list", "true".into()));
            }
            Self::Documents { db, at, select } => {
                segments.extend(["document", org, db]);
                if let Some(commit) = at {
                    segments.extend(["local", "commit", commit.as_str()]);
                }
                match select {
                    Select::Class { class, skip, count } => {
                        query.push(("type", class.clone()));
                        query.push(("skip", skip.to_string()));
                        query.push(("count", count.to_string()));
                    }
                    Select::Id(id) => query.push(("id", id.clone())),
                }
                query.push(("as_list", "true".into()));
            }
            Self::DocumentQuery { db } => segments.extend(["document", org, db]),
            Self::Log { db, start, count } => {
                segments.extend(["log", org, db]);
                query.push(("start", start.to_string()));
                query.push(("count", count.to_string()));
            }
            Self::History { db, id, count } => {
                segments.extend(["history", org, db]);
                query.push(("id", id.clone()));
                query.push(("count", count.to_string()));
            }
            Self::Diff { db } => segments.extend(["diff", org, db]),
        }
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
            Self::Info
            | Self::Databases
            | Self::Schema { .. }
            | Self::Documents { .. }
            | Self::Log { .. }
            | Self::History { .. } => Method::GET,
            Self::DocumentQuery { .. } | Self::Diff { .. } => Method::POST,
        }
    }

    /// The method TerminusDB should treat this request as, when it differs
    /// from the one on the wire. A `POST` to `/api/document` *inserts*; only
    /// this header makes it the read it is meant to be.
    pub(crate) fn method_override(&self) -> Option<&'static str> {
        match self {
            Self::DocumentQuery { .. } => Some("GET"),
            Self::Info
            | Self::Databases
            | Self::Schema { .. }
            | Self::Documents { .. }
            | Self::Log { .. }
            | Self::History { .. }
            | Self::Diff { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("http://127.0.0.1:6363").unwrap()
    }

    fn commit() -> CommitId {
        CommitId::parse("ukgzikabqjj59yzhcadk9333i486oqm").unwrap()
    }

    fn all() -> Vec<ReadEndpoint> {
        let db = || "shop".to_owned();
        vec![
            ReadEndpoint::Info,
            ReadEndpoint::Databases,
            ReadEndpoint::Schema { db: db() },
            ReadEndpoint::Documents {
                db: db(),
                at: None,
                select: Select::Class {
                    class: "Product".into(),
                    skip: 0,
                    count: 10,
                },
            },
            ReadEndpoint::Documents {
                db: db(),
                at: Some(commit()),
                select: Select::Id("Product/RG-1".into()),
            },
            ReadEndpoint::DocumentQuery { db: db() },
            ReadEndpoint::Log {
                db: db(),
                start: 0,
                count: 10,
            },
            ReadEndpoint::History {
                db: db(),
                id: "Product/RG-1".into(),
                count: 10,
            },
            ReadEndpoint::Diff { db: db() },
        ]
    }

    /// The verbs that change something on TerminusDB are `PUT`, `DELETE` and
    /// a bare `POST` to most paths. None of them is reachable: `PUT` and
    /// `DELETE` are never produced, and a `POST` is either the diff, which
    /// stores nothing, or carries the override that makes it a read.
    #[test]
    fn no_endpoint_can_send_a_writing_verb() {
        for endpoint in all() {
            let method = endpoint.method();
            assert!(
                method == Method::GET || method == Method::POST,
                "{endpoint:?} uses {method}"
            );
            if method == Method::POST {
                let path = endpoint.url(&base(), "admin").path().to_owned();
                let is_diff = path.starts_with("/api/diff/");
                assert!(
                    is_diff || endpoint.method_override() == Some("GET"),
                    "{endpoint:?} would POST to {path} without the read override"
                );
            }
        }
    }

    #[test]
    fn no_endpoint_reaches_a_writing_api() {
        // TerminusDB's APIs that exist only to change state.
        const WRITE_APIS: [&str; 16] = [
            "woql",
            "branch",
            "squash",
            "reset",
            "rebase",
            "apply",
            "push",
            "pull",
            "fetch",
            "clone",
            "optimize",
            "organizations",
            "users",
            "roles",
            "prefixes",
            "patch",
        ];
        for endpoint in all() {
            let url = endpoint.url(&base(), "admin");
            let api = url.path_segments().and_then(|mut s| s.nth(1)).unwrap();
            assert!(
                !WRITE_APIS.contains(&api),
                "{endpoint:?} reaches /api/{api}"
            );
        }
    }

    #[test]
    fn the_document_query_is_the_only_override() {
        let overridden: Vec<_> = all()
            .into_iter()
            .filter(|e| e.method_override().is_some())
            .collect();
        assert_eq!(
            overridden,
            vec![ReadEndpoint::DocumentQuery { db: "shop".into() }]
        );
    }

    #[test]
    fn documents_at_a_commit_use_the_commit_path() {
        let url = ReadEndpoint::Documents {
            db: "shop".into(),
            at: Some(commit()),
            select: Select::Id("Product/RG-1".into()),
        }
        .url(&base(), "admin");
        assert_eq!(
            url.as_str(),
            "http://127.0.0.1:6363/api/document/admin/shop/local/commit/ukgzikabqjj59yzhcadk9333i486oqm?id=Product%2FRG-1&as_list=true"
        );
    }

    #[test]
    fn a_class_read_is_paged_and_listed() {
        let url = ReadEndpoint::Documents {
            db: "shop".into(),
            at: None,
            select: Select::Class {
                class: "Product".into(),
                skip: 5,
                count: 10,
            },
        }
        .url(&base(), "admin");
        assert_eq!(
            url.as_str(),
            "http://127.0.0.1:6363/api/document/admin/shop?type=Product&skip=5&count=10&as_list=true"
        );
    }

    #[test]
    fn the_schema_is_read_from_the_schema_graph() {
        let url = ReadEndpoint::Schema { db: "shop".into() }.url(&base(), "team");
        assert_eq!(
            url.as_str(),
            "http://127.0.0.1:6363/api/document/team/shop?graph_type=schema&as_list=true"
        );
    }

    /// A database name is a path segment, not path text: a `/` or `..` in it
    /// is encoded rather than walking to another API.
    #[test]
    fn names_cannot_escape_their_segment() {
        let url = ReadEndpoint::Schema {
            db: "../woql".into(),
        }
        .url(&base(), "a/b");
        assert_eq!(url.path(), "/api/document/a%2Fb/..%2Fwoql");
    }

    #[test]
    fn a_base_url_with_a_path_prefix_keeps_it() {
        let base = Url::parse("https://example.test/terminus/").unwrap();
        let url = ReadEndpoint::Info.url(&base, "admin");
        assert_eq!(url.as_str(), "https://example.test/terminus/api/info");
    }

    #[test]
    fn log_and_history_are_bounded_by_count() {
        let log = ReadEndpoint::Log {
            db: "shop".into(),
            start: 20,
            count: 10,
        }
        .url(&base(), "admin");
        assert_eq!(log.query(), Some("start=20&count=10"));
        let history = ReadEndpoint::History {
            db: "shop".into(),
            id: "Product/RG-1".into(),
            count: 3,
        }
        .url(&base(), "admin");
        assert_eq!(history.query(), Some("id=Product%2FRG-1&count=3"));
    }

    #[test]
    fn a_commit_id_is_alphanumeric() {
        assert!(CommitId::parse("ukgzikabqjj59yzhcadk9333i486oqm").is_some());
        assert!(CommitId::parse("").is_none());
        assert!(CommitId::parse("main").is_some());
        assert!(CommitId::parse("../x").is_none());
        assert!(CommitId::parse("a b").is_none());
        assert!(CommitId::parse(&"a".repeat(65)).is_none());
    }
}
