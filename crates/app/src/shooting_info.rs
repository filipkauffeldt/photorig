use cull_core::ImageRecord;
use cull_preview::{NefFile, NefInfo};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ShootingInfo {
    pub(crate) size: Option<(u32, u32)>,
    pub(crate) taken: Option<String>,
    pub(crate) camera: Option<String>,
    pub(crate) lens: Option<String>,
}

pub(crate) fn read_shooting_info(record: &mut ImageRecord) -> ShootingInfo {
    let Ok(nef) = NefFile::open(&record.path) else {
        return ShootingInfo::default();
    };
    record.capture_time = nef.info.capture_time;
    record.camera = nef.info.camera.clone();
    describe_nef(&nef.info)
}

fn describe_nef(info: &NefInfo) -> ShootingInfo {
    let size = info
        .full_jpeg()
        .map(|full| match info.orientation.swaps_dimensions() {
            true => (full.height, full.width),
            false => (full.width, full.height),
        });
    ShootingInfo {
        size,
        taken: info
            .capture_time
            .map(|taken| taken.format("%Y-%m-%d %H:%M:%S%.f").to_string()),
        camera: info.camera.model.clone(),
        lens: info.lens.clone(),
    }
}

#[cfg(test)]
mod tests {
    use cull_core::{CameraInfo, Orientation};

    use super::*;

    fn nef_info_with(lens: Option<&str>) -> NefInfo {
        NefInfo {
            capture_time: None,
            camera: CameraInfo::default(),
            orientation: Orientation::Normal,
            lens: lens.map(str::to_owned),
            in_camera_rating: None,
            previews: Vec::new(),
        }
    }

    #[test]
    fn the_lens_row_shows_the_lens_the_file_names() {
        let info = describe_nef(&nef_info_with(Some("24-70mm f/2.8")));

        assert_eq!(info.lens.as_deref(), Some("24-70mm f/2.8"));
        assert_eq!(describe_nef(&nef_info_with(None)).lens, None);
    }
}
