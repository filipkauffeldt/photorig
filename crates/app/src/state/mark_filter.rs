use photorig_core::{ColorLabel, ImageRecord, Rating};

pub(crate) const MOST_STARS: usize = 5;
pub(crate) const STAR_OPTIONS: usize = MOST_STARS + 2;
pub(crate) const LABEL_OPTIONS: usize = 6;
pub(crate) const FLAG_OPTIONS: usize = 3;
pub(crate) const RATING_OPTIONS: usize = MOST_STARS + 1;
const REJECTED: usize = 0;
const UNRATED: usize = 1;

pub(crate) fn unrejected_ratings() -> impl Iterator<Item = Rating> {
    (0..=MOST_STARS as u8).filter_map(Rating::new)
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
pub(crate) enum FlagOption {
    Tagged,
    Untagged,
    Rejected,
}

impl FlagOption {
    pub(crate) const ALL: [FlagOption; FLAG_OPTIONS] = [
        FlagOption::Tagged,
        FlagOption::Untagged,
        FlagOption::Rejected,
    ];

    fn of_tag(is_tagged: bool) -> Self {
        match is_tagged {
            true => FlagOption::Tagged,
            false => FlagOption::Untagged,
        }
    }

    pub(crate) fn position(self) -> usize {
        self as usize
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkOption {
    Flag(FlagOption),
    Rating(Rating),
    Label(LabelOption),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Pick,
    AddToPicks,
    Hide,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    Shown,
    Picked,
    PassedOver,
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picks<const OPTIONS: usize> {
    Only([bool; OPTIONS]),
    AllExcept([bool; OPTIONS]),
}

impl<const OPTIONS: usize> Default for Picks<OPTIONS> {
    fn default() -> Self {
        Picks::AllExcept([false; OPTIONS])
    }
}

impl<const OPTIONS: usize> Picks<OPTIONS> {
    pub(crate) fn only(picked: [bool; OPTIONS]) -> Self {
        let narrows = picked.contains(&true) && picked.contains(&false);
        match narrows {
            true => Picks::Only(picked),
            false => Self::default(),
        }
    }

    pub(crate) fn is_unused(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn standing(&self, option: usize) -> Standing {
        match self {
            Picks::Only(picked) if picked[option] => Standing::Picked,
            Picks::Only(_) => Standing::PassedOver,
            Picks::AllExcept(hidden) if hidden[option] => Standing::Hidden,
            Picks::AllExcept(_) => Standing::Shown,
        }
    }

    fn shows(&self, option: usize) -> bool {
        matches!(self.standing(option), Standing::Shown | Standing::Picked)
    }

    fn picks_something(&self) -> bool {
        matches!(self, Picks::Only(_))
    }

    fn choose(&mut self, option: usize, choice: Choice) {
        let only_this = Self::only(std::array::from_fn(|position| position == option));
        *self = match (*self, choice) {
            (Picks::Only(_), Choice::Hide) => Self::default().with_toggled(option),
            (Picks::AllExcept(_), Choice::Hide) => self.with_toggled(option),
            _ if self.standing(option) == Standing::Hidden => self.with_toggled(option),
            (Picks::Only(_), Choice::AddToPicks) => self.with_toggled(option),
            _ => toggled_to(*self, only_this),
        };
    }

    fn with_toggled(self, option: usize) -> Self {
        let toggled = |mut options: [bool; OPTIONS]| {
            options[option] = !options[option];
            options
        };
        match self {
            Picks::Only(picked) => Self::only(toggled(picked)),
            Picks::AllExcept(hidden) => Picks::AllExcept(toggled(hidden)),
        }
    }
}

fn toggled_to<const OPTIONS: usize>(
    current: Picks<OPTIONS>,
    wanted: Picks<OPTIONS>,
) -> Picks<OPTIONS> {
    match current == wanted {
        true => Picks::default(),
        false => wanted,
    }
}

fn at_least(stars: u8) -> Picks<RATING_OPTIONS> {
    Picks::only(std::array::from_fn(|position| {
        position >= usize::from(stars)
    }))
}

fn below(stars: u8) -> Picks<RATING_OPTIONS> {
    Picks::AllExcept(std::array::from_fn(|position| {
        position >= usize::from(stars)
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarBound {
    AtLeast(u8),
    Below(u8),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct MarkFilter {
    pub(crate) flags: Picks<FLAG_OPTIONS>,
    pub(crate) ratings: Picks<RATING_OPTIONS>,
    pub(crate) labels: Picks<LABEL_OPTIONS>,
}

impl MarkFilter {
    pub(crate) fn shows(&self, record: &ImageRecord) -> bool {
        self.shows_flag_and_rating(record.tagged, record.rating)
            && self.labels.shows(LabelOption::of(record.label).position())
    }

    fn shows_flag_and_rating(&self, tagged: bool, rating: Rating) -> bool {
        let tag = FlagOption::of_tag(tagged).position();
        let rejected = FlagOption::Rejected.position();
        match rating.is_rejected() {
            true => {
                self.flags.standing(rejected) == Standing::Picked
                    || (self.flags.shows(tag)
                        && self.flags.standing(rejected) != Standing::Hidden
                        && !self.ratings.picks_something())
            }
            false => {
                (self.flags.shows(tag) || self.adds_rejected_to_picked_ratings())
                    && self.ratings.shows(usize::from(rating.stars()))
            }
        }
    }

    fn adds_rejected_to_picked_ratings(&self) -> bool {
        self.flags == Picks::only([false, false, true]) && self.ratings.picks_something()
    }

    pub(crate) fn hides_something(&self) -> bool {
        self.groups_in_use() > 0
    }

    pub(crate) fn groups_in_use(&self) -> usize {
        [
            self.flags.is_unused(),
            self.ratings.is_unused(),
            self.labels.is_unused(),
        ]
        .into_iter()
        .filter(|&unused| !unused)
        .count()
    }

    pub(crate) fn choose(&mut self, option: MarkOption, choice: Choice) {
        match option {
            MarkOption::Flag(flag) => self.flags.choose(flag.position(), choice),
            MarkOption::Rating(rating) => {
                self.ratings.choose(usize::from(rating.stars()), choice);
            }
            MarkOption::Label(label) => self.labels.choose(label.position(), choice),
        }
    }

    pub(crate) fn standing(&self, option: MarkOption) -> Standing {
        match option {
            MarkOption::Flag(flag) => self.flags.standing(flag.position()),
            MarkOption::Rating(rating) => self.ratings.standing(usize::from(rating.stars())),
            MarkOption::Label(label) => self.labels.standing(label.position()),
        }
    }

    pub(crate) fn toggle_at_least(&mut self, stars: u8) {
        self.ratings = match self.star_bound() {
            Some(StarBound::Below(bound)) if bound == stars => Picks::default(),
            _ => toggled_to(self.ratings, at_least(stars)),
        };
    }

    pub(crate) fn toggle_below(&mut self, stars: u8) {
        self.ratings = toggled_to(self.ratings, below(stars));
    }

    pub(crate) fn star_bound(&self) -> Option<StarBound> {
        (1..=MOST_STARS as u8).find_map(|stars| match self.ratings {
            ratings if ratings == at_least(stars) => Some(StarBound::AtLeast(stars)),
            ratings if ratings == below(stars) => Some(StarBound::Below(stars)),
            _ => None,
        })
    }

    pub(crate) fn toggle_tagged_only(&mut self) {
        self.choose(MarkOption::Flag(FlagOption::Tagged), Choice::Pick);
    }

    pub(crate) fn toggle_rated_only(&mut self) {
        self.toggle_at_least(1);
    }

    pub(crate) fn same_effect(&self, other: &Self) -> bool {
        let same_labels = (0..LABEL_OPTIONS)
            .all(|position| self.labels.shows(position) == other.labels.shows(position));
        same_labels
            && [true, false].into_iter().all(|tagged| {
                unrejected_ratings()
                    .chain([Rating::REJECTED])
                    .all(|rating| {
                        self.shows_flag_and_rating(tagged, rating)
                            == other.shows_flag_and_rating(tagged, rating)
                    })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Choice::{AddToPicks, Hide, Pick};
    use super::*;
    use crate::state::tests::record_named;

    const TAGGED: MarkOption = MarkOption::Flag(FlagOption::Tagged);
    const UNTAGGED: MarkOption = MarkOption::Flag(FlagOption::Untagged);
    const REJECTED_FLAG: MarkOption = MarkOption::Flag(FlagOption::Rejected);
    const RED: MarkOption = MarkOption::Label(LabelOption::Label(ColorLabel::Red));
    const BLUE: MarkOption = MarkOption::Label(LabelOption::Label(ColorLabel::Blue));
    const NO_LABEL: MarkOption = MarkOption::Label(LabelOption::NoLabel);

    fn photo(rating: Rating, label: Option<ColorLabel>, tagged: bool) -> ImageRecord {
        let mut record = record_named("a.NEF");
        record.rating = rating;
        record.label = label;
        record.tagged = tagged;
        record
    }

    fn stars(count: u8) -> Rating {
        Rating::new(count).unwrap()
    }

    fn filter_after(choices: &[(MarkOption, Choice)]) -> MarkFilter {
        let mut filter = MarkFilter::default();
        for &(option, choice) in choices {
            filter.choose(option, choice);
        }
        filter
    }

    fn shown_labels(filter: &MarkFilter) -> Vec<LabelOption> {
        LabelOption::ALL
            .into_iter()
            .filter(|label| filter.labels.shows(label.position()))
            .collect()
    }

    #[test]
    fn shows_every_photo_until_something_is_chosen() {
        let filter = MarkFilter::default();

        assert!(!filter.hides_something());
        assert!(filter.shows(&photo(stars(0), None, false)));
        assert!(filter.shows(&photo(Rating::REJECTED, Some(ColorLabel::Purple), true)));
    }

    #[test]
    fn a_pick_replaces_the_one_before_and_picking_it_again_clears_it() {
        let blue = filter_after(&[(RED, Pick), (BLUE, Pick)]);
        assert_eq!(shown_labels(&blue), [LabelOption::Label(ColorLabel::Blue)]);

        let cleared = filter_after(&[(BLUE, Pick), (BLUE, Pick)]);
        assert_eq!(cleared, MarkFilter::default());
    }

    #[test]
    fn adding_to_the_picks_shows_either_and_adding_again_takes_one_out() {
        let either = filter_after(&[(RED, Pick), (NO_LABEL, AddToPicks)]);
        assert_eq!(
            shown_labels(&either),
            [LabelOption::Label(ColorLabel::Red), LabelOption::NoLabel]
        );

        let only_red = filter_after(&[(RED, Pick), (BLUE, AddToPicks), (BLUE, AddToPicks)]);
        assert_eq!(only_red, filter_after(&[(RED, Pick)]));
    }

    #[test]
    fn hiding_shows_everything_else_and_any_choice_of_a_hidden_option_shows_it_again() {
        let not_red = filter_after(&[(RED, Hide)]);
        assert!(!not_red.shows(&photo(stars(0), Some(ColorLabel::Red), false)));
        assert_eq!(shown_labels(&not_red).len(), LABEL_OPTIONS - 1);

        for choice in [Pick, AddToPicks, Hide] {
            let shown_again = filter_after(&[(RED, Hide), (BLUE, Hide), (RED, choice)]);
            assert_eq!(shown_again, filter_after(&[(BLUE, Hide)]), "{choice:?}");
        }
    }

    #[test]
    fn picking_and_hiding_replace_each_other_within_a_group() {
        assert_eq!(
            filter_after(&[(RED, Hide), (BLUE, Pick)]),
            filter_after(&[(BLUE, Pick)])
        );
        assert_eq!(
            filter_after(&[(RED, Pick), (BLUE, Hide)]),
            filter_after(&[(BLUE, Hide)])
        );
    }

    #[test]
    fn picking_every_option_of_a_group_is_no_filter() {
        let every_flag = [
            (TAGGED, Pick),
            (UNTAGGED, AddToPicks),
            (REJECTED_FLAG, AddToPicks),
        ];

        assert_eq!(filter_after(&every_flag), MarkFilter::default());
    }

    #[test]
    fn tagged_and_rejected_show_photos_with_either_flag() {
        let filter = filter_after(&[(TAGGED, Pick), (REJECTED_FLAG, AddToPicks)]);

        assert!(filter.shows(&photo(stars(0), None, true)));
        assert!(filter.shows(&photo(Rating::REJECTED, None, false)));
        assert!(!filter.shows(&photo(stars(5), None, false)));
    }

    #[test]
    fn hiding_rejected_leaves_every_other_photo() {
        let filter = filter_after(&[(REJECTED_FLAG, Hide)]);

        assert!(!filter.shows(&photo(Rating::REJECTED, None, true)));
        assert!(filter.shows(&photo(stars(0), None, false)));
    }

    #[test]
    fn a_lowest_rating_leaves_rejected_photos_out_unless_rejected_is_picked() {
        let mut filter = MarkFilter::default();
        filter.toggle_at_least(3);
        assert!(filter.shows(&photo(stars(3), None, false)));
        assert!(!filter.shows(&photo(stars(2), None, false)));
        assert!(!filter.shows(&photo(Rating::REJECTED, None, false)));

        filter.choose(REJECTED_FLAG, Pick);

        assert!(filter.shows(&photo(Rating::REJECTED, None, false)));
        assert!(filter.shows(&photo(stars(3), None, false)));
        assert!(!filter.shows(&photo(stars(2), None, false)));
    }

    #[test]
    fn fewer_stars_than_a_bound_shows_the_unrated_and_rejected_too() {
        let mut filter = MarkFilter::default();
        filter.toggle_below(2);

        assert!(filter.shows(&photo(stars(1), None, false)));
        assert!(filter.shows(&photo(stars(0), None, false)));
        assert!(filter.shows(&photo(Rating::REJECTED, None, false)));
        assert!(!filter.shows(&photo(stars(2), None, false)));
        assert!(!filter.shows(&photo(stars(5), None, false)));
    }

    #[test]
    fn choosing_the_same_star_either_way_clears_an_upper_bound() {
        let choices: [fn(&mut MarkFilter, u8); 2] =
            [MarkFilter::toggle_below, MarkFilter::toggle_at_least];
        for choose in choices {
            let mut filter = MarkFilter::default();
            filter.toggle_below(3);
            choose(&mut filter, 3);
            assert_eq!(filter, MarkFilter::default());
        }
    }

    #[test]
    fn hiding_a_rating_says_nothing_about_rejected_photos() {
        let filter = filter_after(&[(MarkOption::Rating(stars(0)), Hide)]);

        assert!(!filter.shows(&photo(stars(0), None, false)));
        assert!(filter.shows(&photo(Rating::REJECTED, None, false)));
    }

    #[test]
    fn groups_combine() {
        let mut filter = filter_after(&[(TAGGED, Pick), (RED, Hide)]);
        filter.toggle_at_least(1);

        assert!(filter.shows(&photo(stars(2), None, true)));
        assert!(!filter.shows(&photo(stars(2), None, false)));
        assert!(!filter.shows(&photo(stars(2), Some(ColorLabel::Red), true)));
        assert!(!filter.shows(&photo(stars(0), None, true)));
        assert_eq!(filter.groups_in_use(), 3);
    }

    #[test]
    fn tagged_only_and_rated_only_switch_on_and_off() {
        let mut filter = MarkFilter::default();
        filter.toggle_tagged_only();
        filter.toggle_rated_only();
        assert!(filter.shows(&photo(stars(1), None, true)));
        assert!(!filter.shows(&photo(stars(1), None, false)));
        assert!(!filter.shows(&photo(stars(0), None, true)));

        filter.toggle_tagged_only();
        filter.toggle_rated_only();

        assert_eq!(filter, MarkFilter::default());
    }

    #[test]
    fn hiding_untagged_has_the_same_effect_as_picking_tagged() {
        let picked = filter_after(&[(TAGGED, Pick)]);

        assert!(filter_after(&[(UNTAGGED, Hide)]).same_effect(&picked));
        assert!(!filter_after(&[(REJECTED_FLAG, Hide)]).same_effect(&picked));
        assert!(!MarkFilter::default().same_effect(&picked));
    }
}
