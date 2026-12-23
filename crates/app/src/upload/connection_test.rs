use std::time::Duration;

use photorig_transfer::{
    Protocol, ResolvedDestination, ServerIdentity, TransferError, TrustProblem, TrustedHostKeys,
    test_connection_with_known_hosts,
};

use crate::problem::Problem;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TrustAction {
    PinCertificate,
    RememberHostKey {
        host: String,
        port: u16,
        key: String,
    },
    ReplaceHostKey {
        host: String,
        port: u16,
        key: String,
        replaced_fingerprint: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrustPrompt {
    pub(crate) problem: TrustProblem,
    pub(crate) identity: ServerIdentity,
    pub(crate) action: TrustAction,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TestOutcome {
    Connected { host_key: Option<ServerIdentity> },
    Untrusted(TrustPrompt),
    Failed(Problem),
}

pub(crate) fn run_connection_test(
    destination: &ResolvedDestination,
    timeout: Duration,
    trusted_host_keys: Option<&TrustedHostKeys>,
) -> TestOutcome {
    match test_connection_with_known_hosts(destination, timeout, trusted_host_keys) {
        Ok(()) => TestOutcome::Connected {
            host_key: trusted_host_key_of(destination, trusted_host_keys),
        },
        Err(error) => outcome_of_failure(&error, destination, || {
            let unpinned = ResolvedDestination {
                pinned_certificate: None,
                ..destination.clone()
            };
            photorig_transfer::ftps_server_identity(&unpinned, timeout)
        }),
    }
}

pub(crate) fn outcome_of_failure(
    error: &TransferError,
    destination: &ResolvedDestination,
    fetch_certificate: impl FnOnce() -> photorig_transfer::Result<ServerIdentity>,
) -> TestOutcome {
    eprintln!("connection test: {error}");
    let Some(problem) = error.trust_problem() else {
        return TestOutcome::Failed(failure_problem(error));
    };
    match error {
        TransferError::HostKeyNotTrusted {
            presented_fingerprint,
            presented_key,
            ..
        } => TestOutcome::Untrusted(host_key_prompt(
            problem,
            presented_fingerprint,
            TrustAction::RememberHostKey {
                host: destination.host.clone(),
                port: destination.port,
                key: presented_key.clone(),
            },
        )),
        TransferError::HostKeyChanged {
            remembered_fingerprint,
            presented_fingerprint,
            presented_key,
            ..
        } => TestOutcome::Untrusted(host_key_prompt(
            problem,
            presented_fingerprint,
            TrustAction::ReplaceHostKey {
                host: destination.host.clone(),
                port: destination.port,
                key: presented_key.clone(),
                replaced_fingerprint: remembered_fingerprint.clone(),
            },
        )),
        _ => match fetch_certificate() {
            Ok(identity) => TestOutcome::Untrusted(TrustPrompt {
                problem,
                identity,
                action: TrustAction::PinCertificate,
            }),
            Err(fetch_failure) => TestOutcome::Failed(failure_problem(&fetch_failure)),
        },
    }
}

fn host_key_prompt(
    problem: TrustProblem,
    presented_fingerprint: &str,
    action: TrustAction,
) -> TrustPrompt {
    TrustPrompt {
        problem,
        identity: ServerIdentity {
            fingerprint: presented_fingerprint.to_owned(),
            subject: None,
            issuer: None,
        },
        action,
    }
}

pub(crate) fn failure_problem(error: &TransferError) -> Problem {
    Problem::new(failure_summary(error), error.to_string())
}

fn failure_summary(error: &TransferError) -> &'static str {
    match error {
        TransferError::KeychainPasswordMissing { .. } => "Password not saved",
        TransferError::KeychainUnavailable { .. } => "Keychain unavailable",
        TransferError::CertificateNotTrusted { .. } => "Certificate not trusted",
        TransferError::PinnedCertificateMismatch { .. } => "Certificate changed",
        TransferError::HostKeyNotTrusted { .. } => "Host key not trusted",
        TransferError::HostKeyChanged { .. } => "Host key changed",
        TransferError::LoginRefused { .. } => "Login refused",
        TransferError::KeyFileUnreadable { .. } => "Key file unreadable",
        TransferError::KeyPassphraseMissing { .. } => "Passphrase needed",
        TransferError::KeyPassphraseWrong { .. } => "Wrong passphrase",
        TransferError::AgentNotRunning => "No SSH agent",
        TransferError::AgentHasNoKeys => "No keys in SSH agent",
        TransferError::AgentSilent => "SSH agent not answering",
        TransferError::AgentDidNotSign => "SSH agent did not sign",
        TransferError::AgentKeysRefused { .. } | TransferError::AgentKeysCutOff { .. } => {
            "No key accepted"
        }
        TransferError::HostUnreachable { .. } => "Host unreachable",
        _ => "Connection failed",
    }
}

fn trusted_host_key_of(
    destination: &ResolvedDestination,
    trusted_host_keys: Option<&TrustedHostKeys>,
) -> Option<ServerIdentity> {
    if destination.protocol != Protocol::Sftp {
        return None;
    }
    let fingerprint = trusted_host_keys?
        .fingerprint_for(&destination.host, destination.port)
        .ok()??;
    Some(ServerIdentity {
        fingerprint,
        subject: None,
        issuer: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use photorig_transfer::Credential;

    fn destination() -> ResolvedDestination {
        ResolvedDestination {
            protocol: Protocol::Ftps,
            host: "ftp.example".into(),
            port: 21,
            username: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            credential: Credential::Password("x".into()),
            pinned_certificate: None,
        }
    }

    fn shown_certificate() -> ServerIdentity {
        ServerIdentity {
            fingerprint: "ab".repeat(32),
            subject: Some("ftp.example".into()),
            issuer: Some("ftp.example".into()),
        }
    }

    #[test]
    fn an_untrusted_certificate_offers_to_pin_the_one_the_server_showed() {
        let error = TransferError::CertificateNotTrusted {
            host: "ftp.example".into(),
        };

        let outcome = outcome_of_failure(&error, &destination(), || Ok(shown_certificate()));

        assert_eq!(
            outcome,
            TestOutcome::Untrusted(TrustPrompt {
                problem: TrustProblem::CertificateNotTrusted,
                identity: shown_certificate(),
                action: TrustAction::PinCertificate,
            })
        );
    }

    #[test]
    fn a_certificate_that_changed_after_pinning_offers_the_same_trust_flow() {
        let error = TransferError::PinnedCertificateMismatch {
            host: "ftp.example".into(),
            expected_fingerprint: "cd".repeat(32),
        };

        let outcome = outcome_of_failure(&error, &destination(), || Ok(shown_certificate()));

        let TestOutcome::Untrusted(prompt) = outcome else {
            panic!("expected a trust prompt, got {outcome:?}");
        };
        assert_eq!(prompt.problem, TrustProblem::CertificateChanged);
        assert_eq!(prompt.action, TrustAction::PinCertificate);
    }

    #[test]
    fn an_unknown_host_key_offers_to_remember_the_one_the_server_presented() {
        let error = TransferError::HostKeyNotTrusted {
            host: "sftp.example".into(),
            presented_fingerprint: "SHA256:new".into(),
            presented_key: "ssh-ed25519 AAAA".into(),
        };
        let sftp = ResolvedDestination {
            protocol: Protocol::Sftp,
            host: "sftp.example".into(),
            port: 2222,
            ..destination()
        };

        let outcome = outcome_of_failure(&error, &sftp, || unreachable!("no certificate for SFTP"));

        let TestOutcome::Untrusted(prompt) = outcome else {
            panic!("expected a trust prompt, got {outcome:?}");
        };
        assert_eq!(prompt.problem, TrustProblem::HostKeyNotTrusted);
        assert_eq!(prompt.identity.fingerprint, "SHA256:new");
        assert_eq!(
            prompt.action,
            TrustAction::RememberHostKey {
                host: "sftp.example".into(),
                port: 2222,
                key: "ssh-ed25519 AAAA".into(),
            }
        );
    }

    #[test]
    fn a_changed_host_key_offers_to_replace_the_remembered_one() {
        let error = TransferError::HostKeyChanged {
            host: "sftp.example".into(),
            remembered_fingerprint: "SHA256:old".into(),
            presented_fingerprint: "SHA256:new".into(),
            presented_key: "ssh-ed25519 AAAA".into(),
        };
        let sftp = ResolvedDestination {
            protocol: Protocol::Sftp,
            host: "sftp.example".into(),
            port: 22,
            ..destination()
        };

        let outcome = outcome_of_failure(&error, &sftp, || unreachable!("no certificate for SFTP"));

        let TestOutcome::Untrusted(prompt) = outcome else {
            panic!("expected a trust prompt, got {outcome:?}");
        };
        assert_eq!(prompt.identity.fingerprint, "SHA256:new");
        assert_eq!(
            prompt.action,
            TrustAction::ReplaceHostKey {
                host: "sftp.example".into(),
                port: 22,
                key: "ssh-ed25519 AAAA".into(),
                replaced_fingerprint: "SHA256:old".into(),
            }
        );
    }

    #[test]
    fn other_failures_read_short_and_keep_the_whole_error() {
        let error = TransferError::KeychainPasswordMissing {
            account: "preset-id".into(),
        };

        let outcome = outcome_of_failure(&error, &destination(), || unreachable!());

        assert_eq!(
            outcome,
            TestOutcome::Failed(Problem::new("Password not saved", error.to_string()))
        );
    }

    #[test]
    fn a_server_that_cannot_show_its_certificate_is_a_plain_failure() {
        let error = TransferError::CertificateNotTrusted {
            host: "ftp.example".into(),
        };

        let outcome = outcome_of_failure(&error, &destination(), || {
            Err(TransferError::HostUnreachable {
                host: "ftp.example".into(),
            })
        });

        assert_eq!(
            outcome,
            TestOutcome::Failed(Problem::new(
                "Host unreachable",
                "host unreachable: ftp.example"
            ))
        );
    }
}
