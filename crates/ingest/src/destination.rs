use std::borrow::Cow;
use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::SystemTime;

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
use xxhash_rust::xxh3::Xxh3Default;

use crate::IngestError;
use crate::claim::StemState;
use crate::delete_pending::{ProbeFailure, inspect_name};
use crate::listing::RAW_EXTENSIONS;
use crate::name_probe::{length_of, open_for_reading};
use crate::no_replace_rename::rename_without_replacing;
use crate::read_back::{CacheBypass, Verification, verify_part_file};

pub(crate) const HASHING_CHUNK_BYTES: usize = 4 << 20;
pub(crate) const SIDECAR_EXTENSION: &str = "xmp";
const COMPANION_EXTENSIONS: &[&str] = &["xmp", "jpg", "jpeg", "wav"];
const PART_SUFFIX: &str = ".part";

static NEXT_PART_NUMBER: AtomicU64 = AtomicU64::new(0);
static FOLDERS_SWEPT_FOR_ABANDONED_PARTS: LazyLock<Mutex<HashSet<PathBuf>>> =
    LazyLock::new(Mutex::default);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Publication {
    Created,
    AlreadyThere,
}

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
    pub(crate) is_generated: bool,
    pub(crate) yields_to_existing: bool,
}

impl OutputFile<'_> {
    fn content(&self) -> Content {
        Content {
            length: self.bytes.len() as u64,
            hash: self.hash,
        }
    }
}

pub(crate) struct Target<'a, 'b> {
    pub(crate) root: &'a Path,
    pub(crate) outputs: Vec<&'a OutputFile<'b>>,
}

pub(crate) fn inspect_stem(
    targets: &[Target],
    folder: &Path,
    stem: &str,
    related_files_are_own: bool,
    own_sidecar_extension: Option<&str>,
) -> Result<StemState, IngestError> {
    let mut found_same_content = false;
    let mut found_related_file = false;
    for target in targets {
        let directory = target.root.join(folder);
        found_related_file |=
            !related_files_are_own && has_related_file(&directory, stem, own_sidecar_extension)?;
        for output in target.outputs.iter().filter(|output| !output.is_generated) {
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

// Occupied where a raw or a file that goes with a photo already has the stem.
pub(crate) fn inspect_related_files(
    roots: &[PathBuf],
    folder: &Path,
    stem: &str,
    own_sidecar_extension: Option<&str>,
) -> Result<StemState, IngestError> {
    for root in roots {
        if has_related_file(&root.join(folder), stem, own_sidecar_extension)? {
            return Ok(StemState::Occupied);
        }
    }
    Ok(StemState::Vacant)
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

#[derive(Debug, Clone, Default)]
pub(crate) struct WritePhases {
    pub(crate) write: std::time::Duration,
    pub(crate) durability: std::time::Duration,
    pub(crate) verify: std::time::Duration,
    // By extension, so that a file and its copy in the backup count once.
    extensions_verified_from_cache: BTreeSet<String>,
}

impl WritePhases {
    pub(crate) fn files_verified_from_cache(&self) -> u32 {
        self.extensions_verified_from_cache.len() as u32
    }
}

impl std::ops::AddAssign for WritePhases {
    fn add_assign(&mut self, other: Self) {
        self.write += other.write;
        self.durability += other.durability;
        self.verify += other.verify;
        self.extensions_verified_from_cache
            .extend(other.extensions_verified_from_cache);
    }
}

pub(crate) fn publish_missing_files(
    targets: &[Target],
    folder: &Path,
    stem: &str,
    verification: Verification,
) -> Result<WritePhases, IngestError> {
    let created = Mutex::new(Vec::new());
    let published = on_each_in_parallel(targets, |target| {
        let directory = target.root.join(folder);
        prepare_directory(&directory)?;
        publish_outputs_into(&directory, stem, &target.outputs, verification, &created)
    });
    if published.is_err() {
        remove_files_created_here(&created);
    }
    published
}

fn publish_outputs_into(
    directory: &Path,
    stem: &str,
    outputs: &[&OutputFile],
    verification: Verification,
    created: &Mutex<Vec<PathBuf>>,
) -> Result<WritePhases, IngestError> {
    let mut phases = WritePhases::default();
    for output in outputs {
        let path = file_path(directory, stem, &output.extension);
        if publish_unless_present(&path, output, verification, &mut phases)? == Publication::Created
        {
            lock_created(created).push(path);
        }
    }
    let sync_started = std::time::Instant::now();
    sync_directory(directory)?;
    phases.durability += sync_started.elapsed();
    Ok(phases)
}

fn lock_created(created: &Mutex<Vec<PathBuf>>) -> MutexGuard<'_, Vec<PathBuf>> {
    created
        .lock()
        .expect("no thread panics while holding the created files")
}

fn remove_files_created_here(created: &Mutex<Vec<PathBuf>>) {
    for path in lock_created(created).iter() {
        let _ = fs::remove_file(path);
    }
}

pub(crate) fn names_in_directory(directory: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_lowercase())
        .collect()
}

pub(crate) fn stem_is_taken_among(
    lowercase_names: &[String],
    stem: &str,
    extension: &str,
    is_photo: bool,
) -> bool {
    let is_present = |candidate_extension: &str| {
        lowercase_names.contains(&lowercase_file_name(stem, candidate_extension))
    };
    let has_related_file = || {
        RAW_EXTENSIONS
            .iter()
            .chain(COMPANION_EXTENSIONS)
            .any(|related_extension| is_present(related_extension))
    };
    is_present(extension) || (is_photo && has_related_file())
}

fn lowercase_file_name(stem: &str, extension: &str) -> String {
    file_path(
        Path::new(""),
        &stem.to_lowercase(),
        &extension.to_lowercase(),
    )
    .to_string_lossy()
    .into_owned()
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
        final_file_name: &str,
    ) -> Result<Self, IngestError> {
        let mut created = Self { parts: Vec::new() };
        for root in roots {
            let directory = root.join(folder);
            prepare_directory(&directory)?;
            let part = directory.join(unique_part_name(final_file_name));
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
        verification: Verification,
        content: Content,
    ) -> Result<WritePhases, IngestError> {
        on_each_in_parallel(&self.parts, |(part, file)| {
            let mut phases = WritePhases::default();
            let durability_started = std::time::Instant::now();
            file.set_modified(modified)
                .and_then(|()| file.sync_all())
                .map_err(write_failure(part))?;
            phases.durability = durability_started.elapsed();
            if verify_written_part(verification, part, content.hash, &mut phases)?
                == CacheBypass::Refused
            {
                // Every part is the same file.
                phases.extensions_verified_from_cache.insert(String::new());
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
        content: Content,
    ) -> Result<WritePhases, IngestError> {
        let mut phases = WritePhases::default();
        let final_paths: Vec<PathBuf> = roots
            .iter()
            .map(|root| file_path(&root.join(folder), stem, extension))
            .collect();
        let still_to_publish_in_each_root = final_paths
            .iter()
            .map(|final_path| is_still_to_publish(final_path, content))
            .collect::<Result<Vec<bool>, IngestError>>()?;
        for ((final_path, (part, _)), still_to_publish) in final_paths
            .iter()
            .zip(&self.parts)
            .zip(still_to_publish_in_each_root)
        {
            let write_started = std::time::Instant::now();
            if still_to_publish {
                rename_without_clobbering(part, final_path)?;
            }
            phases.write += write_started.elapsed();
            let directory = final_path.parent().expect("a final path has a folder");
            let durability_started = std::time::Instant::now();
            sync_directory(directory)?;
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

fn has_related_file(
    directory: &Path,
    stem: &str,
    own_sidecar_extension: Option<&str>,
) -> Result<bool, IngestError> {
    let related = RAW_EXTENSIONS.iter().chain(COMPANION_EXTENSIONS);
    for extension in related.copied().chain(own_sidecar_extension) {
        for spelling in [extension.to_string(), extension.to_ascii_uppercase()] {
            if exists(&file_path(directory, stem, &spelling))? {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn inspect_path(path: &Path, content: Content) -> Result<StemState, IngestError> {
    inspect_name(path, || inspect_path_once(path, content))
}

fn inspect_path_once(path: &Path, content: Content) -> Result<StemState, ProbeFailure> {
    let length = match length_of(path) {
        Ok(length) => length,
        Err(failure) if failure.is_not_found() => return Ok(StemState::Vacant),
        Err(failure) => return Err(failure),
    };
    if length != content.length {
        return Ok(StemState::Occupied);
    }
    let hash = match open_for_reading(path).and_then(hash_whole_file) {
        Ok(hash) => hash,
        Err(failure) if failure.is_not_found() => return Ok(StemState::Vacant),
        Err(failure) => return Err(failure),
    };
    Ok(match hash == content.hash {
        true => StemState::HoldsSameContent,
        false => StemState::Occupied,
    })
}

fn hash_whole_file(file: File) -> Result<u64, ProbeFailure> {
    hash_to_end(file).map_err(ProbeFailure::without_status)
}

fn is_still_to_publish(final_path: &Path, content: Content) -> Result<bool, IngestError> {
    match inspect_path(final_path, content)? {
        StemState::Vacant => Ok(true),
        StemState::HoldsSameContent => Ok(false),
        StemState::Occupied => Err(IngestError::NameTakenMeanwhile(final_path.to_owned())),
    }
}

fn unique_part_name(final_file_name: &str) -> String {
    let process_id = std::process::id();
    let part_number = NEXT_PART_NUMBER.fetch_add(1, Ordering::Relaxed);
    format!("{final_file_name}.{process_id}-{part_number}{PART_SUFFIX}")
}

fn process_that_wrote_part(file_name: &str) -> Option<u32> {
    let writer_and_number = file_name.strip_suffix(PART_SUFFIX)?.rsplit_once('.')?.1;
    let (process_id, part_number) = writer_and_number.split_once('-')?;
    part_number.parse::<u64>().ok()?;
    process_id.parse().ok()
}

fn is_process_running(process_id: u32) -> bool {
    let process = Pid::from_u32(process_id);
    let Ok(mut system) = System::new() else {
        return true;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[process]),
        true,
        ProcessRefreshKind::nothing(),
    );
    system.process(process).is_some()
}

fn is_abandoned_part(file_name: &str) -> bool {
    match process_that_wrote_part(file_name) {
        Some(process_id) => process_id != std::process::id() && !is_process_running(process_id),
        None => false,
    }
}

fn prepare_directory(directory: &Path) -> Result<(), IngestError> {
    create_directory(directory)?;
    if first_visit_to(directory) {
        remove_abandoned_parts(directory);
    }
    Ok(())
}

fn first_visit_to(directory: &Path) -> bool {
    FOLDERS_SWEPT_FOR_ABANDONED_PARTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(directory.to_owned())
}

fn remove_abandoned_parts(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        if is_abandoned_part(&entry.file_name().to_string_lossy()) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn part_left_by_an_older_version(final_path: &Path) -> PathBuf {
    let mut name = OsString::from(final_path);
    name.push(PART_SUFFIX);
    PathBuf::from(name)
}

pub(crate) fn write_failure(path: &Path) -> impl FnOnce(io::Error) -> IngestError {
    let path = path.to_owned();
    move |source| IngestError::WriteDestination { path, source }
}

fn exists(path: &Path) -> Result<bool, IngestError> {
    inspect_name(path, || match length_of(path) {
        Ok(_) => Ok(true),
        Err(failure) if failure.is_not_found() => Ok(false),
        Err(failure) => Err(failure),
    })
}

pub(crate) fn hash_to_end(mut reader: impl Read) -> io::Result<u64> {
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
    verification: Verification,
    phases: &mut WritePhases,
) -> Result<Publication, IngestError> {
    match inspect_path(final_path, output.content())? {
        StemState::HoldsSameContent => return Ok(Publication::AlreadyThere),
        StemState::Occupied if output.yields_to_existing => {
            return Ok(Publication::AlreadyThere);
        }
        StemState::Occupied => {
            return Err(IngestError::NameTakenMeanwhile(final_path.to_owned()));
        }
        StemState::Vacant => {}
    }
    remove_stale_part(&part_left_by_an_older_version(final_path))?;
    let part = unique_part_path(final_path);
    let published = write_verify_and_rename(&part, final_path, output, verification, phases);
    if published.is_err() {
        let _ = fs::remove_file(&part);
    }
    published.map(|()| Publication::Created)
}

fn unique_part_path(final_path: &Path) -> PathBuf {
    let directory = final_path.parent().expect("a final path has a folder");
    let file_name = final_path
        .file_name()
        .expect("a final path has a file name");
    directory.join(unique_part_name(&file_name.to_string_lossy()))
}

fn write_verify_and_rename(
    part: &Path,
    final_path: &Path,
    output: &OutputFile,
    verification: Verification,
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

    let bypass = verify_written_part(verification, part, output.hash, phases)?;
    if bypass == CacheBypass::Refused && !output.is_generated {
        phases
            .extensions_verified_from_cache
            .insert(output.extension.clone());
    }

    let rename_started = std::time::Instant::now();
    let renamed = rename_without_clobbering(part, final_path);
    phases.write += rename_started.elapsed();
    renamed
}

fn verify_written_part(
    verification: Verification,
    part: &Path,
    written_hash: u64,
    phases: &mut WritePhases,
) -> Result<CacheBypass, IngestError> {
    let Verification::ReadBack(open) = verification else {
        return Ok(CacheBypass::Held);
    };
    let verify_started = std::time::Instant::now();
    let bypass = verify_part_file(part, written_hash, open)?;
    phases.verify += verify_started.elapsed();
    Ok(bypass)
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

fn rename_without_clobbering(part: &Path, final_path: &Path) -> Result<(), IngestError> {
    let name_taken = || IngestError::NameTakenMeanwhile(final_path.to_owned());
    match fs::hard_link(part, final_path) {
        Ok(()) => fs::remove_file(part).map_err(write_failure(part)),
        Err(failure) if failure.kind() == io::ErrorKind::AlreadyExists => Err(name_taken()),
        // exFAT and some network shares have no hard links.
        Err(_) => {
            rename_without_replacing(part, final_path).map_err(|failure| match failure.kind() {
                io::ErrorKind::AlreadyExists => name_taken(),
                _ => write_failure(final_path)(failure),
            })
        }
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
    use std::sync::atomic::AtomicBool;

    use xxhash_rust::xxh3::xxh3_64;

    use super::*;
    use crate::read_back::{
        OpenForReadBack, open_bypassing_the_cache_everywhere, open_through_the_cache,
        open_through_the_cache_inside_backup,
    };

    fn output(content: &'static [u8]) -> OutputFile<'static> {
        OutputFile {
            extension: "NEF".to_owned(),
            bytes: Cow::Borrowed(content),
            hash: xxh3_64(content),
            modified: SystemTime::UNIX_EPOCH,
            is_generated: false,
            yields_to_existing: false,
        }
    }

    fn inspect(root: &Path, folder: &Path, output: &OutputFile) -> Result<StemState, IngestError> {
        let targets = [Target {
            root,
            outputs: vec![output],
        }];
        inspect_stem(&targets, folder, "shot", false, None)
    }

    fn publish(
        root: &Path,
        outputs: &[OutputFile],
        verification: Verification,
    ) -> Result<WritePhases, IngestError> {
        let targets = [Target {
            root,
            outputs: outputs.iter().collect(),
        }];
        publish_missing_files(&targets, Path::new(""), "shot", verification)
    }

    fn state_after_writing(existing_name: &str, content: &[u8]) -> StemState {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(existing_name), content).unwrap();
        inspect(root.path(), Path::new(""), &output(b"new")).unwrap()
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
    fn a_name_that_vanishes_while_being_inspected_is_not_a_failure() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("shot.NEF");
        let content = Content {
            length: 3,
            hash: xxh3_64(b"new"),
        };
        let stop = AtomicBool::new(false);
        let failures = thread::scope(|scope| {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    let _ = fs::write(&path, b"old");
                    let _ = fs::remove_file(&path);
                }
            });
            let failures: Vec<IngestError> = (0..20_000)
                .filter_map(|_| inspect_path(&path, content).err())
                .collect();
            stop.store(true, Ordering::Relaxed);
            failures
        });
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_destination_file_is_reported_as_the_real_access_error() {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("day");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("shot.NEF"), b"old").unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
        let can_still_read = fs::metadata(folder.join("shot.NEF")).is_ok();

        let inspected = inspect(root.path(), Path::new("day"), &output(b"new"));

        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        if can_still_read {
            return;
        }
        let Err(IngestError::WriteDestination { path, source }) = inspected else {
            panic!("expected the real access error, got {inspected:?}");
        };
        assert!(path.starts_with(&folder));
        assert_eq!(source.kind(), io::ErrorKind::PermissionDenied);
    }

    #[cfg(windows)]
    #[test]
    fn a_name_being_deleted_for_a_long_time_is_a_free_name_once_it_is_gone() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("shot.NEF");
        fs::write(&path, b"old").unwrap();
        let held = crate::name_probe::windows::mark_for_deletion_while_held_open(&path);
        let content = Content {
            length: 3,
            hash: xxh3_64(b"new"),
        };

        let state = thread::scope(|scope| {
            scope.spawn(move || {
                thread::sleep(std::time::Duration::from_millis(600));
                drop(held);
            });
            inspect_path(&path, content)
        });

        assert_eq!(state.unwrap(), StemState::Vacant);
    }

    #[test]
    fn publishing_replaces_a_leftover_part_and_never_an_existing_file() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("shot.NEF.part"), b"half").unwrap();

        publish_one(root.path(), b"new").unwrap();
        publish_one(root.path(), b"two").unwrap_err();

        assert_eq!(fs::read(root.path().join("shot.NEF")).unwrap(), b"new");
        assert!(!root.path().join("shot.NEF.part").exists());
    }

    #[test]
    fn abandoned_part_files_are_removed_from_every_destination() {
        let root = tempfile::tempdir().unwrap();
        let roots = [root.path().join("primary"), root.path().join("backup")];

        let mut parts = PartFiles::create(&roots, Path::new("day"), "clip.MOV").unwrap();
        parts.append(b"half a clip").unwrap();
        drop(parts);

        for destination in roots {
            assert_eq!(fs::read_dir(destination.join("day")).unwrap().count(), 0);
        }
    }

    fn publish_one(root: &Path, content: &'static [u8]) -> Result<WritePhases, IngestError> {
        publish(root, &[output(content)], Verification::when(true))
    }

    fn publish_one_verified_through_the_cache(root: &Path) -> Result<WritePhases, IngestError> {
        publish(
            root,
            &[output(b"raw")],
            Verification::ReadBack(open_through_the_cache),
        )
    }

    #[test]
    fn a_published_file_read_back_past_the_cache_is_not_counted_as_cached() {
        let root = tempfile::tempdir().unwrap();

        let phases = publish_one(root.path(), b"raw").unwrap();

        assert_eq!(phases.files_verified_from_cache(), 0);
    }

    #[test]
    fn a_published_file_whose_cache_bypass_was_refused_is_counted() {
        let root = tempfile::tempdir().unwrap();

        let phases = publish_one_verified_through_the_cache(root.path()).unwrap();

        assert_eq!(phases.files_verified_from_cache(), 1);
        assert_eq!(names_in(root.path()), ["shot.NEF"]);
    }

    #[test]
    fn a_file_published_without_verification_is_not_counted() {
        let root = tempfile::tempdir().unwrap();

        let phases = publish(root.path(), &[output(b"raw")], Verification::Skipped).unwrap();

        assert_eq!(phases.files_verified_from_cache(), 0);
        assert_eq!(phases.verify, std::time::Duration::ZERO);
    }

    fn names_in(root: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn verified_streamed_copies(open: OpenForReadBack) -> WritePhases {
        let root = tempfile::tempdir().unwrap();
        let roots = [root.path().join("destination"), root.path().join("backup")];
        let mut parts = PartFiles::create(&roots, Path::new(""), "clip.MOV").unwrap();
        parts.append(b"my clip").unwrap();
        let content = Content {
            length: 7,
            hash: xxh3_64(b"my clip"),
        };
        parts
            .make_durable(
                SystemTime::UNIX_EPOCH,
                Verification::ReadBack(open),
                content,
            )
            .unwrap()
    }

    #[test]
    fn a_streamed_file_cached_in_both_copies_is_counted_once() {
        let phases = verified_streamed_copies(open_through_the_cache);

        assert_eq!(phases.files_verified_from_cache(), 1);
    }

    #[test]
    fn a_streamed_file_cached_only_in_its_backup_copy_is_counted_once() {
        let phases = verified_streamed_copies(open_through_the_cache_inside_backup);

        assert_eq!(phases.files_verified_from_cache(), 1);
    }

    #[test]
    fn a_streamed_file_bypassing_the_cache_in_every_copy_is_not_counted() {
        let phases = verified_streamed_copies(open_bypassing_the_cache_everywhere);

        assert_eq!(phases.files_verified_from_cache(), 0);
    }

    #[test]
    fn a_different_file_at_the_final_path_is_not_taken_for_the_shot() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("shot.NEF"), b"someone else's").unwrap();

        let published = publish_one(root.path(), b"new");

        assert!(matches!(published, Err(IngestError::NameTakenMeanwhile(_))));
        assert_eq!(
            fs::read(root.path().join("shot.NEF")).unwrap(),
            b"someone else's"
        );
        assert_eq!(names_in(root.path()), ["shot.NEF"]);
    }

    #[test]
    fn a_file_of_the_same_length_but_other_content_is_not_taken_for_the_shot() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("shot.NEF"), b"old").unwrap();

        let published = publish_one(root.path(), b"new");

        assert!(matches!(published, Err(IngestError::NameTakenMeanwhile(_))));
        assert_eq!(fs::read(root.path().join("shot.NEF")).unwrap(), b"old");
    }

    #[test]
    fn a_file_with_the_same_content_at_the_final_path_counts_as_already_copied() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("shot.NEF"), b"new").unwrap();

        publish_one(root.path(), b"new").unwrap();

        assert_eq!(names_in(root.path()), ["shot.NEF"]);
    }

    #[test]
    fn files_written_before_a_name_clash_are_taken_back() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("shot.JPG"), b"someone else's").unwrap();
        let jpeg = OutputFile {
            extension: "JPG".to_owned(),
            ..output(b"jpeg")
        };

        let published = publish(
            root.path(),
            &[output(b"raw"), jpeg],
            Verification::when(true),
        );

        assert!(matches!(published, Err(IngestError::NameTakenMeanwhile(_))));
        assert_eq!(names_in(root.path()), ["shot.JPG"]);
    }

    #[test]
    fn two_writers_of_one_file_never_share_a_part_name() {
        let first = unique_part_name("shot.NEF");
        let second = unique_part_name("shot.NEF");

        assert_ne!(first, second);
        assert!(first.starts_with("shot.NEF.") && first.ends_with(".part"));
    }

    #[test]
    fn the_writing_process_is_read_back_from_a_part_name() {
        assert_eq!(process_that_wrote_part("shot.NEF.4242-7.part"), Some(4242));
        assert_eq!(process_that_wrote_part("shot.NEF.part"), None);
        assert_eq!(process_that_wrote_part("movie.part"), None);
        assert_eq!(process_that_wrote_part("shot.NEF.4242-7"), None);
        assert_eq!(process_that_wrote_part("shot.NEF.abc-7.part"), None);
    }

    #[test]
    fn parts_of_dead_processes_are_swept_but_live_writers_and_other_files_are_kept() {
        let root = tempfile::tempdir().unwrap();
        let dead_process = u32::MAX - 1;
        let own_part = unique_part_name("live.NEF");
        for name in [
            format!("crashed.NEF.{dead_process}-0.part"),
            own_part.clone(),
            "download.part".to_owned(),
            "keep.NEF".to_owned(),
        ] {
            fs::write(root.path().join(name), b"x").unwrap();
        }

        remove_abandoned_parts(root.path());

        assert_eq!(
            names_in(root.path()),
            vec!["download.part".to_owned(), "keep.NEF".to_owned(), own_part]
        );
    }

    fn stream_clip_into(root: &Path, clip: &[u8]) -> Result<WritePhases, IngestError> {
        let roots = [root.to_owned()];
        let mut parts = PartFiles::create(&roots, Path::new(""), "clip.MOV").unwrap();
        parts.append(clip).unwrap();
        let content = Content {
            length: clip.len() as u64,
            hash: xxh3_64(clip),
        };
        parts.publish_where_missing(&roots, Path::new(""), "clip", "MOV", content)
    }

    #[test]
    fn a_streamed_file_never_replaces_a_different_file_at_its_final_path() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("clip.MOV"), b"someone else's").unwrap();

        let published = stream_clip_into(root.path(), b"my clip");

        assert!(matches!(published, Err(IngestError::NameTakenMeanwhile(_))));
        assert_eq!(
            fs::read(root.path().join("clip.MOV")).unwrap(),
            b"someone else's"
        );
        assert_eq!(names_in(root.path()), ["clip.MOV"]);
    }

    #[test]
    fn a_streamed_file_already_published_with_the_same_content_counts_as_copied() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("clip.MOV"), b"my clip").unwrap();

        stream_clip_into(root.path(), b"my clip").unwrap();

        assert_eq!(names_in(root.path()), ["clip.MOV"]);
    }

    #[test]
    fn a_streamed_file_is_published_when_nothing_is_in_the_way() {
        let root = tempfile::tempdir().unwrap();

        stream_clip_into(root.path(), b"my clip").unwrap();

        assert_eq!(fs::read(root.path().join("clip.MOV")).unwrap(), b"my clip");
        assert_eq!(names_in(root.path()), ["clip.MOV"]);
    }
}
