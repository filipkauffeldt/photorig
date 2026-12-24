use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use photorig_core::{HEIF_EXTENSIONS, PICTURE_EXTENSIONS, VIDEO_EXTENSIONS, is_clip_picture_path};

use crate::IngestError;
use crate::camera_folders::{Takes, folders_to_walk};

pub(crate) const RAW_EXTENSIONS: &[&str] = &[
    "arw", "cr2", "cr3", "dng", "nef", "nrw", "orf", "pef", "raf", "rw2", "srw",
];
const JPEG_EXTENSIONS: &[&str] = &["jpg", "jpeg"];
pub(crate) const VOICE_MEMO_EXTENSIONS: &[&str] = &["wav"];
const CARD_SIDECAR_EXTENSIONS: &[&str] = &["xmp"];
// A TIFF, PNG or Photoshop file larger than this is copied in chunks. A PSB can be many gigabytes.
const LARGEST_PICTURE_READ_WHOLE: u64 = 256 << 20;
const PHOTO_KINDS_IN_PRIMARY_ORDER: [FileKind; 4] = [
    FileKind::Raw,
    FileKind::Jpeg,
    FileKind::Heif,
    FileKind::OtherPhoto,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum FileKind {
    Raw,
    Jpeg,
    Heif,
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

    pub(crate) fn lands_as_a_record(self) -> bool {
        self.is_photo() || self == Self::Video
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

    // A HEIF beside its raw gets no metadata of its own: the two share the raw's sidecar.
    pub(crate) fn describes_through_raw(&self, file: &SourceFile) -> bool {
        self.primary.kind == FileKind::Raw && file.kind == FileKind::Heif
    }

    // A raw or JPEG of the same name owns `name.xmp`, so these name theirs after the whole file.
    pub(crate) fn sidecar_extension(&self, sidecar: &str) -> String {
        match self.primary.kind {
            FileKind::OtherPhoto | FileKind::Video => {
                format!("{}.{sidecar}", self.primary.extension())
            }
            _ => sidecar.to_owned(),
        }
    }

    pub(crate) fn extension_in_destination(&self, file: &SourceFile) -> String {
        match file.kind {
            FileKind::CardSidecar => self.sidecar_extension(&file.extension()),
            _ => file.extension(),
        }
    }

    // A sidecar already there before its picture is another file's.
    pub(crate) fn own_sidecar_extension(&self) -> Option<String> {
        (self.primary.kind == FileKind::OtherPhoto).then(|| self.sidecar_extension("xmp"))
    }

    pub(crate) fn total_bytes(&self) -> u64 {
        self.files().map(|file| file.size).sum()
    }

    pub(crate) fn is_photo(&self) -> bool {
        self.primary.kind.is_photo()
    }

    pub(crate) fn lands_as_a_record(&self) -> bool {
        self.primary.kind.lands_as_a_record()
    }

    pub(crate) fn is_read_whole(&self) -> bool {
        let is_large_picture = self.primary.kind == FileKind::OtherPhoto
            && self.primary.size > LARGEST_PICTURE_READ_WHOLE;
        self.is_photo() && !is_large_picture
    }
}

pub(crate) fn list_shots_in_filename_order(card_root: &Path) -> Result<Vec<Shot>, IngestError> {
    let files = list_files(card_root, Vanished::Fails)?;
    Ok(group_into_shots(files))
}

/// What a listing does about a file or folder that goes away while it is being listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vanished {
    Fails,
    IsLeftOut,
}

impl Vanished {
    fn leaves_out(self, failure: &io::Error) -> bool {
        self == Self::IsLeftOut && failure.kind() == io::ErrorKind::NotFound
    }
}

pub(crate) fn list_files(
    card_root: &Path,
    vanished: Vanished,
) -> Result<Vec<SourceFile>, IngestError> {
    let starts = folders_to_walk(card_root).map_err(|source| IngestError::ListCard {
        path: card_root.to_owned(),
        source,
    })?;
    let mut files = Vec::new();
    let mut unvisited_folders: Vec<(PathBuf, Takes)> = starts
        .into_iter()
        .map(|start| (start.path, start.takes))
        .collect();
    while let Some((folder, takes)) = unvisited_folders.pop() {
        let listing_failure = |source: io::Error| IngestError::ListCard {
            path: folder.clone(),
            source,
        };
        let entries = match fs::read_dir(&folder) {
            Err(failure) if folder != card_root && vanished.leaves_out(&failure) => continue,
            entries => entries.map_err(listing_failure)?,
        };
        for entry in entries {
            let entry = entry.map_err(listing_failure)?;
            match inspect_entry(card_root, &entry) {
                Ok(Entry::Folder) => unvisited_folders.push((entry.path(), takes)),
                Ok(Entry::File(file)) if takes_file(takes, &file) => files.push(file),
                Ok(Entry::File(_) | Entry::LeftOut) => {}
                Err(failure) if vanished.leaves_out(&failure) => {}
                Err(failure) => return Err(listing_failure(failure)),
            }
        }
    }
    files.sort_by(|first, second| first.relative_path.cmp(&second.relative_path));
    Ok(files)
}

fn takes_file(takes: Takes, file: &SourceFile) -> bool {
    takes == Takes::EveryFile || file.kind == FileKind::Video
}

enum Entry {
    Folder,
    File(SourceFile),
    LeftOut,
}

fn inspect_entry(card_root: &Path, entry: &fs::DirEntry) -> io::Result<Entry> {
    if is_hidden(&entry.file_name().to_string_lossy()) {
        return Ok(Entry::LeftOut);
    }
    // Not following symlinks: a link back up the tree would never end.
    let file_type = entry.file_type()?;
    if file_type.is_dir() {
        return Ok(Entry::Folder);
    }
    if !file_type.is_file() {
        return Ok(Entry::LeftOut);
    }
    let metadata = entry.metadata()?;
    Ok(Entry::File(SourceFile {
        relative_path: relative_to(card_root, &entry.path()),
        kind: kind_of(&entry.path()),
        path: entry.path(),
        size: metadata.len(),
        modified: metadata.modified()?,
        locked: is_locked(&metadata),
    }))
}

pub(crate) fn is_hidden(file_name: &str) -> bool {
    file_name.starts_with('.')
}

fn relative_to(card_root: &Path, path: &Path) -> PathBuf {
    path.strip_prefix(card_root).unwrap_or(path).to_owned()
}

// the camera's protect button sets the FAT read-only attribute, which std reports as readonly()
fn is_locked(metadata: &fs::Metadata) -> bool {
    metadata.permissions().readonly()
}

pub(crate) fn kind_of(path: &Path) -> FileKind {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let kinds = [
        (RAW_EXTENSIONS, FileKind::Raw),
        (JPEG_EXTENSIONS, FileKind::Jpeg),
        (&HEIF_EXTENSIONS, FileKind::Heif),
        (&PICTURE_EXTENSIONS, FileKind::OtherPhoto),
        (VOICE_MEMO_EXTENSIONS, FileKind::VoiceMemo),
        (CARD_SIDECAR_EXTENSIONS, FileKind::CardSidecar),
        (&VIDEO_EXTENSIONS, FileKind::Video),
    ];
    kinds
        .into_iter()
        .find(|(extensions, _)| extensions.contains(&extension.as_str()))
        .map_or(FileKind::Other, |(_, kind)| kind)
}

pub(crate) fn group_into_shots(files: Vec<SourceFile>) -> Vec<Shot> {
    let files = without_clip_pictures(files);
    let mut attachments = Attachments::among(&files);
    let mut shots = Vec::new();
    for photo_kind in PHOTO_KINDS_IN_PRIMARY_ORDER {
        for primary in files.iter().filter(|file| file.kind == photo_kind) {
            if attachments.is_attached(primary) {
                continue;
            }
            let companion = match photo_kind {
                FileKind::Raw => attachments
                    .attach(primary, FileKind::Jpeg)
                    .or_else(|| attachments.attach(primary, FileKind::Heif)),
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

// A clip's `.THM` is no shot of its own: it is copied with its clip.
fn without_clip_pictures(mut files: Vec<SourceFile>) -> Vec<SourceFile> {
    let clips: BTreeSet<PathBuf> = files
        .iter()
        .filter(|file| file.kind == FileKind::Video)
        .map(|clip| clip.relative_path.with_extension(""))
        .collect();
    files.retain(|file| {
        !is_clip_picture_path(&file.path) || !clips.contains(&file.relative_path.with_extension(""))
    });
    files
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
                    FileKind::Jpeg | FileKind::Heif | FileKind::VoiceMemo | FileKind::CardSidecar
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

// A video is a shot of its own: it neither waits for a photo of its name nor holds one back.
pub(crate) fn key_of_files_taken_together(file: &SourceFile) -> PathBuf {
    match file.kind {
        FileKind::Video => file.relative_path.clone(),
        _ => pairing_key(file),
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
    fn clips_are_listed_from_the_folders_cameras_record_them_in() {
        let cards: [(&[&str], &[&str]); 5] = [
            (
                &[
                    "DCIM/100MSDCF/DSC00001.ARW",
                    "PRIVATE/M4ROOT/CLIP/C0001.MP4",
                    "PRIVATE/M4ROOT/CLIP/C0001M01.XML",
                    "PRIVATE/M4ROOT/SUB/C0001S03.MP4",
                    "PRIVATE/M4ROOT/THMBNL/C0001T01.JPG",
                    "PRIVATE/M4ROOT/MEDIAPRO.XML",
                    "PRIVATE/AVCHD/BDMV/STREAM/00000.MTS",
                    "PRIVATE/AVCHD/BDMV/CLIPINF/00000.CPI",
                ],
                &[
                    "DCIM/100MSDCF/DSC00001.ARW",
                    "PRIVATE/AVCHD/BDMV/STREAM/00000.MTS",
                    "PRIVATE/M4ROOT/CLIP/C0001.MP4",
                ],
            ),
            (
                &[
                    "DCIM/100CANON/IMG_0001.CR3",
                    "XFVC/REEL_0001/A001C001.MP4",
                    "CRM/REEL_0001/A001C002.CRM",
                    "CONTENTS/CLIPS001/AA0001/AA000101.MXF",
                    "CONTENTS/CLIPS001/AA0001/AA000101.XML",
                    "MISC/AUTPRINT.MRK",
                ],
                &[
                    "CONTENTS/CLIPS001/AA0001/AA000101.MXF",
                    "CRM/REEL_0001/A001C002.CRM",
                    "DCIM/100CANON/IMG_0001.CR3",
                    "XFVC/REEL_0001/A001C001.MP4",
                ],
            ),
            (
                &[
                    "M4ROOT/CLIP/C0001.MP4",
                    "M4ROOT/THMBNL/C0001T01.JPG",
                    "XDROOT/Clip/A001C001.MXF",
                    "XDROOT/Sub/A001C001S03.MXF",
                    "PRIVATE/XDROOT/Clip/A002C001.MXF",
                ],
                &[
                    "M4ROOT/CLIP/C0001.MP4",
                    "PRIVATE/XDROOT/Clip/A002C001.MXF",
                    "XDROOT/Clip/A001C001.MXF",
                ],
            ),
            (
                &["CONTENTS/notes.mov", "CRM/customers.pdf", "holiday.jpg"],
                &["CONTENTS/notes.mov", "CRM/customers.pdf", "holiday.jpg"],
            ),
            (
                &[
                    "PRIVATE/M4ROOT/CLIP/C0001.MP4",
                    "PRIVATE/M4ROOT/CLIP/C0001.JPG",
                ],
                &["PRIVATE/M4ROOT/CLIP/C0001.MP4"],
            ),
        ];

        for (on_card, expected) in cards {
            assert_eq!(listed(on_card), expected, "{on_card:?}");
        }
    }

    #[test]
    fn a_clip_is_no_part_of_the_photo_of_its_name_in_another_folder() {
        let shots = listed(&[
            "DCIM/100MSDCF/C0001.ARW",
            "DCIM/100MSDCF/C0001.WAV",
            "PRIVATE/M4ROOT/CLIP/C0001.MP4",
        ]);

        assert_eq!(
            shots,
            [
                "DCIM/100MSDCF/C0001.ARW + DCIM/100MSDCF/C0001.WAV",
                "PRIVATE/M4ROOT/CLIP/C0001.MP4",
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
    fn a_heif_travels_with_the_raw_of_its_name_unless_a_jpeg_does() {
        let shots = listed(&[
            "DCIM/100NCZ_8/DSC_0001.HIF",
            "DCIM/100NCZ_8/DSC_0001.NEF",
            "DCIM/100NCZ_8/DSC_0002.HIF",
            "DCIM/100NCZ_8/DSC_0002.JPG",
            "DCIM/100NCZ_8/DSC_0002.NEF",
            "DCIM/100NCZ_8/DSC_0003.HIF",
        ]);

        assert_eq!(
            shots,
            [
                "DCIM/100NCZ_8/DSC_0001.NEF + DCIM/100NCZ_8/DSC_0001.HIF",
                "DCIM/100NCZ_8/DSC_0002.HIF",
                "DCIM/100NCZ_8/DSC_0002.NEF + DCIM/100NCZ_8/DSC_0002.JPG",
                "DCIM/100NCZ_8/DSC_0003.HIF",
            ]
        );
    }

    #[test]
    fn a_folder_without_dcim_is_listed_whole() {
        assert_eq!(listed(&["a/_DSC0001.NEF"]), ["a/_DSC0001.NEF"]);
    }
}
