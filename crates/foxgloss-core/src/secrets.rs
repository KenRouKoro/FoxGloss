use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("未找到密钥")]
    NotFound,
    #[error("内存密钥库的锁已损坏")]
    Poisoned,
    #[cfg(windows)]
    #[error("Windows 凭据管理器读写失败 {0}")]
    Keyring(#[source] keyring::Error),
    #[cfg(not(windows))]
    #[error("当前平台不支持 Windows 凭据管理器")]
    UnsupportedPlatform,
}

pub trait SecretStore: Send + Sync {
    fn set(&self, secret_ref: &str, value: &str) -> Result<(), SecretError>;
    fn get(&self, secret_ref: &str) -> Result<String, SecretError>;
    fn delete(&self, secret_ref: &str) -> Result<(), SecretError>;
}

#[derive(Default)]
pub struct KeyringSecretStore;

#[cfg(windows)]
impl From<keyring::Error> for SecretError {
    fn from(error: keyring::Error) -> Self {
        match error {
            keyring::Error::NoEntry => Self::NotFound,
            other => Self::Keyring(other),
        }
    }
}

#[cfg(windows)]
impl KeyringSecretStore {
    fn entry(secret_ref: &str) -> Result<keyring::Entry, SecretError> {
        Ok(keyring::Entry::new("FoxGloss", secret_ref)?)
    }
}

#[cfg(windows)]
impl SecretStore for KeyringSecretStore {
    fn set(&self, secret_ref: &str, value: &str) -> Result<(), SecretError> {
        Ok(Self::entry(secret_ref)?.set_password(value)?)
    }

    fn get(&self, secret_ref: &str) -> Result<String, SecretError> {
        Ok(Self::entry(secret_ref)?.get_password()?)
    }

    fn delete(&self, secret_ref: &str) -> Result<(), SecretError> {
        Ok(Self::entry(secret_ref)?.delete_credential()?)
    }
}

#[cfg(not(windows))]
impl SecretStore for KeyringSecretStore {
    fn set(&self, _: &str, _: &str) -> Result<(), SecretError> {
        Err(SecretError::UnsupportedPlatform)
    }

    fn get(&self, _: &str) -> Result<String, SecretError> {
        Err(SecretError::UnsupportedPlatform)
    }

    fn delete(&self, _: &str) -> Result<(), SecretError> {
        Err(SecretError::UnsupportedPlatform)
    }
}

#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    fn entries(&self) -> Result<MutexGuard<'_, HashMap<String, String>>, SecretError> {
        self.entries.lock().map_err(|_| SecretError::Poisoned)
    }
}

impl SecretStore for MemorySecretStore {
    fn set(&self, secret_ref: &str, value: &str) -> Result<(), SecretError> {
        self.entries()?
            .insert(secret_ref.to_owned(), value.to_owned());
        Ok(())
    }

    fn get(&self, secret_ref: &str) -> Result<String, SecretError> {
        self.entries()?
            .get(secret_ref)
            .cloned()
            .ok_or(SecretError::NotFound)
    }

    fn delete(&self, secret_ref: &str) -> Result<(), SecretError> {
        self.entries()?
            .remove(secret_ref)
            .ok_or(SecretError::NotFound)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_replaces_and_deletes_by_reference() {
        let store: &dyn SecretStore = &MemorySecretStore::default();
        assert!(matches!(store.get("model"), Err(SecretError::NotFound)));
        store.set("model", "first").unwrap();
        store.set("ocr", "second").unwrap();
        store.set("model", "changed").unwrap();
        assert_eq!(store.get("model").unwrap(), "changed");
        store.delete("model").unwrap();
        assert!(matches!(store.get("model"), Err(SecretError::NotFound)));
        assert!(matches!(store.delete("model"), Err(SecretError::NotFound)));
        assert_eq!(store.get("ocr").unwrap(), "second");
    }

    #[cfg(windows)]
    #[test]
    fn keyring_uses_windows_credentials_in_the_foxgloss_namespace() {
        let entry = KeyringSecretStore::entry("demo").unwrap();
        let credential = entry
            .get_credential()
            .downcast_ref::<keyring::windows::WinCredential>()
            .unwrap();
        assert_eq!(credential.target_name, "demo.FoxGloss");
        assert!(matches!(
            SecretError::from(keyring::Error::NoEntry),
            SecretError::NotFound
        ));
    }

    #[cfg(not(windows))]
    #[test]
    fn keyring_reports_unsupported_platform() {
        let store = KeyringSecretStore;
        assert!(matches!(
            store.set("test", "key"),
            Err(SecretError::UnsupportedPlatform)
        ));
        assert!(matches!(
            store.get("test"),
            Err(SecretError::UnsupportedPlatform)
        ));
        assert!(matches!(
            store.delete("test"),
            Err(SecretError::UnsupportedPlatform)
        ));
    }
}
