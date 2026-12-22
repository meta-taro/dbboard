//! The path the desktop sidebar takes for a MongoDB connection saved without
//! a database (ADR-0187), end to end against a real server: the listing the
//! tree is drawn from, then a collection list and a query in one database,
//! each through a connection scoped to it.
//!
//! The adapter's own live tests prove the commands; this proves the service
//! wires them up — that a saved entry with no database reaches
//! `list_databases`, and that a database named by the tree reaches the
//! adapter's database field.
//!
//! Ignored by default, like the adapter's. Start a server as described in
//! `crates/dbboard-mongodb/tests/live_mongodb.rs`, then
//!
//! ```sh
//! DBBOARD_TEST_MONGODB_URI=mongodb://127.0.0.1:27117/dbboard_test \
//!   cargo test -p dbboard-mcp --test live_mongodb_tree -- --ignored
//! ```

use std::sync::Arc;

use dbboard_config::{InMemorySecretStore, SecretStore};
use dbboard_mcp::service::McpService;
use dbboard_mcp::target::Target;

fn uri() -> Option<String> {
    std::env::var("DBBOARD_TEST_MONGODB_URI")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// The URI with its database path removed: the server, and no database.
fn server_only(uri: &str) -> String {
    let (scheme, rest) = uri.split_once("://").expect("a URI has a scheme");
    let authority = rest.split_once('/').map_or(rest, |(a, _)| a);
    format!("{scheme}://{authority}")
}

#[tokio::test]
#[ignore = "needs a MongoDB server; see the module docs"]
async fn a_connection_saved_without_a_database_is_drawn_as_a_tree() {
    let Some(uri) = uri() else { return };
    // Two databases with something in them, so the tree has two entries.
    let client = mongodb::Client::with_uri_str(&uri)
        .await
        .expect("driver connects");
    for (db, collection) in [("tree_shop", "orders"), ("tree_crm", "contacts")] {
        let handle = client
            .database(db)
            .collection::<mongodb::bson::Document>(collection);
        handle.drop().await.expect("dropping is allowed for a test");
        handle
            .insert_one(mongodb::bson::doc! { "n": 1 })
            .await
            .expect("seeding works");
    }

    let dir = tempfile::TempDir::new().expect("tempdir");
    let config = dir.path().join("connections.toml");
    std::fs::write(
        &config,
        "version = 1\n\n[[connections]]\nid = \"mongo\"\nname = \"Mongo\"\nkind = \"mongodb\"\nkeyring_url_ref = \"dbboard.mongo.url\"\n",
    )
    .expect("write config");
    let secrets = Arc::new(InMemorySecretStore::default());
    secrets
        .set("dbboard.mongo.url", &server_only(&uri))
        .expect("store the URI");
    let service = McpService::new(
        config,
        dir.path().join("annotations.toml"),
        dir.path().join("ui-settings.toml"),
        secrets,
    );

    let listing = service.database_listing("mongo").await.expect("listing");
    assert_eq!(listing.configured, None);
    for db in ["tree_shop", "tree_crm"] {
        assert!(listing.databases.iter().any(|d| d == db), "{listing:?}");
    }

    let tables = service
        .list_tables(Target::new("mongo", Some("tree_crm")))
        .await
        .expect("a database of the tree lists its collections");
    assert!(tables.iter().any(|t| t.name == "contacts"), "{tables:?}");
    assert!(!tables.iter().any(|t| t.name == "orders"), "{tables:?}");

    let rows = service
        .run_read_query(
            Target::new("mongo", Some("tree_shop")),
            r#"{"find": "orders"}"#,
            None,
        )
        .await
        .expect("a query runs in the database the tree named");
    assert_eq!(rows.row_count, 1);
}
