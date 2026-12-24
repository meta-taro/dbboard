//! End-to-end against a real TerminusDB server.
//!
//! The unit tests run against `wiremock`, so they prove the adapter sends what
//! we *think* TerminusDB accepts. This proves it does: that the schema graph,
//! the document reads (plain and by query), the log, the diff and the history
//! endpoints answer in the shapes the parsers expect.
//!
//! Skipped unless `DBBOARD_TERMINUSDB_URL` names a server, credentials in the
//! URL, e.g.
//!
//! ```sh
//! docker run --rm -p 127.0.0.1:6363:6363 -e TERMINUSDB_ADMIN_PASS=root terminusdb/terminusdb-server
//! DBBOARD_TERMINUSDB_URL=http://admin:root@127.0.0.1:6363 \
//!   cargo test -p dbboard-terminusdb --test terminusdb_live
//! ```
//!
//! The test creates its own throwaway database, writes four commits to it and
//! deletes it at the end, also when an assertion fails. The writes go over
//! plain HTTP from here: the adapter has no write path at all, which is the
//! property everything else relies on.

use dbboard_core::{ChangeKind, DatabaseAdapter, TableInfo, Value};
use dbboard_terminusdb::{TerminusAdapter, TerminusConfig};
use reqwest::{Method, Url};
use serde_json::{json, Value as JsonValue};

const ORG: &str = "admin";

struct Server {
    base: String,
    user: String,
    password: String,
    http: reqwest::Client,
}

impl Server {
    fn from_env() -> Option<Self> {
        let raw = std::env::var("DBBOARD_TERMINUSDB_URL").ok()?;
        let mut url = Url::parse(raw.trim()).expect("DBBOARD_TERMINUSDB_URL is a URL");
        let user = url.username().to_owned();
        let password = url.password().unwrap_or_default().to_owned();
        url.set_username("").unwrap();
        url.set_password(None).unwrap();
        Some(Self {
            base: url.as_str().trim_end_matches('/').to_owned(),
            user,
            password,
            http: reqwest::Client::new(),
        })
    }

    fn config(&self, database: Option<&str>) -> TerminusConfig {
        TerminusConfig {
            base_url: self.base.clone(),
            organization: None,
            database: database.map(str::to_owned),
            user: self.user.clone(),
            password: self.password.clone(),
        }
    }

    /// A raw request, for the writes that set up the fixture.
    async fn call(&self, method: Method, path: &str, body: Option<JsonValue>) -> JsonValue {
        let mut request = self
            .http
            .request(method, format!("{}/api/{path}", self.base))
            .basic_auth(&self.user, Some(&self.password));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.expect("the server answers");
        let status = response.status();
        let text = response.text().await.unwrap();
        assert!(status.is_success(), "{path}: {status} {text}");
        serde_json::from_str(&text).unwrap_or(JsonValue::Null)
    }

    async fn commit(&self, db: &str, method: Method, query: &str, body: Option<JsonValue>) {
        let path = format!("document/{ORG}/{db}?{query}");
        self.call(method, &path, body).await;
    }
}

/// The fixture: a schema, a seed, a restock and a drop, by four authors.
async fn seed(server: &Server, db: &str) {
    server
        .call(
            Method::POST,
            &format!("db/{ORG}/{db}"),
            Some(json!({"label": db, "comment": "dbboard live test"})),
        )
        .await;
    let schema = json!([
        {"@id":"Spec","@type":"Class","@subdocument":[],"@key":{"@type":"Random"},"unit":"xsd:string"},
        {"@id":"Product","@type":"Class","@key":{"@type":"Lexical","@fields":["sku"]},
         "sku":"xsd:string","name":"xsd:string","stock":"xsd:integer",
         "spec":{"@type":"Optional","@class":"Spec"}}
    ]);
    let post = Method::POST;
    server
        .commit(
            db,
            post.clone(),
            "graph_type=schema&author=me&message=schema",
            Some(schema),
        )
        .await;
    let seed = json!([
        {"@type":"Product","sku":"RG-1","name":"Rain gauge","stock":9,"spec":{"@type":"Spec","unit":"mm"}},
        {"@type":"Product","sku":"WV-2","name":"Wind vane","stock":7}
    ]);
    server
        .commit(db, post, "author=alice&message=seed", Some(seed))
        .await;
    let restock = json!({"@id":"Product/RG-1","@type":"Product","sku":"RG-1","name":"Rain gauge",
                         "stock":12,"spec":{"@type":"Spec","unit":"mm"}});
    server
        .commit(db, Method::PUT, "author=bob&message=restock", Some(restock))
        .await;
    server
        .commit(
            db,
            Method::DELETE,
            "author=carol&message=drop&id=Product/WV-2",
            None,
        )
        .await;
}

#[tokio::test]
async fn the_adapter_reads_a_real_server() {
    let Some(server) = Server::from_env() else {
        eprintln!("DBBOARD_TERMINUSDB_URL is not set; skipping the live TerminusDB test");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let db = format!("dbboard_live_{}_{nanos}", std::process::id());
    seed(&server, &db).await;

    let server = std::sync::Arc::new(server);
    let checks = tokio::spawn({
        let (server, db) = (server.clone(), db.clone());
        async move { check(&server, &db).await }
    })
    .await;
    // Deleted whatever happened above, so a failing run leaves nothing behind.
    server
        .call(Method::DELETE, &format!("db/{ORG}/{db}"), None)
        .await;
    if let Err(panic) = checks {
        std::panic::resume_unwind(panic.into_panic());
    }
}

async fn check(server: &Server, db: &str) {
    let wide = TerminusAdapter::connect(server.config(None)).unwrap();
    wide.ping().await.unwrap();
    assert!(wide
        .list_databases()
        .await
        .unwrap()
        .contains(&db.to_owned()));

    let adapter = TerminusAdapter::connect(server.config(Some(db))).unwrap();
    adapter.ping().await.unwrap();
    let product = TableInfo::unqualified("Product");
    assert_eq!(adapter.list_tables().await.unwrap(), vec![product.clone()]);

    let schema = adapter.describe_table(&product).await.unwrap();
    let names: Vec<&str> = schema.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["@id", "sku", "name", "spec", "stock"]);
    assert!(schema.primary_key.is_empty());

    check_queries(&adapter).await;
    check_history(&adapter, &product).await;
}

async fn check_queries(adapter: &TerminusAdapter) {
    let browse = adapter
        .query("SELECT * FROM \"Product\" LIMIT 100;")
        .await
        .unwrap();
    assert_eq!(browse.rows.len(), 1, "WV-2 was dropped");
    let row = browse.rows[0].values();
    assert_eq!(row[0], Value::Text("Product/RG-1".into()));
    assert_eq!(row[4], Value::Integer(12));
    assert!(matches!(&row[3], Value::Json(spec) if spec["unit"] == "mm"));

    let found = adapter
        .query_read_only(r#"{"type":"Product","query":{"sku":"RG-1"}}"#, 10)
        .await
        .unwrap();
    assert_eq!(found.rows.len(), 1);
    let none = adapter
        .query(r#"{"type":"Product","query":{"sku":"nope"}}"#)
        .await
        .unwrap();
    assert!(none.rows.is_empty());

    let woql =
        r#"{"@type":"DeleteDocument","identifier":{"@type":"NodeValue","node":"Product/RG-1"}}"#;
    assert!(adapter.query_read_only(woql, 10).await.is_err());
}

async fn check_history(adapter: &TerminusAdapter, product: &TableInfo) {
    let history = adapter.history().expect("TerminusDB keeps history");
    let log = history.commit_log(10).await.unwrap();
    let authors: Vec<&str> = log.iter().map(|c| c.author.as_str()).collect();
    assert_eq!(authors, vec!["carol", "bob", "alice", "me"]);
    assert!(log[0].date.ends_with('Z'), "{}", log[0].date);
    let (drop, seed, schema) = (&log[0].hash, &log[2].hash, &log[3].hash);

    let added = history.diff(product, schema, seed).await.unwrap();
    assert_eq!(added.changes.len(), 2);
    assert!(added.changes.iter().all(|c| c.kind == ChangeKind::Added));

    let diff = history.diff(product, seed, drop).await.unwrap();
    let mut kinds: Vec<ChangeKind> = diff.changes.iter().map(|c| c.kind).collect();
    kinds.sort_by_key(|k| *k as u8);
    assert_eq!(kinds, vec![ChangeKind::Modified, ChangeKind::Removed]);
    let modified = diff
        .changes
        .iter()
        .find(|c| c.kind == ChangeKind::Modified)
        .unwrap();
    let stock = diff.columns.iter().position(|c| c.name == "stock").unwrap();
    assert_eq!(modified.changed_columns, vec![stock]);

    let key = vec![("@id".to_owned(), Value::Text("Product/RG-1".into()))];
    let versions = history.row_history(product, &key, 10).await.unwrap();
    let by: Vec<(&str, &Value)> = versions
        .versions
        .iter()
        .map(|v| (v.commit.author.as_str(), &v.values.values()[stock]))
        .collect();
    assert_eq!(
        by,
        vec![("bob", &Value::Integer(12)), ("alice", &Value::Integer(9))]
    );

    let blame = history.blame(product).await.unwrap();
    assert_eq!(blame.len(), 1);
    assert_eq!(blame[0].commit.author, "bob");
    assert_eq!(
        history.row_key(product).await.unwrap(),
        Some(vec!["@id".to_owned()])
    );
}
