use photorig_core::CardId;
use photorig_ingest::{Card, CardSurvey, CopySelection, FirstFile, IngestFilters, MediaLeftOnCard};

use super::media::Media;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardOrigin {
    MountedVolume,
    AddedFolder,
}

#[derive(Debug, Clone)]
pub(crate) struct AvailableCard {
    pub(crate) card: Card,
    pub(crate) media: Media,
    pub(crate) origin: CardOrigin,
    pub(crate) survey: Option<CardSurvey>,
    pub(crate) left_on_card: Option<MediaLeftOnCard>,
    pub(crate) checked: bool,
    pub(crate) watch: bool,
}

impl AvailableCard {
    pub(crate) fn selection(&self, filters: &IngestFilters) -> Option<CopySelection> {
        let survey = self
            .survey
            .as_ref()
            .filter(|survey| survey.covers(filters))?;
        Some(survey.selection(filters))
    }

    pub(crate) fn first_file(&self, filters: &IngestFilters) -> Option<&FirstFile> {
        self.survey.as_ref()?.first_file(filters)
    }

    pub(crate) fn check_failure(&self, filters: &IngestFilters) -> Option<&str> {
        self.survey.as_ref()?.check_failure(filters)
    }
}

#[derive(Debug, Default)]
pub(crate) struct AvailableCards {
    cards: Vec<AvailableCard>,
}

impl AvailableCards {
    pub(crate) fn all(&self) -> &[AvailableCard] {
        &self.cards
    }

    pub(crate) fn add(&mut self, card: Card, media: Media, origin: CardOrigin) -> bool {
        if let Some(known) = self.find_mut(card.id()) {
            known.checked = true;
            return false;
        }
        self.cards.push(AvailableCard {
            card,
            media,
            origin,
            survey: None,
            left_on_card: None,
            checked: true,
            watch: false,
        });
        true
    }

    pub(crate) fn remove_volume(&mut self, id: CardId) {
        self.cards
            .retain(|known| known.card.id() != id || known.origin != CardOrigin::MountedVolume);
    }

    pub(crate) fn remove_added_folder(&mut self, id: CardId) {
        self.cards
            .retain(|known| known.card.id() != id || known.origin != CardOrigin::AddedFolder);
    }

    pub(crate) fn record_survey(&mut self, id: CardId, survey: CardSurvey) {
        if let Some(known) = self.find_mut(id) {
            known.survey = Some(survey);
        }
    }

    pub(crate) fn record_left_on_card(&mut self, id: CardId, left: MediaLeftOnCard) {
        if let Some(known) = self.find_mut(id) {
            known.left_on_card = Some(left);
        }
    }

    pub(crate) fn toggle(&mut self, id: CardId) {
        if let Some(known) = self.find_mut(id) {
            known.checked = !known.checked;
        }
    }

    pub(crate) fn toggle_watch(&mut self, id: CardId) {
        if let Some(known) = self.find_mut(id) {
            known.watch = !known.watch;
            known.checked |= known.watch;
        }
    }

    pub(crate) fn start_watching(&mut self, id: CardId) {
        if let Some(known) = self.find_mut(id) {
            known.watch = true;
        }
    }

    pub(crate) fn stop_watching(&mut self, id: CardId) {
        if let Some(known) = self.find_mut(id) {
            known.watch = false;
        }
    }

    pub(crate) fn find(&self, id: CardId) -> Option<&AvailableCard> {
        self.cards.iter().find(|known| known.card.id() == id)
    }

    pub(crate) fn media_of(&self, id: CardId) -> Option<Media> {
        self.cards
            .iter()
            .find(|known| known.card.id() == id)
            .map(|known| known.media)
    }

    fn find_mut(&mut self, id: CardId) -> Option<&mut AvailableCard> {
        self.cards.iter_mut().find(|known| known.card.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_added_by_hand_stays_when_a_volume_with_its_id_goes() {
        let folder = tempfile::tempdir().unwrap();
        let card = Card::open(folder.path()).unwrap();
        let mut cards = AvailableCards::default();
        cards.add(card.clone(), Media::Folder, CardOrigin::AddedFolder);

        cards.remove_volume(card.id());

        assert_eq!(cards.all().len(), 1);
    }

    #[test]
    fn a_folder_added_by_hand_is_removed_only_by_hand() {
        let folder = tempfile::tempdir().unwrap();
        let card = Card::open(folder.path()).unwrap();
        let mut cards = AvailableCards::default();
        cards.add(card.clone(), Media::Folder, CardOrigin::AddedFolder);

        cards.remove_volume(card.id());
        assert_eq!(cards.all().len(), 1);

        cards.remove_added_folder(card.id());
        assert_eq!(cards.all().len(), 0);
    }
}
