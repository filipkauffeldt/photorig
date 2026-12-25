//! The crop a camera recorded beside its raw, which a photo is shown with while neither the file
//! nor its sidecar states one.

use std::io::{Read, Seek};
use std::path::Path;

use photorig_preview::RawInfo;

use crate::crop::Crop;
use crate::dng_crop::check_that_the_preview_takes_a_crop;
use crate::paths::is_dng_path;
use crate::tiff::blocks_of;

/// `file` and `info` are of `raw`, already read. A DNG's counts only where a crop of its own
/// could be drawn on its preview.
pub fn camera_crop(raw: &Path, file: &mut (impl Read + Seek), info: &RawInfo) -> Option<Crop> {
    let framing = info.framing?;
    let crop = Crop {
        left: framing.left,
        top: framing.top,
        right: framing.right,
        bottom: framing.bottom,
        angle_degrees: 0.0,
    }
    .as_written()?;
    if !is_dng_path(raw) {
        return Some(crop);
    }
    let blocks = blocks_of(file).ok()?;
    check_that_the_preview_takes_a_crop(info, &blocks, Some(crop)).ok()?;
    Some(crop)
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use super::*;
    use crate::dng_crop::tests::dng_showing_with;
    use crate::tiff::tests::{dng_beside, packet};

    fn camera_crop_of_a_dng(preview: (u32, u32), top_left_bottom_right: [u32; 4]) -> Option<Crop> {
        let file = dng_showing_with(
            preview,
            "A camera",
            "2026:12:01 10:00:00Z",
            &packet(""),
            Some(top_left_bottom_right),
        );
        let (_folder, path) = dng_beside(&file, None);
        let mut file = File::open(&path).unwrap();
        let info = RawInfo::from_reader(&mut file).unwrap();
        camera_crop(&path, &mut file, &info)
    }

    #[test]
    fn a_dngs_user_crop_counts_where_its_preview_shows_more_than_it() {
        let whole_preview = camera_crop_of_a_dng((1500, 1000), [10, 20, 90, 80]);
        let cut_preview = camera_crop_of_a_dng((1600, 900), [8, 0, 92, 100]);

        assert_eq!(
            whole_preview.map(|crop| (crop.left, crop.top, crop.right, crop.bottom)),
            Some((0.2, 0.1, 0.8, 0.9))
        );
        assert_eq!(cut_preview, None);
    }
}
