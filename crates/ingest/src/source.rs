use std::fs::File;
use std::io::{self, Read};

use crate::listing::SourceFile;

const STREAM_CHUNK_BYTES: u64 = 4 << 20;

pub(crate) fn read_whole_file(file: &SourceFile) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(usize::try_from(file.size).unwrap_or(0));
    File::open(&file.path)?.read_to_end(&mut bytes)?;
    require_listed_size(bytes.len() as u64, file.size)?;
    Ok(bytes)
}

pub(crate) struct FileChunks {
    opened: File,
    listed_size: u64,
    read_so_far: u64,
}

impl FileChunks {
    pub(crate) fn open(file: &SourceFile) -> io::Result<Self> {
        Ok(Self {
            opened: File::open(&file.path)?,
            listed_size: file.size,
            read_so_far: 0,
        })
    }

    pub(crate) fn next_chunk(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut chunk = Vec::with_capacity(STREAM_CHUNK_BYTES as usize);
        (&mut self.opened)
            .take(STREAM_CHUNK_BYTES)
            .read_to_end(&mut chunk)?;
        if chunk.is_empty() {
            require_listed_size(self.read_so_far, self.listed_size)?;
            return Ok(None);
        }
        self.read_so_far += chunk.len() as u64;
        Ok(Some(chunk))
    }
}

fn require_listed_size(read: u64, listed: u64) -> io::Result<()> {
    if read != listed {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the file changed size since it was listed",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;
    use crate::listing::FileKind;

    fn listed_file(content: &[u8], listed_size: u64) -> (tempfile::TempDir, SourceFile) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("clip.MOV");
        std::fs::write(&path, content).unwrap();
        let file = SourceFile {
            relative_path: "clip.MOV".into(),
            path,
            kind: FileKind::Video,
            size: listed_size,
            modified: SystemTime::UNIX_EPOCH,
            locked: false,
        };
        (folder, file)
    }

    #[test]
    fn a_large_file_arrives_in_bounded_chunks() {
        let content: Vec<u8> = (0..9_000_000_u32).map(|index| index as u8).collect();
        let (_folder, file) = listed_file(&content, content.len() as u64);
        let mut chunks = FileChunks::open(&file).unwrap();
        let mut received = Vec::new();

        while let Some(chunk) = chunks.next_chunk().unwrap() {
            assert!(chunk.len() as u64 <= STREAM_CHUNK_BYTES);
            received.extend(chunk);
        }

        assert_eq!(received, content);
    }

    #[test]
    fn a_file_shorter_than_listed_is_an_error() {
        let (_folder, file) = listed_file(b"short", 10);
        let mut chunks = FileChunks::open(&file).unwrap();
        chunks.next_chunk().unwrap();

        assert!(chunks.next_chunk().is_err());
        assert!(read_whole_file(&file).is_err());
    }
}
