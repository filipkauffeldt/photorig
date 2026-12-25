use photorig_core::{ImageRecord, is_heif_path, is_picture_path, is_video_path};

use super::State;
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
        for index in raws {
            let preview = self.photos.preview_only_size(index)?;
            let edges = preview.map(|(width, height)| width.max(height));
            too_small.extend(edges.filter(|&edge| long_edge.is_none_or(|asked| asked > edge)));
        }
        line_about(&too_small)
    }

    // The photos whose picture the dialog would make from their RAW, and the long edge asked for.
    // Export with Resize on makes it from a pair's RAW too.
    fn open_dialogs_raws(&self) -> Option<(Vec<usize>, Option<u32>)> {
        if let Some(dialog) = self.overlay.export_dialog() {
            let long_edge = dialog.resize.pixels()?;
            return Some((self.targeted_raws(|_| true), Some(long_edge)));
        }
        let options = self.overlay.upload_dialog()?.options.to_options();
        let raws = self.targeted_raws(|record| renders_from_the_raw(record, &options));
        Some((raws, options.resize_long_edge))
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

fn line_about(long_edges: &[u32]) -> Option<String> {
    let smallest = long_edges.iter().min()?;
    let largest = long_edges.iter().max()?;
    let size = match smallest == largest {
        true => format!("{smallest} px"),
        false => format!("{smallest} to {largest} px"),
    };
    let count = long_edges.len();
    Some(match count {
        1 => format!("1 photo will be {size}, the size of its RAW preview"),
        _ => format!(
            "{} photos will be {size}, the size of their RAW previews",
            grouped_thousands(count)
        ),
    })
}
