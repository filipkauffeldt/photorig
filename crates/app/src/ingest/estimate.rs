use photorig_ingest::{CopySelection, IngestFilters};

use super::available::AvailableCard;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AmountToCopy {
    pub(crate) files: u32,
    pub(crate) bytes: u64,
    pub(crate) destination_bytes: u64,
    pub(crate) backup_bytes: u64,
}

pub(crate) fn amount_to_copy<'a>(
    sources: impl IntoIterator<Item = &'a AvailableCard>,
    filters: &IngestFilters,
) -> Option<AmountToCopy> {
    let selections: Vec<CopySelection> = sources
        .into_iter()
        .map(|source| source.selection(filters))
        .collect::<Option<_>>()?;
    (!selections.is_empty()).then(|| sum_of(&selections))
}

fn sum_of(selections: &[CopySelection]) -> AmountToCopy {
    AmountToCopy {
        files: selections
            .iter()
            .map(|selection| selection.count.kept)
            .sum(),
        bytes: selections.iter().map(|selection| selection.bytes).sum(),
        destination_bytes: selections
            .iter()
            .map(|selection| selection.destination_bytes)
            .sum(),
        backup_bytes: selections
            .iter()
            .map(|selection| selection.backup_bytes)
            .sum(),
    }
}
