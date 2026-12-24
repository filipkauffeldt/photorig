use std::path::Path;

use crate::LocalError;
use crate::arguments::Target;
use crate::git::{self, GitError};

const BRANCH_KINDS: [&str; 3] = ["feature/", "fix/", "chore/"];
const BRANCH_REFERENCES: &str = "refs/heads/";
// A name this many letters away from a branch is taken for a slip in typing it.
const LETTERS_OFF_AND_STILL_CLOSE: usize = 3;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) branch: String,
    pub(crate) reference: String,
}

/// Every reference on origin, as `git ls-remote` lists them: commit, tab, name.
pub(crate) fn list_refs(checkout: &Path) -> Result<String, GitError> {
    git::output(checkout, &["ls-remote", "origin"])
}

pub(crate) fn find(references: &str, target: &Target) -> Result<Found, LocalError> {
    let references: Vec<(&str, &str)> = references
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let branches: Vec<(&str, &str)> = references
        .iter()
        .filter_map(|(commit, name)| Some((*commit, name.strip_prefix(BRANCH_REFERENCES)?)))
        .collect();
    match target {
        Target::PullRequest(number) => find_pull_request(&references, &branches, *number),
        Target::Branch(name) => find_branch(&branches, name),
    }
}

// Origin does not say which branch a pull request is from, but that branch is at the same commit.
// One from a fork has none, and is named for its number.
fn find_pull_request(
    references: &[(&str, &str)],
    branches: &[(&str, &str)],
    number: u32,
) -> Result<Found, LocalError> {
    let reference = format!("refs/pull/{number}/head");
    let (head, _) = references
        .iter()
        .find(|(_, name)| *name == reference)
        .ok_or(LocalError::NoSuchPullRequest(number))?;
    let branch = branches
        .iter()
        .find(|(commit, name)| commit == head && *name != "main")
        .map_or_else(|| format!("pr-{number}"), |(_, name)| (*name).to_owned());
    Ok(Found { branch, reference })
}

fn find_branch(branches: &[(&str, &str)], wanted: &str) -> Result<Found, LocalError> {
    let names = || branches.iter().map(|(_, name)| *name);
    let exact: Vec<&str> = names().filter(|name| *name == wanted).collect();
    let matching = match exact.is_empty() {
        false => exact,
        true => names()
            .filter(|name| without_its_kind(name) == wanted)
            .collect(),
    };
    match matching.as_slice() {
        [branch] => Ok(Found {
            branch: (*branch).to_owned(),
            reference: format!("{BRANCH_REFERENCES}{branch}"),
        }),
        [] => Err(LocalError::NoSuchBranch {
            name: wanted.to_owned(),
            close: names()
                .filter(|name| is_close(without_its_kind(name), wanted))
                .map(str::to_owned)
                .collect(),
        }),
        several => Err(LocalError::SeveralBranches(
            several.iter().map(|name| (*name).to_owned()).collect(),
        )),
    }
}

fn without_its_kind(branch: &str) -> &str {
    BRANCH_KINDS
        .iter()
        .find_map(|kind| branch.strip_prefix(kind))
        .unwrap_or(branch)
}

fn is_close(branch: &str, wanted: &str) -> bool {
    branch.contains(wanted) || letters_apart(branch, wanted) <= LETTERS_OFF_AND_STILL_CLOSE
}

fn letters_apart(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (taken, letter) in left.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = taken + 1;
        for (column, other) in right.iter().enumerate() {
            let changed = diagonal + usize::from(letter != *other);
            diagonal = row[column + 1];
            row[column + 1] = changed.min(row[column] + 1).min(diagonal + 1);
        }
    }
    row[right.len()]
}

/// Fetches `reference` and returns the commit it was at.
pub(crate) fn fetch(checkout: &Path, reference: &str) -> Result<String, GitError> {
    git::output(
        checkout,
        &["fetch", "--quiet", "--no-tags", "origin", reference],
    )?;
    git::output(checkout, &["rev-parse", "--verify", "FETCH_HEAD^{commit}"])
}

pub(crate) fn branches_newest_first(checkout: &Path) -> Result<Vec<String>, GitError> {
    let every_branch = "+refs/heads/*:refs/remotes/origin/*";
    git::output(
        checkout,
        &[
            "fetch",
            "--quiet",
            "--prune",
            "--no-tags",
            "origin",
            every_branch,
        ],
    )?;
    let listed = git::output(
        checkout,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:lstrip=3)",
            "refs/remotes/origin",
        ],
    )?;
    Ok(listed
        .lines()
        .filter(|name| *name != "HEAD")
        .map(str::to_owned)
        .collect())
}
