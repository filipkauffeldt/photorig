use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::*;
use crate::arguments::parse;

const WITH_CHANNELS: &str = "crates/core/src/channel.rs";

// An origin, and a clone of it in which cargo local is run.
struct Repositories {
    _root: tempfile::TempDir,
    origin: PathBuf,
    clone: PathBuf,
}

fn git_in(directory: &Path, arguments: &[&str]) -> String {
    let identity = [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    git::output(directory, &[&identity[..], arguments].concat()).unwrap()
}

fn commit_file(directory: &Path, file: &str, contents: &str, date: &str) -> String {
    let path = directory.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
    git_in(directory, &["add", "."]);
    let date = format!("--date={date}");
    let status = std::process::Command::new("git")
        .current_dir(directory)
        .env("GIT_COMMITTER_DATE", date.trim_start_matches("--date="))
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            file,
        ])
        .arg(&date)
        .status()
        .unwrap();
    assert!(status.success());
    git_in(directory, &["rev-parse", "HEAD"])
}

impl Repositories {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let origin = root.path().join("origin");
        let clone = root.path().join("photorig");
        std::fs::create_dir(&origin).unwrap();
        git_in(&origin, &["init", "--quiet", "--initial-branch=main"]);
        commit_file(&origin, "README.md", "old", "2026-01-01T00:00:00Z");
        git_in(&origin, &["branch", "fix/old"]);
        commit_file(&origin, WITH_CHANNELS, "channels", "2026-02-01T00:00:00Z");
        git_in(root.path(), &["clone", "--quiet", "origin", "photorig"]);
        Self {
            origin,
            clone,
            _root: root,
        }
    }

    fn push_branch(&self, branch: &str, contents: &str, date: &str) -> String {
        git_in(&self.origin, &["checkout", "--quiet", "-B", branch, "main"]);
        let commit = commit_file(&self.origin, "change.txt", contents, date);
        git_in(&self.origin, &["checkout", "--quiet", "main"]);
        commit
    }

    fn check_out(&self, name: &str) -> Result<(PathBuf, String), LocalError> {
        let Ok(Command::Run {
            target: Some(target),
            ..
        }) = parse(vec![name.into()])
        else {
            panic!("{name} names a branch or a pull request");
        };
        check_out_beside_the_clone(&self.clone, &target)
    }
}

fn contents(worktree: &Path) -> String {
    std::fs::read_to_string(worktree.join("change.txt")).unwrap()
}

#[test]
fn what_follows_the_dashes_is_the_apps_and_the_rest_names_one_thing_to_run() {
    let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
    let parsed = |arguments: &[&str]| parse(words(arguments)).ok();
    let run = |target, app_arguments: &[&str]| {
        Some(Command::Run {
            target,
            app_arguments: words(app_arguments),
        })
    };

    assert_eq!(parsed(&[]), run(None, &[]));
    assert_eq!(
        parsed(&["--", "--folder", "--"]),
        run(None, &["--folder", "--"])
    );
    assert_eq!(parsed(&["249"]), run(Some(Target::PullRequest(249)), &[]));
    assert_eq!(
        parsed(&["crop-tool", "--", "249"]),
        run(Some(Target::Branch("crop-tool".into())), &["249"])
    );
    assert_eq!(parsed(&["--list"]), Some(Command::List));
    for refused in [&["--folder"][..], &["a", "b"], &["--upload-pack=x"]] {
        assert_eq!(parsed(refused), None, "{refused:?}");
    }
}

#[test]
fn a_branch_is_found_by_either_name_and_a_pull_request_by_the_branch_at_its_commit() {
    let references = "aaa\trefs/heads/main\nbbb\trefs/heads/feature/crop-tool\n\
        ccc\trefs/heads/feature/twice\nddd\trefs/heads/fix/twice\n\
        bbb\trefs/pull/7/head\neee\trefs/pull/8/head";
    let branch = |name: &str| origin::find(references, &Target::Branch(name.into()));
    let pull_request =
        |number| origin::find(references, &Target::PullRequest(number)).map(|found| found.branch);

    let found = |name: &str| branch(name).map(|found| found.branch).unwrap();
    assert_eq!(found("crop-tool"), "feature/crop-tool");
    assert_eq!(found("feature/crop-tool"), "feature/crop-tool");
    assert_eq!(found("main"), "main");
    assert_eq!(pull_request(7).unwrap(), "feature/crop-tool");
    assert_eq!(pull_request(8).unwrap(), "pr-8");
    assert!(matches!(
        pull_request(9),
        Err(LocalError::NoSuchPullRequest(9))
    ));
    assert!(matches!(
        branch("twice"),
        Err(LocalError::SeveralBranches(names)) if names == ["feature/twice", "fix/twice"]
    ));
    assert!(matches!(
        branch("crop-tol"),
        Err(LocalError::NoSuchBranch { close, .. }) if close == ["feature/crop-tool"]
    ));
}

#[test]
fn the_worktree_beside_the_clone_follows_a_rebased_branch_and_leaves_the_clone_alone() {
    let repositories = Repositories::new();
    repositories.push_branch("feature/crop-tool", "first", "2026-03-01T00:00:00Z");
    let clone_head = git_in(&repositories.clone, &["rev-parse", "HEAD"]);
    std::fs::write(repositories.clone.join("uncommitted.txt"), "mine").unwrap();

    let (worktree, branch) = repositories.check_out("crop-tool").unwrap();

    assert_eq!(branch, "feature/crop-tool");
    assert_eq!(worktree.file_name().unwrap(), "photorig-local");
    assert_eq!(contents(&worktree), "first");

    repositories.push_branch("feature/crop-tool", "rewritten", "2026-03-02T00:00:00Z");
    repositories.check_out("feature/crop-tool").unwrap();

    assert_eq!(contents(&worktree), "rewritten");
    assert_eq!(
        git_in(&repositories.clone, &["rev-parse", "HEAD"]),
        clone_head
    );
    assert_eq!(
        git_in(&repositories.clone, &["status", "--porcelain"]),
        "?? uncommitted.txt"
    );

    std::fs::remove_dir_all(&worktree).unwrap();
    repositories.check_out("crop-tool").unwrap();

    assert_eq!(contents(&worktree), "rewritten");
}

#[test]
fn a_worktree_with_anything_of_its_own_is_left_as_it_is() {
    let repositories = Repositories::new();
    repositories.push_branch("feature/crop-tool", "first", "2026-03-01T00:00:00Z");
    let (worktree, _) = repositories.check_out("crop-tool").unwrap();
    let refused = || {
        matches!(
            repositories.check_out("crop-tool"),
            Err(LocalError::LocalChanges(_))
        )
    };

    std::fs::write(worktree.join("change.txt"), "edited").unwrap();
    assert!(refused());
    assert_eq!(contents(&worktree), "edited");

    git_in(&worktree, &["checkout", "--quiet", "change.txt"]);
    std::fs::write(worktree.join("notes.txt"), "new").unwrap();
    assert!(refused());

    git_in(&worktree, &["add", "."]);
    git_in(&worktree, &["commit", "--quiet", "-m", "own work"]);
    assert!(refused());
    assert!(worktree.join("notes.txt").exists());
}

#[test]
fn a_folder_cargo_local_did_not_make_is_not_touched() {
    let repositories = Repositories::new();
    let taken = repositories.clone.with_file_name("photorig-local");
    std::fs::create_dir(&taken).unwrap();

    let refused = repositories.check_out("main");

    assert!(matches!(refused, Err(LocalError::NotOurWorktree(_))));
}

#[test]
fn a_branch_from_before_the_channels_is_refused() {
    let repositories = Repositories::new();

    let refused = repositories.check_out("old");

    assert!(matches!(refused, Err(LocalError::NoChannels(branch)) if branch == "fix/old"));
    assert!(!repositories.clone.with_file_name("photorig-local").exists());
}

#[test]
fn a_branch_name_full_of_shell_characters_is_only_a_name() {
    let repositories = Repositories::new();
    let odd = "feature/a;b$(touch${IFS}x)&'";
    repositories.push_branch(odd, "odd", "2026-03-01T00:00:00Z");

    let (worktree, branch) = repositories.check_out(odd).unwrap();

    assert_eq!(branch, odd);
    assert_eq!(contents(&worktree), "odd");
    assert!(!repositories.clone.join("x").exists());
}

#[test]
fn branches_are_listed_newest_first() {
    let repositories = Repositories::new();
    repositories.push_branch("feature/newest", "newest", "2026-04-01T00:00:00Z");

    let listed = origin::branches_newest_first(&repositories.clone).unwrap();

    assert_eq!(listed, ["feature/newest", "main", "fix/old"]);
}
