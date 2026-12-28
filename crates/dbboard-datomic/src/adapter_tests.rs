use super::*;
use crate::edn::write;
use crate::schema::tests::shop_answer;
use dbboard_core::{TableInfo, Value};
use wiremock::matchers::{
    headers, method, path, query_param, query_param_contains, query_param_is_missing,
};
use wiremock::{Mock, MockServer, ResponseTemplate};

pub(crate) fn edn(text: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .insert_header("content-type", "application/edn")
        .set_body_string(text)
}

pub(crate) fn config(server: &MockServer, database: Option<&str>) -> DatomicConfig {
    DatomicConfig {
        base_url: server.uri(),
        storage: "dev".into(),
        database: database.map(str::to_owned),
    }
}

pub(crate) fn adapter(server: &MockServer) -> DatomicAdapter {
    DatomicAdapter::connect(config(server, Some("shop"))).unwrap()
}

pub(crate) async fn mount_schema(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param_contains("q", ":db/cardinality [:db/ident]"))
        .respond_with(edn(&write(&shop_answer())))
        .mount(server)
        .await;
}

pub(crate) async fn mount_basis(server: &MockServer, t: u64) {
    Mock::given(method("GET"))
        .and(path("/data/dev/shop/-/"))
        .respond_with(edn(&format!("{{:db/alias \"dev/shop\", :basis-t {t}}}")))
        .mount(server)
        .await;
}

#[test]
fn the_adapter_id_is_stable() {
    let adapter = DatomicAdapter::connect(DatomicConfig {
        base_url: "http://localhost:18001".into(),
        storage: "dev".into(),
        database: None,
    })
    .unwrap();
    assert_eq!(adapter.id(), "datomic");
}

#[test]
fn nothing_that_writes_is_advertised() {
    let adapter = DatomicAdapter::connect(DatomicConfig {
        base_url: "http://localhost:18001".into(),
        storage: "dev".into(),
        database: Some("shop".into()),
    })
    .unwrap();
    let caps = adapter.capabilities();
    assert!(caps.has_history && caps.has_describe_table && caps.has_list_databases);
    assert!(caps.has_list_indexes);
    assert!(!caps.has_execute && !caps.has_atomic_restore && !caps.has_review);
}

#[test]
fn a_blank_database_is_a_server_wide_connection() {
    let adapter = DatomicAdapter::connect(DatomicConfig {
        base_url: "http://localhost:18001".into(),
        storage: "dev".into(),
        database: Some("  ".into()),
    })
    .unwrap();
    assert!(adapter.database().is_err());
}

#[tokio::test]
async fn ping_asks_for_edn_and_finds_the_storage_alias() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/data/"))
        .and(headers(
            "accept",
            vec!["application/edn", "text/html;q=0.1"],
        ))
        .respond_with(edn("[\"dev\"]"))
        .expect(1)
        .mount(&server)
        .await;
    let adapter = DatomicAdapter::connect(config(&server, None)).unwrap();
    adapter.ping().await.unwrap();
}

#[tokio::test]
async fn ping_names_the_aliases_when_the_storage_is_not_served() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/data/"))
        .respond_with(edn("[\"prod\" \"staging\"]"))
        .mount(&server)
        .await;
    let err = adapter(&server).ping().await.unwrap_err();
    assert!(matches!(err, DbError::Connection(_)));
    assert!(err.message().contains("prod, staging"), "{}", err.message());
}

#[tokio::test]
async fn ping_checks_the_chosen_database_exists() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/data/"))
        .respond_with(edn("[\"dev\"]"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/data/dev/shop/-/"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Resource not found."))
        .mount(&server)
        .await;
    let err = adapter(&server).ping().await.unwrap_err();
    assert!(matches!(err, DbError::Connection(_)));
    assert!(
        err.message().contains("Resource not found"),
        "{}",
        err.message()
    );
}

#[tokio::test]
async fn an_unreachable_server_is_a_connection_error() {
    let adapter = DatomicAdapter::connect(DatomicConfig {
        base_url: "http://127.0.0.1:9".into(),
        storage: "dev".into(),
        database: None,
    })
    .unwrap();
    assert!(matches!(adapter.ping().await, Err(DbError::Connection(_))));
}

#[tokio::test]
async fn list_databases_lists_the_alias_s_own_by_name() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/data/dev/"))
        .respond_with(edn("[\"shop\" \"books\"]"))
        .mount(&server)
        .await;
    let adapter = DatomicAdapter::connect(config(&server, None)).unwrap();
    assert_eq!(
        adapter.list_databases().await.unwrap(),
        vec!["books", "shop"]
    );
    // A server-wide connection has no tables until a database is picked.
    assert!(adapter.list_tables().await.unwrap().is_empty());
}

#[tokio::test]
async fn tables_and_their_structure_come_from_the_schema() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    let adapter = adapter(&server);
    let names: Vec<String> = adapter
        .list_tables()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, vec!["order", "order.line", "product"]);
    let product = TableInfo::unqualified("product");
    let described = adapter.describe_table(&product).await.unwrap();
    assert_eq!(described.columns.len(), 5);
    let indexes = adapter.list_indexes(&product).await.unwrap();
    assert_eq!(indexes[0].columns, vec![":product/sku"]);
}

#[tokio::test]
async fn a_datalog_query_sends_the_checked_text_with_the_connection_s_database() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param(
            "q",
            "[:find ?sku ?qty :where [?e :product/sku ?sku] [?e :product/qty ?qty]]",
        ))
        .and(query_param("args", "[{:db/alias \"dev/shop\"}]"))
        .and(query_param("limit", (MAX_RESULT_ROWS + 1).to_string()))
        .respond_with(edn("[[\"RG-1\" 2] [\"NK-2\" 5]]"))
        .expect(1)
        .mount(&server)
        .await;
    let result = adapter(&server)
        .query("[:find ?sku ?qty\n :where [?e :product/sku ?sku] ; sku\n [?e :product/qty ?qty]]")
        .await
        .unwrap();
    assert_eq!(result.columns[0].name, "?sku");
    assert_eq!(result.rows.len(), 2);
    assert_eq!(result.rows[0].values()[1], Value::Integer(2));
}

/// The exploit is refused before anything is sent.
#[tokio::test]
async fn a_refused_query_never_reaches_the_server() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(edn("[[\"leaked\"]]"))
        .expect(0)
        .mount(&server)
        .await;
    let adapter = adapter(&server);
    for text in [
        r#"[:find ?x :where [(java.lang.System/getProperty "user.name") ?x]]"#,
        r#"[:find ?x :where [(clojure.core/str "a") ?x]]"#,
        r#"{:query [:find ?x :where [(slurp "/etc/passwd") ?x]] :limit 1}"#,
    ] {
        assert!(
            matches!(adapter.query(text).await, Err(DbError::Query(_))),
            "{text}"
        );
        assert!(adapter.query_read_only(text, 10).await.is_err(), "{text}");
    }
}

#[tokio::test]
async fn the_arg_map_page_is_sent_and_bounded_by_the_cap() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param("limit", "5"))
        .and(query_param("offset", "10"))
        .respond_with(edn("[[1]]"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param("limit", "3"))
        .respond_with(edn("[[1]]"))
        .expect(1)
        .mount(&server)
        .await;
    let adapter = adapter(&server);
    adapter
        .query("{:query [:find ?e :where [?e :product/sku]] :limit 5 :offset 10}")
        .await
        .unwrap();
    let read = adapter
        .query_read_only("{:query [:find ?e :where [?e :product/sku]] :limit 50}", 3)
        .await
        .unwrap();
    assert_eq!(read.rows.len(), 1);
}

#[tokio::test]
async fn more_rows_than_the_cap_is_refused() {
    let server = MockServer::start().await;
    let many = format!("[{}]", "[1] ".repeat(MAX_RESULT_ROWS + 1));
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .respond_with(edn(&many))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .query("[:find ?e :where [?e :product/sku]]")
        .await
        .unwrap_err();
    assert!(err.message().contains("cap"), "{}", err.message());
}

/// The REST server turns whatever a query answers into a sequence, so a
/// scalar comes back as its characters, or not at all for a number (seen on
/// Datomic Pro 1.0.7745). A scalar find is sent as a relation of one row.
#[tokio::test]
async fn a_scalar_find_is_sent_as_one_row() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param(
            "q",
            "[:find (count ?e) :where [?e :product/sku]]",
        ))
        .and(query_param("limit", "1"))
        .respond_with(edn("[[2]]"))
        .expect(1)
        .mount(&server)
        .await;
    let result = adapter(&server)
        .query("[:find (count ?e) . :where [?e :product/sku]]")
        .await
        .unwrap();
    assert_eq!(result.columns[0].name, "(count ?e)");
    assert_eq!(result.rows.len(), 1);
    assert_eq!(result.rows[0].values()[0], Value::Integer(2));
}

/// A tuple is one vector, which the REST server's paging would cut short.
#[tokio::test]
async fn a_tuple_find_sends_no_page() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param_is_missing("limit"))
        .respond_with(edn("[18 \"RG-1\"]"))
        .expect(1)
        .mount(&server)
        .await;
    let result = adapter(&server)
        .query("[:find [?e ?s] :where [?e :product/sku ?s]]")
        .await
        .unwrap();
    assert_eq!(result.rows[0].values()[1], Value::Text("RG-1".into()));
}

#[tokio::test]
async fn the_browse_statement_pulls_the_table_s_entities() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param(
            "q",
            "[:find (pull ?e [:db/id :product/name :product/qty :product/sku :product/tags]) \
             :in $ [?a ...] :where [?e ?a]]",
        ))
        .and(query_param(
            "args",
            "[{:db/alias \"dev/shop\"} [106 105 104 107]]",
        ))
        .and(query_param("limit", "100"))
        .respond_with(edn(
            "[[{:db/id 19, :product/sku \"NK-2\", :product/qty 5}] \
              [{:db/id 18, :product/sku \"RG-1\", :product/name \"Ring\", :product/tags [\"a\"]}]]",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let result = adapter(&server)
        .query("SELECT * FROM \"product\" LIMIT 100;")
        .await
        .unwrap();
    let names: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            ":db/id",
            ":product/name",
            ":product/qty",
            ":product/sku",
            ":product/tags"
        ]
    );
    assert_eq!(result.rows[0].values()[0], Value::Integer(18));
    assert_eq!(
        result.rows[0].values()[4],
        Value::Json(serde_json::json!(["a"]))
    );
}

#[tokio::test]
async fn browsing_an_unknown_namespace_is_a_schema_error() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    let err = adapter(&server)
        .query("SELECT * FROM \"nope\" LIMIT 1")
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Schema(_)), "{err:?}");
}

#[tokio::test]
async fn a_server_error_shows_datomic_s_explanation() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .respond_with(ResponseTemplate::new(500).set_body_string(
            "<html><head><title>Error 500 java.lang.Exception: processing clause: [?x :nope/zz], \
             message: :db.error/not-an-entity Unable to resolve entity: :nope/zz</title></head></html>",
        ))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .query("[:find ?x :where [?x :nope/zz]]")
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Query(_)));
    assert!(
        err.message().contains("Unable to resolve entity: :nope/zz"),
        "{}",
        err.message()
    );
}

#[tokio::test]
async fn a_query_needs_a_database() {
    let server = MockServer::start().await;
    let adapter = DatomicAdapter::connect(config(&server, None)).unwrap();
    let err = adapter
        .query("[:find ?e :where [?e :a/b]]")
        .await
        .unwrap_err();
    assert!(err.message().contains("database"), "{}", err.message());
}
