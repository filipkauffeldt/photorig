use std::collections::{BTreeSet, HashSet};

use photorig_core::ImageId;
use photorig_meta::{MetadataChange, MetadataPart, PhotoMetadata};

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

#[derive(Debug, Clone, Copy)]
pub(crate) enum Direction {
    Forward,
    Backward,
}

#[derive(Debug, Clone)]
pub(crate) struct FileChange {
    done: MetadataChange,
    undone: MetadataChange,
}

impl FileChange {
    pub(crate) fn applying(change: &MetadataChange, metadata: &mut PhotoMetadata) -> Self {
        let before = metadata.clone();
        change.apply_to(metadata);
        Self {
            done: MetadataChange::between(&before, metadata),
            undone: MetadataChange::between(metadata, &before),
        }
    }

    pub(crate) fn replay(&self, direction: Direction, held: &PhotoMetadata) -> MetadataChange {
        let (expected, replacement) = match direction {
            Direction::Forward => (&self.undone, &self.done),
            Direction::Backward => (&self.done, &self.undone),
        };
        replacement.where_still_holding(held, expected)
    }

    pub(crate) fn parts(&self) -> impl Iterator<Item = MetadataPart> + '_ {
        self.done.parts()
    }

    fn without(self, part: MetadataPart) -> Self {
        Self {
            done: self.done.without(part),
            undone: self.undone.without(part),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PhotoChange {
    pub(crate) photo: ImageId,
    pub(crate) primary: FileChange,
    pub(crate) companion: Option<FileChange>,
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
            .flat_map(|change| change.primary.parts())
            .any(is_a_mark)
    }

    pub(crate) fn photos(&self) -> impl Iterator<Item = ImageId> + '_ {
        self.changes.iter().map(|change| change.photo)
    }
}

pub(crate) fn is_a_mark(part: MetadataPart) -> bool {
    matches!(
        part,
        MetadataPart::Rating
            | MetadataPart::Label
            | MetadataPart::Tagged
            | MetadataPart::Orientation
    )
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

    pub(crate) fn parts_edited(&self, photo: ImageId) -> BTreeSet<MetadataPart> {
        let steps = (self.done.iter().chain(&self.undone)).filter_map(|entry| match entry {
            Entry::Metadata(step) => Some(step),
            Entry::Outside(_) => None,
        });
        steps
            .flat_map(|step| &step.changes)
            .filter(|change| change.photo == photo)
            .flat_map(|change| change.primary.parts())
            .collect()
    }

    // What was done while the photo had one file is undone and redone on both from now on. A
    // JPEG beside its raw keeps its own orientation.
    pub(crate) fn give_to_both_halves(&mut self, photo: ImageId, was_the_raw_alone: bool) {
        for entry in self.done.iter_mut().chain(&mut self.undone) {
            let Entry::Metadata(step) = entry else {
                continue;
            };
            for change in &mut step.changes {
                if change.photo == photo && change.companion.is_none() {
                    let of_the_other = change.primary.clone();
                    change.companion = Some(match was_the_raw_alone {
                        true => of_the_other.without(MetadataPart::Orientation),
                        false => of_the_other,
                    });
                }
            }
        }
    }

    pub(crate) fn record_outside(&mut self, step: OutsideStep) {
        self.push_done(Entry::Outside(step));
    }

    pub(crate) fn forget_photos(&mut self, photos: &HashSet<ImageId>) {
        for entries in [&mut self.done, &mut self.undone] {
            entries.retain_mut(|entry| {
                let Entry::Metadata(step) = entry else {
                    return true;
                };
                step.changes
                    .retain(|change| !photos.contains(&change.photo));
                !step.changes.is_empty()
            });
        }
    }

    pub(crate) fn keeping_only_file_operations(self) -> History {
        let file_operations = |entries: Vec<Entry>| {
            entries
                .into_iter()
                .filter(|entry| entry.is_outside(OutsideStep::FileOperation))
                .collect()
        };
        History {
            done: file_operations(self.done),
            undone: file_operations(self.undone),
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

    // Part of the step was undone, so it can be both redone and undone again.
    pub(crate) fn note_outside_partly_undone(&mut self, kind: OutsideStep) {
        self.undone.push(Entry::Outside(kind));
    }

    pub(crate) fn note_outside_partly_redone(&mut self, kind: OutsideStep) {
        self.done.push(Entry::Outside(kind));
    }

    pub(crate) fn forget_next_outside_redo(&mut self, kind: OutsideStep) {
        if let Some(position) = self.undone.iter().rposition(|entry| entry.is_outside(kind)) {
            self.undone.remove(position);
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
