use std::path::Path;
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::error::PublishError;

const PACKAGE_WORKFLOW: &str = ".github/workflows/package.yml";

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

/// The newest successful Package run of a push to the repository's own main.
pub(crate) fn package_run_of_main<'runs>(
    repository: &str,
    runs: &'runs [Run],
) -> Option<&'runs Run> {
    let is_of_main = |run: &&Run| {
        let is_own = run.repository.full_name == repository
            && (run.head_repository.as_ref()).is_some_and(|head| head.full_name == repository);
        let is_a_push_to_main = run.event == "push" && run.head_branch.as_deref() == Some("main");
        let succeeded = run.conclusion.as_deref() == Some("success");
        is_own && is_a_push_to_main && succeeded && run.path == PACKAGE_WORKFLOW
    };
    runs.iter().filter(is_of_main).max_by_key(|run| run.id)
}

pub(crate) fn package_runs_of_main(repository: &str) -> Result<Vec<Run>, PublishError> {
    let runs: Runs = api(&[&format!(
        "repos/{repository}/actions/workflows/package.yml/runs?branch=main&event=push&status=success&per_page=20"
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
            "head_branch": "main",
            "event": "push",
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
    fn only_the_newest_successful_package_run_of_a_push_to_our_own_main_counts() {
        let fork = serde_json::json!({ "full_name": "someone/photorig" });
        let refused = [
            run(3, &[("path", ".github/workflows/other.yml".into())]),
            run(4, &[("event", "pull_request".into())]),
            run(5, &[("head_branch", "feature/crop".into())]),
            run(6, &[("conclusion", "failure".into())]),
            run(7, &[("head_repository", fork.clone())]),
            run(8, &[("repository", fork)]),
        ];
        let mut runs = vec![run(1, &[]), run(2, &[])];
        runs.extend(refused);

        let found = package_run_of_main(OWN, &runs).map(|run| run.id);

        assert_eq!(found, Some(2));
    }
}
