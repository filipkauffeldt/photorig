use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use xxhash_rust::xxh3::Xxh3Default;

use crate::IngestError;
use crate::destination::{HASHING_CHUNK_BYTES, write_failure};

const SECTOR_ALIGNMENT_BYTES: usize = 64 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CacheBypass {
    Held,
    Refused,
}

impl CacheBypass {
    fn held_when(succeeded: bool) -> Self {
        match succeeded {
            true => Self::Held,
            false => Self::Refused,
        }
    }
}

pub(crate) struct ReadBackFile {
    file: File,
    bypass: CacheBypass,
}

pub(crate) type OpenForReadBack = fn(&Path) -> io::Result<ReadBackFile>;

#[derive(Clone, Copy)]
pub(crate) enum Verification {
    Skipped,
    ReadBack(OpenForReadBack),
}

impl Verification {
    pub(crate) fn when(verify: bool) -> Self {
        match verify {
            true => Self::ReadBack(open_bypassing_cache),
            false => Self::Skipped,
        }
    }
}

pub(crate) fn verify_part_file(
    part: &Path,
    written_hash: u64,
    open: OpenForReadBack,
) -> Result<CacheBypass, IngestError> {
    let (read_back_hash, bypass) =
        hash_part_file_from_disk(part, open).map_err(write_failure(part))?;
    if read_back_hash != written_hash {
        return Err(IngestError::VerificationFailed(part.to_owned()));
    }
    Ok(bypass)
}

fn hash_part_file_from_disk(part: &Path, open: OpenForReadBack) -> io::Result<(u64, CacheBypass)> {
    let ReadBackFile { file, bypass } = open(part)?;
    let length = file.metadata()?.len();
    Ok((hash_in_whole_sectors(file, length)?, bypass))
}

fn hash_in_whole_sectors(mut reader: impl Read, length: u64) -> io::Result<u64> {
    let mut hasher = Xxh3Default::new();
    let mut buffer = AlignedBuffer::new(HASHING_CHUNK_BYTES);
    let mut remaining = length;
    while remaining > 0 {
        let wanted = usize::try_from(remaining)
            .map_or(HASHING_CHUNK_BYTES, |bytes| bytes.min(HASHING_CHUNK_BYTES));
        let read_length = read_whole_sectors(&mut reader, buffer.as_mut_slice(), wanted)?;
        if read_length == 0 {
            break;
        }
        hasher.update(&buffer.as_mut_slice()[..read_length]);
        remaining -= read_length as u64;
    }
    Ok(hasher.digest())
}

fn read_whole_sectors(
    reader: &mut impl Read,
    buffer: &mut [u8],
    wanted: usize,
) -> io::Result<usize> {
    let request_end = wanted.next_multiple_of(SECTOR_ALIGNMENT_BYTES);
    let mut filled = 0;
    while filled < wanted {
        match reader.read(&mut buffer[filled..request_end]) {
            Ok(0) => break,
            Ok(read_length) => filled += read_length,
            Err(failure) if failure.kind() == io::ErrorKind::Interrupted => {}
            Err(failure) => return Err(failure),
        }
    }
    Ok(filled.min(wanted))
}

impl ReadBackFile {
    fn new(file: File, bypass: CacheBypass) -> Self {
        Self { file, bypass }
    }
}

struct AlignedBuffer {
    storage: Vec<u8>,
    start: usize,
    length: usize,
}

impl AlignedBuffer {
    fn new(length: usize) -> Self {
        let storage = vec![0; length + SECTOR_ALIGNMENT_BYTES];
        let start = storage.as_ptr().align_offset(SECTOR_ALIGNMENT_BYTES);
        Self {
            storage,
            start,
            length,
        }
    }

    fn as_mut_slice(&mut self) -> &mut [u8] {
        &mut self.storage[self.start..self.start + self.length]
    }
}

#[cfg(target_os = "linux")]
fn open_bypassing_cache(part: &Path) -> io::Result<ReadBackFile> {
    let file = File::open(part)?;
    let dropped = drop_cached_pages(&file);
    Ok(ReadBackFile::new(
        file,
        CacheBypass::held_when(dropped.is_ok()),
    ))
}

#[cfg(target_os = "linux")]
fn drop_cached_pages(file: &File) -> io::Result<()> {
    rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed)?;
    Ok(())
}

#[cfg(windows)]
fn open_bypassing_cache(part: &Path) -> io::Result<ReadBackFile> {
    let unbuffered = open_unbuffered(part);
    let bypass = CacheBypass::held_when(unbuffered.is_ok());
    let file = unbuffered.or_else(|_| File::open(part))?;
    Ok(ReadBackFile::new(file, bypass))
}

#[cfg(windows)]
fn open_unbuffered(part: &Path) -> io::Result<File> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING;

    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING)
        .open(part)
}

#[cfg(target_os = "macos")]
fn open_bypassing_cache(part: &Path) -> io::Result<ReadBackFile> {
    let file = File::open(part)?;
    // F_NOCACHE alone still serves pages the write left cached, so they are invalidated first.
    let discarded = discard_cached_pages(&file);
    let stopped = stop_caching_reads(&file);
    let bypass = CacheBypass::held_when(discarded.is_ok() && stopped.is_ok());
    Ok(ReadBackFile::new(file, bypass))
}

#[cfg(target_os = "macos")]
fn stop_caching_reads(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;

    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    last_os_error_when(result == -1)
}

#[cfg(target_os = "macos")]
fn discard_cached_pages(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::ptr;

    let length = usize::try_from(file.metadata()?.len())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    if length == 0 {
        return Ok(());
    }
    unsafe {
        let mapping = libc::mmap(
            ptr::null_mut(),
            length,
            libc::PROT_READ,
            libc::MAP_SHARED,
            file.as_raw_fd(),
            0,
        );
        if mapping == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let invalidated = libc::msync(mapping, length, libc::MS_INVALIDATE);
        let failure = last_os_error_when(invalidated == -1);
        libc::munmap(mapping, length);
        failure
    }
}

#[cfg(target_os = "macos")]
fn last_os_error_when(failed: bool) -> io::Result<()> {
    match failed {
        true => Err(io::Error::last_os_error()),
        false => Ok(()),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_bypassing_cache(part: &Path) -> io::Result<ReadBackFile> {
    Ok(ReadBackFile::new(File::open(part)?, CacheBypass::Refused))
}

#[cfg(test)]
pub(crate) fn open_through_the_cache(part: &Path) -> io::Result<ReadBackFile> {
    Ok(ReadBackFile::new(File::open(part)?, CacheBypass::Refused))
}

#[cfg(test)]
pub(crate) fn open_bypassing_the_cache_everywhere(part: &Path) -> io::Result<ReadBackFile> {
    Ok(ReadBackFile::new(File::open(part)?, CacheBypass::Held))
}

#[cfg(test)]
pub(crate) fn open_through_the_cache_inside_backup(part: &Path) -> io::Result<ReadBackFile> {
    let inside_backup = part
        .components()
        .any(|component| component.as_os_str() == "backup");
    match inside_backup {
        true => open_through_the_cache(part),
        false => open_bypassing_the_cache_everywhere(part),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;

    use xxhash_rust::xxh3::xxh3_64;

    use super::*;

    const SECTOR_SIZES: [usize; 3] = [512, 4096, SECTOR_ALIGNMENT_BYTES];
    const SIZES_AROUND_THE_ALIGNMENT: [usize; 12] = [
        0,
        1,
        511,
        4095,
        4096,
        4097,
        SECTOR_ALIGNMENT_BYTES - 1,
        SECTOR_ALIGNMENT_BYTES,
        SECTOR_ALIGNMENT_BYTES + 1,
        3 * SECTOR_ALIGNMENT_BYTES,
        HASHING_CHUNK_BYTES,
        2 * HASHING_CHUNK_BYTES + 12_345,
    ];

    fn sample_bytes(length: usize) -> Vec<u8> {
        (0..length)
            .map(|position| (position.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect()
    }

    struct SectorStrictReader<'content> {
        content: &'content [u8],
        position: usize,
        sector_size: usize,
        longest_piece: usize,
    }

    impl Read for SectorStrictReader<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let whole_sectors = buffer.len().is_multiple_of(self.sector_size)
                && (buffer.as_ptr() as usize).is_multiple_of(self.sector_size)
                && self.position.is_multiple_of(self.sector_size);
            if !whole_sectors {
                return Err(io::Error::from(io::ErrorKind::InvalidInput));
            }
            let remaining = &self.content[self.position..];
            let served = remaining.len().min(buffer.len()).min(self.longest_piece);
            buffer[..served].copy_from_slice(&remaining[..served]);
            self.position += served;
            Ok(served)
        }
    }

    fn hash_through_strict_reader(
        content: &[u8],
        sector_size: usize,
        longest_piece: usize,
    ) -> io::Result<u64> {
        let reader = SectorStrictReader {
            content,
            position: 0,
            sector_size,
            longest_piece,
        };
        hash_in_whole_sectors(reader, content.len() as u64)
    }

    #[test]
    fn hashes_what_a_sector_strict_reader_serves_in_whole_buffers() {
        for sector_size in SECTOR_SIZES {
            for length in SIZES_AROUND_THE_ALIGNMENT {
                let content = sample_bytes(length);
                let hash = hash_through_strict_reader(&content, sector_size, usize::MAX).unwrap();
                assert_eq!(
                    hash,
                    xxh3_64(&content),
                    "length {length}, sector {sector_size}"
                );
            }
        }
    }

    #[test]
    fn hashes_what_a_sector_strict_reader_serves_in_short_pieces() {
        for sector_size in SECTOR_SIZES {
            for length in SIZES_AROUND_THE_ALIGNMENT {
                let content = sample_bytes(length);
                for longest_piece in [SECTOR_ALIGNMENT_BYTES, 5 * SECTOR_ALIGNMENT_BYTES] {
                    let hash =
                        hash_through_strict_reader(&content, sector_size, longest_piece).unwrap();
                    assert_eq!(
                        hash,
                        xxh3_64(&content),
                        "length {length}, sector {sector_size}, pieces {longest_piece}"
                    );
                }
            }
        }
    }

    #[test]
    fn hashes_a_file_opened_for_read_back_like_a_plain_read() {
        let directory = tempfile::tempdir().unwrap();
        for length in SIZES_AROUND_THE_ALIGNMENT {
            let content = sample_bytes(length);
            let part = directory.path().join(format!("{length}.part"));
            let mut file = File::create(&part).unwrap();
            file.write_all(&content).unwrap();
            file.sync_all().unwrap();

            let (hash, _) = hash_part_file_from_disk(&part, open_bypassing_cache).unwrap();

            assert_eq!(hash, xxh3_64(&content), "length {length}");
        }
    }

    fn part_file_with(directory: &Path, content: &[u8]) -> PathBuf {
        let part = directory.join("shot.part");
        std::fs::write(&part, content).unwrap();
        part
    }

    #[test]
    fn accepts_a_part_file_that_reads_back_as_written() {
        let directory = tempfile::tempdir().unwrap();
        let content = sample_bytes(3 * SECTOR_ALIGNMENT_BYTES + 7);
        let part = part_file_with(directory.path(), &content);

        let outcome = verify_part_file(&part, xxh3_64(&content), open_bypassing_cache);

        assert!(outcome.is_ok());
    }

    #[test]
    fn rejects_a_part_file_that_reads_back_differently() {
        let directory = tempfile::tempdir().unwrap();
        let content = sample_bytes(3 * SECTOR_ALIGNMENT_BYTES + 7);
        let part = part_file_with(directory.path(), &content);

        let outcome = verify_part_file(&part, xxh3_64(&content) ^ 1, open_bypassing_cache);

        assert!(matches!(outcome, Err(IngestError::VerificationFailed(_))));
    }

    #[test]
    fn a_read_back_that_bypasses_the_cache_says_so() {
        let directory = tempfile::tempdir().unwrap();
        let content = sample_bytes(3 * SECTOR_ALIGNMENT_BYTES + 7);
        let part = part_file_with(directory.path(), &content);

        let bypass = verify_part_file(&part, xxh3_64(&content), open_bypassing_cache).unwrap();

        assert_eq!(bypass, CacheBypass::Held);
    }

    #[test]
    fn a_read_back_through_the_cache_says_so_and_still_checks_the_hash() {
        let directory = tempfile::tempdir().unwrap();
        let content = sample_bytes(3 * SECTOR_ALIGNMENT_BYTES + 7);
        let part = part_file_with(directory.path(), &content);

        let bypass = verify_part_file(&part, xxh3_64(&content), open_through_the_cache).unwrap();
        let mismatch = verify_part_file(&part, xxh3_64(&content) ^ 1, open_through_the_cache);

        assert_eq!(bypass, CacheBypass::Refused);
        assert!(matches!(mismatch, Err(IngestError::VerificationFailed(_))));
    }
}
