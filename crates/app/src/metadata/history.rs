use photorig_core::{ImageId, MetadataFields};
use photorig_meta::fields;

use super::edited_photos::Marks;
use super::field::changed_fields;

pub(crate) const KEPT_UNDO_STEPS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StepId(u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OutsideStep {
    FileOperation,
    CaptureTimeShift,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextStep {
    Metadata,
    Outside(OutsideStep),
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SideChange {
    pub(crate) marks: Option<(Marks, Marks)>,
    pub(crate) contact_info: Option<(Option<String>, Option<String>)>,
}

impl SideChange {
    pub(crate) fn changed_values(&self) -> usize {
        let marks = self.marks.as_ref().map_or(0, |(before, after)| {
            usize::from(before.rating != after.rating)
                + usize::from(before.label != after.label)
                + usize::from(before.tagged != after.tagged)
        });
        marks + usize::from(self.contact_info.is_some())
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PhotoChange {
    pub(crate) photo: ImageId,
    pub(crate) fields: Option<(MetadataFields, MetadataFields)>,
    pub(crate) side: SideChange,
}

impl PhotoChange {
    pub(crate) fn of_fields(photo: ImageId, before: MetadataFields, after: MetadataFields) -> Self {
        Self {
            photo,
            fields: Some((before, after)),
            side: SideChange::default(),
        }
    }

    pub(crate) fn of_marks(photo: ImageId, before: Marks, after: Marks) -> Self {
        Self {
            photo,
            fields: None,
            side: SideChange {
                marks: Some((before, after)),
                contact_info: None,
            },
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Step {
    id: StepId,
    pub(crate) changes: Vec<PhotoChange>,
}

impl Step {
    pub(crate) fn changes_marks(&self) -> bool {
        self.changes
            .iter()
            .any(|change| change.side.marks.is_some())
    }

    pub(crate) fn photos(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.changes.iter().map(|change| change.photo)
    }
}

#[derive(Debug, Clone)]
enum Entry {
    Metadata(Step),
    Outside(OutsideStep),
}

impl Entry {
    fn next_step(&self) -> NextStep {
        match self {
            Entry::Metadata(_) => NextStep::Metadata,
            Entry::Outside(outside) => NextStep::Outside(*outside),
        }
    }

    fn is_step(&self, id: StepId) -> bool {
        matches!(self, Entry::Metadata(step) if step.id == id)
    }

    fn is_outside(&self, kind: OutsideStep) -> bool {
        matches!(self, Entry::Outside(outside) if *outside == kind)
    }
}

#[derive(Default)]
pub(crate) struct History {
    done: Vec<Entry>,
    undone: Vec<Entry>,
    steps_recorded: u64,
}

impl History {
    pub(crate) fn record(&mut self, changes: Vec<PhotoChange>) -> StepId {
        self.steps_recorded += 1;
        let id = StepId(self.steps_recorded);
        self.push_done(Entry::Metadata(Step { id, changes }));
        id
    }

    pub(crate) fn record_outside(&mut self, step: OutsideStep) {
        self.push_done(Entry::Outside(step));
    }

    pub(crate) fn without_metadata_steps(self) -> History {
        let outside_only = |entries: Vec<Entry>| {
            entries
                .into_iter()
                .filter(|entry| matches!(entry, Entry::Outside(_)))
                .collect()
        };
        History {
            done: outside_only(self.done),
            undone: outside_only(self.undone),
            steps_recorded: self.steps_recorded,
        }
    }

    pub(crate) fn next_to_undo(&self) -> Option<NextStep> {
        self.done.last().map(Entry::next_step)
    }

    pub(crate) fn next_to_redo(&self) -> Option<NextStep> {
        self.undone.last().map(Entry::next_step)
    }

    pub(crate) fn undo_latest_metadata_step(&mut self) -> Option<Step> {
        let position = latest_metadata_step(&self.done)?;
        metadata_step(move_entry(&mut self.done, position, &mut self.undone))
    }

    pub(crate) fn redo_latest_metadata_step(&mut self) -> Option<Step> {
        let position = latest_metadata_step(&self.undone)?;
        metadata_step(move_entry(&mut self.undone, position, &mut self.done))
    }

    pub(crate) fn undo_step(&mut self, id: StepId) -> Option<Step> {
        let position = self.done.iter().position(|entry| entry.is_step(id))?;
        metadata_step(move_entry(&mut self.done, position, &mut self.undone))
    }

    pub(crate) fn note_outside_undone(&mut self, kind: OutsideStep) {
        if let Some(position) = self.done.iter().rposition(|entry| entry.is_outside(kind)) {
            move_entry(&mut self.done, position, &mut self.undone);
        }
    }

    pub(crate) fn note_outside_redone(&mut self, kind: OutsideStep) {
        if let Some(position) = self.undone.iter().rposition(|entry| entry.is_outside(kind)) {
            move_entry(&mut self.undone, position, &mut self.done);
        }
    }

    pub(crate) fn forget_latest_outside(&mut self, kind: OutsideStep) {
        if let Some(position) = self.done.iter().rposition(|entry| entry.is_outside(kind)) {
            self.done.remove(position);
        }
    }

    fn push_done(&mut self, entry: Entry) {
        self.undone.clear();
        self.done.push(entry);
        if self.done.len() > KEPT_UNDO_STEPS {
            self.done.remove(0);
        }
    }
}

fn latest_metadata_step(entries: &[Entry]) -> Option<usize> {
    let position = entries.len().checked_sub(1)?;
    matches!(entries[position], Entry::Metadata(_)).then_some(position)
}

fn move_entry(from: &mut Vec<Entry>, position: usize, to: &mut Vec<Entry>) -> Entry {
    let entry = from.remove(position);
    to.push(entry.clone());
    entry
}

fn metadata_step(entry: Entry) -> Option<Step> {
    match entry {
        Entry::Metadata(step) => Some(step),
        Entry::Outside(_) => None,
    }
}

pub(crate) fn replace_where_unchanged(
    current: &mut MetadataFields,
    expected: &MetadataFields,
    replacement: &MetadataFields,
) {
    if current == expected {
        current.clone_from(replacement);
        return;
    }
    for field in changed_fields(expected, replacement) {
        if fields::value(current, field) == fields::value(expected, field) {
            fields::set(current, field, fields::value(replacement, field));
        }
    }
}
