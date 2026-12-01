use cull_core::{Action, ColorLabel};
use rune::{El, el, row, text};
use rune_kit::Keybind;

use crate::state::State;
use crate::theme::{self, colors, kit, size, type_};

const MOST_STARS: u8 = 5;

pub(super) fn cover() -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

pub(super) fn label_dot(label: ColorLabel) -> El {
    el().size(size::DOT, size::DOT)
        .radius(size::DOT / 2.0)
        .fill(theme::label_color(label))
}

pub(super) fn tag_square(tagged: bool) -> El {
    let square = el().size(size::TAG, size::TAG).radius(size::TAG_RADIUS);
    match tagged {
        true => square.fill(colors().text),
        false => square.border(size::TAG_BORDER, colors().dim),
    }
}

pub(super) fn rating_stars(rating: u8) -> El {
    let stars = |count: u8, ink| {
        text("★".repeat(usize::from(count)))
            .font(type_::STARS)
            .color(ink)
    };
    row().child(stars(rating, colors().muted)).child(stars(
        MOST_STARS.saturating_sub(rating),
        colors().line_strong,
    ))
}

pub(super) fn shortcut_chip(state: &State, action: Action) -> Option<El> {
    let chord = state.keys.label(action)?;
    Some(Keybind::new(&[chord]).keep_case().build(kit()))
}

pub(super) fn grouped_thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_counts_by_thousands() {
        assert_eq!(
            [0, 999, 1000, 10_000, 1_234_567].map(grouped_thousands),
            ["0", "999", "1,000", "10,000", "1,234,567"]
        );
    }
}
