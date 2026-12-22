#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placeholder {
    Copying,
    Failed,
    Withdrawn,
}

#[derive(Debug, Default)]
pub(crate) struct Placeholders {
    by_index: Vec<Option<Placeholder>>,
    withdrawn: usize,
}

impl Placeholders {
    pub(crate) fn get(&self, index: usize) -> Option<Placeholder> {
        self.by_index.get(index).copied().flatten()
    }

    pub(crate) fn contains(&self, index: usize) -> bool {
        self.get(index).is_some()
    }

    pub(crate) fn is_withdrawn(&self, index: usize) -> bool {
        self.get(index) == Some(Placeholder::Withdrawn)
    }

    pub(crate) fn withdrawn_count(&self) -> usize {
        self.withdrawn
    }

    #[cfg(test)]
    pub(super) fn with_withdrawn_count(withdrawn: usize) -> Self {
        Self {
            by_index: Vec::new(),
            withdrawn,
        }
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = (usize, Placeholder)> + '_ {
        (self.by_index.iter().enumerate())
            .filter_map(|(photo, placeholder)| Some((photo, (*placeholder)?)))
    }

    pub(super) fn set(&mut self, index: usize, placeholder: Placeholder) {
        if index >= self.by_index.len() {
            self.by_index.resize(index + 1, None);
        }
        let before = self.by_index[index].replace(placeholder);
        self.forget(before);
        if placeholder == Placeholder::Withdrawn {
            self.withdrawn += 1;
        }
    }

    pub(super) fn remove(&mut self, index: usize) {
        let before = self.by_index.get_mut(index).and_then(Option::take);
        self.forget(before);
    }

    fn forget(&mut self, removed: Option<Placeholder>) {
        if removed == Some(Placeholder::Withdrawn) {
            self.withdrawn -= 1;
        }
    }
}
