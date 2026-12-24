use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug)]
pub(crate) struct GitError {
    command: String,
    reason: String,
}

impl std::fmt::Display for GitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "git {}: {}", self.command, self.reason)
    }
}

// Arguments go to git as they are, never through a shell.
pub(crate) fn output<Argument: AsRef<OsStr>>(
    directory: &Path,
    arguments: &[Argument],
) -> Result<String, GitError> {
    let failed = |reason: String| GitError {
        command: arguments
            .iter()
            .map(|argument| argument.as_ref().to_string_lossy())
            .collect::<Vec<_>>()
            .join(" "),
        reason,
    };
    let output = Command::new("git")
        .current_dir(directory)
        .args(arguments)
        .output()
        .map_err(|error| failed(error.to_string()))?;
    match output.status.success() {
        true => Ok(String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned()),
        false => Err(failed(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        )),
    }
}

pub(crate) fn top_level(directory: &Path) -> Result<PathBuf, GitError> {
    output(directory, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
}
