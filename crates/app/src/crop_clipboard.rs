use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

use photorig_core::{ImageId, ImageRecord, Orientation};
use photorig_meta::Crop;

use crate::contained_panic::contain_a_panic;
use crate::crop_geometry::{crop_from_rectangle_in_picture, crop_rectangle_in_picture};
use crate::crop_picture::{CropRefusal, have_the_same_shape};
use crate::facts::read_capture_facts;
use crate::inbox::Post;
use crate::view_text::counted;
use crate::work_gate::WorkGate;

pub(crate) type SizeReader = fn(&ImageRecord) -> Result<(u32, u32), CropRefusal>;

#[derive(Clone)]
pub(crate) struct CopiedCrop {
    crop: Crop,
    orientation: Orientation,
    source: ImageRecord,
    read_size: SizeReader,
    stored_size: Arc<OnceLock<Result<(u32, u32), CropRefusal>>>,
}

impl CopiedCrop {
    pub(crate) fn new(
        crop: Crop,
        orientation: Orientation,
        source: ImageRecord,
        read_size: SizeReader,
    ) -> Self {
        Self {
            crop,
            orientation,
            source,
            read_size,
            stored_size: Arc::default(),
        }
    }

    pub(crate) fn source_size(&self) -> Result<(u32, u32), CropRefusal> {
        *self
            .stored_size
            .get_or_init(|| read_containing_a_panic(&self.source, self.read_size))
    }

    pub(crate) fn source_size_if_read(&self) -> Option<Result<(u32, u32), CropRefusal>> {
        self.stored_size.get().copied()
    }

    pub(crate) fn size_reader(&self) -> SizeReader {
        self.read_size
    }

    // A sidecar can hold a crop with no area, which shows as no crop.
    pub(crate) fn frames_something(&self, stored_size: (u32, u32)) -> bool {
        let aspect = shown_aspect(self.orientation, stored_size);
        crop_rectangle_in_picture(self.crop, self.orientation, aspect, 1.0).is_some()
    }

    // The crop which shows on the target where the copied one shows on its source, or none if the
    // two pictures are shown in different shapes.
    pub(crate) fn on(
        &self,
        orientation: Orientation,
        stored_size: (u32, u32),
        source_stored_size: (u32, u32),
    ) -> Option<Crop> {
        let source_shape = as_shown(self.orientation, source_stored_size);
        if !have_the_same_shape(source_shape, as_shown(orientation, stored_size)) {
            return None;
        }
        // Going through the screen and back would move the last decimal.
        if orientation == self.orientation {
            return Some(self.crop);
        }
        let aspect = shown_aspect(self.orientation, source_stored_size);
        let rectangle = crop_rectangle_in_picture(self.crop, self.orientation, aspect, 1.0)?;
        Some(crop_from_rectangle_in_picture(
            rectangle,
            orientation,
            aspect,
            1.0,
        ))
    }
}

fn as_shown(orientation: Orientation, (width, height): (u32, u32)) -> (u32, u32) {
    match orientation.swaps_dimensions() {
        true => (height, width),
        false => (width, height),
    }
}

fn shown_aspect(orientation: Orientation, stored_size: (u32, u32)) -> f32 {
    let (width, height) = as_shown(orientation, stored_size);
    width as f32 / height as f32
}

pub(crate) struct TargetRead {
    pub(crate) photo: ImageId,
    pub(crate) stored_size: Result<(u32, u32), CropRefusal>,
    // Only of a photo whose capture facts have not been read yet.
    pub(crate) camera_orientation: Option<Orientation>,
}

pub(crate) fn read_target(record: &ImageRecord, read_size: SizeReader) -> TargetRead {
    TargetRead {
        photo: record.id,
        stored_size: read_containing_a_panic(record, read_size),
        camera_orientation: record
            .capture_time
            .is_none()
            .then(|| read_capture_facts(&record.path).orientation),
    }
}

// A read which never answered would leave the paste waiting for it.
fn read_containing_a_panic(
    record: &ImageRecord,
    read_size: SizeReader,
) -> Result<(u32, u32), CropRefusal> {
    contain_a_panic(|| read_size(record)).unwrap_or(Err(CropRefusal::NoPicture))
}

// The thread stops once nobody holds the receiving end.
pub(crate) fn read_targets_in_background(
    copied: CopiedCrop,
    targets: Vec<ImageRecord>,
    gate: WorkGate,
    post: Post<TargetRead>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("crop-paste-sizes".into())
        .spawn(move || {
            // Every target read is compared with the source, so it is read first.
            let _read_and_kept = copied.source_size();
            for record in targets {
                gate.wait_while_held();
                if !post.delivers(read_target(&record, copied.size_reader())) {
                    return;
                }
            }
        })?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum SkipReason {
    Video,
    Refused(CropRefusal),
    DifferentShape,
    UnreadableMetadata,
}

impl SkipReason {
    fn words(self) -> &'static str {
        match self {
            SkipReason::Video => "video",
            SkipReason::Refused(CropRefusal::NoPicture) => "no picture",
            SkipReason::Refused(CropRefusal::DifferentShapes) => "RAW and JPEG differ",
            SkipReason::Refused(CropRefusal::PreviewNotWholeFrame) => "partial preview",
            SkipReason::Refused(
                CropRefusal::PreviewAlreadyCropped | CropRefusal::PreviewMayBeCropped,
            ) => "preview already cropped",
            SkipReason::Refused(CropRefusal::CropAlreadyApplied) => "crop part of the image",
            SkipReason::DifferentShape => "different shape",
            SkipReason::UnreadableMetadata => "unreadable metadata",
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Skipped {
    count: usize,
    reasons: BTreeSet<SkipReason>,
}

impl Skipped {
    pub(crate) fn add(&mut self, reason: SkipReason) {
        self.count += 1;
        self.reasons.insert(reason);
    }
}

pub(crate) fn pasted_message(pasted: usize, skipped: &Skipped, crop_is_hidden: bool) -> String {
    let mut message = match pasted {
        0 => "No crop pasted".to_owned(),
        _ => format!("Pasted crop to {}", counted(pasted, "photo")),
    };
    if skipped.count > 0 {
        let mut reasons: Vec<&str> = skipped
            .reasons
            .iter()
            .map(|reason| reason.words())
            .collect();
        // why: reasons in the same words sit beside each other in the order of `CropRefusal`
        reasons.dedup();
        message += &format!(". Skipped {}: {}", skipped.count, reasons.join(", "));
    }
    if crop_is_hidden && pasted > 0 {
        message += ". Crop hidden";
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::record_named;

    const LANDSCAPE: (u32, u32) = (600, 400);
    const PORTRAIT: (u32, u32) = (400, 600);

    fn copied(orientation: Orientation, angle_degrees: f32) -> CopiedCrop {
        let crop = Crop {
            left: 0.123457,
            top: 0.2,
            right: 0.7,
            bottom: 0.812345,
            angle_degrees,
        };
        CopiedCrop::new(crop, orientation, record_named("a"), |_| Ok(LANDSCAPE))
    }

    fn on_screen(crop: Crop, orientation: Orientation, (width, height): (u32, u32)) -> [f32; 5] {
        let aspect = shown_aspect(orientation, (width, height));
        let shown = crop_rectangle_in_picture(crop, orientation, aspect, 1.0).unwrap();
        [
            shown.center_x,
            shown.center_y,
            shown.width,
            shown.height,
            shown.clockwise_degrees,
        ]
    }

    #[test]
    fn a_pasted_crop_shows_where_the_copied_one_did_whichever_way_the_camera_was_held() {
        use Orientation::*;
        // The target's stored picture is portrait where it shows a landscape turned a quarter.
        for (source, target, target_size) in [
            (Normal, Rotate180, LANDSCAPE),
            (Rotate180, Normal, LANDSCAPE),
            (Normal, Rotate90, PORTRAIT),
            (Normal, Rotate270, PORTRAIT),
            (Normal, FlipH, LANDSCAPE),
            (Normal, Transpose, PORTRAIT),
        ] {
            for angle in [0.0, 7.5] {
                let copied = copied(source, angle);

                let pasted = copied.on(target, target_size, LANDSCAPE).unwrap();

                let expected = on_screen(copied.crop, source, LANDSCAPE);
                for (actual, expected) in on_screen(pasted, target, target_size)
                    .into_iter()
                    .zip(expected)
                {
                    assert!(
                        (actual - expected).abs() < 1e-4,
                        "{source:?} to {target:?} at {angle}: {actual} != {expected}"
                    );
                }
            }
        }
    }

    #[test]
    fn pasting_on_from_photo_to_photo_does_not_move_the_crop() {
        let first = copied(Orientation::Normal, 7.5);
        let same_way_up = first
            .on(Orientation::Normal, (1200, 800), LANDSCAPE)
            .unwrap();
        assert_eq!(same_way_up, first.crop);

        let mut held = first.crop;
        for _ in 0..50 {
            for (from, to) in [
                (Orientation::Normal, Orientation::Rotate180),
                (Orientation::Rotate180, Orientation::Normal),
            ] {
                let next = CopiedCrop::new(held, from, record_named("a"), |_| Ok(LANDSCAPE));
                let pasted = next.on(to, LANDSCAPE, LANDSCAPE).unwrap();
                held = pasted.as_written().unwrap();
            }
        }

        assert_eq!(held, first.crop.as_written().unwrap());
    }

    #[test]
    fn a_preview_that_is_or_may_be_cropped_is_named_once() {
        let mut skipped = Skipped::default();
        skipped.add(SkipReason::Refused(CropRefusal::PreviewMayBeCropped));
        skipped.add(SkipReason::Refused(CropRefusal::PreviewAlreadyCropped));

        let message = pasted_message(0, &skipped, false);

        assert_eq!(
            message,
            "No crop pasted. Skipped 2: preview already cropped"
        );
    }

    #[test]
    fn a_picture_shown_in_another_shape_takes_no_crop() {
        let copied = copied(Orientation::Normal, 0.0);

        for (orientation, size) in [
            (Orientation::Rotate90, LANDSCAPE),
            (Orientation::Normal, PORTRAIT),
            (Orientation::Normal, (640, 360)),
        ] {
            assert_eq!(copied.on(orientation, size, LANDSCAPE), None);
        }
    }
}
