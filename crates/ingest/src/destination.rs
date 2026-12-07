use std::borrow::Cow;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::SystemTime;

use xxhash_rust::xxh3::Xxh3Default;

use crate::IngestError;
use crate::claim::StemState;
use crate::listing::RAW_EXTENSIONS;

const HASHING_CHUNK_BYTES: usize = 4 << 20;
pub(crate) const SIDECAR_EXTENSION: &str = "xmp";
const COMPANION_EXTENSIONS: &[&str] = &["xmp", "jpg", "jpeg", "wav"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Content {
    pub(crate) length: u64,
    pub(crate) hash: u64,
}

#[derive(Debug)]
pub(crate) struct OutputFile<'a> {
    pub(crate) extension: String,
    pub(crate) bytes: Cow<'a, [u8]>,
    pub(crate) hash: u64,
    pub(crate) modified: SystemTime,
}

impl OutputFile<'_> {
    fn content(&self) -> Content {
        Content {
            length: self.bytes.len() as u64,
            hash: self.hash,
        }
    }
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
            match inspect_path(
                &file_path(&directory, stem, &output.extension),
                output.content(),
            )? {
                StemState::Vacant => {}
                StemState::HoldsSameContent => found_same_content = true,
                StemState::Occupied => return Ok(StemState::Occupied),
            }
        }
    }
    let state = match (found_same_content, found_related_file) {
        (true, _) => StemState::HoldsSameContent,
        (false, true) => StemState::Occupied,
        (false, false) => StemState::Vacant,
    };
    Ok(state)
}

pub(crate) fn inspect_file_name(
    roots: &[PathBuf],
    folder: &Path,
    stem: &str,
    extension: &str,
    content: Content,
) -> Result<StemState, IngestError> {
    let mut state = StemState::Vacant;
    for root in roots {
        let path = file_path(&root.join(folder), stem, extension);
        match inspect_path(&path, content)? {
            StemState::Vacant => {}
            StemState::HoldsSameContent => state = StemState::HoldsSameContent,
            StemState::Occupied => return Ok(StemState::Occupied),
        }
    }
    Ok(state)
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct WritePhases {
    pub(crate) write: std::time::Duration,
    pub(crate) durability: std::time::Duration,
    pub(crate) verify: std::time::Duration,
}

impl std::ops::AddAssign for WritePhases {
    fn add_assign(&mut self, other: Self) {
        self.write += other.write;
        self.durability += other.durability;
        self.verify += other.verify;
    }
}

pub(crate) fn publish_missing_files(
    roots: &[PathBuf],
    folder: &Path,
    stem: &str,
    outputs: &[OutputFile],
    sidecar: Option<&OutputFile>,
    verify: bool,
) -> Result<WritePhases, IngestError> {
    on_each_in_parallel(roots, |root| {
        let directory = root.join(folder);
        let mut phases = WritePhases::default();
        create_directory(&directory)?;
        for output in outputs {
            let path = file_path(&directory, stem, &output.extension);
            publish_unless_present(&path, output, verify, &mut phases)?;
        }
        if let Some(sidecar) = sidecar {
            let path = file_path(&directory, stem, &sidecar.extension);
            publish_unless_present(&path, sidecar, verify, &mut phases)?;
        }
        let sync_started = std::time::Instant::now();
        sync_directory(&directory)?;
        phases.durability += sync_started.elapsed();
        Ok(phases)
    })
}

pub(crate) fn file_path(directory: &Path, stem: &str, extension: &str) -> PathBuf {
    match extension {
        "" => directory.join(stem),
        extension => directory.join(format!("{stem}.{extension}")),
    }
}

pub(crate) struct PartFiles {
    parts: Vec<(PathBuf, File)>,
}

impl PartFiles {
    pub(crate) fn create(
        roots: &[PathBuf],
        folder: &Path,
        part_name: &str,
    ) -> Result<Self, IngestError> {
        let mut created = Self { parts: Vec::new() };
        for root in roots {
            let directory = root.join(folder);
            create_directory(&directory)?;
            let part = directory.join(part_name);
            let file = create_fresh_file(&part)?;
            created.parts.push((part, file));
        }
        Ok(created)
    }

    pub(crate) fn append(&mut self, chunk: &[u8]) -> Result<std::time::Duration, IngestError> {
        let write_started = std::time::Instant::now();
        for (part, file) in &mut self.parts {
            file.write_all(chunk).map_err(write_failure(part))?;
        }
        Ok(write_started.elapsed())
    }

    pub(crate) fn make_durable(
        &self,
        modified: SystemTime,
        verify: bool,
        content: Content,
    ) -> Result<WritePhases, IngestError> {
        on_each_in_parallel(&self.parts, |(part, file)| {
            let mut phases = WritePhases::default();
            let durability_started = std::time::Instant::now();
            file.set_modified(modified)
                .and_then(|()| file.sync_all())
                .map_err(write_failure(part))?;
            phases.durability = durability_started.elapsed();
            if verify {
                let verify_started = std::time::Instant::now();
                verify_part_file(part, content.hash)?;
                phases.verify = verify_started.elapsed();
            }
            Ok(phases)
        })
    }

    pub(crate) fn publish_where_missing(
        &self,
        roots: &[PathBuf],
        folder: &Path,
        stem: &str,
        extension: &str,
    ) -> Result<WritePhases, IngestError> {
        let mut phases = WritePhases::default();
        for (root, (part, _)) in roots.iter().zip(&self.parts) {
            let directory = root.join(folder);
            let final_path = file_path(&directory, stem, extension);
            let write_started = std::time::Instant::now();
            if !exists(&final_path)? {
                rename_without_clobbering(part, &final_path)?;
            }
            phases.write += write_started.elapsed();
            let durability_started = std::time::Instant::now();
            sync_directory(&directory)?;
            phases.durability += durability_started.elapsed();
        }
        Ok(phases)
    }
}

impl Drop for PartFiles {
    fn drop(&mut self) {
        for (part, _) in &self.parts {
            let _ = fs::remove_file(part);
        }
    }
}

fn on_each_in_parallel<T: Sync, R: Default + std::ops::AddAssign<R> + Send>(
    items: &[T],
    step: impl Fn(&T) -> Result<R, IngestError> + Sync,
) -> Result<R, IngestError> {
    if let [only] = items {
        return step(only);
    }
    thread::scope(|scope| {
        let step = &step;
        let workers: Vec<_> = items
            .iter()
            .map(|item| scope.spawn(move || step(item)))
            .collect();
        let mut total = R::default();
        for worker in workers {
            total += worker.join().expect("destination writers never panic")?;
        }
        Ok(total)
    })
}

fn has_related_file(directory: &Path, stem: &str) -> Result<bool, IngestError> {
    for extension in RAW_EXTENSIONS.iter().chain(COMPANION_EXTENSIONS) {
        for spelling in [extension.to_string(), extension.to_ascii_uppercase()] {
            if exists(&file_path(directory, stem, &spelling))? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn inspect_path(path: &Path, content: Content) -> Result<StemState, IngestError> {
    if !exists(path)? {
        return Ok(StemState::Vacant);
    }
    let length = fs::metadata(path).map_err(write_failure(path))?.len();
    if length != content.length {
        return Ok(StemState::Occupied);
    }
    let hash = File::open(path)
        .and_then(hash_to_end)
        .map_err(write_failure(path))?;
    Ok(match hash == content.hash {
        true => StemState::HoldsSameContent,
        false => StemState::Occupied,
    })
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
    phases: &mut WritePhases,
) -> Result<(), IngestError> {
    let part = part_path(final_path);
    if exists(final_path)? {
        return remove_stale_part(&part);
    }
    let published = write_verify_and_rename(&part, final_path, output, verify, phases);
    if published.is_err() {
        let _ = fs::remove_file(&part);
    }
    published
}

fn write_verify_and_rename(
    part: &Path,
    final_path: &Path,
    output: &OutputFile,
    verify: bool,
    phases: &mut WritePhases,
) -> Result<(), IngestError> {
    let write_started = std::time::Instant::now();
    let mut file = create_fresh_file(part)?;
    file.write_all(&output.bytes)
        .and_then(|()| file.set_modified(output.modified))
        .map_err(write_failure(part))?;
    phases.write += write_started.elapsed();

    let durability_started = std::time::Instant::now();
    file.sync_all().map_err(write_failure(part))?;
    phases.durability += durability_started.elapsed();

    if verify {
        let verify_started = std::time::Instant::now();
        verify_part_file(part, output.hash)?;
        phases.verify += verify_started.elapsed();
    }

    let rename_started = std::time::Instant::now();
    let renamed = rename_without_clobbering(part, final_path);
    phases.write += rename_started.elapsed();
    renamed
}

fn remove_stale_part(part: &Path) -> Result<(), IngestError> {
    match fs::remove_file(part) {
        Err(failure) if failure.kind() != io::ErrorKind::NotFound => {
            Err(write_failure(part)(failure))
        }
        _ => Ok(()),
    }
}

fn create_fresh_file(part: &Path) -> Result<File, IngestError> {
    // Removed rather than truncated: a leftover part may be a hard link to a published file.
    remove_stale_part(part)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(part)
        .map_err(write_failure(part))
}

fn verify_part_file(part: &Path, written_hash: u64) -> Result<(), IngestError> {
    let read_back_hash = File::open(part)
        .and_then(|file| {
            evict_from_page_cache(&file)?;
            hash_to_end(file)
        })
        .map_err(write_failure(part))?;
    if read_back_hash != written_hash {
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
        assert_eq!(state_after_writing("shot.WAV", b"old"), StemState::Occupied);
    }

    #[test]
    fn a_raw_file_of_any_supported_format_claims_its_stem() {
        for raw_name in [
            "shot.ARW", "shot.cr2", "shot.CR3", "shot.PEF", "shot.srw", "shot.RW2",
        ] {
            assert_eq!(
                state_after_writing(raw_name, b"old"),
                StemState::Occupied,
                "{raw_name}"
            );
        }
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

    #[test]
    fn abandoned_part_files_are_removed_from_every_destination() {
        let root = tempfile::tempdir().unwrap();
        let roots = [root.path().join("primary"), root.path().join("backup")];

        let mut parts = PartFiles::create(&roots, Path::new("day"), "clip.MOV.part").unwrap();
        parts.append(b"half a clip").unwrap();
        drop(parts);

        for destination in roots {
            assert_eq!(fs::read_dir(destination.join("day")).unwrap().count(), 0);
        }
    }
}
