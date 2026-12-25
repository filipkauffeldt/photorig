use std::path::Path;

use photorig_core::{is_heif_path, is_picture_path, is_video_path};
use photorig_meta::{Crop, CropStatement};

use crate::facts::{is_jpeg, read_camera_crop};

pub(crate) fn is_cropped_on_export(path: &Path) -> bool {
    !(is_video_path(path) || is_heif_path(path) || is_picture_path(path))
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct HeldCrop {
    pub(crate) stated: CropStatement,
    pub(crate) camera: Option<Crop>,
}

impl HeldCrop {
    pub(crate) fn shown(self) -> Option<Crop> {
        self.stated.or_camera(self.camera)
    }

    // why: a RAW copied as it is still holds the camera's framing, so only a resized one is cut to it
    pub(crate) fn cut_by_export(self, is_resized: bool) -> Option<Crop> {
        match is_resized {
            true => self.shown(),
            false => self.stated.stated_crop(),
        }
    }

    pub(crate) fn of_file_to_export(self, file: &Path, is_resized: bool) -> Option<Crop> {
        let held = match is_resized {
            true => self.with_the_framing_read_from(file),
            false => self,
        };
        held.cut_by_export(is_resized)
    }

    pub(crate) fn of_file_to_send(self, file: &Path) -> Option<Crop> {
        self.with_the_framing_read_from(file).shown()
    }

    // why: a photo can be sent before its header has been read, and a camera cuts its JPEG itself
    fn with_the_framing_read_from(self, file: &Path) -> Self {
        let camera = match self.stated {
            _ if is_jpeg(file) => None,
            CropStatement::Unstated => self.camera.or_else(|| read_camera_crop(file)),
            CropStatement::NoCrop | CropStatement::Cropped(_) => None,
        };
        Self { camera, ..self }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::tests::{FRAMED_IN_THE_MIDDLE, dng_framed_in_the_middle};

    #[test]
    fn a_photo_sent_before_its_header_is_read_is_cut_as_one_sent_after() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("a.DNG");
        std::fs::write(&raw, dng_framed_in_the_middle(1)).unwrap();
        let unread = HeldCrop::default();
        let read = HeldCrop {
            camera: Some(FRAMED_IN_THE_MIDDLE),
            ..unread
        };
        let removed = HeldCrop {
            stated: CropStatement::NoCrop,
            ..unread
        };

        assert_eq!(unread.of_file_to_send(&raw), read.of_file_to_send(&raw));
        assert_eq!(read.of_file_to_send(&raw), Some(FRAMED_IN_THE_MIDDLE));
        assert_eq!(removed.of_file_to_send(&raw), None);
    }
}
