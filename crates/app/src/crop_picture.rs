use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use photorig_core::{ImageId, ImageRecord};
use photorig_meta::{
    Crop, DngCropRefusal, MetadataChange, MetadataPart, camera_crop, dng_crop_refusal,
};
use photorig_preview::{RawFile, RawInfo, jpeg_frame_size};

use crate::facts::{is_jpeg, read_camera_crop, read_jpeg_header};
use crate::inbox::Post;
use crate::latest_request_worker::LatestRequestWorker;

// Between a camera's own RAW frame, preview and JPEG the shapes differ by under 0.5 %.
const SAME_SHAPE_WITHIN: f64 = 0.01;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, thiserror::Error)]
pub(crate) enum CropRefusal {
    #[error("No picture to crop")]
    NoPicture,
    #[error("Can't crop: the RAW and the JPEG have different shapes")]
    DifferentShapes,
    #[error("Can't crop: the preview doesn't show the whole RAW frame")]
    PreviewNotWholeFrame,
    #[error("Can't crop: this preview is already cropped")]
    PreviewAlreadyCropped,
    #[error("Can't crop: the preview may already be cropped")]
    PreviewMayBeCropped,
    #[error("Can't crop: the crop is part of the image")]
    CropAlreadyApplied,
}

pub(crate) struct CropPictureRequest {
    pub(crate) record: ImageRecord,
}

pub(crate) struct CropPictureRead {
    pub(crate) photo: ImageId,
    pub(crate) size: Result<(u32, u32), CropRefusal>,
    pub(crate) camera_crop: Option<Crop>,
}

pub(crate) fn crop_picture_worker(
    post: Post<CropPictureRead>,
) -> LatestRequestWorker<CropPictureRequest> {
    LatestRequestWorker::new("crop-picture-read", move |request: CropPictureRequest| {
        post.send(read_for_the_crop_tool(&request.record));
    })
}

pub(crate) fn read_for_the_crop_tool(record: &ImageRecord) -> CropPictureRead {
    CropPictureRead {
        photo: record.id,
        size: read_picture_to_crop(record),
        camera_crop: read_camera_crop(&record.path),
    }
}

// why: what is wrong with a DNG's preview only reading it can tell; none for any other file
fn dng_refusal(path: &Path) -> Option<CropRefusal> {
    dng_crop_refusal(path).map(|refusal| match refusal {
        DngCropRefusal::NoWholePreview => CropRefusal::PreviewNotWholeFrame,
        DngCropRefusal::PreviewAlreadyCropped => CropRefusal::PreviewAlreadyCropped,
        DngCropRefusal::PreviewMayBeCropped => CropRefusal::PreviewMayBeCropped,
        DngCropRefusal::CropAlreadyApplied => CropRefusal::CropAlreadyApplied,
    })
}

pub(crate) fn read_picture_to_crop(record: &ImageRecord) -> Result<(u32, u32), CropRefusal> {
    if let Some(refusal) = dng_refusal(&record.path) {
        return Err(refusal);
    }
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
    if have_the_same_shape(companion_size, frame) {
        return Ok(companion_size);
    }
    match framing_cut_into(companion, &record.path) {
        Some(_) => Ok(preview),
        None => Err(CropRefusal::DifferentShapes),
    }
}

// why: a camera set to another shape cuts its JPEG itself and leaves the raw whole
pub(crate) fn framing_cut_into(jpeg: &Path, raw: &Path) -> Option<Crop> {
    let mut file = BufReader::new(File::open(raw).ok()?);
    let info = RawInfo::from_reader(&mut file).ok()?;
    let framing = camera_crop(raw, &mut file, &info)?;
    let full_jpeg = info.full_jpeg().map(|full| (full.width, full.height));
    let frame = info.pixel_size.or(full_jpeg)?;
    is_cut_to(framing, frame, jpeg_size(jpeg).ok()?).then_some(framing)
}

// why: a crop is a part of the raw's frame, which a JPEG the camera cut does not show
pub(crate) fn without_a_crop_of_the_raw(
    change: MetadataChange,
    jpeg: &Path,
    raw: &Path,
) -> MetadataChange {
    let is_cut = change.changes(MetadataPart::Crop) && framing_cut_into(jpeg, raw).is_some();
    match is_cut {
        true => change.without(MetadataPart::Crop),
        false => change,
    }
}

fn is_cut_to(framing: Crop, frame: (u32, u32), jpeg: (u32, u32)) -> bool {
    let framed = |length: u32, start: f32, end: f32| ((end - start) * length as f32).round() as u32;
    let framed_part = (
        framed(frame.0, framing.left, framing.right),
        framed(frame.1, framing.top, framing.bottom),
    );
    !have_the_same_shape(jpeg, frame) && have_the_same_shape(jpeg, framed_part)
}

fn jpeg_size(path: &Path) -> Result<(u32, u32), CropRefusal> {
    read_jpeg_header(path)
        .and_then(|header| jpeg_frame_size(&header))
        .filter(|&(width, height)| width > 0 && height > 0)
        .ok_or(CropRefusal::NoPicture)
}

pub(crate) fn have_the_same_shape(one: (u32, u32), other: (u32, u32)) -> bool {
    let ratio = |(width, height): (u32, u32)| f64::from(width) / f64::from(height);
    (ratio(one) / ratio(other) - 1.0).abs() <= SAME_SHAPE_WITHIN
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use photorig_preview::{RgbaImage, encode_jpeg};

    use super::*;
    use crate::facts::tests::dng_framed_in_the_middle;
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

    // why: a camera set to another shape keeps the raw whole and cuts only the JPEG
    pub(crate) fn framed_pair(folder: &Path) -> [PathBuf; 2] {
        let pair = [folder.join("a.DNG"), folder.join("a.jpg")];
        std::fs::write(&pair[0], dng_framed_in_the_middle(1)).unwrap();
        std::fs::write(&pair[1], jpeg(360, 320)).unwrap();
        pair
    }

    pub(crate) fn dng_with_preview(folder: &Path, (width, height): (u32, u32)) -> PathBuf {
        let path = folder.join("a.DNG");
        let preview = jpeg(width, height);
        let dng = raw_with_recorded_size_and_previews(1, (600, 400), &[&preview]);
        std::fs::write(&path, dng).unwrap();
        path
    }

    pub(crate) const WIDE_CROP: Crop = Crop {
        left: 0.0,
        top: 0.0775,
        right: 1.0,
        bottom: 0.9225,
        angle_degrees: 0.0,
    };

    pub(crate) fn dng_with_the_wide_crop_cut_into_its_preview(folder: &Path) -> PathBuf {
        let path = dng_with_preview(folder, (600, 338));
        let sidecar = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
            <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
            <rdf:Description xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
                crs:HasCrop="True" crs:CropLeft="0" crs:CropTop="0.0775" crs:CropRight="1"
                crs:CropBottom="0.9225" crs:CropAngle="0"/>
            </rdf:RDF></x:xmpmeta>"#;
        std::fs::write(folder.join("a.xmp"), sidecar).unwrap();
        path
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
