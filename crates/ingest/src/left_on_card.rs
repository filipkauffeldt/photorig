use std::fs;
use std::path::{Path, PathBuf};

use crate::camera_folders::camera_folders;
use crate::listing::{FileKind, is_hidden, kind_of};

// Proxies, thumbnails and indexes a camera keeps beside its media (Sony SUB, THMBNL and AVF_INFO,
// the DCF MISC folder), then what Windows and Linux keep on a volume.
const FOLDERS_WITHOUT_MEDIA_OF_THEIR_OWN: [&str; 8] = [
    "SUB",
    "THMBNL",
    "AVF_INFO",
    "MISC",
    "System Volume Information",
    "$RECYCLE.BIN",
    "RECYCLER",
    "lost+found",
];

/// Photos and videos in folders that an ingest of the card does not read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MediaLeftOnCard {
    pub count: u32,
    /// Below the card's root with `/` between names, sorted. The root itself is an empty string.
    pub folders: Vec<String>,
}

// Only folders are listed: no file is opened and none is asked for its size.
pub fn media_left_on_card(card_root: &Path) -> MediaLeftOnCard {
    let read_folders = folders_an_ingest_reads(card_root);
    let mut left = MediaLeftOnCard::default();
    if read_folders.is_empty() {
        return left;
    }
    let mut unvisited_folders = vec![card_root.to_owned()];
    while let Some(folder) = unvisited_folders.pop() {
        let mut media_here = 0;
        // What cannot be listed is not counted: the line is a warning, not an inventory.
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if is_hidden(&name) {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() && may_hold_media_left_behind(&path, &name, &read_folders) {
                unvisited_folders.push(path);
            } else if file_type.is_file() && is_photo_or_video(&path) {
                media_here += 1;
            }
        }
        if media_here > 0 {
            left.count += media_here;
            left.folders.push(name_below(card_root, &folder));
        }
    }
    left.folders.sort();
    left
}

fn folders_an_ingest_reads(card_root: &Path) -> Vec<PathBuf> {
    let folders = camera_folders(card_root).unwrap_or_default();
    folders.into_iter().map(|folder| folder.path).collect()
}

// Letter case is ignored as FAT and exFAT do: a card may spell a folder that was found by name.
fn may_hold_media_left_behind(path: &Path, name: &str, read_folders: &[PathBuf]) -> bool {
    let is_read = read_folders
        .iter()
        .any(|read| read.as_os_str().eq_ignore_ascii_case(path));
    let is_without_media = FOLDERS_WITHOUT_MEDIA_OF_THEIR_OWN
        .iter()
        .any(|excluded| name.eq_ignore_ascii_case(excluded));
    !is_read && !is_without_media
}

fn is_photo_or_video(path: &Path) -> bool {
    let kind = kind_of(path);
    kind.is_photo() || kind == FileKind::Video
}

fn name_below(card_root: &Path, folder: &Path) -> String {
    let below = folder.strip_prefix(card_root).unwrap_or(folder);
    let names: Vec<_> = below.iter().map(|name| name.to_string_lossy()).collect();
    names.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_photos_and_videos_outside_the_folders_that_are_read() {
        let cards: [(&[&str], u32, &[&str]); 4] = [
            (
                &[
                    "DCIM/100MSDCF/DSC00001.ARW",
                    "PRIVATE/M4ROOT/CLIP/C0001.MP4",
                    "PRIVATE/M4ROOT/CLIP/C0001.JPG",
                    "PRIVATE/M4ROOT/SUB/C0001S03.MP4",
                    "PRIVATE/M4ROOT/THMBNL/C0001T01.JPG",
                    "PRIVATE/M4ROOT/MEDIAPRO.XML",
                    "AVF_INFO/AVIN0001.JPG",
                    "MISC/a.jpg",
                    "System Volume Information/a.jpg",
                    "$RECYCLE.BIN/deleted.jpg",
                    ".Trashes/deleted.jpg",
                    "._hidden.jpg",
                    "notes.txt",
                    "memo.wav",
                ],
                0,
                &[],
            ),
            (
                &[
                    "DCIM/100CANON/IMG_0001.CR3",
                    "holiday.jpg",
                    "EXPORT/a.tif",
                    "EXPORT/b.MOV",
                    "PRIVATE/OTHER/c.mp4",
                ],
                4,
                &["", "EXPORT", "PRIVATE/OTHER"],
            ),
            (&["XFVC/REEL_0001/A001C001.MP4", "loose.jpg"], 1, &[""]),
            (&["holiday.jpg", "EXPORT/a.tif"], 0, &[]),
        ];

        for (on_card, count, folders) in cards {
            let card = tempfile::tempdir().unwrap();
            for relative_path in on_card {
                let path = card.path().join(relative_path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, b"x").unwrap();
            }

            let left = media_left_on_card(card.path());

            assert_eq!(
                (left.count, &left.folders[..]),
                (
                    count,
                    &folders
                        .iter()
                        .map(|folder| folder.to_string())
                        .collect::<Vec<_>>()[..]
                ),
                "{on_card:?}"
            );
        }
    }
}
