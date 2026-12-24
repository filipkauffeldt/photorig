use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use crate::LocalError;
use crate::git;

// A branch without this file has no channels: its local build would use the released app's data.
const CHANNELS_FILE: &str = "crates/core/src/channel.rs";
const FOLDER_SUFFIX: &str = "-local";
// In the worktree's own git folder: the commit cargo local last put there.
const CHECKED_OUT_MARK: &str = "photorig-local-commit";

pub(crate) fn require_channels(
    checkout: &Path,
    commit: &str,
    branch: &str,
) -> Result<(), LocalError> {
    let channels = format!("{commit}:{CHANNELS_FILE}");
    git::output(checkout, &["cat-file", "-e", &channels])
        .map(drop)
        .map_err(|_| LocalError::NoChannels(branch.to_owned()))
}

/// Puts `commit` into the one worktree beside the clone that cargo local keeps for itself.
pub(crate) fn move_to(checkout: &Path, commit: &str) -> Result<PathBuf, LocalError> {
    let worktree = beside_the_clone(checkout)?;
    match worktree.exists() {
        true => {
            require_untouched(&worktree)?;
            git::output(&worktree, &["checkout", "--quiet", "--detach", commit])?;
        }
        // --force: a worktree whose folder was deleted is still registered.
        false => {
            let add: [&OsStr; 6] = [
                "worktree".as_ref(),
                "add".as_ref(),
                "--quiet".as_ref(),
                "--force".as_ref(),
                "--detach".as_ref(),
                worktree.as_os_str(),
            ];
            git::output(checkout, &[&add[..], &[commit.as_ref()]].concat())?;
        }
    }
    let mark = checked_out_mark(&worktree)?;
    std::fs::write(&mark, commit).map_err(|error| LocalError::CannotStart {
        program: mark,
        reason: error.to_string(),
    })?;
    Ok(worktree)
}

fn beside_the_clone(checkout: &Path) -> Result<PathBuf, LocalError> {
    let worktrees = git::output(checkout, &["worktree", "list", "--porcelain"])?;
    // The clone's own folder is listed first.
    let clone = worktrees
        .lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map_or(checkout, Path::new);
    let mut name = clone.file_name().unwrap_or_default().to_owned();
    name.push(FOLDER_SUFFIX);
    Ok(clone.with_file_name(name))
}

fn require_untouched(worktree: &Path) -> Result<(), LocalError> {
    let not_ours = || LocalError::NotOurWorktree(worktree.to_owned());
    let mark = checked_out_mark(worktree).map_err(|_| not_ours())?;
    let left_at = std::fs::read_to_string(mark).map_err(|_| not_ours())?;
    let head = git::output(worktree, &["rev-parse", "HEAD"])?;
    let changes = git::output(worktree, &["status", "--porcelain"])?;
    let on_a_branch = git::output(worktree, &["symbolic-ref", "--quiet", "HEAD"]).is_ok();
    match head == left_at && changes.is_empty() && !on_a_branch {
        true => Ok(()),
        false => Err(LocalError::LocalChanges(worktree.to_owned())),
    }
}

fn checked_out_mark(worktree: &Path) -> Result<PathBuf, LocalError> {
    let git_folder = git::output(worktree, &["rev-parse", "--absolute-git-dir"])?;
    Ok(Path::new(&git_folder).join(CHECKED_OUT_MARK))
}
