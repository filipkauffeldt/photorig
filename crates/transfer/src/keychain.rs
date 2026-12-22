use std::sync::{Arc, LazyLock};

use keyring_core::{CredentialStore, Entry};

use crate::{Result, Secret, TransferError};

const SERVICE: &str = "photorig";
// A service of its own, so that a destination keeps both secrets under its one account.
const PASSPHRASE_SERVICE: &str = "photorig-passphrase";

static NATIVE_STORE_INSTALLATION: LazyLock<std::result::Result<(), String>> =
    LazyLock::new(install_native_store);

pub fn store_password(account: &str, password: &str) -> Result<()> {
    entry_of(SERVICE, account)?
        .set_password(password)
        .map_err(unavailable)
}

pub fn password(account: &str) -> Result<String> {
    match entry_of(SERVICE, account)?.get_password() {
        Ok(password) => Ok(password),
        Err(keyring_core::Error::NoEntry) => Err(TransferError::KeychainPasswordMissing {
            account: account.into(),
        }),
        Err(failure) => Err(unavailable(failure)),
    }
}

pub fn delete_password(account: &str) -> Result<()> {
    delete_entry(SERVICE, account)
}

/// The passphrase of a destination's key file.
pub fn store_passphrase(account: &str, passphrase: &str) -> Result<()> {
    entry_of(PASSPHRASE_SERVICE, account)?
        .set_password(passphrase)
        .map_err(unavailable)
}

pub fn passphrase(account: &str) -> Result<Option<Secret>> {
    match entry_of(PASSPHRASE_SERVICE, account)?.get_password() {
        Ok(passphrase) => Ok(Some(passphrase.into())),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(failure) => Err(unavailable(failure)),
    }
}

pub fn delete_passphrase(account: &str) -> Result<()> {
    delete_entry(PASSPHRASE_SERVICE, account)
}

pub fn move_password(from_account: &str, to_account: &str) -> Result<()> {
    if from_account == to_account {
        return Ok(());
    }
    match password(from_account) {
        Ok(moved) => {
            store_password(to_account, &moved)?;
            delete_password(from_account)
        }
        Err(TransferError::KeychainPasswordMissing { .. }) => Ok(()),
        Err(failure) => Err(failure),
    }
}

#[cfg(any(test, feature = "in-memory-keychain"))]
pub fn use_in_memory_store() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let store = keyring_core::sample::Store::new().expect("the sample store always starts");
        keyring_core::set_default_store(store);
    });
}

fn delete_entry(service: &str, account: &str) -> Result<()> {
    match entry_of(service, account)?.delete_credential() {
        Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
        Err(failure) => Err(unavailable(failure)),
    }
}

fn entry_of(service: &str, account: &str) -> Result<Entry> {
    ensure_a_default_store()?;
    Entry::new(service, account).map_err(unavailable)
}

fn ensure_a_default_store() -> Result<()> {
    // Only test builds have the in-memory store, and no test may reach the machine's keychain.
    #[cfg(any(test, feature = "in-memory-keychain"))]
    use_in_memory_store();
    if keyring_core::get_default_store().is_some() {
        return Ok(());
    }
    NATIVE_STORE_INSTALLATION
        .clone()
        .map_err(|message| TransferError::KeychainUnavailable { message })
}

fn unavailable(failure: keyring_core::Error) -> TransferError {
    TransferError::KeychainUnavailable {
        message: failure.to_string(),
    }
}

fn install_native_store() -> std::result::Result<(), String> {
    let store = native_store().map_err(|failure| failure.to_string())?;
    keyring_core::set_default_store(store);
    Ok(())
}

#[cfg(windows)]
fn native_store() -> keyring_core::Result<Arc<CredentialStore>> {
    let store: Arc<CredentialStore> = windows_native_keyring_store::Store::new()?;
    Ok(store)
}

#[cfg(target_os = "macos")]
fn native_store() -> keyring_core::Result<Arc<CredentialStore>> {
    let store: Arc<CredentialStore> = apple_native_keyring_store::keychain::Store::new()?;
    Ok(store)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_store() -> keyring_core::Result<Arc<CredentialStore>> {
    let store: Arc<CredentialStore> = zbus_secret_service_keyring_store::Store::new()?;
    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_password_reads_back() {
        use_in_memory_store();

        store_password("preset-a", "hunter2").unwrap();

        assert_eq!(password("preset-a").unwrap(), "hunter2");
    }

    #[test]
    fn a_missing_password_is_reported_as_missing_not_unavailable() {
        use_in_memory_store();

        let failure = password("never-stored").unwrap_err();

        assert!(matches!(
            failure,
            TransferError::KeychainPasswordMissing { .. }
        ));
    }

    #[test]
    fn moving_a_password_leaves_it_only_under_the_new_account() {
        use_in_memory_store();
        store_password("old-name", "secret").unwrap();

        move_password("old-name", "preset-id").unwrap();

        assert_eq!(password("preset-id").unwrap(), "secret");
        assert!(matches!(
            password("old-name"),
            Err(TransferError::KeychainPasswordMissing { .. })
        ));
    }

    #[test]
    fn moving_a_password_that_was_never_stored_is_not_an_error() {
        use_in_memory_store();

        assert!(move_password("nothing-here", "preset-id").is_ok());
    }

    #[test]
    fn a_destination_keeps_a_passphrase_beside_its_password() {
        use_in_memory_store();
        store_password("keyed", "the password").unwrap();
        store_passphrase("keyed", "the passphrase").unwrap();

        delete_password("keyed").unwrap();

        assert_eq!(
            passphrase("keyed").unwrap(),
            Some(Secret::from("the passphrase"))
        );
        delete_passphrase("keyed").unwrap();
        assert_eq!(passphrase("keyed").unwrap(), None);
    }

    #[test]
    fn deleting_a_password_that_is_not_there_is_not_an_error() {
        use_in_memory_store();

        assert!(delete_password("nothing-here").is_ok());
    }
}
