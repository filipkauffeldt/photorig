use photorig_core::CardId;

use super::State;
use crate::error::describe;
use crate::ingest::{CardOrigin, EjectError, IngestMessage, IngestState, eject_card};
use crate::problem::Problem;

impl State {
    pub(crate) fn toggle_eject_when_done(&mut self) {
        self.ingest.options.eject_when_done = !self.ingest.options.eject_when_done;
        self.save_ingest_options();
    }

    pub(super) fn eject_finished_card_if_asked(&mut self, card: CardId) {
        let is_safe_to_remove = self
            .ingest
            .run_mut(card)
            .is_some_and(|run| run.finished_with_every_file_present());
        if is_safe_to_remove && self.ingest.options.eject_when_done {
            self.eject_card_in_background(card);
        }
    }

    pub(crate) fn eject_card_in_background(&mut self, card: CardId) {
        if !self.ingest.can_eject_card(card) {
            return;
        }
        let Some(known) = self.ingest.available.find(card) else {
            return;
        };
        let mount_point = known.card.root().to_owned();
        let label = known.card.label().to_owned();
        let post = self.ingest.inbox.post();
        self.ingest.ejecting.insert(card);
        let ejecting = std::thread::Builder::new()
            .name("card-eject".into())
            .spawn(move || {
                let result = eject_card(&mount_point);
                post.send(IngestMessage::CardEjected {
                    card,
                    label,
                    result,
                });
            });
        if let Err(error) = ejecting {
            self.ingest.ejecting.remove(&card);
            self.notices
                .show_failure(Problem::new("Cannot eject", error.to_string()));
        }
    }

    pub(super) fn apply_card_ejected(
        &mut self,
        card: CardId,
        label: &str,
        result: Result<(), EjectError>,
    ) {
        self.ingest.ejecting.remove(&card);
        match result {
            Ok(()) => {
                self.ingest.available.remove_volume(card);
                self.notices.show_notice(format!("Ejected {label}"));
            }
            Err(error) => {
                let summary = format!("Cannot eject {label}");
                self.notices
                    .show_failure(Problem::new(summary, describe(&error)));
            }
        }
    }
}

impl IngestState {
    pub(crate) fn can_eject_card(&self, card: CardId) -> bool {
        let is_mounted_volume = self
            .available
            .find(card)
            .is_some_and(|known| known.origin == CardOrigin::MountedVolume);
        is_mounted_volume && !self.is_copying(card) && !self.ejecting.contains(&card)
    }
}
