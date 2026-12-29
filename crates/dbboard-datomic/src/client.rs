//! Sends the requests [`ReadEndpoint`] can build, and reads the answers.
//!
//! Datomic's REST server answers in EDN and only when asked for it; a request
//! for JSON is refused outright. A failure comes back as a Jetty error page,
//! whose `<title>` carries Datomic's explanation, so that is what is shown.
//! The REST API has no authentication, so there is nothing secret to keep out
//! of a message.

use dbboard_core::{DbError, DbResult};
use reqwest::{StatusCode, Url};

use crate::edn::{self, Edn};
use crate::endpoint::ReadEndpoint;

/// How much of an error body is shown when it has no title. Enough to
/// recognise a proxy's error page, short enough not to fill a dialog.
const MAX_ERROR_CHARS: usize = 300;

/// EDN for an answer; HTML, at a lower weight, so an error page is still sent
/// rather than a bare 406.
const ACCEPT: &str = "application/edn, text/html;q=0.1";

/// A request that did not come back with a usable body.
///
/// Kept apart from [`DbError`] because the same failure means different things
/// to different callers: a 500 during `ping` is a connection problem, during
/// `query` it is the caller's query being wrong.
#[derive(Debug)]
pub(crate) struct HttpFailure {
    pub status: Option<StatusCode>,
    pub detail: String,
}

impl HttpFailure {
    pub(crate) fn message(&self) -> String {
        match self.status {
            Some(status) => format!("Datomic returned HTTP {status}: {}", self.detail),
            None => self.detail.clone(),
        }
    }

    /// A server that answered blames the request; one that did not answer is
    /// a connection problem.
    pub(crate) fn into_query(self) -> DbError {
        if self.status.is_some() {
            DbError::Query(self.message())
        } else {
            DbError::Connection(self.message())
        }
    }

    pub(crate) fn into_schema(self) -> DbError {
        DbError::Schema(self.message())
    }

    pub(crate) fn into_connection(self) -> DbError {
        DbError::Connection(self.message())
    }
}

/// The address of one REST server and the storage alias used on it.
#[derive(Debug)]
pub(crate) struct Client {
    http: reqwest::Client,
    base: Url,
    alias: String,
}

impl Client {
    /// Build a client. Performs no I/O.
    ///
    /// # Errors
    ///
    /// [`DbError::Connection`] when the base URL does not parse, is not http
    /// or https, carries credentials, or the storage alias is blank.
    pub(crate) fn new(base_url: &str, alias: &str) -> DbResult<Self> {
        let trimmed = base_url.trim();
        let base = Url::parse(trimmed).map_err(|e| {
            DbError::Connection(format!("`{trimmed}` is not a usable base URL: {e}"))
        })?;
        // The REST API takes no credentials, so userinfo could only be a
        // mistake, and quoting the URL in a later error would print it.
        if !base.username().is_empty() || base.password().is_some() {
            return Err(DbError::Connection(
                "the Datomic REST API takes no user or password; remove them from the base URL"
                    .to_owned(),
            ));
        }
        if !matches!(base.scheme(), "http" | "https") {
            return Err(DbError::Connection(format!(
                "`{trimmed}` is not an http or https URL"
            )));
        }
        let alias = alias.trim();
        if alias.is_empty() {
            return Err(DbError::Connection(
                "name the storage alias the REST server was started with, e.g. dev".to_owned(),
            ));
        }
        let http = reqwest::Client::builder()
            .https_only(base.scheme() == "https")
            .build()
            .map_err(|e| DbError::Connection(format!("could not build an HTTP client: {e}")))?;
        Ok(Self {
            http,
            base,
            alias: alias.to_owned(),
        })
    }

    pub(crate) fn alias(&self) -> &str {
        &self.alias
    }

    /// Send one read and parse its EDN answer. There is no body to send: every
    /// request is a `GET` with its query in the URL.
    pub(crate) async fn send(&self, endpoint: &ReadEndpoint) -> Result<Edn, HttpFailure> {
        let url = endpoint.url(&self.base, &self.alias);
        let response = self
            .http
            .request(endpoint.method(), url)
            .header(reqwest::header::ACCEPT, ACCEPT)
            .send()
            .await
            .map_err(|e| HttpFailure {
                status: None,
                // `without_url` keeps the query text out of the message.
                detail: format!("could not reach Datomic: {}", e.without_url()),
            })?;
        let status = response.status();
        let text = response.text().await.map_err(|e| HttpFailure {
            status: Some(status),
            detail: format!("the response body could not be read: {}", e.without_url()),
        })?;
        parse_body(status, &text)
    }
}

/// Turn a status and body into the parsed answer or a failure.
pub(crate) fn parse_body(status: StatusCode, text: &str) -> Result<Edn, HttpFailure> {
    if !status.is_success() {
        return Err(HttpFailure {
            status: Some(status),
            detail: error_detail(text),
        });
    }
    edn::parse(text).map_err(|e| HttpFailure {
        status: Some(status),
        detail: format!("the response was not EDN: {e}"),
    })
}

/// What an error body says: an error page's title without its `Error 500`
/// prefix, or the start of the body.
fn error_detail(text: &str) -> String {
    let title = text
        .split_once("<title>")
        .and_then(|(_, rest)| rest.split_once("</title>"))
        .map(|(title, _)| title.trim());
    match title {
        Some(title) => {
            let title = title
                .strip_prefix("Error ")
                .and_then(|t| t.split_once(' '))
                .filter(|(code, _)| code.bytes().all(|b| b.is_ascii_digit()))
                .map_or(title, |(_, rest)| rest);
            unescape(title)
        }
        None => text.trim().chars().take(MAX_ERROR_CHARS).collect(),
    }
}

/// The few entities Jetty writes into a title.
fn unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edn_answer_is_parsed() {
        assert_eq!(
            parse_body(StatusCode::OK, "[\"dev\"]").unwrap(),
            Edn::Vector(vec![Edn::string("dev")])
        );
    }

    /// Datomic's REST server reports a failed query as a Jetty error page; the
    /// explanation is in its title, HTML-escaped.
    #[test]
    fn an_error_page_shows_its_title() {
        let body = "<html>\n<head>\n<title>Error 500 java.lang.Exception: processing clause: [?x :nope/zz], \
                    message: :db.error/not-an-entity Unable to resolve entity: :nope/zz &quot;q&quot;</title>\n</head><body>…</body></html>";
        let failure = parse_body(StatusCode::INTERNAL_SERVER_ERROR, body).unwrap_err();
        assert_eq!(failure.status, Some(StatusCode::INTERNAL_SERVER_ERROR));
        assert!(
            failure
                .detail
                .starts_with("java.lang.Exception: processing clause"),
            "{}",
            failure.detail
        );
        assert!(failure.detail.ends_with("\"q\""), "{}", failure.detail);
        assert!(failure.message().contains("Unable to resolve entity"));
    }

    #[test]
    fn a_body_without_a_title_is_shortened() {
        let failure = parse_body(StatusCode::BAD_GATEWAY, &"x".repeat(1000)).unwrap_err();
        assert_eq!(failure.detail.len(), MAX_ERROR_CHARS);
        let missing = parse_body(StatusCode::NOT_FOUND, "Resource not found.").unwrap_err();
        assert_eq!(missing.detail, "Resource not found.");
        assert!(missing.message().contains("404"));
    }

    #[test]
    fn an_answer_that_is_not_edn_is_reported() {
        let failure = parse_body(StatusCode::OK, "<!DOCTYPE html> <html></html>").unwrap_err();
        assert!(failure.detail.contains("EDN"), "{}", failure.detail);
    }

    #[test]
    fn a_failure_blames_the_query_only_for_a_server_error() {
        let failure = || HttpFailure {
            status: Some(StatusCode::INTERNAL_SERVER_ERROR),
            detail: "bad".into(),
        };
        assert!(matches!(failure().into_query(), DbError::Query(_)));
        let unreachable = HttpFailure {
            status: None,
            detail: "refused".into(),
        };
        assert!(matches!(unreachable.into_query(), DbError::Connection(_)));
    }

    #[test]
    fn http_and_https_are_accepted() {
        assert!(Client::new("http://localhost:18001", "dev").is_ok());
        assert!(Client::new("http://db.example.test:8001/", "dev").is_ok());
        assert!(Client::new("https://db.example.test", "dev").is_ok());
        assert!(Client::new("ftp://db.example.test", "dev").is_err());
    }

    #[test]
    fn credentials_in_the_url_are_refused_without_being_echoed() {
        let err = Client::new("http://u:s3cret@localhost:18001", "dev").unwrap_err();
        assert!(matches!(err, DbError::Connection(_)));
        assert!(!err.message().contains("s3cret"), "{}", err.message());
    }

    #[test]
    fn a_storage_alias_is_required() {
        let err = Client::new("http://localhost:18001", "  ").unwrap_err();
        assert!(err.message().contains("storage"), "{}", err.message());
        assert_eq!(
            Client::new("http://localhost:18001", " dev ")
                .unwrap()
                .alias(),
            "dev"
        );
    }

    #[test]
    fn an_unusable_base_url_is_refused_by_name() {
        let err = Client::new("localhost:18001", "dev").unwrap_err();
        assert!(err.message().contains("localhost:18001"));
    }
}
