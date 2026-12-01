use std::sync::atomic::Ordering;

use super::{LoaderEvent, Shared};
use crate::facts::{CaptureFacts, read_capture_facts};
use crate::library::Item;

const FILES_PER_REPORT: usize = 512;

pub(super) fn scan(shared: &Shared) {
    let mut unreported = Vec::new();
    let items_when_opened = shared
        .items
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    for (index, item) in items_when_opened.iter().enumerate() {
        if shared.closed.load(Ordering::Relaxed) {
            return;
        }
        let Item::File { path, .. } = item else {
            continue;
        };
        unreported.push((index, read_capture_facts(path)));
        if unreported.len() == FILES_PER_REPORT {
            report(shared, std::mem::take(&mut unreported));
        }
    }
    report(shared, unreported);
}

fn report(shared: &Shared, facts: Vec<(usize, CaptureFacts)>) {
    if !facts.is_empty() {
        shared.publish(LoaderEvent::FactsRead(facts));
    }
}
