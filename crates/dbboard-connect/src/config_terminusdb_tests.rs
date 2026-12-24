//! Resolving a `kind = "terminusdb"` entry (ADR-0197). Kept out of
//! `config.rs`, which is already past the size the project allows a file.

use super::*;
use dbboard_config::{InMemorySecretStore, CONFIG_VERSION};

fn entry(database: Option<&str>) -> ConnectionEntry {
    ConnectionEntry {
        mcp_alias: None,
        color: None,
        tag: None,
        mcp_write: false,
        ssh: None,
        id: "graph".to_string(),
        name: "Graph".to_string(),
        kind: ConnectionKind::TerminusDb {
            base_url: "http://127.0.0.1:6363".to_string(),
            organization: Some("team".to_string()),
            database: database.map(str::to_string),
            user: "admin".to_string(),
            keyring_password_ref: "dbboard.graph.password".to_string(),
        },
    }
}

fn file(entry: ConnectionEntry) -> ConnectionFile {
    ConnectionFile {
        mcp_export: None,
        version: CONFIG_VERSION,
        connections: vec![entry],
    }
}

#[test]
fn a_terminusdb_entry_resolves_the_password_from_the_keychain() {
    let secrets = InMemorySecretStore::new();
    secrets
        .set("dbboard.graph.password", "hunter2")
        .expect("seed");
    let cfg = resolve_backend(
        &EnvSnapshot::default(),
        &file(entry(Some("shop"))),
        &secrets,
    )
    .expect("resolve");
    let BackendConfig::TerminusDb(terminus) = &cfg else {
        panic!("expected TerminusDb, got {cfg:?}");
    };
    assert_eq!(terminus.base_url, "http://127.0.0.1:6363");
    assert_eq!(terminus.organization.as_deref(), Some("team"));
    assert_eq!(terminus.database.as_deref(), Some("shop"));
    assert_eq!(terminus.user, "admin");
    assert_eq!(terminus.password, "hunter2");
    assert_eq!(format!("{cfg:?}"), "TerminusDb(<redacted>)");
}

#[test]
fn a_terminusdb_entry_without_its_password_fails() {
    let secrets = InMemorySecretStore::new();
    let err = resolve_backend(&EnvSnapshot::default(), &file(entry(None)), &secrets)
        .expect_err("no password");
    assert!(matches!(err, ConfigError::Secret(_)), "{err:?}");
}
