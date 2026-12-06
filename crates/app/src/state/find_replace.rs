use cull_core::MetadataFields;
use rune::{TextEdit, Tx};

use super::metadata_commands::counted;
use super::{LatestChange, Overlay, State};
use crate::metadata::{
    Excerpt, FindIn, Needle, Occurrence, excerpt_around, field_rank, item_text, occurrences_in,
    replacing_every_match, replacing_one,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
struct Place {
    order_position: usize,
    field_rank: usize,
    item: usize,
    offset: usize,
}

pub(crate) struct FindReplace {
    pub(crate) find: TextEdit,
    pub(crate) replacement: TextEdit,
    pub(crate) scope: FindIn,
    pub(crate) match_case: bool,
    pub(crate) whole_word: bool,
    resume_at: Place,
}

impl Default for FindReplace {
    fn default() -> Self {
        Self {
            find: TextEdit::new(""),
            replacement: TextEdit::new(""),
            scope: FindIn::default(),
            match_case: false,
            whole_word: false,
            resume_at: Place::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindTargets {
    Selected(usize),
    WholeFolder,
}

struct FoundMatch {
    record: usize,
    place: Place,
    occurrence: Occurrence,
}

struct FindReport {
    targets: FindTargets,
    matches: Vec<FoundMatch>,
    photos_with_matches: usize,
    current: Option<usize>,
}

impl FindReport {
    fn current_match(&self) -> Option<&FoundMatch> {
        self.matches.get(self.current?)
    }
}

pub(crate) struct FindPreview {
    pub(crate) file_name: String,
    pub(crate) number: usize,
    pub(crate) total: usize,
    pub(crate) found: Excerpt,
    pub(crate) replaced: Excerpt,
}

pub(crate) struct FindOverview {
    pub(crate) scope_line: String,
    pub(crate) preview: Option<FindPreview>,
}

impl FindOverview {
    pub(crate) fn has_a_match(&self) -> bool {
        self.preview.is_some()
    }
}

impl State {
    pub(crate) fn open_find_replace(&mut self, transaction: &mut Tx) -> bool {
        if self.overlay != Overlay::FindReplace {
            self.commit_open_field();
            self.find_replace = FindReplace::default();
            self.find_replace.resume_at = self.place_of_the_cursor();
            self.overlay = Overlay::FindReplace;
        }
        self.find_replace.find.focused = true;
        self.read_unknown_photos_in_background();
        self.settle_on_current_match(transaction);
        true
    }

    pub(crate) fn find_inputs_changed(&mut self, transaction: &mut Tx) {
        self.read_unknown_photos_in_background();
        self.settle_on_current_match(transaction);
    }

    pub(crate) fn find_is_reading(&self) -> bool {
        self.metadata.is_reading_in_background()
    }

    pub(crate) fn find_next_match(&mut self, transaction: &mut Tx) {
        self.commit_typing();
        let report = self.find_report();
        let Some(current) = report.current_match() else {
            return;
        };
        self.find_replace.resume_at = Place {
            offset: current.occurrence.range.end,
            ..current.place
        };
        self.settle_on_current_match(transaction);
    }

    pub(crate) fn replace_current_match(&mut self, transaction: &mut Tx) {
        self.commit_typing();
        let Some(record) = self.find_report().current_match().map(|found| found.record) else {
            return;
        };
        self.open_fields_of(record);
        let report = self.find_report();
        let Some(current) = report.current_match() else {
            return;
        };
        let replacement = self.find_replace.replacement.text.clone();
        let photo = self.records[current.record].id;
        let Some(before) = self.metadata.fields(photo) else {
            return;
        };
        let after = replacing_one(before, &current.occurrence, &replacement);
        let emptied_its_text = item_text(before, current.occurrence.field, current.occurrence.item)
            .is_some_and(|text| {
                text.len() == current.occurrence.range.len() && replacement.is_empty()
            });
        let resume_offset = match emptied_its_text {
            true => 0,
            false => current.occurrence.range.start + replacement.len(),
        };
        let resume_at = Place {
            offset: resume_offset,
            ..current.place
        };
        self.write_found_text(vec![(photo, after)]);
        self.find_replace.resume_at = resume_at;
        self.settle_on_current_match(transaction);
    }

    pub(crate) fn replace_every_match(&mut self) {
        self.commit_typing();
        self.open_photos_with_matches();
        let report = self.find_report();
        if report.matches.is_empty() {
            return;
        }
        let replacement = self.find_replace.replacement.text.clone();
        let find = self.find_replace.find.text.clone();
        let scope = self.find_replace.scope;
        let needle = Needle {
            text: &find,
            match_case: self.find_replace.match_case,
            whole_word: self.find_replace.whole_word,
        };
        let writes = self
            .records_with_matches(&report)
            .into_iter()
            .filter_map(|record| {
                let photo = self.records[record].id;
                let before = self.metadata.fields(photo)?;
                Some((
                    photo,
                    replacing_every_match(before, scope, needle, &replacement),
                ))
            })
            .collect();
        let message = format!(
            "Replaced {} in {}",
            report.matches.len(),
            counted(report.photos_with_matches, "photo")
        );
        match self.write_found_text(writes) {
            Some(step) => self.show_undo_toast(message, step),
            None => self.show_notice("No changes".to_owned()),
        }
    }

    pub(crate) fn find_overview(&self) -> FindOverview {
        let report = self.find_report();
        FindOverview {
            scope_line: self.scope_line(&report),
            preview: self.preview_of_current_match(&report),
        }
    }

    fn write_found_text(
        &mut self,
        writes: Vec<(cull_core::ImageId, MetadataFields)>,
    ) -> Option<crate::metadata::StepId> {
        let written = self.metadata.write(writes)?;
        self.latest_change = LatestChange::Metadata;
        self.refresh_inspector();
        Some(written.step)
    }

    fn records_with_matches(&self, report: &FindReport) -> Vec<usize> {
        let mut records: Vec<usize> = report.matches.iter().map(|found| found.record).collect();
        records.dedup();
        records
    }

    fn read_unknown_photos_in_background(&mut self) {
        if self.has_scanned_every_sidecar() {
            return;
        }
        let photos = self
            .find_targets()
            .1
            .into_iter()
            .filter(|&index| !self.placeholders.contains(index))
            .filter_map(|index| self.records.get(index))
            .map(|record| (record.id, record.path.clone()))
            .collect();
        self.metadata.read_in_background(photos);
    }

    fn open_photos_with_matches(&mut self) {
        let report = self.find_report();
        for record in self.records_with_matches(&report) {
            self.open_fields_of(record);
        }
    }

    fn find_targets(&self) -> (FindTargets, Vec<usize>) {
        let selected = self.selection.in_order(&self.order);
        match self.has_several_selected() && selected.len() > 1 {
            true => (FindTargets::Selected(selected.len()), selected),
            false => (FindTargets::WholeFolder, self.order.visible().to_vec()),
        }
    }

    fn find_report(&self) -> FindReport {
        let (targets, photos) = self.find_targets();
        let find = &self.find_replace;
        let needle = Needle {
            text: &find.find.text,
            match_case: find.match_case,
            whole_word: find.whole_word,
        };
        let mut matches = Vec::new();
        let mut photos_with_matches = 0;
        for index in photos {
            let Some(fields) = self
                .records
                .get(index)
                .and_then(|record| self.metadata.searchable_fields(record.id))
            else {
                continue;
            };
            let found = occurrences_in(fields, find.scope, needle);
            photos_with_matches += usize::from(!found.is_empty());
            let order_position = self.order.position_of(index).unwrap_or(0);
            matches.extend(found.into_iter().map(|occurrence| FoundMatch {
                record: index,
                place: Place {
                    order_position,
                    field_rank: field_rank(find.scope, occurrence.field),
                    item: occurrence.item,
                    offset: occurrence.range.start,
                },
                occurrence,
            }));
        }
        let current = matches
            .iter()
            .position(|found| found.place >= find.resume_at)
            .or((!matches.is_empty()).then_some(0));
        FindReport {
            targets,
            matches,
            photos_with_matches,
            current,
        }
    }

    fn settle_on_current_match(&mut self, transaction: &mut Tx) {
        let report = self.find_report();
        let Some(current) = report.current_match() else {
            return;
        };
        self.find_replace.resume_at = current.place;
        self.show_photo_of_match(current.record, transaction);
    }

    fn show_photo_of_match(&mut self, record: usize, transaction: &mut Tx) {
        self.leave_the_cursor_to_the_user();
        match self.has_several_selected() {
            true => self.focus(record),
            false => self.select(record),
        }
        if self.view_mode == super::ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    fn place_of_the_cursor(&self) -> Place {
        Place {
            order_position: self.order.position_of(self.cursor).unwrap_or(0),
            ..Place::default()
        }
    }

    fn scope_line(&self, report: &FindReport) -> String {
        let scope = match report.targets {
            FindTargets::Selected(count) => counted(count, "selected photo"),
            FindTargets::WholeFolder => "Whole folder".to_owned(),
        };
        if self.find_replace.find.text.is_empty() {
            return scope;
        }
        let found = match report.matches.len() {
            0 => "No matches".to_owned(),
            1 => "1 match in 1 photo".to_owned(),
            count => format!(
                "{count} matches in {}",
                counted(report.photos_with_matches, "photo")
            ),
        };
        match self.find_is_reading() {
            true => format!("{scope} · {found} · reading"),
            false => format!("{scope} · {found}"),
        }
    }

    fn preview_of_current_match(&self, report: &FindReport) -> Option<FindPreview> {
        let current = report.current_match()?;
        let record = self.records.get(current.record)?;
        let fields = self.metadata.searchable_fields(record.id)?;
        let occurrence = &current.occurrence;
        let text = item_text(fields, occurrence.field, occurrence.item)?;
        let replacement = &self.find_replace.replacement.text;
        let mut replaced_text = text.clone();
        replaced_text.replace_range(occurrence.range.clone(), replacement);
        let replaced_start = occurrence.range.start;
        Some(FindPreview {
            file_name: self.image_name(current.record),
            number: report.current? + 1,
            total: report.matches.len(),
            found: excerpt_around(&text, occurrence.range.clone()),
            replaced: excerpt_around(
                &replaced_text,
                replaced_start..replaced_start + replacement.len(),
            ),
        })
    }
}

#[cfg(test)]
mod tests {
    use cull_core::Action;

    use super::*;
    use crate::state::tests::five_column_state;

    fn state_with_captions(captions: &[&str]) -> State {
        let mut state = five_column_state(captions.len() as u32);
        for (index, caption) in captions.iter().enumerate() {
            state.open_fields_of(index);
            let photo = state.records[index].id;
            if let Some(fields) = state.metadata.unsaved_fields_mut(photo) {
                fields.description = Some((*caption).to_owned());
            }
        }
        state
    }

    fn type_into_find(state: &mut State, text: &str) {
        state.find_replace.find.text = text.to_owned();
        state.find_inputs_changed(&mut Tx::default());
    }

    #[test]
    fn the_scope_line_counts_the_whole_folder_when_one_photo_is_selected() {
        let mut state = state_with_captions(&["Jane Doh", "Doh Doh", "none"]);
        state.apply(Action::FindReplace, &mut Tx::default());

        type_into_find(&mut state, "doh");

        assert_eq!(
            state.find_overview().scope_line,
            "Whole folder · 3 matches in 2 photos"
        );
    }

    #[test]
    fn the_scope_line_counts_only_the_selected_photos_when_several_are_selected() {
        let mut state = state_with_captions(&["Doh", "Doh", "Doh"]);
        state.select_several(vec![0, 1]);
        state.apply(Action::FindReplace, &mut Tx::default());

        type_into_find(&mut state, "doh");

        assert_eq!(
            state.find_overview().scope_line,
            "2 selected photos · 2 matches in 2 photos"
        );
    }
}
