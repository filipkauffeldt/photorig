use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placeholder {
    Copying,
    Failed,
    Withdrawn,
}

#[derive(Debug, Default)]
pub(crate) struct Placeholders {
    by_index: HashMap<usize, Placeholder>,
    withdrawn: usize,
}

impl Placeholders {
    pub(crate) fn get(&self, index: usize) -> Option<Placeholder> {
        self.by_index.get(&index).copied()
    }

    pub(crate) fn contains(&self, index: usize) -> bool {
        self.by_index.contains_key(&index)
    }

    pub(crate) fn is_withdrawn(&self, index: usize) -> bool {
        self.get(index) == Some(Placeholder::Withdrawn)
    }

    pub(crate) fn withdrawn_count(&self) -> usize {
        self.withdrawn
    }

    #[cfg(test)]
    pub(crate) fn with_withdrawn_count(withdrawn: usize) -> Self {
        Self {
            by_index: HashMap::new(),
            withdrawn,
        }
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (usize, Placeholder)> + '_ {
        self.by_index
            .iter()
            .map(|(&photo, &placeholder)| (photo, placeholder))
    }

    pub(crate) fn set(&mut self, index: usize, placeholder: Placeholder) {
        let before = self.by_index.insert(index, placeholder);
        self.forget(before);
        if placeholder == Placeholder::Withdrawn {
            self.withdrawn += 1;
        }
    }

    pub(crate) fn remove(&mut self, index: usize) {
        let before = self.by_index.remove(&index);
        self.forget(before);
    }

    fn forget(&mut self, removed: Option<Placeholder>) {
        if removed == Some(Placeholder::Withdrawn) {
            self.withdrawn -= 1;
        }
    }
}
