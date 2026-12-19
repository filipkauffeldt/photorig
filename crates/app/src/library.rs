use std::collections::{HashMap, HashSet};
use std::fs::{DirEntry, ReadDir};
use std::path::{Path, PathBuf};

use photorig_core::Orientation;
use photorig_preview::{
    Preview, RawFile, RawInfo, RgbaImage, decode_jpeg, is_readable_raw, orient,
};

use crate::display_color::DisplayColors;
use crate::error::AppError;
use crate::facts::{is_jpeg, jpeg_exif};
use crate::jpeg_thumbnail::decode_jpeg_thumbnail;
use crate::synthetic;

const PREVIEW_EDGE: u32 = 1600;
const FIRST_SYNTHETIC_NUMBER: u32 = 8330;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Synthetic(u32),
    File {
        path: PathBuf,
        companion: Option<PathBuf>,
        voice_memo: Option<PathBuf>,
    },
}

impl Item {
    pub(crate) fn name(&self) -> String {
        match self {
            Item::Synthetic(index) => format!("_DSC{:04}.NEF", FIRST_SYNTHETIC_NUMBER + index),
            Item::File { path, .. } => file_name(path),
        }
    }

    pub(crate) fn path(&self) -> PathBuf {
        match self {
            Item::Synthetic(_) => PathBuf::from(self.name()),
            Item::File { path, .. } => path.clone(),
        }
    }

    pub(crate) fn companion(&self) -> Option<PathBuf> {
        match self {
            Item::Synthetic(_) => None,
            Item::File { companion, .. } => companion.clone(),
        }
    }

    pub(crate) fn voice_memo(&self) -> Option<PathBuf> {
        match self {
            Item::Synthetic(_) => None,
            Item::File { voice_memo, .. } => voice_memo.clone(),
        }
    }

    pub(crate) fn thumbnail(&self, longest_edge: u32) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic::landscape(
                *index,
                longest_edge,
                longest_edge * 2 / 3,
            )),
            Item::File { path, .. } if is_jpeg(path) => {
                decode_jpeg_thumbnail(path, longest_edge).map(|(image, _)| image)
            }
            Item::File { path, .. } => RawFile::open(path)
                .and_then(|mut file| file.render(longest_edge))
                .map_err(|source| preview_error(path, source)),
        }
    }

    pub(crate) fn thumbnail_with_colors(
        &self,
        longest_edge: u32,
    ) -> Result<(RgbaImage, DisplayColors), AppError> {
        match self {
            Item::File { path, .. } if is_jpeg(path) => decode_jpeg_thumbnail(path, longest_edge),
            _ => Ok((self.thumbnail(longest_edge)?, DisplayColors::of(self))),
        }
    }

    pub(crate) fn preview(&self) -> Result<Option<RgbaImage>, AppError> {
        match self {
            Item::Synthetic(index) => Ok(Some(synthetic_photo(*index, synthetic::PREVIEW_EDGES))),
            Item::File { path, .. } if is_jpeg(path) => Ok(None),
            Item::File { path, .. } => {
                read_screen_preview(path).map_err(|source| preview_error(path, source))
            }
        }
    }

    pub(crate) fn full(&self) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic_photo(*index, synthetic::FULL_EDGES)),
            Item::File { path, .. } if is_jpeg(path) => decode_full_jpeg_file(path),
            Item::File { path, .. } => {
                read_full_preview(path).map_err(|source| preview_error(path, source))
            }
        }
    }
}

fn synthetic_photo(index: u32, (long_edge, short_edge): (u32, u32)) -> RgbaImage {
    synthetic::landscape(index, long_edge, short_edge)
}

pub(crate) fn items_in_folder(folder: &Path) -> Result<Vec<Item>, AppError> {
    let (image_files, voice_memos) = list_images_and_voice_memos(folder)?;
    Ok(attach_voice_memos(
        pair_jpegs_with_raws(image_files),
        voice_memos,
    ))
}

pub(crate) fn check_folder_can_be_listed(folder: &Path) -> Result<(), AppError> {
    read_folder(folder).map(drop)
}

pub(crate) fn photo_count_in_folder(folder: &Path) -> Result<usize, AppError> {
    let mut raw_count = 0;
    let mut raw_stems = HashSet::new();
    let mut jpeg_stems = HashSet::new();
    let file_names = (read_folder(folder)?.flatten())
        .filter(is_not_a_folder)
        .map(|entry| entry.file_name());
    for file_name in file_names {
        let file = Path::new(&file_name);
        if is_readable_raw(file) {
            raw_count += 1;
            raw_stems.insert(lowercase_stem(file));
        } else if is_jpeg(file) {
            jpeg_stems.insert(lowercase_stem(file));
        }
    }
    Ok(raw_count + jpeg_stems.difference(&raw_stems).count())
}

pub(crate) fn items_in_folders(folders: &[PathBuf]) -> Result<Vec<Item>, AppError> {
    let mut items = Vec::new();
    for folder in folders {
        items.extend(items_in_folder(folder)?);
    }
    Ok(items)
}

pub(crate) fn lists(folder: &Path, file: &Path) -> bool {
    file.parent() == Some(folder)
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn list_images_and_voice_memos(folder: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>), AppError> {
    let (images, others): (Vec<PathBuf>, Vec<PathBuf>) = (read_folder(folder)?.flatten())
        .filter(is_not_a_folder)
        .map(|entry| entry.path())
        .partition(|path| is_jpeg(path) || is_readable_raw(path));
    let voice_memos = others.into_iter().filter(|path| is_wav(path)).collect();
    Ok((images, voice_memos))
}

fn read_folder(folder: &Path) -> Result<ReadDir, AppError> {
    std::fs::read_dir(folder).map_err(|source| AppError::ListFolder {
        path: folder.to_owned(),
        source,
    })
}

fn is_not_a_folder(entry: &DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| !kind.is_dir())
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
}

fn attach_voice_memos(items: Vec<Item>, voice_memos: Vec<PathBuf>) -> Vec<Item> {
    let mut memo_by_basename: HashMap<PairingKey, PathBuf> = voice_memos
        .into_iter()
        .map(|memo| (pairing_key(&memo), memo))
        .collect();
    items
        .into_iter()
        .map(|item| match item {
            Item::File {
                path, companion, ..
            } => Item::File {
                voice_memo: memo_by_basename.remove(&pairing_key(&path)),
                path,
                companion,
            },
            synthetic => synthetic,
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct PairingKey {
    folder: Option<PathBuf>,
    lowercase_stem: String,
}

fn pairing_key(path: &Path) -> PairingKey {
    PairingKey {
        folder: path.parent().map(Path::to_owned),
        lowercase_stem: lowercase_stem(path),
    }
}

fn lowercase_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn pair_jpegs_with_raws(paths: Vec<PathBuf>) -> Vec<Item> {
    let (jpegs, raws): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| is_jpeg(path));
    let mut jpeg_by_basename: HashMap<PairingKey, PathBuf> = jpegs
        .into_iter()
        .map(|jpeg| (pairing_key(&jpeg), jpeg))
        .collect();
    let mut items: Vec<Item> = raws
        .into_iter()
        .map(|raw| Item::File {
            companion: jpeg_by_basename.remove(&pairing_key(&raw)),
            path: raw,
            voice_memo: None,
        })
        .collect();
    items.extend(jpeg_by_basename.into_values().map(|jpeg| Item::File {
        path: jpeg,
        companion: None,
        voice_memo: None,
    }));
    items.sort_by_key(Item::path);
    items
}

pub(crate) fn preview_error(path: &Path, source: photorig_preview::Error) -> AppError {
    AppError::Preview {
        path: path.to_owned(),
        source,
    }
}

fn decode_full_jpeg_file(path: &Path) -> Result<RgbaImage, AppError> {
    let bytes = std::fs::read(path).map_err(|source| AppError::ReadFile {
        path: path.to_owned(),
        source,
    })?;
    let orientation = jpeg_exif(&bytes).map_or(Orientation::Normal, |info| info.orientation);
    let stored = decode_jpeg(&bytes, None).map_err(|source| preview_error(path, source))?;
    Ok(orient(stored, orientation))
}

fn read_screen_preview(path: &Path) -> photorig_preview::Result<Option<RgbaImage>> {
    let mut file = RawFile::open(path)?;
    let medium = *preview_of(&file.info, PREVIEW_EDGE)?;
    if file.info.full_jpeg() == Some(&medium) {
        return Ok(None);
    }
    decode_upright(&mut file, &medium).map(Some)
}

fn read_full_preview(path: &Path) -> photorig_preview::Result<RgbaImage> {
    let mut file = RawFile::open(path)?;
    let full = *preview_of(&file.info, u32::MAX)?;
    decode_upright(&mut file, &full)
}

fn preview_of(info: &RawInfo, longest_edge: u32) -> photorig_preview::Result<&Preview> {
    info.preview_for(longest_edge)
        .ok_or(photorig_preview::Error::NoPreview)
}

fn decode_upright(file: &mut RawFile, preview: &Preview) -> photorig_preview::Result<RgbaImage> {
    let bytes = file.read(preview)?;
    let stored = preview.decode(&bytes, None)?;
    Ok(orient(stored, file.info.orientation))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_raws_and_lone_jpegs_by_name_and_keeps_the_pair() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.NEF", "b.jpg", "b.WAV", "a.JPG", "notes.txt"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }

        let items = items_in_folder(folder.path()).unwrap();

        let names: Vec<String> = items.iter().map(Item::name).collect();
        assert_eq!(names, ["a.JPG", "b.NEF"]);
        assert_eq!(items[1].companion(), Some(folder.path().join("b.jpg")));
        assert_eq!(items[1].voice_memo(), Some(folder.path().join("b.WAV")));
        assert_eq!(items[0].voice_memo(), None);
    }

    fn touch(folder: &Path, relative: &str) {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn lists_only_the_photos_directly_in_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "top.jpg",
            "2026-12-01/day.NEF",
            "2026-12-01/day.WAV",
            "Export/final.jpg",
            ".hidden/secret.jpg",
        ] {
            touch(folder.path(), name);
        }

        let items = items_in_folder(folder.path()).unwrap();

        let names: Vec<String> = items.iter().map(Item::name).collect();
        assert_eq!(names, ["top.jpg"]);
        assert_eq!(items[0].voice_memo(), None);
    }

    #[test]
    fn a_raw_and_its_jpeg_are_one_item_whatever_the_case_of_their_names() {
        for (raw, jpeg) in [
            ("ND5_0829.NEF", "ND5_0829.jpg"),
            ("ND5_0829.NEF", "ND5_0829.JPG"),
            ("ND5_0829.NEF", "ND5_0829.jpeg"),
            ("ND5_0829.NEF", "ND5_0829.Jpeg"),
            ("ND5_0829.nef", "ND5_0829.JPEG"),
            ("ND5_0829.NEF", "nd5_0829.jpg"),
        ] {
            let folder = tempfile::tempdir().unwrap();
            touch(folder.path(), raw);
            touch(folder.path(), jpeg);

            let items = items_in_folder(folder.path()).unwrap();

            assert_eq!(items.len(), 1, "{raw} + {jpeg}");
            assert_eq!(items[0].name(), raw);
            assert_eq!(items[0].companion(), Some(folder.path().join(jpeg)));
        }
    }

    #[test]
    fn a_jpeg_in_another_folder_does_not_pair_with_a_raw() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), "ND5_0829.NEF");
        touch(folder.path(), "Export/ND5_0829.jpg");

        let items = items_in_folder(folder.path()).unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].companion(), None);
    }

    #[test]
    fn a_voice_memo_attaches_to_its_photo_whatever_the_case_of_its_name() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), "ND5_0829.NEF");
        touch(folder.path(), "nd5_0829.WAV");

        let items = items_in_folder(folder.path()).unwrap();

        assert_eq!(
            items[0].voice_memo(),
            Some(folder.path().join("nd5_0829.WAV"))
        );
    }

    #[test]
    fn a_folder_lists_the_files_in_it_and_not_those_in_its_subfolders() {
        let folder = Path::new("/photos");

        assert!(lists(folder, Path::new("/photos/a.NEF")));
        assert!(!lists(folder, Path::new("/photos/2026-12-01/a.NEF")));
        assert!(!lists(folder, Path::new("/elsewhere/a.NEF")));
    }

    #[test]
    fn reports_a_file_with_no_preview_inside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("empty.NEF");
        std::fs::write(&path, b"II*\0nothing here").unwrap();

        let result = Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
        .thumbnail(320);

        assert!(matches!(result, Err(AppError::Preview { .. })));
    }

    #[test]
    fn counts_as_many_photos_as_it_lists() {
        let folder = tempfile::tempdir().unwrap();
        let names = [
            "a.NEF",
            "a.jpg",
            "b.jpg",
            "b.JPEG",
            "c.nef",
            "C.NEF",
            "d.JPG",
            "D.jpg",
            "e.NEF",
            "f.jpeg",
            "memo.WAV",
            "a.wav",
            "notes.txt",
            "noextension",
        ];
        for name in names {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }
        std::fs::create_dir(folder.path().join("g.jpg")).unwrap();

        let listed = items_in_folder(folder.path()).unwrap().len();

        assert_eq!(photo_count_in_folder(folder.path()).unwrap(), listed);
    }

    #[test]
    fn counting_a_folder_that_cannot_be_listed_fails() {
        let gone = tempfile::tempdir().unwrap().path().to_owned();

        assert!(matches!(
            photo_count_in_folder(&gone),
            Err(AppError::ListFolder { .. })
        ));
    }
}
