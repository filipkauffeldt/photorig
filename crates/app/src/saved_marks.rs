use serde::{Deserialize, Serialize};

use crate::state::{FLAG_OPTIONS, LABEL_OPTIONS, MarkFilter, Picks, RATING_OPTIONS};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedMarks {
    flags: SavedPicks,
    ratings: SavedPicks,
    labels: SavedPicks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedPicks {
    Only(Vec<bool>),
    AllExcept(Vec<bool>),
}

impl Default for SavedPicks {
    fn default() -> Self {
        SavedPicks::AllExcept(Vec::new())
    }
}

impl SavedMarks {
    pub(crate) fn of(marks: &MarkFilter) -> Self {
        Self {
            flags: saved_picks(&marks.flags),
            ratings: saved_picks(&marks.ratings),
            labels: saved_picks(&marks.labels),
        }
    }

    fn to_marks(&self) -> MarkFilter {
        MarkFilter {
            flags: restored_picks(&self.flags),
            ratings: restored_picks(&self.ratings),
            labels: restored_picks(&self.labels),
        }
    }
}

fn saved_picks<const OPTIONS: usize>(picks: &Picks<OPTIONS>) -> SavedPicks {
    match picks {
        Picks::Only(picked) => SavedPicks::Only(picked.to_vec()),
        Picks::AllExcept(hidden) => SavedPicks::AllExcept(hidden.to_vec()),
    }
}

fn restored_picks<const OPTIONS: usize>(saved: &SavedPicks) -> Picks<OPTIONS> {
    match saved {
        SavedPicks::Only(picked) => all_options(picked).map(Picks::only),
        SavedPicks::AllExcept(hidden) => all_options(hidden).map(Picks::AllExcept),
    }
    .unwrap_or_default()
}

fn all_options<const OPTIONS: usize>(options: &[bool]) -> Option<[bool; OPTIONS]> {
    options.try_into().ok()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedChecks {
    enabled: bool,
    checked: Vec<bool>,
}

impl Default for SavedChecks {
    fn default() -> Self {
        Self {
            enabled: true,
            checked: Vec::new(),
        }
    }
}

impl SavedChecks {
    fn unchecked<const OPTIONS: usize>(&self) -> [bool; OPTIONS] {
        match all_options::<OPTIONS>(&self.checked) {
            Some(checked) if self.enabled => checked.map(|checked| !checked),
            _ => [false; OPTIONS],
        }
    }

    // Six star boxes were saved before photos could be rejected, when a rejected one counted as unrated.
    fn unchecked_rejected_and_ratings(&self) -> (bool, [bool; RATING_OPTIONS]) {
        match self.checked.len() {
            RATING_OPTIONS => {
                let ratings = self.unchecked();
                (ratings[0], ratings)
            }
            _ => {
                let [rejected, ratings @ ..] = self.unchecked::<{ RATING_OPTIONS + 1 }>();
                (rejected, ratings)
            }
        }
    }
}

pub(crate) fn restored(
    marks: Option<&SavedMarks>,
    [tags, stars, labels]: [&SavedChecks; 3],
) -> MarkFilter {
    match marks {
        Some(marks) => marks.to_marks(),
        None => marks_saved_as_checks(tags, stars, labels),
    }
}

fn marks_saved_as_checks(
    tags: &SavedChecks,
    stars: &SavedChecks,
    labels: &SavedChecks,
) -> MarkFilter {
    let [tagged, untagged] = tags.unchecked();
    let (rejected, ratings) = stars.unchecked_rejected_and_ratings();
    let as_hidden = MarkFilter {
        flags: Picks::AllExcept([tagged, untagged, rejected]),
        ratings: Picks::AllExcept(ratings),
        labels: Picks::AllExcept(labels.unchecked::<LABEL_OPTIONS>()),
    };
    as_picks_where_that_shows_the_same(as_hidden, [tagged, untagged], ratings)
}

fn as_picks_where_that_shows_the_same(
    as_hidden: MarkFilter,
    [tagged_hidden, untagged_hidden]: [bool; 2],
    ratings_hidden: [bool; RATING_OPTIONS],
) -> MarkFilter {
    let picked_ratings = Picks::only(ratings_hidden.map(|hidden| !hidden));
    let picked_flags: Picks<FLAG_OPTIONS> = Picks::only([!tagged_hidden, !untagged_hidden, false]);
    let flags_to_try = [Picks::default(), picked_flags, as_hidden.flags];
    let candidates = [picked_ratings, as_hidden.ratings]
        .into_iter()
        .flat_map(|ratings| flags_to_try.map(|flags| (flags, ratings)));
    candidates
        .map(|(flags, ratings)| MarkFilter {
            flags,
            ratings,
            ..as_hidden.clone()
        })
        .find(|candidate| candidate.same_effect(&as_hidden))
        .unwrap_or(as_hidden)
}

#[cfg(test)]
mod tests {
    use photorig_core::{ColorLabel, ImageRecord, Rating};

    use super::*;
    use crate::state::tests::record_named;
    use crate::state::{Choice, FlagOption, MarkOption};

    fn checks<const OPTIONS: usize>(checked: [bool; OPTIONS]) -> SavedChecks {
        SavedChecks {
            enabled: true,
            checked: checked.to_vec(),
        }
    }

    fn photo(tagged: bool, rating: Rating) -> ImageRecord {
        let mut record = record_named("a.NEF");
        record.tagged = tagged;
        record.rating = rating;
        record
    }

    fn every_set_of<const OPTIONS: usize>() -> impl Iterator<Item = [bool; OPTIONS]> {
        (0..1_usize << OPTIONS)
            .map(|bits| std::array::from_fn(|position| bits >> position & 1 == 1))
    }

    #[test]
    fn every_filter_saved_as_checks_shows_the_same_photos_as_before() {
        for tags in every_set_of::<2>() {
            for stars in every_set_of::<7>() {
                let marks =
                    marks_saved_as_checks(&checks(tags), &checks(stars), &SavedChecks::default());
                for (tag, tagged) in [true, false].into_iter().enumerate() {
                    for star in 0..=6 {
                        let rating = match star {
                            0 => Rating::REJECTED,
                            _ => Rating::new(star as u8 - 1).unwrap(),
                        };
                        assert_eq!(
                            marks.shows(&photo(tagged, rating)),
                            tags[tag] && stars[star],
                            "{tags:?} {stars:?} {tagged} {rating:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn tagged_with_three_stars_and_up_comes_back_as_picks() {
        let marks = marks_saved_as_checks(
            &checks([true, false]),
            &checks([false, false, false, false, true, true, true]),
            &SavedChecks::default(),
        );

        let mut wanted = MarkFilter::default();
        wanted.choose(MarkOption::Flag(FlagOption::Tagged), Choice::Pick);
        wanted.toggle_at_least(3);
        assert_eq!(marks, wanted);
    }

    #[test]
    fn a_group_that_was_switched_off_hides_nothing() {
        let off = SavedChecks {
            enabled: false,
            checked: vec![false; LABEL_OPTIONS],
        };

        let marks = marks_saved_as_checks(&SavedChecks::default(), &SavedChecks::default(), &off);

        assert_eq!(marks, MarkFilter::default());
    }

    #[test]
    fn hidden_and_picked_marks_come_back_as_they_were() {
        let mut marks = MarkFilter::default();
        marks.choose(MarkOption::Flag(FlagOption::Rejected), Choice::Hide);
        marks.toggle_at_least(3);
        let red = crate::state::LabelOption::Label(ColorLabel::Red);
        marks.choose(MarkOption::Label(red), Choice::Hide);

        assert_eq!(SavedMarks::of(&marks).to_marks(), marks);
    }
}
