use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::IngestError;

pub(crate) const RAW_EXTENSIONS: &[&str] = &[
    "arw", "cr2", "cr3", "dng", "nef", "nrw", "orf", "pef", "raf", "rw2", "srw",
];
const JPEG_EXTENSIONS: &[&str] = &["jpg", "jpeg"];
const OTHER_PHOTO_EXTENSIONS: &[&str] = &["tif", "tiff", "heic", "heif", "hif"];
const VOICE_MEMO_EXTENSIONS: &[&str] = &["wav"];
const CARD_SIDECAR_EXTENSIONS: &[&str] = &["xmp"];
const VIDEO_EXTENSIONS: &[&str] = &["mov", "mp4", "avi", "nev"];
const PHOTO_KINDS_IN_PRIMARY_ORDER: [FileKind; 3] =
    [FileKind::Raw, FileKind::Jpeg, FileKind::OtherPhoto];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FileKind {
    Raw,
    Jpeg,
    OtherPhoto,
    VoiceMemo,
    CardSidecar,
    Video,
    Other,
}

impl FileKind {
    pub(crate) fn is_photo(self) -> bool {
        PHOTO_KINDS_IN_PRIMARY_ORDER.contains(&self)
    }

    pub(crate) fn takes_template_name(self) -> bool {
        !matches!(self, Self::CardSidecar | Self::Other)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SourceFile {
    pub(crate) path: PathBuf,
    pub(crate) relative_path: PathBuf,
    pub(crate) kind: FileKind,
    pub(crate) size: u64,
    pub(crate) modified: SystemTime,
    pub(crate) locked: bool,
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
    pub(crate) voice_memo: Option<SourceFile>,
    pub(crate) sidecar: Option<SourceFile>,
}

impl Shot {
    fn single_file(primary: SourceFile) -> Self {
        Self {
            primary,
            companion: None,
            voice_memo: None,
            sidecar: None,
        }
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &SourceFile> {
        std::iter::once(&self.primary)
            .chain(&self.companion)
            .chain(&self.voice_memo)
            .chain(&self.sidecar)
    }

    pub(crate) fn total_bytes(&self) -> u64 {
        self.files().map(|file| file.size).sum()
    }

    pub(crate) fn is_photo(&self) -> bool {
        self.primary.kind.is_photo()
    }
}

pub(crate) fn list_shots_in_filename_order(card_root: &Path) -> Result<Vec<Shot>, IngestError> {
    let files = list_files(card_root, &folder_to_walk(card_root))?;
    Ok(group_into_shots(files))
}

pub(crate) fn folder_to_walk(card_root: &Path) -> PathBuf {
    let camera_folder = card_root.join("DCIM");
    if camera_folder.is_dir() {
        camera_folder
    } else {
        card_root.to_owned()
    }
}

fn list_files(card_root: &Path, start: &Path) -> Result<Vec<SourceFile>, IngestError> {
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
            if !file_type.is_file() {
                continue;
            }
            let metadata = entry.metadata().map_err(listing_failure)?;
            files.push(SourceFile {
                relative_path: relative_to(card_root, &entry.path()),
                kind: kind_of(&entry.path()),
                path: entry.path(),
                size: metadata.len(),
                modified: metadata.modified().map_err(listing_failure)?,
                locked: is_locked(&metadata),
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

// the camera's protect button sets the FAT read-only attribute, which std reports as readonly()
fn is_locked(metadata: &fs::Metadata) -> bool {
    metadata.permissions().readonly()
}

fn kind_of(path: &Path) -> FileKind {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let kinds = [
        (RAW_EXTENSIONS, FileKind::Raw),
        (JPEG_EXTENSIONS, FileKind::Jpeg),
        (OTHER_PHOTO_EXTENSIONS, FileKind::OtherPhoto),
        (VOICE_MEMO_EXTENSIONS, FileKind::VoiceMemo),
        (CARD_SIDECAR_EXTENSIONS, FileKind::CardSidecar),
        (VIDEO_EXTENSIONS, FileKind::Video),
    ];
    kinds
        .into_iter()
        .find(|(extensions, _)| extensions.contains(&extension.as_str()))
        .map_or(FileKind::Other, |(_, kind)| kind)
}

fn group_into_shots(files: Vec<SourceFile>) -> Vec<Shot> {
    let mut attachments = Attachments::among(&files);
    let mut shots = Vec::new();
    for photo_kind in PHOTO_KINDS_IN_PRIMARY_ORDER {
        for primary in files.iter().filter(|file| file.kind == photo_kind) {
            if attachments.is_attached(primary) {
                continue;
            }
            let companion = match photo_kind {
                FileKind::Raw => attachments.attach(primary, FileKind::Jpeg),
                _ => None,
            };
            shots.push(Shot {
                companion,
                voice_memo: attachments.attach(primary, FileKind::VoiceMemo),
                sidecar: attachments.attach(primary, FileKind::CardSidecar),
                primary: primary.clone(),
            });
        }
    }
    let on_their_own: Vec<Shot> = files
        .into_iter()
        .filter(|file| !file.kind.is_photo() && !attachments.is_attached(file))
        .map(Shot::single_file)
        .collect();
    shots.extend(on_their_own);
    shots.sort_by(|first, second| {
        first
            .primary
            .relative_path
            .cmp(&second.primary.relative_path)
    });
    shots
}

struct Attachments {
    waiting: BTreeMap<(PathBuf, FileKind), SourceFile>,
    attached: BTreeSet<PathBuf>,
}

impl Attachments {
    fn among(files: &[SourceFile]) -> Self {
        let waiting = files
            .iter()
            .filter(|file| {
                matches!(
                    file.kind,
                    FileKind::Jpeg | FileKind::VoiceMemo | FileKind::CardSidecar
                )
            })
            .map(|file| ((pairing_key(file), file.kind), file.clone()))
            .collect();
        Self {
            waiting,
            attached: BTreeSet::new(),
        }
    }

    fn attach(&mut self, primary: &SourceFile, kind: FileKind) -> Option<SourceFile> {
        let attachment = self.waiting.remove(&(pairing_key(primary), kind))?;
        self.attached.insert(attachment.path.clone());
        Some(attachment)
    }

    fn is_attached(&self, file: &SourceFile) -> bool {
        self.attached.contains(&file.path)
    }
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

    fn listed(relative_paths: &[&str]) -> Vec<String> {
        let card = tempfile::tempdir().unwrap();
        for relative_path in relative_paths {
            write(card.path(), relative_path);
        }
        list_shots_in_filename_order(card.path())
            .unwrap()
            .iter()
            .map(|shot| {
                shot.files()
                    .map(|file| file.relative_path.to_string_lossy().replace('\\', "/"))
                    .collect::<Vec<_>>()
                    .join(" + ")
            })
            .collect()
    }

    #[test]
    fn lists_dcim_in_relative_path_order_and_pairs_raw_with_jpeg() {
        let shots = listed(&[
            "DCIM/101NCZ_6/_DSC0001.NEF",
            "DCIM/100NCZ_6/_DSC0003.JPG",
            "DCIM/100NCZ_6/_DSC0002.NEF",
            "DCIM/100NCZ_6/_DSC0002.JPG",
            "DCIM/100NCZ_6/_DSC0001.NEF",
            "DCIM/100NCZ_6/._DSC0001.NEF",
            "MISC/outside_dcim.JPG",
        ]);

        assert_eq!(
            shots,
            [
                "DCIM/100NCZ_6/_DSC0001.NEF",
                "DCIM/100NCZ_6/_DSC0002.NEF + DCIM/100NCZ_6/_DSC0002.JPG",
                "DCIM/100NCZ_6/_DSC0003.JPG",
                "DCIM/101NCZ_6/_DSC0001.NEF",
            ]
        );
    }

    #[test]
    fn a_voice_memo_and_sidecar_travel_with_their_photo_and_everything_else_stands_alone() {
        let shots = listed(&[
            "DCIM/100ND5/DSC_0001.JPG",
            "DCIM/100ND5/DSC_0001.NEF",
            "DCIM/100ND5/DSC_0001.WAV",
            "DCIM/100ND5/DSC_0001.xmp",
            "DCIM/100ND5/DSC_0002.JPG",
            "DCIM/100ND5/DSC_0002.WAV",
            "DCIM/100ND5/DSC_0003.MOV",
            "DCIM/100ND5/DSC_0004.WAV",
            "DCIM/NC_FLLST.DAT",
        ]);

        assert_eq!(
            shots,
            [
                "DCIM/100ND5/DSC_0001.NEF + DCIM/100ND5/DSC_0001.JPG + \
                 DCIM/100ND5/DSC_0001.WAV + DCIM/100ND5/DSC_0001.xmp",
                "DCIM/100ND5/DSC_0002.JPG + DCIM/100ND5/DSC_0002.WAV",
                "DCIM/100ND5/DSC_0003.MOV",
                "DCIM/100ND5/DSC_0004.WAV",
                "DCIM/NC_FLLST.DAT",
            ]
        );
    }

    #[test]
    fn pairs_every_raw_format_with_its_jpeg() {
        let shots = listed(&[
            "DCIM/100_PANA/P1000001.RW2",
            "DCIM/100_PANA/P1000001.JPG",
            "DCIM/100PENTX/IMGP0002.PEF",
            "DCIM/100PENTX/IMGP0002.JPG",
            "DCIM/100SSCAM/SAM_0003.SRW",
            "DCIM/100SSCAM/SAM_0003.JPG",
            "DCIM/100CANON/IMG_0004.CR3",
            "DCIM/100CANON/IMG_0004.JPG",
        ]);

        assert_eq!(
            shots,
            [
                "DCIM/100CANON/IMG_0004.CR3 + DCIM/100CANON/IMG_0004.JPG",
                "DCIM/100PENTX/IMGP0002.PEF + DCIM/100PENTX/IMGP0002.JPG",
                "DCIM/100SSCAM/SAM_0003.SRW + DCIM/100SSCAM/SAM_0003.JPG",
                "DCIM/100_PANA/P1000001.RW2 + DCIM/100_PANA/P1000001.JPG",
            ]
        );
    }

    #[test]
    fn a_folder_without_dcim_is_listed_whole() {
        assert_eq!(listed(&["a/_DSC0001.NEF"]), ["a/_DSC0001.NEF"]);
    }
}
