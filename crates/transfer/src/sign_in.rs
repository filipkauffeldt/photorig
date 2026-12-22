use std::path::Path;
use std::sync::Arc;

use russh::client::{AuthResult, Handle, Handler};
use russh::keys::agent::AgentIdentity;
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey};
use russh::{AgentAuthError, Signer};

use crate::agent::{Agent, agent_with_keys};
use crate::key_file::load_private_key;
use crate::server_wait::ServerWait;
use crate::{Credential, ResolvedDestination, Result, Secret, TransferError, keychain};

const AWAITED: &str = "the authentication";

pub(crate) fn sign_in<H: Handler>(
    session: &mut Handle<H>,
    destination: &ResolvedDestination,
    server_wait: &ServerWait,
) -> Result<()> {
    match &destination.credential {
        Credential::Password(password) => {
            sign_in_with_password(session, destination, password, server_wait)
        }
        Credential::Keychain { account } => {
            let password = Secret::from(keychain::password_for_host(account, &destination.host)?);
            sign_in_with_password(session, destination, &password, server_wait)
        }
        Credential::KeyFile { path, passphrase } => {
            let private_key = load_private_key(path, passphrase)?;
            let rsa_hash = match private_key.algorithm().is_rsa() {
                true => best_rsa_hash(session, destination, server_wait)?,
                false => None,
            };
            let key = PrivateKeyWithHashAlg::new(Arc::new(private_key), rsa_hash);
            let username = destination.username.clone();
            let authentication =
                server_wait.reply(AWAITED, session.authenticate_publickey(username, key))?;
            require_success(authentication, destination)
        }
        Credential::Agent { socket } => {
            sign_in_with_agent(session, destination, socket.as_deref(), server_wait)
        }
    }
}

fn sign_in_with_password<H: Handler>(
    session: &mut Handle<H>,
    destination: &ResolvedDestination,
    password: &Secret,
    server_wait: &ServerWait,
) -> Result<()> {
    let authentication = server_wait.reply(
        AWAITED,
        session.authenticate_password(destination.username.clone(), password.expose()),
    )?;
    require_success(authentication, destination)
}

fn require_success(
    authentication: std::result::Result<AuthResult, russh::Error>,
    destination: &ResolvedDestination,
) -> Result<()> {
    match authentication {
        Ok(authenticated) if authenticated.success() => Ok(()),
        Ok(_) => Err(login_refused(destination)),
        Err(_) => Err(connection_dropped(destination)),
    }
}

// Without one russh signs with an RSA key using SHA-1, which OpenSSH refuses since 8.8.
fn best_rsa_hash<H: Handler>(
    session: &Handle<H>,
    destination: &ResolvedDestination,
    server_wait: &ServerWait,
) -> Result<Option<HashAlg>> {
    server_wait
        .reply(AWAITED, session.best_supported_rsa_hash())?
        .map(Option::flatten)
        .map_err(|_| connection_dropped(destination))
}

fn sign_in_with_agent<H: Handler>(
    session: &mut Handle<H>,
    destination: &ResolvedDestination,
    socket: Option<&Path>,
    server_wait: &ServerWait,
) -> Result<()> {
    let (mut agent, keys) = agent_with_keys(socket, server_wait)?;
    let rsa_hash = match keys.iter().any(|key| key.algorithm().is_rsa()) {
        true => best_rsa_hash(session, destination, server_wait)?,
        false => None,
    };
    let mut did_not_sign = false;
    for (refused_before, key) in keys.into_iter().enumerate() {
        match offer_agent_key(session, destination, &mut agent, key, rsa_hash, server_wait)? {
            Offer::Accepted => return Ok(()),
            Offer::Refused => {}
            Offer::NotSigned => did_not_sign = true,
            Offer::CutOff => return Err(cut_off(destination, refused_before)),
        }
    }
    Err(match did_not_sign {
        true => TransferError::AgentDidNotSign,
        false => TransferError::AgentKeysRefused {
            username: destination.username.clone(),
            host: destination.host.clone(),
        },
    })
}

enum Offer {
    Accepted,
    Refused,
    NotSigned,
    CutOff,
}

fn offer_agent_key<H: Handler>(
    session: &mut Handle<H>,
    destination: &ResolvedDestination,
    agent: &mut Agent,
    key: PublicKey,
    rsa_hash: Option<HashAlg>,
    server_wait: &ServerWait,
) -> Result<Offer> {
    let mut signer = WatchedAgent {
        agent,
        is_signing: false,
    };
    let username = destination.username.clone();
    let authentication = server_wait
        .reply(
            AWAITED,
            session.authenticate_publickey_with(username, key, rsa_hash, &mut signer),
        )
        .map_err(|failure| match failure {
            TransferError::ServerSilent { .. } if signer.is_signing => TransferError::AgentSilent,
            other => other,
        })?;
    match authentication {
        Ok(AuthResult::Success) => Ok(Offer::Accepted),
        Ok(AuthResult::Failure {
            partial_success: true,
            ..
        }) => Err(login_refused(destination)),
        // russh reports a connection that ended as a refusal that leaves no method.
        Ok(AuthResult::Failure {
            remaining_methods, ..
        }) if remaining_methods.is_empty() => Ok(Offer::CutOff),
        Ok(AuthResult::Failure { .. }) => Ok(Offer::Refused),
        Err(AgentAuthError::Send(_)) => Ok(Offer::CutOff),
        Err(AgentAuthError::Key(_)) => Ok(Offer::NotSigned),
    }
}

// Servers end a sign-in after a few refused keys. Waiting for them to come back would only offer
// the same keys again.
fn cut_off(destination: &ResolvedDestination, refused_before: usize) -> TransferError {
    match refused_before {
        0 => connection_dropped(destination),
        _ => TransferError::AgentKeysCutOff {
            host: destination.host.clone(),
            tried: refused_before + 1,
        },
    }
}

// Notes whether a time limit ran out on the agent or on the server.
struct WatchedAgent<'a> {
    agent: &'a mut Agent,
    is_signing: bool,
}

impl Signer for WatchedAgent<'_> {
    type Error = AgentAuthError;

    async fn auth_sign(
        &mut self,
        key: &AgentIdentity,
        hash_alg: Option<HashAlg>,
        to_sign: Vec<u8>,
    ) -> std::result::Result<Vec<u8>, AgentAuthError> {
        self.is_signing = true;
        let signed = self.agent.auth_sign(key, hash_alg, to_sign).await;
        self.is_signing = false;
        signed
    }
}

fn login_refused(destination: &ResolvedDestination) -> TransferError {
    TransferError::LoginRefused {
        username: destination.username.clone(),
        host: destination.host.clone(),
    }
}

fn connection_dropped(destination: &ResolvedDestination) -> TransferError {
    TransferError::ConnectionDropped {
        host: destination.host.clone(),
    }
}
