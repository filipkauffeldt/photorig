use rune::{El, text};

use crate::library::FilesNotShown;
use crate::theme::{colors, type_};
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
            .font(type_::MONO)
            .color(colors().dim)
            .shrink()
            .min_w(0.0)
            .truncate()
            .help(types.clone())
            .label(format!("{}: {types}", files_not_shown_phrase(total))),
    )
}

pub(super) fn empty_grid_line(files_not_shown: &FilesNotShown) -> Option<El> {
    let total = files_not_shown.total();
    if total == 0 {
        return None;
    }
    let types = files_not_shown.type_summary();
    let line = files_not_shown_phrase(total);
    Some(
        text(line.clone())
            .key("empty-files-not-shown")
            .font(type_::SECONDARY)
            .color(colors().dim)
            .help(types.clone())
            .label(format!("{line}: {types}")),
    )
}

fn files_not_shown_phrase(total: usize) -> String {
    match total {
        1 => "1 file not shown".to_owned(),
        _ => format!("{} files not shown", grouped_thousands(total)),
    }
}
