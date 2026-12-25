//! The TerminusDB form mapping (ADR-0197). Kept out of `input.rs`, which is
//! near the size the project allows a file.

use super::*;

#[test]
fn the_add_form_maps_to_a_terminusdb_draft_with_blank_defaults_dropped() {
    let kind: KindInput = serde_json::from_value(serde_json::json!({
        "kind": "terminusdb",
        "base_url": "http://127.0.0.1:6363",
        "organization": "  ",
        "database": "",
        "user": "admin",
        "password": "root",
    }))
    .expect("the frontend's shape deserialises");
    let draft = to_add_draft(
        "graph".to_string(),
        "Graph".to_string(),
        kind,
        None,
        false,
        None,
        MarkInput::default(),
    );
    match draft.kind {
        ConnectionKindDraft::TerminusDb {
            base_url,
            organization,
            database,
            user,
            password,
        } => {
            assert_eq!(base_url, "http://127.0.0.1:6363");
            assert!(organization.is_none(), "blank team collapses to None");
            assert!(database.is_none(), "blank database collapses to None");
            assert_eq!(user, "admin");
            assert_eq!(password, "root");
        }
        _ => panic!("expected a TerminusDB draft"),
    }
}

#[test]
fn the_edit_form_keeps_the_password_when_left_blank() {
    let kind: KindEditInput = serde_json::from_value(serde_json::json!({
        "kind": "terminusdb",
        "base_url": "http://127.0.0.1:6363",
        "organization": "team",
        "database": "shop",
        "user": "admin",
        "password": "",
    }))
    .expect("the frontend's shape deserialises");
    let draft = to_edit_draft(
        "Graph".to_string(),
        kind,
        SshEditInput::Keep,
        None,
        None,
        MarkInput::default(),
    );
    match draft.kind {
        ConnectionKindEditDraft::TerminusDb {
            organization,
            database,
            password,
            ..
        } => {
            assert_eq!(organization.as_deref(), Some("team"));
            assert_eq!(database.as_deref(), Some("shop"));
            assert!(matches!(password, SecretField::Keep));
        }
        _ => panic!("expected a TerminusDB edit draft"),
    }
}
