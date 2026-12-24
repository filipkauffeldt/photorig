mod arguments;
mod git;
mod launch;
mod origin;
mod worktree;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::arguments::{Command, Target};
use crate::git::GitError;

#[derive(Debug)]
enum LocalError {
    Usage(String),
    Git(GitError),
    MissingTools(Vec<&'static str>),
    NoSuchBranch { name: String, close: Vec<String> },
    NoSuchPullRequest(u32),
    SeveralBranches(Vec<String>),
    NoChannels(String),
    NotOurWorktree(PathBuf),
    LocalChanges(PathBuf),
    CannotStart { program: PathBuf, reason: String },
    BuildFailed,
}

impl From<GitError> for LocalError {
    fn from(error: GitError) -> Self {
        Self::Git(error)
    }
}

impl std::fmt::Display for LocalError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Usage(problem) => write!(formatter, "{problem}\n{}", arguments::USAGE),
            Self::Git(error) => write!(formatter, "{error}"),
            Self::MissingTools(tools) => write!(
                formatter,
                "install {} and add to PATH; see \"Building from source\" in README.md",
                tools.join(" and ")
            ),
            Self::NoSuchBranch { name, close } if close.is_empty() => write!(
                formatter,
                "origin has no branch {name:?}; `cargo local --list` shows them"
            ),
            Self::NoSuchBranch { name, close } => write!(
                formatter,
                "origin has no branch {name:?}; close: {}",
                close.join(", ")
            ),
            Self::NoSuchPullRequest(number) => {
                write!(formatter, "origin has no pull request {number}")
            }
            Self::SeveralBranches(names) => write!(
                formatter,
                "several branches go by that name: {}",
                names.join(", ")
            ),
            Self::NoChannels(branch) => write!(
                formatter,
                "{branch} is older than PhotoRig Local and would use the released app's data; \
                 rebase it onto main first"
            ),
            Self::NotOurWorktree(path) => write!(
                formatter,
                "{} was not made by cargo local; move it out of the way",
                path.display()
            ),
            Self::LocalChanges(path) => write!(
                formatter,
                "{} has changes of its own, which cargo local never discards; \
                 keep or remove them first",
                path.display()
            ),
            Self::CannotStart { program, reason } => {
                write!(formatter, "cannot start {}: {reason}", program.display())
            }
            Self::BuildFailed => write!(formatter, "the build failed"),
        }
    }
}

fn main() -> ExitCode {
    match run(std::env::args_os().skip(1).collect()) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("cargo local: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(arguments: Vec<std::ffi::OsString>) -> Result<ExitCode, LocalError> {
    let command = arguments::parse(arguments)?;
    let checkout = git::top_level(Path::new("."))?;
    match command {
        Command::List => {
            for branch in origin::branches_newest_first(&checkout)? {
                println!("{branch}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Run {
            target: None,
            app_arguments,
        } => {
            launch::require_build_tools()?;
            launch::run_checkout_as_it_is(&checkout, &app_arguments)
        }
        Command::Run {
            target: Some(target),
            app_arguments,
        } => {
            launch::require_build_tools()?;
            let (worktree, branch) = check_out_beside_the_clone(&checkout, &target)?;
            launch::build_and_run(&worktree, &branch, &app_arguments)
        }
    }
}

fn check_out_beside_the_clone(
    checkout: &Path,
    target: &Target,
) -> Result<(PathBuf, String), LocalError> {
    let found = origin::find(&origin::list_refs(checkout)?, target)?;
    let commit = origin::fetch(checkout, &found.reference)?;
    worktree::require_channels(checkout, &commit, &found.branch)?;
    let worktree = worktree::move_to(checkout, &commit)?;
    Ok((worktree, found.branch))
}

#[cfg(test)]
mod tests;
