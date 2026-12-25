use super::*;
use crate::adapter::TerminusConfig;
use dbboard_core::ChangeKind;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const SEED: &str = "jghf04195716jbkq4bphv3dgjmstaks";
const RESTOCK: &str = "zsxzg2o4utt6u2nngg8ym2ea7ucmxxl";
const DROP: &str = "ukgzikabqjj59yzhcadk9333i486oqm";

fn adapter(server: &MockServer) -> TerminusAdapter {
    TerminusAdapter::connect(TerminusConfig {
        base_url: server.uri(),
        organization: None,
        database: Some("shop".into()),
        user: "admin".into(),
        password: "root".into(),
    })
    .unwrap()
}

fn product() -> TableInfo {
    TableInfo::unqualified("Product")
}

fn gauge(stock: i64) -> JsonValue {
    json!({"@id":"Product/RG-1","@type":"Product","name":"Rain gauge","sku":"RG-1","stock":stock})
}

fn entry(id: &str, author: &str, message: &str) -> JsonValue {
    // The literal is longer than an f64 holds, exactly as TerminusDB sends it.
    let raw = format!(
        r#"{{"identifier":"{id}","author":"{author}","message":"{message}","timestamp":1798125952.07791411042944785276}}"#
    );
    serde_json::from_str(&raw).unwrap()
}

/// The document `id` at commit `at`, as a mock.
async fn mount_document_at(server: &MockServer, at: &str, id: &str, docs: JsonValue) {
    Mock::given(method("GET"))
        .and(path(format!("/api/document/admin/shop/local/commit/{at}")))
        .and(query_param("id", id))
        .respond_with(ResponseTemplate::new(200).set_body_json(docs))
        .mount(server)
        .await;
}

#[test]
fn a_long_decimal_timestamp_becomes_an_rfc3339_time() {
    let ts: JsonValue = serde_json::from_str("1798125952.07791411042944785276").unwrap();
    assert_eq!(date(&ts), "2026-12-24T15:25:52.077914Z");
}

#[test]
fn a_timestamp_that_is_not_a_number_is_shown_as_sent() {
    assert_eq!(date(&json!("yesterday")), "\"yesterday\"");
}

#[test]
fn a_log_entry_is_a_commit() {
    let c = commit(&entry(DROP, "carol", "drop"));
    assert_eq!(c.hash, DROP);
    assert_eq!(c.author, "carol");
    assert_eq!(c.message, "drop");
    assert_eq!(c.email, "");
    assert!(c.date.starts_with("2026-12-24T"));
}

#[test]
fn the_diff_ops_are_sorted_by_kind_and_class() {
    let answer = json!([
        {"@id":"Product/RG-1","stock":{"@after":12,"@before":9,"@op":"SwapValue"}},
        {"@insert":{"@id":"Product/NEW","@type":"Product","sku":"NEW"},"@op":"Insert"},
        {"@delete":{"@id":"Product/WV-2","@type":"Product","sku":"WV-2"},"@op":"Delete"},
        {"@insert":{"@id":"Person/P1","@type":"Person"},"@op":"Insert"},
        {"@id":"Person/P1","name":{"@after":"b","@before":"a","@op":"SwapValue"}},
        {"@id":"ProductLine/X","name":{"@after":"b","@before":"a","@op":"SwapValue"}}
    ]);
    let patches = Patches::of_class(&answer, "Product");
    assert_eq!(patches.changed, vec!["Product/RG-1"]);
    assert_eq!(patches.added.len(), 1);
    assert_eq!(patches.removed.len(), 1);
    assert_eq!(patches.added[0]["@id"], "Product/NEW");
}

/// Seen on TerminusDB 12: replacing a document re-keys its random-keyed
/// subdocuments, so the same content comes back under a new `@id`.
#[test]
fn a_subdocument_that_only_got_a_new_id_has_not_changed() {
    let spec = |id: &str| Value::Json(json!({"@id": id, "@type":"Spec","unit":"mm"}));
    let before = Row::new(vec![Value::Integer(9), spec("Product/RG-1/spec/Spec/a")]);
    let after = Row::new(vec![Value::Integer(12), spec("Product/RG-1/spec/Spec/b")]);
    let changed = change(Some(before.clone()), Some(after)).unwrap();
    assert_eq!(changed.changed_columns, vec![0]);
    // The rows shown keep the ids.
    assert_eq!(changed.before.unwrap(), before);

    let same = Row::new(vec![Value::Integer(9), spec("x/a")]);
    let renamed = Row::new(vec![Value::Integer(9), spec("x/b")]);
    assert!(change(Some(same), Some(renamed)).is_none());
}

#[test]
fn a_subdocument_whose_content_changed_has_changed() {
    let before = Row::new(vec![Value::Json(json!({"@id":"a","unit":"mm"}))]);
    let after = Row::new(vec![Value::Json(json!({"@id":"b","unit":"cm"}))]);
    assert_eq!(
        change(Some(before), Some(after)).unwrap().changed_columns,
        vec![0]
    );
}

#[tokio::test]
async fn the_commit_log_is_read_newest_first() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/log/admin/shop"))
        .and(query_param("count", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            entry(DROP, "carol", "drop"),
            entry(RESTOCK, "bob", "restock"),
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let log = adapter(&server).commit_log(2).await.unwrap();
    let hashes: Vec<&str> = log.iter().map(|c| c.hash.as_str()).collect();
    assert_eq!(hashes, vec![DROP, RESTOCK]);
}

#[tokio::test]
async fn a_diff_maps_swap_insert_and_delete() {
    let server = MockServer::start().await;
    crate::adapter::tests::mount_schema(&server).await;
    Mock::given(method("POST"))
        .and(path("/api/diff/admin/shop"))
        .and(body_json(json!({"before_data_version": SEED, "after_data_version": DROP})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"@id":"Product/RG-1","stock":{"@after":12,"@before":9,"@op":"SwapValue"}},
            {"@delete":{"@id":"Product/WV-2","@type":"Product","name":"Wind vane","sku":"WV-2","stock":7},"@op":"Delete"},
            {"@insert":{"@id":"Product/TH-3","@type":"Product","name":"Thermometer","sku":"TH-3","stock":1,
                        "spec":{"@type":"Spec","range":[-40,60]}},"@op":"Insert"}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    mount_document_at(&server, SEED, "Product/RG-1", json!([gauge(9)])).await;
    mount_document_at(&server, DROP, "Product/RG-1", json!([gauge(12)])).await;

    let diff = adapter(&server).diff(&product(), SEED, DROP).await.unwrap();
    let names: Vec<&str> = diff.columns.iter().map(|c| c.name.as_str()).collect();
    // `spec` is not in the schema; it is still shown, after the known columns.
    assert_eq!(names, vec!["@id", "sku", "name", "stock", "spec"]);
    let kinds: Vec<ChangeKind> = diff.changes.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        vec![ChangeKind::Added, ChangeKind::Removed, ChangeKind::Modified]
    );
    let modified = &diff.changes[2];
    assert_eq!(modified.changed_columns, vec![3]);
    assert_eq!(
        modified.before.as_ref().unwrap().values()[3],
        Value::Integer(9)
    );
    assert_eq!(
        modified.after.as_ref().unwrap().values()[3],
        Value::Integer(12)
    );
    assert_eq!(
        diff.changes[0].after.as_ref().unwrap().values()[4],
        Value::Json(json!({"@type":"Spec","range":[-40,60]}))
    );
}

#[tokio::test]
async fn a_diff_refuses_something_that_is_not_a_commit_before_any_request() {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::any())
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;
    let err = adapter(&server)
        .diff(&product(), "../woql", DROP)
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Query(_)));
}

#[tokio::test]
async fn a_diff_with_too_many_changed_documents_is_refused() {
    let server = MockServer::start().await;
    crate::adapter::tests::mount_schema(&server).await;
    let patches: Vec<JsonValue> = (0..=MAX_DIFF_DOCUMENTS)
        .map(|i| json!({"@id": format!("Product/{i}"), "stock":{"@op":"SwapValue","@before":1,"@after":2}}))
        .collect();
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(patches))
        .mount(&server)
        .await;
    let err = adapter(&server)
        .diff(&product(), SEED, DROP)
        .await
        .unwrap_err();
    assert!(err.message().contains(&MAX_DIFF_DOCUMENTS.to_string()));
}

#[tokio::test]
async fn a_row_history_reads_the_document_at_each_commit() {
    let server = MockServer::start().await;
    crate::adapter::tests::mount_schema(&server).await;
    Mock::given(method("GET"))
        .and(path("/api/history/admin/shop"))
        .and(query_param("id", "Product/RG-1"))
        .and(query_param("count", "10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            entry(DROP, "carol", "drop"),
            entry(RESTOCK, "bob", "restock"),
            entry(SEED, "alice", "seed"),
        ])))
        .mount(&server)
        .await;
    // At DROP the document is gone: that commit is not a version of it.
    mount_document_at(&server, DROP, "Product/RG-1", json!([])).await;
    mount_document_at(&server, RESTOCK, "Product/RG-1", json!([gauge(12)])).await;
    mount_document_at(&server, SEED, "Product/RG-1", json!([gauge(9)])).await;

    let key = vec![("@id".to_owned(), Value::Text("Product/RG-1".into()))];
    let history = adapter(&server)
        .row_history(&product(), &key, 10)
        .await
        .unwrap();
    let authors: Vec<&str> = history
        .versions
        .iter()
        .map(|v| v.commit.author.as_str())
        .collect();
    assert_eq!(authors, vec!["bob", "alice"]);
    assert_eq!(history.versions[1].values.values()[3], Value::Integer(9));
}

#[tokio::test]
async fn a_row_history_needs_the_id() {
    let server = MockServer::start().await;
    let key = vec![("sku".to_owned(), Value::Text("RG-1".into()))];
    let err = adapter(&server)
        .row_history(&product(), &key, 10)
        .await
        .unwrap_err();
    assert!(err.message().contains("@id"));
}

#[tokio::test]
async fn blame_is_the_newest_commit_of_each_document() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/document/admin/shop"))
        .and(query_param("type", "Product"))
        .and(query_param("count", MAX_BLAME_DOCUMENTS.to_string()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([gauge(12)])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/history/admin/shop"))
        .and(query_param("id", "Product/RG-1"))
        .and(query_param("count", "1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([entry(RESTOCK, "bob", "restock")])),
        )
        .expect(1)
        .mount(&server)
        .await;
    let blame = adapter(&server).blame(&product()).await.unwrap();
    assert_eq!(blame.len(), 1);
    assert_eq!(blame[0].key.values(), &[Value::Text("Product/RG-1".into())]);
    assert_eq!(blame[0].commit.author, "bob");
}

#[tokio::test]
async fn the_row_key_is_the_id() {
    let server = MockServer::start().await;
    assert_eq!(
        adapter(&server).row_key(&product()).await.unwrap(),
        Some(vec!["@id".to_owned()])
    );
}
