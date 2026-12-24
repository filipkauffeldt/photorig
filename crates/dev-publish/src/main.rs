//! Run by `.github/workflows/dev-builds.yml`. It reads pull request builds as data and never runs
//! anything out of them.

mod assemble;
mod collect;
mod error;
mod github;
mod installers;

use std::path::PathBuf;
use std::process::ExitCode;

use photorig_update::{DevIdentity, DevSource};

use crate::error::PublishError;

const USAGE: &str = "Usage:
  photorig-dev-publish collect <out folder>
  photorig-dev-publish list <out folder> <main|pr-N> <commit> <built> <installers folder>
  photorig-dev-publish verify <installers folder> <main|pr-N> <commit>";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let outcome = match arguments.as_slice() {
        ["collect", out] => collect::collect(&PathBuf::from(out)),
        ["list", out, source, commit, built, installers] => {
            list_one_build(out.as_ref(), source, commit, built, installers.as_ref())
        }
        ["verify", installers, source, commit] => verify(installers.as_ref(), source, commit),
        _ => Err(PublishError::Usage),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("photorig-dev-publish: {error}");
            ExitCode::FAILURE
        }
    }
}

fn source_named(name: &str) -> Result<DevSource, PublishError> {
    DevSource::parse(name).ok_or(PublishError::Usage)
}

fn list_one_build(
    out: &std::path::Path,
    source: &str,
    commit: &str,
    built: &str,
    installers: &std::path::Path,
) -> Result<(), PublishError> {
    let identity = DevIdentity {
        source: source_named(source)?,
        commit: commit.to_owned(),
        built: built.parse().map_err(|_| PublishError::Usage)?,
    };
    assemble::write_list_of_one_build(out, &identity, installers)
}

fn verify(installers: &std::path::Path, source: &str, commit: &str) -> Result<(), PublishError> {
    let source = source_named(source)?;
    let files = installers::installers_in(installers)?;
    let identity = installers::identity_of(&files, source, commit)?;
    println!("{} files are {}", files.len(), identity.marker());
    Ok(())
}
