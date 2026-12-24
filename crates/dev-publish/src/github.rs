use std::path::Path;
use std::process::{Command, Stdio};

use photorig_update::DevSource;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::PublishError;

const PACKAGE_WORKFLOW: &str = ".github/workflows/package.yml";

#[derive(Debug, Deserialize)]
pub(crate) struct PullRequest {
    pub(crate) number: u32,
    pub(crate) title: String,
    head: Head,
}

#[derive(Debug, Deserialize)]
struct Head {
    sha: String,
    // Null once a fork is deleted.
    repo: Option<Repository>,
}

#[derive(Debug, Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Debug, Deserialize)]
struct Runs {
    workflow_runs: Vec<Run>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Run {
    pub(crate) id: u64,
    path: String,
    pub(crate) head_sha: String,
    head_branch: Option<String>,
    event: String,
    conclusion: Option<String>,
    repository: Repository,
    head_repository: Option<Repository>,
}

#[derive(Debug, Deserialize)]
struct Artifacts {
    artifacts: Vec<Artifact>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Artifact {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) size_in_bytes: u64,
    pub(crate) expired: bool,
}

/// The open pull requests from the repository itself. A fork's is never one of them.
pub(crate) fn own_pull_requests(repository: &str, pulls: Vec<PullRequest>) -> Vec<PullRequest> {
    let is_own = |pull: &PullRequest| {
        (pull.head.repo.as_ref()).is_some_and(|head| head.full_name == repository)
    };
    pulls.into_iter().filter(is_own).collect()
}

impl PullRequest {
    pub(crate) fn head_commit(&self) -> &str {
        &self.head.sha
    }
}

/// The newest successful Package run that built exactly this head of the repository's own code.
pub(crate) fn package_run_of<'runs>(
    repository: &str,
    source: DevSource,
    head_commit: Option<&str>,
    runs: &'runs [Run],
) -> Option<&'runs Run> {
    let is_the_heads = |run: &&Run| {
        let is_own = run.repository.full_name == repository
            && (run.head_repository.as_ref()).is_some_and(|head| head.full_name == repository);
        let is_of_the_source = match source {
            DevSource::Main => run.event == "push" && run.head_branch.as_deref() == Some("main"),
            DevSource::PullRequest(_) => {
                run.event == "pull_request" && head_commit == Some(run.head_sha.as_str())
            }
        };
        let succeeded = run.conclusion.as_deref() == Some("success");
        is_own && is_of_the_source && succeeded && run.path == PACKAGE_WORKFLOW
    };
    runs.iter().filter(is_the_heads).max_by_key(|run| run.id)
}

pub(crate) fn open_pull_requests(repository: &str) -> Result<Vec<PullRequest>, PublishError> {
    let pages: Vec<Vec<PullRequest>> = api(&[
        "--paginate",
        "--slurp",
        &format!("repos/{repository}/pulls?state=open&per_page=100"),
    ])?;
    Ok(pages.into_iter().flatten().collect())
}

/// Package runs of main, or of one commit.
pub(crate) fn package_runs(
    repository: &str,
    head_commit: Option<&str>,
) -> Result<Vec<Run>, PublishError> {
    let which = match head_commit {
        Some(commit) => format!("head_sha={commit}&event=pull_request"),
        None => "branch=main&event=push".to_owned(),
    };
    let runs: Runs = api(&[&format!(
        "repos/{repository}/actions/workflows/package.yml/runs?{which}&status=success&per_page=20"
    )])?;
    Ok(runs.workflow_runs)
}

pub(crate) fn artifacts_of(repository: &str, run: u64) -> Result<Vec<Artifact>, PublishError> {
    let artifacts: Artifacts = api(&[&format!(
        "repos/{repository}/actions/runs/{run}/artifacts?per_page=100"
    )])?;
    Ok(artifacts.artifacts)
}

pub(crate) fn download_artifact(
    repository: &str,
    artifact: u64,
    to: &Path,
) -> Result<(), PublishError> {
    let file = std::fs::File::create(to).map_err(PublishError::file(to))?;
    run_gh(
        Command::new("gh")
            .arg("api")
            .arg(format!(
                "repos/{repository}/actions/artifacts/{artifact}/zip"
            ))
            .stdout(file),
    )
    .map(drop)
}

fn api<Reply: DeserializeOwned>(arguments: &[&str]) -> Result<Reply, PublishError> {
    let reply = run_gh(
        Command::new("gh")
            .arg("api")
            .args(arguments)
            .stdout(Stdio::piped()),
    )?;
    Ok(serde_json::from_slice(&reply)?)
}

pub(crate) fn run_gh(command: &mut Command) -> Result<Vec<u8>, PublishError> {
    let failed = |reason: String| PublishError::Command {
        program: "gh",
        reason,
    };
    let output = (command.stderr(Stdio::piped()).spawn())
        .and_then(std::process::Child::wait_with_output)
        .map_err(|error| failed(error.to_string()))?;
    match output.status.success() {
        true => Ok(output.stdout),
        false => Err(failed(String::from_utf8_lossy(&output.stderr).into_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = "owner/photorig";

    fn run(id: u64, edit: &[(&str, serde_json::Value)]) -> Run {
        let mut run = serde_json::json!({
            "id": id,
            "path": PACKAGE_WORKFLOW,
            "head_sha": "head",
            "head_branch": "feature/crop",
            "event": "pull_request",
            "conclusion": "success",
            "repository": { "full_name": OWN },
            "head_repository": { "full_name": OWN },
        });
        for (field, value) in edit {
            run[*field] = value.clone();
        }
        serde_json::from_value(run).expect("the run reads")
    }

    #[test]
    fn only_a_successful_package_run_of_exactly_this_head_of_our_own_code_counts() {
        let pull = DevSource::PullRequest(284);
        let fork = serde_json::json!({ "full_name": "someone/photorig" });
        let refused = [
            run(2, &[("path", ".github/workflows/other.yml".into())]),
            run(3, &[("head_sha", "older".into())]),
            run(4, &[("event", "workflow_dispatch".into())]),
            run(5, &[("conclusion", "failure".into())]),
            run(6, &[("head_repository", fork.clone())]),
            run(7, &[("repository", fork)]),
        ];
        let mut runs = vec![run(1, &[])];
        runs.extend(refused);
        let found = |source, runs: &[Run]| {
            package_run_of(OWN, source, Some("head"), runs).map(|run| run.id)
        };

        assert_eq!(found(pull, &runs), Some(1));
        assert_eq!(found(pull, &runs[1..]), None);
        assert_eq!(found(DevSource::Main, &runs), None);

        let on_main: [(&str, serde_json::Value); 2] =
            [("event", "push".into()), ("head_branch", "main".into())];
        let main_runs = [run(8, &on_main), run(9, &on_main)];
        assert_eq!(found(DevSource::Main, &main_runs), Some(9));
    }

    #[test]
    fn pull_requests_from_forks_are_left_out() {
        let pull = |number: u32, repo: serde_json::Value| -> PullRequest {
            serde_json::from_value(serde_json::json!({
                "number": number,
                "title": "title",
                "head": { "sha": "head", "repo": repo },
            }))
            .expect("the pull request reads")
        };
        let pulls = vec![
            pull(1, serde_json::json!({ "full_name": OWN })),
            pull(2, serde_json::json!({ "full_name": "someone/photorig" })),
            pull(3, serde_json::Value::Null),
        ];

        let own: Vec<u32> = (own_pull_requests(OWN, pulls).iter())
            .map(|pull| pull.number)
            .collect();

        assert_eq!(own, [1]);
    }
}
