use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{ResolvedDestination, TrustProblem};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct JobId(pub u64);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IfExists {
    #[default]
    Replace,
    Skip,
    RenameUniquely,
}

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
        remote_file_name: String,
    },
    Skipped {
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
    Waiting {
        job: JobId,
        file_name: String,
        reason: String,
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
    pub if_exists: IfExists,
}
