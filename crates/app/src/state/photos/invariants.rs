use super::{Photos, Placeholder};

impl Photos {
    pub(in crate::state) fn check_invariants(&self, saved_filter_count: usize) {
        self.check_placeholders_point_at_listed_photos();
        self.check_the_path_index_holds_exactly_the_listed_photos();
        self.check_orientations_point_at_listed_photos();
        self.check_awaited_capture_facts_stay_within_the_photos();
        self.check_library_counts_stay_within_the_photo_count(saved_filter_count);
    }

    fn check_placeholders_point_at_listed_photos(&self) {
        let mut withdrawn = 0;
        for (photo, placeholder) in self.placeholders.entries() {
            debug_assert!(
                photo < self.records.len(),
                "every placeholder holds a listed photo"
            );
            withdrawn += usize::from(placeholder == Placeholder::Withdrawn);
        }
        debug_assert!(
            withdrawn == self.placeholders.withdrawn_count(),
            "the withdrawn count matches the withdrawn placeholders"
        );
    }

    fn check_the_path_index_holds_exactly_the_listed_photos(&self) {
        let mut listed = 0;
        for (index, record) in self.records.iter().enumerate() {
            if !self.placeholders.contains(index) {
                listed += 1;
                debug_assert!(
                    self.paths.holds(&record.path, index),
                    "every listed photo is found by its path"
                );
            }
        }
        debug_assert!(
            self.paths.entry_count() == listed,
            "only listed photos are found by a path"
        );
    }

    fn check_orientations_point_at_listed_photos(&self) {
        for &photo in self.orientations.keys() {
            debug_assert!(
                photo < self.records.len(),
                "every rotated photo index is a listed photo"
            );
        }
    }

    fn check_awaited_capture_facts_stay_within_the_photos(&self) {
        debug_assert!(
            self.facts_awaited <= self.records.len(),
            "awaited capture facts never outnumber the photos"
        );
    }

    fn check_library_counts_stay_within_the_photo_count(&self, saved_filter_count: usize) {
        debug_assert!(
            self.counts.in_scope <= self.photo_count(),
            "the in-scope count never exceeds the photo count"
        );
        debug_assert!(
            self.counts.tagged_in_scope <= self.counts.in_scope,
            "the tagged-in-scope count never exceeds the in-scope count"
        );
        debug_assert!(
            self.counts.by_stars.iter().sum::<usize>() == self.counts.in_scope,
            "the star counts add up to the in-scope count"
        );
        debug_assert!(
            self.counts.by_label.iter().sum::<usize>() == self.counts.in_scope,
            "the label counts add up to the in-scope count"
        );
        debug_assert!(
            self.counts.by_saved_filter.len() == saved_filter_count,
            "every saved filter has its own count"
        );
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::Orientation;

    use super::super::Placeholders;
    use super::*;
    use crate::saved_filters::SavedFilter;
    use crate::state::Filter;
    use crate::state::tests::five_column_state;

    #[test]
    #[should_panic(expected = "every placeholder holds a listed photo")]
    fn check_invariants_rejects_a_placeholder_holding_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.photos.placeholders.set(9, Placeholder::Copying);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the withdrawn count matches the withdrawn placeholders")]
    fn check_invariants_rejects_a_withdrawn_count_without_matching_placeholders() {
        let mut state = five_column_state(3);
        state.photos.placeholders = Placeholders::with_withdrawn_count(2);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every listed photo is found by its path")]
    fn check_invariants_rejects_a_path_changed_behind_the_path_index() {
        let mut state = five_column_state(3);
        state.photos.records[1].path = "elsewhere.NEF".into();

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every rotated photo index is a listed photo")]
    fn check_invariants_rejects_a_rotation_pointing_at_an_unlisted_photo() {
        let mut state = five_column_state(3);
        state.photos.orientations.insert(9, Orientation::Rotate90);

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "awaited capture facts never outnumber the photos")]
    fn check_invariants_rejects_more_awaited_capture_facts_than_photos() {
        let mut state = five_column_state(3);
        state.photos.facts_awaited = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the in-scope count never exceeds the photo count")]
    fn check_invariants_rejects_an_in_scope_count_beyond_the_photo_count() {
        let mut state = five_column_state(3);
        state.photos.counts.in_scope = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the tagged-in-scope count never exceeds the in-scope count")]
    fn check_invariants_rejects_a_tagged_count_beyond_the_in_scope_count() {
        let mut state = five_column_state(3);
        state.photos.counts.tagged_in_scope = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the star counts add up to the in-scope count")]
    fn check_invariants_rejects_star_counts_that_do_not_add_up_to_the_in_scope_count() {
        let mut state = five_column_state(3);
        state.photos.counts.by_stars[0] = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "the label counts add up to the in-scope count")]
    fn check_invariants_rejects_label_counts_that_do_not_add_up_to_the_in_scope_count() {
        let mut state = five_column_state(3);
        state.photos.counts.by_label[0] = 99;

        state.check_invariants();
    }

    #[test]
    #[should_panic(expected = "every saved filter has its own count")]
    fn check_invariants_rejects_saved_filter_counts_out_of_step_with_the_saved_filters() {
        let mut state = five_column_state(3);
        state.settings.saved_filters.push(SavedFilter::from_filter(
            "D5".to_owned(),
            &Filter::default(),
        ));

        state.check_invariants();
    }
}
