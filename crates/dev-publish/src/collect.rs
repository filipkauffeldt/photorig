use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use photorig_core::Channel;
use photorig_update::{
    DevBuild, DevList, DevPullRequest, DevSource, LARGEST_DEV_FILE, UpdateError, UpdateFeed,
    dev_address_and_key, dev_release_tag, fetch_dev_list, plain_title,
};

use crate::assemble::{seconds_now, take_into_the_list, write_list};
use crate::error::PublishError;
use crate::github::{self, Artifact, PullRequest};
use crate::installers::{Format, are_one_of_each, identity_of, installers_in};

pub(crate) const FILES_FOLDER: &str = "files";
pub(crate) const LIST_FILE: &str = "list.json";
// A run whose builds carry an identity names its artifacts so. An older run's can't be offered:
// switching to one would strand whoever did.
const ARTIFACT_NAMES: [&str; 3] = [
    "photorig-dev-updating-macos-arm64-dmg",
    "photorig-dev-updating-windows-x64-installer",
    "photorig-dev-updating-linux-x64-rpm-appimage",
];
const LARGEST_ARTIFACT: u64 = 300 * 1024 * 1024;
// The macOS and Linux artifacts hold two installers each, the Windows one a single one.
const MOST_FILES_IN_AN_ARTIFACT: usize = 2;
// Runners' clocks differ a little.
const CLOCK_SLACK_SECONDS: u64 = 60 * 60;

struct Publication {
    repository: String,
    release: String,
    out: std::path::PathBuf,
    previous: Option<DevList>,
    published_files: Vec<String>,
}

pub(crate) fn collect(out: &Path) -> Result<(), PublishError> {
    let repository = std::env::var("GITHUB_REPOSITORY").map_err(|_| PublishError::NoRepository)?;
    let release = release_of_this_run()?;
    let previous = published_list()?;
    let published_files = match &previous {
        Some(list) => published_files(&repository, &list.release)?,
        None => Vec::new(),
    };
    let publication = Publication {
        release,
        previous,
        published_files,
        repository,
        out: out.to_owned(),
    };
    let list = publication.list_the_open_builds()?;
    write_list(out, &list)?;
    report(&list, publication.has_changed(&list))
}

impl Publication {
    fn list_the_open_builds(&self) -> Result<DevList, PublishError> {
        let pulls = github::open_pull_requests(&self.repository)?;
        let pulls = github::own_pull_requests(&self.repository, pulls);
        let main = self.build_of(DevSource::Main, None)?;
        let mut listed = Vec::new();
        for pull in &pulls {
            listed.push(self.list_pull_request(pull)?);
        }
        let release = self.release.clone();
        Ok(DevList::new(seconds_now(), release, main, listed))
    }

    fn list_pull_request(&self, pull: &PullRequest) -> Result<DevPullRequest, PublishError> {
        let source = DevSource::PullRequest(pull.number);
        Ok(DevPullRequest {
            number: pull.number,
            title: plain_title(&pull.title),
            build: self.build_of(source, Some(pull.head_commit()))?,
        })
    }

    fn build_of(
        &self,
        source: DevSource,
        head_commit: Option<&str>,
    ) -> Result<Option<DevBuild>, PublishError> {
        let runs = github::package_runs(&self.repository, head_commit)?;
        let Some(run) = github::package_run_of(&self.repository, source, head_commit, &runs) else {
            return Ok(None);
        };
        if let Some(published) = self.published_build(source, &run.head_sha, run.id) {
            return Ok(Some(published));
        }
        match self.download_build(source, &run.head_sha, run.id) {
            Ok(build) => Ok(build),
            // One head's bad files leave that head out, not everyone's updates.
            Err(problem) if problem.is_of_one_build() => {
                println!("::warning::{source} is left out: {problem}");
                Ok(None)
            }
            Err(failure) => Err(failure),
        }
    }

    fn published_build(&self, source: DevSource, commit: &str, run: u64) -> Option<DevBuild> {
        let build = self.previous.as_ref()?.build_of(source)?;
        let is_still_there =
            (build.files.iter()).all(|file| self.published_files.contains(&file.name));
        (build.commit == commit && build.run == run && is_still_there).then(|| build.clone())
    }

    fn download_build(
        &self,
        source: DevSource,
        commit: &str,
        run: u64,
    ) -> Result<Option<DevBuild>, PublishError> {
        let artifacts = github::artifacts_of(&self.repository, run)?;
        let Some(artifacts) = the_installer_artifacts(&artifacts) else {
            return Ok(None);
        };
        let downloads = tempfile::tempdir().map_err(PublishError::file(&self.out))?;
        for artifact in artifacts {
            let zip = downloads.path().join(format!("{}.zip", artifact.id));
            github::download_artifact(&self.repository, artifact.id, &zip)?;
            unzip_the_installers(&zip, &downloads.path().join(&artifact.name))?;
            std::fs::remove_file(&zip).map_err(PublishError::file(&zip))?;
        }
        let installers = installers_in(downloads.path())?;
        if !are_one_of_each(&installers) {
            return Err(PublishError::NotOneOfEach);
        }
        let identity = identity_of(&installers, source, commit)?;
        // Such a build would take every list to be older than itself, and stay.
        if identity.built > seconds_now() + CLOCK_SLACK_SECONDS {
            return Err(PublishError::BuiltInTheFuture);
        }
        take_into_the_list(&self.out, &identity, run, &installers).map(Some)
    }

    fn has_changed(&self, list: &DevList) -> bool {
        (self.previous.as_ref()).is_none_or(|previous| {
            previous.main != list.main || previous.pull_requests != list.pull_requests
        })
    }
}

// All three, each still there and of a size an installer could be.
fn the_installer_artifacts(artifacts: &[Artifact]) -> Option<Vec<&Artifact>> {
    ARTIFACT_NAMES
        .iter()
        .map(|&name| {
            artifacts.iter().find(|artifact| {
                artifact.name == name
                    && !artifact.expired
                    && artifact.size_in_bytes <= LARGEST_ARTIFACT
            })
        })
        .collect()
}

// Takes only files with an installer's name, each cut off where no installer would reach.
fn unzip_the_installers(zip: &Path, into: &Path) -> Result<(), PublishError> {
    std::fs::create_dir_all(into).map_err(PublishError::file(into))?;
    let failed = |reason: String| PublishError::Command {
        program: "unzip",
        reason,
    };
    let names = (Command::new("unzip").arg("-Z1").arg(zip).output())
        .map_err(|error| failed(error.to_string()))?;
    let names = String::from_utf8_lossy(&names.stdout);
    for (position, name) in names.lines().enumerate() {
        if position >= MOST_FILES_IN_AN_ARTIFACT || Format::of(name).is_none() {
            return Err(PublishError::UnknownInstaller(name.into()));
        }
        let path = into.join(name);
        let mut file = std::fs::File::create(&path).map_err(PublishError::file(&path))?;
        let mut unzip = (Command::new("unzip").arg("-p").arg(zip).arg(name))
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| failed(error.to_string()))?;
        let contents = unzip.stdout.take().expect("the output is piped");
        let size = std::io::copy(&mut contents.take(LARGEST_DEV_FILE + 1), &mut file)
            .map_err(PublishError::file(&path))?;
        let status = unzip.wait().map_err(|error| failed(error.to_string()))?;
        if size > LARGEST_DEV_FILE {
            return Err(PublishError::TooLarge {
                name: name.to_owned(),
                limit: LARGEST_DEV_FILE,
            });
        }
        if !status.success() {
            let program = "unzip";
            return Err(PublishError::Unreadable { program, status });
        }
    }
    Ok(())
}

fn release_of_this_run() -> Result<String, PublishError> {
    let number = |variable| {
        (std::env::var(variable).ok())
            .and_then(|value| value.parse().ok())
            .ok_or(PublishError::NoRunNumber)
    };
    Ok(dev_release_tag(
        number("GITHUB_RUN_NUMBER")?,
        number("GITHUB_RUN_ATTEMPT")?,
    ))
}

// The list PhotoRig Dev reads, from where it reads it. Anything but there being none stops the run:
// without it, builds whose artifacts have expired would be dropped.
fn published_list() -> Result<Option<DevList>, PublishError> {
    let (address, key) =
        dev_address_and_key(Channel::Dev).expect("PhotoRig Dev has an address and a key");
    let feed = UpdateFeed::new(address, key).expect("the built-in Dev key is a valid public key");
    match fetch_dev_list(&feed) {
        Ok(list) => Ok(Some(list)),
        Err(UpdateError::NoDevBuilds) => Ok(None),
        Err(error @ (UpdateError::ListSignatureMismatch | UpdateError::UnreadableDevList)) => {
            println!("::warning::The published list is replaced: {error}");
            Ok(None)
        }
        Err(failure) => Err(PublishError::PublishedList(failure)),
    }
}

// Every release is listed, so that its being gone is an empty answer, not a failure.
fn published_files(repository: &str, release: &str) -> Result<Vec<String>, PublishError> {
    let names_of_its_files = format!(r#".[] | select(.tag_name == "{release}") | .assets[].name"#);
    let listed = github::run_gh(
        Command::new("gh")
            .args(["api", "--paginate", &format!("repos/{repository}/releases")])
            .args(["--jq", &names_of_its_files])
            .stdout(Stdio::piped()),
    )?;
    Ok((String::from_utf8_lossy(&listed).lines())
        .map(str::to_owned)
        .collect())
}

// The run's summary, and whether the jobs that sign and publish have anything to do.
fn report(list: &DevList, changed: bool) -> Result<(), PublishError> {
    let builds = std::iter::once(("main".to_owned(), list.main.as_ref())).chain(
        (list.pull_requests.iter()).map(|pull| {
            let name = format!("#{}", pull.number);
            (name, pull.build.as_ref())
        }),
    );
    for (name, build) in builds {
        match build {
            Some(build) => println!("{name}: {} from run {}", build.commit, build.run),
            None => println!("{name}: no build"),
        }
    }
    println!("changed: {changed}");
    let Some(output) = std::env::var_os("GITHUB_OUTPUT") else {
        return Ok(());
    };
    let output = std::path::PathBuf::from(output);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&output)
        .and_then(|mut file| {
            std::io::Write::write_all(&mut file, format!("changed={changed}\n").as_bytes())
        })
        .map_err(PublishError::file(&output))
}
