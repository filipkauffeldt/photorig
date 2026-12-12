use std::fs::File;
use std::io;
use std::path::Path;

use crate::IngestError;
use crate::destination::{hash_to_end, write_failure};

pub(crate) fn verify_part_file(part: &Path, written_hash: u64) -> Result<(), IngestError> {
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
