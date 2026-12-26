use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt;
use std::sync::Arc;

use photorig_core::MetadataFields;
use rune::{TextEdit, Tx};

use super::browsing::Selection;
use super::{Overlay, State};
use crate::metadata::{
    Excerpt, FindIn, Needle, Occurrence, excerpt_around, field_rank, item_text, occurrences_in,
    replacing_every_match, replacing_one,
};
use crate::view_text::counted;

const REPLACING_JOB_LABEL: &str = "Replacing text";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
struct Place {
    order_position: usize,
    field_rank: usize,
    item: usize,
    offset: usize,
}

#[derive(Debug, Clone)]
pub(crate) struct FindReplace {
    pub(crate) find: TextEdit,
    pub(crate) replacement: TextEdit,
    pub(crate) scope: FindIn,
    pub(crate) match_case: bool,
    pub(crate) whole_word: bool,
    resume_at: Place,
    report_cache: ReportCache,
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
            report_cache: ReportCache::default(),
        }
    }
}

impl FindReplace {
    fn opened_at(resume_at: Place) -> Self {
        Self {
            resume_at,
            ..Self::default()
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

struct MatchToReplace {
    record: usize,
    occurrence: Occurrence,
    place: Place,
    replacement: String,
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

#[derive(PartialEq)]
struct FindInputs<'inputs> {
    find_text: Cow<'inputs, str>,
    match_case: bool,
    whole_word: bool,
    scope: FindIn,
    resume_at: Place,
    several_selected: Option<Cow<'inputs, Selection>>,
    order_version: u64,
    record_count: usize,
    fields_version: u64,
}

impl FindInputs<'_> {
    fn into_owned(self) -> FindInputs<'static> {
        FindInputs {
            find_text: Cow::Owned(self.find_text.into_owned()),
            match_case: self.match_case,
            whole_word: self.whole_word,
            scope: self.scope,
            resume_at: self.resume_at,
            several_selected: self
                .several_selected
                .map(|selection| Cow::Owned(selection.into_owned())),
            order_version: self.order_version,
            record_count: self.record_count,
            fields_version: self.fields_version,
        }
    }
}

#[derive(Default)]
struct ReportCache(RefCell<Option<(FindInputs<'static>, Arc<FindReport>)>>);

impl ReportCache {
    fn report_for(&self, inputs: &FindInputs) -> Option<Arc<FindReport>> {
        let kept = self.0.borrow();
        let (kept_inputs, report) = kept.as_ref()?;
        (kept_inputs == inputs).then(|| report.clone())
    }

    fn keep(&self, inputs: FindInputs, report: &Arc<FindReport>) {
        *self.0.borrow_mut() = Some((inputs.into_owned(), report.clone()));
    }
}

impl Clone for ReportCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl fmt::Debug for ReportCache {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReportCache")
            .finish_non_exhaustive()
    }
}

pub(crate) struct FindPreview {
    pub(crate) file_name: String,
    pub(crate) number: usize,
    pub(crate) total: usize,
    pub(crate) found: Excerpt,
    pub(crate) replaced: Excerpt,
}

#[derive(Default)]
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
        if !matches!(self.overlay.top, Overlay::FindReplace(_)) {
            self.commit_open_field();
            let resume_at = self.place_of_the_cursor();
            self.overlay.top = Overlay::FindReplace(Box::new(FindReplace::opened_at(resume_at)));
        }
        self.focus_the_find_field();
        self.read_unknown_photos_in_background();
        self.settle_on_current_match(transaction);
        true
    }

    pub(crate) fn find_text_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay.top {
            Overlay::FindReplace(dialog) => Some(&mut dialog.find),
            _ => None,
        }
    }

    pub(crate) fn replacement_text_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay.top {
            Overlay::FindReplace(dialog) => Some(&mut dialog.replacement),
            _ => None,
        }
    }

    pub(crate) fn choose_find_scope(&mut self, scope: FindIn) {
        if let Overlay::FindReplace(dialog) = &mut self.overlay.top {
            dialog.scope = scope;
        }
    }

    pub(crate) fn toggle_find_match_case(&mut self) {
        if let Overlay::FindReplace(dialog) = &mut self.overlay.top {
            dialog.match_case = !dialog.match_case;
        }
    }

    pub(crate) fn toggle_find_whole_word(&mut self) {
        if let Overlay::FindReplace(dialog) = &mut self.overlay.top {
            dialog.whole_word = !dialog.whole_word;
        }
    }

    fn focus_the_find_field(&mut self) {
        if let Overlay::FindReplace(dialog) = &mut self.overlay.top {
            dialog.find.focused = true;
        }
    }

    fn write_find_resume_at(&mut self, resume_at: Place) {
        if let Overlay::FindReplace(dialog) = &mut self.overlay.top {
            dialog.resume_at = resume_at;
        }
    }

    pub(crate) fn find_inputs_changed(&mut self, transaction: &mut Tx) {
        if self.overlay.find_dialog().is_none() {
            return;
        }
        self.read_unknown_photos_in_background();
        self.settle_on_current_match(transaction);
    }

    pub(crate) fn find_is_reading(&self) -> bool {
        self.metadata.is_reading_in_background()
    }

    pub(crate) fn find_next_match(&mut self, transaction: &mut Tx) {
        self.commit_typing();
        let Some(resume_at) = self.place_after_the_current_match() else {
            return;
        };
        self.write_find_resume_at(resume_at);
        self.settle_on_current_match(transaction);
    }

    pub(crate) fn replace_current_match(&mut self, transaction: &mut Tx) {
        self.commit_typing();
        let Some(record) = self.current_match_position().map(|(_, record)| record) else {
            return;
        };
        self.open_fields_of(record);
        let Some(current) = self.current_match_to_replace() else {
            return;
        };
        let photo = self.photos.records()[current.record].id;
        let Some(before) = self.metadata.fields(photo) else {
            return;
        };
        let after = replacing_one(before, &current.occurrence, &current.replacement);
        let emptied_its_text = item_text(before, current.occurrence.field, current.occurrence.item)
            .is_some_and(|text| {
                text.len() == current.occurrence.range.len() && current.replacement.is_empty()
            });
        let resume_offset = match emptied_its_text {
            true => 0,
            false => current.occurrence.range.start + current.replacement.len(),
        };
        let resume_at = Place {
            offset: resume_offset,
            ..current.place
        };
        self.write_found_text(vec![(photo, after)]);
        self.write_find_resume_at(resume_at);
        self.settle_on_current_match(transaction);
    }

    pub(crate) fn replace_every_match(&mut self, transaction: &mut Tx) {
        self.commit_typing();
        let Some(find) = self.overlay.find_dialog() else {
            return;
        };
        let report = self.find_report(find);
        if report.matches.is_empty() {
            return;
        }
        let find = find.clone();
        let records = self.records_with_matches(&report);
        let message = format!(
            "Replaced {} in {}",
            report.matches.len(),
            counted(report.photos_with_matches, self.photos.counts().noun())
        );
        self.apply_once_opened(
            records,
            REPLACING_JOB_LABEL,
            transaction,
            move |state, records, _| {
                state.replace_every_match_in_opened(&find, &records, &message);
            },
        );
    }

    fn replace_every_match_in_opened(
        &mut self,
        find: &FindReplace,
        records: &[usize],
        message: &str,
    ) {
        let needle = Needle {
            text: &find.find.text,
            match_case: find.match_case,
            whole_word: find.whole_word,
        };
        let writes = records
            .iter()
            .filter_map(|&record| {
                let photo = self.photos.records()[record].id;
                let before = self.metadata.fields(photo)?;
                Some((
                    photo,
                    replacing_every_match(before, find.scope, needle, &find.replacement.text),
                ))
            })
            .collect();
        match self.write_found_text(writes) {
            Some(step) => self.notices.show_undo_toast(message.to_owned(), step),
            None => self.notices.show_notice("No changes".to_owned()),
        }
    }

    pub(crate) fn find_overview(&self) -> FindOverview {
        let Some(find) = self.overlay.find_dialog() else {
            return FindOverview::default();
        };
        let report = self.find_report(find);
        FindOverview {
            scope_line: self.scope_line(find, &report),
            preview: self.preview_of_current_match(find, &report),
        }
    }

    fn write_found_text(
        &mut self,
        writes: Vec<(photorig_core::ImageId, MetadataFields)>,
    ) -> Option<crate::metadata::StepId> {
        let written = self.metadata.write(writes)?;
        self.refresh_inspector();
        Some(written.step)
    }

    fn records_with_matches(&self, report: &FindReport) -> Vec<usize> {
        let mut records: Vec<usize> = report.matches.iter().map(|found| found.record).collect();
        records.dedup();
        records
    }

    fn read_unknown_photos_in_background(&mut self) {
        if self.photos.has_scanned_every_sidecar() {
            return;
        }
        let photos = self
            .find_targets()
            .1
            .into_iter()
            .filter(|&index| !self.photos.placeholders().contains(index))
            .filter_map(|index| self.photos.record(index))
            .map(|record| (record.id, record.path.clone()))
            .collect();
        self.metadata.read_in_background(photos);
    }

    fn find_targets(&self) -> (FindTargets, Vec<usize>) {
        let selected = self.browsing.selection().in_order(self.browsing.order());
        match self.browsing.has_several_selected() && selected.len() > 1 {
            true => (FindTargets::Selected(selected.len()), selected),
            false => (
                FindTargets::WholeFolder,
                self.browsing.order().visible().to_vec(),
            ),
        }
    }

    fn find_report(&self, find: &FindReplace) -> Arc<FindReport> {
        let inputs = self.find_inputs(find);
        if let Some(report) = find.report_cache.report_for(&inputs) {
            return report;
        }
        let report = Arc::new(self.scan_for_matches(find));
        find.report_cache.keep(inputs, &report);
        report
    }

    fn find_inputs<'inputs>(&'inputs self, find: &'inputs FindReplace) -> FindInputs<'inputs> {
        FindInputs {
            find_text: Cow::Borrowed(&find.find.text),
            match_case: find.match_case,
            whole_word: find.whole_word,
            scope: find.scope,
            resume_at: find.resume_at,
            several_selected: self
                .browsing
                .has_several_selected()
                .then(|| Cow::Borrowed(self.browsing.selection())),
            order_version: self.browsing.order().version(),
            record_count: self.photos.records().len(),
            fields_version: self.metadata.fields_version(),
        }
    }

    fn scan_for_matches(&self, find: &FindReplace) -> FindReport {
        let (targets, photos) = self.find_targets();
        let needle = Needle {
            text: &find.find.text,
            match_case: find.match_case,
            whole_word: find.whole_word,
        };
        let mut matches = Vec::new();
        let mut photos_with_matches = 0;
        for index in photos {
            let Some(fields) = self
                .photos
                .record(index)
                .and_then(|record| self.metadata.searchable_fields(record.id))
            else {
                continue;
            };
            let found = occurrences_in(fields, find.scope, needle);
            photos_with_matches += usize::from(!found.is_empty());
            let order_position = self.browsing.order().position_of(index).unwrap_or(0);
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

    fn current_match_position(&self) -> Option<(Place, usize)> {
        let find = self.overlay.find_dialog()?;
        let report = self.find_report(find);
        let current = report.current_match()?;
        Some((current.place, current.record))
    }

    fn current_match_to_replace(&self) -> Option<MatchToReplace> {
        let find = self.overlay.find_dialog()?;
        let report = self.find_report(find);
        let current = report.current_match()?;
        Some(MatchToReplace {
            record: current.record,
            occurrence: current.occurrence.clone(),
            place: current.place,
            replacement: find.replacement.text.clone(),
        })
    }

    fn place_after_the_current_match(&self) -> Option<Place> {
        let find = self.overlay.find_dialog()?;
        let report = self.find_report(find);
        let current = report.current_match()?;
        Some(Place {
            offset: current.occurrence.range.end,
            ..current.place
        })
    }

    fn settle_on_current_match(&mut self, transaction: &mut Tx) {
        let Some((resume_at, record)) = self.current_match_position() else {
            return;
        };
        self.write_find_resume_at(resume_at);
        self.show_photo_of_match(record, transaction);
    }

    fn show_photo_of_match(&mut self, record: usize, transaction: &mut Tx) {
        self.browsing.leave_the_cursor_to_the_user();
        match self.browsing.has_several_selected() {
            true => self.focus(record),
            false => self.select(record),
        }
        if self.browsing.view_mode() == super::ViewMode::Grid {
            self.reveal_cursor_in_grid(transaction);
        }
    }

    fn place_of_the_cursor(&self) -> Place {
        Place {
            order_position: self
                .browsing
                .order()
                .position_of(self.browsing.cursor())
                .unwrap_or(0),
            ..Place::default()
        }
    }

    fn scope_line(&self, find: &FindReplace, report: &FindReport) -> String {
        let noun = self.photos.counts().noun();
        let selected = match report.targets {
            FindTargets::Selected(count) => Some(counted(count, &format!("selected {noun}"))),
            FindTargets::WholeFolder => None,
        };
        if find.find.text.is_empty() {
            return selected.unwrap_or_else(|| "Whole folder".to_owned());
        }
        let matches = match report.matches.len() {
            0 => "No matches".to_owned(),
            1 => "1 match".to_owned(),
            count => format!("{count} matches"),
        };
        let found = match selected {
            Some(selected) if report.matches.is_empty() => format!("{matches} in {selected}"),
            Some(selected) => {
                let with_matches = report.photos_with_matches;
                format!("{matches} in {with_matches} of {selected}")
            }
            None if report.matches.is_empty() => format!("Whole folder: {matches}"),
            None => {
                let photos = counted(report.photos_with_matches, noun);
                format!("Whole folder: {matches} in {photos}")
            }
        };
        match self.find_is_reading() {
            true => format!("{found}, reading"),
            false => found,
        }
    }

    fn preview_of_current_match(
        &self,
        find: &FindReplace,
        report: &FindReport,
    ) -> Option<FindPreview> {
        let current = report.current_match()?;
        let record = self.photos.record(current.record)?;
        let fields = self.metadata.searchable_fields(record.id)?;
        let occurrence = &current.occurrence;
        let text = item_text(fields, occurrence.field, occurrence.item)?;
        let replacement = &find.replacement.text;
        let mut replaced_text = text.clone();
        replaced_text.replace_range(occurrence.range.clone(), replacement);
        let replaced_start = occurrence.range.start;
        Some(FindPreview {
            file_name: self.photos.image_name(current.record),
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
    use photorig_core::{Action, ImageId};

    use super::*;
    use crate::state::tests::five_column_state;

    fn state_with_captions(captions: &[&str]) -> State {
        let mut state = five_column_state(captions.len() as u32);
        for (index, caption) in captions.iter().enumerate() {
            state.open_fields_of(index);
            let photo = state.photos.records()[index].id;
            if let Some(fields) = state.metadata.unsaved_fields_mut(photo) {
                fields.description = Some((*caption).to_owned());
            }
        }
        state
    }

    fn type_into_find(state: &mut State, text: &str) {
        if let Some(find) = state.find_text_mut() {
            find.text = text.to_owned();
        }
        state.find_inputs_changed(&mut Tx::default());
    }

    #[test]
    fn the_scope_line_counts_the_whole_folder_when_one_photo_is_selected() {
        let mut state = state_with_captions(&["Jane Doh", "Doh Doh", "none"]);
        state.apply(Action::FindReplace, &mut Tx::default());

        type_into_find(&mut state, "doh");

        assert_eq!(
            state.find_overview().scope_line,
            "Whole folder: 3 matches in 2 photos"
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
            "2 matches in 2 of 2 selected photos"
        );
    }

    fn report_of(state: &State) -> Arc<FindReport> {
        state.find_report(state.overlay.find_dialog().unwrap())
    }

    fn state_finding_doh_in(captions: &[&str]) -> State {
        let mut state = state_with_captions(captions);
        state.apply(Action::FindReplace, &mut Tx::default());
        type_into_find(&mut state, "doh");
        state
    }

    #[test]
    fn asking_again_for_the_same_report_reuses_the_scan() {
        let state = state_finding_doh_in(&["Doh", "Doh Doh"]);

        let first = report_of(&state);
        let second = report_of(&state);

        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.matches.len(), 3);
    }

    #[test]
    fn rendering_the_overview_twice_scans_once() {
        let state = state_finding_doh_in(&["Doh", "Doh Doh"]);
        let before = report_of(&state);

        state.find_overview();
        state.find_overview();

        assert!(Arc::ptr_eq(&before, &report_of(&state)));
    }

    #[test]
    fn typing_another_search_text_scans_again() {
        let mut state = state_finding_doh_in(&["Doh", "Jane Doe"]);
        let before = report_of(&state);

        type_into_find(&mut state, "jane");

        let after = report_of(&state);
        assert!(!Arc::ptr_eq(&before, &after));
        assert_eq!(before.matches.len(), 1);
        assert_eq!(after.matches.len(), 1);
        assert_eq!(after.matches[0].record, 1);
    }

    #[test]
    fn toggling_match_case_or_whole_word_scans_again() {
        let mut state = state_finding_doh_in(&["Doh doh", "Dohner"]);
        assert_eq!(report_of(&state).matches.len(), 3);

        state.toggle_find_match_case();
        assert_eq!(report_of(&state).matches.len(), 1);
        state.toggle_find_match_case();
        state.toggle_find_whole_word();

        assert_eq!(report_of(&state).matches.len(), 2);
    }

    #[test]
    fn choosing_another_scope_scans_again() {
        let mut state = state_finding_doh_in(&["Doh", "none"]);
        let photo = state.photos.records()[1].id;
        state.metadata.unsaved_fields_mut(photo).unwrap().headline = Some("Doh".into());

        state.choose_find_scope(FindIn::Headline);

        assert_eq!(report_of(&state).matches[0].record, 1);
    }

    #[test]
    fn changing_the_selection_scans_the_new_targets() {
        let mut state = state_finding_doh_in(&["Doh", "Doh", "Doh"]);
        assert_eq!(report_of(&state).photos_with_matches, 3);

        state.select_several(vec![0, 1]);
        assert_eq!(report_of(&state).photos_with_matches, 2);
        state.select_several(vec![1, 2]);

        let report = report_of(&state);
        assert_eq!(report.photos_with_matches, 2);
        assert_eq!(report.matches[0].record, 1);
    }

    #[test]
    fn editing_undoing_and_redoing_a_caption_scans_again() {
        let mut state = state_finding_doh_in(&["Doh", "none"]);
        let photo = state.photos.records()[1].id;
        assert_eq!(report_of(&state).matches.len(), 1);
        let captioned = MetadataFields {
            description: Some("Doh doh".into()),
            ..MetadataFields::default()
        };

        state.metadata.write(vec![(photo, captioned)]);
        assert_eq!(report_of(&state).matches.len(), 3);
        state.metadata.undo_latest();
        assert_eq!(report_of(&state).matches.len(), 1);
        state.metadata.redo_latest();

        assert_eq!(report_of(&state).matches.len(), 3);
    }

    #[test]
    fn typing_into_an_open_caption_scans_again() {
        let mut state = state_finding_doh_in(&["Doh", "none"]);
        let photo = state.photos.records()[1].id;
        assert_eq!(report_of(&state).matches.len(), 1);

        state
            .metadata
            .unsaved_fields_mut(photo)
            .unwrap()
            .description = Some("Doh".into());

        assert_eq!(report_of(&state).matches.len(), 2);
    }

    #[test]
    fn photos_read_in_the_background_scan_again() {
        let mut state = five_column_state(3);
        state.apply(Action::FindReplace, &mut Tx::default());
        type_into_find(&mut state, "doh");
        assert!(report_of(&state).matches.is_empty());

        state.metadata.note_scanned_fields(
            ImageId(2),
            MetadataFields {
                description: Some("Doh".into()),
                ..MetadataFields::default()
            },
        );

        let report = report_of(&state);
        assert_eq!(report.matches.len(), 1);
        assert_eq!(report.matches[0].record, 2);
    }
}
