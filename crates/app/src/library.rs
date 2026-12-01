use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use cull_core::Orientation;

use crate::decode::{self, RgbaImage};
use crate::embedded::{self, EmbeddedJpeg};
use crate::error::AppError;
use crate::synthetic;

pub(crate) const THUMBNAIL_EDGE: u32 = 320;
const PREVIEW_EDGE: u32 = 1600;
const THUMBNAIL_PREFIX_BYTES: u64 = 1 << 20;
const FIRST_SYNTHETIC_NUMBER: u32 = 8330;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Synthetic(u32),
    File(PathBuf),
}

impl Item {
    pub(crate) fn name(&self) -> String {
        match self {
            Item::Synthetic(index) => format!("_DSC{:04}.NEF", FIRST_SYNTHETIC_NUMBER + index),
            Item::File(path) => file_name(path),
        }
    }

    pub(crate) fn path(&self) -> PathBuf {
        match self {
            Item::Synthetic(_) => PathBuf::from(self.name()),
            Item::File(path) => path.clone(),
        }
    }

    pub(crate) fn thumbnail(&self) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic::landscape(*index, THUMBNAIL_EDGE, 213)),
            Item::File(path) => {
                let file = read_leading_jpegs(path, THUMBNAIL_EDGE)?;
                let source = file.smallest_at_least(THUMBNAIL_EDGE)?;
                decode::shrink_to_edge(file.decode_upright(source)?, THUMBNAIL_EDGE)
            }
        }
    }

    pub(crate) fn preview(&self) -> Result<Option<RgbaImage>, AppError> {
        match self {
            Item::Synthetic(index) => Ok(Some(synthetic::landscape(*index, 1620, 1080))),
            Item::File(path) => {
                let file = read_all_jpegs(path)?;
                let medium = file.smallest_at_least(PREVIEW_EDGE)?;
                if medium == file.largest()? {
                    return Ok(None);
                }
                file.decode_upright(medium).map(Some)
            }
        }
    }

    pub(crate) fn full(&self) -> Result<RgbaImage, AppError> {
        match self {
            Item::Synthetic(index) => Ok(synthetic::landscape(*index, 6048, 4024)),
            Item::File(path) => {
                let file = read_all_jpegs(path)?;
                file.decode_upright(file.largest()?)
            }
        }
    }
}

pub(crate) fn items_in_folder(folder: &Path) -> Result<Vec<Item>, AppError> {
    let mut image_files = list_image_files(folder)?;
    image_files.sort();
    let without_companions = drop_jpegs_paired_with_raws(image_files);
    Ok(without_companions.into_iter().map(Item::File).collect())
}

fn list_image_files(folder: &Path) -> Result<Vec<PathBuf>, AppError> {
    let entries = std::fs::read_dir(folder).map_err(|source| AppError::ListFolder {
        path: folder.to_owned(),
        source,
    })?;
    Ok(entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| is_jpeg(path) || has_extension(path, "nef"))
        .collect())
}

fn drop_jpegs_paired_with_raws(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let raw_basenames: HashSet<PathBuf> = paths
        .iter()
        .filter(|path| !is_jpeg(path))
        .map(|path| path.with_extension(""))
        .collect();
    paths
        .into_iter()
        .filter(|path| !is_jpeg(path) || !raw_basenames.contains(&path.with_extension("")))
        .collect()
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn has_extension(path: &Path, wanted: &str) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case(wanted))
}

fn is_jpeg(path: &Path) -> bool {
    has_extension(path, "jpg") || has_extension(path, "jpeg")
}

struct FileJpegs {
    path: PathBuf,
    bytes: Vec<u8>,
    jpegs: Vec<EmbeddedJpeg>,
    raw_orientation: Option<Orientation>,
}

impl FileJpegs {
    fn largest(&self) -> Result<EmbeddedJpeg, AppError> {
        self.jpegs
            .iter()
            .copied()
            .max_by_key(EmbeddedJpeg::longest_edge)
            .ok_or_else(|| AppError::NoEmbeddedJpeg {
                path: self.path.clone(),
            })
    }

    fn smallest_at_least(&self, edge: u32) -> Result<EmbeddedJpeg, AppError> {
        let smallest_large_enough = self
            .jpegs
            .iter()
            .copied()
            .filter(|jpeg| jpeg.longest_edge() >= edge)
            .min_by_key(EmbeddedJpeg::longest_edge);
        match smallest_large_enough {
            Some(jpeg) => Ok(jpeg),
            None => self.largest(),
        }
    }

    fn decode_upright(&self, jpeg: EmbeddedJpeg) -> Result<RgbaImage, AppError> {
        let encoded = jpeg.slice_of(&self.bytes);
        let orientation = self
            .raw_orientation
            .or_else(|| embedded::jpeg_orientation(encoded))
            .unwrap_or_default();
        Ok(decode::turn_upright(
            decode::decode_jpeg(encoded)?,
            orientation,
        ))
    }
}

fn read_leading_jpegs(path: &Path, wanted_edge: u32) -> Result<FileJpegs, AppError> {
    if is_jpeg(path) {
        return read_all_jpegs(path);
    }
    let prefix = read_bytes(path, THUMBNAIL_PREFIX_BYTES)?;
    let jpegs = embedded::complete_jpegs(&prefix);
    if jpegs.iter().any(|jpeg| jpeg.longest_edge() >= wanted_edge) {
        return Ok(file_jpegs(path, prefix, jpegs));
    }
    read_all_jpegs(path)
}

fn read_all_jpegs(path: &Path) -> Result<FileJpegs, AppError> {
    let bytes = read_bytes(path, u64::MAX)?;
    let jpegs = embedded::complete_jpegs(&bytes);
    Ok(file_jpegs(path, bytes, jpegs))
}

fn file_jpegs(path: &Path, bytes: Vec<u8>, jpegs: Vec<EmbeddedJpeg>) -> FileJpegs {
    let raw_orientation = (!is_jpeg(path))
        .then(|| embedded::tiff_orientation(&bytes))
        .flatten();
    FileJpegs {
        path: path.to_owned(),
        bytes,
        jpegs,
        raw_orientation,
    }
}

fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, AppError> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(limit).read_to_end(&mut bytes))
        .map_err(|source| AppError::ReadFile {
            path: path.to_owned(),
            source,
        })?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_raws_and_lone_jpegs_by_name() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["b.NEF", "b.jpg", "a.JPG", "notes.txt"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }

        let names: Vec<String> = items_in_folder(folder.path())
            .unwrap()
            .iter()
            .map(Item::name)
            .collect();

        assert_eq!(names, ["a.JPG", "b.NEF"]);
    }

    #[test]
    fn reports_a_file_with_no_jpeg_inside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("empty.NEF");
        std::fs::write(&path, b"II*\0nothing here").unwrap();

        let result = Item::File(path).thumbnail();

        assert!(matches!(result, Err(AppError::NoEmbeddedJpeg { .. })));
    }
}
