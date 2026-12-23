use rune::El;

use crate::settings::{NameKind, NameTruncation, Settings};

pub(super) fn cut_name(name: El, names: NameKind, settings: &Settings) -> El {
    cut_to(name, settings.general.truncation_of(names))
}

pub(super) fn cut_to(name: El, truncation: NameTruncation) -> El {
    match truncation {
        NameTruncation::End => name.truncate_head(),
        NameTruncation::Start => name.truncate(),
        NameTruncation::Middle => name.truncate_middle(),
    }
}
