use std::fs::File;
use std::io::{self, Read};
use std::thread;
use std::time::{Duration, Instant};

use crate::ReadLimit;
use crate::listing::SourceFile;

const THROTTLED_CHUNK_BYTES: u64 = 1 << 20;

pub(crate) fn read_whole_file(
    file: &SourceFile,
    read_limit: Option<ReadLimit>,
) -> io::Result<Vec<u8>> {
    let mut opened = File::open(&file.path)?;
    let mut bytes = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
    match read_limit {
        Some(read_limit) => read_no_faster_than(read_limit, &mut opened, &mut bytes)?,
        None => {
            opened.read_to_end(&mut bytes)?;
        }
    }
    if bytes.len() as u64 != file.size {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the file changed size since it was listed",
        ));
    }
    Ok(bytes)
}

fn read_no_faster_than(
    read_limit: ReadLimit,
    source: &mut impl Read,
    bytes: &mut Vec<u8>,
) -> io::Result<()> {
    let started = Instant::now();
    while source
        .by_ref()
        .take(THROTTLED_CHUNK_BYTES)
        .read_to_end(bytes)?
        > 0
    {
        let earliest_allowed =
            Duration::from_secs_f64(bytes.len() as f64 / read_limit.bytes_per_second());
        thread::sleep(earliest_allowed.saturating_sub(started.elapsed()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_limit_makes_reading_take_as_long_as_a_card_that_slow() {
        let bytes = vec![7; 2_000_000];
        let mut read_back = Vec::new();
        let started = Instant::now();

        read_no_faster_than(
            ReadLimit::megabytes_per_second(20).unwrap(),
            &mut bytes.as_slice(),
            &mut read_back,
        )
        .unwrap();

        assert!(started.elapsed() >= Duration::from_millis(100));
        assert_eq!(read_back, bytes);
    }
}
