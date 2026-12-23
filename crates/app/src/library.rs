use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{DirEntry, ReadDir};
use std::path::{Path, PathBuf};

use photorig_core::{Orientation, is_heif_path, is_picture_path, is_video_path};
use photorig_preview::{
    LumaImage, Preview, PreviewFormat, RawFile, RawInfo, RgbaImage, decode_jpeg, decode_jpeg_luma,
    is_readable_raw, orient,
};

use crate::clip_picture::decode_clip_picture;
use crate::display_color::DisplayColors;
use crate::error::AppError;
use crate::facts::{is_jpeg, jpeg_exif};
use crate::jpeg_thumbnail::decode_jpeg_thumbnail;
use crate::picture_file;
use crate::synthetic;
use crate::view_text::grouped_thousands;

const PREVIEW_EDGE: u32 = 1600;
const FIRST_SYNTHETIC_NUMBER: u32 = 8330;
const IMAGE_TYPES_NOT_SHOWN: [&str; 16] = [
    "AVIF", "WEBP", "GIF", "BMP", "NRW", "ORF", "RW2", "PEF", "SRW", "3FR", "FFF", "IIQ", "X3F",
    "CRW", "GPR", "RWL",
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

    pub(crate) fn is_picture(&self) -> bool {
        matches!(self, Item::File { path, .. } if is_picture_path(path))
    }

    pub(crate) fn is_heif(&self) -> bool {
        matches!(self, Item::File { path, .. } if is_heif_path(path))
    }

    pub(crate) fn has_no_full_picture(&self) -> bool {
        matches!(self, Item::File { path, .. } if has_no_full_picture(path))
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
        self.thumbnail_while(longest_edge, &|| true)
    }

    // Only a TIFF, PNG or Photoshop file takes long enough to be given up on.
    pub(crate) fn thumbnail_while(
        &self,
        longest_edge: u32,
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic::landscape(
                *index,
                longest_edge,
                longest_edge * 2 / 3,
            )),
            Item::File { path, .. } if is_jpeg(path) => {
                decode_jpeg_thumbnail(path, longest_edge).map(|(image, _)| image)
            }
            Item::File { path, .. } if is_picture_path(path) => {
                decode_upright_picture(path, Some(longest_edge), is_wanted).map(|(image, _)| image)
            }
            Item::File { path, .. } if is_video_path(path) => {
                decode_clip_picture(path, longest_edge).map(|(image, _)| image)
            }
            Item::File { path, .. } => RawFile::open(path)
                .and_then(|mut file| file.render(longest_edge))
                .map_err(|source| preview_error(path, source)),
        }
    }

    pub(crate) fn thumbnail_with_colors(
        &self,
        longest_edge: u32,
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<(RgbaImage, DisplayColors), AppError> {
        match self {
            Item::File { path, .. } if is_jpeg(path) => decode_jpeg_thumbnail(path, longest_edge),
            Item::File { path, .. } if is_picture_path(path) => {
                decode_upright_picture(path, Some(longest_edge), is_wanted)
            }
            Item::File { path, .. } if is_video_path(path) => {
                decode_clip_picture(path, longest_edge)
            }
            _ => Ok((self.thumbnail(longest_edge)?, DisplayColors::of(self))),
        }
    }

    pub(crate) fn preview(&self) -> Result<Option<RgbaImage>, AppError> {
        match self {
            Item::Synthetic(index) => Ok(Some(synthetic_photo(*index, synthetic::PREVIEW_EDGES))),
            Item::File { path, .. }
                if is_jpeg(path) || is_picture_path(path) || is_video_path(path) =>
            {
                Ok(None)
            }
            Item::File { path, .. } => {
                read_screen_preview(path).map_err(|source| preview_error(path, source))
            }
        }
    }

    pub(crate) fn render_shape(&self, longest_edge: u32) -> Option<(u32, u32)> {
        match self {
            Item::File { path, .. } if !is_jpeg(path) && !is_picture_path(path) => {
                read_render_shape(path, longest_edge).ok()
            }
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
            Item::File { path, .. } if is_picture_path(path) => decode_picture_luma(path),
            Item::File { path, .. } => {
                read_full_preview_luma(path).map_err(|source| preview_error(path, source))
            }
        }
    }

    pub(crate) fn full(&self) -> Result<RgbaImage, AppError> {
        self.full_while(&|| true)
    }

    pub(crate) fn full_while(&self, is_wanted: &dyn Fn() -> bool) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic_photo(*index, synthetic::FULL_EDGES)),
            Item::File { path, .. } if is_jpeg(path) => decode_full_jpeg_file(path),
            Item::File { path, .. } if is_picture_path(path) => {
                decode_upright_picture(path, None, is_wanted).map(|(image, _)| image)
            }
            Item::File { path, .. } => {
                read_full_preview(path).map_err(|source| preview_error(path, source))
            }
        }
    }
}

fn decode_upright_picture(
    path: &Path,
    longest_edge: Option<u32>,
    is_wanted: &dyn Fn() -> bool,
) -> Result<(RgbaImage, DisplayColors), AppError> {
    let picture = picture_file::decode_while_wanted(path, longest_edge, is_wanted)
        .map_err(|source| preview_error(path, source))?;
    let colors = DisplayColors::of_profile(picture.icc_profile.as_deref());
    Ok((orient(picture.pixels, picture.orientation), colors))
}

fn decode_picture_luma(path: &Path) -> Result<(LumaImage, Orientation), AppError> {
    let picture = picture_file::decode_while_wanted(path, None, &|| true)
        .map_err(|source| preview_error(path, source))?;
    let stored = &picture.pixels;
    let luma = LumaImage::from_rgba(stored.width, stored.height, &stored.pixels);
    Ok((luma, picture.orientation))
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
    let mut heif_count = 0;
    let mut picture_count = 0;
    let mut raw_stems = HashSet::new();
    let mut jpeg_stems = HashSet::new();
    let mut heif_stems = HashSet::new();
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
        } else if is_heif_path(file) {
            heif_count += 1;
            heif_stems.insert(lowercase_stem(file));
        } else if is_picture_path(file) {
            picture_count += 1;
        }
    }
    let lone_jpeg_count = jpeg_stems.difference(&raw_stems).count();
    let heifs_beside_their_raw = heif_stems
        .intersection(&raw_stems)
        .filter(|stem| !jpeg_stems.contains(*stem))
        .count();
    let paired_count = raw_count + lone_jpeg_count + heif_count - heifs_beside_their_raw;
    Ok(paired_count + video_count + picture_count)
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

// No frame of a video is decoded, only a JPEG the camera stored beside them, and of a HEIF only the
// small stamp beside its picture.
pub(crate) fn has_no_full_picture(path: &Path) -> bool {
    is_video_path(path) || is_heif_path(path)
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
        if let Some(file_type) = not_shown_type(&path) {
            files_not_shown.record(file_type);
        }
    }
    Ok((image_files, voice_memos, files_not_shown))
}

fn is_still_photo(path: &Path) -> bool {
    is_jpeg(path) || is_readable_raw(path) || is_heif_path(path) || is_picture_path(path)
}

fn is_dot_file_name(name: &OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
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
    // A photo of the name gets its memo before an edited picture does, and that before a video.
    for turn in [MemoTurn::Photo, MemoTurn::Picture, MemoTurn::Video] {
        for item in &mut items {
            let Item::File {
                path, voice_memo, ..
            } = item
            else {
                continue;
            };
            if memo_turn_of(path) == turn {
                *voice_memo = memo_by_basename.remove(&pairing_key(path));
            }
        }
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MemoTurn {
    Photo,
    Picture,
    Video,
}

fn memo_turn_of(path: &Path) -> MemoTurn {
    match () {
        () if is_video_path(path) => MemoTurn::Video,
        () if is_picture_path(path) => MemoTurn::Picture,
        () => MemoTurn::Photo,
    }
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
    let (never_paired, stills): (Vec<PathBuf>, Vec<PathBuf>) = paths
        .into_iter()
        .partition(|path| is_video_path(path) || is_picture_path(path));
    let (jpegs, others): (Vec<PathBuf>, Vec<PathBuf>) =
        stills.into_iter().partition(|path| is_jpeg(path));
    let (heifs, raws): (Vec<PathBuf>, Vec<PathBuf>) =
        others.into_iter().partition(|path| is_heif_path(path));
    let mut heifs_by_basename: HashMap<PairingKey, Vec<PathBuf>> = HashMap::new();
    for heif in heifs {
        heifs_by_basename
            .entry(pairing_key(&heif))
            .or_default()
            .push(heif);
    }
    let mut jpeg_by_basename: HashMap<PairingKey, PathBuf> = jpegs
        .into_iter()
        .map(|jpeg| (pairing_key(&jpeg), jpeg))
        .collect();
    let mut items: Vec<Item> = raws
        .into_iter()
        .map(|raw| {
            let key = pairing_key(&raw);
            let heif = || heifs_by_basename.get_mut(&key).and_then(Vec::pop);
            Item::File {
                companion: jpeg_by_basename.remove(&key).or_else(heif),
                path: raw,
                voice_memo: None,
            }
        })
        .collect();
    let on_their_own = (jpeg_by_basename.into_values())
        .chain(heifs_by_basename.into_values().flatten())
        .chain(never_paired);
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
    info.require_preview_for(longest_edge)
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
                &[&["d.HEIC", "e.heif", "f.GIF", "g.BMP", "h.HIF"]],
                2,
                "1 BMP, 1 GIF",
            ),
            (
                &[&[
                    "a.3fr", "b.FFF", "c.iiq", "d.X3F", "e.crw", "f.gpr", "g.RWL",
                ]],
                7,
                "1 3FR, 1 CRW, 1 FFF, 1 GPR, 1 IIQ, 1 RWL, 1 X3F",
            ),
            (
                &[&["c.WEBP", "d.gif", "e.bmp", "f.avif"]],
                4,
                "1 AVIF, 1 BMP, 1 GIF, 1 WEBP",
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
                &[&["._DSC_1.GIF", ".hidden.HEIC", ".a.bmp", "shown.GIF"]],
                1,
                "1 GIF",
            ),
            (&[&["a.NEF", "a.GIF", "a.MOV", "a.BMP"]], 2, "1 BMP, 1 GIF"),
            (
                &[&[
                    "a.xmp",
                    "b.WAV",
                    "c.txt",
                    "README",
                    "unknown.xyz",
                    "folder.GIF/",
                ]],
                0,
                "",
            ),
            (
                &[&["a.NEF", "a.GIF"], &["a.GIF", "b.bmp"]],
                3,
                "2 GIF, 1 BMP",
            ),
        ];

        for &(folders, total, summary) in cases {
            let files_not_shown = files_not_shown_of(folders);
            assert_eq!(files_not_shown.total(), total, "{folders:?}");
            assert_eq!(files_not_shown.type_summary(), summary, "{folders:?}");
        }
    }

    #[test]
    fn a_heif_belongs_to_the_raw_of_its_name_unless_a_jpeg_does() {
        let folder = tempfile::tempdir().unwrap();
        for name in [
            "a.NEF", "a.HIF", "b.CR3", "b.HIF", "b.JPG", "c.HEIC", "c.jpg", "d.heif", "e.NEF",
            "E.hif", "e.heic",
        ] {
            touch(folder.path(), name);
        }

        let items = items_in_folder(folder.path()).unwrap().items;

        let listed: Vec<(String, Option<String>)> = (items.iter())
            .map(|item| (item.name(), item.companion().map(|path| file_name(&path))))
            .collect();
        let of_e = listed
            .iter()
            .find(|(name, _)| name == "e.NEF")
            .and_then(|(_, companion)| companion.clone())
            .unwrap();
        let other_of_e = match of_e.as_str() {
            "E.hif" => "e.heic",
            _ => "E.hif",
        };
        let item =
            |name: &str, companion: Option<&str>| (name.to_owned(), companion.map(str::to_owned));
        let mut expected = vec![
            item("a.NEF", Some("a.HIF")),
            item("b.CR3", Some("b.JPG")),
            item("b.HIF", None),
            item("c.HEIC", None),
            item("c.jpg", None),
            item("d.heif", None),
            item("e.NEF", Some(&of_e)),
            item(other_of_e, None),
        ];
        expected.sort_by_key(|(name, _)| PathBuf::from(name));
        assert_eq!(listed, expected);
        assert_eq!(photo_count_in_folder(folder.path()).unwrap(), items.len());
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

    #[test]
    fn tiff_png_and_photoshop_files_are_photos_of_their_own() {
        let folder = tempfile::tempdir().unwrap();
        let names = [
            "a.NEF", "a.jpg", "a.png", "a.psb", "a.psd", "a.tif", "a.wav", "b.wav", "b.tiff",
        ];
        for name in names {
            touch(folder.path(), name);
        }

        let listing = items_in_folder(folder.path()).unwrap();

        let mut listed: Vec<(String, bool, bool)> = (listing.items.iter())
            .map(|item| {
                (
                    item.name(),
                    item.companion().is_some(),
                    item.voice_memo().is_some(),
                )
            })
            .collect();
        listed.sort();
        let expected = [
            ("a.NEF", true, true),
            ("a.png", false, false),
            ("a.psb", false, false),
            ("a.psd", false, false),
            ("a.tif", false, false),
            ("b.tiff", false, true),
        ]
        .map(|(name, has_jpeg, has_memo)| (name.to_owned(), has_jpeg, has_memo));
        assert_eq!(listed, expected);
        assert_eq!(listing.files_not_shown.total(), 0);
        assert_eq!(
            photo_count_in_folder(folder.path()).unwrap(),
            expected.len()
        );
    }
}
