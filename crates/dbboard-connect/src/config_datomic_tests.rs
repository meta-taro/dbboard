//! Resolving a `kind = "datomic"` entry (ADR-0199). Kept out of `config.rs`,
//! which is already past the size the project allows a file.

use super::*;
use dbboard_config::{InMemorySecretStore, CONFIG_VERSION};

fn entry(database: Option<&str>) -> ConnectionEntry {
    ConnectionEntry {
        mcp_alias: None,
        color: None,
        tag: None,
        mcp_write: false,
        ssh: None,
        id: "facts".to_string(),
        name: "Facts".to_string(),
        kind: ConnectionKind::Datomic {
            base_url: "http://localhost:8001".to_string(),
            storage: "dev".to_string(),
            database: database.map(str::to_string),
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

/// Nothing is read from the keychain: an empty store resolves the entry.
#[test]
fn a_datomic_entry_resolves_without_the_keychain() {
    let secrets = InMemorySecretStore::new();
    let cfg = resolve_backend(
        &EnvSnapshot::default(),
        &file(entry(Some("shop"))),
        &secrets,
    )
    .expect("resolve");
    let BackendConfig::Datomic(datomic) = &cfg else {
        panic!("expected Datomic, got {cfg:?}");
    };
    assert_eq!(datomic.base_url, "http://localhost:8001");
    assert_eq!(datomic.storage, "dev");
    assert_eq!(datomic.database.as_deref(), Some("shop"));
}

#[test]
fn a_datomic_config_s_debug_form_names_its_server() {
    let cfg = resolve_backend(
        &EnvSnapshot::default(),
        &file(entry(None)),
        &InMemorySecretStore::new(),
    )
    .expect("resolve");
    let debug = format!("{cfg:?}");
    assert!(debug.starts_with("Datomic("), "{debug}");
    assert!(debug.contains("localhost:8001"), "{debug}");
}
