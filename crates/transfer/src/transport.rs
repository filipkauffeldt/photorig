use std::fs::File;
use std::path::Path;
use std::time::Duration;

use crate::ftp::FtpTransport;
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
    fn rename_file(&mut self, from: &str, to: &str) -> Result<()>;
    fn verify_data_channel(&mut self, _remote_directory: &str) -> Result<()> {
        Ok(())
    }
}

pub(crate) fn connect_transport(
    destination: &ResolvedDestination,
    connect_timeout: Duration,
    known_hosts_store: Option<&Path>,
) -> Result<Box<dyn Transport>> {
    match destination.protocol {
        Protocol::Ftp | Protocol::Ftps => Ok(Box::new(FtpTransport::connect(
            destination,
            connect_timeout,
        )?)),
        Protocol::Sftp => Ok(Box::new(SftpTransport::connect(
            destination,
            connect_timeout,
            known_hosts_store,
        )?)),
    }
}

pub fn test_connection(destination: &ResolvedDestination, connect_timeout: Duration) -> Result<()> {
    test_connection_with_known_hosts(destination, connect_timeout, None)
}

pub fn test_connection_with_known_hosts(
    destination: &ResolvedDestination,
    connect_timeout: Duration,
    known_hosts_store: Option<&Path>,
) -> Result<()> {
    let mut transport = connect_transport(destination, connect_timeout, known_hosts_store)?;
    transport.ensure_remote_directory(&destination.remote_directory)?;
    transport.verify_data_channel(&destination.remote_directory)
}
