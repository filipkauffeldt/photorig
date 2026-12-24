use std::process::Command;

const UNKNOWN_BRANCH: &str = "unknown";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=PHOTORIG_CHANNEL");
    println!("cargo::rerun-if-env-changed=PHOTORIG_LOCAL_NAME");
    let is_local = std::env::var("PHOTORIG_CHANNEL").map_or(true, |channel| channel == "local");
    let branch = match is_local {
        true => local_branch(),
        false => String::new(),
    };
    println!("cargo::rustc-env=PHOTORIG_LOCAL_BRANCH={branch}");
}

fn local_branch() -> String {
    let named = std::env::var("PHOTORIG_LOCAL_NAME")
        .ok()
        .filter(|name| !name.is_empty());
    let branch = named.unwrap_or_else(branch_checked_out_in_git);
    branch
        .chars()
        .filter(|character| !character.is_control())
        .collect()
}

fn branch_checked_out_in_git() -> String {
    rerun_when_another_branch_is_checked_out();
    let branch = git_output(&["symbolic-ref", "--quiet", "HEAD"])
        .and_then(|reference| reference.strip_prefix("refs/heads/").map(str::to_owned));
    branch
        .or_else(|| git_output(&["rev-parse", "--short", "HEAD"]))
        .unwrap_or_else(|| UNKNOWN_BRANCH.to_owned())
}

// The reftable format keeps HEAD in a folder of its own and leaves the HEAD file as it is.
fn rerun_when_another_branch_is_checked_out() {
    for name in ["HEAD", "reftable"] {
        if let Some(path) = git_output(&["rev-parse", "--git-path", name])
            && std::path::Path::new(&path).exists()
        {
            println!("cargo::rerun-if-changed={path}");
        }
    }
}

fn git_output(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    (output.status.success() && !trimmed.is_empty()).then(|| trimmed.to_owned())
}
