use std::fs::File;
use std::time::Duration;

use crate::ftp::FtpTransport;
use crate::known_hosts::TrustedHostKeys;
use crate::server_wait::ServerWait;
use crate::sftp::SftpTransport;
use crate::{Protocol, ResolvedDestination, Result};

pub(crate) trait Transport {
    fn ensure_remote_directory(&mut self, remote_directory: &str) -> Result<()>;
    fn remote_file_size(&mut self, remote_path: &str) -> Result<Option<u64>>;
    fn upload_file(
        &mut self,
        source: &mut File,
        remote_path: &str,
        offset: u64,
        on_chunk: &mut dyn FnMut(u64) -> Result<()>,
    ) -> Result<()>;
    fn remove_file(&mut self, remote_path: &str) -> Result<()>;
    // Fails if already canceled. Otherwise a later cancel leaves a moment to finish what was begun.
    fn defer_cancel(&mut self) -> Result<()>;
    // Fails with `RemoteRenameFailed` only when the server answered with a refusal.
    fn rename_file(&mut self, from: &str, to: &str) -> Result<()>;
    fn rename_over(&mut self, from: &str, to: &str) -> Result<()> {
        self.rename_file(from, to)
    }
    fn verify_data_channel(&mut self, _remote_directory: &str) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn connect_transport(
    destination: &ResolvedDestination,
    server_wait: ServerWait,
    trusted_host_keys: Option<&TrustedHostKeys>,
) -> Result<Box<dyn Transport>> {
    match destination.protocol {
        Protocol::Ftp | Protocol::Ftps => {
            Ok(Box::new(FtpTransport::connect(destination, server_wait)?))
        }
        Protocol::Sftp => Ok(Box::new(SftpTransport::connect(
            destination,
            server_wait,
            trusted_host_keys,
        )?)),
    }
}

pub fn test_connection(destination: &ResolvedDestination, connect_timeout: Duration) -> Result<()> {
    test_connection_with_known_hosts(destination, connect_timeout, None)
}

pub fn test_connection_with_known_hosts(
    destination: &ResolvedDestination,
    connect_timeout: Duration,
    trusted_host_keys: Option<&TrustedHostKeys>,
) -> Result<()> {
    let server_wait = ServerWait::not_cancelable(&destination.host, connect_timeout);
    let mut transport = connect_transport(destination, server_wait, trusted_host_keys)?;
    transport.ensure_remote_directory(&destination.remote_directory)?;
    transport.verify_data_channel(&destination.remote_directory)
}
