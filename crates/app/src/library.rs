use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cull_core::Orientation;
use cull_preview::{NefFile, NefInfo, Preview, RgbaImage, decode_jpeg, orient};

use crate::error::AppError;
use crate::facts::{is_jpeg, jpeg_exif};
use crate::synthetic;

const PREVIEW_EDGE: u32 = 1600;
const FIRST_SYNTHETIC_NUMBER: u32 = 8330;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Synthetic(u32),
    File {
        path: PathBuf,
        companion: Option<PathBuf>,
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

    pub(crate) fn thumbnail(&self, longest_edge: u32) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic::landscape(
                *index,
                longest_edge,
                longest_edge * 2 / 3,
            )),
            Item::File { path, .. } if is_jpeg(path) => decode_jpeg_file(path, Some(longest_edge)),
            Item::File { path, .. } => NefFile::open(path)
                .and_then(|mut file| file.render(longest_edge))
                .map_err(|source| preview_error(path, source)),
        }
    }

    pub(crate) fn preview(&self) -> Result<Option<RgbaImage>, AppError> {
        match self {
            Item::Synthetic(index) => Ok(Some(synthetic::landscape(*index, 1620, 1080))),
            Item::File { path, .. } if is_jpeg(path) => Ok(None),
            Item::File { path, .. } => {
                read_screen_preview(path).map_err(|source| preview_error(path, source))
            }
        }
    }

    pub(crate) fn full(&self) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic::landscape(*index, 6048, 4024)),
            Item::File { path, .. } if is_jpeg(path) => decode_jpeg_file(path, None),
            Item::File { path, .. } => {
                read_full_preview(path).map_err(|source| preview_error(path, source))
            }
        }
    }
}

pub(crate) fn items_in_folder(folder: &Path) -> Result<Vec<Item>, AppError> {
    let mut image_files = list_image_files(folder)?;
    image_files.sort();
    Ok(pair_jpegs_with_raws(image_files))
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn list_image_files(folder: &Path) -> Result<Vec<PathBuf>, AppError> {
    let entries = std::fs::read_dir(folder).map_err(|source| AppError::ListFolder {
        path: folder.to_owned(),
        source,
    })?;
    Ok(entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| is_jpeg(path) || is_raw(path))
        .collect())
}

fn is_raw(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("nef"))
}

fn pair_jpegs_with_raws(paths: Vec<PathBuf>) -> Vec<Item> {
    let (jpegs, raws): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|path| is_jpeg(path));
    let mut jpeg_by_basename: HashMap<PathBuf, PathBuf> = jpegs
        .into_iter()
        .map(|jpeg| (jpeg.with_extension(""), jpeg))
        .collect();
    let mut items: Vec<Item> = raws
        .into_iter()
        .map(|raw| Item::File {
            companion: jpeg_by_basename.remove(&raw.with_extension("")),
            path: raw,
        })
        .collect();
    items.extend(jpeg_by_basename.into_values().map(|jpeg| Item::File {
        path: jpeg,
        companion: None,
    }));
    items.sort_by_key(Item::path);
    items
}

fn preview_error(path: &Path, source: cull_preview::Error) -> AppError {
    AppError::Preview {
        path: path.to_owned(),
        source,
    }
}

fn decode_jpeg_file(path: &Path, longest_edge: Option<u32>) -> Result<RgbaImage, AppError> {
    let bytes = std::fs::read(path).map_err(|source| AppError::ReadFile {
        path: path.to_owned(),
        source,
    })?;
    let orientation = jpeg_exif(&bytes).map_or(Orientation::Normal, |info| info.orientation);
    let stored = decode_jpeg(&bytes, longest_edge).map_err(|source| preview_error(path, source))?;
    Ok(orient(stored, orientation))
}

fn read_screen_preview(path: &Path) -> cull_preview::Result<Option<RgbaImage>> {
    let mut file = NefFile::open(path)?;
    let medium = *preview_of(&file.info, PREVIEW_EDGE)?;
    if file.info.full_jpeg() == Some(&medium) {
        return Ok(None);
    }
    decode_upright(&mut file, &medium).map(Some)
}

fn read_full_preview(path: &Path) -> cull_preview::Result<RgbaImage> {
    let mut file = NefFile::open(path)?;
    let full = *preview_of(&file.info, u32::MAX)?;
    decode_upright(&mut file, &full)
}

fn preview_of(info: &NefInfo, longest_edge: u32) -> cull_preview::Result<&Preview> {
    info.preview_for(longest_edge)
        .ok_or(cull_preview::Error::NoPreview)
}

fn decode_upright(file: &mut NefFile, preview: &Preview) -> cull_preview::Result<RgbaImage> {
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
        for name in ["b.NEF", "b.jpg", "a.JPG", "notes.txt"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }

        let items = items_in_folder(folder.path()).unwrap();

        let names: Vec<String> = items.iter().map(Item::name).collect();
        assert_eq!(names, ["a.JPG", "b.NEF"]);
        assert_eq!(items[1].companion(), Some(folder.path().join("b.jpg")));
    }

    #[test]
    fn reports_a_file_with_no_preview_inside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("empty.NEF");
        std::fs::write(&path, b"II*\0nothing here").unwrap();

        let result = Item::File {
            path,
            companion: None,
        }
        .thumbnail(320);

        assert!(matches!(result, Err(AppError::Preview { .. })));
    }
}
