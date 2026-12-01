use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::IngestError;

const RAW_EXTENSIONS: &[&str] = &[
    "nef", "nrw", "arw", "cr2", "cr3", "dng", "orf", "raf", "rw2",
];
const JPEG_EXTENSIONS: &[&str] = &["jpg", "jpeg"];
const OTHER_PHOTO_EXTENSIONS: &[&str] = &["tif", "tiff", "heic", "heif", "hif"];
const UNSUPPORTED_MEDIA_EXTENSIONS: &[&str] = &["mov", "mp4", "avi", "wav"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Raw,
    Jpeg,
    OtherPhoto,
    UnsupportedMedia,
}

#[derive(Debug, Clone)]
pub(crate) struct SourceFile {
    pub(crate) path: PathBuf,
    pub(crate) relative_path: PathBuf,
    pub(crate) kind: FileKind,
    pub(crate) size: u64,
    pub(crate) modified: SystemTime,
}

impl SourceFile {
    pub(crate) fn stem(&self) -> String {
        self.path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    pub(crate) fn extension(&self) -> String {
        self.path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Shot {
    pub(crate) primary: SourceFile,
    pub(crate) companion: Option<SourceFile>,
}

impl Shot {
    pub(crate) fn files(&self) -> impl Iterator<Item = &SourceFile> {
        std::iter::once(&self.primary).chain(&self.companion)
    }

    pub(crate) fn total_bytes(&self) -> u64 {
        self.files().map(|file| file.size).sum()
    }

    pub(crate) fn is_unsupported(&self) -> bool {
        self.primary.kind == FileKind::UnsupportedMedia
    }
}

pub(crate) fn list_shots_in_filename_order(card_root: &Path) -> Result<Vec<Shot>, IngestError> {
    let files = list_media_files(card_root, &folder_to_walk(card_root))?;
    Ok(pair_raw_with_jpeg(files))
}

fn folder_to_walk(card_root: &Path) -> PathBuf {
    let camera_folder = card_root.join("DCIM");
    if camera_folder.is_dir() {
        camera_folder
    } else {
        card_root.to_owned()
    }
}

fn list_media_files(card_root: &Path, start: &Path) -> Result<Vec<SourceFile>, IngestError> {
    let mut files = Vec::new();
    let mut unvisited_folders = vec![start.to_owned()];
    while let Some(folder) = unvisited_folders.pop() {
        let listing_failure = |source: io::Error| IngestError::ListCard {
            path: folder.clone(),
            source,
        };
        for entry in fs::read_dir(&folder).map_err(listing_failure)? {
            let entry = entry.map_err(listing_failure)?;
            if is_hidden(&entry.file_name().to_string_lossy()) {
                continue;
            }
            // Not following symlinks: a link back up the tree would never end.
            let file_type = entry.file_type().map_err(listing_failure)?;
            if file_type.is_dir() {
                unvisited_folders.push(entry.path());
                continue;
            }
            let Some(kind) = file_type
                .is_file()
                .then(|| kind_of(&entry.path()))
                .flatten()
            else {
                continue;
            };
            let metadata = entry.metadata().map_err(listing_failure)?;
            files.push(SourceFile {
                relative_path: relative_to(card_root, &entry.path()),
                path: entry.path(),
                kind,
                size: metadata.len(),
                modified: metadata.modified().map_err(listing_failure)?,
            });
        }
    }
    files.sort_by(|first, second| first.relative_path.cmp(&second.relative_path));
    Ok(files)
}

fn is_hidden(file_name: &str) -> bool {
    file_name.starts_with('.')
}

fn relative_to(card_root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(card_root).unwrap_or(path).to_owned()
}

fn kind_of(path: &Path) -> Option<FileKind> {
    let extension = path.extension()?.to_string_lossy().to_ascii_lowercase();
    let kinds = [
        (RAW_EXTENSIONS, FileKind::Raw),
        (JPEG_EXTENSIONS, FileKind::Jpeg),
        (OTHER_PHOTO_EXTENSIONS, FileKind::OtherPhoto),
        (UNSUPPORTED_MEDIA_EXTENSIONS, FileKind::UnsupportedMedia),
    ];
    kinds
        .into_iter()
        .find(|(extensions, _)| extensions.contains(&extension.as_str()))
        .map(|(_, kind)| kind)
}

fn pair_raw_with_jpeg(files: Vec<SourceFile>) -> Vec<Shot> {
    let mut unpaired_jpegs: BTreeMap<PathBuf, SourceFile> = files
        .iter()
        .filter(|file| file.kind == FileKind::Jpeg)
        .map(|jpeg| (pairing_key(jpeg), jpeg.clone()))
        .collect();
    let companions: BTreeMap<PathBuf, SourceFile> = files
        .iter()
        .filter(|file| file.kind == FileKind::Raw)
        .filter_map(|raw| {
            let jpeg = unpaired_jpegs.remove(&pairing_key(raw))?;
            Some((raw.path.clone(), jpeg))
        })
        .collect();
    let paired_jpeg_paths: Vec<&PathBuf> = companions.values().map(|jpeg| &jpeg.path).collect();
    files
        .iter()
        .filter(|file| !paired_jpeg_paths.contains(&&file.path))
        .map(|file| Shot {
            primary: file.clone(),
            companion: companions.get(&file.path).cloned(),
        })
        .collect()
}

fn pairing_key(file: &SourceFile) -> PathBuf {
    let stem = file.stem().to_lowercase();
    file.relative_path.with_file_name(stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, relative_path: &str) {
        let path = root.join(relative_path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"x").unwrap();
    }

    fn names(shots: &[Shot]) -> Vec<String> {
        shots
            .iter()
            .map(|shot| {
                shot.files()
                    .map(|file| file.relative_path.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(" + ")
            })
            .collect()
    }

    #[test]
    fn lists_dcim_in_relative_path_order_and_pairs_raw_with_jpeg() {
        let card = tempfile::tempdir().unwrap();
        for relative_path in [
            "DCIM/101NCZ_6/_DSC0001.NEF",
            "DCIM/100NCZ_6/_DSC0003.JPG",
            "DCIM/100NCZ_6/_DSC0002.NEF",
            "DCIM/100NCZ_6/_DSC0002.JPG",
            "DCIM/100NCZ_6/_DSC0001.NEF",
            "DCIM/100NCZ_6/._DSC0001.NEF",
            "DCIM/NC_FLLST.DAT",
            "MISC/ignored.JPG",
        ] {
            write(card.path(), relative_path);
        }

        let shots = list_shots_in_filename_order(card.path()).unwrap();

        assert_eq!(
            names(&shots),
            [
                "DCIM/100NCZ_6/_DSC0001.NEF",
                "DCIM/100NCZ_6/_DSC0002.NEF + DCIM/100NCZ_6/_DSC0002.JPG",
                "DCIM/100NCZ_6/_DSC0003.JPG",
                "DCIM/101NCZ_6/_DSC0001.NEF",
            ]
        );
    }

    #[test]
    fn a_folder_without_dcim_is_listed_whole() {
        let folder = tempfile::tempdir().unwrap();
        write(folder.path(), "a/_DSC0001.NEF");

        let shots = list_shots_in_filename_order(folder.path()).unwrap();

        assert_eq!(names(&shots), ["a/_DSC0001.NEF"]);
    }
}
