use std::sync::atomic::Ordering;

use super::{LoaderEvent, ReadFacts, Shared};
use crate::contained_panic::contain_a_panic;
use crate::facts::{CaptureFacts, read_capture_facts};
use crate::library::Item;

const FILES_PER_REPORT: usize = 512;

pub(super) fn scan(shared: &Shared) {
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
        let asked = shared.forgettings.asked_now(index);
        let facts = contain_a_panic(|| {
            shared.facts_gate.wait_while_held();
            read_capture_facts(path)
        })
        .unwrap_or_else(|_| {
            shared.show_as_unreadable(asked);
            CaptureFacts::default()
        });
        unreported.push(ReadFacts {
            index,
            facts,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::tests::jpeg_taken_with;
    use crate::loader::Loader;
    use crate::loader::tests::wait_until;
    use crate::work_gate::WorkGate;

    #[test]
    fn facts_that_panic_leave_their_photo_unreadable_and_the_rest_are_read() {
        let folder = tempfile::tempdir().unwrap();
        let items: Vec<Item> = ["a.jpg", "b.jpg"]
            .map(|name| {
                let path = folder.path().join(name);
                let jpeg = jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1);
                std::fs::write(&path, jpeg).unwrap();
                Item::File {
                    path,
                    companion: None,
                    voice_memo: None,
                }
            })
            .into();
        let gate = WorkGate::default();
        gate.release_into_a_panic();

        let loader = Loader::reading_facts_of(items.into(), false, vec![0, 1], &gate);

        let mut read = Vec::new();
        wait_until("the facts", || {
            read.extend(
                loader
                    .take_events()
                    .into_iter()
                    .flat_map(|event| match event {
                        LoaderEvent::FactsRead(facts) => facts,
                        _ => Vec::new(),
                    }),
            );
            read.len() == 2
        });
        assert!(read[0].facts.capture_time.is_none() && read[1].facts.capture_time.is_some());
        assert!(loader.is_unreadable(0) && !loader.is_unreadable(1));
    }
}
