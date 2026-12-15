//! OS keychain credential storage: Secret Service on Linux/BSD, Keychain on macOS.

use std::fmt;
use std::sync::{Arc, RwLock};

use crate::secret::Secret;

/// Service name under which all ferrosonic credentials are filed.
const SERVICE: &str = "ferrosonic";

/// Failure talking to the OS keychain.
#[derive(Debug)]
pub enum KeyStoreError {
    /// No keychain backend is reachable (headless box, locked or absent
    /// Secret Service). Callers fall back to the next credential source.
    Unavailable(String),
    /// The backend exists but the operation failed.
    Backend(String),
}

impl fmt::Display for KeyStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(m) => write!(f, "OS keychain unavailable: {m}"),
            Self::Backend(m) => write!(f, "OS keychain error: {m}"),
        }
    }
}

impl std::error::Error for KeyStoreError {}

/// Result alias for keystore operations.
pub type KeyStoreResult<T> = Result<T, KeyStoreError>;

/// A credential backend keyed by `(service, account)`.
pub trait KeyStore: Send + Sync {
    /// Read the secret, `Ok(None)` when the account has no entry.
    ///
    /// # Errors
    /// Returns [`KeyStoreError`] when no keychain backend is reachable.
    fn get(&self, account: &str) -> KeyStoreResult<Option<Secret>>;
    /// Write (or overwrite) the secret for the account.
    ///
    /// # Errors
    /// Returns [`KeyStoreError`] when no keychain backend is reachable.
    fn set(&self, account: &str, secret: &Secret) -> KeyStoreResult<()>;
    /// Remove the account's entry; `Ok(())` when already absent.
    ///
    /// # Errors
    /// Returns [`KeyStoreError`] when no keychain backend is reachable.
    fn delete(&self, account: &str) -> KeyStoreResult<()>;
}

#[cfg(all(unix, not(target_os = "macos")))]
mod system {
    //! Secret Service keychain, item-compatible with keyring 4's store.

    use std::collections::HashMap;
    use std::future::Future;

    use secret_service::{EncryptionType, Item, SecretService};

    use super::{KeyStore, KeyStoreError, KeyStoreResult, Secret, SERVICE};

    const CONTENT_TYPE: &str = "application/octet-stream";

    /// The Secret Service keychain, reached over the session bus.
    pub(super) struct SystemKeyStore;

    /// Lookup attributes of an account's item, identical to what keyring 4
    /// wrote (no `target`), so credentials stored by 0.7.1 stay reachable.
    pub(super) fn attributes(account: &str) -> HashMap<&str, &str> {
        HashMap::from([("service", SERVICE), ("username", account)])
    }

    /// Item label shown in keychain UIs, in keyring 4's format.
    pub(super) fn label(account: &str) -> String {
        format!("keyring:{account}@{SERVICE}")
    }

    fn backend(e: impl std::fmt::Display) -> KeyStoreError {
        KeyStoreError::Backend(e.to_string())
    }

    /// Connect, then run `op` to completion on a thread of its own: callers
    /// are sync fns on tokio workers, where zbus cannot be driven in place.
    fn with_service<T, F>(op: impl FnOnce(SecretService<'static>) -> F + Send) -> KeyStoreResult<T>
    where
        T: Send,
        F: Future<Output = KeyStoreResult<T>>,
    {
        let worker = || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(backend)?;
            rt.block_on(async {
                let ss = SecretService::connect(EncryptionType::Dh)
                    .await
                    .map_err(|e| KeyStoreError::Unavailable(e.to_string()))?;
                op(ss).await
            })
        };
        std::thread::scope(|s| s.spawn(worker).join())
            .unwrap_or_else(|_| Err(backend("keychain worker panicked")))
    }

    /// The single item filed for `account` in any collection, unlocked.
    async fn find<'a>(
        ss: &'a SecretService<'_>,
        account: &str,
    ) -> KeyStoreResult<Option<Item<'a>>> {
        let found = ss
            .search_items(attributes(account))
            .await
            .map_err(backend)?;
        if !found.locked.is_empty() {
            let locked: Vec<&Item<'_>> = found.locked.iter().collect();
            ss.unlock_all(&locked).await.map_err(backend)?;
        }
        let mut items: Vec<Item<'a>> = found.unlocked.into_iter().chain(found.locked).collect();
        match items.len() {
            0 | 1 => Ok(items.pop()),
            n => Err(backend(format!("{n} keychain items match {account}"))),
        }
    }

    impl KeyStore for SystemKeyStore {
        fn get(&self, account: &str) -> KeyStoreResult<Option<Secret>> {
            with_service(|ss| async move {
                match find(&ss, account).await? {
                    Some(item) => {
                        let bytes = item.get_secret().await.map_err(backend)?;
                        Ok(Some(Secret::from_bytes(bytes)))
                    }
                    None => Ok(None),
                }
            })
        }

        fn set(&self, account: &str, secret: &Secret) -> KeyStoreResult<()> {
            with_service(|ss| async move {
                if let Some(item) = find(&ss, account).await? {
                    return item
                        .set_secret(secret.reveal_bytes(), CONTENT_TYPE)
                        .await
                        .map_err(backend);
                }
                let collection = ss.get_default_collection().await.map_err(backend)?;
                if collection.is_locked().await.map_err(backend)? {
                    collection.unlock().await.map_err(backend)?;
                }
                collection
                    .create_item(
                        &label(account),
                        attributes(account),
                        secret.reveal_bytes(),
                        true,
                        CONTENT_TYPE,
                    )
                    .await
                    .map_err(backend)?;
                Ok(())
            })
        }

        fn delete(&self, account: &str) -> KeyStoreResult<()> {
            with_service(|ss| async move {
                match find(&ss, account).await? {
                    Some(item) => item.delete().await.map_err(backend),
                    None => Ok(()),
                }
            })
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    //! Keychain Services via keyring-core's apple-native store.

    use std::sync::LazyLock;

    use keyring_core::{Entry, Error};

    use super::{KeyStore, KeyStoreError, KeyStoreResult, Secret, SERVICE};

    /// The macOS login keychain.
    pub(super) struct SystemKeyStore;

    /// One-time install of the login keychain as keyring-core's default store.
    static STORE: LazyLock<Result<(), String>> = LazyLock::new(|| {
        let store =
            apple_native_keyring_store::keychain::Store::new().map_err(|e| e.to_string())?;
        keyring_core::set_default_store(store);
        Ok(())
    });

    fn entry(account: &str) -> KeyStoreResult<Entry> {
        if let Err(e) = STORE.as_ref() {
            return Err(KeyStoreError::Unavailable(e.clone()));
        }
        Entry::new(SERVICE, account).map_err(map_err)
    }

    /// A missing or unsupported store means fall through to the next source;
    /// any other failure is a real backend error worth surfacing.
    fn map_err(e: Error) -> KeyStoreError {
        match e {
            Error::NoDefaultStore | Error::NotSupportedByStore(_) => {
                KeyStoreError::Unavailable(e.to_string())
            }
            other => KeyStoreError::Backend(other.to_string()),
        }
    }

    impl KeyStore for SystemKeyStore {
        fn get(&self, account: &str) -> KeyStoreResult<Option<Secret>> {
            match entry(account)?.get_secret() {
                Ok(bytes) => Ok(Some(Secret::from_bytes(bytes))),
                Err(Error::NoEntry) => Ok(None),
                Err(e) => Err(map_err(e)),
            }
        }

        fn set(&self, account: &str, secret: &Secret) -> KeyStoreResult<()> {
            entry(account)?
                .set_secret(secret.reveal_bytes())
                .map_err(map_err)
        }

        fn delete(&self, account: &str) -> KeyStoreResult<()> {
            match entry(account)?.delete_credential() {
                Ok(()) | Err(Error::NoEntry) => Ok(()),
                Err(e) => Err(map_err(e)),
            }
        }
    }
}

use system::SystemKeyStore;

/// Test-only override; `None` selects the real OS keychain.
static OVERRIDE: RwLock<Option<Arc<dyn KeyStore>>> = RwLock::new(None);

fn with_backend<T>(f: impl FnOnce(&dyn KeyStore) -> T) -> T {
    let guard = OVERRIDE
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.as_ref() {
        Some(store) => f(store.as_ref()),
        None => f(&SystemKeyStore),
    }
}

/// Account key uniquely identifying one server login in the keychain.
fn account(base_url: &str, username: &str) -> String {
    format!("{username}@{base_url}")
}

/// Store the password for `(base_url, username)`. Err means no keychain was
/// available; the caller should fall back to a different storage.
///
/// # Errors
/// Returns [`KeyStoreError`] when no keychain backend is reachable.
pub fn store(base_url: &str, username: &str, password: &Secret) -> KeyStoreResult<()> {
    with_backend(|s| s.set(&account(base_url, username), password))
}

/// Read the stored password. `Ok(None)` = keychain works but nothing is
/// filed; `Err` = no keychain reachable.
///
/// # Errors
/// Returns [`KeyStoreError`] when no keychain backend is reachable.
pub fn retrieve(base_url: &str, username: &str) -> KeyStoreResult<Option<Secret>> {
    with_backend(|s| s.get(&account(base_url, username)))
}

/// Delete the stored password; `Ok(())` when already absent.
///
/// # Errors
/// Returns [`KeyStoreError`] when no keychain backend is reachable.
pub fn delete(base_url: &str, username: &str) -> KeyStoreResult<()> {
    with_backend(|s| s.delete(&account(base_url, username)))
}

/// In-memory keystore for tests; never touches the OS keychain.
pub struct InMemoryKeyStore {
    map: std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>,
    /// When set, every operation reports the keychain as unavailable.
    unavailable: bool,
}

impl InMemoryKeyStore {
    /// A working in-memory store.
    #[must_use]
    pub fn new() -> Self {
        Self {
            map: std::sync::Mutex::new(std::collections::HashMap::new()),
            unavailable: false,
        }
    }

    /// A store that fails every call as if no keychain were present.
    #[must_use]
    pub fn unavailable() -> Self {
        Self {
            map: std::sync::Mutex::new(std::collections::HashMap::new()),
            unavailable: true,
        }
    }
}

impl Default for InMemoryKeyStore {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyStore for InMemoryKeyStore {
    fn get(&self, account: &str) -> KeyStoreResult<Option<Secret>> {
        if self.unavailable {
            return Err(KeyStoreError::Unavailable("test store offline".into()));
        }
        let out = {
            let map = self
                .map
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.get(account).map(|b| Secret::from_bytes(b.clone()))
        };
        Ok(out)
    }

    fn set(&self, account: &str, secret: &Secret) -> KeyStoreResult<()> {
        if self.unavailable {
            return Err(KeyStoreError::Unavailable("test store offline".into()));
        }
        {
            let mut map = self
                .map
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.insert(account.to_string(), secret.reveal_bytes().to_vec());
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> KeyStoreResult<()> {
        if self.unavailable {
            return Err(KeyStoreError::Unavailable("test store offline".into()));
        }
        {
            let mut map = self
                .map
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.remove(account);
        }
        Ok(())
    }
}

/// Install a test keystore as the process-global backend.
///
/// Hermetic tests use this so they never reach the OS keychain. Pair with
/// [`clear_test_store`]. Serialize callers (`#[serial]`); the override is
/// process-global.
pub fn install_test_store(store: Arc<dyn KeyStore>) {
    let mut guard = OVERRIDE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = Some(store);
}

/// Remove any installed test keystore, restoring the real OS keychain.
pub fn clear_test_store() {
    let mut guard = OVERRIDE
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *guard = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serial_test::serial;

    #[cfg(all(unix, not(target_os = "macos")))]
    mod secret_service_items {
        use std::collections::HashMap;

        use secret_service::{EncryptionType, SecretService};

        use super::super::system::{attributes, label, SystemKeyStore};
        use super::super::{account, KeyStore, Secret};

        #[test]
        fn item_attributes_equal_the_map_keyring_4_wrote() {
            let acct = account("https://nav.example", "alice");
            assert_eq!(
                attributes(&acct),
                HashMap::from([
                    ("service", "ferrosonic"),
                    ("username", "alice@https://nav.example"),
                ])
            );
        }

        #[test]
        fn item_label_equals_the_label_keyring_4_wrote() {
            assert_eq!(
                label("alice@https://nav.example"),
                "keyring:alice@https://nav.example@ferrosonic"
            );
        }

        type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

        /// Seed (or count) items by the literal keyring 4 attributes, bypassing `attributes`.
        fn legacy_items(acct: &str, seed: Option<&[u8]>) -> TestResult<usize> {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(async {
                let legacy = HashMap::from([("service", "ferrosonic"), ("username", acct)]);
                let ss = SecretService::connect(EncryptionType::Dh).await?;
                if let Some(secret) = seed {
                    ss.get_default_collection()
                        .await?
                        .create_item(
                            &format!("keyring:{acct}@ferrosonic"),
                            legacy.clone(),
                            secret,
                            true,
                            "application/octet-stream",
                        )
                        .await?;
                }
                let found = ss.search_items(legacy).await?;
                Ok(found.unlocked.len() + found.locked.len())
            })
        }

        #[test]
        #[ignore = "writes to the live Secret Service; run by hand with --ignored"]
        fn item_stored_by_keyring_4_is_found_replaced_and_deleted() -> TestResult<()> {
            let acct = format!(
                "legacy-proof-{}@https://ferrosonic.invalid",
                std::process::id()
            );
            assert_eq!(legacy_items(&acct, Some(b"old-secret"))?, 1);

            let got = SystemKeyStore.get(&acct)?;
            assert_eq!(got.as_ref().map(Secret::reveal), Some("old-secret"));

            SystemKeyStore.set(&acct, &Secret::from("new-secret"))?;
            assert_eq!(
                legacy_items(&acct, None)?,
                1,
                "replace must not add an item"
            );
            let got = SystemKeyStore.get(&acct)?;
            assert_eq!(got.as_ref().map(Secret::reveal), Some("new-secret"));

            SystemKeyStore.delete(&acct)?;
            assert_eq!(legacy_items(&acct, None)?, 0);
            assert!(SystemKeyStore.get(&acct)?.is_none());
            SystemKeyStore.delete(&acct)?;
            Ok(())
        }
    }

    #[test]
    fn account_key_is_username_at_base_url() {
        assert_eq!(
            account("https://nav.example", "alice"),
            "alice@https://nav.example"
        );
    }

    #[test]
    #[serial(secret_store)]
    fn store_then_retrieve_round_trips_through_backend() {
        install_test_store(Arc::new(InMemoryKeyStore::new()));
        store("https://x", "u", &Secret::from("hunter2")).unwrap();
        let got = retrieve("https://x", "u").unwrap();
        assert_eq!(got.as_ref().map(Secret::reveal), Some("hunter2"));
        clear_test_store();
    }

    #[test]
    #[serial(secret_store)]
    fn retrieve_unknown_account_is_ok_none() {
        install_test_store(Arc::new(InMemoryKeyStore::new()));
        assert!(retrieve("https://x", "nobody").unwrap().is_none());
        clear_test_store();
    }

    #[test]
    #[serial(secret_store)]
    fn delete_removes_the_entry() {
        install_test_store(Arc::new(InMemoryKeyStore::new()));
        store("https://x", "u", &Secret::from("p")).unwrap();
        delete("https://x", "u").unwrap();
        assert!(retrieve("https://x", "u").unwrap().is_none());
        clear_test_store();
    }

    #[test]
    #[serial(secret_store)]
    fn unavailable_backend_errors_on_store_and_retrieve() {
        install_test_store(Arc::new(InMemoryKeyStore::unavailable()));
        assert!(store("https://x", "u", &Secret::from("p")).is_err());
        assert!(retrieve("https://x", "u").is_err());
        clear_test_store();
    }

    #[test]
    #[serial(secret_store)]
    fn different_accounts_do_not_collide() {
        install_test_store(Arc::new(InMemoryKeyStore::new()));
        store("https://a", "u", &Secret::from("pa")).unwrap();
        store("https://b", "u", &Secret::from("pb")).unwrap();
        assert_eq!(retrieve("https://a", "u").unwrap().unwrap().reveal(), "pa");
        assert_eq!(retrieve("https://b", "u").unwrap().unwrap().reveal(), "pb");
        clear_test_store();
    }
}
