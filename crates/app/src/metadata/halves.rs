use std::path::Path;
use std::sync::Arc;

use photorig_core::ImageRecord;
use photorig_meta::PhotoMetadata;

pub(crate) type JoinReader =
    Arc<dyn Fn(&Path) -> photorig_meta::Result<PhotoMetadata> + Send + Sync>;

#[derive(Debug)]
pub(crate) struct HalvesRead {
    pub(crate) held: photorig_meta::Result<PhotoMetadata>,
    pub(crate) found: photorig_meta::Result<PhotoMetadata>,
    pub(crate) held_is_the_cameras_jpeg: bool,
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
