use std::path::{Path, PathBuf};

use crate::VIDEO_EXTENSIONS;

/// The JPEG that belongs to a clip of the same name, after Canon's `.THM` convention.
pub const CLIP_PICTURE_EXTENSION: &str = "THM";
/// Sony's are under 1 MiB, so anything this large is not a camera's picture of a clip.
pub const LARGEST_CLIP_PICTURE: u64 = 8 << 20;

// Asked for rather than listed, so both spellings a file system may tell apart are tried.
const SPELLINGS: [&str; 2] = [CLIP_PICTURE_EXTENSION, "thm"];
// Sony's card roots, and the folder beside `CLIP` in each, as they spell it.
const SONY_CARD_ROOTS: [&str; 2] = ["M4ROOT", "XDROOT"];
const SONY_PICTURE_FOLDERS: [&str; 2] = ["THMBNL", "Thmbnl"];
const SONY_PICTURE_NAME_END: &str = "T01.JPG";

pub fn is_clip_picture_path(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| SPELLINGS.iter().any(|spelling| extension == *spelling))
}

/// The clip's picture where ingest puts it, else where a Sony card keeps it.
pub fn clip_picture(clip: &Path) -> Option<PathBuf> {
    clip_picture_beside(clip).or_else(|| sony_card_picture(clip))
}

pub fn clip_picture_beside(clip: &Path) -> Option<PathBuf> {
    SPELLINGS
        .iter()
        .map(|spelling| clip.with_extension(spelling))
        .find(|picture| picture.is_file())
}

/// Whether a clip of another format stands beside this one under its name.
pub fn another_clip_has_the_name(clip: &Path) -> bool {
    let is_own = |extension: &str| {
        clip.extension()
            .is_some_and(|own| own.eq_ignore_ascii_case(extension))
    };
    VIDEO_EXTENSIONS
        .iter()
        .filter(|extension| !is_own(extension))
        .flat_map(|extension| [extension.to_string(), extension.to_ascii_uppercase()])
        .any(|extension| clip.with_extension(extension).is_file())
}

// `M4ROOT/CLIP/C0001.MP4` has `M4ROOT/THMBNL/C0001T01.JPG`.
fn sony_card_picture(clip: &Path) -> Option<PathBuf> {
    let is_named = |folder: &Path, name: &str| {
        folder
            .file_name()
            .is_some_and(|own| own.eq_ignore_ascii_case(name))
    };
    let clip_folder = clip.parent().filter(|folder| is_named(folder, "CLIP"))?;
    let card_root = clip_folder
        .parent()
        .filter(|folder| SONY_CARD_ROOTS.iter().any(|root| is_named(folder, root)))?;
    let mut name = clip.file_stem()?.to_owned();
    name.push(SONY_PICTURE_NAME_END);
    SONY_PICTURE_FOLDERS
        .iter()
        .map(|folder| card_root.join(folder).join(&name))
        .find(|picture| picture.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clips_picture_is_found_beside_it_or_where_a_sony_card_keeps_it() {
        let cards = [
            ("DCIM/100/MVI_1.AVI", "DCIM/100/MVI_1.THM", true),
            ("a/C0001.MP4", "a/C0001.thm", true),
            ("M4ROOT/CLIP/C0001.MP4", "M4ROOT/THMBNL/C0001T01.JPG", true),
            ("XDROOT/Clip/A.MXF", "XDROOT/Thmbnl/AT01.JPG", true),
            ("other/CLIP/C0001.MP4", "other/THMBNL/C0001T01.JPG", false),
            ("M4ROOT/CLIP/C0001.MP4", "M4ROOT/THMBNL/C0002T01.JPG", false),
        ];
        for (clip, picture, is_found) in cards {
            let card = tempfile::tempdir().unwrap();
            let path = card.path().join(picture);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"picture").unwrap();
            let name = path.file_name().unwrap().to_str().unwrap();
            std::fs::write(path.with_file_name(format!("9{name}")), b"decoy").unwrap();

            let found = clip_picture(&card.path().join(clip));

            // Read rather than compared by path: a file system may ignore the case of a name.
            let content = found.map(|found| std::fs::read(found).unwrap());
            let expected = is_found.then(|| b"picture".to_vec());
            assert_eq!(content, expected, "{clip} {picture}");
        }
    }
}
