use std::cmp::Ordering;

use cull_core::ImageRecord;

use super::Filter;
use crate::settings::SortOrder;

#[derive(Debug, Default)]
pub(crate) struct Order {
    visible: Vec<usize>,
    positions: Vec<Option<usize>>,
}

impl Order {
    pub(crate) fn of(records: &[ImageRecord], filter: &Filter, sort: SortOrder) -> Self {
        let mut visible: Vec<usize> = (0..records.len())
            .filter(|&index| filter.matches(&records[index]))
            .collect();
        visible.sort_by(|&first, &second| compare(&records[first], &records[second], sort));
        let mut positions = vec![None; records.len()];
        for (position, &index) in visible.iter().enumerate() {
            positions[index] = Some(position);
        }
        Self { visible, positions }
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

fn compare(first: &ImageRecord, second: &ImageRecord, sort: SortOrder) -> Ordering {
    let by_name = || first.path.file_name().cmp(&second.path.file_name());
    match sort {
        SortOrder::Filename => by_name(),
        SortOrder::CaptureTime => {
            let timed_first =
                |record: &ImageRecord| (record.capture_time.is_none(), record.capture_time);
            timed_first(first)
                .cmp(&timed_first(second))
                .then_with(by_name)
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::state::tests::record_named;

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

        let by_time = Order::of(&records, &everything, SortOrder::CaptureTime);
        let by_name = Order::of(&records, &everything, SortOrder::Filename);

        assert_eq!(by_time.visible(), [2, 0, 1]);
        assert_eq!(by_name.visible(), [0, 1, 2]);
    }

    #[test]
    fn the_nearest_survivor_is_the_next_one_in_the_previous_order() {
        let mut records = ["a", "b", "c", "d"].map(record_named).to_vec();
        let everything = Order::of(&records, &Filter::default(), SortOrder::Filename);
        records.iter_mut().for_each(|record| record.tagged = true);
        records[1].tagged = false;
        records[3].tagged = false;
        let tagged = Filter {
            tagged_only: true,
            ..Filter::default()
        };

        let remaining = Order::of(&records, &tagged, SortOrder::Filename);

        assert_eq!(remaining.nearest_survivor(&everything, 1), Some(2));
        assert_eq!(remaining.nearest_survivor(&everything, 3), Some(2));
    }
}
