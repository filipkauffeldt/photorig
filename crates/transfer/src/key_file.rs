use std::path::Path;

use russh::keys::{PrivateKey, decode_secret_key};
use zeroize::Zeroizing;

use crate::{KeyPassphrase, Result, Secret, TransferError, keychain};

const OLD_PEM_ENCRYPTION: &str = "Proc-Type: 4,ENCRYPTED";
const PKCS8_ENCRYPTION: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----";
// russh deciphers the old PEM format only for an RSA key under this cipher.
const OLD_PEM_RSA_HEADER: &str = "-----BEGIN RSA PRIVATE KEY-----";
const OLD_PEM_READABLE_CIPHER: &str = "DEK-Info: AES-128-CBC,";
// PuTTY's own format names its cipher in a header of this name.
const PUTTY_CIPHER_HEADER: &str = "Encryption: ";
const PUTTY_NOT_ENCRYPTED: &str = "Encryption: none";
const UNSUPPORTED_ENCRYPTION: &str =
    "this encryption is not supported; rewrite the key with ssh-keygen -p";

// The passphrase is looked up only for an encrypted key, so that other keys need no keychain.
pub(crate) fn load_private_key(path: &Path, passphrase: &KeyPassphrase) -> Result<PrivateKey> {
    let text = std::fs::read_to_string(path)
        .map(Zeroizing::new)
        .map_err(|failure| unreadable(path, failure.to_string()))?;
    decode_private_key(&text, path, || saved_or_typed(passphrase))
}

fn decode_private_key(
    text: &str,
    path: &Path,
    passphrase: impl FnOnce() -> Result<Option<Secret>>,
) -> Result<PrivateKey> {
    if is_old_pem_that_cannot_be_deciphered(text) {
        return Err(unreadable(path, UNSUPPORTED_ENCRYPTION.into()));
    }
    match decode_secret_key(text, None) {
        Ok(key) => Ok(key),
        Err(failure) if is_encrypted(text, &failure) => {
            open_encrypted_key(text, path, passphrase()?)
        }
        Err(failure) => Err(unreadable(path, failure.to_string())),
    }
}

fn open_encrypted_key(text: &str, path: &Path, passphrase: Option<Secret>) -> Result<PrivateKey> {
    let Some(passphrase) = passphrase else {
        return Err(TransferError::KeyPassphraseMissing {
            path: path.display().to_string(),
        });
    };
    decode_secret_key(text, Some(passphrase.expose())).map_err(|failure| {
        match names_an_unknown_algorithm(&failure) {
            true => unreadable(path, UNSUPPORTED_ENCRYPTION.into()),
            false => TransferError::KeyPassphraseWrong {
                path: path.display().to_string(),
            },
        }
    })
}

// A PKCS#8 key encrypted with Triple DES fails like this whatever the passphrase.
fn names_an_unknown_algorithm(failure: &russh::keys::Error) -> bool {
    matches!(failure, russh::keys::Error::Der(failure)
        if matches!(failure.kind(), der::ErrorKind::OidUnknown { .. }))
}

fn saved_or_typed(passphrase: &KeyPassphrase) -> Result<Option<Secret>> {
    match passphrase {
        KeyPassphrase::NotGiven => Ok(None),
        KeyPassphrase::Typed(typed) => Ok(Some(typed.clone())),
        KeyPassphrase::Keychain { account } => keychain::passphrase(account),
    }
}

fn is_encrypted(text: &str, failure: &russh::keys::Error) -> bool {
    matches!(failure, russh::keys::Error::KeyIsEncrypted)
        || text.contains(PKCS8_ENCRYPTION)
        || text.contains(OLD_PEM_ENCRYPTION)
        || is_encrypted_putty_key(text)
}

fn is_encrypted_putty_key(text: &str) -> bool {
    (text.lines()).any(|line| line.starts_with(PUTTY_CIPHER_HEADER) && line != PUTTY_NOT_ENCRYPTED)
}

fn is_old_pem_that_cannot_be_deciphered(text: &str) -> bool {
    text.contains(OLD_PEM_ENCRYPTION)
        && !(text.contains(OLD_PEM_RSA_HEADER) && text.contains(OLD_PEM_READABLE_CIPHER))
}

fn unreadable(path: &Path, message: String) -> TransferError {
    TransferError::KeyFileUnreadable {
        path: path.display().to_string(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use russh::keys::ssh_key::LineEnding;
    use russh::keys::{Algorithm, encode_pkcs8_pem_encrypted};

    use super::*;

    const PASSPHRASE: &str = "three wrong turns";
    // Triple DES parameters around a ciphertext of zeros, so no key is in here.
    const TRIPLE_DES_KEY: &str = "\
        -----BEGIN ENCRYPTED PRIVATE KEY-----\n\
        MIGKME4GCSqGSIb3DQEFDTBBMCkGCSqGSIb3DQEFDDAcBAjzIC+xJ4O5IwICCAAw\n\
        DAYIKoZIhvcNAgkFADAUBggqhkiG9w0DBwQITBA6xZUK3wkEOAAAAAAAAAAAAAAA\n\
        AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA\n\
        -----END ENCRYPTED PRIVATE KEY-----\n\
    ";

    fn a_new_key() -> PrivateKey {
        PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("generating a key")
    }

    fn openssh_encrypted(key: &PrivateKey) -> String {
        let encrypted = key.encrypt(&mut rand::rng(), PASSPHRASE).unwrap();
        encrypted.to_openssh(LineEnding::LF).unwrap().to_string()
    }

    fn pkcs8_encrypted(key: &PrivateKey) -> String {
        let mut text = Vec::new();
        encode_pkcs8_pem_encrypted(key, PASSPHRASE.as_bytes(), 16, &mut text).unwrap();
        String::from_utf8(text).unwrap()
    }

    fn key_file_holding(folder: &tempfile::TempDir, text: &str) -> std::path::PathBuf {
        let path = folder.path().join("id_key");
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn opens_an_encrypted_key_with_the_passphrase_kept_in_the_keychain() {
        keychain::use_in_memory_store();
        keychain::store_passphrase("newsroom-key", PASSPHRASE).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let key = a_new_key();
        let kept = KeyPassphrase::Keychain {
            account: "newsroom-key".into(),
        };

        for text in [openssh_encrypted(&key), pkcs8_encrypted(&key)] {
            let path = key_file_holding(&folder, &text);

            let opened = load_private_key(&path, &kept).unwrap();

            assert_eq!(opened.public_key().key_data(), key.public_key().key_data());
        }
    }

    #[test]
    fn a_missing_passphrase_and_a_wrong_one_are_told_apart() {
        keychain::use_in_memory_store();
        let folder = tempfile::tempdir().unwrap();
        let key = a_new_key();
        let nothing_kept = KeyPassphrase::Keychain {
            account: "never-given-a-passphrase".into(),
        };
        let wrong = KeyPassphrase::Typed("one wrong turn".into());

        for text in [openssh_encrypted(&key), pkcs8_encrypted(&key)] {
            let path = key_file_holding(&folder, &text);

            for absent in [&nothing_kept, &KeyPassphrase::NotGiven] {
                assert!(matches!(
                    load_private_key(&path, absent),
                    Err(TransferError::KeyPassphraseMissing { .. })
                ));
            }
            let failure = load_private_key(&path, &wrong).unwrap_err();
            assert!(matches!(failure, TransferError::KeyPassphraseWrong { .. }));
            assert!(!failure.to_string().contains("one wrong turn"));
        }
    }

    #[test]
    fn a_key_without_a_passphrase_opens_whatever_passphrase_is_given() {
        let folder = tempfile::tempdir().unwrap();
        let key = a_new_key();
        let text = key.to_openssh(LineEnding::LF).unwrap();
        let path = key_file_holding(&folder, &text);

        for passphrase in [
            KeyPassphrase::NotGiven,
            KeyPassphrase::Typed(PASSPHRASE.into()),
        ] {
            assert!(load_private_key(&path, &passphrase).is_ok());
        }
    }

    #[test]
    fn a_pkcs8_cipher_that_cannot_be_read_is_not_reported_as_a_wrong_passphrase() {
        let folder = tempfile::tempdir().unwrap();
        let path = key_file_holding(&folder, TRIPLE_DES_KEY);

        let failure = load_private_key(&path, &KeyPassphrase::Typed(PASSPHRASE.into()));

        assert!(
            matches!(failure, Err(TransferError::KeyFileUnreadable { .. })),
            "{failure:?}"
        );
    }

    #[test]
    fn an_old_pem_cipher_that_cannot_be_read_is_not_reported_as_a_wrong_passphrase() {
        let folder = tempfile::tempdir().unwrap();
        let text = "-----BEGIN RSA PRIVATE KEY-----\n\
                    Proc-Type: 4,ENCRYPTED\n\
                    DEK-Info: DES-EDE3-CBC,0011223344556677\n\n\
                    AAAA\n\
                    -----END RSA PRIVATE KEY-----\n";
        let path = key_file_holding(&folder, text);

        let failure = load_private_key(&path, &KeyPassphrase::Typed(PASSPHRASE.into()));

        assert!(matches!(
            failure,
            Err(TransferError::KeyFileUnreadable { .. })
        ));
    }
}
