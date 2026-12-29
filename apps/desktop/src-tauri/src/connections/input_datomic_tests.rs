//! The Datomic form mapping (ADR-0199). Kept out of `input.rs`, which is near
//! the size the project allows a file.

use super::*;

#[test]
fn the_add_form_maps_to_a_datomic_draft_with_a_blank_database_dropped() {
    let kind: KindInput = serde_json::from_value(serde_json::json!({
        "kind": "datomic",
        "base_url": "http://localhost:8001",
        "storage": "dev",
        "database": "  ",
    }))
    .expect("the frontend's shape deserialises");
    let draft = to_add_draft(
        "facts".to_string(),
        "Facts".to_string(),
        kind,
        None,
        false,
        None,
        MarkInput::default(),
    );
    match draft.kind {
        ConnectionKindDraft::Datomic {
            base_url,
            storage,
            database,
        } => {
            assert_eq!(base_url, "http://localhost:8001");
            assert_eq!(storage, "dev");
            assert!(database.is_none(), "blank database collapses to None");
        }
        _ => panic!("expected a Datomic draft"),
    }
}

#[test]
fn the_edit_form_maps_the_same_fields() {
    let kind: KindEditInput = serde_json::from_value(serde_json::json!({
        "kind": "datomic",
        "base_url": "http://localhost:8001",
        "storage": "dev",
        "database": "shop",
    }))
    .expect("the frontend's shape deserialises");
    let draft = to_edit_draft(
        "Facts".to_string(),
        kind,
        SshEditInput::Keep,
        None,
        None,
        MarkInput::default(),
    );
    match draft.kind {
        ConnectionKindEditDraft::Datomic {
            base_url,
            storage,
            database,
        } => {
            assert_eq!(base_url, "http://localhost:8001");
            assert_eq!(storage, "dev");
            assert_eq!(database.as_deref(), Some("shop"));
        }
        _ => panic!("expected a Datomic edit draft"),
    }
}
