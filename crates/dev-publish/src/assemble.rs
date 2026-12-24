use std::io::Read;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use photorig_update::{
    DevBuild, DevFile, DevIdentity, DevList, DevSource, LARGEST_DEV_FILE, dev_release_tag,
};
use sha2::{Digest, Sha256};

use crate::collect::{FILES_FOLDER, LIST_FILE};
use crate::error::PublishError;
use crate::installers::{Installer, installers_in};

const SHORT_COMMIT_DIGITS: usize = 7;

/// A list of one build made here, which the update test signs and serves from a folder named after
/// the release.
pub(crate) fn write_list_of_one_build(
    out: &Path,
    identity: &DevIdentity,
    installers: &Path,
) -> Result<(), PublishError> {
    let files = installers_in(installers)?;
    let build = take_into_the_list(out, identity, 1, &files)?;
    let main = (identity.source == DevSource::Main).then_some(build);
    let release = dev_release_tag(0, 1);
    write_list(out, &DevList::new(seconds_now(), release, main, Vec::new()))
}

/// Copies the installers to `<out>/files` under names that say which build they are, and lists
/// them. The signatures are filled in by the job that has the key.
pub(crate) fn take_into_the_list(
    out: &Path,
    identity: &DevIdentity,
    run: u64,
    installers: &[Installer],
) -> Result<DevBuild, PublishError> {
    let folder = out.join(FILES_FOLDER);
    std::fs::create_dir_all(&folder).map_err(PublishError::file(&folder))?;
    let commit = identity.commit.get(..SHORT_COMMIT_DIGITS);
    let start = format!(
        "photorig-dev-{}-{}-{run}",
        identity.source,
        commit.unwrap_or(&identity.commit)
    );
    let mut files = Vec::new();
    for installer in installers {
        let name = format!("{start}-{}", installer.format.file_name_end());
        let taken = folder.join(&name);
        std::fs::copy(&installer.path, &taken).map_err(PublishError::file(&installer.path))?;
        let (size, sha256) = size_and_sha256_of(&taken)?;
        files.push(DevFile {
            format: installer.format.name_in_list().to_owned(),
            name,
            size,
            sha256,
            signature: String::new(),
        });
    }
    files.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(DevBuild {
        commit: identity.commit.clone(),
        built: identity.built,
        run,
        files,
    })
}

pub(crate) fn write_list(out: &Path, list: &DevList) -> Result<(), PublishError> {
    std::fs::create_dir_all(out).map_err(PublishError::file(out))?;
    let path = out.join(LIST_FILE);
    std::fs::write(&path, serde_json::to_vec(list)?).map_err(PublishError::file(&path))
}

pub(crate) fn seconds_now() -> u64 {
    (SystemTime::now().duration_since(UNIX_EPOCH)).map_or(0, |since_1970| since_1970.as_secs())
}

fn size_and_sha256_of(path: &Path) -> Result<(u64, String), PublishError> {
    let file = std::fs::File::open(path).map_err(PublishError::file(path))?;
    let mut contents = Vec::new();
    file.take(LARGEST_DEV_FILE + 1)
        .read_to_end(&mut contents)
        .map_err(PublishError::file(path))?;
    let size = contents.len() as u64;
    if size > LARGEST_DEV_FILE {
        return Err(PublishError::TooLarge {
            name: path.display().to_string(),
            limit: LARGEST_DEV_FILE,
        });
    }
    let sha256 = Sha256::digest(&contents)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((size, sha256))
}
