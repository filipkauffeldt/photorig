use std::cmp::Ordering;
use std::ops::Range;
use std::path::Path;

use chrono::NaiveDateTime;
use cull_core::{ColorLabel, ImageRecord};

use super::{Filter, Placeholders};
use crate::metadata::EditedPhotos;
use crate::settings::SortOrder;

#[derive(Debug, Default)]
pub(crate) struct Order {
    visible: Vec<usize>,
    positions: Vec<Option<usize>>,
    grid: Vec<usize>,
    grid_positions: Vec<Option<usize>>,
    sections: Vec<GridSection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GridSection {
    pub(crate) folder: usize,
    pub(crate) positions: Range<usize>,
}

impl Order {
    pub(crate) fn of(
        records: &[ImageRecord],
        placeholders: &Placeholders,
        filter: &Filter,
        metadata: &EditedPhotos,
        sort: SortOrder,
    ) -> Self {
        let mut grid: Vec<usize> = (0..records.len())
            .filter(|&index| {
                !placeholders.is_withdrawn(index) && filter.matches(&records[index], metadata)
            })
            .collect();
        grid.sort_by(|&first, &second| compare(&records[first], &records[second], sort));
        let visible: Vec<usize> = grid
            .iter()
            .copied()
            .filter(|&index| !placeholders.contains(index))
            .collect();
        Self {
            positions: positions_of(&visible, records.len()),
            grid_positions: positions_of(&grid, records.len()),
            visible,
            grid,
            sections: Vec::new(),
        }
    }

    pub(crate) fn grid(&self) -> &[usize] {
        &self.grid
    }

    pub(crate) fn sections(&self) -> &[GridSection] {
        &self.sections
    }

    pub(crate) fn grid_position_of(&self, index: usize) -> Option<usize> {
        self.grid_positions.get(index).copied().flatten()
    }

    pub(crate) fn photo_rows_away(
        &self,
        index: usize,
        columns: usize,
        forward: bool,
    ) -> Option<usize> {
        let mut position = self.grid_position_of(index)?;
        loop {
            position = match forward {
                true => position + columns,
                false => position.checked_sub(columns)?,
            };
            let candidate = *self.grid.get(position)?;
            if self.contains(candidate) {
                return Some(candidate);
            }
        }
    }

    pub(crate) fn photo_page_away(
        &self,
        index: usize,
        columns: usize,
        rows: usize,
        forward: bool,
    ) -> Option<usize> {
        let position = self.grid_position_of(index)?;
        let distance = columns * rows;
        let landing = match forward {
            true => Some(position + distance).filter(|&landing| landing < self.grid.len()),
            false => position.checked_sub(distance),
        };
        landing
            .and_then(|landing| self.photo_at_or_rows_beyond(landing, columns, forward))
            .or_else(|| self.end_photo(forward))
    }

    fn photo_at_or_rows_beyond(
        &self,
        position: usize,
        columns: usize,
        forward: bool,
    ) -> Option<usize> {
        let candidate = *self.grid.get(position)?;
        match self.contains(candidate) {
            true => Some(candidate),
            false => self.photo_rows_away(candidate, columns, forward),
        }
    }

    fn end_photo(&self, forward: bool) -> Option<usize> {
        match forward {
            true => self.visible.last().copied(),
            false => self.visible.first().copied(),
        }
    }

    pub(crate) fn visible(&self) -> &[usize] {
        &self.visible
    }

    pub(crate) fn len(&self) -> usize {
        self.visible.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.visible.is_empty()
    }

    pub(crate) fn get(&self, position: usize) -> Option<usize> {
        self.visible.get(position).copied()
    }

    pub(crate) fn first(&self) -> Option<usize> {
        self.visible.first().copied()
    }

    pub(crate) fn position_of(&self, index: usize) -> Option<usize> {
        self.positions.get(index).copied().flatten()
    }

    pub(crate) fn contains(&self, index: usize) -> bool {
        self.position_of(index).is_some()
    }

    pub(crate) fn nearest_survivor(&self, previous: &Order, index: usize) -> Option<usize> {
        let Some(position) = previous.position_of(index) else {
            return self.first();
        };
        let after = previous.visible[position..].iter();
        let before = previous.visible[..position].iter().rev();
        after
            .chain(before)
            .copied()
            .find(|&candidate| self.contains(candidate))
            .or_else(|| self.first())
    }
}

fn positions_of(indices: &[usize], record_count: usize) -> Vec<Option<usize>> {
    let mut positions = vec![None; record_count];
    for (position, &index) in indices.iter().enumerate() {
        positions[index] = Some(position);
    }
    positions
}

fn compare(first: &ImageRecord, second: &ImageRecord, sort: SortOrder) -> Ordering {
    by_marks(first, second, sort).then_with(|| {
        compare_in_sort_order(
            (&first.path, first.capture_time),
            (&second.path, second.capture_time),
            sort,
        )
    })
}

fn by_marks(first: &ImageRecord, second: &ImageRecord, sort: SortOrder) -> Ordering {
    match sort {
        SortOrder::Rating => second.rating.cmp(&first.rating),
        SortOrder::Label => label_rank(first.label).cmp(&label_rank(second.label)),
        SortOrder::Tagged => second.tagged.cmp(&first.tagged),
        SortOrder::CaptureTime | SortOrder::Filename => Ordering::Equal,
    }
}

fn label_rank(label: Option<ColorLabel>) -> u8 {
    match label {
        Some(ColorLabel::Red) => 0,
        Some(ColorLabel::Yellow) => 1,
        Some(ColorLabel::Green) => 2,
        Some(ColorLabel::Blue) => 3,
        Some(ColorLabel::Purple) => 4,
        None => 5,
    }
}

pub(crate) fn compare_in_sort_order(
    (first_path, first_capture_time): (&Path, Option<NaiveDateTime>),
    (second_path, second_capture_time): (&Path, Option<NaiveDateTime>),
    sort: SortOrder,
) -> Ordering {
    let by_name = || first_path.file_name().cmp(&second_path.file_name());
    match sort {
        SortOrder::Filename => by_name(),
        SortOrder::CaptureTime | SortOrder::Rating | SortOrder::Label | SortOrder::Tagged => {
            let timed_first =
                |capture_time: Option<NaiveDateTime>| (capture_time.is_none(), capture_time);
            timed_first(first_capture_time)
                .cmp(&timed_first(second_capture_time))
                .then_with(by_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use cull_core::Rating;

    use super::*;
    use crate::metadata::MemoryStore;
    use crate::state::TagOption;
    use crate::state::tests::record_named;

    fn no_metadata() -> EditedPhotos {
        EditedPhotos::new(MemoryStore::default())
    }

    fn taken_at(name: &str, second: Option<u32>) -> ImageRecord {
        let mut record = record_named(name);
        record.capture_time = second
            .and_then(|second| NaiveDate::from_ymd_opt(2026, 12, 1)?.and_hms_opt(12, 0, second));
        record
    }

    #[test]
    fn sorts_by_capture_time_with_untimed_photos_last_or_by_name() {
        let records = [
            taken_at("a.NEF", Some(9)),
            taken_at("b.NEF", None),
            taken_at("c.NEF", Some(1)),
        ];
        let everything = Filter::default();

        let by_time = Order::of(
            &records,
            &Placeholders::default(),
            &everything,
            &no_metadata(),
            SortOrder::CaptureTime,
        );
        let by_name = Order::of(
            &records,
            &Placeholders::default(),
            &everything,
            &no_metadata(),
            SortOrder::Filename,
        );

        assert_eq!(by_time.visible(), [2, 0, 1]);
        assert_eq!(by_name.visible(), [0, 1, 2]);
    }

    fn visible_in(records: &[ImageRecord], sort: SortOrder) -> Vec<usize> {
        Order::of(
            records,
            &Placeholders::default(),
            &Filter::default(),
            &no_metadata(),
            sort,
        )
        .visible()
        .to_vec()
    }

    fn marked(name: &str, second: u32, mark: impl FnOnce(&mut ImageRecord)) -> ImageRecord {
        let mut record = taken_at(name, Some(second));
        mark(&mut record);
        record
    }

    #[test]
    fn sorts_by_rating_highest_first_and_ties_by_capture_time() {
        let records = [
            marked("a", 5, |record| record.rating = Rating(2)),
            marked("b", 4, |record| record.rating = Rating(5)),
            marked("c", 3, |record| record.rating = Rating(2)),
            marked("d", 2, |_| {}),
            marked("e", 1, |record| record.rating = Rating(5)),
        ];

        assert_eq!(visible_in(&records, SortOrder::Rating), [4, 1, 2, 0, 3]);
    }

    #[test]
    fn sorts_by_label_in_label_order_then_unlabeled_and_ties_by_capture_time() {
        let records = [
            marked("a", 6, |_| {}),
            marked("b", 5, |record| record.label = Some(ColorLabel::Purple)),
            marked("c", 4, |record| record.label = Some(ColorLabel::Red)),
            marked("d", 3, |record| record.label = Some(ColorLabel::Green)),
            marked("e", 2, |record| record.label = Some(ColorLabel::Red)),
            marked("f", 1, |record| record.label = Some(ColorLabel::Yellow)),
            marked("g", 0, |_| {}),
            marked("h", 7, |record| record.label = Some(ColorLabel::Blue)),
        ];

        assert_eq!(
            visible_in(&records, SortOrder::Label),
            [4, 2, 5, 3, 7, 1, 6, 0]
        );
    }

    #[test]
    fn sorts_tagged_photos_first_and_ties_by_capture_time_then_name() {
        let records = [
            marked("a", 3, |_| {}),
            marked("b", 2, |record| record.tagged = true),
            marked("c", 1, |_| {}),
            marked("d", 4, |record| record.tagged = true),
            taken_at("e", None),
            marked("f", 2, |_| {}),
        ];

        assert_eq!(visible_in(&records, SortOrder::Tagged), [1, 3, 2, 5, 0, 4]);
    }

    #[test]
    fn photos_without_a_capture_time_come_last_among_equal_marks_and_ties_fall_back_to_name() {
        let records = [
            taken_at("b.NEF", None),
            taken_at("a.NEF", None),
            marked("c.NEF", 9, |_| {}),
        ];

        assert_eq!(visible_in(&records, SortOrder::Rating), [2, 1, 0]);
    }

    #[test]
    fn the_nearest_survivor_is_the_next_one_in_the_previous_order() {
        let mut records = ["a", "b", "c", "d"].map(record_named).to_vec();
        let everything = Order::of(
            &records,
            &Placeholders::default(),
            &Filter::default(),
            &no_metadata(),
            SortOrder::Filename,
        );
        records.iter_mut().for_each(|record| record.tagged = true);
        records[1].tagged = false;
        records[3].tagged = false;
        let mut tagged = Filter::default();
        tagged.marks.toggle_tag(TagOption::Untagged);

        let remaining = Order::of(
            &records,
            &Placeholders::default(),
            &tagged,
            &no_metadata(),
            SortOrder::Filename,
        );

        assert_eq!(remaining.nearest_survivor(&everything, 1), Some(2));
        assert_eq!(remaining.nearest_survivor(&everything, 3), Some(2));
    }
}
