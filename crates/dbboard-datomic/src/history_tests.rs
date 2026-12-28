use super::*;
use crate::adapter::tests::{adapter, edn, mount_basis, mount_schema};
use dbboard_core::{ChangeKind, TableInfo};
use wiremock::matchers::{method, path, query_param_contains};
use wiremock::{Mock, MockServer};

const TX_1000: u64 = 13_194_139_534_312;
const TX_1001: u64 = 13_194_139_534_313;
const TX_1004: u64 = 13_194_139_534_316;

fn product() -> TableInfo {
    TableInfo::unqualified("product")
}

async fn mount_query(server: &MockServer, q_part: &str, args_part: &str, body: &str) {
    Mock::given(method("GET"))
        .and(path("/api/query"))
        .and(query_param_contains("q", q_part))
        .and(query_param_contains("args", args_part))
        .respond_with(edn(body))
        .mount(server)
        .await;
}

async fn mount_instants(server: &MockServer) {
    mount_query(
        server,
        "[?tx :db/txInstant ?inst] [(>= ?tx ?lo)]",
        "dev/shop",
        &format!(
            "[[13194139533312 #inst \"1970-01-01T00:00:00.000-00:00\"] \
              [{TX_1000} #inst \"2026-12-28T05:49:59.807-00:00\"] \
              [{TX_1001} #inst \"2026-12-28T05:49:59.837-00:00\"] \
              [{TX_1004} #inst \"2026-12-28T05:49:59.856-00:00\"]]"
        ),
    )
    .await;
}

#[test]
fn a_transaction_id_and_its_t() {
    assert_eq!(t_of(TX_1004), 1004);
    assert_eq!(tx_of(1004), TX_1004);
    assert_eq!(commit_t("1004").unwrap(), 1004);
    assert_eq!(commit_t(" 13194139534316 ").unwrap(), 1004);
    let err = commit_t("main").unwrap_err();
    assert!(err.message().contains("transaction"), "{}", err.message());
    assert!(commit_t("-1").is_err());
}

#[tokio::test]
async fn the_log_is_the_transactions_newest_first_without_the_bootstrap() {
    let server = MockServer::start().await;
    mount_basis(&server, 1004).await;
    mount_schema(&server).await;
    mount_instants(&server).await;
    mount_query(
        &server,
        "[?e ?a _ ?tx] [(>= ?tx ?lo)]",
        ":history true",
        &format!(
            "[[{TX_1000} 101] [{TX_1001} 104] [{TX_1001} 108] [{TX_1001} 106] [{TX_1004} 105]]"
        ),
    )
    .await;
    let log = adapter(&server).commit_log(10).await.unwrap();
    let seen: Vec<(&str, &str, &str)> = log
        .iter()
        .map(|c| (c.hash.as_str(), c.date.as_str(), c.message.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![
            ("1004", "2026-12-28T05:49:59.856Z", "product"),
            ("1001", "2026-12-28T05:49:59.837Z", "order, product"),
            ("1000", "2026-12-28T05:49:59.807Z", "schema"),
        ]
    );
    assert!(log
        .iter()
        .all(|c| c.author.is_empty() && c.email.is_empty()));
}

#[tokio::test]
async fn the_log_is_cut_to_the_limit() {
    let server = MockServer::start().await;
    mount_basis(&server, 1004).await;
    mount_schema(&server).await;
    mount_instants(&server).await;
    mount_query(
        &server,
        "[?e ?a _ ?tx] [(>= ?tx ?lo)]",
        ":history true",
        "[]",
    )
    .await;
    let log = adapter(&server).commit_log(1).await.unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].hash, "1004");
    assert!(adapter(&server).commit_log(0).await.unwrap().is_empty());
}

#[tokio::test]
async fn a_diff_compares_the_touched_entities_as_of_each_side() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    mount_query(
        &server,
        "[(<= ?tx ?hi)]",
        ":history true",
        "[[18] [19] [20]]",
    )
    .await;
    mount_query(
        &server,
        "(pull ?e",
        ":as-of 1001",
        "[[{:db/id 18, :product/sku \"RG-1\", :product/qty 3}] [{:db/id 19}] \
          [{:db/id 20, :product/sku \"GONE\"}]]",
    )
    .await;
    mount_query(
        &server,
        "(pull ?e",
        ":as-of 1004",
        "[[{:db/id 18, :product/sku \"RG-1\", :product/qty 2}] \
          [{:db/id 19, :product/sku \"NK-2\", :product/qty 5}] [{:db/id 20}]]",
    )
    .await;
    let diff = adapter(&server)
        .diff(&product(), "1001", "1004")
        .await
        .unwrap();
    let names: Vec<&str> = diff.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names[0], ":db/id");
    let kinds: Vec<ChangeKind> = diff.changes.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        vec![ChangeKind::Modified, ChangeKind::Added, ChangeKind::Removed]
    );
    assert_eq!(diff.changes[0].changed_columns, vec![2]);
    assert_eq!(
        diff.changes[0].after.as_ref().unwrap().values()[2],
        Value::Integer(2)
    );
}

#[tokio::test]
async fn a_diff_refuses_what_is_not_a_transaction() {
    let server = MockServer::start().await;
    let err = adapter(&server)
        .diff(&product(), "main", "1004")
        .await
        .unwrap_err();
    assert!(matches!(err, DbError::Query(_)));
}

#[tokio::test]
async fn a_diff_of_too_many_entities_is_refused() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    let many = format!(
        "[{}]",
        (0..=MAX_DIFF_ENTITIES)
            .map(|i| format!("[{i}]"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    mount_query(&server, "[(<= ?tx ?hi)]", ":history true", &many).await;
    let err = adapter(&server)
        .diff(&product(), "1001", "1004")
        .await
        .unwrap_err();
    assert!(err.message().contains("at most"), "{}", err.message());
}

#[tokio::test]
async fn a_row_s_history_is_the_entity_as_of_each_transaction_that_touched_it() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    mount_query(
        &server,
        ":in $ ?e [?a ...]",
        ":history true",
        &format!(
            "[[{TX_1001} #inst \"2026-12-28T05:49:59.837-00:00\"] \
              [{TX_1004} #inst \"2026-12-28T05:49:59.856-00:00\"]]"
        ),
    )
    .await;
    mount_query(
        &server,
        "(pull ?e",
        ":as-of 1001",
        "[[{:db/id 18, :product/qty 3}]]",
    )
    .await;
    mount_query(
        &server,
        "(pull ?e",
        ":as-of 1004",
        "[[{:db/id 18, :product/qty 2}]]",
    )
    .await;
    let key = vec![(ID_COLUMN.to_owned(), Value::Integer(18))];
    let history = adapter(&server)
        .row_history(&product(), &key, 10)
        .await
        .unwrap();
    let versions: Vec<(&str, &Value)> = history
        .versions
        .iter()
        .map(|v| (v.commit.hash.as_str(), &v.values.values()[2]))
        .collect();
    assert_eq!(
        versions,
        vec![("1004", &Value::Integer(2)), ("1001", &Value::Integer(3))]
    );
    assert_eq!(history.versions[0].commit.message, "product");
}

#[tokio::test]
async fn a_row_is_named_by_its_entity_id() {
    let server = MockServer::start().await;
    let err = adapter(&server)
        .row_history(
            &product(),
            &[("sku".to_owned(), Value::Text("RG-1".into()))],
            5,
        )
        .await
        .unwrap_err();
    assert!(err.message().contains(":db/id"), "{}", err.message());
    let adapter = adapter(&server);
    assert_eq!(
        adapter.row_key(&product()).await.unwrap(),
        Some(vec![":db/id".to_owned()])
    );
}

#[tokio::test]
async fn blame_is_the_latest_transaction_for_each_current_entity() {
    let server = MockServer::start().await;
    mount_schema(&server).await;
    mount_instants(&server).await;
    mount_query(&server, ":where [?e ?a]]", "dev/shop", "[[18] [19]]").await;
    mount_query(
        &server,
        "(max ?tx)",
        ":history true",
        &format!("[[18 {TX_1004}] [19 {TX_1001}] [20 {TX_1004}]]"),
    )
    .await;
    let blame = adapter(&server).blame(&product()).await.unwrap();
    let seen: Vec<(&Value, &str)> = blame
        .iter()
        .map(|b| (&b.key.values()[0], b.commit.hash.as_str()))
        .collect();
    assert_eq!(
        seen,
        vec![(&Value::Integer(18), "1004"), (&Value::Integer(19), "1001")]
    );
    assert_eq!(blame[0].commit.date, "2026-12-28T05:49:59.856Z");
}

/// Every query the history issues passes the same guard a typed one does.
#[test]
fn the_history_s_own_queries_pass_the_guard() {
    for text in [
        TX_SINCE,
        TOUCHED_SINCE,
        TOUCHED_BETWEEN,
        ENTITY_TXS,
        CURRENT_ENTITIES,
        LATEST_TX,
    ] {
        assert!(internal(text).is_ok(), "{text}");
    }
}
