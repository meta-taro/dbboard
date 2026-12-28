//! End-to-end against a real Datomic REST server.
//!
//! The unit tests run against `wiremock`, so they prove the adapter sends what
//! we *think* Datomic accepts. This proves it does: that the listing paths,
//! the query endpoint with its `:as-of` and `:history` views, and the EDN they
//! answer are what the parsers expect, and that the guard refuses the two
//! queries that were found to run code on the server.
//!
//! Skipped unless `DBBOARD_DATOMIC_URL` names a REST server, e.g.
//!
//! ```sh
//! bin/transactor config/dev-transactor.properties &
//! bin/rest -p 8001 dev datomic:dev://localhost:4334/ &
//! DBBOARD_DATOMIC_URL=http://localhost:8001 \
//!   cargo test -p dbboard-datomic --test datomic_live
//! ```
//!
//! `DBBOARD_DATOMIC_STORAGE` names the storage alias when it is not `dev`.
//!
//! The test creates its own database and writes four transactions to it. The
//! writes go over plain HTTP from here: the adapter has no write path at all,
//! which is the property everything else relies on. The REST API cannot
//! delete a database, so the throwaway one stays behind in that storage.

use dbboard_core::{ChangeKind, DatabaseAdapter, DbError, HistoryReader, TableInfo, Value};
use dbboard_datomic::{DatomicAdapter, DatomicConfig};

struct Server {
    base: String,
    storage: String,
    http: reqwest::Client,
}

impl Server {
    fn from_env() -> Option<Self> {
        let base = std::env::var("DBBOARD_DATOMIC_URL").ok()?;
        let storage = std::env::var("DBBOARD_DATOMIC_STORAGE").unwrap_or_else(|_| "dev".into());
        Some(Self {
            base: base.trim().trim_end_matches('/').to_owned(),
            storage,
            http: reqwest::Client::new(),
        })
    }

    fn adapter(&self, database: Option<&str>) -> DatomicAdapter {
        DatomicAdapter::connect(DatomicConfig {
            base_url: self.base.clone(),
            storage: self.storage.clone(),
            database: database.map(str::to_owned),
        })
        .expect("adapter")
    }

    async fn create(&self, db: &str) {
        let response = self
            .http
            .post(format!("{}/data/{}/", self.base, self.storage))
            .header("accept", "application/edn")
            .form(&[("db-name", db)])
            .send()
            .await
            .expect("create database");
        assert!(
            response.status().is_success(),
            "create: {}",
            response.status()
        );
    }

    /// Transact `tx` and return the new basis `t`.
    async fn transact(&self, db: &str, tx: &str) -> u64 {
        let response = self
            .http
            .post(format!("{}/data/{}/{db}/", self.base, self.storage))
            .header("accept", "application/edn")
            .form(&[("tx-data", tx)])
            .send()
            .await
            .expect("transact");
        let status = response.status();
        let body = response.text().await.expect("body");
        assert!(status.is_success(), "transact {status}: {body}");
        let after = body.split(":db-after").nth(1).expect(":db-after");
        let digits: String = after
            .split(":basis-t ")
            .nth(1)
            .expect(":basis-t")
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().expect("basis-t is a number")
    }
}

const SCHEMA: &str = "[{:db/ident :product/sku :db/valueType :db.type/string \
      :db/cardinality :db.cardinality/one :db/unique :db.unique/identity} \
     {:db/ident :product/name :db/valueType :db.type/string :db/cardinality :db.cardinality/one} \
     {:db/ident :product/qty :db/valueType :db.type/long :db/cardinality :db.cardinality/one} \
     {:db/ident :product/tags :db/valueType :db.type/string :db/cardinality :db.cardinality/many} \
     {:db/ident :product/maker :db/valueType :db.type/ref :db/cardinality :db.cardinality/one} \
     {:db/ident :maker/name :db/valueType :db.type/string :db/cardinality :db.cardinality/one}]";

const ENTITIES: &str = "[{:db/id \"acme\" :maker/name \"Acme\"} \
     {:product/sku \"RG-1\" :product/name \"Ring\" :product/qty 3 :product/tags [\"gold\" \"small\"] \
      :product/maker \"acme\"} \
     {:product/sku \"NK-2\" :product/name \"Necklace\" :product/qty 5}]";

const CHANGE: &str = "[[:db/add [:product/sku \"RG-1\"] :product/qty 2]]";

const REMOVE: &str = "[[:db/retractEntity [:product/sku \"NK-2\"]]]";

fn product() -> TableInfo {
    TableInfo::unqualified("product")
}

fn text(value: &Value) -> &str {
    match value {
        Value::Text(t) => t,
        other => panic!("not text: {other:?}"),
    }
}

async fn entity_id(adapter: &DatomicAdapter, sku: &str) -> i64 {
    let result = adapter
        .query(&format!("[:find ?e . :where [?e :product/sku \"{sku}\"]]"))
        .await
        .expect("find the entity");
    match result.rows[0].values()[0] {
        Value::Integer(id) => id,
        ref other => panic!("not an id: {other:?}"),
    }
}

#[tokio::test]
async fn datomic_end_to_end() {
    let Some(server) = Server::from_env() else {
        eprintln!("DBBOARD_DATOMIC_URL is not set; skipping the live Datomic test");
        return;
    };
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let db = format!("dbboard-live-{nanos}");
    server.create(&db).await;
    let t_schema = server.transact(&db, SCHEMA).await;
    let t_insert = server.transact(&db, ENTITIES).await;
    let t_change = server.transact(&db, CHANGE).await;
    let t_remove = server.transact(&db, REMOVE).await;

    let wide = server.adapter(None);
    wide.ping().await.expect("ping the server");
    assert!(wide
        .list_databases()
        .await
        .expect("databases")
        .contains(&db));

    let adapter = server.adapter(Some(&db));
    adapter.ping().await.expect("ping the database");
    check_tables(&adapter).await;
    check_reads(&adapter).await;
    check_refusals(&adapter).await;
    check_log(&adapter, [t_schema, t_insert, t_change, t_remove]).await;
    check_diff(&adapter, t_insert, t_change, t_remove).await;
    check_row_history(&adapter, t_insert, t_change).await;
    check_blame(&adapter, t_change).await;
}

async fn check_tables(adapter: &DatomicAdapter) {
    let tables: Vec<String> = adapter
        .list_tables()
        .await
        .expect("tables")
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(tables, vec!["maker", "product"]);
    let described = adapter.describe_table(&product()).await.expect("describe");
    let columns: Vec<(&str, Option<&str>)> = described
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.declared_type.as_deref()))
        .collect();
    assert_eq!(
        columns,
        vec![
            (":db/id", Some("ref")),
            (":product/maker", Some("ref")),
            (":product/name", Some("string")),
            (":product/qty", Some("long")),
            (":product/sku", Some("string")),
            (":product/tags", Some("string, many")),
        ]
    );
    let indexes = adapter.list_indexes(&product()).await.expect("indexes");
    assert_eq!(indexes[0].name, ":product/sku (unique identity)");
}

async fn check_reads(adapter: &DatomicAdapter) {
    let browse = adapter
        .query("SELECT * FROM \"product\" LIMIT 100;")
        .await
        .expect("browse");
    assert_eq!(browse.rows.len(), 1, "NK-2 was retracted");
    let ring = browse.rows[0].values();
    assert!(
        matches!(ring[1], Value::Integer(_)),
        "a ref is an id: {:?}",
        ring[1]
    );
    assert_eq!(text(&ring[2]), "Ring");
    assert_eq!(ring[3], Value::Integer(2));
    assert_eq!(ring[5], Value::Json(serde_json::json!(["gold", "small"])));

    let datalog = adapter
        .query(
            "[:find ?sku ?qty :where [?e :product/sku ?sku] [?e :product/qty ?qty] [(> ?qty 1)]]",
        )
        .await
        .expect("datalog");
    assert_eq!(datalog.rows.len(), 1);
    assert_eq!(text(&datalog.rows[0].values()[0]), "RG-1");

    // The form "Select top 100" writes for this kind.
    let first_rows = adapter
        .query(
            "{:query [:find (pull ?e [*]) :where [?a :db/ident ?ident] [?a :db/valueType] \
             [(namespace ?ident) ?ns] [(= ?ns \"product\")] [?e ?a]] :limit 100}",
        )
        .await
        .expect("first rows");
    assert_eq!(first_rows.rows.len(), 1);
    assert_eq!(first_rows.columns[0].name, ":db/id");

    let agent = adapter
        .query_read_only("[:find (count ?e) . :where [?e :product/sku]]", 10)
        .await
        .expect("an agent's read");
    assert_eq!(agent.rows[0].values()[0], Value::Integer(1));
}

/// The two queries that ran code on Datomic Pro 1.0.7745 when sent as a
/// `GET`, and the unqualified form of the same.
async fn check_refusals(adapter: &DatomicAdapter) {
    for text in [
        r#"[:find ?x :where [(java.lang.System/getProperty "user.name") ?x]]"#,
        r#"[:find ?x :where [(clojure.core/str "a" "b") ?x]]"#,
        r#"[:find ?x :where [(slurp "/etc/hosts") ?x]]"#,
    ] {
        let err = adapter.query(text).await.expect_err(text);
        assert!(matches!(err, DbError::Query(_)), "{text}: {err:?}");
    }
}

async fn check_log(adapter: &DatomicAdapter, ts: [u64; 4]) {
    let log = adapter.commit_log(10).await.expect("log");
    let hashes: Vec<String> = log.iter().map(|c| c.hash.clone()).collect();
    let expected: Vec<String> = ts.iter().rev().map(u64::to_string).collect();
    assert_eq!(hashes, expected, "newest first, no bootstrap");
    let messages: Vec<&str> = log.iter().map(|c| c.message.as_str()).collect();
    assert_eq!(
        messages,
        vec!["product", "product", "maker, product", "schema"]
    );
    assert!(log
        .iter()
        .all(|c| c.date.ends_with('Z') && !c.date.starts_with("1970")));
}

async fn check_diff(adapter: &DatomicAdapter, t_insert: u64, t_change: u64, t_remove: u64) {
    let changed = adapter
        .diff(&product(), &t_insert.to_string(), &t_change.to_string())
        .await
        .expect("diff of the change");
    assert_eq!(changed.changes.len(), 1);
    assert_eq!(changed.changes[0].kind, ChangeKind::Modified);
    assert_eq!(changed.changes[0].changed_columns, vec![3]);

    let removed = adapter
        .diff(&product(), &t_change.to_string(), &t_remove.to_string())
        .await
        .expect("diff of the removal");
    assert_eq!(removed.changes.len(), 1);
    assert_eq!(removed.changes[0].kind, ChangeKind::Removed);

    let added = adapter
        .diff(
            &product(),
            &(t_insert - 1).to_string(),
            &t_insert.to_string(),
        )
        .await
        .expect("diff of the insert");
    assert_eq!(added.changes.len(), 2);
    assert!(added.changes.iter().all(|c| c.kind == ChangeKind::Added));
}

async fn check_row_history(adapter: &DatomicAdapter, t_insert: u64, t_change: u64) {
    let id = entity_id(adapter, "RG-1").await;
    let key = vec![(":db/id".to_owned(), Value::Integer(id))];
    let history = adapter
        .row_history(&product(), &key, 10)
        .await
        .expect("row history");
    let versions: Vec<(String, Value)> = history
        .versions
        .iter()
        .map(|v| (v.commit.hash.clone(), v.values.values()[3].clone()))
        .collect();
    assert_eq!(
        versions,
        vec![
            (t_change.to_string(), Value::Integer(2)),
            (t_insert.to_string(), Value::Integer(3)),
        ]
    );
}

async fn check_blame(adapter: &DatomicAdapter, t_change: u64) {
    let blame = adapter.blame(&product()).await.expect("blame");
    assert_eq!(blame.len(), 1, "only RG-1 is current");
    assert_eq!(blame[0].commit.hash, t_change.to_string());
    assert!(blame[0].commit.date.ends_with('Z'));
}
