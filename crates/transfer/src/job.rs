use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{ResolvedDestination, TrustProblem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JobId(pub u64);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UploadEvent {
    Queued {
        job: JobId,
        file_name: String,
    },
    Started {
        job: JobId,
        file_name: String,
    },
    Progress {
        job: JobId,
        bytes_sent: u64,
        bytes_total: u64,
    },
    Succeeded {
        job: JobId,
        file_name: String,
    },
    Failed {
        job: JobId,
        file_name: String,
        reason: String,
        #[serde(default)]
        trust_problem: Option<TrustProblem>,
    },
    Retrying {
        job: JobId,
        file_name: String,
        attempt: u32,
        delay: Duration,
    },
    Canceled {
        job: JobId,
        file_name: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct UploadJob {
    pub local_path: PathBuf,
    pub destination: ResolvedDestination,
    pub remote_file_name: Option<String>,
}
