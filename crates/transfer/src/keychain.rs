use crate::{Result, TransferError};

const SERVICE: &str = "culling-experiment";

pub fn store_password(account: &str, password: &str) -> Result<()> {
    keyring::Entry::new(SERVICE, account)
        .and_then(|entry| entry.set_password(password))
        .map_err(map_keyring_error)
}

pub fn password(account: &str) -> Result<String> {
    match keyring::Entry::new(SERVICE, account).and_then(|entry| entry.get_password()) {
        Ok(password) => Ok(password),
        Err(keyring::Error::NoEntry) => Err(TransferError::KeychainPasswordMissing {
            account: account.into(),
        }),
        Err(failure) => Err(TransferError::KeychainUnavailable {
            message: failure.to_string(),
        }),
    }
}

pub fn delete_password(account: &str) -> Result<()> {
    match keyring::Entry::new(SERVICE, account).and_then(|entry| entry.delete_credential()) {
        Ok(()) => Ok(()),
        Err(keyring::Error::NoEntry) => Ok(()),
        Err(failure) => Err(TransferError::KeychainUnavailable {
            message: failure.to_string(),
        }),
    }
}

fn map_keyring_error(failure: keyring::Error) -> TransferError {
    TransferError::KeychainUnavailable {
        message: failure.to_string(),
    }
}
