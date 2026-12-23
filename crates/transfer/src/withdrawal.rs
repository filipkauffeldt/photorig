use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::job::JobId;

// A job that is in none of these has put nothing on the server under its final name, and is not
// sending: it has not started, is connecting, or waits to try again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Claim {
    Sending,
    // Its file is under its final name on the server, or may be.
    Placed,
    Withdrawn,
}

// Its owner withdraws a job and a worker claims the next step under one lock, so only one of the
// two gets its way.
#[derive(Clone, Default)]
pub(crate) struct Claims(Arc<Mutex<HashMap<JobId, Claim>>>);

impl Claims {
    pub(crate) fn withdraw(&self, job: JobId) -> bool {
        let mut claims = self.lock();
        match claims.get(&job) {
            Some(Claim::Sending | Claim::Placed) => false,
            Some(Claim::Withdrawn) | None => {
                claims.insert(job, Claim::Withdrawn);
                true
            }
        }
    }

    pub(crate) fn claim_sending(&self, job: JobId) -> bool {
        let mut claims = self.lock();
        match claims.get(&job) {
            Some(Claim::Withdrawn) => false,
            Some(Claim::Placed) => true,
            Some(Claim::Sending) | None => {
                claims.insert(job, Claim::Sending);
                true
            }
        }
    }

    pub(crate) fn stop_sending(&self, job: JobId) {
        let mut claims = self.lock();
        if claims.get(&job) == Some(&Claim::Sending) {
            claims.remove(&job);
        }
    }

    pub(crate) fn claim_the_final_name(&self, job: JobId) -> bool {
        let mut claims = self.lock();
        let withdrawn = claims.get(&job) == Some(&Claim::Withdrawn);
        if !withdrawn {
            claims.insert(job, Claim::Placed);
        }
        !withdrawn
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<JobId, Claim>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whichever_of_withdrawing_and_claiming_comes_first_wins() {
        for claim in [Claims::claim_sending, Claims::claim_the_final_name] {
            let claims = Claims::default();
            assert!(claims.withdraw(JobId(1)));
            assert!(!claim(&claims, JobId(1)));
            assert!(claim(&claims, JobId(2)));
            assert!(!claims.withdraw(JobId(2)));
        }
    }

    #[test]
    fn a_job_that_stopped_sending_can_be_withdrawn_unless_its_name_was_claimed() {
        let claims = Claims::default();
        claims.claim_sending(JobId(1));
        claims.claim_sending(JobId(2));
        claims.claim_the_final_name(JobId(2));

        claims.stop_sending(JobId(1));
        claims.stop_sending(JobId(2));

        assert!(claims.withdraw(JobId(1)));
        assert!(!claims.withdraw(JobId(2)));
    }
}
