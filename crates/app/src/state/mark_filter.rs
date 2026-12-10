use photorig_core::{ColorLabel, ImageRecord};

pub(crate) const MOST_STARS: usize = 5;
pub(crate) const STAR_OPTIONS: usize = MOST_STARS + 1;
pub(crate) const LABEL_OPTIONS: usize = 6;
pub(crate) const TAG_OPTIONS: usize = 2;
const UNRATED: usize = 0;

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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MarkFilter {
    pub(crate) tags: CheckGroup<TAG_OPTIONS>,
    pub(crate) stars: CheckGroup<STAR_OPTIONS>,
    pub(crate) labels: CheckGroup<LABEL_OPTIONS>,
}

impl MarkFilter {
    pub(crate) fn shows(&self, record: &ImageRecord) -> bool {
        let stars = usize::from(record.rating.0).min(MOST_STARS);
        self.tags.shows(TagOption::of(record.tagged).position())
            && self.stars.shows(stars)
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
        match self.stars.hides(UNRATED) {
            true => self.stars.set_checked(UNRATED, true),
            false => {
                self.stars.enabled = true;
                self.stars.set_checked(UNRATED, false);
            }
        }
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
        record.rating = Rating(rating);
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
    fn unchecking_zero_stars_shows_only_rated_photos() {
        let mut filter = MarkFilter::default();

        filter.stars.toggle(0);

        assert!(!filter.shows(&photo(0, None, false)));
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
        filter.stars.toggle(0);
        filter.toggle_label(LabelOption::Label(ColorLabel::Red));

        assert!(filter.shows(&photo(2, Some(ColorLabel::Blue), false)));
        assert!(!filter.shows(&photo(2, Some(ColorLabel::Red), false)));
        assert!(!filter.shows(&photo(0, Some(ColorLabel::Blue), false)));
    }

    #[test]
    fn a_group_switched_off_shows_everything_and_remembers_its_boxes() {
        let mut filter = MarkFilter::default();
        filter.stars.toggle(0);

        filter.stars.toggle_group();

        assert!(!filter.hides_something());
        assert!(filter.shows(&photo(0, None, false)));
        filter.stars.toggle_group();
        assert!(filter.hides_something());
        assert!(!filter.shows(&photo(0, None, false)));
        assert!(!filter.stars.is_checked(0) && filter.stars.is_checked(1));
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
        filter.stars.toggle(3);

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
        filter.stars.toggle(0);
        filter.toggle_label(LabelOption::NoLabel);

        filter.switch_every_group_off();

        assert!(!filter.hides_something());
        assert!(filter.shows(&photo(0, None, false)));
        assert!(!filter.is_tag_checked(TagOption::Untagged));
        assert!(!filter.stars.is_checked(0));
        assert!(!filter.is_label_checked(LabelOption::NoLabel));
    }

    #[test]
    fn nothing_checked_in_a_group_shows_nothing() {
        let mut filter = MarkFilter::default();
        (0..=MOST_STARS).for_each(|stars| filter.stars.toggle(stars));

        assert!((0..=5).all(|stars| !filter.shows(&photo(stars, None, false))));
    }
}
