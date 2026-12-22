use std::sync::atomic::Ordering;

use super::{LoaderEvent, ReadFacts, Shared};
use crate::facts::read_capture_facts;
use crate::library::Item;

const FILES_PER_REPORT: usize = 512;

pub(super) fn scan(shared: &Shared) {
    shared.facts_gate.wait_while_held();
    photorig_meta::listing_each_folder_once(|| read_and_report(shared));
}

fn read_and_report(shared: &Shared) {
    let mut unreported = Vec::new();
    let items_when_opened = shared
        .items
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    for &index in &shared.facts_to_read {
        if shared.closed.load(Ordering::Relaxed) {
            return;
        }
        let Some(Item::File { path, .. }) = items_when_opened.get(index) else {
            continue;
        };
        unreported.push(ReadFacts {
            index,
            facts: read_capture_facts(path),
            file_size: std::fs::metadata(path).map_or(0, |metadata| metadata.len()),
        });
        if unreported.len() == FILES_PER_REPORT {
            report(shared, std::mem::take(&mut unreported));
        }
    }
    report(shared, unreported);
}

fn report(shared: &Shared, facts: Vec<ReadFacts>) {
    if !facts.is_empty() {
        shared.publish(LoaderEvent::FactsRead(facts));
    }
}
