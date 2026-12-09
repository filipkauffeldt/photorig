use crate::theme::{size, space};

const FULL_CARD_WIDTH: f32 = size::SWITCHER_CARD;
const FULL_FRAME_PADDING: f32 = space::L;
const FULL_CARD_PADDING: f32 = space::M;
const FULL_GAP: f32 = space::XS;
const HEIGHT_SEARCH_STEPS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Room {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FitRules {
    widest_card: f32,
    narrowest_card_before_wrapping: Option<f32>,
    shows_counts: bool,
}

impl FitRules {
    pub(crate) const fn overview() -> Self {
        Self {
            widest_card: FULL_CARD_WIDTH,
            narrowest_card_before_wrapping: Some(size::SWITCHER_NARROWEST_CARD),
            shows_counts: true,
        }
    }

    pub(crate) const fn preview() -> Self {
        Self {
            widest_card: size::SWITCHER_PREVIEW_CARD,
            narrowest_card_before_wrapping: Some(
                size::SWITCHER_NARROWEST_CARD * size::SWITCHER_PREVIEW_CARD / FULL_CARD_WIDTH,
            ),
            shows_counts: false,
        }
    }

    fn widest_scale(self) -> f32 {
        self.widest_card / FULL_CARD_WIDTH
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SwitcherFit {
    pub(crate) scale: f32,
    pub(crate) per_row: usize,
    pub(crate) rows: usize,
    counts_allowed: bool,
}

impl SwitcherFit {
    fn at_scale(scale: f32, rows: usize, per_row: usize, rules: FitRules) -> Self {
        Self {
            scale,
            per_row,
            rows,
            counts_allowed: rules.shows_counts,
        }
    }

    pub(crate) fn shows_names(&self) -> bool {
        self.card_width() >= size::SWITCHER_NARROWEST_NAMED_CARD
    }

    pub(crate) fn shows_counts(&self) -> bool {
        self.shows_names() && self.counts_allowed
    }

    pub(crate) fn card_width(&self) -> f32 {
        FULL_CARD_WIDTH * self.scale
    }

    pub(crate) fn card_padding(&self) -> f32 {
        FULL_CARD_PADDING * self.scale
    }

    pub(crate) fn gap(&self) -> f32 {
        FULL_GAP * self.scale
    }

    pub(crate) fn frame_padding(&self) -> f32 {
        FULL_FRAME_PADDING * self.scale
    }

    pub(crate) fn card_height(&self) -> f32 {
        let chrome = 2.0 * self.card_padding();
        chrome + self.mosaic_height() + self.text_height()
    }

    pub(crate) fn frame_width(&self) -> f32 {
        let cards = self.card_width() * self.per_row as f32;
        let gaps = self.gap() * self.per_row.saturating_sub(1) as f32;
        cards + gaps + self.frame_chrome()
    }

    pub(crate) fn frame_height(&self) -> f32 {
        let cards = self.card_height() * self.rows as f32;
        let gaps = self.gap() * self.rows.saturating_sub(1) as f32;
        cards + gaps + self.frame_chrome()
    }

    fn frame_chrome(&self) -> f32 {
        2.0 * self.frame_padding()
    }

    fn mosaic_height(&self) -> f32 {
        let inner_width = self.card_width() - 2.0 * self.card_padding();
        inner_width / size::SWITCHER_MOSAIC_ASPECT
    }

    fn text_height(&self) -> f32 {
        let name = (self.gap() + size::SWITCHER_NAME_LINE) * f32::from(self.shows_names());
        let count = (self.gap() + size::SWITCHER_COUNT_LINE) * f32::from(self.shows_counts());
        name + count
    }
}

pub(crate) fn fit_switcher(cards: usize, room: Room, rules: FitRules) -> SwitcherFit {
    let cards = cards.max(1);
    let in_one_row = widest_fit(1, cards, room.width, rules);
    let laid_out = match rules.narrowest_card_before_wrapping {
        Some(narrowest) if in_one_row.card_width() < narrowest => {
            wrapped(cards, room.width, narrowest, rules)
        }
        _ => in_one_row,
    };
    shrunk_to_the_height(laid_out, room.height)
}

fn wrapped(cards: usize, width: f32, narrowest_card: f32, rules: FitRules) -> SwitcherFit {
    let most_per_row = most_cards_in_a_row(narrowest_card, width);
    let rows = cards.div_ceil(most_per_row);
    let per_row = cards.div_ceil(rows);
    widest_fit(rows, per_row, width, rules)
}

fn most_cards_in_a_row(card_width: f32, width: f32) -> usize {
    let scale = card_width / FULL_CARD_WIDTH;
    let room_for_cards_and_gaps = width / scale - 2.0 * FULL_FRAME_PADDING;
    let cards = (room_for_cards_and_gaps + FULL_GAP) / (FULL_CARD_WIDTH + FULL_GAP);
    (cards.floor() as usize).max(1)
}

fn widest_fit(rows: usize, per_row: usize, width: f32, rules: FitRules) -> SwitcherFit {
    let full_size_width = SwitcherFit::at_scale(1.0, rows, per_row, rules).frame_width();
    let fitting_scale = width / full_size_width;
    SwitcherFit::at_scale(
        fitting_scale.min(rules.widest_scale()),
        rows,
        per_row,
        rules,
    )
}

fn shrunk_to_the_height(fit: SwitcherFit, height: f32) -> SwitcherFit {
    let height_is_known = height > 0.0;
    if !height_is_known || fit.frame_height() <= height {
        return fit;
    }
    let (mut fits, mut too_big) = (0.0, fit.scale);
    for _ in 0..HEIGHT_SEARCH_STEPS {
        let middle = (fits + too_big) / 2.0;
        let attempt = SwitcherFit {
            scale: middle,
            ..fit
        };
        match attempt.frame_height() > height {
            true => too_big = middle,
            false => fits = middle,
        }
    }
    SwitcherFit { scale: fits, ..fit }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Room = Room {
        width: 1408.0,
        height: 868.0,
    };
    const SMALL_WINDOW: Room = Room {
        width: 608.0,
        height: 440.0,
    };

    fn fits_inside(fit: &SwitcherFit, room: Room) -> bool {
        fit.frame_width() <= room.width + 0.01 && fit.frame_height() <= room.height + 0.01
    }

    #[test]
    fn a_few_cards_keep_their_full_size_in_one_row() {
        let fit = fit_switcher(5, WINDOW, FitRules::overview());

        assert_eq!(fit.scale, 1.0);
        assert_eq!((fit.rows, fit.per_row), (1, 5));
        assert!(fit.shows_names() && fit.shows_counts());
    }

    #[test]
    fn cards_shrink_together_to_stay_in_one_row_while_they_are_wide_enough() {
        let fit = fit_switcher(10, WINDOW, FitRules::overview());

        assert!(fit.scale < 1.0);
        assert!(fit.card_width() >= size::SWITCHER_NARROWEST_CARD);
        assert_eq!(fit.rows, 1);
        assert!(fits_inside(&fit, WINDOW));
    }

    #[test]
    fn cards_wrap_onto_more_rows_instead_of_getting_narrower_than_the_minimum() {
        let fit = fit_switcher(10, SMALL_WINDOW, FitRules::overview());

        assert!(fit.rows > 1);
        assert!(fit.card_width() >= size::SWITCHER_NARROWEST_CARD - 0.01);
        assert!(fits_inside(&fit, SMALL_WINDOW));
    }

    #[test]
    fn wrapped_rows_hold_nearly_the_same_number_of_cards() {
        let fit = fit_switcher(10, SMALL_WINDOW, FitRules::overview());

        assert!(fit.rows * fit.per_row - 10 < fit.rows);
    }

    #[test]
    fn cards_shrink_below_the_minimum_when_even_wrapped_rows_are_too_tall() {
        let low_window = Room {
            width: 608.0,
            height: 200.0,
        };

        let fit = fit_switcher(10, low_window, FitRules::overview());

        assert!(fit.card_width() < size::SWITCHER_NARROWEST_CARD);
        assert!(fits_inside(&fit, low_window));
    }

    const PREVIEW_ROOM: Room = Room {
        width: size::INFO_PREVIEW - 2.0 * space::L,
        height: size::SWITCHER_PREVIEW_HEIGHT - 2.0 * space::L,
    };

    #[test]
    fn names_drop_once_cards_are_too_narrow() {
        let low = Room {
            width: PREVIEW_ROOM.width,
            height: 60.0,
        };

        let fit = fit_switcher(10, low, FitRules::preview());

        assert!(fit.card_width() < size::SWITCHER_NARROWEST_NAMED_CARD);
        assert!(!fit.shows_names() && !fit.shows_counts());
    }

    #[test]
    fn the_preview_keeps_five_cards_in_one_row_with_names() {
        let fit = fit_switcher(5, PREVIEW_ROOM, FitRules::preview());

        assert_eq!((fit.rows, fit.per_row), (1, 5));
        assert!(fit.shows_names() && !fit.shows_counts());
    }

    #[test]
    fn the_preview_wraps_ten_cards_into_two_rows_of_five_with_names() {
        let fit = fit_switcher(10, PREVIEW_ROOM, FitRules::preview());

        assert_eq!((fit.rows, fit.per_row), (2, 5));
        assert!(fit.shows_names());
        assert!(fits_inside(&fit, PREVIEW_ROOM));
    }

    #[test]
    fn the_preview_wraps_only_below_its_narrowest_card() {
        for cards in 2..=10 {
            let fit = fit_switcher(cards, PREVIEW_ROOM, FitRules::preview());

            assert!(fits_inside(&fit, PREVIEW_ROOM), "{cards} cards");
            assert!(fit.rows == 1 || fit.card_width() >= 49.9, "{cards} cards");
        }
    }

    #[test]
    fn an_unknown_window_height_does_not_limit_the_fit() {
        let height_not_known_yet = Room {
            width: 1408.0,
            height: 0.0,
        };

        let fit = fit_switcher(5, height_not_known_yet, FitRules::overview());

        assert_eq!(fit.scale, 1.0);
    }
}
