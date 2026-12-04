use std::cmp::Ordering;
use std::path::Path;

use chrono::NaiveDateTime;
use cull_core::ImageRecord;

use super::{Filter, Placeholders};
use crate::metadata::EditedPhotos;
use crate::settings::SortOrder;

#[derive(Debug, Default)]
pub(crate) struct Order {
    visible: Vec<usize>,
    positions: Vec<Option<usize>>,
    grid: Vec<usize>,
    grid_positions: Vec<Option<usize>>,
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
        }
    }

    pub(crate) fn grid(&self) -> &[usize] {
        &self.grid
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
    compare_in_sort_order(
        (&first.path, first.capture_time),
        (&second.path, second.capture_time),
        sort,
    )
}

pub(crate) fn compare_in_sort_order(
    (first_path, first_capture_time): (&Path, Option<NaiveDateTime>),
    (second_path, second_capture_time): (&Path, Option<NaiveDateTime>),
    sort: SortOrder,
) -> Ordering {
    let by_name = || first_path.file_name().cmp(&second_path.file_name());
    match sort {
        SortOrder::Filename => by_name(),
        SortOrder::CaptureTime => {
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
