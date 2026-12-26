use serde::{Deserialize, Serialize};

use crate::saved_marks::{self, SavedChecks, SavedMarks};
use crate::state::{
    DetailFilters, Filter, FlagOption, LabelOption, MarkFilter, MarkOption, Standing, StarBound,
    UploadMark, unrejected_ratings,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SentFilter {
    #[default]
    Any,
    Sent,
    Unsent,
    Failed,
}

impl SentFilter {
    pub(crate) const ALL: [SentFilter; 4] = [
        SentFilter::Any,
        SentFilter::Sent,
        SentFilter::Unsent,
        SentFilter::Failed,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            SentFilter::Any => "Any",
            SentFilter::Sent => "Sent",
            SentFilter::Unsent => "Unsent",
            SentFilter::Failed => "Failed",
        }
    }

    pub(crate) fn is_any(&self) -> bool {
        *self == SentFilter::Any
    }

    pub(crate) fn matches(self, mark: Option<UploadMark>) -> bool {
        match self {
            SentFilter::Any => true,
            SentFilter::Sent => mark == Some(UploadMark::Sent),
            SentFilter::Unsent => mark != Some(UploadMark::Sent),
            SentFilter::Failed => mark == Some(UploadMark::Failed),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedFilter {
    pub(crate) name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) marks: Option<SavedMarks>,
    #[serde(skip_serializing)]
    pub(crate) tags: SavedChecks,
    #[serde(skip_serializing)]
    pub(crate) stars: SavedChecks,
    #[serde(skip_serializing)]
    pub(crate) labels: SavedChecks,
    #[serde(skip_serializing_if = "SentFilter::is_any")]
    pub(crate) sent: SentFilter,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) camera: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) search_text: String,
    #[serde(skip_serializing_if = "DetailFilters::is_unused")]
    pub(crate) details: DetailFilters,
}

impl SavedFilter {
    pub(crate) fn from_filter(name: String, filter: &Filter) -> Self {
        Self {
            name,
            marks: Some(SavedMarks::of(&filter.marks)),
            tags: SavedChecks::default(),
            stars: SavedChecks::default(),
            labels: SavedChecks::default(),
            sent: filter.sent,
            camera: filter.camera.clone(),
            search_text: filter.search_text.clone(),
            details: filter.details.clone(),
        }
    }

    pub(crate) fn to_filter(&self) -> Filter {
        Filter {
            marks: saved_marks::restored(
                self.marks.as_ref(),
                [&self.tags, &self.stars, &self.labels],
            ),
            sent: self.sent,
            camera: self.camera.clone(),
            search_text: self.search_text.clone(),
            details: self.details.clone(),
        }
    }

    pub(crate) fn matches_active(&self, active: &Filter) -> bool {
        self.to_filter().same_effect(active)
    }

    pub(crate) fn summary(&self) -> String {
        let filter = self.to_filter();
        let mut parts = Vec::new();
        if let Some(camera) = &filter.camera {
            parts.push(camera.clone());
        }
        parts.extend(filter.details.summary_parts());
        let sent = (!filter.sent.is_any()).then(|| filter.sent.name().to_owned());
        let marks = [
            flag_summary(&filter.marks),
            star_summary(&filter.marks),
            label_summary(&filter.marks),
            sent,
        ];
        for words in marks.into_iter().flatten() {
            let words = match parts.is_empty() {
                true => words,
                false => words.to_lowercase(),
            };
            parts.push(words);
        }
        let search = filter.search_text.trim();
        if !search.is_empty() {
            parts.push(format!("\"{search}\""));
        }
        match parts.is_empty() {
            true => "All".to_owned(),
            false => parts.join(", "),
        }
    }
}

fn flag_summary(marks: &MarkFilter) -> Option<String> {
    let names = FlagOption::ALL.map(|flag| (MarkOption::Flag(flag), flag_name(flag)));
    joined_names(marks, &names)
}

fn label_summary(marks: &MarkFilter) -> Option<String> {
    let names = LabelOption::ALL.map(|label| (MarkOption::Label(label), label_name(label)));
    joined_names(marks, &names)
}

fn joined_names(marks: &MarkFilter, options: &[(MarkOption, &str)]) -> Option<String> {
    let named = |standing| {
        let names: Vec<&str> = options
            .iter()
            .filter(|(option, _)| marks.standing(*option) == standing)
            .map(|&(_, name)| name)
            .collect();
        (!names.is_empty()).then(|| names.join(", "))
    };
    let hidden = named(Standing::Hidden).map(|names| format!("Not {}", names.to_lowercase()));
    named(Standing::Picked).or(hidden)
}

fn star_summary(marks: &MarkFilter) -> Option<String> {
    if let Some(StarBound::Below(stars)) = marks.star_bound() {
        return Some(format!("Under {stars}★"));
    }
    let stars_of = |standing| {
        let stars: Vec<u8> = unrejected_ratings()
            .filter(|&rating| marks.standing(MarkOption::Rating(rating)) == standing)
            .map(|rating| rating.stars())
            .collect();
        written_stars(&stars)
    };
    let hidden = stars_of(Standing::Hidden).map(|stars| format!("Not {stars}"));
    stars_of(Standing::Picked).or(hidden)
}

fn written_stars(stars: &[u8]) -> Option<String> {
    let (&fewest, &most) = (stars.first()?, stars.last()?);
    if stars.len() >= 2 && usize::from(most - fewest) == stars.len() - 1 {
        return Some(format!("{fewest}–{most}★"));
    }
    let digits: Vec<String> = stars.iter().map(|star| star.to_string()).collect();
    Some(format!("{}★", digits.join(",")))
}

pub(crate) fn flag_name(flag: FlagOption) -> &'static str {
    match flag {
        FlagOption::Tagged => "Tagged",
        FlagOption::Untagged => "Untagged",
        FlagOption::Rejected => "Rejected",
    }
}

pub(crate) fn label_name(option: LabelOption) -> &'static str {
    match option {
        LabelOption::Label(photorig_core::ColorLabel::Red) => "Red",
        LabelOption::Label(photorig_core::ColorLabel::Yellow) => "Yellow",
        LabelOption::Label(photorig_core::ColorLabel::Green) => "Green",
        LabelOption::Label(photorig_core::ColorLabel::Blue) => "Blue",
        LabelOption::Label(photorig_core::ColorLabel::Purple) => "Purple",
        LabelOption::NoLabel => "No label",
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::Rating;

    use super::*;
    use crate::settings::Settings;
    use crate::state::tests::record_named;

    #[test]
    fn sent_filter_matches_each_upload_status() {
        assert!(SentFilter::Any.matches(None));
        assert!(SentFilter::Any.matches(Some(UploadMark::Sent)));
        assert!(SentFilter::Sent.matches(Some(UploadMark::Sent)));
        assert!(!SentFilter::Sent.matches(None));
        assert!(!SentFilter::Sent.matches(Some(UploadMark::Failed)));
        assert!(SentFilter::Unsent.matches(None));
        assert!(SentFilter::Unsent.matches(Some(UploadMark::Failed)));
        assert!(SentFilter::Unsent.matches(Some(UploadMark::Sending)));
        assert!(!SentFilter::Unsent.matches(Some(UploadMark::Sent)));
        assert!(SentFilter::Failed.matches(Some(UploadMark::Failed)));
        assert!(!SentFilter::Failed.matches(Some(UploadMark::Sent)));
        assert!(!SentFilter::Failed.matches(None));
    }

    #[test]
    fn saved_filter_round_trips_through_settings_toml() {
        let mut filter = Filter::default();
        filter.marks.toggle_tagged_only();
        filter.marks.toggle_at_least(4);
        filter.sent = SentFilter::Unsent;
        filter.camera = Some("NIKON Z 6".to_owned());
        filter.search_text = "derby".to_owned();
        let saved_filter = SavedFilter::from_filter("To send".to_owned(), &filter);
        let mut settings = Settings::default();
        settings.saved_filters.push(saved_filter.clone());

        let toml_text = settings.to_toml().unwrap();
        let read_back: Settings = toml::from_str(&toml_text).unwrap();

        assert_eq!(read_back.saved_filters, vec![saved_filter.clone()]);
        assert!(read_back.saved_filters[0].matches_active(&filter));
        assert_eq!(
            saved_filter.summary(),
            "NIKON Z 6, tagged, 4–5★, unsent, \"derby\""
        );
    }

    #[test]
    fn a_filter_for_fewer_stars_is_summed_up_by_its_bound() {
        let mut filter = Filter::default();
        filter.marks.toggle_below(2);

        let saved_filter = SavedFilter::from_filter("Weak".to_owned(), &filter);

        assert_eq!(saved_filter.summary(), "Under 2★");
        assert_eq!(saved_filter.to_filter(), filter);
    }

    #[test]
    fn a_filter_saved_before_rejecting_existed_shows_the_same_photos() {
        let older: Settings = toml::from_str(
            "[[saved_filters]]\nname = \"Rated\"\n\
             stars = { enabled = true, checked = [false, true, true, true, true, true] }\n\
             [[saved_filters]]\nname = \"Unrated and best\"\n\
             stars = { enabled = true, checked = [true, false, false, false, false, true] }\n",
        )
        .unwrap();
        let shows_rejected = |index: usize| {
            let filter = older.saved_filters[index].to_filter();
            let mut rejected = record_named("a.NEF");
            rejected.rating = Rating::REJECTED;
            filter.marks.shows(&rejected)
        };

        assert!(!shows_rejected(0));
        assert!(shows_rejected(1));
        assert_eq!(older.saved_filters[0].summary(), "1–5★");
        assert_eq!(older.saved_filters[1].summary(), "Not 1–4★");
    }

    #[test]
    fn sidebar_defaults_keep_cameras_shown_and_filters_hidden_for_older_settings() {
        let older: Settings = toml::from_str("[general]\nauto_advance = true\n").unwrap();

        assert!(older.general.show_cameras_in_sidebar);
        assert!(!older.general.show_filters_in_sidebar);
        assert!(older.saved_filters.is_empty());
    }
}
