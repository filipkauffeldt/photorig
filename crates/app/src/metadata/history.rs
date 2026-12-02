use cull_core::{ImageId, MetadataFields};
use cull_meta::fields;

use super::edited_photos::Marks;
use super::field::changed_fields;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StepId(u64);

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
    pub(crate) before: MetadataFields,
    pub(crate) after: MetadataFields,
    pub(crate) side: SideChange,
}

impl PhotoChange {
    pub(crate) fn of_fields(photo: ImageId, before: MetadataFields, after: MetadataFields) -> Self {
        Self {
            photo,
            before,
            after,
            side: SideChange::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Step {
    id: StepId,
    pub(crate) changes: Vec<PhotoChange>,
}

impl Step {
    fn touches(&self, photo: ImageId) -> bool {
        self.changes.iter().any(|change| change.photo == photo)
    }

    fn shares_a_photo_with(&self, other: &Step) -> bool {
        other
            .changes
            .iter()
            .any(|change| self.touches(change.photo))
    }
}

#[derive(Default)]
pub(crate) struct History {
    done: Vec<Step>,
    undone: Vec<Step>,
    steps_recorded: u64,
}

impl History {
    pub(crate) fn record(&mut self, changes: Vec<PhotoChange>) -> StepId {
        self.steps_recorded += 1;
        let step = Step {
            id: StepId(self.steps_recorded),
            changes,
        };
        let id = step.id;
        self.undone
            .retain(|undone| !undone.shares_a_photo_with(&step));
        self.done.push(step);
        id
    }

    pub(crate) fn undo_latest_on(&mut self, photo: ImageId) -> Option<Step> {
        let position = self.done.iter().rposition(|step| step.touches(photo))?;
        Some(move_step(&mut self.done, position, &mut self.undone))
    }

    pub(crate) fn undo_step(&mut self, id: StepId) -> Option<Step> {
        let position = self.done.iter().position(|step| step.id == id)?;
        Some(move_step(&mut self.done, position, &mut self.undone))
    }

    pub(crate) fn redo_latest_on(&mut self, photo: ImageId) -> Option<Step> {
        let position = self.undone.iter().rposition(|step| step.touches(photo))?;
        Some(move_step(&mut self.undone, position, &mut self.done))
    }
}

fn move_step(from: &mut Vec<Step>, position: usize, to: &mut Vec<Step>) -> Step {
    let step = from.remove(position);
    to.push(step.clone());
    step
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
