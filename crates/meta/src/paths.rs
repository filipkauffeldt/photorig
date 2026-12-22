use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use photorig_core::is_video_path;

const RAW_EXTENSIONS: [&str; 25] = [
    "3fr", "arw", "cr2", "cr3", "crw", "dng", "erf", "fff", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

const EMBEDDED_EXTENSIONS: [&str; 2] = ["jpg", "jpeg"];

const OTHER_STILL_PICTURE_EXTENSIONS: [&str; 7] =
    ["heic", "heif", "hif", "png", "psd", "tif", "tiff"];

pub fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_raw_path(path: &Path) -> bool {
    RAW_EXTENSIONS.contains(&extension_of(path).as_str())
}

pub fn is_jpeg_path(path: &Path) -> bool {
    EMBEDDED_EXTENSIONS.contains(&extension_of(path).as_str())
}

pub fn is_xmp_path(path: &Path) -> bool {
    extension_of(path) == "xmp"
}

const SIDECAR_EXTENSION: &str = "xmp";
const UPPERCASE_SIDECAR_EXTENSION: &str = "XMP";

// A still picture and a video of one name would share `name.xmp`. The picture keeps it, and the
// video then uses `name.mov.xmp`.
pub fn sidecar_path_for(path: &Path) -> PathBuf {
    match existing_sidecar_of(path) {
        Some(sidecar) => sidecar,
        None if is_video_path(path) && has_still_picture_beside(path) => own_sidecar_path(path),
        None => path.with_extension(SIDECAR_EXTENSION),
    }
}

/// Unlike [`sidecar_path_for`], lists the folder only when a video could be taking a `name.xmp`
/// that is there, so it is cheap to ask of every file in a folder.
pub fn existing_sidecar_of(path: &Path) -> Option<PathBuf> {
    let shared = || file_in_either_case(path.with_extension(SIDECAR_EXTENSION));
    if !is_video_path(path) {
        return shared();
    }
    file_in_either_case(own_sidecar_path(path))
        .or_else(|| shared().filter(|_| !has_still_picture_beside(path)))
}

fn own_sidecar_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".");
    name.push(SIDECAR_EXTENSION);
    PathBuf::from(name)
}

fn file_in_either_case(sidecar: PathBuf) -> Option<PathBuf> {
    let uppercase = sidecar.with_extension(UPPERCASE_SIDECAR_EXTENSION);
    match (sidecar.is_file(), uppercase.is_file()) {
        (true, true) => Some(spelled_as_on_disk(sidecar)),
        (true, false) => Some(sidecar),
        (false, true) => Some(uppercase),
        (false, false) => None,
    }
}

// None for a folder that cannot be listed.
type StillPictureStems = Option<HashSet<String>>;

thread_local! {
    static LISTED_BY_THIS_SCAN: RefCell<Option<HashMap<PathBuf, StillPictureStems>>> =
        const { RefCell::new(None) };
}

/// For reading through many files: the sidecar questions `scan` asks on this thread list each
/// folder once, not once per video, and so do not see pictures that arrive while it runs.
pub fn listing_each_folder_once<T>(scan: impl FnOnce() -> T) -> T {
    let outer = LISTED_BY_THIS_SCAN.replace(Some(HashMap::new()));
    let result = scan();
    LISTED_BY_THIS_SCAN.set(outer);
    result
}

// A folder that cannot be listed counts as holding one: `name.mov.xmp` overwrites nobody's file.
fn has_still_picture_beside(video: &Path) -> bool {
    let Some(stem) = video.file_stem() else {
        return false;
    };
    let folder = video
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stem = stem.to_string_lossy().to_lowercase();
    let is_among =
        |stems: &StillPictureStems| stems.as_ref().is_none_or(|stems| stems.contains(&stem));
    LISTED_BY_THIS_SCAN.with_borrow_mut(|listed| match listed {
        Some(listed) => is_among(
            listed
                .entry(folder.to_owned())
                .or_insert_with(|| still_picture_stems(folder)),
        ),
        None => is_among(&still_picture_stems(folder)),
    })
}

fn still_picture_stems(folder: &Path) -> StillPictureStems {
    let entries = std::fs::read_dir(folder).ok()?;
    let stems = entries
        .flatten()
        .filter_map(|entry| {
            let name = PathBuf::from(entry.file_name());
            is_still_picture_path(&name)
                .then(|| name.file_stem())
                .flatten()
                .map(|stem| stem.to_string_lossy().to_lowercase())
        })
        .collect();
    Some(stems)
}

fn is_still_picture_path(path: &Path) -> bool {
    is_raw_path(path)
        || is_jpeg_path(path)
        || OTHER_STILL_PICTURE_EXTENSIONS.contains(&extension_of(path).as_str())
}

fn spelled_as_on_disk(path: PathBuf) -> PathBuf {
    let Ok(resolved) = photorig_core::path::canonicalize(&path) else {
        return path;
    };
    match resolved.file_name() {
        Some(name_on_disk) if is_same_name_in_another_case(&path, name_on_disk) => {
            path.with_file_name(name_on_disk)
        }
        _ => path,
    }
}

fn is_same_name_in_another_case(path: &Path, name_on_disk: &std::ffi::OsStr) -> bool {
    let is_symlink = path
        .symlink_metadata()
        .is_ok_and(|metadata| metadata.is_symlink());
    path.file_name()
        .is_some_and(|asked_name| asked_name.eq_ignore_ascii_case(name_on_disk))
        && !is_symlink
}

pub fn metadata_target(path: &Path) -> MetadataTarget {
    if is_jpeg_path(path) || is_xmp_path(path) {
        MetadataTarget::Embedded
    } else {
        MetadataTarget::Sidecar(sidecar_path_for(path))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataTarget {
    Sidecar(PathBuf),
    Embedded,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_path_replaces_the_extension() {
        assert_eq!(
            sidecar_path_for(Path::new("/cards/_DSC8330.NEF")),
            Path::new("/cards/_DSC8330.xmp")
        );
    }

    #[test]
    fn an_existing_uppercase_sidecar_is_the_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("ND5_0836.NEF");
        std::fs::write(folder.path().join("ND5_0836.XMP"), "<x:xmpmeta/>").unwrap();

        assert_eq!(sidecar_path_for(&raw), folder.path().join("ND5_0836.XMP"));
    }

    #[test]
    fn without_a_sidecar_a_new_one_is_lowercase() {
        let folder = tempfile::tempdir().unwrap();

        assert_eq!(
            sidecar_path_for(&folder.path().join("ND5_0836.NEF")),
            folder.path().join("ND5_0836.xmp")
        );
    }

    #[test]
    fn a_video_uses_name_xmp_until_a_still_picture_or_its_own_sidecar_says_otherwise() {
        let cases: &[(&[&str], &str)] = &[
            (&[], "a.xmp"),
            (&["a.xmp"], "a.xmp"),
            (&["a.XMP"], "a.XMP"),
            (&["a.wav", "b.NEF"], "a.xmp"),
            (&["a.NEF"], "a.MOV.xmp"),
            (&["a.NEF", "a.xmp"], "a.MOV.xmp"),
            (&["A.jpg"], "a.MOV.xmp"),
            (&["a.HEIC", "a.xmp"], "a.MOV.xmp"),
            (&["a.tif"], "a.MOV.xmp"),
            (&["a.MOV.xmp", "a.xmp"], "a.MOV.xmp"),
            (&["a.MOV.XMP"], "a.MOV.XMP"),
        ];

        for (beside, expected) in cases {
            let folder = tempfile::tempdir().unwrap();
            for name in *beside {
                std::fs::write(folder.path().join(name), "").unwrap();
            }
            let video = folder.path().join("a.MOV");

            assert_eq!(
                sidecar_path_for(&video),
                folder.path().join(expected),
                "{beside:?}"
            );
            assert_eq!(
                existing_sidecar_of(&video),
                Some(folder.path().join(expected)).filter(|sidecar| sidecar.is_file()),
                "{beside:?}"
            );
        }
    }

    #[test]
    fn a_scan_lists_a_folder_once() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.xmp"), "").unwrap();
        std::fs::write(folder.path().join("b.xmp"), "").unwrap();
        let second = folder.path().join("b.MOV");

        listing_each_folder_once(|| {
            existing_sidecar_of(&folder.path().join("a.MOV"));
            std::fs::write(folder.path().join("b.NEF"), "").unwrap();

            assert_eq!(
                existing_sidecar_of(&second),
                Some(folder.path().join("b.xmp"))
            );
        });

        assert_eq!(existing_sidecar_of(&second), None);
    }

    #[test]
    fn raws_use_a_sidecar_and_jpegs_embed() {
        assert_eq!(
            metadata_target(Path::new("/a/b/c.NEF")),
            MetadataTarget::Sidecar(PathBuf::from("/a/b/c.xmp"))
        );
        assert_eq!(
            metadata_target(Path::new("/a/b/c.JPG")),
            MetadataTarget::Embedded
        );
        assert_eq!(
            metadata_target(Path::new("/a/b/c.xmp")),
            MetadataTarget::Embedded
        );
        assert_eq!(
            metadata_target(Path::new("/a/b/c.tiff")),
            MetadataTarget::Sidecar(PathBuf::from("/a/b/c.xmp"))
        );
    }
}
