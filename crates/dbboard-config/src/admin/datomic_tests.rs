//! Add and edit for `kind = "datomic"` (ADR-0199). Kept out of `admin.rs`,
//! which is already past the size the project allows a file.

use super::tests::fresh_admin;
use super::*;

pub(super) fn datomic_draft(id: &str, database: Option<&str>) -> ConnectionDraft {
    ConnectionDraft {
        mcp_alias: None,
        color: None,
        tag: None,
        mcp_write: false,
        ssh: None,
        id: id.to_string(),
        name: format!("Facts {id}"),
        kind: ConnectionKindDraft::Datomic {
            base_url: "http://localhost:8001".to_string(),
            storage: "dev".to_string(),
            database: database.map(str::to_string),
        },
    }
}

fn edit(database: Option<&str>) -> ConnectionEditDraft {
    ConnectionEditDraft {
        name: "Renamed".to_string(),
        kind: ConnectionKindEditDraft::Datomic {
            base_url: "http://localhost:18001".to_string(),
            storage: "prod".to_string(),
            database: database.map(str::to_string),
        },
        ssh: SshEditField::Keep,
        mcp_write: None,
        mcp_alias: None,
        color: None,
        tag: None,
    }
}

/// The REST API has no login, so there is no secret: nothing reaches the
/// keychain and every field is a plain setting.
#[test]
fn add_datomic_writes_no_secret() {
    let (dir, secrets, mut admin) = fresh_admin();
    admin
        .add(datomic_draft("facts", Some("shop")))
        .expect("add datomic");
    match &admin.entries()[0].kind {
        ConnectionKind::Datomic {
            base_url,
            storage,
            database,
        } => {
            assert_eq!(base_url, "http://localhost:8001");
            assert_eq!(storage, "dev");
            assert_eq!(database.as_deref(), Some("shop"));
        }
        other => panic!("expected Datomic, got {other:?}"),
    }
    let written = std::fs::read_to_string(dir.path().join("connections.toml")).expect("read");
    assert!(written.contains(r#"kind = "datomic""#), "got: {written}");
    assert!(
        !written.contains("keyring_"),
        "a Datomic connection has no secret: {written}"
    );
    for slot in ["url", "password", "token"] {
        assert!(secrets.get(&format!("dbboard.facts.{slot}")).is_err());
    }
}

#[test]
fn update_datomic_replaces_every_field() {
    let (_dir, _secrets, mut admin) = fresh_admin();
    admin
        .add(datomic_draft("facts", Some("shop")))
        .expect("add datomic");
    admin.update("facts", edit(None)).expect("update datomic");
    assert_eq!(admin.entries()[0].name, "Renamed");
    assert_eq!(
        admin.entries()[0].kind,
        ConnectionKind::Datomic {
            base_url: "http://localhost:18001".to_string(),
            storage: "prod".to_string(),
            database: None,
        }
    );
}

#[test]
fn a_datomic_entry_cannot_be_edited_as_another_kind() {
    let (_dir, _secrets, mut admin) = fresh_admin();
    admin
        .add(datomic_draft("facts", None))
        .expect("add datomic");
    let mut wrong = edit(None);
    wrong.kind = ConnectionKindEditDraft::Turso {
        path: "x.db".to_string(),
    };
    assert!(matches!(
        admin.update("facts", wrong),
        Err(ConfigError::KindMismatch { .. })
    ));
}

/// Deleting has no keychain entry to remove, and must not fail looking for
/// one.
#[test]
fn deleting_datomic_needs_no_keychain_entry() {
    let (_dir, _secrets, mut admin) = fresh_admin();
    admin
        .add(datomic_draft("facts", None))
        .expect("add datomic");
    admin.delete("facts").expect("delete");
    assert!(admin.entries().is_empty());
}
