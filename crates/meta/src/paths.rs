use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use photorig_core::{is_heif_path, is_picture_path, is_video_path};

const RAW_EXTENSIONS: [&str; 25] = [
    "3fr", "arw", "cr2", "cr3", "crw", "dng", "erf", "fff", "iiq", "kdc", "mef", "mos", "mrw",
    "nef", "nrw", "orf", "pef", "raf", "raw", "rw2", "rwl", "sr2", "srf", "srw", "x3f",
];

const EMBEDDED_EXTENSIONS: [&str; 2] = ["jpg", "jpeg"];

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

// The order in which files of one name get `name.xmp`. Those of one rank share it, and a later
// one uses `name.ext.xmp` beside an earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SidecarRank {
    CameraStill,
    Tiff,
    Psd,
    Psb,
    Png,
    Heif,
    Video,
}

fn sidecar_rank(path: &Path) -> SidecarRank {
    match extension_of(path).as_str() {
        "tif" | "tiff" => SidecarRank::Tiff,
        "psd" => SidecarRank::Psd,
        "psb" => SidecarRank::Psb,
        "png" => SidecarRank::Png,
        _ if is_video_path(path) => SidecarRank::Video,
        _ if is_heif_path(path) => SidecarRank::Heif,
        _ => SidecarRank::CameraStill,
    }
}

pub fn sidecar_path_for(path: &Path) -> PathBuf {
    match existing_sidecar_of(path) {
        Some(sidecar) => sidecar,
        None if may_yield_the_shared_sidecar(path) && is_kept_by_another_picture(path) => {
            own_sidecar_path(path)
        }
        None => path.with_extension(SIDECAR_EXTENSION),
    }
}

/// Unlike [`sidecar_path_for`], lists the folder only when the file could be taking another's
/// `name.xmp` that is there, so it is cheap to ask of every file in a folder.
pub fn existing_sidecar_of(path: &Path) -> Option<PathBuf> {
    let shared = || file_in_either_case(path.with_extension(SIDECAR_EXTENSION));
    if !may_yield_the_shared_sidecar(path) {
        return shared();
    }
    file_in_either_case(own_sidecar_path(path))
        .or_else(|| shared().filter(|_| !is_kept_by_another_picture(path)))
}

/// Whether a file of this kind can have `name.ext.xmp` as its sidecar.
pub fn may_yield_the_shared_sidecar(path: &Path) -> bool {
    sidecar_rank(path) > SidecarRank::CameraStill
}

// A folder that cannot be listed counts as holding one: `name.ext.xmp` overwrites nobody's file.
fn is_kept_by_another_picture(file: &Path) -> bool {
    let Some(stem) = file.file_stem() else {
        return false;
    };
    let folder = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let stem = stem.to_string_lossy().to_lowercase();
    let is_among = |pictures: &StillPictures| {
        let Some(pictures) = pictures else {
            return true;
        };
        (pictures.get(&stem)).is_some_and(|&earliest| earliest < sidecar_rank(file))
    };
    LISTED_BY_THIS_SCAN.with_borrow_mut(|listed| match listed {
        Some(listed) => is_among(
            listed
                .entry(folder.to_owned())
                .or_insert_with(|| still_pictures_in(folder)),
        ),
        None => is_among(&still_pictures_in(folder)),
    })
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

// The earliest rank among the still pictures of each stem. None for a folder that cannot be listed.
type StillPictures = Option<HashMap<String, SidecarRank>>;

thread_local! {
    static LISTED_BY_THIS_SCAN: RefCell<Option<HashMap<PathBuf, StillPictures>>> =
        const { RefCell::new(None) };
}

/// For reading through many files: the sidecar questions `scan` asks on this thread list each
/// folder once, not once per file, and so do not see pictures that arrive while it runs.
pub fn listing_each_folder_once<T>(scan: impl FnOnce() -> T) -> T {
    let outer = LISTED_BY_THIS_SCAN.replace(Some(HashMap::new()));
    let result = scan();
    LISTED_BY_THIS_SCAN.set(outer);
    result
}

fn still_pictures_in(folder: &Path) -> StillPictures {
    let entries = std::fs::read_dir(folder).ok()?;
    let mut pictures = HashMap::new();
    for entry in entries.flatten() {
        let name = PathBuf::from(entry.file_name());
        if !is_still_picture_path(&name) {
            continue;
        }
        if let Some(stem) = name.file_stem() {
            let rank = sidecar_rank(&name);
            pictures
                .entry(stem.to_string_lossy().to_lowercase())
                .and_modify(|earliest: &mut SidecarRank| *earliest = rank.min(*earliest))
                .or_insert(rank);
        }
    }
    Some(pictures)
}

fn is_still_picture_path(path: &Path) -> bool {
    is_raw_path(path) || is_jpeg_path(path) || is_heif_path(path) || is_picture_path(path)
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
    fn a_heif_yields_name_xmp_to_any_picture_of_its_name_that_is_not_a_heif() {
        let cases: &[(&[&str], &str)] = &[
            (&[], "a.xmp"),
            (&["a.heic", "a.MOV", "b.NEF"], "a.xmp"),
            (&["A.nef"], "a.HIF.xmp"),
            (&["a.jpg", "a.xmp"], "a.HIF.xmp"),
            (&["a.tif"], "a.HIF.xmp"),
            (&["a.psb"], "a.HIF.xmp"),
            (&["a.CR3", "a.xmp"], "a.HIF.xmp"),
            (&["a.NEF", "a.HIF.xmp"], "a.HIF.xmp"),
        ];

        for (beside, expected) in cases {
            let folder = tempfile::tempdir().unwrap();
            for name in *beside {
                std::fs::write(folder.path().join(name), "").unwrap();
            }
            let heif = folder.path().join("a.HIF");

            assert_eq!(
                sidecar_path_for(&heif),
                folder.path().join(expected),
                "{beside:?}"
            );
            assert_eq!(
                existing_sidecar_of(&heif),
                Some(folder.path().join(expected)).filter(|sidecar| sidecar.is_file()),
                "{beside:?}"
            );
        }
    }

    #[test]
    fn a_tiff_png_or_photoshop_file_shares_name_xmp_with_no_other_photo_of_its_name() {
        let cases: &[(&str, &[&str], &str)] = &[
            ("a.tif", &[], "a.xmp"),
            (
                "a.tif",
                &["a.psd", "a.png", "a.heic", "a.MOV", "b.NEF"],
                "a.xmp",
            ),
            ("a.psb", &["a.NEF", "a.xmp"], "a.psb.xmp"),
            ("a.psb", &["A.jpg"], "a.psb.xmp"),
            ("a.psd", &["a.tif"], "a.psd.xmp"),
            ("a.psd", &["a.psb", "a.png"], "a.xmp"),
            ("a.psb", &["a.PSD"], "a.psb.xmp"),
            ("a.png", &["a.psb"], "a.png.xmp"),
            ("a.png", &["a.tiff"], "a.png.xmp"),
        ];

        for (name, beside, expected) in cases {
            let folder = tempfile::tempdir().unwrap();
            for other in *beside {
                std::fs::write(folder.path().join(other), "").unwrap();
            }

            assert_eq!(
                sidecar_path_for(&folder.path().join(name)),
                folder.path().join(expected),
                "{name} beside {beside:?}"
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
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(
            metadata_target(&folder.path().join("c.tiff")),
            MetadataTarget::Sidecar(folder.path().join("c.xmp"))
        );
    }
}
