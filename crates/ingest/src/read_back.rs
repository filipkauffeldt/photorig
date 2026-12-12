use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use xxhash_rust::xxh3::Xxh3Default;

use crate::IngestError;
use crate::destination::{HASHING_CHUNK_BYTES, write_failure};

const SECTOR_ALIGNMENT_BYTES: usize = 64 << 10;

pub(crate) fn verify_part_file(part: &Path, written_hash: u64) -> Result<(), IngestError> {
    let read_back_hash = hash_part_file_from_disk(part).map_err(write_failure(part))?;
    if read_back_hash != written_hash {
        return Err(IngestError::VerificationFailed(part.to_owned()));
    }
    Ok(())
}

fn hash_part_file_from_disk(part: &Path) -> io::Result<u64> {
    let file = open_bypassing_cache(part)?;
    let length = file.metadata()?.len();
    hash_in_whole_sectors(file, length)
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
fn open_bypassing_cache(part: &Path) -> io::Result<File> {
    let file = File::open(part)?;
    drop_cached_pages(&file)?;
    Ok(file)
}

#[cfg(target_os = "linux")]
fn drop_cached_pages(file: &File) -> io::Result<()> {
    rustix::fs::fadvise(file, 0, None, rustix::fs::Advice::DontNeed)?;
    Ok(())
}

#[cfg(windows)]
fn open_bypassing_cache(part: &Path) -> io::Result<File> {
    open_unbuffered(part).or_else(|_| File::open(part))
}

#[cfg(windows)]
fn open_unbuffered(part: &Path) -> io::Result<File> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;

    OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING)
        .open(part)
}

#[cfg(target_os = "macos")]
fn open_bypassing_cache(part: &Path) -> io::Result<File> {
    let file = File::open(part)?;
    // F_NOCACHE alone still serves pages the write left cached, so they are invalidated first.
    discard_cached_pages(&file);
    stop_caching_reads(&file);
    Ok(file)
}

#[cfg(target_os = "macos")]
fn stop_caching_reads(file: &File) {
    use std::os::fd::AsRawFd;

    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
}

#[cfg(target_os = "macos")]
fn discard_cached_pages(file: &File) {
    use std::os::fd::AsRawFd;
    use std::ptr;

    let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
        return;
    };
    let Ok(length) = usize::try_from(length) else {
        return;
    };
    if length == 0 {
        return;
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
            return;
        }
        libc::msync(mapping, length, libc::MS_INVALIDATE);
        libc::munmap(mapping, length);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn open_bypassing_cache(part: &Path) -> io::Result<File> {
    File::open(part)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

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

            let hash = hash_part_file_from_disk(&part).unwrap();

            assert_eq!(hash, xxh3_64(&content), "length {length}");
        }
    }

    #[test]
    fn accepts_a_part_file_that_reads_back_as_written() {
        let directory = tempfile::tempdir().unwrap();
        let part = directory.path().join("shot.part");
        let content = sample_bytes(3 * SECTOR_ALIGNMENT_BYTES + 7);
        std::fs::write(&part, &content).unwrap();

        assert!(verify_part_file(&part, xxh3_64(&content)).is_ok());
    }

    #[test]
    fn rejects_a_part_file_that_reads_back_differently() {
        let directory = tempfile::tempdir().unwrap();
        let part = directory.path().join("shot.part");
        let content = sample_bytes(3 * SECTOR_ALIGNMENT_BYTES + 7);
        std::fs::write(&part, &content).unwrap();

        let outcome = verify_part_file(&part, xxh3_64(&content) ^ 1);

        assert!(matches!(outcome, Err(IngestError::VerificationFailed(_))));
    }
}
