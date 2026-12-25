use std::path::Path;
use std::sync::Arc;

use photorig_core::ImageRecord;
use photorig_meta::{CropStatement, PhotoMetadata};

use crate::crop_picture::framing_cut_into;

pub(crate) type JoinReader =
    Arc<dyn Fn(&Path) -> photorig_meta::Result<PhotoMetadata> + Send + Sync>;

#[derive(Debug)]
pub(crate) struct HalvesRead {
    pub(crate) held: photorig_meta::Result<PhotoMetadata>,
    pub(crate) found: photorig_meta::Result<PhotoMetadata>,
    pub(crate) held_is_the_cameras_jpeg: bool,
    pub(crate) jpeg_is_cut_by_the_camera: bool,
}

impl HalvesRead {
    // Nothing for a HEIF, which shares its raw's sidecar.
    pub(crate) fn of(
        partner: &Path,
        partner_is_the_cameras_jpeg: bool,
        pair: &ImageRecord,
        read: &JoinReader,
    ) -> Option<Self> {
        let newcomer = newcomer_of(pair, partner)?;
        let (held, found) = (read(partner), read(newcomer));
        let has_a_crop_to_carry = states_a_crop(&held) || states_a_crop(&found);
        let jpeg_is_cut_by_the_camera = has_a_crop_to_carry
            && (pair.companion.as_deref())
                .is_some_and(|jpeg| framing_cut_into(jpeg, &pair.path).is_some());
        Some(Self {
            held,
            found,
            held_is_the_cameras_jpeg: partner_is_the_cameras_jpeg,
            jpeg_is_cut_by_the_camera,
        })
    }
}

fn states_a_crop(half: &photorig_meta::Result<PhotoMetadata>) -> bool {
    (half.as_ref()).is_ok_and(|metadata| metadata.crop != CropStatement::Unstated)
}

pub(crate) fn newcomer_of<'a>(pair: &'a ImageRecord, partner: &Path) -> Option<&'a Path> {
    let companion = pair.companion_with_own_metadata()?;
    match partner == pair.path {
        true => Some(companion),
        false => Some(&pair.path),
    }
}
