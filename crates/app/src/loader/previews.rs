use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use cull_core::Orientation;

const BYTES_KEPT: usize = 256 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct IngestPreview {
    pub(super) jpeg: Arc<[u8]>,
    pub(super) orientation: Orientation,
}

#[derive(Default)]
pub(super) struct Previews {
    by_index: HashMap<usize, IngestPreview>,
    oldest_first: VecDeque<usize>,
    bytes: usize,
}

impl Previews {
    pub(super) fn keep(&mut self, index: usize, preview: IngestPreview) {
        self.bytes += preview.jpeg.len();
        match self.by_index.insert(index, preview) {
            Some(replaced) => self.bytes -= replaced.jpeg.len(),
            None => self.oldest_first.push_back(index),
        }
        while self.bytes > BYTES_KEPT && self.oldest_first.len() > 1 {
            self.drop_oldest();
        }
    }

    pub(super) fn forget(&mut self, index: usize) {
        if let Some(dropped) = self.by_index.remove(&index) {
            self.bytes -= dropped.jpeg.len();
            self.oldest_first.retain(|&kept| kept != index);
        }
    }

    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(super) fn get(&self, index: usize) -> Option<IngestPreview> {
        self.by_index.get(&index).cloned()
    }

    fn drop_oldest(&mut self) {
        if let Some(index) = self.oldest_first.pop_front()
            && let Some(dropped) = self.by_index.remove(&index)
        {
            self.bytes -= dropped.jpeg.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forgets_the_oldest_previews_beyond_the_budget() {
        let preview = IngestPreview {
            jpeg: vec![0; BYTES_KEPT / 2 + 1].into(),
            orientation: Orientation::Normal,
        };
        let mut previews = Previews::default();

        previews.keep(0, preview.clone());
        previews.keep(1, preview);

        assert!(previews.get(0).is_none() && previews.get(1).is_some());
    }
}
