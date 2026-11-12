use std::sync::Arc;

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredCredential {
    pub username: String,
    pub secret: String,
}

impl std::fmt::Debug for StoredCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredCredential")
            .field("username", &self.username)
            .field("secret", &"<redacted>")
            .finish()
    }
}

pub trait CredentialStore: Send + Sync {
    fn save(&self, account: &str, credential: &StoredCredential) -> Result<(), String>;
    fn load(&self, account: &str) -> Result<Option<StoredCredential>, String>;
    fn clear(&self, account: &str) -> Result<(), String>;
}

pub struct KeyringCredentialStore {
    service: String,
}

impl KeyringCredentialStore {
    /// `service` is the OS keyring service; scrobble accounts are entries
    /// under it, so preview and release credentials never mix.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, account: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, account).map_err(|e| format!("keyring unavailable: {e}"))
    }
}

impl CredentialStore for KeyringCredentialStore {
    fn save(&self, account: &str, credential: &StoredCredential) -> Result<(), String> {
        let json = serde_json::to_string(credential).map_err(|e| e.to_string())?;
        self.entry(account)?
            .set_password(&json)
            .map_err(|e| format!("keyring write failed: {e}"))
    }

    fn load(&self, account: &str) -> Result<Option<StoredCredential>, String> {
        match self.entry(account)?.get_password() {
            Ok(json) => serde_json::from_str(&json)
                .map(Some)
                .map_err(|e| e.to_string()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("keyring read failed: {e}")),
        }
    }

    fn clear(&self, account: &str) -> Result<(), String> {
        match self.entry(account)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("keyring delete failed: {e}")),
        }
    }
}

#[derive(Default)]
pub struct MemoryCredentialStore {
    inner: std::sync::Mutex<std::collections::HashMap<String, StoredCredential>>,
}

impl CredentialStore for MemoryCredentialStore {
    fn save(&self, service: &str, credential: &StoredCredential) -> Result<(), String> {
        self.inner
            .lock()
            .unwrap()
            .insert(service.to_string(), credential.clone());
        Ok(())
    }

    fn load(&self, service: &str) -> Result<Option<StoredCredential>, String> {
        Ok(self.inner.lock().unwrap().get(service).cloned())
    }

    fn clear(&self, service: &str) -> Result<(), String> {
        self.inner.lock().unwrap().remove(service);
        Ok(())
    }
}

/// Store for scrobble credentials: the OS keyring when the startup probe
/// found it usable, otherwise session-only memory (spec T8-D2). The service
/// comes from the identity switch, so preview and release credentials never
/// mix.
pub fn select_credential_store(persistent: bool) -> Arc<dyn CredentialStore> {
    if persistent {
        Arc::new(KeyringCredentialStore::new(
            crate::identity::KEYRING_SERVICE,
        ))
    } else {
        Arc::new(MemoryCredentialStore::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trips() {
        let store = MemoryCredentialStore::default();
        assert!(store.load("lastfm").unwrap().is_none());
        let cred = StoredCredential {
            username: "v".into(),
            secret: "s".into(),
        };
        store.save("lastfm", &cred).unwrap();
        assert_eq!(store.load("lastfm").unwrap(), Some(cred));
        store.clear("lastfm").unwrap();
        assert!(store.load("lastfm").unwrap().is_none());
    }

    #[test]
    fn debug_redacts_the_secret() {
        let cred = StoredCredential {
            username: "v".into(),
            secret: "super-secret".into(),
        };
        let text = format!("{cred:?}");
        assert!(!text.contains("super-secret"), "{text}");
        assert!(text.contains("<redacted>"));
        assert!(text.contains("v"));
    }

    #[test]
    fn fallback_selection_is_session_only() {
        let store = select_credential_store(false);
        let cred = StoredCredential {
            username: "v".into(),
            secret: "s".into(),
        };
        store.save("lastfm", &cred).unwrap();
        assert_eq!(store.load("lastfm").unwrap(), Some(cred));
        let fresh_session = select_credential_store(false);
        assert!(fresh_session.load("lastfm").unwrap().is_none());
        store.clear("lastfm").unwrap();
        assert!(store.load("lastfm").unwrap().is_none());
    }

    #[test]
    fn the_keyring_service_is_injectable() {
        assert_eq!(
            KeyringCredentialStore::new("oxitide-preview").service,
            "oxitide-preview"
        );
        assert_eq!(
            KeyringCredentialStore::new(crate::identity::KEYRING_SERVICE).service,
            crate::identity::KEYRING_SERVICE
        );
    }
}
