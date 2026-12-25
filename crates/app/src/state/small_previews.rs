use photorig_core::{ImageRecord, is_heif_path, is_picture_path, is_video_path};
use photorig_meta::Crop;

use super::State;
use crate::crop_geometry::cropped_long_edge;
use crate::facts::is_jpeg;
use crate::send::renders_from_the_raw;
use crate::view_text::grouped_thousands;

impl State {
    pub(super) fn read_preview_sizes_for_the_open_dialog(&mut self) -> bool {
        let arrived = self.photos.take_preview_sizes();
        let wanted = self
            .open_dialogs_raws()
            .map_or_else(Vec::new, |(raws, _)| raws);
        self.photos.read_preview_sizes_of(&wanted);
        arrived
    }

    // Nothing until every size is known, so that a count is never of an older choice.
    pub(crate) fn small_preview_line(&self) -> Option<String> {
        let (raws, long_edge) = self.open_dialogs_raws()?;
        let mut too_small = Vec::new();
        let mut holds_a_crop = false;
        for index in raws {
            let Some(preview) = self.photos.preview_only_size(index)? else {
                continue;
            };
            let crop = self.crop_the_open_export_cuts(index);
            let made = long_edge_made_from(preview, crop);
            if long_edge.is_none_or(|asked| asked > made) {
                too_small.push(made);
                holds_a_crop |= crop.is_some();
            }
        }
        line_about(&too_small, holds_a_crop)
    }

    // The photos whose picture the dialog would make from their RAW, and the long edge asked for.
    // Export makes it from a pair's RAW too.
    fn open_dialogs_raws(&self) -> Option<(Vec<usize>, Option<u32>)> {
        if let Some(dialog) = self.overlay.export_dialog() {
            let long_edge = dialog.resize.pixels();
            let raws = match long_edge {
                Some(_) => self.targeted_raws(|_| true),
                None => self.targeted_raws_the_export_cuts(),
            };
            return Some((raws, long_edge));
        }
        let options = self.overlay.upload_dialog()?.options.to_options();
        let raws = self.targeted_raws(|record| renders_from_the_raw(record, &options));
        Some((raws, options.resize_long_edge))
    }

    // The crop is looked up first: most photos have none, and their type need not be read.
    fn targeted_raws_the_export_cuts(&self) -> Vec<usize> {
        let mut targets = self.browsing.action_targets();
        targets.retain(|&index| {
            self.crop_the_open_export_cuts(index).is_some()
                && self.photos.record(index).is_some_and(is_a_raw)
        });
        targets
    }

    fn crop_the_open_export_cuts(&self, index: usize) -> Option<Crop> {
        let dialog = self.overlay.export_dialog()?;
        let is_resized = dialog.resize.pixels().is_some();
        (dialog.apply_crop)
            .then(|| self.photos.crop_to_export(index, is_resized))
            .flatten()
    }

    fn targeted_raws(&self, is_rendered: impl Fn(&ImageRecord) -> bool) -> Vec<usize> {
        let mut targets = self.browsing.action_targets();
        targets.retain(|&index| {
            self.photos
                .record(index)
                .is_some_and(|record| is_a_raw(record) && is_rendered(record))
        });
        targets
    }
}

fn is_a_raw(record: &ImageRecord) -> bool {
    let path = &record.path;
    !is_jpeg(path) && !is_picture_path(path) && !is_video_path(path) && !is_heif_path(path)
}

fn long_edge_made_from((width, height): (u32, u32), crop: Option<Crop>) -> u32 {
    let cropped = crop.and_then(|crop| cropped_long_edge(crop, (width, height)));
    cropped.map_or(width.max(height), |kept| kept.round() as u32)
}

fn line_about(long_edges: &[u32], holds_a_crop: bool) -> Option<String> {
    let smallest = long_edges.iter().min()?;
    let largest = long_edges.iter().max()?;
    let size = match smallest == largest {
        true => format!("{smallest} px"),
        false => format!("{smallest} to {largest} px"),
    };
    let count = long_edges.len();
    // A cropped picture is smaller than its preview, so it is not "the size of" one.
    let (one, several) = match holds_a_crop {
        true => ("made from its RAW preview", "made from their RAW previews"),
        false => (
            "the size of its RAW preview",
            "the size of their RAW previews",
        ),
    };
    Some(match count {
        1 => format!("1 photo will be {size}, {one}"),
        _ => format!(
            "{} photos will be {size}, {several}",
            grouped_thousands(count)
        ),
    })
}
