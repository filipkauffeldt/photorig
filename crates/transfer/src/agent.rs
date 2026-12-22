use std::path::{Path, PathBuf};

use russh::keys::PublicKey;
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::{AgentClient, AgentStream};

use crate::server_wait::ServerWait;
use crate::{Result, TransferError};

pub(crate) type Agent = AgentClient<Box<dyn AgentStream + Send + Unpin>>;

#[cfg(windows)]
const OPENSSH_AGENT_PIPE: &str = r"\\.\pipe\openssh-ssh-agent";

enum AgentAddress {
    Socket(PathBuf),
    #[cfg(windows)]
    Pageant,
}

// `socket` stands in for the user's own agent.
pub(crate) fn agent_with_keys(
    socket: Option<&Path>,
    server_wait: &ServerWait,
) -> Result<(Agent, Vec<PublicKey>)> {
    let mut an_agent_answered = false;
    for address in agent_addresses(socket) {
        let Ok(mut agent) = reply_from_agent(server_wait, connect(address))? else {
            continue;
        };
        let Ok(identities) = reply_from_agent(server_wait, agent.request_identities())? else {
            continue;
        };
        an_agent_answered = true;
        let keys = plain_keys(identities);
        if !keys.is_empty() {
            return Ok((agent, keys));
        }
    }
    Err(match an_agent_answered {
        true => TransferError::AgentHasNoKeys,
        false => TransferError::AgentNotRunning,
    })
}

fn reply_from_agent<T>(server_wait: &ServerWait, exchange: impl Future<Output = T>) -> Result<T> {
    server_wait
        .reply("the SSH agent", exchange)
        .map_err(|failure| match failure {
            TransferError::ServerSilent { .. } => TransferError::AgentSilent,
            other => other,
        })
}

#[cfg(unix)]
fn agent_addresses(socket: Option<&Path>) -> Vec<AgentAddress> {
    let named_by_the_environment = || std::env::var_os("SSH_AUTH_SOCK").map(PathBuf::from);
    (socket.map(Path::to_owned))
        .or_else(named_by_the_environment)
        .map(AgentAddress::Socket)
        .into_iter()
        .collect()
}

#[cfg(windows)]
fn agent_addresses(socket: Option<&Path>) -> Vec<AgentAddress> {
    match socket {
        Some(pipe) => vec![AgentAddress::Socket(pipe.to_owned())],
        None => vec![
            AgentAddress::Socket(OPENSSH_AGENT_PIPE.into()),
            AgentAddress::Pageant,
        ],
    }
}

async fn connect(address: AgentAddress) -> std::result::Result<Agent, russh::keys::Error> {
    match address {
        #[cfg(unix)]
        AgentAddress::Socket(path) => AgentClient::connect_uds(path)
            .await
            .map(AgentClient::dynamic),
        #[cfg(windows)]
        AgentAddress::Socket(pipe) => AgentClient::connect_named_pipe(pipe)
            .await
            .map(AgentClient::dynamic),
        #[cfg(windows)]
        AgentAddress::Pageant => AgentClient::connect_pageant()
            .await
            .map(AgentClient::dynamic),
    }
}

// Certificates are not offered.
fn plain_keys(identities: Vec<AgentIdentity>) -> Vec<PublicKey> {
    identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        })
        .collect()
}
