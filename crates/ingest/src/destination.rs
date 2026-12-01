use std::borrow::Cow;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use xxhash_rust::xxh3::Xxh3Default;

use crate::IngestError;

const HASHING_CHUNK_BYTES: usize = 1 << 20;
const SIDECAR_EXTENSION: &str = "xmp";
const EXTENSIONS_THAT_BIND_TO_A_STEM: &[&str] =
    &["xmp", "XMP", "NEF", "nef", "JPG", "jpg", "JPEG", "jpeg"];

#[derive(Debug)]
pub(crate) struct OutputFile<'a> {
    pub(crate) extension: String,
    pub(crate) bytes: Cow<'a, [u8]>,
    pub(crate) hash: u64,
    pub(crate) modified: SystemTime,
}

#[derive(Debug, Default)]
pub(crate) struct ReservedStems(Mutex<HashSet<String>>);

impl ReservedStems {
    pub(crate) fn try_reserve(&self, stem_key: &str) -> bool {
        self.stems().insert(stem_key.to_owned())
    }

    pub(crate) fn release(&self, stem_key: &str) {
        self.stems().remove(stem_key);
    }

    fn stems(&self) -> MutexGuard<'_, HashSet<String>> {
        self.0
            .lock()
            .expect("no thread panics while holding the reserved stems")
    }
}

pub(crate) fn stem_key(primary_root: &Path, folder: &Path, stem: &str) -> String {
    // Lowercased because exFAT, NTFS and APFS treat names differing only in case as one.
    primary_root
        .join(folder)
        .join(stem)
        .to_string_lossy()
        .to_lowercase()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StemState {
    Vacant,
    HoldsSameContent,
    Occupied,
}

pub(crate) fn inspect_stem(
    roots: &[PathBuf],
    folder: &Path,
    stem: &str,
    outputs: &[OutputFile],
) -> Result<StemState, IngestError> {
    let mut found_same_content = false;
    let mut found_related_file = false;
    for root in roots {
        let directory = root.join(folder);
        found_related_file |= has_related_file(&directory, stem)?;
        for output in outputs {
            let path = file_path(&directory, stem, &output.extension);
            if !exists(&path)? {
                continue;
            }
            if !has_content(&path, output)? {
                return Ok(StemState::Occupied);
            }
            found_same_content = true;
        }
    }
    let state = match (found_same_content, found_related_file) {
        (true, _) => StemState::HoldsSameContent,
        (false, true) => StemState::Occupied,
        (false, false) => StemState::Vacant,
    };
    Ok(state)
}

fn has_related_file(directory: &Path, stem: &str) -> Result<bool, IngestError> {
    for extension in EXTENSIONS_THAT_BIND_TO_A_STEM {
        if exists(&file_path(directory, stem, extension))? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn publish_missing_files(
    roots: &[PathBuf],
    folder: &Path,
    stem: &str,
    outputs: &[OutputFile],
    sidecar: Option<&OutputFile>,
    verify: bool,
) -> Result<(), IngestError> {
    for root in roots {
        let directory = root.join(folder);
        create_directory(&directory)?;
        for output in outputs {
            let path = file_path(&directory, stem, &output.extension);
            publish_unless_present(&path, output, verify)?;
        }
        if let Some(sidecar) = sidecar {
            publish_unless_present(&sidecar_path(&directory, stem), sidecar, verify)?;
        }
        sync_directory(&directory)?;
    }
    Ok(())
}

pub(crate) fn file_path(directory: &Path, stem: &str, extension: &str) -> PathBuf {
    directory.join(format!("{stem}.{extension}"))
}

fn sidecar_path(directory: &Path, stem: &str) -> PathBuf {
    file_path(directory, stem, SIDECAR_EXTENSION)
}

fn part_path(final_path: &Path) -> PathBuf {
    let mut name = OsString::from(final_path);
    name.push(".part");
    PathBuf::from(name)
}

fn write_failure(path: &Path) -> impl FnOnce(io::Error) -> IngestError {
    let path = path.to_owned();
    move |source| IngestError::WriteDestination { path, source }
}

fn exists(path: &Path) -> Result<bool, IngestError> {
    path.try_exists().map_err(write_failure(path))
}

fn has_content(path: &Path, output: &OutputFile) -> Result<bool, IngestError> {
    let length = fs::metadata(path).map_err(write_failure(path))?.len();
    if length != output.bytes.len() as u64 {
        return Ok(false);
    }
    let hash = File::open(path)
        .and_then(hash_to_end)
        .map_err(write_failure(path))?;
    Ok(hash == output.hash)
}

fn hash_to_end(mut reader: impl Read) -> io::Result<u64> {
    let mut hasher = Xxh3Default::new();
    let mut chunk = vec![0; HASHING_CHUNK_BYTES];
    loop {
        let read_length = reader.read(&mut chunk)?;
        if read_length == 0 {
            return Ok(hasher.digest());
        }
        hasher.update(&chunk[..read_length]);
    }
}

fn create_directory(directory: &Path) -> Result<(), IngestError> {
    fs::create_dir_all(directory).map_err(write_failure(directory))
}

fn publish_unless_present(
    final_path: &Path,
    output: &OutputFile,
    verify: bool,
) -> Result<(), IngestError> {
    let part = part_path(final_path);
    remove_stale_part(&part)?;
    if exists(final_path)? {
        return Ok(());
    }
    let published = write_part_file(&part, output)
        .and_then(|()| match verify {
            true => verify_part_file(&part, output),
            false => Ok(()),
        })
        .and_then(|()| rename_without_clobbering(&part, final_path));
    if published.is_err() {
        let _ = fs::remove_file(&part);
    }
    published
}

fn remove_stale_part(part: &Path) -> Result<(), IngestError> {
    match fs::remove_file(part) {
        Err(failure) if failure.kind() != io::ErrorKind::NotFound => {
            Err(write_failure(part)(failure))
        }
        _ => Ok(()),
    }
}

fn write_part_file(part: &Path, output: &OutputFile) -> Result<(), IngestError> {
    let write_and_sync = || {
        let mut file = OpenOptions::new().write(true).create_new(true).open(part)?;
        file.write_all(&output.bytes)?;
        file.set_modified(output.modified)?;
        file.sync_all()
    };
    write_and_sync().map_err(write_failure(part))
}

fn verify_part_file(part: &Path, output: &OutputFile) -> Result<(), IngestError> {
    let read_back_hash = File::open(part)
        .and_then(|file| {
            evict_from_page_cache(&file)?;
            hash_to_end(file)
        })
        .map_err(write_failure(part))?;
    if read_back_hash != output.hash {
        return Err(IngestError::VerificationFailed(part.to_owned()));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn evict_from_page_cache(file: &File) -> io::Result<()> {
    // Without this the read-back is served from RAM and says nothing about the disk.
    rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed)?;
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn evict_from_page_cache(_file: &File) -> io::Result<()> {
    Ok(())
}

fn rename_without_clobbering(part: &Path, final_path: &Path) -> Result<(), IngestError> {
    let name_taken = || IngestError::NameTakenMeanwhile(final_path.to_owned());
    match fs::hard_link(part, final_path) {
        Ok(()) => fs::remove_file(part).map_err(write_failure(part)),
        Err(failure) if failure.kind() == io::ErrorKind::AlreadyExists => Err(name_taken()),
        // exFAT and some network shares have no hard links.
        Err(_) if exists(final_path)? => Err(name_taken()),
        Err(_) => fs::rename(part, final_path).map_err(write_failure(final_path)),
    }
}

#[cfg(unix)]
fn sync_directory(directory: &Path) -> Result<(), IngestError> {
    File::open(directory)
        .and_then(|opened| opened.sync_all())
        .map_err(write_failure(directory))
}

#[cfg(not(unix))]
fn sync_directory(_directory: &Path) -> Result<(), IngestError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use xxhash_rust::xxh3::xxh3_64;

    use super::*;

    fn output(content: &'static [u8]) -> OutputFile<'static> {
        OutputFile {
            extension: "NEF".to_owned(),
            bytes: Cow::Borrowed(content),
            hash: xxh3_64(content),
            modified: SystemTime::UNIX_EPOCH,
        }
    }

    fn state_after_writing(existing_name: &str, content: &[u8]) -> StemState {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(existing_name), content).unwrap();
        let roots = [root.path().to_owned()];
        inspect_stem(&roots, Path::new(""), "shot", &[output(b"new")]).unwrap()
    }

    #[test]
    fn tells_vacant_same_and_occupied_stems_apart() {
        assert_eq!(state_after_writing("other.NEF", b"old"), StemState::Vacant);
        assert_eq!(
            state_after_writing("shot.NEF", b"new"),
            StemState::HoldsSameContent
        );
        assert_eq!(state_after_writing("shot.NEF", b"old"), StemState::Occupied);
        assert_eq!(state_after_writing("shot.xmp", b"old"), StemState::Occupied);
        assert_eq!(state_after_writing("shot.JPG", b"old"), StemState::Occupied);
    }

    #[test]
    fn publishing_replaces_a_leftover_part_and_never_an_existing_file() {
        let root = tempfile::tempdir().unwrap();
        let roots = [root.path().to_owned()];
        fs::write(root.path().join("shot.NEF.part"), b"half").unwrap();

        publish_missing_files(&roots, Path::new(""), "shot", &[output(b"new")], None, true)
            .unwrap();
        publish_missing_files(&roots, Path::new(""), "shot", &[output(b"two")], None, true)
            .unwrap();

        assert_eq!(fs::read(root.path().join("shot.NEF")).unwrap(), b"new");
        assert!(!root.path().join("shot.NEF.part").exists());
    }
}
