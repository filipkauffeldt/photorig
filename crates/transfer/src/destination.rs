use std::path::PathBuf;

use crate::{Protocol, Result, Secret, TransferError};

#[derive(Debug, Clone, PartialEq)]
pub enum Credential {
    Keychain {
        account: String,
    },
    Password(Secret),
    KeyFile {
        path: PathBuf,
        passphrase: KeyPassphrase,
    },
    /// The SSH agent. `socket` names another agent than the user's own.
    Agent {
        socket: Option<PathBuf>,
    },
}

/// Where the passphrase of an encrypted key file comes from.
#[derive(Debug, Clone, PartialEq)]
pub enum KeyPassphrase {
    NotGiven,
    Keychain { account: String },
    Typed(Secret),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedDestination {
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub remote_directory: String,
    pub passive_mode: bool,
    pub credential: Credential,
    pub pinned_certificate: Option<String>,
}

impl ResolvedDestination {
    pub fn from_url(
        text: &str,
        credential_without_password: impl FnOnce() -> Result<Credential>,
    ) -> Result<Self> {
        let parsed = ParsedUrl::parse(text)?;
        let credential = match parsed.password {
            Some(password) => Credential::Password(password.into()),
            None => credential_without_password()?,
        };
        Ok(Self {
            protocol: parsed.protocol,
            host: parsed.host,
            port: parsed.port,
            username: parsed.username,
            remote_directory: parsed.remote_directory,
            passive_mode: true,
            credential,
            pinned_certificate: None,
        })
    }

    pub(crate) fn connection_key(&self) -> String {
        format!(
            "{:?}-{}:{}-{}",
            self.protocol, self.host, self.port, self.username
        )
    }
}

struct ParsedUrl {
    protocol: Protocol,
    host: String,
    port: u16,
    username: String,
    password: Option<String>,
    remote_directory: String,
}

impl ParsedUrl {
    fn parse(text: &str) -> Result<Self> {
        let invalid = |message: String| TransferError::InvalidDestinationUrl {
            url: text.into(),
            message,
        };
        let (scheme, rest) = text
            .split_once("://")
            .ok_or_else(|| invalid("expected ftp://, ftps:// or sftp://".into()))?;
        let protocol = Protocol::from_scheme(scheme)
            .ok_or_else(|| invalid(format!("unknown protocol {scheme:?}")))?;
        let (authority, path) = match rest.split_once('/') {
            Some((authority, path)) => (authority, format!("/{path}")),
            None => (rest, String::new()),
        };
        let (user_info, host_port) = match authority.rsplit_once('@') {
            Some((user_info, host_port)) => (user_info, host_port),
            None => {
                return Err(invalid(
                    "the URL needs a user, as in sftp://user@host/path".into(),
                ));
            }
        };
        if host_port.contains('[') {
            return Err(invalid("IPv6 addresses are not supported yet".into()));
        }
        let (host, port) = match split_host_and_port(host_port) {
            (host, Some(port)) => {
                let port = port
                    .parse::<u16>()
                    .map_err(|_| invalid(format!("invalid port {port:?}")))?;
                (host.into(), port)
            }
            (host, None) => (host.into(), protocol.default_port()),
        };
        let (username, password) = match user_info.split_once(':') {
            Some((username, password)) => (username.into(), Some(password.into())),
            None => (user_info.into(), None),
        };
        Ok(Self {
            protocol,
            host,
            port,
            username,
            password,
            remote_directory: path,
        })
    }
}

pub(crate) fn split_host_and_port(host_port: &str) -> (&str, Option<&str>) {
    if let Some(bracketed) = host_port.strip_prefix('[') {
        return match bracketed.split_once(']') {
            Some((host, after_host)) => (host, after_host.strip_prefix(':')),
            None => (bracketed, None),
        };
    }
    match host_port.split_once(':') {
        Some((host, port)) if !port.contains(':') => (host, Some(port)),
        _ => (host_port, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unparsed_credential() -> Result<Credential> {
        Ok(Credential::Password("prompted".into()))
    }

    #[test]
    fn parses_user_host_and_default_port() {
        let destination =
            ResolvedDestination::from_url("ftp://photographer@ftp.example", unparsed_credential)
                .unwrap();
        assert_eq!(destination.host, "ftp.example");
        assert_eq!(destination.port, 21);
        assert_eq!(destination.username, "photographer");
        assert_eq!(
            destination.credential,
            Credential::Password("prompted".into())
        );
        assert_eq!(destination.remote_directory, "");
    }

    #[test]
    fn parses_password_userinfo_and_remote_directory() {
        let destination = ResolvedDestination::from_url(
            "sftp://user:secret@host.example:2222/incoming/2026",
            unparsed_credential,
        )
        .unwrap();
        assert_eq!(destination.protocol, Protocol::Sftp);
        assert_eq!(destination.port, 2222);
        assert_eq!(
            destination.credential,
            Credential::Password("secret".into())
        );
        assert_eq!(destination.remote_directory, "/incoming/2026");
    }

    #[test]
    fn a_password_is_not_printed_with_the_destination() {
        let destination =
            ResolvedDestination::from_url("sftp://user:hunter2@host.example", unparsed_credential)
                .unwrap();

        assert!(!format!("{destination:?}").contains("hunter2"));
    }

    #[test]
    fn rejects_a_url_without_a_user() {
        let failure =
            ResolvedDestination::from_url("ftp://host.example", unparsed_credential).unwrap_err();
        assert!(failure.to_string().contains("needs a user"));
    }

    #[test]
    fn rejects_an_unknown_protocol() {
        let failure =
            ResolvedDestination::from_url("scp://user@host", unparsed_credential).unwrap_err();
        assert!(failure.to_string().contains("unknown protocol"));
    }

    #[test]
    fn rejects_a_bad_port() {
        let failure = ResolvedDestination::from_url("ftp://user@host:letters", unparsed_credential)
            .unwrap_err();
        assert!(failure.to_string().contains("invalid port"));
    }
}
