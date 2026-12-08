use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_ingest::available_space_for;

use super::inbox::{IngestMessage, Post};
use crate::error::describe;
use crate::view_text::byte_size_text;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FreeSpaceNote {
    pub(crate) text: String,
    pub(crate) warns: bool,
}

pub(crate) fn free_space_note(available: u64, needed: Option<u64>) -> FreeSpaceNote {
    let free = format!("{} free", byte_size_text(available));
    let warns = needed.is_some_and(|needed| !fits(needed, available));
    let text = match warns {
        true => format!("{free} · not enough"),
        false => free,
    };
    FreeSpaceNote { text, warns }
}

fn fits(needed: u64, available: u64) -> bool {
    needed <= available
}

pub(crate) type FreeSpaceReading = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

pub(crate) fn free_space_on_disk() -> FreeSpaceReading {
    Arc::new(|folder| {
        available_space_for(folder)
            .inspect_err(|error| eprintln!("free space: {}", describe(error)))
            .ok()
    })
}

pub(crate) fn measure_free_space_in_background(
    folder: PathBuf,
    read_free_space: FreeSpaceReading,
    post: Post,
) {
    let measuring = std::thread::Builder::new()
        .name("free-space".into())
        .spawn(move || {
            let available = read_free_space(&folder);
            post.send(IngestMessage::FreeSpaceMeasured { folder, available });
        });
    if let Err(error) = measuring {
        eprintln!("free space: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn a_copy_that_fills_the_free_space_exactly_still_fits() {
        let note = free_space_note(10 * GB, Some(10 * GB));

        assert_eq!(note.text, "10.0 GB free");
        assert!(!note.warns);
    }

    #[test]
    fn a_copy_one_byte_larger_than_the_free_space_is_not_enough() {
        let note = free_space_note(10 * GB, Some(10 * GB + 1));

        assert_eq!(note.text, "10.0 GB free · not enough");
        assert!(note.warns);
    }

    #[test]
    fn an_unknown_amount_to_copy_raises_no_warning() {
        assert!(!free_space_note(0, None).warns);
    }
}
