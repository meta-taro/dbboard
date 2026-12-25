//! Every secret in one keychain item (ADR-0179).
//!
//! macOS ties a keychain item's "Always allow" to the code signature of the
//! app that was granted it. dbboard ships unsigned (ADR-0106), so every
//! build is a stranger to the keychain and every grant is lost on update.
//! With one item per secret that meant one prompt per stored secret after
//! each update; with every secret in a single item it is one prompt.
//!
//! [`OneItemStore`] keeps a JSON map of `key_ref → value` under the reserved
//! reference [`ONE_ITEM_REF`] in its backend. A reference not yet in the map
//! is looked up in the backend under its own name, the way earlier versions
//! stored it, and copied into the map when found. That copy is left where it
//! was, so an older build still finds it; it is removed only when the secret
//! is changed or deleted here, at which point the older copy would be stale.

use std::collections::BTreeMap;
use std::sync::Mutex;

use super::{SecretError, SecretStore};

/// The backend reference the map of every secret is stored under.
pub const ONE_ITEM_REF: &str = "dbboard.all-secrets";

/// A [`SecretStore`] that keeps every secret in one entry of `backend`.
///
/// Reads and writes inside one process are serialised by a lock. Two
/// processes writing at the same moment (the app and `dbboard-mcp` both
/// saving a connection) can still lose one of the two writes; saving a
/// connection is rare and by hand, so that is accepted (ADR-0179).
#[derive(Debug)]
pub struct OneItemStore<B> {
    backend: B,
    /// The backend reference the map lives under: [`ONE_ITEM_REF`], or a
    /// profile's own item ([`profile_item_ref`]).
    item: String,
    lock: Mutex<()>,
}

/// The item a profile chosen with `DBBOARD_CONFIG_DIR` keeps its secrets
/// in, so that it never reads or rewrites the default profile's item.
///
/// One item per profile is what makes a second profile safe at all: with a
/// single shared item, saving one demo connection rewrote the item holding
/// every real password, and asked the keychain to let it do so. The suffix
/// is a stable hash of the directory as given, so the same directory finds
/// the same item on every launch, and from `dbboard-mcp` as from the app.
#[must_use]
pub fn profile_item_ref(config_dir: &str) -> String {
    // FNV-1a, 64-bit: stable across releases and platforms, which the
    // standard library's hasher does not promise.
    let hash = config_dir.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    format!("{ONE_ITEM_REF}.profile-{hash:016x}")
}

impl<B: SecretStore> OneItemStore<B> {
    pub fn new(backend: B) -> Self {
        Self::in_item(backend, ONE_ITEM_REF.to_owned())
    }

    /// A store whose map lives under `item` instead of [`ONE_ITEM_REF`].
    pub fn in_item(backend: B, item: String) -> Self {
        Self {
            backend,
            item,
            lock: Mutex::new(()),
        }
    }

    /// Whether secrets stored one per item by a version before ADR-0179 can
    /// be here. Only the default profile has any: a named profile looking
    /// for them would read, or delete, the default profile's secrets, and
    /// ask the keychain for each one.
    fn has_older_copies(&self) -> bool {
        self.item == ONE_ITEM_REF
    }

    /// Whether `key_ref` names an item that holds a map, this one's or the
    /// default profile's. Neither may be read or written as one secret.
    fn is_reserved(&self, key_ref: &str) -> bool {
        key_ref == self.item || key_ref == ONE_ITEM_REF
    }

    fn load(&self) -> Result<BTreeMap<String, String>, SecretError> {
        let raw = match self.backend.get(&self.item) {
            Ok(raw) => raw,
            Err(SecretError::NotFound(_)) => return Ok(BTreeMap::new()),
            Err(e) => return Err(e),
        };
        // An item that does not parse is never overwritten: writing an
        // empty map over it would delete every saved password at once.
        serde_json::from_str(&raw).map_err(|e| SecretError::Backend {
            key_ref: self.item.clone(),
            source: Box::new(e),
        })
    }

    fn save(&self, map: &BTreeMap<String, String>) -> Result<(), SecretError> {
        let raw = serde_json::to_string(map).map_err(|e| SecretError::Backend {
            key_ref: self.item.clone(),
            source: Box::new(e),
        })?;
        self.backend.set(&self.item, &raw)
    }

    fn guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

fn reserved(key_ref: &str) -> SecretError {
    SecretError::Backend {
        key_ref: key_ref.to_owned(),
        source: "this reference is reserved for the item holding every secret".into(),
    }
}

impl<B: SecretStore> SecretStore for OneItemStore<B> {
    fn get(&self, key_ref: &str) -> Result<String, SecretError> {
        if self.is_reserved(key_ref) {
            return Err(reserved(key_ref));
        }
        let _guard = self.guard();
        let mut map = self.load()?;
        if let Some(value) = map.get(key_ref) {
            return Ok(value.clone());
        }
        if !self.has_older_copies() {
            return Err(SecretError::NotFound(key_ref.to_owned()));
        }
        let value = self.backend.get(key_ref)?;
        map.insert(key_ref.to_owned(), value.clone());
        // Best effort: the secret was read, and failing to copy it only
        // means it is looked up the old way again next time.
        let _ = self.save(&map);
        Ok(value)
    }

    fn set(&self, key_ref: &str, value: &str) -> Result<(), SecretError> {
        if self.is_reserved(key_ref) {
            return Err(reserved(key_ref));
        }
        let _guard = self.guard();
        let mut map = self.load()?;
        map.insert(key_ref.to_owned(), value.to_owned());
        self.save(&map)?;
        // The old per-item copy now holds a stale value. Removing it keeps
        // an older build from connecting with the previous password.
        if self.has_older_copies() {
            let _ = self.backend.delete(key_ref);
        }
        Ok(())
    }

    fn delete(&self, key_ref: &str) -> Result<(), SecretError> {
        if self.is_reserved(key_ref) {
            return Err(reserved(key_ref));
        }
        let _guard = self.guard();
        let mut map = self.load()?;
        let in_map = map.remove(key_ref).is_some();
        if in_map {
            self.save(&map)?;
        }
        if !self.has_older_copies() {
            return if in_map {
                Ok(())
            } else {
                Err(SecretError::NotFound(key_ref.to_owned()))
            };
        }
        match self.backend.delete(key_ref) {
            Ok(()) => Ok(()),
            Err(SecretError::NotFound(_)) if in_map => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::InMemorySecretStore;

    /// Counts backend reads, which is what a keychain prompt costs.
    #[derive(Default)]
    struct Counting {
        inner: InMemorySecretStore,
        reads: Mutex<Vec<String>>,
    }

    impl SecretStore for Counting {
        fn get(&self, key_ref: &str) -> Result<String, SecretError> {
            self.reads.lock().unwrap().push(key_ref.to_owned());
            self.inner.get(key_ref)
        }
        fn set(&self, key_ref: &str, value: &str) -> Result<(), SecretError> {
            self.inner.set(key_ref, value)
        }
        fn delete(&self, key_ref: &str) -> Result<(), SecretError> {
            self.inner.delete(key_ref)
        }
    }

    impl Counting {
        fn distinct_items_read(&self) -> Vec<String> {
            let mut v = self.reads.lock().unwrap().clone();
            v.sort();
            v.dedup();
            v
        }
    }

    #[test]
    fn secrets_written_here_all_live_in_one_item() {
        let store = OneItemStore::new(Counting::default());
        store.set("dbboard.a.url", "u1").unwrap();
        store.set("dbboard.b.token", "t1").unwrap();
        store.set("dbboard.c.url", "u2").unwrap();

        assert_eq!(store.get("dbboard.a.url").unwrap(), "u1");
        assert_eq!(store.get("dbboard.b.token").unwrap(), "t1");
        assert_eq!(store.get("dbboard.c.url").unwrap(), "u2");
        assert_eq!(store.backend.distinct_items_read(), vec![ONE_ITEM_REF]);
        assert!(matches!(
            store.backend.inner.get("dbboard.a.url"),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn a_profile_keeps_its_secrets_out_of_the_default_item() {
        let item = profile_item_ref("/tmp/dbboard-demo/config");
        let store = OneItemStore::in_item(Counting::default(), item.clone());
        store.set("dbboard.demo.url", "mysql://demo").unwrap();

        assert_eq!(store.get("dbboard.demo.url").unwrap(), "mysql://demo");
        assert!(store.backend.inner.get(&item).is_ok());
        assert!(matches!(
            store.backend.inner.get(ONE_ITEM_REF),
            Err(SecretError::NotFound(_))
        ));
        // A per-secret item of the default profile is not looked at.
        store
            .backend
            .inner
            .set("dbboard.real.url", "secret")
            .unwrap();
        assert!(matches!(
            store.get("dbboard.real.url"),
            Err(SecretError::NotFound(_))
        ));
        // Nor changed or removed through it.
        store.set("dbboard.real.url", "other").unwrap();
        store.delete("dbboard.real.url").unwrap();
        assert_eq!(
            store.backend.inner.get("dbboard.real.url").unwrap(),
            "secret"
        );
        // Neither map can be read or written as a single secret.
        assert!(store.get(ONE_ITEM_REF).is_err());
        assert!(store.set(&item, "x").is_err());
    }

    #[test]
    fn a_secret_an_earlier_version_stored_is_found_and_copied_in() {
        let backend = Counting::default();
        backend.inner.set("dbboard.old.url", "legacy").unwrap();
        let store = OneItemStore::new(backend);

        assert_eq!(store.get("dbboard.old.url").unwrap(), "legacy");
        // Second read is served from the one item, not the old entry.
        store.backend.reads.lock().unwrap().clear();
        assert_eq!(store.get("dbboard.old.url").unwrap(), "legacy");
        assert_eq!(store.backend.distinct_items_read(), vec![ONE_ITEM_REF]);
    }

    #[test]
    fn the_old_copy_stays_for_an_older_build_until_the_secret_changes() {
        let backend = Counting::default();
        backend.inner.set("dbboard.old.url", "legacy").unwrap();
        let store = OneItemStore::new(backend);

        store.get("dbboard.old.url").unwrap();
        assert_eq!(
            store.backend.inner.get("dbboard.old.url").unwrap(),
            "legacy"
        );

        store.set("dbboard.old.url", "new").unwrap();
        assert_eq!(store.get("dbboard.old.url").unwrap(), "new");
        assert!(matches!(
            store.backend.inner.get("dbboard.old.url"),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn an_unknown_reference_is_not_found() {
        let store = OneItemStore::new(InMemorySecretStore::new());
        assert!(matches!(store.get("nope"), Err(SecretError::NotFound(_))));
        assert!(matches!(
            store.delete("nope"),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn delete_removes_it_from_the_item_and_the_old_entry() {
        let backend = InMemorySecretStore::new();
        backend.set("dbboard.x.url", "legacy").unwrap();
        let store = OneItemStore::new(backend);
        store.get("dbboard.x.url").unwrap();

        store.delete("dbboard.x.url").unwrap();
        assert!(matches!(
            store.get("dbboard.x.url"),
            Err(SecretError::NotFound(_))
        ));
    }

    #[test]
    fn an_item_that_does_not_parse_is_never_overwritten() {
        let backend = InMemorySecretStore::new();
        backend.set(ONE_ITEM_REF, "not json").unwrap();
        let store = OneItemStore::new(backend);

        assert!(matches!(
            store.set("dbboard.a.url", "u"),
            Err(SecretError::Backend { .. })
        ));
        assert_eq!(store.backend.get(ONE_ITEM_REF).unwrap(), "not json");
    }

    #[test]
    fn the_reserved_reference_cannot_be_used_as_a_secret() {
        let store = OneItemStore::new(InMemorySecretStore::new());
        assert!(store.set(ONE_ITEM_REF, "x").is_err());
        assert!(store.get(ONE_ITEM_REF).is_err());
        assert!(store.delete(ONE_ITEM_REF).is_err());
    }
}
