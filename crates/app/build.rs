use std::path::PathBuf;
use std::process::Command;

use photorig_core::Channel;

const EXECUTABLE_ICON_RESOURCE_ID: &str = "1";
const UNKNOWN_COMMIT: &str = "unknown";

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={}", executable_icon());
    embed_the_git_commit();
    embed_the_dev_build_identity();
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => embed_windows_resources(),
        _ => Ok(()),
    }
}

fn embed_the_git_commit() {
    let commit = git_output(&["rev-parse", "--short", "HEAD"]).unwrap_or(UNKNOWN_COMMIT.into());
    println!("cargo::rustc-env=PHOTORIG_GIT_COMMIT={commit}");
    for watched in files_that_change_with_the_commit() {
        println!("cargo::rerun-if-changed={}", watched.display());
    }
}

// Only PhotoRig Dev has one. The marker is what the publisher looks for in the built program.
fn embed_the_dev_build_identity() {
    let [source, commit, built] = [
        "PHOTORIG_BUILD",
        "PHOTORIG_BUILD_COMMIT",
        "PHOTORIG_BUILD_TIME",
    ]
    .map(|variable| {
        println!("cargo::rerun-if-env-changed={variable}");
        std::env::var(variable).unwrap_or_default()
    });
    let marker = match Channel::CURRENT == Channel::Dev && !source.is_empty() {
        false => String::new(),
        true => {
            let is_a_source = source == "main"
                || (source.strip_prefix("pr-")).is_some_and(|number| number.parse::<u32>().is_ok());
            let is_a_commit = commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit());
            assert!(
                is_a_source && is_a_commit && built.parse::<u64>().is_ok(),
                "PHOTORIG_BUILD, PHOTORIG_BUILD_COMMIT and PHOTORIG_BUILD_TIME don't name a build"
            );
            format!("photorig-build:{source}:{commit};")
        }
    };
    println!("cargo::rustc-env=PHOTORIG_BUILD_MARKER={marker}");
    println!("cargo::rustc-env=PHOTORIG_BUILD_SECONDS={built}");
}

fn files_that_change_with_the_commit() -> Vec<PathBuf> {
    let head = git_output(&["rev-parse", "--git-path", "HEAD"]);
    let common_directory = git_output(&["rev-parse", "--git-common-dir"]).map(PathBuf::from);
    let references = common_directory
        .iter()
        .flat_map(|directory| [directory.join("refs"), directory.join("packed-refs")]);
    head.map(PathBuf::from)
        .into_iter()
        .chain(references)
        .filter(|path| path.exists())
        .collect()
}

fn git_output(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git").args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let trimmed = text.trim();
    (output.status.success() && !trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn embed_windows_resources() -> std::io::Result<()> {
    winresource::WindowsResource::new()
        .set_icon_with_id(executable_icon(), EXECUTABLE_ICON_RESOURCE_ID)
        .set("ProductName", Channel::CURRENT.app_name())
        .set("FileDescription", Channel::CURRENT.app_name())
        .compile()
}

fn executable_icon() -> &'static str {
    match Channel::CURRENT {
        Channel::Release => "../../assets/icon/photorig.ico",
        Channel::Dev => "../../assets/icon/photorig-dev.ico",
        Channel::Local => "../../assets/icon/photorig-local.ico",
    }
}
