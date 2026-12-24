use super::*;
use dbboard_core::Value;
use serde_json::json;
use wiremock::matchers::{body_json, header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// `admin:root`, base64-encoded, as basic auth sends it.
const AUTH: &str = "Basic YWRtaW46cm9vdA==";

fn config(server: &MockServer, database: Option<&str>) -> TerminusConfig {
    TerminusConfig {
        base_url: server.uri(),
        organization: None,
        database: database.map(str::to_owned),
        user: "admin".into(),
        password: "root".into(),
    }
}

fn adapter(server: &MockServer) -> TerminusAdapter {
    TerminusAdapter::connect(config(server, Some("shop"))).unwrap()
}

pub(crate) fn shop_schema() -> serde_json::Value {
    json!([
        {"@type":"@context","@base":"terminusdb:///data/"},
        {"@id":"Product","@type":"Class","@key":{"@fields":["sku"],"@type":"Lexical"},
         "name":"xsd:string","sku":"xsd:string","stock":"xsd:integer"}
    ])
}

pub(crate) async fn mount_schema(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/document/admin/shop"))
        .and(query_param("graph_type", "schema"))
        .respond_with(ResponseTemplate::new(200).set_body_json(shop_schema()))
        .mount(server)
        .await;
}

fn rain_gauge() -> serde_json::Value {
    json!({"@id":"Product/RG-1","@type":"Product","name":"Rain gauge","sku":"RG-1","stock":12})
}

#[test]
fn the_adapter_id_is_stable() {
    let adapter = TerminusAdapter::connect(TerminusConfig {
        base_url: "http://127.0.0.1:6363".into(),
        organization: None,
        database: None,
        user: "u".into(),
        password: "p".into(),
    })
    .unwrap();
    assert_eq!(adapter.id(), "terminusdb");
}

#[tokio::test]
async fn ping_sends_basic_auth_to_the_info_endpoint() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/info"))
        .and(header("authorization", AUTH))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "@type":"api:InfoResponse","api:info":{"terminusdb":{"version":"12.0.9"}},
            "api:status":"api:success"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let adapter = TerminusAdapter::connect(config(&server, None)).unwrap();
    adapter.ping().await.unwrap();
}

#[tokio::test]
async fn a_refused_login_is_a_connection_error_without_the_password() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "api:message":"Incorrect authentication information","api:status":"api:failure"
        })))
        .mount(&server)
        .await;
    let err = adapter(&server).ping().await.unwrap_err();
    assert!(matches!(err, DbError::Connection(_)));
    assert!(err
        .message()
        .contains("Incorrect authentication information"));
    assert!(!err.message().contains("root"), "{}", err.message());
}

#[tokio::test]
async fn ping_checks_the_chosen_database_exists() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/info"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/document/admin/shop"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "api:message":"Unknown database: admin/shop"
        })))
        .mount(&server)
        .await;
    let err = adapter(&server).ping().await.unwrap_err();
    assert!(matches!(err, DbError::Connection(_)));
    assert!(err.message().contains("Unknown database"));
}

#[tokio::test]
async fn list_databases_keeps_the_organisation_s_own() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/db"))
        .and(query_param("verbose", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"path":"admin/shop","name":"shop"},
            {"path":"other/books","name":"books"},
            {"path":"admin/archive","name":"archive"}
        ])))
        .mount(&server)
        .await;
    let adapter = TerminusAdapter::connect(config(&server, None)).unwrap();
    assert_eq!(
        adapter.list_databases().await.unwrap(),
        vec!["archive", "shop"]
    );
    // Server-wide: no tables until a database is picked.
    assert!(adapter.list_tables().await.unwrap().is_empty());
}

#[tokio::test]
async fn list_tables_reads_the_schema_graph() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    assert_eq!(
        adapter(&server).list_tables().await.unwrap(),
        vec![TableInfo::unqualified("Product")]
    );
}

#[tokio::test]
async fn describe_table_declares_no_primary_key() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    let schema = adapter(&server)
        .describe_table(&TableInfo::unqualified("Product"))
        .await
        .unwrap();
    let names: Vec<&str> = schema.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["@id", "sku", "name", "stock"]);
    assert!(schema.primary_key.is_empty());
    assert_eq!(
        schema.columns[3].declared_type.as_deref(),
        Some("xsd:integer")
    );
}

#[tokio::test]
async fn describing_an_unknown_class_is_a_schema_error() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    let err = adapter(&server)
        .describe_table(&TableInfo::unqualified("Nope"))
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Schema(_)));
}

#[tokio::test]
async fn the_browse_statement_becomes_a_plain_get() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/document/admin/shop"))
        .and(query_param("type", "Product"))
        .and(query_param("count", "100"))
        .and(query_param("as_list", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([rain_gauge()])))
        .expect(1)
        .mount(&server)
        .await;
    let result = adapter(&server)
        .query("SELECT * FROM \"Product\" LIMIT 100;")
        .await
        .unwrap();
    let names: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["@id", "sku", "name", "stock"]);
    assert_eq!(
        result.rows[0].values(),
        &[
            Value::Text("Product/RG-1".into()),
            Value::Text("RG-1".into()),
            Value::Text("Rain gauge".into()),
            Value::Integer(12),
        ]
    );
}

#[tokio::test]
async fn a_document_query_is_posted_as_a_read() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/document/admin/shop"))
        .and(header("x-http-method-override", "GET"))
        .and(header("authorization", AUTH))
        .and(body_json(json!({
            "type":"Product","query":{"sku":"RG-1"},"skip":0,"count":5,"as_list":true
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([rain_gauge()])))
        .expect(1)
        .mount(&server)
        .await;
    let result = adapter(&server)
        .query_read_only(r#"{"type":"Product","query":{"sku":"RG-1"}}"#, 5)
        .await
        .unwrap();
    assert_eq!(result.rows.len(), 1);
}

/// The only POST to the document path that may ever leave this crate is one
/// carrying the read override. A mock that answers any other POST proves none
/// is sent.
#[tokio::test]
async fn no_document_post_leaves_without_the_override() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    Mock::given(method("POST"))
        .and(header_exists("x-http-method-override"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    adapter(&server)
        .query(r#"{"type":"Product","query":{"stock":12}}"#)
        .await
        .unwrap();
}

#[tokio::test]
async fn woql_is_refused_before_any_request() {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let err = adapter(&server)
        .query(r#"{"@type":"DeleteDocument","identifier":{"@type":"NodeValue","node":"Product/RG-1"}}"#)
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Query(_)));
    assert!(err.message().contains("WOQL"));
}

#[tokio::test]
async fn a_result_over_the_cap_is_refused() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    let docs: Vec<_> = (0..=MAX_RESULT_ROWS)
        .map(|i| json!({"@id": format!("Product/{i}"), "@type":"Product"}))
        .collect();
    Mock::given(method("GET"))
        .and(query_param("type", "Product"))
        .respond_with(ResponseTemplate::new(200).set_body_json(docs))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .query("SELECT * FROM \"Product\"")
        .await
        .unwrap_err();
    assert!(err.message().contains(&MAX_RESULT_ROWS.to_string()));
}

#[tokio::test]
async fn a_bad_query_is_the_query_s_fault() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "api:message":"Unknown property: colour"
        })))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .query(r#"{"type":"Product","query":{"colour":"red"}}"#)
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Query(_)));
    assert!(err.message().contains("Unknown property"));
}

#[tokio::test]
async fn a_query_without_a_database_says_so() {
    let server = MockServer::start().await;
    let adapter = TerminusAdapter::connect(config(&server, None)).unwrap();
    let err = adapter
        .query("SELECT * FROM \"Product\"")
        .await
        .unwrap_err();
    assert!(err.message().contains("no database"));
}

#[test]
fn the_capabilities_are_read_only_with_history() {
    let adapter = TerminusAdapter::connect(TerminusConfig {
        base_url: "http://127.0.0.1:6363".into(),
        organization: Some("team".into()),
        database: Some("shop".into()),
        user: "u".into(),
        password: "p".into(),
    })
    .unwrap();
    let caps = adapter.capabilities();
    assert!(caps.has_describe_table && caps.has_list_databases && caps.has_history);
    assert!(!caps.has_execute && !caps.has_atomic_restore && !caps.has_table_ddl);
    assert!(!caps.has_review && !caps.has_foreign_keys && !caps.has_list_indexes);
    assert_eq!(caps.has_history, adapter.history().is_some());
    assert_eq!(caps.has_views, adapter.views().is_some());
    assert_eq!(caps.has_review, adapter.review().is_some());
}

#[tokio::test]
async fn writing_is_unavailable_not_refused() {
    let server = MockServer::start().await;
    let adapter = adapter(&server);
    assert!(matches!(
        adapter.execute("anything").await.unwrap_err(),
        DbError::Capability(_)
    ));
    assert!(matches!(
        adapter
            .execute_in_transaction(&["anything".to_owned()])
            .await
            .unwrap_err(),
        DbError::Capability(_)
    ));
}

#[tokio::test]
async fn another_organisation_is_in_the_path() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/document/team/shop"))
        .respond_with(ResponseTemplate::new(200).set_body_json(shop_schema()))
        .expect(1)
        .mount(&server)
        .await;
    let mut config = config(&server, Some("shop"));
    config.organization = Some("team".into());
    let adapter = TerminusAdapter::connect(config).unwrap();
    assert_eq!(adapter.list_tables().await.unwrap().len(), 1);
}

#[test]
fn the_config_s_debug_form_has_no_password() {
    let config = TerminusConfig {
        base_url: "http://127.0.0.1:6363".into(),
        organization: None,
        database: None,
        user: "u".into(),
        password: "s3cret".into(),
    };
    assert!(!format!("{config:?}").contains("s3cret"));
}

#[test]
fn the_debug_form_has_no_password() {
    let adapter = TerminusAdapter::connect(TerminusConfig {
        base_url: "http://127.0.0.1:6363".into(),
        organization: None,
        database: None,
        user: "u".into(),
        password: "s3cret".into(),
    })
    .unwrap();
    assert!(!format!("{adapter:?}").contains("s3cret"));
}
