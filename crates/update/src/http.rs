use std::sync::Arc;
use std::time::Duration;

use ureq::tls::{TlsConfig, TlsProvider};

use crate::UpdateError;

const USER_AGENT: &str = "PhotoRig";
const MANIFEST_SIZE_LIMIT: u64 = 1024 * 1024;
const MANIFEST_TIMEOUT: Duration = Duration::from_secs(20);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_STALL_TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) struct OpenDownload {
    pub(crate) total_bytes: Option<u64>,
    pub(crate) body: ureq::BodyReader<'static>,
}

pub(crate) fn fetch_manifest_text(url: &str) -> Result<String, UpdateError> {
    let mut response = manifest_agent().get(url).call().map_err(request_failure)?;
    response
        .body_mut()
        .with_config()
        .limit(MANIFEST_SIZE_LIMIT)
        .read_to_string()
        .map_err(request_failure)
}

pub(crate) fn open_download(url: &str) -> Result<OpenDownload, UpdateError> {
    let response = download_agent().get(url).call().map_err(request_failure)?;
    let total_bytes = response.body().content_length();
    let body = response.into_body().into_reader();
    Ok(OpenDownload { total_bytes, body })
}

pub(crate) fn download_read_failure(error: std::io::Error) -> UpdateError {
    match error.kind() {
        std::io::ErrorKind::TimedOut => UpdateError::TimedOut,
        _ => UpdateError::Unreachable {
            message: error.to_string(),
        },
    }
}

fn manifest_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(rustls_with_ring())
        .user_agent(USER_AGENT)
        .timeout_global(Some(MANIFEST_TIMEOUT))
        .build()
        .new_agent()
}

fn download_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(rustls_with_ring())
        .user_agent(USER_AGENT)
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .timeout_recv_response(Some(DOWNLOAD_STALL_TIMEOUT))
        .timeout_per_read(Some(DOWNLOAD_STALL_TIMEOUT))
        .build()
        .new_agent()
}

// ring keeps aws-lc-sys and its CMake build out; rustls 0.23.48 deprecates it for lacking post-quantum key exchange.
#[allow(deprecated)]
fn rustls_with_ring() -> TlsConfig {
    TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build()
}

fn request_failure(error: ureq::Error) -> UpdateError {
    match error {
        ureq::Error::StatusCode(status) => UpdateError::UnexpectedStatus { status },
        ureq::Error::Timeout(_) => UpdateError::TimedOut,
        ureq::Error::Io(io_error) => download_read_failure(io_error),
        other => UpdateError::Unreachable {
            message: other.to_string(),
        },
    }
}
