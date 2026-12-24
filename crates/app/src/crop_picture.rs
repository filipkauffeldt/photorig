use std::path::Path;

use photorig_core::{ImageId, ImageRecord};
use photorig_preview::{RawFile, jpeg_frame_size};

use crate::facts::{is_jpeg, read_jpeg_header};
use crate::inbox::Post;
use crate::latest_request_worker::LatestRequestWorker;

// Between a camera's own RAW frame, preview and JPEG the shapes differ by under 0.5 %.
const SAME_SHAPE_WITHIN: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum CropRefusal {
    #[error("Can't crop DNG yet")]
    Dng,
    #[error("No picture to crop")]
    NoPicture,
    #[error("Can't crop: the RAW and the JPEG have different shapes")]
    DifferentShapes,
    #[error("Can't crop: the preview doesn't show the whole RAW frame")]
    PreviewNotWholeFrame,
}

pub(crate) struct CropPictureRequest {
    pub(crate) record: ImageRecord,
}

pub(crate) struct CropPictureRead {
    pub(crate) photo: ImageId,
    pub(crate) size: Result<(u32, u32), CropRefusal>,
}

pub(crate) fn crop_picture_worker(
    post: Post<CropPictureRead>,
) -> LatestRequestWorker<CropPictureRequest> {
    LatestRequestWorker::new("crop-picture-read", move |request: CropPictureRequest| {
        post.send(CropPictureRead {
            photo: request.record.id,
            size: read_picture_to_crop(&request.record),
        });
    })
}

pub(crate) fn refusal_by_name(path: &Path) -> Option<CropRefusal> {
    let is_dng = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("dng"));
    is_dng.then_some(CropRefusal::Dng)
}

pub(crate) fn read_picture_to_crop(record: &ImageRecord) -> Result<(u32, u32), CropRefusal> {
    match is_jpeg(&record.path) {
        true => jpeg_size(&record.path),
        false => read_raw_picture_to_crop(record),
    }
}

fn read_raw_picture_to_crop(record: &ImageRecord) -> Result<(u32, u32), CropRefusal> {
    let raw = RawFile::open(&record.path).map_err(|_| CropRefusal::NoPicture)?;
    let preview = raw
        .info
        .full_jpeg()
        .map(|preview| (preview.width, preview.height))
        .filter(|&(width, height)| width > 0 && height > 0)
        .ok_or(CropRefusal::NoPicture)?;
    let frame = raw.info.pixel_size.unwrap_or(preview);
    if !have_the_same_shape(preview, frame) {
        return Err(CropRefusal::PreviewNotWholeFrame);
    }
    let Some(companion) = record.companion.as_deref().filter(|path| is_jpeg(path)) else {
        return Ok(preview);
    };
    let companion_size = jpeg_size(companion)?;
    match have_the_same_shape(companion_size, frame) {
        true => Ok(companion_size),
        false => Err(CropRefusal::DifferentShapes),
    }
}

fn jpeg_size(path: &Path) -> Result<(u32, u32), CropRefusal> {
    read_jpeg_header(path)
        .and_then(|header| jpeg_frame_size(&header))
        .filter(|&(width, height)| width > 0 && height > 0)
        .ok_or(CropRefusal::NoPicture)
}

fn have_the_same_shape(one: (u32, u32), other: (u32, u32)) -> bool {
    let ratio = |(width, height): (u32, u32)| f64::from(width) / f64::from(height);
    (ratio(one) / ratio(other) - 1.0).abs() <= SAME_SHAPE_WITHIN
}

#[cfg(test)]
mod tests {
    use photorig_preview::{RgbaImage, encode_jpeg};

    use super::*;
    use crate::shooting_info::tests::raw_with_recorded_size_and_previews;
    use crate::state::tests::record_named;

    fn jpeg(width: u32, height: u32) -> Vec<u8> {
        let grey = RgbaImage {
            width,
            height,
            pixels: [90, 90, 90, 255].repeat((width * height) as usize),
        };
        encode_jpeg(&grey, 80).unwrap()
    }

    fn raw_and_jpeg(
        frame: (u32, u32),
        preview: (u32, u32),
        companion: Option<(u32, u32)>,
    ) -> Result<(u32, u32), CropRefusal> {
        let folder = tempfile::tempdir().unwrap();
        let mut record = record_named("a");
        record.path = folder.path().join("a.arw");
        let preview = jpeg(preview.0, preview.1);
        let raw = raw_with_recorded_size_and_previews(6, frame, &[&preview]);
        std::fs::write(&record.path, raw).unwrap();
        record.companion = companion.map(|(width, height)| {
            let path = folder.path().join("a.jpg");
            std::fs::write(&path, jpeg(width, height)).unwrap();
            path
        });
        read_picture_to_crop(&record)
    }

    #[test]
    fn a_pair_is_cut_from_its_jpeg_and_a_raw_alone_from_its_preview() {
        assert_eq!(raw_and_jpeg((600, 400), (300, 200), None), Ok((300, 200)));
        assert_eq!(
            raw_and_jpeg((600, 400), (300, 200), Some((150, 100))),
            Ok((150, 100))
        );
    }

    #[test]
    fn a_jpeg_of_another_shape_than_its_raw_refuses_the_crop() {
        assert_eq!(
            raw_and_jpeg((600, 400), (300, 200), Some((160, 90))),
            Err(CropRefusal::DifferentShapes)
        );
    }

    #[test]
    fn a_preview_of_another_shape_than_the_raw_frame_refuses_the_crop() {
        assert_eq!(
            raw_and_jpeg((600, 400), (320, 180), None),
            Err(CropRefusal::PreviewNotWholeFrame)
        );
    }

    #[test]
    fn a_file_without_a_readable_picture_refuses_the_crop() {
        let mut record = record_named("a");
        record.path = "no such folder/a.nef".into();

        assert_eq!(read_picture_to_crop(&record), Err(CropRefusal::NoPicture));
    }
}
