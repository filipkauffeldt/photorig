use std::path::Path;
use std::sync::Arc;

use photorig_core::ImageRecord;
use photorig_meta::PhotoMetadata;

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
        Some(Self {
            held: read(partner),
            found: read(newcomer),
            held_is_the_cameras_jpeg: partner_is_the_cameras_jpeg,
            jpeg_is_cut_by_the_camera: (pair.companion.as_deref())
                .is_some_and(|jpeg| framing_cut_into(jpeg, &pair.path).is_some()),
        })
    }
}

pub(crate) fn newcomer_of<'a>(pair: &'a ImageRecord, partner: &Path) -> Option<&'a Path> {
    let companion = pair.companion_with_own_metadata()?;
    match partner == pair.path {
        true => Some(companion),
        false => Some(&pair.path),
    }
}
