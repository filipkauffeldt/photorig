use rune::{Align, El, col, text};

use crate::library::FilesNotShown;
use crate::theme::{colors, space, type_};
use crate::view_text::grouped_thousands;

pub(super) fn footer_notice(files_not_shown: &FilesNotShown) -> Option<El> {
    let total = files_not_shown.total();
    if total == 0 {
        return None;
    }
    let types = files_not_shown.type_summary();
    let count = format!("{} not shown", grouped_thousands(total));
    Some(
        text(count)
            .key("files-not-shown")
            .font(type_::SECONDARY)
            .color(colors().dim)
            .shrink()
            .min_w(0.0)
            .truncate()
            .help(types.clone())
            .label(format!("{}: {types}", files_not_shown_phrase(total))),
    )
}

pub(super) fn empty_grid_details(files_not_shown: &FilesNotShown) -> Option<El> {
    let total = files_not_shown.total();
    if total == 0 {
        return None;
    }
    let types = text(files_not_shown.type_summary())
        .key("empty-files-not-shown-types")
        .font(type_::SECONDARY)
        .color(colors().dim)
        .w_full()
        .align(Align::Center)
        .wrap();
    Some(
        col()
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(space::XXS)
            .child(
                text(files_not_shown_phrase(total))
                    .key("empty-files-not-shown")
                    .font(type_::SECONDARY)
                    .color(colors().dim),
            )
            .child(types),
    )
}

fn files_not_shown_phrase(total: usize) -> String {
    match total {
        1 => "1 file not shown".to_owned(),
        _ => format!("{} files not shown", grouped_thousands(total)),
    }
}
