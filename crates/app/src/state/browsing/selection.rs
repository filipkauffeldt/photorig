use std::collections::BTreeSet;

use super::Order;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    selected: BTreeSet<usize>,
    anchor: usize,
}

impl Selection {
    pub(crate) fn only(index: usize) -> Self {
        Self {
            selected: BTreeSet::from([index]),
            anchor: index,
        }
    }

    pub(crate) fn of_members_and_anchor(
        members: impl IntoIterator<Item = usize>,
        anchor: usize,
    ) -> Self {
        Self {
            selected: members.into_iter().collect(),
            anchor,
        }
    }

    pub(crate) fn anchor(&self) -> usize {
        self.anchor
    }

    pub(crate) fn contains(&self, index: usize) -> bool {
        self.selected.contains(&index)
    }

    pub(crate) fn members(&self) -> impl Iterator<Item = usize> + '_ {
        self.selected.iter().copied()
    }

    pub(crate) fn len(&self) -> usize {
        self.selected.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.selected.is_empty()
    }

    pub(crate) fn has_same_members(&self, other: &Selection) -> bool {
        self.selected == other.selected
    }

    pub(crate) fn in_order(&self, order: &Order) -> Vec<usize> {
        let mut members: Vec<usize> = self
            .selected
            .iter()
            .copied()
            .filter(|&index| order.contains(index))
            .collect();
        members.sort_unstable_by_key(|&index| order.position_of(index));
        members
    }

    pub(crate) fn member_nearest(&self, index: usize, order: &Order) -> Option<usize> {
        if self.contains(index) {
            return Some(index);
        }
        let position = order.position_of(index).unwrap_or(0);
        self.selected
            .iter()
            .copied()
            .min_by_key(|&member| order.position_of(member).unwrap_or(0).abs_diff(position))
    }

    pub(crate) fn toggle(&mut self, index: usize) {
        if !self.selected.remove(&index) {
            self.selected.insert(index);
        }
        self.anchor = index;
    }

    pub(crate) fn extend_to(&mut self, index: usize, order: &Order) {
        let Some(target) = order.position_of(index) else {
            return;
        };
        let anchor = order.position_of(self.anchor).unwrap_or(target);
        let range = anchor.min(target)..=anchor.max(target);
        self.selected = order.visible()[range].iter().copied().collect();
    }

    pub(crate) fn select_each(&mut self, indices: impl IntoIterator<Item = usize>) {
        self.selected = indices.into_iter().collect();
    }

    pub(crate) fn clear(&mut self) {
        self.selected.clear();
    }

    pub(crate) fn retain_visible(&mut self, order: &Order) {
        self.selected.retain(|&index| order.contains(index));
    }
}
