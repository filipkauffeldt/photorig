mod counts;
mod placeholders;

use std::collections::HashMap;

use photorig_core::{ImageId, ImageRecord, Orientation};
use photorig_meta::Crop;

pub(crate) use counts::LibraryCounts;
pub(crate) use placeholders::{Placeholder, Placeholders};

use crate::library::Item;
use crate::metadata::MarkScan;
use crate::shooting_info::ShootingInfo;

pub(crate) struct Photos {
    pub(crate) records: Vec<ImageRecord>,
    pub(crate) placeholders: Placeholders,
    pub(crate) counts: LibraryCounts,
    pub(crate) counts_stale: bool,
    pub(crate) orientations: HashMap<usize, Orientation>,
    pub(crate) crops: HashMap<ImageId, Crop>,
    pub(crate) shooting_info: HashMap<ImageId, ShootingInfo>,
    pub(crate) facts_awaited: usize,
    pub(crate) mark_scan: Option<MarkScan>,
    pub(crate) marks_loaded: bool,
    pub(crate) shows_sample_content: bool,
}

impl Photos {
    pub(super) fn listing(items: &[Item]) -> Self {
        Self {
            records: super::unculled_records(items),
            placeholders: Placeholders::default(),
            counts: LibraryCounts::default(),
            counts_stale: false,
            orientations: HashMap::new(),
            crops: HashMap::new(),
            shooting_info: HashMap::new(),
            facts_awaited: 0,
            mark_scan: None,
            marks_loaded: true,
            shows_sample_content: false,
        }
    }
}
