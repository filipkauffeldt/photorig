use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::{JobId, Result, TransferError};

pub(crate) const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(100);
// Long enough for a healthy server to finish a few renames, short enough to still feel immediate.
const CANCEL_GRACE: Duration = Duration::from_secs(1);

static NETWORK_RUNTIME: LazyLock<tokio::runtime::Runtime> =
    LazyLock::new(|| tokio::runtime::Runtime::new().expect("the network runtime starts"));

#[derive(Debug, Clone, Copy)]
pub(crate) struct Timeouts {
    pub(crate) connect: Duration,
    pub(crate) idle: Duration,
    pub(crate) completion: Duration,
}

// The name of each job's destination and the host it points at now. Written before a changed password
// is stored, so a sign-in that reads that password finds the move before sending it.
pub(crate) type NamedHosts = Arc<Mutex<HashMap<JobId, (String, String)>>>;

#[derive(Clone, Default)]
pub(crate) struct DestinationWatch {
    pub(crate) named_hosts: NamedHosts,
    pub(crate) job_id: Option<JobId>,
    pub(crate) job_host: String,
}

impl DestinationWatch {
    pub(crate) fn check(&self) -> Result<()> {
        let named_hosts = (self.named_hosts.lock()).unwrap_or_else(PoisonError::into_inner);
        match self.job_id.and_then(|job_id| named_hosts.get(&job_id)) {
            Some((destination, host)) if !host.eq_ignore_ascii_case(&self.job_host) => {
                Err(TransferError::ServerChanged {
                    destination: destination.clone(),
                })
            }
            _ => Ok(()),
        }
    }
}

// Every network exchange with one server runs through this, so none can hang or ignore a cancel.
pub(crate) struct ServerWait {
    host: String,
    timeouts: Timeouts,
    cancel_flag: Arc<AtomicBool>,
    cancel_grace: Duration,
    cancel_noticed: OnceLock<Instant>,
    logged_in: Arc<AtomicBool>,
    superseded: Arc<AtomicBool>,
    destination: DestinationWatch,
}

impl ServerWait {
    pub(crate) fn new(host: &str, timeouts: Timeouts, cancel_flag: Arc<AtomicBool>) -> Self {
        Self {
            host: host.to_owned(),
            timeouts,
            cancel_flag,
            cancel_grace: Duration::ZERO,
            cancel_noticed: OnceLock::new(),
            logged_in: Arc::default(),
            superseded: Arc::default(),
            destination: DestinationWatch::default(),
        }
    }

    // A connection that is signed in may finish; the next one is refused.
    pub(crate) fn watching(mut self, destination: DestinationWatch) -> Self {
        self.destination = destination;
        self
    }

    pub(crate) fn not_cancelable(host: &str, every_step: Duration) -> Self {
        let timeouts = Timeouts {
            connect: every_step,
            idle: every_step,
            completion: every_step,
        };
        Self::new(host, timeouts, Arc::default())
    }

    // A connection still being set up is worth nothing to the job that replaces this one.
    pub(crate) fn ending_before_login_once(mut self, superseded: Arc<AtomicBool>) -> Self {
        self.superseded = superseded;
        self
    }

    pub(crate) fn login_flag(&self) -> Arc<AtomicBool> {
        self.logged_in.clone()
    }

    pub(crate) fn note_login(&self) {
        self.logged_in.store(true, Ordering::Relaxed);
    }

    pub(crate) fn idle_limit(&self) -> Duration {
        self.timeouts.idle
    }

    pub(crate) fn defer_cancel(&mut self) -> Result<()> {
        if self.cancel_flag.load(Ordering::Relaxed) {
            return Err(TransferError::Canceled);
        }
        self.cancel_grace = CANCEL_GRACE;
        Ok(())
    }

    fn cancel_is_due(&self) -> bool {
        let superseded_before_login =
            self.superseded.load(Ordering::Relaxed) && !self.logged_in.load(Ordering::Relaxed);
        superseded_before_login
            || self.cancel_flag.load(Ordering::Relaxed)
                && self.cancel_noticed.get_or_init(Instant::now).elapsed() >= self.cancel_grace
    }

    pub(crate) fn connection<T>(
        &self,
        connecting: impl Future<Output = std::io::Result<T>>,
    ) -> Result<T> {
        match self.within(self.timeouts.connect, connecting)? {
            Some(Ok(connected)) => Ok(connected),
            _ => Err(TransferError::HostUnreachable {
                host: self.host.clone(),
            }),
        }
    }

    pub(crate) fn reply<T>(
        &self,
        awaited: &'static str,
        exchange: impl Future<Output = T>,
    ) -> Result<T> {
        self.within(self.timeouts.idle, exchange)?
            .ok_or_else(|| self.silence(awaited))
    }

    pub(crate) fn confirmation<T>(
        &self,
        awaited: &'static str,
        exchange: impl Future<Output = T>,
    ) -> Result<T> {
        self.within(self.timeouts.completion, exchange)?
            .ok_or_else(|| self.silence(awaited))
    }

    fn silence(&self, awaited: &'static str) -> TransferError {
        TransferError::ServerSilent {
            host: self.host.clone(),
            awaited,
        }
    }

    fn within<T>(&self, limit: Duration, exchange: impl Future<Output = T>) -> Result<Option<T>> {
        NETWORK_RUNTIME.block_on(async {
            let mut exchange = pin!(exchange);
            let deadline = Instant::now() + limit;
            loop {
                if self.cancel_is_due() {
                    return Err(TransferError::Canceled);
                }
                if !self.logged_in.load(Ordering::Relaxed) {
                    self.destination.check()?;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                let slice = remaining.min(CANCEL_POLL_INTERVAL);
                if let Ok(output) = tokio::time::timeout(slice, &mut exchange).await {
                    return Ok(Some(output));
                }
                if Instant::now() >= deadline {
                    return Ok(None);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moved_destination_stops_a_sign_in_but_not_a_connection_already_signed_in() {
        let destination = DestinationWatch {
            named_hosts: NamedHosts::default(),
            job_id: Some(JobId(1)),
            job_host: "old.example".into(),
        };
        let named = ("agency".into(), "new.example".into());
        destination
            .named_hosts
            .lock()
            .unwrap()
            .insert(JobId(1), named);
        let server_wait =
            ServerWait::not_cancelable("old.example", Duration::from_secs(1)).watching(destination);

        let before_signing_in = server_wait.reply("the login", async {});
        server_wait.note_login();
        let once_signed_in = server_wait.reply("the login", async {});

        assert!(matches!(
            before_signing_in,
            Err(TransferError::ServerChanged { .. })
        ));
        assert!(once_signed_in.is_ok());
    }
}
