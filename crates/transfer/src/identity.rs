use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use x509_parser::x509::X509Name;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerIdentity {
    pub fingerprint: String,
    pub subject: Option<String>,
    pub issuer: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrustProblem {
    CertificateNotTrusted,
    CertificateChanged,
    HostKeyNotTrusted,
    HostKeyChanged,
}

pub(crate) fn identity_of_certificate(certificate_der: &[u8]) -> ServerIdentity {
    let (subject, issuer) = match x509_parser::parse_x509_certificate(certificate_der) {
        Ok((_, certificate)) => (
            Some(name_of(certificate.subject())),
            Some(name_of(certificate.issuer())),
        ),
        Err(_) => (None, None),
    };
    ServerIdentity {
        fingerprint: sha256_fingerprint(certificate_der),
        subject,
        issuer,
    }
}

pub(crate) fn sha256_fingerprint(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn name_of(name: &X509Name<'_>) -> String {
    name.iter_common_name()
        .find_map(|common_name| common_name.as_str().ok())
        .map_or_else(|| name.to_string(), str::to_owned)
}

pub fn fingerprint_in_groups(fingerprint: &str, group_length: usize) -> Vec<String> {
    let characters: Vec<char> = fingerprint.chars().collect();
    characters
        .chunks(group_length.max(1))
        .map(|group| group.iter().collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn self_signed_certificate(common_name: &str) -> Vec<u8> {
        let mut parameters = rcgen::CertificateParams::new(vec!["127.0.0.1".to_owned()]).unwrap();
        parameters.distinguished_name = rcgen::DistinguishedName::new();
        parameters
            .distinguished_name
            .push(rcgen::DnType::CommonName, common_name);
        let key = rcgen::KeyPair::generate().unwrap();
        parameters.self_signed(&key).unwrap().der().to_vec()
    }

    #[test]
    fn names_the_subject_and_issuer_of_a_self_signed_certificate_by_common_name() {
        let der = self_signed_certificate("Sportfotografen FTP");

        let identity = identity_of_certificate(&der);

        assert_eq!(identity.subject.as_deref(), Some("Sportfotografen FTP"));
        assert_eq!(identity.issuer.as_deref(), Some("Sportfotografen FTP"));
        assert_eq!(identity.fingerprint, sha256_fingerprint(&der));
        assert_eq!(identity.fingerprint.len(), 64);
    }

    #[test]
    fn bytes_that_are_not_a_certificate_still_have_a_fingerprint() {
        let identity = identity_of_certificate(b"not a certificate");

        assert_eq!(identity.subject, None);
        assert_eq!(identity.issuer, None);
        assert_eq!(identity.fingerprint.len(), 64);
    }

    #[test]
    fn splits_a_fingerprint_into_short_groups() {
        let groups = fingerprint_in_groups("a3f5c9e1b2d4", 4);

        assert_eq!(groups, ["a3f5", "c9e1", "b2d4"]);
    }

    #[test]
    fn the_last_group_may_be_shorter() {
        assert_eq!(fingerprint_in_groups("abcdefg", 3), ["abc", "def", "g"]);
    }
}
