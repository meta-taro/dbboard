//! Sends the requests [`ReadEndpoint`] can build, and reads the answers.
//!
//! Two TerminusDB habits are handled here so nothing above has to know them:
//! an error carries its explanation in `api:message`, which is all that is
//! shown (never the request body, never the credentials); and a streamed
//! document read that fails part-way answers `200` with the real status
//! written into the body (`Status: 404` and a JSON error after it).

use dbboard_core::{DbError, DbResult};
use reqwest::{StatusCode, Url};
use serde_json::Value as JsonValue;

use crate::endpoint::ReadEndpoint;

/// How much of an error body is shown when it carries no `api:message`.
/// Enough to recognise a proxy's error page, short enough not to fill a dialog.
const MAX_ERROR_CHARS: usize = 300;

/// A request that did not come back with a usable body.
///
/// Kept apart from [`DbError`] because the same failure means different things
/// to different callers: a 400 during `ping` is a connection problem, during
/// `query` it is the caller's query being wrong.
#[derive(Debug)]
pub(crate) struct HttpFailure {
    pub status: Option<StatusCode>,
    pub detail: String,
}

impl HttpFailure {
    pub(crate) fn message(&self) -> String {
        match self.status {
            Some(status) => format!("TerminusDB returned HTTP {status}: {}", self.detail),
            None => self.detail.clone(),
        }
    }

    pub(crate) fn blames_the_request(&self) -> bool {
        matches!(
            self.status,
            Some(StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND)
        )
    }

    pub(crate) fn into_query(self) -> DbError {
        if self.blames_the_request() {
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

/// The credentials and address of one server.
pub(crate) struct Client {
    http: reqwest::Client,
    base: Url,
    org: String,
    user: String,
    password: String,
}

/// Hand-written so the password never reaches a log line.
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base.as_str())
            .field("org", &self.org)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Build a client. Performs no I/O.
    ///
    /// # Errors
    ///
    /// [`DbError::Connection`] when the base URL does not parse, carries
    /// credentials of its own, or would send the password in clear text to a
    /// host other than this machine.
    pub(crate) fn new(base_url: &str, org: &str, user: &str, password: &str) -> DbResult<Self> {
        let trimmed = base_url.trim();
        let base = Url::parse(trimmed).map_err(|e| {
            DbError::Connection(format!("`{trimmed}` is not a usable base URL: {e}"))
        })?;
        // Userinfo in the URL would be a second, silent source of credentials,
        // and quoting the URL in a later error would print it.
        if !base.username().is_empty() || base.password().is_some() {
            return Err(DbError::Connection(
                "put the user and password in their own fields, not in the base URL".to_owned(),
            ));
        }
        let plain_http = base.scheme() == "http";
        // Basic auth is the password itself on every request. Plain http is
        // accepted only where the traffic never leaves the machine, which is
        // how a local TerminusDB is normally run.
        if plain_http && !is_loopback(&base) {
            return Err(DbError::Connection(format!(
                "refusing to send a password over plain http to {}; use https",
                base.host_str().unwrap_or("that host")
            )));
        }
        let http = reqwest::Client::builder()
            // Also blocks an https → http redirect, which would defeat the
            // check above.
            .https_only(!plain_http)
            .build()
            .map_err(|e| DbError::Connection(format!("could not build an HTTP client: {e}")))?;
        Ok(Self {
            http,
            base,
            org: org.to_owned(),
            user: user.to_owned(),
            password: password.to_owned(),
        })
    }

    pub(crate) fn org(&self) -> &str {
        &self.org
    }

    /// Send one read and parse its JSON answer.
    pub(crate) async fn send(
        &self,
        endpoint: &ReadEndpoint,
        body: Option<&JsonValue>,
    ) -> Result<JsonValue, HttpFailure> {
        let url = endpoint.url(&self.base, &self.org);
        let mut request = self
            .http
            .request(endpoint.method(), url)
            .basic_auth(&self.user, Some(&self.password));
        if let Some(method) = endpoint.method_override() {
            request = request.header("X-HTTP-Method-Override", method);
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|e| HttpFailure {
            status: None,
            // `without_url` keeps the organisation and database out of the
            // message; the caller already knows which connection it used.
            detail: format!("could not reach TerminusDB: {}", e.without_url()),
        })?;
        let status = response.status();
        let text = response.text().await.map_err(|e| HttpFailure {
            status: Some(status),
            detail: format!("the response body could not be read: {}", e.without_url()),
        })?;
        parse_body(status, &text)
    }
}

fn is_loopback(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    bare.eq_ignore_ascii_case("localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Turn a status and body into the parsed answer or a failure.
pub(crate) fn parse_body(status: StatusCode, text: &str) -> Result<JsonValue, HttpFailure> {
    if !status.is_success() {
        return Err(HttpFailure {
            status: Some(status),
            detail: error_detail(text),
        });
    }
    match serde_json::from_str(text) {
        Ok(value) => Ok(value),
        Err(e) => Err(embedded_failure(text).unwrap_or(HttpFailure {
            status: Some(status),
            detail: format!("the response was not valid JSON: {e}"),
        })),
    }
}

/// The failure a streamed read wrote into a `200` body, if it did.
fn embedded_failure(text: &str) -> Option<HttpFailure> {
    let at = text.find("Status: ")?;
    let code: u16 = text[at + 8..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .ok()?;
    let status = StatusCode::from_u16(code).ok()?;
    let json_start = text[at..].find('{').map(|i| at + i)?;
    Some(HttpFailure {
        status: Some(status),
        detail: error_detail(&text[json_start..]),
    })
}

/// What an error body says, in TerminusDB's words when it uses them.
fn error_detail(text: &str) -> String {
    let message = serde_json::from_str::<JsonValue>(text).ok().and_then(|v| {
        v.get("api:message")
            .and_then(JsonValue::as_str)
            .map(str::to_owned)
    });
    message.unwrap_or_else(|| text.trim().chars().take(MAX_ERROR_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_api_error_shows_its_message() {
        let body = r#"{"@type":"api:ErrorResponse","api:message":"Unknown database: admin/nodb","api:status":"api:not_found"}"#;
        let failure = parse_body(StatusCode::NOT_FOUND, body).unwrap_err();
        assert_eq!(failure.detail, "Unknown database: admin/nodb");
        assert!(failure.blames_the_request());
    }

    #[test]
    fn a_body_without_a_message_is_shortened() {
        let failure = parse_body(StatusCode::BAD_GATEWAY, &"x".repeat(1000)).unwrap_err();
        assert_eq!(failure.detail.len(), MAX_ERROR_CHARS);
        assert!(!failure.blames_the_request());
    }

    /// Seen from TerminusDB 12 when a streamed document read hits a missing
    /// document: the HTTP status is 200 and the real one is in the body.
    #[test]
    fn a_status_written_into_a_success_body_is_a_failure() {
        let body = "[\nStatus: 404\nContent-type: application/json; charset=UTF-8\n\n{\"api:message\":\"Document not found: 'Person/P2'\"}";
        let failure = parse_body(StatusCode::OK, body).unwrap_err();
        assert_eq!(failure.status, Some(StatusCode::NOT_FOUND));
        assert_eq!(failure.detail, "Document not found: 'Person/P2'");
    }

    #[test]
    fn plain_text_that_is_not_json_is_reported() {
        let failure = parse_body(StatusCode::OK, "<html>").unwrap_err();
        assert!(failure.detail.contains("not valid JSON"));
    }

    #[test]
    fn plain_http_is_only_for_this_machine() {
        assert!(Client::new("http://127.0.0.1:6363", "admin", "u", "p").is_ok());
        assert!(Client::new("http://localhost:6363", "admin", "u", "p").is_ok());
        assert!(Client::new("http://[::1]:6363", "admin", "u", "p").is_ok());
        let err = Client::new("http://db.example.test", "admin", "u", "p").unwrap_err();
        assert!(matches!(err, DbError::Connection(_)));
        assert!(Client::new("https://db.example.test", "admin", "u", "p").is_ok());
    }

    #[test]
    fn credentials_in_the_url_are_refused_without_being_echoed() {
        let err = Client::new("http://admin:s3cret@127.0.0.1:6363", "admin", "", "").unwrap_err();
        assert!(!err.message().contains("s3cret"), "{}", err.message());
    }

    #[test]
    fn an_unusable_base_url_is_refused_by_name() {
        let err = Client::new("127.0.0.1:6363", "admin", "u", "p").unwrap_err();
        assert!(err.message().contains("127.0.0.1:6363"));
    }

    #[test]
    fn the_debug_form_has_no_password() {
        let client = Client::new("http://127.0.0.1:6363", "admin", "u", "s3cret").unwrap();
        assert!(!format!("{client:?}").contains("s3cret"));
    }
}
