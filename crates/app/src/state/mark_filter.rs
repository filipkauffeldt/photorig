use photorig_core::{ColorLabel, ImageRecord, Rating};

pub(crate) const MOST_STARS: usize = 5;
pub(crate) const STAR_OPTIONS: usize = MOST_STARS + 2;
pub(crate) const LABEL_OPTIONS: usize = 6;
pub(crate) const TAG_OPTIONS: usize = 2;
const REJECTED: usize = 0;
const UNRATED: usize = 1;

pub(crate) fn filterable_ratings() -> impl Iterator<Item = Rating> {
    std::iter::once(Rating::REJECTED).chain((0..=MOST_STARS as u8).filter_map(Rating::new))
}

pub(crate) fn rating_position(rating: Rating) -> usize {
    match rating.is_rejected() {
        true => REJECTED,
        false => UNRATED + usize::from(rating.stars()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LabelOption {
    Label(ColorLabel),
    NoLabel,
}

impl LabelOption {
    pub(crate) const ALL: [LabelOption; LABEL_OPTIONS] = [
        LabelOption::Label(ColorLabel::Red),
        LabelOption::Label(ColorLabel::Yellow),
        LabelOption::Label(ColorLabel::Green),
        LabelOption::Label(ColorLabel::Blue),
        LabelOption::Label(ColorLabel::Purple),
        LabelOption::NoLabel,
    ];

    pub(crate) fn of(label: Option<ColorLabel>) -> Self {
        label.map_or(LabelOption::NoLabel, LabelOption::Label)
    }

    pub(crate) fn position(self) -> usize {
        Self::ALL
            .iter()
            .position(|&option| option == self)
            .expect("every label option is listed")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TagOption {
    Tagged,
    Untagged,
}

impl TagOption {
    pub(crate) fn of(is_tagged: bool) -> Self {
        match is_tagged {
            true => TagOption::Tagged,
            false => TagOption::Untagged,
        }
    }

    fn position(self) -> usize {
        match self {
            TagOption::Tagged => 0,
            TagOption::Untagged => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CheckGroup<const OPTIONS: usize> {
    pub(crate) enabled: bool,
    checked: [bool; OPTIONS],
}

impl<const OPTIONS: usize> Default for CheckGroup<OPTIONS> {
    fn default() -> Self {
        Self {
            enabled: true,
            checked: [true; OPTIONS],
        }
    }
}

impl<const OPTIONS: usize> CheckGroup<OPTIONS> {
    pub(crate) fn is_checked(&self, option: usize) -> bool {
        self.checked.get(option).copied().unwrap_or(false)
    }

    pub(crate) fn checked_options(&self) -> &[bool] {
        &self.checked
    }

    pub(crate) fn restored(enabled: bool, checked: &[bool]) -> Self {
        match <[bool; OPTIONS]>::try_from(checked) {
            Ok(checked) => Self { enabled, checked },
            Err(_) => Self::default(),
        }
    }

    pub(crate) fn toggle(&mut self, option: usize) {
        if let Some(checked) = self.checked.get_mut(option) {
            *checked = !*checked;
        }
    }

    pub(crate) fn toggle_group(&mut self) {
        self.enabled = !self.enabled;
    }

    fn set_checked(&mut self, option: usize, checked: bool) {
        if let Some(slot) = self.checked.get_mut(option) {
            *slot = checked;
        }
    }

    fn shows(&self, option: usize) -> bool {
        !self.enabled || self.is_checked(option)
    }

    fn hides(&self, option: usize) -> bool {
        !self.shows(option)
    }

    pub(crate) fn hides_something(&self) -> bool {
        self.enabled && self.checked.iter().any(|&checked| !checked)
    }

    pub(crate) fn same_effect(&self, other: &Self) -> bool {
        match (self.hides_something(), other.hides_something()) {
            (false, false) => true,
            (true, true) => self.checked == other.checked,
            _ => false,
        }
    }
}

impl CheckGroup<STAR_OPTIONS> {
    // Six boxes were saved before photos could be rejected, when a rejected one counted as unrated.
    pub(crate) fn restored_stars(enabled: bool, checked: &[bool]) -> Self {
        match checked.first() {
            Some(&unrated) if checked.len() == STAR_OPTIONS - 1 => {
                Self::restored(enabled, &[&[unrated], checked].concat())
            }
            _ => Self::restored(enabled, checked),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MarkFilter {
    pub(crate) tags: CheckGroup<TAG_OPTIONS>,
    pub(crate) stars: CheckGroup<STAR_OPTIONS>,
    pub(crate) labels: CheckGroup<LABEL_OPTIONS>,
}

impl MarkFilter {
    pub(crate) fn shows(&self, record: &ImageRecord) -> bool {
        self.tags.shows(TagOption::of(record.tagged).position())
            && self.stars.shows(rating_position(record.rating))
            && self.labels.shows(LabelOption::of(record.label).position())
    }

    pub(crate) fn hides_something(&self) -> bool {
        self.groups_hiding_something() > 0
    }

    pub(crate) fn groups_hiding_something(&self) -> usize {
        [
            self.tags.hides_something(),
            self.stars.hides_something(),
            self.labels.hides_something(),
        ]
        .into_iter()
        .filter(|&hides| hides)
        .count()
    }

    pub(crate) fn toggle_tag(&mut self, option: TagOption) {
        self.tags.toggle(option.position());
    }

    pub(crate) fn is_tag_checked(&self, option: TagOption) -> bool {
        self.tags.is_checked(option.position())
    }

    pub(crate) fn toggle_tagged_only(&mut self) {
        let untagged = TagOption::Untagged.position();
        match self.tags.hides(untagged) {
            true => self.tags.set_checked(untagged, true),
            false => {
                self.tags.enabled = true;
                self.tags.set_checked(untagged, false);
                self.tags.set_checked(TagOption::Tagged.position(), true);
            }
        }
    }

    pub(crate) fn toggle_rated_only(&mut self) {
        let shows_rated_only = self.stars.hides(UNRATED) && self.stars.hides(REJECTED);
        self.stars.enabled |= !shows_rated_only;
        self.stars.set_checked(UNRATED, shows_rated_only);
        self.stars.set_checked(REJECTED, shows_rated_only);
    }

    pub(crate) fn toggle_rating(&mut self, rating: Rating) {
        self.stars.toggle(rating_position(rating));
    }

    pub(crate) fn is_rating_checked(&self, rating: Rating) -> bool {
        self.stars.is_checked(rating_position(rating))
    }

    pub(crate) fn switch_every_group_off(&mut self) {
        self.tags.enabled = false;
        self.stars.enabled = false;
        self.labels.enabled = false;
    }

    pub(crate) fn toggle_label(&mut self, option: LabelOption) {
        self.labels.toggle(option.position());
    }

    pub(crate) fn is_label_checked(&self, option: LabelOption) -> bool {
        self.labels.is_checked(option.position())
    }

    pub(crate) fn same_effect(&self, other: &Self) -> bool {
        self.tags.same_effect(&other.tags)
            && self.stars.same_effect(&other.stars)
            && self.labels.same_effect(&other.labels)
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::Rating;

    use super::*;
    use crate::state::tests::record_named;

    fn photo(rating: u8, label: Option<ColorLabel>, tagged: bool) -> ImageRecord {
        let mut record = record_named("a.NEF");
        record.rating = Rating::new(rating).unwrap();
        record.label = label;
        record.tagged = tagged;
        record
    }

    #[test]
    fn everything_is_checked_at_first_so_every_photo_shows() {
        let filter = MarkFilter::default();

        assert!(!filter.hides_something());
        assert!(filter.shows(&photo(0, None, false)));
        assert!(filter.shows(&photo(5, Some(ColorLabel::Purple), true)));
    }

    #[test]
    fn unchecking_a_colour_shows_everything_but_that_colour() {
        let mut filter = MarkFilter::default();

        filter.toggle_label(LabelOption::Label(ColorLabel::Red));

        assert!(!filter.shows(&photo(0, Some(ColorLabel::Red), false)));
        assert!(filter.shows(&photo(0, Some(ColorLabel::Blue), false)));
        assert!(filter.shows(&photo(0, None, false)));
    }

    #[test]
    fn unchecking_no_label_shows_only_labelled_photos() {
        let mut filter = MarkFilter::default();

        filter.toggle_label(LabelOption::NoLabel);

        assert!(!filter.shows(&photo(3, None, true)));
        assert!(filter.shows(&photo(3, Some(ColorLabel::Green), true)));
    }

    #[test]
    fn unchecking_zero_stars_hides_unrated_photos_but_not_rejected_ones() {
        let mut filter = MarkFilter::default();
        let mut rejected = photo(0, None, false);
        rejected.rating = Rating::REJECTED;

        filter.toggle_rating(Rating::default());

        assert!(!filter.shows(&photo(0, None, false)));
        assert!(filter.shows(&rejected));
        assert!((1..=5).all(|stars| filter.shows(&photo(stars, None, false))));
    }

    #[test]
    fn unchecking_untagged_shows_only_tagged_photos() {
        let mut filter = MarkFilter::default();

        filter.toggle_tag(TagOption::Untagged);

        assert!(filter.shows(&photo(0, None, true)));
        assert!(!filter.shows(&photo(0, None, false)));
    }

    #[test]
    fn groups_combine_with_and() {
        let mut filter = MarkFilter::default();
        filter.toggle_rating(Rating::default());
        filter.toggle_label(LabelOption::Label(ColorLabel::Red));

        assert!(filter.shows(&photo(2, Some(ColorLabel::Blue), false)));
        assert!(!filter.shows(&photo(2, Some(ColorLabel::Red), false)));
        assert!(!filter.shows(&photo(0, Some(ColorLabel::Blue), false)));
    }

    #[test]
    fn a_group_switched_off_shows_everything_and_remembers_its_boxes() {
        let mut filter = MarkFilter::default();
        filter.toggle_rating(Rating::default());

        filter.stars.toggle_group();

        assert!(!filter.hides_something());
        assert!(filter.shows(&photo(0, None, false)));
        filter.stars.toggle_group();
        assert!(filter.hides_something());
        assert!(!filter.shows(&photo(0, None, false)));
        assert!(!filter.is_rating_checked(Rating::default()));
        assert!(filter.is_rating_checked(Rating::REJECTED));
    }

    #[test]
    fn tagged_only_shows_tagged_photos_even_when_both_boxes_were_unchecked() {
        let mut filter = MarkFilter::default();
        filter.toggle_tag(TagOption::Tagged);
        filter.toggle_tag(TagOption::Untagged);
        filter.tags.toggle_group();

        filter.toggle_tagged_only();

        assert!(filter.shows(&photo(0, None, true)));
        assert!(!filter.shows(&photo(0, None, false)));
        filter.toggle_tagged_only();
        assert!(filter.shows(&photo(0, None, false)));
    }

    #[test]
    fn rated_only_leaves_the_other_star_boxes_as_they_were() {
        let mut filter = MarkFilter::default();
        filter.toggle_rating(Rating::new(3).unwrap());

        filter.toggle_rated_only();

        assert!(!filter.shows(&photo(0, None, false)));
        assert!(!filter.shows(&photo(3, None, false)));
        assert!(filter.shows(&photo(4, None, false)));
        filter.toggle_rated_only();
        assert!(filter.shows(&photo(0, None, false)));
        assert!(!filter.shows(&photo(3, None, false)));
    }

    #[test]
    fn switching_every_group_off_shows_everything_and_keeps_the_boxes() {
        let mut filter = MarkFilter::default();
        filter.toggle_tag(TagOption::Untagged);
        filter.toggle_rating(Rating::default());
        filter.toggle_label(LabelOption::NoLabel);

        filter.switch_every_group_off();

        assert!(!filter.hides_something());
        assert!(filter.shows(&photo(0, None, false)));
        assert!(!filter.is_tag_checked(TagOption::Untagged));
        assert!(!filter.is_rating_checked(Rating::default()));
        assert!(!filter.is_label_checked(LabelOption::NoLabel));
    }

    #[test]
    fn nothing_checked_in_a_group_shows_nothing() {
        let mut filter = MarkFilter::default();
        filterable_ratings().for_each(|rating| filter.toggle_rating(rating));

        assert!((0..=5).all(|stars| !filter.shows(&photo(stars, None, false))));
    }
}
