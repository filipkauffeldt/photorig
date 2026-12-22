use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{DirEntry, ReadDir};
use std::path::{Path, PathBuf};

use photorig_core::{Orientation, is_video_path};
use photorig_preview::{
    LumaImage, Preview, PreviewFormat, RawFile, RawInfo, RgbaImage, decode_jpeg, decode_jpeg_luma,
    is_readable_raw, orient,
};

use crate::display_color::DisplayColors;
use crate::error::AppError;
use crate::facts::{is_jpeg, jpeg_exif};
use crate::jpeg_thumbnail::decode_jpeg_thumbnail;
use crate::synthetic;
use crate::view_text::grouped_thousands;

const PREVIEW_EDGE: u32 = 1600;
const FIRST_SYNTHETIC_NUMBER: u32 = 8330;
const HEIF_EXTENSIONS: [&str; 3] = ["heic", "heif", "hif"];
const IMAGE_TYPES_NOT_SHOWN: [&str; 23] = [
    "HEIC", "HEIF", "HIF", "AVIF", "TIF", "TIFF", "PNG", "PSD", "WEBP", "GIF", "BMP", "NRW", "ORF",
    "RW2", "PEF", "SRW", "3FR", "FFF", "IIQ", "X3F", "CRW", "GPR", "RWL",
];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FilesNotShown {
    counts_by_type: BTreeMap<&'static str, usize>,
}

impl FilesNotShown {
    pub(crate) fn total(&self) -> usize {
        self.counts_by_type.values().sum()
    }

    pub(crate) fn type_summary(&self) -> String {
        let mut types: Vec<(&'static str, usize)> = (self.counts_by_type.iter())
            .map(|(&file_type, &count)| (file_type, count))
            .collect();
        types.sort_by(|(first_type, first_count), (second_type, second_count)| {
            second_count
                .cmp(first_count)
                .then_with(|| first_type.cmp(second_type))
        });
        (types.into_iter())
            .map(|(file_type, count)| format!("{} {file_type}", grouped_thousands(count)))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn record(&mut self, file_type: &'static str) {
        *self.counts_by_type.entry(file_type).or_insert(0) += 1;
    }

    fn merge(&mut self, other: Self) {
        for (file_type, count) in other.counts_by_type {
            *self.counts_by_type.entry(file_type).or_insert(0) += count;
        }
    }
}

pub(crate) struct Listing {
    pub(crate) items: Vec<Item>,
    pub(crate) files_not_shown: FilesNotShown,
}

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
    pub(crate) fn is_video(&self) -> bool {
        matches!(self, Item::File { path, .. } if is_video_path(path))
    }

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

    pub(crate) fn render_shape(&self, longest_edge: u32) -> Option<(u32, u32)> {
        match self {
            Item::File { path, .. } if !is_jpeg(path) => read_render_shape(path, longest_edge).ok(),
            _ => None,
        }
    }

    pub(crate) fn full_luma(&self) -> Result<(LumaImage, Orientation), AppError> {
        match self {
            Item::Synthetic(index) => {
                let photo = synthetic_photo(*index, synthetic::FULL_EDGES);
                let luma = LumaImage::from_rgba(photo.width, photo.height, &photo.pixels);
                Ok((luma, Orientation::Normal))
            }
            Item::File { path, .. } if is_jpeg(path) => decode_jpeg_file_luma(path),
            Item::File { path, .. } => {
                read_full_preview_luma(path).map_err(|source| preview_error(path, source))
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

pub(crate) fn items_in_folder(folder: &Path) -> Result<Listing, AppError> {
    let (image_files, voice_memos, files_not_shown) = list_files(folder)?;
    Ok(Listing {
        items: attach_voice_memos(pair_jpegs_with_raws(image_files), voice_memos),
        files_not_shown,
    })
}

pub(crate) fn check_folder_can_be_listed(folder: &Path) -> Result<(), AppError> {
    read_folder(folder).map(drop)
}

pub(crate) fn photo_count_in_folder(folder: &Path) -> Result<usize, AppError> {
    let mut raw_count = 0;
    let mut video_count = 0;
    let mut raw_stems = HashSet::new();
    let mut jpeg_stems = HashSet::new();
    let file_names = (read_folder(folder)?.flatten())
        .filter(|entry| !is_dot_file_name(&entry.file_name()))
        .filter(is_not_a_folder)
        .map(|entry| entry.file_name());
    for file_name in file_names {
        let file = Path::new(&file_name);
        if is_readable_raw(file) {
            raw_count += 1;
            raw_stems.insert(lowercase_stem(file));
        } else if is_jpeg(file) {
            jpeg_stems.insert(lowercase_stem(file));
        } else if is_video_path(file) {
            video_count += 1;
        }
    }
    Ok(raw_count + jpeg_stems.difference(&raw_stems).count() + video_count)
}

pub(crate) fn items_in_folders(folders: &[PathBuf]) -> Result<Listing, AppError> {
    let mut items = Vec::new();
    let mut files_not_shown = FilesNotShown::default();
    for folder in folders {
        let listed = items_in_folder(folder)?;
        items.extend(listed.items);
        files_not_shown.merge(listed.files_not_shown);
    }
    Ok(Listing {
        items,
        files_not_shown,
    })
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

fn list_files(folder: &Path) -> Result<(Vec<PathBuf>, Vec<PathBuf>, FilesNotShown), AppError> {
    let paths: Vec<PathBuf> = (read_folder(folder)?.flatten())
        .filter(|entry| !is_dot_file_name(&entry.file_name()))
        .filter(is_not_a_folder)
        .map(|entry| entry.path())
        .collect();
    let shown_stems: HashSet<String> = (paths.iter())
        .filter(|path| is_still_photo(path))
        .map(|path| lowercase_stem(path))
        .collect();
    let mut image_files = Vec::new();
    let mut voice_memos = Vec::new();
    let mut files_not_shown = FilesNotShown::default();
    for path in paths {
        if is_still_photo(&path) || is_video_path(&path) {
            image_files.push(path);
            continue;
        }
        if is_wav(&path) {
            voice_memos.push(path.clone());
        }
        if is_heif_with_a_shown_photo(&path, &shown_stems) {
            continue;
        }
        if let Some(file_type) = not_shown_type(&path) {
            files_not_shown.record(file_type);
        }
    }
    Ok((image_files, voice_memos, files_not_shown))
}

fn is_still_photo(path: &Path) -> bool {
    is_jpeg(path) || is_readable_raw(path)
}

fn is_dot_file_name(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

fn is_heif_with_a_shown_photo(path: &Path, shown_stems: &HashSet<String>) -> bool {
    let is_heif = path.extension().is_some_and(|extension| {
        (HEIF_EXTENSIONS.into_iter()).any(|heif| extension.eq_ignore_ascii_case(heif))
    });
    is_heif && shown_stems.contains(&lowercase_stem(path))
}

fn not_shown_type(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?;
    (IMAGE_TYPES_NOT_SHOWN.into_iter()).find(|file_type| extension.eq_ignore_ascii_case(file_type))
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
    let mut items = items;
    // A still photo of the name gets its memo before a video does.
    for giving_to_videos in [false, true] {
        for item in &mut items {
            let Item::File {
                path, voice_memo, ..
            } = item
            else {
                continue;
            };
            if is_video_path(path) == giving_to_videos {
                *voice_memo = memo_by_basename.remove(&pairing_key(path));
            }
        }
    }
    items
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
    let (videos, stills): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| is_video_path(path));
    let (jpegs, raws): (Vec<PathBuf>, Vec<PathBuf>) =
        stills.into_iter().partition(|path| is_jpeg(path));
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
    let on_their_own = jpeg_by_basename.into_values().chain(videos);
    items.extend(on_their_own.map(|path| Item::File {
        path,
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
    let (bytes, orientation) = read_jpeg_file(path)?;
    let stored = decode_jpeg(&bytes, None).map_err(|source| preview_error(path, source))?;
    Ok(orient(stored, orientation))
}

fn decode_jpeg_file_luma(path: &Path) -> Result<(LumaImage, Orientation), AppError> {
    let (bytes, orientation) = read_jpeg_file(path)?;
    let stored = decode_jpeg_luma(&bytes).map_err(|source| preview_error(path, source))?;
    Ok((stored, orientation))
}

fn read_jpeg_file(path: &Path) -> Result<(Vec<u8>, Orientation), AppError> {
    let bytes = std::fs::read(path).map_err(|source| AppError::ReadFile {
        path: path.to_owned(),
        source,
    })?;
    let orientation = jpeg_exif(&bytes).map_or(Orientation::Normal, |info| info.orientation);
    Ok((bytes, orientation))
}

fn read_full_preview_luma(path: &Path) -> photorig_preview::Result<(LumaImage, Orientation)> {
    let mut file = RawFile::open(path)?;
    let full = *preview_of(&file.info, u32::MAX)?;
    let bytes = file.read(&full)?;
    let stored = match full.format {
        PreviewFormat::Jpeg => decode_jpeg_luma(&bytes)?,
        PreviewFormat::UncompressedRgb => {
            let picture = full.decode(&bytes, None)?;
            LumaImage::from_rgba(picture.width, picture.height, &picture.pixels)
        }
    };
    Ok((stored, file.info.orientation))
}

fn read_screen_preview(path: &Path) -> photorig_preview::Result<Option<RgbaImage>> {
    let mut file = RawFile::open(path)?;
    let medium = *preview_of(&file.info, PREVIEW_EDGE)?;
    if file.info.full_jpeg() == Some(&medium) {
        return Ok(None);
    }
    decode_upright(&mut file, &medium).map(Some)
}

fn read_render_shape(path: &Path, longest_edge: u32) -> photorig_preview::Result<(u32, u32)> {
    let info = RawFile::open(path)?.info;
    let rendered_from = preview_of(&info, longest_edge)?;
    let (width, height) = (rendered_from.width, rendered_from.height);
    match info.orientation.swaps_dimensions() {
        true => Ok((height, width)),
        false => Ok((width, height)),
    }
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
    use crate::shooting_info::tests::raw_with_recorded_size_and_previews;

    #[test]
    fn a_raws_brightness_is_read_from_its_full_size_preview() {
        let folder = tempfile::tempdir().unwrap();
        let grey_jpeg = |width: u32, height: u32| {
            let picture = RgbaImage {
                width,
                height,
                pixels: vec![90; (width * height * 4) as usize],
            };
            photorig_preview::encode_jpeg(&picture, 60).unwrap()
        };
        let (small, full) = (grey_jpeg(160, 120), grey_jpeg(600, 400));
        let path = folder.path().join("turned.ARW");
        let raw = raw_with_recorded_size_and_previews(6, (600, 400), &[&small, &full]);
        std::fs::write(&path, raw).unwrap();
        let item = Item::File {
            path,
            companion: None,
            voice_memo: None,
        };

        let (luma, orientation) = item.full_luma().unwrap();

        assert_eq!((luma.width, luma.height), (600, 400));
        assert_eq!(orientation, Orientation::Rotate90);
    }

    #[test]
    fn lists_raws_and_lone_jpegs_by_name_and_keeps_the_pair() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.NEF", "b.jpg", "b.WAV", "a.JPG", "notes.txt"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }

        let items = items_in_folder(folder.path()).unwrap().items;

        let names: Vec<String> = items.iter().map(Item::name).collect();
        assert_eq!(names, ["a.JPG", "b.NEF"]);
        assert_eq!(items[1].companion(), Some(folder.path().join("b.jpg")));
        assert_eq!(items[1].voice_memo(), Some(folder.path().join("b.WAV")));
        assert_eq!(items[0].voice_memo(), None);
    }

    fn touch(folder: &Path, relative: &str) {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        match relative.ends_with('/') {
            true => std::fs::create_dir_all(&path).unwrap(),
            false => std::fs::write(path, b"").unwrap(),
        }
    }

    fn files_not_shown_of(folders: &[&[&str]]) -> FilesNotShown {
        let directories: Vec<tempfile::TempDir> = (folders.iter())
            .map(|names| {
                let folder = tempfile::tempdir().unwrap();
                for name in *names {
                    touch(folder.path(), name);
                }
                folder
            })
            .collect();
        let paths: Vec<PathBuf> = (directories.iter())
            .map(|folder| folder.path().to_owned())
            .collect();
        items_in_folders(&paths).unwrap().files_not_shown
    }

    #[test]
    fn counts_only_image_and_video_files_that_are_not_shown() {
        let cases: &[(&[&[&str]], usize, &str)] = &[
            (&[&["a.NEF", "b.JPG", "c.jpeg"]], 0, ""),
            (
                &[&[
                    "a.nrw", "b.orf", "c.RW2", "d.pef", "e.srw", "f.arw", "g.cr2",
                ]],
                0,
                "",
            ),
            (
                &[&["d.HEIC", "e.heic", "f.TIF", "g.TIFF"]],
                4,
                "2 HEIC, 1 TIF, 1 TIFF",
            ),
            (
                &[&[
                    "a.3fr", "b.FFF", "c.iiq", "d.X3F", "e.crw", "f.gpr", "g.RWL",
                ]],
                7,
                "1 3FR, 1 CRW, 1 FFF, 1 GPR, 1 IIQ, 1 RWL, 1 X3F",
            ),
            (
                &[&[
                    "a.png", "b.psd", "c.WEBP", "d.gif", "e.bmp", "f.avif", "g.heif", "h.HIF",
                ]],
                8,
                "1 AVIF, 1 BMP, 1 GIF, 1 HEIF, 1 HIF, 1 PNG, 1 PSD, 1 WEBP",
            ),
            (
                &[&[
                    "a.mp4", "b.M4V", "c.avi", "d.mts", "e.M2TS", "f.mxf", "g.crm", "h.nev",
                    "i.R3D", "j.braw",
                ]],
                0,
                "",
            ),
            (
                &[&["._DSC_1.PNG", ".hidden.HEIC", ".a.psd", "shown.PNG"]],
                1,
                "1 PNG",
            ),
            (
                &[&[
                    "a.NEF",
                    "a.HEIC",
                    "b.jpg",
                    "B.heif",
                    "c.dng",
                    "c.HIF",
                    "c.png",
                    "DSC_1.NEF",
                    "dsc_1.Heic",
                ]],
                1,
                "1 PNG",
            ),
            (
                &[&["solo.HEIC", "other.NEF", "solo.PNG"]],
                2,
                "1 HEIC, 1 PNG",
            ),
            (&[&["a.x3f", "a.HEIC"]], 2, "1 HEIC, 1 X3F"),
            (&[&["a.NEF", "a.TIF", "a.MOV", "a.PNG"]], 2, "1 PNG, 1 TIF"),
            (
                &[&[
                    "a.xmp",
                    "b.WAV",
                    "c.txt",
                    "README",
                    "unknown.xyz",
                    "folder.PNG/",
                ]],
                0,
                "",
            ),
            (
                &[
                    &["a.NEF", "a.HEIC", "clip.HEIC", "clip.MOV"],
                    &["a.HEIC", "b.png"],
                ],
                3,
                "2 HEIC, 1 PNG",
            ),
        ];

        for &(folders, total, summary) in cases {
            let files_not_shown = files_not_shown_of(folders);
            assert_eq!(files_not_shown.total(), total, "{folders:?}");
            assert_eq!(files_not_shown.type_summary(), summary, "{folders:?}");
        }
    }

    #[test]
    fn lists_videos_on_their_own_and_gives_a_voice_memo_to_the_photo_before_them() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "a.MOV", "a.NEF", "a.jpg", "a.WAV", "b.mp4", "b.WAV", "c.JPG", "c.MP4",
        ] {
            touch(folder.path(), name);
        }

        let items = items_in_folder(folder.path()).unwrap().items;

        let listed: Vec<_> = (items.iter())
            .map(|item| {
                let belongs = |file: Option<PathBuf>| file.map(|path| file_name(&path));
                (
                    item.name(),
                    belongs(item.companion()),
                    belongs(item.voice_memo()),
                )
            })
            .collect();
        let item = |name: &str, companion: Option<&str>, memo: Option<&str>| {
            (
                name.to_owned(),
                companion.map(str::to_owned),
                memo.map(str::to_owned),
            )
        };
        assert_eq!(
            listed,
            [
                item("a.MOV", None, None),
                item("a.NEF", Some("a.jpg"), Some("a.WAV")),
                item("b.mp4", None, Some("b.WAV")),
                item("c.JPG", None, None),
                item("c.MP4", None, None),
            ]
        );
        assert_eq!(photo_count_in_folder(folder.path()).unwrap(), items.len());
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

        let items = items_in_folder(folder.path()).unwrap().items;

        let names: Vec<String> = items.iter().map(Item::name).collect();
        assert_eq!(names, ["top.jpg"]);
        assert_eq!(items[0].voice_memo(), None);
    }

    #[test]
    fn skips_dot_prefixed_files_as_photos_voice_memos_and_folder_counts() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "._DSC0001.NEF",
            "._DSC0001.WAV",
            ".hidden.jpg",
            ".hidden.WAV",
            "._DSC0001.HEIC",
            ".hidden.MOV",
            "DSC0001.NEF",
            "DSC0001.WAV",
            "DSC0002.NEF",
        ] {
            touch(folder.path(), name);
        }

        let listed = items_in_folder(folder.path()).unwrap();

        let names: Vec<String> = listed.items.iter().map(Item::name).collect();
        assert_eq!(names, ["DSC0001.NEF", "DSC0002.NEF"]);
        assert_eq!(
            listed.items[0].voice_memo(),
            Some(folder.path().join("DSC0001.WAV"))
        );
        assert_eq!(listed.items[1].voice_memo(), None);
        assert_eq!(listed.files_not_shown.total(), 0);
        assert_eq!(photo_count_in_folder(folder.path()).unwrap(), 2);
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

            let items = items_in_folder(folder.path()).unwrap().items;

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

        let items = items_in_folder(folder.path()).unwrap().items;

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].companion(), None);
    }

    #[test]
    fn a_voice_memo_attaches_to_its_photo_whatever_the_case_of_its_name() {
        let folder = tempfile::tempdir().unwrap();
        touch(folder.path(), "ND5_0829.NEF");
        touch(folder.path(), "nd5_0829.WAV");

        let items = items_in_folder(folder.path()).unwrap().items;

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

        let listed = items_in_folder(folder.path()).unwrap().items.len();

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
