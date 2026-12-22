use photorig_core::Rating;
use serde::{Deserialize, Serialize};

use crate::folder_views_file::SavedChecks;
use crate::state::{
    CheckGroup, DetailFilters, Filter, LABEL_OPTIONS, LabelOption, MarkFilter, TAG_OPTIONS,
    TagOption, UploadMark, filterable_ratings,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SavedFilter {
    pub(crate) name: String,
    pub(crate) tags: SavedChecks,
    pub(crate) stars: SavedChecks,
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

impl Default for SavedFilter {
    fn default() -> Self {
        Self::from_filter(String::new(), &Filter::default())
    }
}

impl SavedFilter {
    pub(crate) fn from_filter(name: String, filter: &Filter) -> Self {
        Self {
            name,
            tags: saved_checks(&filter.marks.tags),
            stars: saved_checks(&filter.marks.stars),
            labels: saved_checks(&filter.marks.labels),
            sent: filter.sent,
            camera: filter.camera.clone(),
            search_text: filter.search_text.clone(),
            details: filter.details.clone(),
        }
    }

    pub(crate) fn to_filter(&self) -> Filter {
        Filter {
            marks: MarkFilter {
                tags: CheckGroup::<TAG_OPTIONS>::restored(self.tags.enabled, &self.tags.checked),
                stars: CheckGroup::restored_stars(self.stars.enabled, &self.stars.checked),
                labels: CheckGroup::<LABEL_OPTIONS>::restored(
                    self.labels.enabled,
                    &self.labels.checked,
                ),
            },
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
        if let Some(tags) = tag_summary(&filter.marks) {
            parts.push(tags.to_owned());
        }
        if let Some(stars) = star_summary(&filter.marks) {
            parts.push(stars);
        }
        if let Some(labels) = label_summary(&filter.marks) {
            parts.push(labels);
        }
        if !filter.sent.is_any() {
            parts.push(filter.sent.name().to_owned());
        }
        let search = filter.search_text.trim();
        if !search.is_empty() {
            parts.push(format!("\"{search}\""));
        }
        match parts.is_empty() {
            true => "All".to_owned(),
            false => parts.join(" · "),
        }
    }
}

fn saved_checks<const OPTIONS: usize>(group: &CheckGroup<OPTIONS>) -> SavedChecks {
    SavedChecks {
        enabled: group.enabled,
        checked: group.checked_options().to_vec(),
    }
}

fn tag_summary(marks: &MarkFilter) -> Option<&'static str> {
    if !marks.tags.hides_something() {
        return None;
    }
    match (
        marks.is_tag_checked(TagOption::Tagged),
        marks.is_tag_checked(TagOption::Untagged),
    ) {
        (true, false) => Some("Tagged"),
        (false, true) => Some("Untagged"),
        (false, false) => Some("No tags"),
        (true, true) => None,
    }
}

fn star_summary(marks: &MarkFilter) -> Option<String> {
    if !marks.stars.hides_something() {
        return None;
    }
    let checked: Vec<usize> = filterable_ratings()
        .filter(|&rating| !rating.is_rejected() && marks.is_rating_checked(rating))
        .map(|rating| usize::from(rating.stars()))
        .collect();
    let rejected = marks
        .is_rating_checked(Rating::REJECTED)
        .then(|| "Rejected".to_owned());
    let shown: Vec<String> = [checked_stars_summary(&checked), rejected]
        .into_iter()
        .flatten()
        .collect();
    match shown.is_empty() {
        true => Some("No stars".to_owned()),
        false => Some(shown.join(", ")),
    }
}

fn checked_stars_summary(checked: &[usize]) -> Option<String> {
    let (&fewest, &most) = (checked.first()?, checked.last()?);
    if checked.len() >= 2 && most - fewest == checked.len() - 1 {
        return Some(format!("{fewest}–{most}★"));
    }
    let digits: Vec<String> = checked.iter().map(|star| star.to_string()).collect();
    Some(format!("{}★", digits.join(",")))
}

fn label_summary(marks: &MarkFilter) -> Option<String> {
    if !marks.labels.hides_something() {
        return None;
    }
    let names: Vec<&'static str> = LabelOption::ALL
        .into_iter()
        .filter(|&option| marks.is_label_checked(option))
        .map(label_name)
        .collect();
    match names.is_empty() {
        true => Some("No labels".to_owned()),
        false => Some(names.join(", ")),
    }
}

fn label_name(option: LabelOption) -> &'static str {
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
    use super::*;
    use crate::settings::Settings;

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
        filter.marks.toggle_tag(TagOption::Untagged);
        filterable_ratings()
            .filter(|rating| rating.stars() <= 3)
            .for_each(|rating| filter.marks.toggle_rating(rating));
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
            "NIKON Z 6 · Tagged · 4–5★ · Unsent · \"derby\""
        );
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
            filter.marks.is_rating_checked(Rating::REJECTED)
        };

        assert!(!shows_rejected(0));
        assert!(shows_rejected(1));
        assert_eq!(older.saved_filters[0].summary(), "1–5★");
        assert_eq!(older.saved_filters[1].summary(), "0,5★, Rejected");
    }

    #[test]
    fn sidebar_defaults_keep_cameras_shown_and_filters_hidden_for_older_settings() {
        let older: Settings = toml::from_str("[general]\nauto_advance = true\n").unwrap();

        assert!(older.general.show_cameras_in_sidebar);
        assert!(!older.general.show_filters_in_sidebar);
        assert!(older.saved_filters.is_empty());
    }
}
