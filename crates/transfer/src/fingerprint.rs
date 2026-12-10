use std::io::Read;

use sha2::{Digest as _, Sha256};

const FINGERPRINT_BYTES: usize = 8;
const READ_CHUNK_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SourceFingerprint(String);

impl SourceFingerprint {
    pub(crate) fn of_content(mut content: impl Read) -> std::io::Result<Self> {
        let mut hasher = Sha256::new();
        let mut chunk = vec![0u8; READ_CHUNK_BYTES];
        loop {
            let read_bytes = content.read(&mut chunk)?;
            if read_bytes == 0 {
                break;
            }
            hasher.update(&chunk[..read_bytes]);
        }
        Ok(Self(hex_prefix_of(&hasher.finalize())))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

fn hex_prefix_of(digest: &[u8]) -> String {
    digest
        .iter()
        .take(FINGERPRINT_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fingerprint_of(content: &[u8]) -> SourceFingerprint {
        SourceFingerprint::of_content(content).unwrap()
    }

    #[test]
    fn the_same_content_has_the_same_fingerprint() {
        assert_eq!(fingerprint_of(b"first card"), fingerprint_of(b"first card"));
    }

    #[test]
    fn different_content_of_the_same_length_has_a_different_fingerprint() {
        assert_ne!(fingerprint_of(b"first card"), fingerprint_of(b"other card"));
    }

    #[test]
    fn a_fingerprint_is_sixteen_lowercase_hex_digits() {
        let fingerprint = fingerprint_of(&vec![7u8; 3 * READ_CHUNK_BYTES + 5]);

        assert_eq!(fingerprint.as_str().len(), 16);
        assert!(
            fingerprint
                .as_str()
                .chars()
                .all(|digit| digit.is_ascii_hexdigit() && !digit.is_ascii_uppercase())
        );
    }
}
