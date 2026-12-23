use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::metadata::FoldedGroup;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SidebarLayout {
    pub(crate) open_groups: BTreeSet<FoldedGroup>,
}

impl SidebarLayout {
    pub(crate) fn toggle_group(&mut self, group: FoldedGroup) {
        if !self.open_groups.remove(&group) {
            self.open_groups.insert(group);
        }
    }
}
