use std::cmp::Ordering;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use chrono::NaiveDateTime;
use photorig_core::{ColorLabel, ImageRecord};

use crate::metadata::EditedPhotos;
use crate::settings::{SortOrder, Sorting};
use crate::state::{Filter, Placeholders, UploadMarks};

static NEXT_VERSION: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Default)]
pub(crate) struct Order {
    version: u64,
    visible: Vec<usize>,
    positions: Vec<Option<usize>>,
    grid: Vec<usize>,
    grid_positions: Vec<Option<usize>>,
    sections: Vec<GridSection>,
    grid_fingerprint: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct GridSection {
    pub(crate) folder: usize,
    pub(crate) positions: Range<usize>,
}

#[derive(Debug, Default)]
pub(crate) struct FolderRanks {
    by_folder: HashMap<PathBuf, usize>,
    of_arrivals: HashMap<usize, usize>,
    grouped: bool,
}

impl FolderRanks {
    pub(crate) fn in_sidebar_order(folders: &[PathBuf], grouped: bool) -> Self {
        Self {
            by_folder: (folders.iter().cloned().enumerate())
                .map(|(rank, folder)| (folder, rank))
                .collect(),
            of_arrivals: HashMap::new(),
            grouped: grouped && folders.len() > 1,
        }
    }

    pub(crate) fn with_arrival_in(mut self, index: usize, destination: &Path) -> Self {
        if let Some(&rank) = self.by_folder.get(destination) {
            self.of_arrivals.insert(index, rank);
        }
        self
    }

    fn ranks_of(&self, records: &[ImageRecord]) -> Option<Vec<usize>> {
        if self.by_folder.len() < 2 {
            return None;
        }
        let unknown = self.by_folder.len();
        let rank_of = |(index, record): (usize, &ImageRecord)| match self.of_arrivals.get(&index) {
            Some(&rank) => rank,
            None => (record.path.parent())
                .and_then(|folder| self.by_folder.get(folder).copied())
                .unwrap_or(unknown),
        };
        Some(records.iter().enumerate().map(rank_of).collect())
    }
}

fn next_version() -> u64 {
    NEXT_VERSION.fetch_add(1, AtomicOrdering::Relaxed)
}

impl Order {
    pub(crate) fn of(
        records: &[ImageRecord],
        placeholders: &Placeholders,
        filter: &Filter,
        metadata: &EditedPhotos,
        upload_marks: &UploadMarks,
        sorting: Sorting,
        folders: &FolderRanks,
    ) -> Self {
        let filter = filter.prepared();
        let mut grid: Vec<usize> = (0..records.len())
            .filter(|&index| {
                !placeholders.is_withdrawn(index)
                    && filter.matches(&records[index], metadata, upload_marks)
            })
            .collect();
        let ranks = folders.ranks_of(records);
        let rank_of = |index: usize| ranks.as_ref().map_or(0, |ranks| ranks[index]);
        let section_of = |index: usize| match folders.grouped {
            true => rank_of(index),
            false => 0,
        };
        grid.sort_by(|&first, &second| {
            (section_of(first).cmp(&section_of(second)))
                .then_with(|| compare(&records[first], &records[second], sorting))
                .then_with(|| directed(rank_of(first).cmp(&rank_of(second)), sorting.reversed))
        });
        let sections = match folders.grouped {
            true => sections_of(&grid, rank_of),
            false => Vec::new(),
        };
        let visible: Vec<usize> = grid
            .iter()
            .copied()
            .filter(|&index| !placeholders.contains(index))
            .collect();
        Self {
            version: next_version(),
            positions: positions_of(&visible, records.len()),
            grid_positions: positions_of(&grid, records.len()),
            grid_fingerprint: fingerprint_of(&grid, &sections),
            visible,
            grid,
            sections,
        }
    }

    #[cfg(test)]
    pub(crate) fn showing(photos: Vec<usize>, listed: usize) -> Self {
        let positions = positions_of(&photos, listed);
        Self {
            version: next_version(),
            grid_fingerprint: fingerprint_of(&photos, &[]),
            visible: photos.clone(),
            grid: photos,
            positions: positions.clone(),
            grid_positions: positions,
            sections: Vec::new(),
        }
    }

    pub(crate) fn version(&self) -> u64 {
        self.version
    }

    pub(crate) fn grid(&self) -> &[usize] {
        &self.grid
    }

    pub(crate) fn sections(&self) -> &[GridSection] {
        &self.sections
    }

    pub(crate) fn grid_fingerprint(&self) -> u64 {
        self.grid_fingerprint
    }

    pub(crate) fn grid_position_in_section(&self, section: usize, index: usize) -> Option<usize> {
        let positions = &self.sections.get(section)?.positions;
        Some(positions.start + index).filter(|position| positions.contains(position))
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
            position = match self.sections.is_empty() {
                true => one_row_away(position, columns, forward, self.grid.len())?,
                false => self.one_row_away_across_sections(position, columns, forward)?,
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
        self.position_rows_away(position, columns, rows, forward)
            .and_then(|landing| self.photo_at_or_rows_beyond(landing, columns, forward))
            .or_else(|| self.end_photo(forward))
    }

    fn position_rows_away(
        &self,
        position: usize,
        columns: usize,
        rows: usize,
        forward: bool,
    ) -> Option<usize> {
        match self.sections.is_empty() {
            true => one_row_away(position, columns * rows, forward, self.grid.len()),
            false => (0..rows).try_fold(position, |position, _| {
                self.one_row_away_across_sections(position, columns, forward)
            }),
        }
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

    fn one_row_away_across_sections(
        &self,
        position: usize,
        columns: usize,
        forward: bool,
    ) -> Option<usize> {
        let current =
            (self.sections.iter()).position(|section| section.positions.contains(&position))?;
        let section = &self.sections[current].positions;
        let column = (position - section.start) % columns;
        let within = match forward {
            true => Some(position + columns).filter(|&below| below < section.end),
            false => (position.checked_sub(columns)).filter(|&above| above >= section.start),
        };
        if let Some(within) = within {
            return Some(within);
        }
        let neighbour = match forward {
            true => self.sections.get(current + 1)?,
            false => self.sections.get(current.checked_sub(1)?)?,
        };
        let row_start = match forward {
            true => neighbour.positions.start,
            false => last_row_start(&neighbour.positions, columns),
        };
        Some((row_start + column).min(neighbour.positions.end - 1))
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

fn one_row_away(position: usize, columns: usize, forward: bool, count: usize) -> Option<usize> {
    match forward {
        true => Some(position + columns).filter(|&below| below < count),
        false => position.checked_sub(columns),
    }
}

fn last_row_start(positions: &Range<usize>, columns: usize) -> usize {
    let in_section = positions.len().saturating_sub(1);
    positions.start + in_section - in_section % columns
}

fn sections_of(grid: &[usize], rank_of: impl Fn(usize) -> usize) -> Vec<GridSection> {
    let mut sections: Vec<GridSection> = Vec::new();
    for (position, &index) in grid.iter().enumerate() {
        let folder = rank_of(index);
        match sections.last_mut() {
            Some(section) if section.folder == folder => section.positions.end = position + 1,
            _ => sections.push(GridSection {
                folder,
                positions: position..position + 1,
            }),
        }
    }
    sections
}

fn fingerprint_of(grid: &[usize], sections: &[GridSection]) -> u64 {
    let mut hasher = DefaultHasher::new();
    grid.hash(&mut hasher);
    sections.hash(&mut hasher);
    hasher.finish()
}

fn positions_of(indices: &[usize], record_count: usize) -> Vec<Option<usize>> {
    let mut positions = vec![None; record_count];
    for (position, &index) in indices.iter().enumerate() {
        positions[index] = Some(position);
    }
    positions
}

fn compare(first: &ImageRecord, second: &ImageRecord, sorting: Sorting) -> Ordering {
    by_marks(first, second, sorting).then_with(|| {
        compare_in_sort_order(
            (&first.path, first.capture_time),
            (&second.path, second.capture_time),
            sorting,
        )
    })
}

fn by_marks(first: &ImageRecord, second: &ImageRecord, sorting: Sorting) -> Ordering {
    let marks = match sorting.order {
        SortOrder::Rating => second.rating.cmp(&first.rating),
        SortOrder::Label => label_rank(first.label).cmp(&label_rank(second.label)),
        SortOrder::Tagged => second.tagged.cmp(&first.tagged),
        SortOrder::CaptureTime | SortOrder::Filename => Ordering::Equal,
    };
    directed(marks, sorting.reversed)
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
    sorting: Sorting,
) -> Ordering {
    let by_name = || {
        directed(
            first_path.file_name().cmp(&second_path.file_name()),
            sorting.reversed,
        )
    };
    match sorting.order {
        SortOrder::Filename => by_name(),
        SortOrder::CaptureTime | SortOrder::Rating | SortOrder::Label | SortOrder::Tagged => {
            let by_time = match (first_capture_time, second_capture_time) {
                (Some(first), Some(second)) => directed(first.cmp(&second), sorting.reversed),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            };
            by_time.then_with(by_name)
        }
    }
}

fn directed(ordering: Ordering, reversed: bool) -> Ordering {
    match reversed {
        true => ordering.reverse(),
        false => ordering,
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use photorig_core::Rating;

    use super::*;
    use crate::metadata::MemoryStore;
    use crate::state::TagOption;
    use crate::state::tests::record_named;

    fn no_metadata() -> EditedPhotos {
        EditedPhotos::new(MemoryStore::default())
    }

    fn forward(sort: SortOrder) -> Sorting {
        Sorting {
            order: sort,
            reversed: false,
        }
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
            &UploadMarks::default(),
            forward(SortOrder::CaptureTime),
            &FolderRanks::default(),
        );
        let by_name = Order::of(
            &records,
            &Placeholders::default(),
            &everything,
            &no_metadata(),
            &UploadMarks::default(),
            forward(SortOrder::Filename),
            &FolderRanks::default(),
        );

        assert_eq!(by_time.visible(), [2, 0, 1]);
        assert_eq!(by_name.visible(), [0, 1, 2]);
    }

    fn visible_in(records: &[ImageRecord], sorting: Sorting) -> Vec<usize> {
        Order::of(
            records,
            &Placeholders::default(),
            &Filter::default(),
            &no_metadata(),
            &UploadMarks::default(),
            sorting,
            &FolderRanks::default(),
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
            marked("a", 5, |record| record.rating = Rating::new(2).unwrap()),
            marked("b", 4, |record| record.rating = Rating::new(5).unwrap()),
            marked("c", 3, |record| record.rating = Rating::new(2).unwrap()),
            marked("d", 2, |_| {}),
            marked("e", 1, |record| record.rating = Rating::new(5).unwrap()),
        ];

        assert_eq!(
            visible_in(&records, forward(SortOrder::Rating)),
            [4, 1, 2, 0, 3]
        );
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
            visible_in(&records, forward(SortOrder::Label)),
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

        assert_eq!(
            visible_in(&records, forward(SortOrder::Tagged)),
            [1, 3, 2, 5, 0, 4]
        );
    }

    #[test]
    fn photos_without_a_capture_time_come_last_among_equal_marks_and_ties_fall_back_to_name() {
        let records = [
            taken_at("b.NEF", None),
            taken_at("a.NEF", None),
            marked("c.NEF", 9, |_| {}),
        ];

        assert_eq!(visible_in(&records, forward(SortOrder::Rating)), [2, 1, 0]);
    }

    #[test]
    fn rejected_photos_sort_after_the_unrated_ones_and_before_them_when_reversed() {
        let records = [
            marked("a", 1, |record| record.rating = Rating::REJECTED),
            marked("b", 2, |_| {}),
            marked("c", 3, |record| record.rating = Rating::new(1).unwrap()),
        ];
        let reversed = Sorting {
            order: SortOrder::Rating,
            reversed: true,
        };

        assert_eq!(visible_in(&records, forward(SortOrder::Rating)), [2, 1, 0]);
        assert_eq!(visible_in(&records, reversed), [0, 1, 2]);
    }

    #[test]
    fn reversed_orders_reverse_each_sort_order_with_untimed_photos_last_and_ties_reversed() {
        let mut records = [
            taken_at("a.NEF", Some(9)),
            taken_at("b.NEF", Some(5)),
            taken_at("c.NEF", Some(9)),
            taken_at("d.NEF", None),
            taken_at("e.NEF", None),
        ];
        records[0].rating = Rating::new(2).unwrap();
        records[0].label = Some(ColorLabel::Red);
        records[0].tagged = true;
        records[1].rating = Rating::new(5).unwrap();
        records[2].rating = Rating::new(2).unwrap();
        records[2].label = Some(ColorLabel::Green);
        records[2].tagged = true;
        records[3].rating = Rating::new(2).unwrap();
        records[3].label = Some(ColorLabel::Blue);
        records[4].rating = Rating::new(5).unwrap();
        records[4].label = Some(ColorLabel::Red);
        let expected = [
            (SortOrder::CaptureTime, [2, 0, 1, 4, 3]),
            (SortOrder::Filename, [4, 3, 2, 1, 0]),
            (SortOrder::Rating, [2, 0, 3, 1, 4]),
            (SortOrder::Label, [1, 3, 2, 0, 4]),
            (SortOrder::Tagged, [1, 4, 3, 2, 0]),
        ];

        for (order, expected) in expected {
            let reversed = Sorting {
                order,
                reversed: true,
            };
            assert_eq!(
                visible_in(&records, reversed),
                expected,
                "{order:?} reversed"
            );
        }
    }

    fn in_folder(folder: &str, name: &str, second: u32) -> ImageRecord {
        taken_at(&format!("/{folder}/{name}"), Some(second))
    }

    fn sidebar_order(grouped: bool) -> FolderRanks {
        FolderRanks::in_sidebar_order(&["/b".into(), "/a".into()], grouped)
    }

    fn ordered(records: &[ImageRecord], sort: SortOrder, folders: &FolderRanks) -> Order {
        ordered_in(records, forward(sort), folders)
    }

    fn ordered_in(records: &[ImageRecord], sorting: Sorting, folders: &FolderRanks) -> Order {
        Order::of(
            records,
            &Placeholders::default(),
            &Filter::default(),
            &no_metadata(),
            &UploadMarks::default(),
            sorting,
            folders,
        )
    }

    #[test]
    fn mixed_folders_sort_as_one_set_and_ties_break_by_time_then_name_then_sidebar_order() {
        let records = [
            in_folder("a", "_DSC0001.NEF", 10),
            in_folder("b", "_DSC0001.NEF", 10),
            in_folder("a", "_DSC0002.NEF", 5),
            in_folder("b", "_DSC0000.NEF", 10),
        ];

        let order = ordered(&records, SortOrder::CaptureTime, &sidebar_order(false));

        assert_eq!(order.visible(), [2, 3, 1, 0]);
        assert!(order.sections().is_empty());
    }

    #[test]
    fn grouped_folders_sort_within_sections_in_sidebar_order() {
        let records = [
            in_folder("a", "_DSC0001.NEF", 1),
            in_folder("b", "_DSC0009.NEF", 9),
            in_folder("a", "_DSC0002.NEF", 0),
            in_folder("b", "_DSC0008.NEF", 8),
        ];

        let order = ordered(&records, SortOrder::CaptureTime, &sidebar_order(true));

        assert_eq!(order.visible(), [3, 1, 2, 0]);
        assert_eq!(
            order.sections(),
            [
                GridSection {
                    folder: 0,
                    positions: 0..2
                },
                GridSection {
                    folder: 1,
                    positions: 2..4
                },
            ]
        );
    }

    #[test]
    fn reversed_order_keeps_folder_sections_in_sidebar_order() {
        let records = [
            in_folder("a", "_DSC0001.NEF", 1),
            in_folder("b", "_DSC0009.NEF", 9),
            in_folder("a", "_DSC0002.NEF", 0),
            in_folder("b", "_DSC0008.NEF", 8),
        ];
        let reversed = Sorting {
            order: SortOrder::CaptureTime,
            reversed: true,
        };

        let order = ordered_in(&records, reversed, &sidebar_order(true));

        assert_eq!(order.visible(), [1, 3, 0, 2]);
        assert_eq!(
            order.sections(),
            [
                GridSection {
                    folder: 0,
                    positions: 0..2
                },
                GridSection {
                    folder: 1,
                    positions: 2..4
                },
            ]
        );
    }

    #[test]
    fn rows_up_and_down_run_straight_across_sections() {
        let records = [
            in_folder("b", "1", 1),
            in_folder("b", "2", 2),
            in_folder("b", "3", 3),
            in_folder("a", "4", 4),
            in_folder("a", "5", 5),
        ];
        let order = ordered(&records, SortOrder::CaptureTime, &sidebar_order(true));
        let columns = 2;

        assert_eq!(order.photo_rows_away(1, columns, true), Some(4));
        assert_eq!(order.photo_rows_away(2, columns, true), Some(3));
        assert_eq!(order.photo_rows_away(4, columns, false), Some(2));
        assert_eq!(order.photo_rows_away(4, columns, true), None);
        assert_eq!(order.photo_rows_away(0, columns, false), None);
    }

    #[test]
    fn pages_count_rows_straight_across_sections() {
        let records = [
            in_folder("b", "1", 1),
            in_folder("b", "2", 2),
            in_folder("b", "3", 3),
            in_folder("a", "4", 4),
            in_folder("a", "5", 5),
        ];
        let order = ordered(&records, SortOrder::CaptureTime, &sidebar_order(true));
        let (columns, rows) = (2, 2);

        assert_eq!(order.photo_page_away(0, columns, rows, true), Some(3));
        assert_eq!(order.photo_page_away(4, columns, rows, false), Some(0));
        assert_eq!(order.photo_page_away(3, columns, rows, true), Some(4));
    }

    #[test]
    fn the_nearest_survivor_is_the_next_one_in_the_previous_order() {
        let mut records = ["a", "b", "c", "d"].map(record_named).to_vec();
        let everything = Order::of(
            &records,
            &Placeholders::default(),
            &Filter::default(),
            &no_metadata(),
            &UploadMarks::default(),
            forward(SortOrder::Filename),
            &FolderRanks::default(),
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
            &UploadMarks::default(),
            forward(SortOrder::Filename),
            &FolderRanks::default(),
        );

        assert_eq!(remaining.nearest_survivor(&everything, 1), Some(2));
        assert_eq!(remaining.nearest_survivor(&everything, 3), Some(2));
    }
}
