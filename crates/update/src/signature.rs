use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use minisign_verify::{PublicKey, Signature, StreamVerifier};

use crate::UpdateError;

#[derive(Clone, Debug)]
pub(crate) struct ReleaseKey(PublicKey);

impl ReleaseKey {
    pub(crate) fn decode(packager_form: &str) -> Result<Self, UpdateError> {
        let key_text =
            decode_packager_base64(packager_form).ok_or(UpdateError::MalformedPublicKey)?;
        let key = PublicKey::decode(&key_text).map_err(|_| UpdateError::MalformedPublicKey)?;
        Ok(Self(key))
    }
}

#[derive(Clone)]
pub(crate) struct ReleaseSignature(Signature);

impl ReleaseSignature {
    pub(crate) fn decode(packager_form: &str) -> Result<Self, UpdateError> {
        let signature_text =
            decode_packager_base64(packager_form).ok_or(UpdateError::MalformedSignature)?;
        let signature =
            Signature::decode(&signature_text).map_err(|_| UpdateError::MalformedSignature)?;
        Ok(Self(signature))
    }
}

pub(crate) struct SignatureCheck<'a>(StreamVerifier<'a>);

impl<'a> SignatureCheck<'a> {
    pub(crate) fn start(
        key: &'a ReleaseKey,
        signature: &'a ReleaseSignature,
    ) -> Result<Self, UpdateError> {
        let verifier = key
            .0
            .verify_stream(&signature.0)
            .map_err(|_| UpdateError::SignatureMismatch)?;
        Ok(Self(verifier))
    }

    pub(crate) fn add(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub(crate) fn finish(mut self) -> Result<(), UpdateError> {
        self.0
            .finalize()
            .map_err(|_| UpdateError::SignatureMismatch)
    }
}

pub(crate) fn check_signature(
    key: &ReleaseKey,
    signature_file: &[u8],
    signed_bytes: &[u8],
) -> Result<(), UpdateError> {
    let signature = ReleaseSignature::decode(&String::from_utf8_lossy(signature_file))?;
    let mut check = SignatureCheck::start(key, &signature)?;
    check.add(signed_bytes);
    check.finish()
}

fn decode_packager_base64(text: &str) -> Option<String> {
    let bytes = STANDARD.decode(text.trim()).ok()?;
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    struct TestSigner {
        public_key: String,
        secret_key: minisign::SecretKey,
    }

    fn test_signer() -> TestSigner {
        let pair = minisign::KeyPair::generate_unencrypted_keypair().expect("key generation works");
        let public_box = pair.pk.to_box().expect("public key boxes").to_string();
        TestSigner {
            public_key: STANDARD.encode(public_box),
            secret_key: pair.sk,
        }
    }

    fn sign(signer: &TestSigner, bytes: &[u8]) -> String {
        let signature = minisign::sign(None, &signer.secret_key, Cursor::new(bytes), None, None)
            .expect("signing works");
        STANDARD.encode(signature.to_string())
    }

    fn check(key: &str, signature: &str, bytes: &[u8]) -> Result<(), UpdateError> {
        let key = ReleaseKey::decode(key)?;
        let signature = ReleaseSignature::decode(signature)?;
        let mut check = SignatureCheck::start(&key, &signature)?;
        bytes.chunks(3).for_each(|chunk| check.add(chunk));
        check.finish()
    }

    #[test]
    fn the_built_in_release_key_decodes() {
        assert!(ReleaseKey::decode(crate::RELEASE_PUBLIC_KEY).is_ok());
    }

    #[test]
    fn accepts_bytes_signed_by_the_key() {
        let signer = test_signer();
        let signature = sign(&signer, b"photorig package");
        assert!(check(&signer.public_key, &signature, b"photorig package").is_ok());
    }

    #[test]
    fn rejects_bytes_that_were_changed_after_signing() {
        let signer = test_signer();
        let signature = sign(&signer, b"photorig package");
        assert!(matches!(
            check(&signer.public_key, &signature, b"photorig packagE"),
            Err(UpdateError::SignatureMismatch)
        ));
    }

    #[test]
    fn rejects_a_signature_from_another_key() {
        let signer = test_signer();
        let stranger = test_signer();
        let signature = sign(&stranger, b"photorig package");
        assert!(matches!(
            check(&signer.public_key, &signature, b"photorig package"),
            Err(UpdateError::SignatureMismatch)
        ));
    }

    #[test]
    fn a_signature_that_is_not_base64_is_malformed() {
        assert!(matches!(
            ReleaseSignature::decode("not a signature"),
            Err(UpdateError::MalformedSignature)
        ));
    }

    #[test]
    fn a_trailing_newline_in_the_signature_is_ignored() {
        let signer = test_signer();
        let signature = format!("{}\n", sign(&signer, b"bytes"));
        assert!(check(&signer.public_key, &signature, b"bytes").is_ok());
    }
}
