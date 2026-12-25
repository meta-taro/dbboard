//! Add and edit for `kind = "terminusdb"` (ADR-0197). Kept out of
//! `admin.rs`, which is already past the size the project allows a file.

use super::tests::fresh_admin;
use super::*;

pub(super) fn terminusdb_draft(id: &str, database: Option<&str>) -> ConnectionDraft {
    ConnectionDraft {
        mcp_alias: None,
        color: None,
        tag: None,
        mcp_write: false,
        ssh: None,
        id: id.to_string(),
        name: format!("Graph {id}"),
        kind: ConnectionKindDraft::TerminusDb {
            base_url: "http://127.0.0.1:6363".to_string(),
            organization: None,
            database: database.map(str::to_string),
            user: "admin".to_string(),
            password: "hunter2".to_string(),
        },
    }
}

fn edit(organization: Option<&str>, password: SecretField) -> ConnectionEditDraft {
    ConnectionEditDraft {
        name: "Renamed".to_string(),
        kind: ConnectionKindEditDraft::TerminusDb {
            base_url: "http://localhost:6363".to_string(),
            organization: organization.map(str::to_string),
            database: Some("shop".to_string()),
            user: "reader".to_string(),
            password,
        },
        ssh: SshEditField::Keep,
        mcp_write: None,
        mcp_alias: None,
        color: None,
        tag: None,
    }
}

#[test]
fn add_terminusdb_keeps_the_password_in_the_secret_store_only() {
    let (dir, secrets, mut admin) = fresh_admin();
    admin
        .add(terminusdb_draft("graph", Some("shop")))
        .expect("add terminusdb");
    match &admin.entries()[0].kind {
        ConnectionKind::TerminusDb {
            base_url,
            database,
            user,
            keyring_password_ref,
            ..
        } => {
            assert_eq!(base_url, "http://127.0.0.1:6363");
            assert_eq!(database.as_deref(), Some("shop"));
            assert_eq!(user, "admin");
            assert_eq!(keyring_password_ref, "dbboard.graph.password");
        }
        other => panic!("expected TerminusDb, got {other:?}"),
    }
    assert_eq!(
        secrets.get("dbboard.graph.password").expect("password"),
        "hunter2"
    );
    let written = std::fs::read_to_string(dir.path().join("connections.toml")).expect("read");
    assert!(!written.contains("hunter2"), "leaked: {written}");
    assert!(written.contains(r#"kind = "terminusdb""#), "got: {written}");
}

#[test]
fn update_terminusdb_keeps_the_password_when_untouched() {
    let (_dir, secrets, mut admin) = fresh_admin();
    admin
        .add(terminusdb_draft("graph", None))
        .expect("add terminusdb");
    admin
        .update("graph", edit(Some("team"), SecretField::Keep))
        .expect("update terminusdb");
    match &admin.entries()[0].kind {
        ConnectionKind::TerminusDb {
            base_url,
            organization,
            database,
            user,
            keyring_password_ref,
        } => {
            assert_eq!(base_url, "http://localhost:6363");
            assert_eq!(organization.as_deref(), Some("team"));
            assert_eq!(database.as_deref(), Some("shop"));
            assert_eq!(user, "reader");
            assert_eq!(keyring_password_ref, "dbboard.graph.password");
        }
        other => panic!("expected TerminusDb, got {other:?}"),
    }
    assert_eq!(
        secrets.get("dbboard.graph.password").expect("password"),
        "hunter2"
    );
}

#[test]
fn update_terminusdb_overwrites_the_password_when_set() {
    let (_dir, secrets, mut admin) = fresh_admin();
    admin
        .add(terminusdb_draft("graph", None))
        .expect("add terminusdb");
    admin
        .update(
            "graph",
            edit(None, SecretField::Set("new-pass".to_string())),
        )
        .expect("update terminusdb");
    assert_eq!(
        secrets.get("dbboard.graph.password").expect("password"),
        "new-pass"
    );
}

#[test]
fn deleting_terminusdb_removes_its_password() {
    let (_dir, secrets, mut admin) = fresh_admin();
    admin
        .add(terminusdb_draft("graph", None))
        .expect("add terminusdb");
    admin.delete("graph").expect("delete");
    assert!(secrets.get("dbboard.graph.password").is_err());
}
