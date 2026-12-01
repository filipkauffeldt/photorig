use cull_core::{ColorLabel, ImageRecord, Rating};

use super::Placeholders;

pub(crate) const FILTERED_MINIMUM_RATING: Rating = Rating(3);

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Filter {
    pub(crate) tagged_only: bool,
    pub(crate) rated_only: bool,
    pub(crate) labels: Vec<ColorLabel>,
    pub(crate) camera: Option<String>,
    pub(crate) search_text: String,
}

impl Filter {
    pub(crate) fn matches(&self, record: &ImageRecord) -> bool {
        self.is_in_scope(record) && self.passes_marks(record)
    }

    pub(crate) fn is_in_scope(&self, record: &ImageRecord) -> bool {
        self.is_from_chosen_camera(record) && self.matches_search(record)
    }

    pub(crate) fn filters_marks(&self) -> bool {
        self.tagged_only || self.rated_only || !self.labels.is_empty()
    }

    pub(crate) fn clear_mark_filters(&mut self) {
        self.tagged_only = false;
        self.rated_only = false;
        self.labels.clear();
    }

    pub(crate) fn toggle_label(&mut self, label: ColorLabel) {
        match self.labels.iter().position(|&chosen| chosen == label) {
            Some(position) => {
                self.labels.remove(position);
            }
            None => self.labels.push(label),
        }
    }

    pub(crate) fn toggle_camera(&mut self, camera: &str) {
        self.camera = match self.camera.as_deref() == Some(camera) {
            true => None,
            false => Some(camera.to_owned()),
        };
    }

    fn passes_marks(&self, record: &ImageRecord) -> bool {
        let tag_passes = !self.tagged_only || record.tagged;
        let rating_passes = !self.rated_only || record.rating >= FILTERED_MINIMUM_RATING;
        let label_passes = self.labels.is_empty()
            || record
                .label
                .is_some_and(|label| self.labels.contains(&label));
        tag_passes && rating_passes && label_passes
    }

    fn is_from_chosen_camera(&self, record: &ImageRecord) -> bool {
        self.camera
            .as_ref()
            .is_none_or(|camera| record.camera.model.as_ref() == Some(camera))
    }

    fn matches_search(&self, record: &ImageRecord) -> bool {
        if self.search_text.is_empty() {
            return true;
        }
        let wanted = self.search_text.to_lowercase();
        searchable_texts(record).any(|text| text.to_lowercase().contains(&wanted))
    }
}

fn searchable_texts(record: &ImageRecord) -> impl Iterator<Item = String> {
    record
        .path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .into_iter()
}

pub(crate) struct FilterCounts {
    pub(crate) in_scope: usize,
    pub(crate) tagged: usize,
    pub(crate) rated: usize,
}

pub(crate) fn count_for_filters(
    records: &[ImageRecord],
    placeholders: &Placeholders,
    filter: &Filter,
) -> FilterCounts {
    let mut counts = FilterCounts {
        in_scope: 0,
        tagged: 0,
        rated: 0,
    };
    let shown = records
        .iter()
        .enumerate()
        .filter(|&(index, record)| !placeholders.is_withdrawn(index) && filter.is_in_scope(record));
    for (_, record) in shown {
        counts.in_scope += 1;
        counts.tagged += usize::from(record.tagged);
        counts.rated += usize::from(record.rating >= FILTERED_MINIMUM_RATING);
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::record_named;

    #[test]
    fn combines_tag_rating_and_label_filters() {
        let mut record = record_named("a.NEF");
        record.tagged = true;
        record.rating = Rating(4);
        record.label = Some(ColorLabel::Red);
        let mut filter = Filter {
            tagged_only: true,
            rated_only: true,
            ..Filter::default()
        };
        filter.toggle_label(ColorLabel::Green);

        assert!(!filter.matches(&record));
        filter.toggle_label(ColorLabel::Red);
        assert!(filter.matches(&record));
        record.rating = Rating(2);
        assert!(!filter.matches(&record));
    }

    #[test]
    fn searches_file_names_without_regard_to_case() {
        let filter = Filter {
            search_text: "dsc_12".into(),
            ..Filter::default()
        };

        assert!(filter.matches(&record_named("DSC_1234.NEF")));
        assert!(!filter.matches(&record_named("DSC_2234.NEF")));
    }
}
